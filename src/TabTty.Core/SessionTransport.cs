using System.Net.Sockets;
using System.Runtime.ExceptionServices;
using System.Runtime.InteropServices;

namespace TabTty.Core;

internal class TransportClosedException() : IOException("The terminal session has ended.");
internal sealed class RecordingReceiveEndedException : TransportClosedException;

internal sealed class InputEncodingResetException(Exception cause)
    : IOException("Could not return to ASCII after input.", cause);

internal sealed class PasteOpeningTimeoutException(Exception cause)
    : TimeoutException("Paste timed out before the first write.", cause);

internal sealed class PasteWriteException(Exception cause, int definiteBytes, TransportSubmission submission,
    TransportSubmission? lastWrite = null) :
    IOException(submission is TransportSubmission.NotIssued or TransportSubmission.ZeroByteCompletion ? cause.Message :
        "The terminal may have received part of the attempted paste unit.", cause)
{
    internal int DefiniteBytes { get; } = definiteBytes;
    internal long ConfirmedPayloadBytes { get; set; }
    internal int PendingBytes { get; init; }
    internal bool IncompleteFrame { get; init; }
    internal TransportSubmission Submission { get; } = submission;
    // A paste unit can span multiple driver writes. A definite prefix makes
    // the unit partial even when the final write confirms zero delivery.
    internal TransportSubmission LastWrite { get; } = lastWrite ?? cause switch
    {
        SerialWriteException { CompletedBytes: 0 } => TransportSubmission.ZeroByteCompletion,
        _ when SessionTransport.RejectedBeforeWrite(cause) => TransportSubmission.NotIssued,
        _ => submission
    };
    internal PasteCompletionException? CloseFailure { get; set; }
}

internal abstract class PasteCompletionException(string message, Exception cause, long confirmedPayloadBytes) : IOException(message, cause)
{
    internal long ConfirmedPayloadBytes { get; } = confirmedPayloadBytes;
}
internal sealed class PasteEncodingResetException(Exception cause, long confirmedPayloadBytes) :
    PasteCompletionException("Could not return to ASCII after paste.", cause, confirmedPayloadBytes);
internal sealed class PasteCloseException(Exception cause, long confirmedPayloadBytes) :
    PasteCompletionException("Could not send the closing paste marker.", cause, confirmedPayloadBytes);
internal sealed class PasteReplyException(Exception cause, long confirmedPayloadBytes) :
    PasteCompletionException("Could not send the terminal reply after paste.", cause, confirmedPayloadBytes);

internal enum ReceiveOutcome { Delivered, Completed, Ended }

internal delegate Task TerminalPayloadConsumer(TerminalReceiveSource source, byte[] payload, CancellationToken token);

internal readonly record struct TransportStatus(bool Ready, bool ReceiveEnded, Exception? DeliveryFailure, bool ReleasePending);

internal enum TransportSubmission { NotIssued, Submitted, Partial, Uncertain, ZeroByteCompletion }
internal class TransportAdmissionRejectedException(string reason) : InvalidOperationException(reason);
internal sealed class WriteNotIssuedException : OperationCanceledException
{
    internal WriteNotIssuedException(CancellationToken token) : base(token) { }
    internal WriteNotIssuedException(OperationCanceledException cause)
        : base(cause.Message, cause, cause.CancellationToken) { }
}

// Token wakes waiters. Check the original AI signals as well at admission,
// since propagation to a linked cancellation source can be delayed.
internal readonly record struct InputStop(CancellationToken Token, CancellationToken Revoked = default,
    CancellationToken Cancelled = default)
{
    internal bool IsRequested => Token.IsCancellationRequested || Revoked.IsCancellationRequested || Cancelled.IsCancellationRequested;
}
internal sealed record InputCutoff(InputStop Stop, Func<int, int> BoundaryAtOrAfter, Func<int, byte[]>? ClosePrefix)
{
    internal CancellationToken Token => Stop.Token;
    internal bool IsStopped() => Stop.IsRequested;
}
internal readonly record struct TransportSendResult(TransportSubmission Status, int DefiniteBytes, Exception? Error,
    SshSendState? Ssh = null, bool PrefixClosed = false, int PendingBytes = 0)
{
    internal bool IncompleteFrame { get; init; }
    internal bool DefinitelyUnsent => Status is TransportSubmission.NotIssued or TransportSubmission.ZeroByteCompletion;
}
internal enum GeometryNotification { NoNotification, Submitted, Superseded, Failed }
internal readonly record struct TransportGeometryResult(GeometryNotification Status, Exception? Error = null);

internal sealed class SessionTransport
{
    internal readonly record struct GeometryUpdate(long Revision, int Columns, int Rows, byte[]? TelnetNotice, bool Ssh);
    private ISessionWire? wire;
    private readonly ConnectionProfile profile;
    private ISessionWire ConnectedWire => wire ?? throw new IOException("The terminal transport has not opened.");
    private readonly TerminalPayloadConsumer consume;
    private readonly Action? abortSession;
    private readonly Func<bool, CancellationToken, Task> remoteEchoChanged;
    private readonly Func<byte[], CancellationToken, Task> receiveEof;
    private readonly Func<byte[], Exception, Task>? receiveFailed;
    private TelnetProtocol? telnet;
    private byte[] finalTail = [];
    private InvalidDataException? finalProtocolError;
    internal const int ReceiveWorkspace = 64 * 1024;
    // Admission reserves the full subnegotiation allowance even though the
    // parser only counts its bytes. Also allow geometric reply buffer growth,
    // the final sequence and a copy for the separately charged control writer.
    private const int TelnetWorkspace = TelnetProtocol.ControlLimit +
        2 * (TelnetProtocol.ControlLimit + 70) + TelnetProtocol.ControlLimit;
    private readonly ResourceReservation receiveMemory;
    private byte[] receiveBuffer = new byte[8192];
    private readonly ResourceQuota controlBytes = new(TelnetProtocol.ControlLimit, ApplicationResources.Receive,
        collectOnPressure: false, failure: () => SessionProtocolErrors.Limit(SessionProtocolError.TelnetControlLimit));
    private readonly SessionOrderGate reader, writer, geometryWriter;
    private readonly SemaphoreSlim serialControlOrder = new(1, 1);
    private int serialBreakRequested;
    internal SessionProgress Progress { get; }
    private readonly object protocolGate = new();
    private readonly object lifecycle = new();
    private readonly CancellationTokenSource opening = new();
    private readonly Func<SerialSettings, ISessionWire> openSerial;
    private Task? start;
    private volatile Task? close;

    // Device release can finish later. Close admission at disconnect and
    // check it for every physical write, including character completion.
    private ISessionWire SendingWire => Progress.CanSubmit ? ConnectedWire : throw new TransportClosedException();
    private Task lateOpenRelease = Task.CompletedTask;
    private Exception? deliveryFailure;
    private Task telnetControl = Task.CompletedTask;

    internal async Task CompleteControlWritesAsync(CancellationToken token)
    {
        // The writer grant can pass to the next control before the previous
        // continuation returns its byte reservation.
        await Volatile.Read(ref telnetControl).WaitAsync(token).ConfigureAwait(false);
        if (Volatile.Read(ref deliveryFailure) is { } failure) ExceptionDispatchInfo.Throw(failure);
    }
    private readonly TaskCompletionSource deliverySettled = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly TaskCompletionSource actualRelease = new(TaskCreationOptions.RunContinuationsAsynchronously);

    internal Task DeliverySettled => deliverySettled.Task;
    internal Task ActualRelease => actualRelease.Task;
    internal bool AcceptsTerminalWork => Progress.CanSubmit && (wire is not SshSessionWire ssh || ssh.AcceptsTerminalWork);
    internal string SessionBackend => ConnectedWire switch
    {
        SshSessionWire or NativeTcpSessionWire or NativeSerialSessionWire => "rust",
        _ => throw new InvalidOperationException("No production transport is active.")
    };
    internal TransportStatus Status => new(Progress.Ready(AcceptsTerminalWork), Progress.ReceiveEnded,
        Volatile.Read(ref deliveryFailure), !ActualRelease.IsCompleted);

    internal SessionTransport(ISessionWire? wire, ConnectionProfile profile, (int Columns, int Rows) grid,
        TerminalPayloadConsumer consume, Func<bool, CancellationToken, Task> remoteEchoChanged,
        Func<byte[], CancellationToken, Task> receiveEof, Func<SerialSettings, ISessionWire>? openSerial = null,
        Func<byte[], Exception, Task>? receiveFailed = null, Action? abortSession = null,
        SessionOrderGate? writer = null)
    {
        this.wire = wire;
        this.profile = profile;
        this.consume = consume;
        this.abortSession = abortSession;
        this.remoteEchoChanged = remoteEchoChanged;
        this.receiveEof = receiveEof;
        this.receiveFailed = receiveFailed;
        receiveMemory = ApplicationResources.Receive.Reserve(ReceiveWorkspace + (IsTelnet ? TelnetWorkspace : 0));
        Progress = new(IsSsh);
        reader = new();
        this.writer = writer ?? new();
        geometryWriter = new();
        this.openSerial = openSerial ?? NativeSerialSessionWire.Open;
        if (profile.Type == "telnet")
        {
            try { telnet = new TelnetProtocol(profile.AdvertisedType, (ushort)grid.Columns, (ushort)grid.Rows, profile.InitiateBinary); }
            catch { receiveMemory.Dispose(); throw; }
        }
    }

    internal bool IsTelnet => profile.Type == "telnet";

    internal bool IsSsh => profile.Type == "ssh" || wire is SshSessionWire;
    internal bool IsSerial => profile.Type == "serial" || wire is ISerialSessionWire;
    internal bool CanSendAfterEof => Progress.CanReverse(AcceptsTerminalWork && !PeerClosed.IsCompleted);
    internal Task PeerClosed => wire is SshSessionWire ssh ? ssh.PeerClosed : Task.CompletedTask;
    internal Exception? PeerCloseFailure => (wire as SshSessionWire)?.PeerCloseFailure;
    internal SshNegotiatedAlgorithms? SshAlgorithms => (wire as SshSessionWire)?.Algorithms;
    internal SshRemoteExit? SshExit => (wire as SshSessionWire)?.RemoteExit;
    internal bool CanSetDtr => wire is ISerialSessionWire { CanSetDtr: true };
    internal bool CanSetRts => wire is ISerialSessionWire { CanSetRts: true };
    private ISerialSessionWire Serial => SendingWire as ISerialSessionWire ?? throw new InvalidOperationException("A COM session is required.");

    internal Task<SftpClient> OpenTransferAsync(string encoding, CancellationToken token) =>
        wire is SshSessionWire ssh ? ssh.OpenTransferAsync(encoding, token) :
            throw new InvalidOperationException("An SSH session is required.");

    internal readonly struct SerialControlLease(SemaphoreSlim order) : IDisposable
    {
        public void Dispose() => order?.Release();
    }

    internal async ValueTask<SerialControlLease> EnterSerialControlAsync(CancellationToken token)
    {
        await serialControlOrder.WaitAsync(token).ConfigureAwait(false);
        return new(serialControlOrder);
    }

    internal async Task SendSerialBreakAsync(CancellationToken token)
    {
        if (Interlocked.Exchange(ref serialBreakRequested, 1) != 0)
            throw new SerialBreakInProgressException();
        try
        {
            using var control = await EnterSerialControlAsync(token).ConfigureAwait(false);
            Task pulse;
            lock (lifecycle)
            {
                token.ThrowIfCancellationRequested();
                pulse = Serial.SendBreakAsync(token);
            }
            await pulse.ConfigureAwait(false);
        }
        finally { Volatile.Write(ref serialBreakRequested, 0); }
    }
    internal void SetSerialLine(bool dtr, bool enabled)
    {
        lock (lifecycle) Serial.SetLine(dtr, enabled);
    }

    internal Task StartAsync(CancellationToken attempt, SshInteraction? ssh = null,
        Func<CancellationToken, Task<(int Columns, int Rows)>>? getGrid = null,
        TerminalPayloadConsumer? startupPayload = null, CancellationToken sessionLifetime = default)
    {
        lock (lifecycle)
        {
            if (start is not null) return start;
            if (close is not null) return Task.FromException(new IOException("The terminal transport has closed."));
            return start = StartCoreAsync(attempt, ssh, getGrid, startupPayload, sessionLifetime);
        }
    }

    private async Task StartCoreAsync(CancellationToken attempt, SshInteraction? ssh,
        Func<CancellationToken, Task<(int Columns, int Rows)>>? getGrid,
        TerminalPayloadConsumer? startupPayload, CancellationToken sessionLifetime)
    {
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(attempt, opening.Token);
        attempt = deadline.Token;
        // Approval and channel startup have their own deadlines, but a failed
        // initial recording must still stop them even before we own the wire.
        using var startup = IsSsh ? CancellationTokenSource.CreateLinkedTokenSource(sessionLifetime, opening.Token) : null;
        wire ??= profile.Type switch
        {
            "ssh" => await SshSessionWire.OpenAsync(profile, ssh!, getGrid!, startupPayload!, attempt, startup!.Token).ConfigureAwait(false),
            "serial" => await OpenSerialAsync(profile.Serial, attempt).ConfigureAwait(false),
            _ => await OpenTcpAsync(profile, attempt).ConfigureAwait(false),
        };
        if (!IsSsh) attempt.ThrowIfCancellationRequested();
        if (telnet is not null)
        {
            byte[] initial;
            lock (protocolGate) initial = telnet.Start();
            await WriteAsync(initial, attempt).ConfigureAwait(false);
        }
        // SSH authentication can outlive the initial TCP budget.
        var lifetime = startup?.Token ?? attempt;
        if (wire is SshSessionWire { StartupEofPending: true } shell)
        {
            // A directional EOF preceding shell success must use the same
            // decoder and recording completion as a later receive EOF.
            if (await ReceiveAsync(lifetime).ConfigureAwait(false) != ReceiveOutcome.Completed)
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
            shell.StartupEofDelivered(lifetime);
        }
        if (!Progress.Opened(lifetime.IsCancellationRequested))
        {
            lifetime.ThrowIfCancellationRequested();
            throw new TransportClosedException();
        }
    }

    private static async Task<ISessionWire> OpenTcpAsync(ConnectionProfile profile, CancellationToken token)
    {
        return await NativeTcpSessionWire.OpenAsync(profile.Host.Trim('[', ']'), profile.Port, token).ConfigureAwait(false);
    }

    private async Task<ISessionWire> OpenSerialAsync(SerialSettings serial, CancellationToken token)
    {
        await ApplicationResources.FilePreparations.WaitAsync(token).ConfigureAwait(false);
        var result = new TaskCompletionSource<ISessionWire>(TaskCreationOptions.RunContinuationsAsynchronously);
        var adoption = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        lateOpenRelease = Task.Run(async () =>
        {
            try
            {
                ISessionWire candidate;
                try
                {
                    token.ThrowIfCancellationRequested();
                    candidate = openSerial(serial);
                }
                catch (Exception error)
                {
                    result.SetException(error is IOException io and not SerialOpenException ? new SerialOpenException(serial.PortName, io) : error);
                    _ = result.Task.Exception;
                    return;
                }
                result.SetResult(candidate);
                if (!await adoption.Task.ConfigureAwait(false)) await candidate.CloseAsync().ConfigureAwait(false);
            }
            finally { ApplicationResources.FilePreparations.Release(); }
        });
        try
        {
            ISessionWire candidate = await result.Task.WaitAsync(token).ConfigureAwait(false);
            token.ThrowIfCancellationRequested();
            adoption.SetResult(true);
            return candidate;
        }
        catch
        {
            adoption.SetResult(false);
            throw;
        }
    }

    internal async Task<ReceiveOutcome> ReceiveAsync(CancellationToken token)
    {
        await reader.WaitAsync(token).ConfigureAwait(false);
        try
        {
            if (Progress.ReceiveEnded) return ReceiveOutcome.Ended;
            var connected = ConnectedWire;
            int count;
            if (IsSerial)
            {
                try { count = await connected.ReadAsync(receiveBuffer, token).ConfigureAwait(false); }
                // Terminal execution failures already have a session failure path. Its
                // decoder cannot be finalized as if the serial peer had ended the stream.
                catch (IOException error) when (error is not (NativeTerminalExecutionException or ResourceLimitException) &&
                    (!opening.IsCancellationRequested || error is SerialLineException { Fault: not SerialReceiveFault.Read }))
                {
                    StopSubmissionAfterFailure(error);
                    if (receiveFailed is not null) await receiveFailed([], error).ConfigureAwait(false);
                    throw;
                }
                if (connected is ISerialSessionWire { ReceiveError: { } gap })
                {
                    StopSubmissionAfterFailure(gap);
                    byte[] prefix = receiveBuffer[..count];
                    if (receiveFailed is not null) await receiveFailed(prefix, gap).ConfigureAwait(false);
                    else if (count > 0) await consume(TerminalReceiveSource.Data, prefix, CancellationToken.None).ConfigureAwait(false);
                    throw gap;
                }
                if (count > 0) await consume(TerminalReceiveSource.Data, receiveBuffer[..count], CancellationToken.None).ConfigureAwait(false);
            }
            else count = telnet is null
                ? await connected.DeliverPayloadAsync(receiveBuffer, consume, token).ConfigureAwait(false)
                : await connected.ReadAsync(receiveBuffer, token).ConfigureAwait(false);
            if (count == 0)
            {
                byte[] tail = CompleteReceive(out var failure);
                if (failure is not null)
                {
                    if (receiveFailed is not null) await receiveFailed(tail, failure).ConfigureAwait(false);
                    else if (tail.Length != 0) await consume(TerminalReceiveSource.Data, tail, CancellationToken.None).ConfigureAwait(false);
                    throw failure;
                }
                await receiveEof(tail, CancellationToken.None).ConfigureAwait(false);
                Progress.Eof();
                deliverySettled.TrySetResult();
                return ReceiveOutcome.Completed;
            }

            if (telnet is not null)
            {
                (byte[] body, byte[] response, NativeTelnetNegotiation.Event[] events) received;
                Exception? parseFailure;
                (Task Turn, ResourceReservation Bytes)? reply = null;
                // Serialize access to the native protocol. Only Rust admits a writer and selects its mode.
                lock (protocolGate)
                {
                    received = telnet.Negotiation.Decode(receiveBuffer.AsSpan(0, count), true, out parseFailure);
                    if (received.response.Length != 0)
                    {
                        try
                        {
                            var ownership = controlBytes.Reserve(received.response.Length);
                            try { reply = (writer.TelnetTurn(telnet, true, default, out _), ownership); }
                            catch { ownership.Dispose(); throw; }
                        }
                        catch (Exception error)
                        {
                            // Reserving the turn can consume the negotiation barrier
                            // even if registering the writer notification then fails.
                            parseFailure ??= error;
                        }
                    }
                    if (parseFailure is not null)
                    {
                        // Seal submission before exposing an unacknowledged BINARY mode.
                        StopSubmissionAfterFailure(parseFailure);
                        if (received.response.Length != 0 && reply is null)
                        {
                            byte[] tail = CompleteReceive(out _);
                            if (tail.Length != 0) received.body = [.. received.body, .. tail];
                        }
                    }
                }
                if (reply is { } reserved)
                {
                    var prior = Volatile.Read(ref telnetControl);
                    var next = SendTelnetControlAsync(received.response, reserved);
                    Volatile.Write(ref telnetControl, prior.IsCompletedSuccessfully ? next : Task.WhenAll(prior, next));
                }
                foreach (var item in received.events)
                {
                    if (item.Echo is { } echo) await remoteEchoChanged(echo, CancellationToken.None).ConfigureAwait(false);
                    else await consume(TerminalReceiveSource.Data, item.Bytes, CancellationToken.None).ConfigureAwait(false);
                }
                if (parseFailure is not null && receiveFailed is not null)
                    await receiveFailed(received.body, parseFailure).ConfigureAwait(false);
                else if (received.body.Length != 0)
                    await consume(TerminalReceiveSource.Data, received.body, CancellationToken.None).ConfigureAwait(false);
                if (parseFailure is not null) throw parseFailure;
            }
            return ReceiveOutcome.Delivered;
        }
        catch (Exception error) when (error is not OperationCanceledException || !token.IsCancellationRequested)
        {
            var earlier = Interlocked.CompareExchange(ref deliveryFailure, error, null);
            Progress.Eof();
            _ = DisconnectAsync();
            if (earlier is not null) ExceptionDispatchInfo.Throw(earlier);
            throw;
        }
        finally { reader.Release(); }
    }

    private async Task WaitForNegotiationWriterAsync(Task turn, CancellationToken token)
    {
        // A timed-out negotiation must close admission before passing its turn on.
        try { await turn.WaitAsync(token).ConfigureAwait(false); }
        catch (OperationCanceledException error)
        {
            if (Progress.CanSubmit) StopSubmissionAfterFailure(error);
            _ = DisconnectAsync();
            await turn.ConfigureAwait(false);
            writer.Release();
            throw;
        }
    }

    private async Task SendTelnetControlAsync(byte[] packet, (Task Turn, ResourceReservation Bytes) reserved)
    {
        using (reserved.Bytes)
        using (var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(profile.WaitSeconds)))
        {
            try { await WriteCommandAsync(packet, deadline.Token, reserved.Turn).ConfigureAwait(false); }
            catch (Exception error) when (error is IOException or SocketException or ObjectDisposedException or OperationCanceledException)
            {
                // SubmitAsync records a negotiation failure before releasing the writer.
                // Refusing an unissued reply during shutdown is not a new wire failure.
                _ = DisconnectAsync();
            }
        }
    }

    internal byte[] CompleteReceive(out InvalidDataException? failure)
    {
        lock (protocolGate)
        {
            if (telnet is not null && Progress.ClaimTail()) return telnet.CompleteReceive(out failure);
            failure = finalProtocolError;
            var tail = finalTail;
            finalTail = [];
            return tail;
        }
    }

    // A payload keeps the negotiated mode at its position in the wire FIFO,
    // even if another negotiation arrives before it receives the grant.
    private Task ReservePayloadWriter(CancellationToken token, out TelnetProtocol.InputFraming? framing)
    {
        framing = null;
        if (!IsTelnet) return writer.WaitAsync(token);
        lock (protocolGate)
        {
            return writer.TelnetTurn(telnet ?? throw new TransportClosedException(), false, token, out framing);
        }
    }

    internal ValueTask TelnetCommandAsync(bool isBreak, CancellationToken token)
    {
        byte[] command;
        lock (protocolGate)
        {
            if (telnet is null) throw new InvalidOperationException("This command requires an open Telnet session.");
            command = isBreak ? telnet.Break() : telnet.AreYouThere();
        }
        return WriteCommandAsync(command, token);
    }

    private async ValueTask WriteCommandAsync(byte[] command, CancellationToken token, Task? negotiationTurn = null)
    {
        var result = await SubmitAsync(command, token, null, null, indivisible: true, negotiationTurn: negotiationTurn).ConfigureAwait(false);
        if (result.Error is { } error) ExceptionDispatchInfo.Throw(error);
    }

    internal GeometryUpdate CommitGeometry(int columns, int rows)
    {
        lock (protocolGate)
        {
            var notice = telnet?.Negotiation.Resize((ushort)columns, (ushort)rows, Progress.RetryNotice);
            var target = Progress.Resize(columns, rows, notice is { Length: > 0 }, out long revision);
            return new(revision, columns, rows, target == SessionProgress.Notice.Naws ? notice : null,
                target == SessionProgress.Notice.Ssh);
        }
    }

    internal async Task<TransportGeometryResult> ApplyGeometryAsync(GeometryUpdate geometry, CancellationToken token)
    {
        if (geometry.TelnetNotice is null && !geometry.Ssh) return new(GeometryNotification.NoNotification);
        // SSH geometry is protocol control and must not wait for application
        // data to acquire channel credit.
        var order = geometry.Ssh ? geometryWriter : writer;
        try
        {
            await order.WaitAsync(token).ConfigureAwait(false);
            try
            {
                if (!Progress.Current(geometry.Revision)) return new(GeometryNotification.Superseded);
                if (geometry.TelnetNotice is { } notice)
                    await WriteControlUnitAsync(notice, token).ConfigureAwait(false);
                else await ((SshSessionWire)SendingWire).ResizeAsync(geometry.Columns, geometry.Rows, token).ConfigureAwait(false);
                Progress.NoticeCompleted(geometry.Revision, sent: true);
                return new(GeometryNotification.Submitted);
            }
            finally { order.Release(); }
        }
        catch (Exception error) when (error is IOException or SocketException or OperationCanceledException or ObjectDisposedException)
        {
            lock (protocolGate) Progress.NoticeCompleted(geometry.Revision, sent: false);
            return new(GeometryNotification.Failed, error);
        }
    }

    internal ValueTask<TransportSendResult> SubmitPreparedAsync(ReadOnlyMemory<byte> bytes, CancellationToken token,
        SshSendProgress? progress = null, Action? onFirstSubmission = null) => SubmitAsync(bytes, token, progress, onFirstSubmission);

    internal static bool RejectedBeforeWrite(Exception? error) =>
        error is TransportClosedException or SerialBreakInProgressException or
            WriteNotIssuedException or SerialWriteException { Issued: false };

    private enum WriteFact { Outstanding, Rejected, TcpNotAccepted, SerialZero }

    [StructLayout(LayoutKind.Sequential)]
    private struct WriteFailure { public TransportSubmission Status; public int Pending; }

    [DllImport("tabtty_terminal", EntryPoint = "tc_write_limit")]
    internal static extern int WriteLimit(int prefix, int total, int boundary, bool stop, bool uncertain = false);

    [DllImport("tabtty_terminal", EntryPoint = "tc_write_reusable")]
    [return: MarshalAs(UnmanagedType.Bool)]
    internal static extern bool Reusable(int prefix, int total, int pending, bool indivisible,
        bool prefixBoundary, bool allBoundaries);

    [DllImport("tabtty_terminal", EntryPoint = "tc_write_failed")]
    private static extern WriteFailure FailedWrite(int prefix, int request, WriteFact fact);

    private readonly record struct WriteRequest(int Size, bool NativeTcp = false)
    {
        internal WriteFailure Failure(int prefix, Exception error, SshSendState? ssh = null) =>
            ssh?.Uncertain is { } packet ? FailedWrite(prefix, packet.Length, WriteFact.Outstanding) :
            FailedWrite(prefix, Size, error is SerialWriteException { CompletedBytes: 0 } ? WriteFact.SerialZero :
                RejectedBeforeWrite(error) ? WriteFact.Rejected : NativeTcp ? WriteFact.TcpNotAccepted : WriteFact.Outstanding);
    }

    private ValueTask<int> BeginWrite(ReadOnlyMemory<byte> remaining, CancellationToken token,
        Action? onFirstSubmission, out WriteRequest request, InputStop stop = default)
    {
        var connection = SendingWire;
        token.ThrowIfCancellationRequested();
        int size = IsSerial ? SerialWrite.WriteRequestLength(remaining.Length) : remaining.Length;
        onFirstSubmission?.Invoke();
        // Native TCP waits for readiness, never for completion of an issued
        // send. A failed attempt leaves the previously confirmed prefix intact.
        if (connection is NativeTcpSessionWire tcp)
        {
            request = new(size, NativeTcp: true);
            return WriteNativeTcpAsync(tcp, remaining[..size], token, stop);
        }
        request = new(size);
        return connection is NativeSerialSessionWire serial
            ? serial.WriteSomeAsync(remaining[..size], token, stop)
            : connection.WriteSomeAsync(remaining[..size], token);
    }

    private async ValueTask<int> WriteNativeTcpAsync(NativeTcpSessionWire tcp, ReadOnlyMemory<byte> bytes,
        CancellationToken token, InputStop stop)
    {
        try { return await tcp.WriteSomeAsync(bytes, token, stop).ConfigureAwait(false); }
        catch (SocketException error)
        {
            // The failed send accepted no bytes, but the socket itself failed.
            AbortUnsafeWrite(error);
            throw;
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct WriteCompletion { public int Confirmed, Action; }

    [DllImport("tabtty_terminal", EntryPoint = "tc_write_complete")]
    private static extern WriteCompletion CompleteWrite(int prefix, int requested, int count, int serial);

    private void ConfirmWrite(int count, ref WriteRequest request, ref int definite)
    {
        var result = CompleteWrite(definite, request.Size, count, IsSerial ? 1 : 0);
        if (result.Action < 0)
            throw new IOException("The terminal write did not make valid progress.");
        definite = result.Confirmed;
        request = default;
        if (result.Action == 1) throw new SerialWriteException(count);
        if (result.Action == 2) throw new IOException("The terminal write made no progress.");
    }

    private async ValueTask<TransportSendResult> SubmitAsync(ReadOnlyMemory<byte> bytes, CancellationToken token,
        SshSendProgress? progress, Action? onFirstSubmission,
        byte[]? payload = null, InputCutoff? cutoff = null, CancellationToken? completion = null,
        Func<int, ValueTask>? onConfirmed = null, bool indivisible = false, Task? negotiationTurn = null)
    {
        TelnetProtocol.InputFraming? framing = null;
        WriteRequest write = default;
        int definite = 0;
        try
        {
            TelnetProtocol.InputFraming? mode = null;
            Task grant = negotiationTurn is not null ? WaitForNegotiationWriterAsync(negotiationTurn, token)
                : payload is null ? writer.WaitAsync(token) : ReservePayloadWriter(token, out mode);
            await grant.ConfigureAwait(false);
            try
            {
                token.ThrowIfCancellationRequested();
                if (mode is { } encoding && payload is not null)
                {
                    var framed = encoding.Encode(payload, reusable: payload);
                    bytes = framed;
                    indivisible &= framed.Length > 1;
                    if (!ReferenceEquals(framed, payload) || !encoding.CanInterrupt(payload, 0, framed.Length))
                        framing = encoding;
                }
                if (SendingWire is SshSessionWire ssh)
                {
                    progress ??= new(bytes.Length);
                    definite = await ssh.WriteChannelAsync(bytes, completion ?? token, progress, onFirstSubmission, cutoff).ConfigureAwait(false);
                }
                else
                {
                    int end = bytes.Length;
                    bool stopping = false;
                    while (definite < end)
                    {
                        // Only a confirmed write can reach this boundary. Never replay an interrupted I/O.
                        (completion ?? token).ThrowIfCancellationRequested();
                        if (!stopping && cutoff?.IsStopped() == true)
                        {
                            end = WriteLimit(definite, bytes.Length, WireCutoff(definite, cutoff, framing, payload), true);
                            stopping = true;
                            if (definite == end) break;
                        }
                        int count;
                        try
                        {
                            count = await BeginWrite(bytes[definite..end], stopping ? completion ?? token : token,
                                definite == 0 ? onFirstSubmission : null, out write,
                                stopping || cutoff is null ? default : cutoff.Stop).ConfigureAwait(false);
                        }
                        catch (WriteNotIssuedException) when (!stopping &&
                            !(completion ?? token).IsCancellationRequested && cutoff?.IsStopped() == true)
                        {
                            // Recompute the end from the accepted prefix. Only an
                            // already started unit may still need its final bytes.
                            write = default;
                            continue;
                        }
                        ConfirmWrite(count, ref write, ref definite);
                        if (onConfirmed is not null && definite < bytes.Length)
                            await onConfirmed(framing?.PayloadPrefix(payload, definite) ?? definite).ConfigureAwait(false);
                    }
                }
                if (definite == bytes.Length)
                    return new(TransportSubmission.Submitted, payload?.Length ?? bytes.Length, null, progress?.State);
                int confirmed = framing?.PayloadPrefix(payload, definite) ?? definite;
                if (confirmed > 0 && cutoff?.ClosePrefix is { } close)
                {
                    try
                    {
                        byte[] suffix = close(confirmed);
                        if (suffix.Length != 0)
                            await SendingWire.WriteAsync(mode?.Encode(suffix) ?? suffix, completion ?? token).ConfigureAwait(false);
                    }
                    catch (Exception error) when (IsSubmissionFailure(error) || error is InvalidOperationException)
                    {
                        return new(TransportSubmission.Partial, confirmed, new InputEncodingResetException(error), progress?.State);
                    }
                }
                return new(confirmed == 0 ? TransportSubmission.NotIssued : TransportSubmission.Partial,
                    confirmed, new OperationCanceledException(cutoff!.Token), progress?.State, PrefixClosed: true);
            }
            catch (Exception error)
            {
                // A channel write can commit several packets before its await fails.
                // Consult the settled cursor before releasing the writer.
                var sshState = progress?.State;
                definite = sshState?.DefiniteBytes ?? definite;
                int pending = write.Failure(definite, error, sshState).Pending;
                if (negotiationTurn is not null && (Progress.CanSubmit || pending != 0 || definite != 0))
                    StopSubmissionAfterFailure(error);
                if (!Reusable(definite, bytes.Length, pending, indivisible,
                        !IncompleteFrame(framing, payload, definite),
                        framing?.CanInterrupt(payload, definite, pending) ?? true))
                    AbortUnsafeWrite(indivisible ? error : null);
                throw;
            }
            finally { writer.Release(); }
        }
        catch (Exception error) when (IsSubmissionFailure(error))
        {
            if (progress is not null)
            {
                progress.Settle();
                SshSendState state = progress.State;
                var failure = write.Failure(state.DefiniteBytes, error, state);
                return new(failure.Status, state.DefiniteBytes, error, state, PendingBytes: failure.Pending);
            }
            var outcome = write.Failure(definite, error);
            int confirmed = framing?.PayloadPrefix(payload, definite) ?? definite;
            return new(outcome.Status, confirmed, error, PendingBytes: outcome.Pending)
            {
                IncompleteFrame = IncompleteFrame(framing, payload, definite)
            };
        }
        finally { progress?.Settle(); }
    }

    private void AbortUnsafeWrite(Exception? error = null)
    {
        // Close can wake a pending read with cancellation, disposal or EOF.
        // Preserve the original write failure before making that observable.
        if (error is not (null or OperationCanceledException or TransportClosedException))
            Interlocked.CompareExchange(ref deliveryFailure, error, null);
        if (abortSession is not null) abortSession();
        else _ = DisconnectAsync();
    }

    private static bool IsSubmissionFailure(Exception error) => error is IOException or SocketException or
        OperationCanceledException or ObjectDisposedException or SerialBreakInProgressException or InvalidDataException or
        System.Security.Cryptography.CryptographicException;

    // Confirmed wire progress and a complete payload boundary are independent.
    private static bool IncompleteFrame(TelnetProtocol.InputFraming? framing, byte[]? payload, int definite) =>
        framing is { } mapping && !mapping.CanInterrupt(payload, definite, 0);

    private static int WireCutoff(int written, InputCutoff cutoff, TelnetProtocol.InputFraming? framing, byte[]? payload)
    {
        if (written == 0) return 0;
        if (framing is not { } mapping) return cutoff.BoundaryAtOrAfter(written);
        int raw = mapping.CompleteThrough(payload, written);
        return mapping.WirePrefix(payload, cutoff.BoundaryAtOrAfter(raw));
    }

    internal ValueTask<TransportSendResult> SubmitPayloadAsync(byte[] payload, CancellationToken token,
        Action? onFirstSubmission = null, InputCutoff? cutoff = null, CancellationToken? completion = null,
        Func<int, ValueTask>? onConfirmed = null, bool singleOperation = false)
    {
        return SubmitAsync(payload, token, null, onFirstSubmission, payload: IsTelnet ? payload : null,
            cutoff: cutoff, completion: completion, onConfirmed: onConfirmed,
            indivisible: singleOperation && (IsTelnet || payload.Length > 1));
    }

    internal async ValueTask WriteAsync(ReadOnlyMemory<byte> bytes, CancellationToken token)
    {
        var outcome = await SubmitPreparedAsync(bytes, token).ConfigureAwait(false);
        if (outcome.Error is { } error) ExceptionDispatchInfo.Throw(error);
    }

    internal async ValueTask<int> WriteBoundedPayloadAsync(byte[] payload, int[] encodedEnds,
        CancellationToken lifetime, InputStop inputStop, Func<int, byte[]>? codecClose = null,
        Action? onFirstSubmission = null, CancellationToken beforeFirstSubmission = default, bool secret = false,
        Action? onQueued = null, Func<int, ValueTask>? onConfirmed = null)
    {
        var stop = inputStop.Token;
        using var waiting = beforeFirstSubmission.CanBeCanceled
            ? CancellationTokenSource.CreateLinkedTokenSource(lifetime, stop, beforeFirstSubmission)
            : CancellationTokenSource.CreateLinkedTokenSource(lifetime, stop);
        TelnetProtocol.InputFraming? framing;
        try
        {
            Task acquisition = ReservePayloadWriter(waiting.Token, out framing);
            if (!acquisition.IsCompleted) onQueued?.Invoke();
            await acquisition.ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (stop.IsCancellationRequested && !lifetime.IsCancellationRequested) { return 0; }
        catch (OperationCanceledException error) when (lifetime.IsCancellationRequested)
        { throw new PasteWriteException(error, 0, TransportSubmission.NotIssued); }
        int definite = 0;

        SshSendProgress? progress = null;
        WriteRequest write = default;
        byte[] framed = payload;
        bool resetting = false;
        try
        {
            int submitted;
            if (SendingWire is SshSessionWire ssh)
            {
                progress = new(payload.Length);
                submitted = await ssh.WriteBoundedPayloadAsync(payload, encodedEnds, lifetime, stop, progress,
                    onFirstSubmission, beforeFirstSubmission, () => inputStop.IsRequested)
                    .ConfigureAwait(false);
            }
            else
            {
                int[] wireEnds = encodedEnds;
                if (framing is { } encoding)
                {
                    wireEnds = encodedEnds.ToArray();
                    framed = encoding.Encode(payload, wireEnds);
                }
                int complete = 0;
                while (definite < framed.Length)
                {
                    lifetime.ThrowIfCancellationRequested();
                    bool boundary = complete == 0 ? definite == 0 : wireEnds[complete - 1] == definite;
                    int end = WriteLimit(definite, framed.Length, boundary ? definite : wireEnds[complete],
                        inputStop.IsRequested);
                    if (end == definite) break;
                    if (definite == 0) beforeFirstSubmission.ThrowIfCancellationRequested();
                    int count;
                    try
                    {
                        count = await BeginWrite(framed.AsMemory(definite, end - definite), lifetime,
                            definite == 0 ? onFirstSubmission : null, out write,
                            boundary ? inputStop : default).ConfigureAwait(false);
                    }
                    catch (WriteNotIssuedException) when (boundary &&
                        inputStop.IsRequested && !lifetime.IsCancellationRequested)
                    {
                        write = default;
                        break;
                    }
                    ConfirmWrite(count, ref write, ref definite);
                    while (complete < wireEnds.Length && wireEnds[complete] <= definite) complete++;
                    if (onConfirmed is not null && definite < framed.Length && complete > 0)
                        await onConfirmed(encodedEnds[complete - 1]).ConfigureAwait(false);
                }
                submitted = complete == 0 ? 0 : encodedEnds[complete - 1];
            }
            if (submitted > 0 && submitted < payload.Length && codecClose is not null)
            {
                byte[] suffix = codecClose(submitted);
                if (suffix.Length != 0)
                {
                    resetting = true;
                    write = new(suffix.Length);
                    await SendingWire.WriteAsync(framing?.Encode(suffix) ?? suffix, lifetime).ConfigureAwait(false);
                }
            }
            return submitted;
        }
        catch (Exception error) when (IsSubmissionFailure(error))
        {
            SshSendState? ssh = progress?.State;
            definite = ssh?.DefiniteBytes ?? definite;
            var failure = write.Failure(definite, error, ssh);
            int pending = failure.Pending;
            if (!resetting && !Reusable(definite, framed.Length, pending, false,
                    !IncompleteFrame(framing, payload, definite),
                    framing?.CanInterrupt(payload, definite, pending) ?? true))
                AbortUnsafeWrite();
            bool cancelledBeforeWrite = pending == 0 && ssh is null && error is OperationCanceledException;
            throw new PasteWriteException(resetting ? new InputEncodingResetException(error) : error,
                framing?.PayloadPrefix(payload, definite) ?? definite,
                failure.Status,
                cancelledBeforeWrite ? TransportSubmission.NotIssued : null)
            {
                IncompleteFrame = IncompleteFrame(framing, payload, definite),
                PendingBytes = resetting ? 0 : pending
            };
        }
        finally
        {
            if (secret && !ReferenceEquals(framed, payload))
                System.Security.Cryptography.CryptographicOperations.ZeroMemory(framed);
            writer.Release();
        }
    }

    // The writer is held. A whole-message write has no progress report on
    // failure, so a Telnet escape sequence may still be open on the peer.
    private async ValueTask WriteControlUnitAsync(byte[] message, CancellationToken token, bool reply = false)
    {
        var connection = SendingWire;
        token.ThrowIfCancellationRequested();
        try { await connection.WriteAsync(message, token).ConfigureAwait(false); }
        catch (OperationCanceledException) when (reply && (IsTelnet || IsSerial) && token.IsCancellationRequested && Progress.CanSubmit)
        {
            var failure = SessionProtocolErrors.Connection(SessionProtocolError.TerminalReplyTimeout);
            AbortUnsafeWrite(failure);
            throw failure;
        }
        catch (Exception error) when (IsTelnet || IsSerial && error is not SerialBreakInProgressException)
        {
            AbortUnsafeWrite(error);
            throw;
        }
    }

    internal async Task WriteBatchAsync(IEnumerable<byte[]> messages, CancellationToken token)
    {
        using var control = IsSerial ? await EnterSerialControlAsync(token).ConfigureAwait(false) : default;
        await ReservePayloadWriter(token, out var framing).ConfigureAwait(false);
        try
        {
            foreach (byte[] message in messages)
                await WriteControlUnitAsync(framing?.Encode(message, reusable: message) ?? message, token, reply: true)
                    .ConfigureAwait(false);
        }
        finally { writer.Release(); }
    }

    private void StopSubmissionAfterFailure(Exception error)
    {
        // Finalizing the received prefix may wait for the terminal or a processing
        // slot. Keep receive ownership until it finishes, but close admission now.
        lock (lifecycle)
        {
            Interlocked.CompareExchange(ref deliveryFailure, error, null);
            StopSubmission();
        }
    }

    // Called under lifecycle, also checked by the driver after draining writes.
    private void StopSubmission()
    {
        if (wire is NativeSerialSessionWire serial) serial.StopSubmissions();
        Progress.Close();
    }

    internal Task DisconnectAsync()
    {
        if (wire is SshSessionWire ssh) ssh.StopInput();
        lock (lifecycle)
        {
            StopSubmission();
            return close ??= Task.Run(DisconnectCoreAsync);
        }
    }

    private async Task DisconnectCoreAsync()
    {
        try
        {
            await opening.CancelAsync().ConfigureAwait(false);
            if (start is { } startup)
            {
                try { await startup.ConfigureAwait(false); }
                catch (Exception) when (startup.IsFaulted || startup.IsCanceled) { }
            }
            if (Progress.DrainThroughClose && wire is SshSessionWire ssh)
            {
                try
                {
                    await ssh.DisconnectForDeliveryAsync().ConfigureAwait(false);
                    while (await ReceiveAsync(CancellationToken.None).ConfigureAwait(false) == ReceiveOutcome.Delivered) { }
                }
                finally
                {
                    await SealDeliveryAsync().ConfigureAwait(false);
                    await ssh.ReleaseReceiveAsync().ConfigureAwait(false);
                }
            }
            else
            {
                var connected = wire;
                Task deviceRelease = Task.Run(async () =>
                {
                    if (connected is not null) await connected.CloseAsync().ConfigureAwait(false);
                });
                await SealDeliveryAsync().ConfigureAwait(false);
                await deviceRelease.ConfigureAwait(false);
            }
        }
        finally
        {
            try { await lateOpenRelease.ConfigureAwait(false); }
            finally
            {
                await writer.WaitAsync().ConfigureAwait(false);
                writer.Release();
                await Volatile.Read(ref telnetControl).ConfigureAwait(false);
                await geometryWriter.WaitAsync().ConfigureAwait(false);
                geometryWriter.Release();
                opening.Dispose();
                if (Progress.Release()) actualRelease.TrySetResult();
                else actualRelease.TrySetException(new IOException("Transport released before the receive cutoff."));
            }
        }
    }

    private async Task SealDeliveryAsync()
    {
        await reader.WaitAsync().ConfigureAwait(false);
        try
        {
            Progress.Eof();
            receiveBuffer = [];
            lock (protocolGate)
            {
                if (telnet is { } protocol)
                {
                    try
                    {
                        if (Progress.ClaimTail()) finalTail = protocol.CompleteReceive(out finalProtocolError);
                        deliveryFailure ??= finalProtocolError;
                    }
                    finally
                    {
                        telnet = null;
                        protocol.Dispose();
                    }
                }
            }
            receiveMemory.Dispose();
            deliverySettled.TrySetResult();
        }
        finally { reader.Release(); }
    }
}
