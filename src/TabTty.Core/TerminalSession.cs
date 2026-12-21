using System.Net.Sockets;
using System.Text;

namespace TabTty.Core;

internal sealed class TerminalInputControlException(string? parameter)
    : ArgumentException("Terminal input contains a control character.", parameter);

internal sealed class TerminalInputSizeException(string? parameter)
    : ArgumentException("Terminal input exceeds the size limit.", parameter);

internal sealed class TerminalInputBudgetException()
    : ResourceLimitException("The terminal input budget reached its limit.");

public sealed partial class TerminalSession : IDisposable, IAsyncDisposable
{
    private static readonly UTF8Encoding StrictUtf8 = new(false, true);
    private static readonly SemaphoreSlim ProcessingSlots = new(4);
    // A newly visible viewport can start its snapshot while receive workers are saturated.
    private static readonly SemaphoreSlim ViewportSlot = new(1);
    private readonly SessionTransport transport;
    private readonly TerminalOutput terminal;
    private readonly ConnectionProfile profile;
    private readonly MacroRun? macro;
    private readonly TerminalEncoding transmitter;
    private readonly RecordingLifecycle recordings;
    private readonly SessionOrderGate state;
    private readonly SessionOrderGate manualInputOrder;
    private volatile bool ended;
    private bool terminalReleased;
    private volatile bool disconnected;
    private TaskCompletionSource? pasteCompletion;
    private bool pasteActive => Volatile.Read(ref pasteCompletion) is not null;
    private void EndPaste() => Interlocked.Exchange(ref pasteCompletion, null)?.TrySetResult();
    private volatile string echoPolicy;
    private bool hasReceivedOutput;
    private long receivedPayloadBytes;
    internal long ReceivedPayloadBytes => Interlocked.Read(ref receivedPayloadBytes);
    private System.Runtime.ExceptionServices.ExceptionDispatchInfo? replyFailure;
    private Task terminalReplies = Task.CompletedTask;
    private readonly object closeGate = new();
    private Task? transportClose;
    private string? recordingStartFailure;
    private System.Runtime.ExceptionServices.ExceptionDispatchInfo? receiveFinalizationFailure;
    private readonly ResourceQuota inputBytes = new(2 * 1024 * 1024, failure: static () => new TerminalInputBudgetException());
    private readonly ResourceQuota inputUnits = new(256, failure: static () => new InputQueueFullException());

    internal TerminalSession(ISessionWire? wire, ConnectionProfile profile, SessionRecording? recording, int defaultRetainedRows,
        (int Columns, int Rows)? initialGrid = null, MacroRun? macro = null, int initialRecordingPart = 1,
        ResourceQuota? terminalState = null)
    {
        this.profile = profile;
        state = new();
        manualInputOrder = new();
        this.macro = macro;
        echoPolicy = profile.LocalEcho;
        var grid = initialGrid ?? (80, 24);
        RetainedRows = profile.RetainedRows ?? defaultRetainedRows;
        terminal = new TerminalOutput(grid.Columns, RetainedRows, grid.Rows, profile.ReceiveEncoding,
            profile.ReceiveSevenBitKana, profile.AmbiguousWidth, terminalState);
        transmitter = new TerminalEncoding(profile.TransmitEncoding);

        recordings = new RecordingLifecycle(terminal, state, () => !ended && !disconnected, FinalizeReceive,
            RecordingStartFailed, macro, recording, initialRecordingPart);
        try
        {
            transport = new SessionTransport(wire, profile, grid, ConsumeTransportPayloadAsync, ApplyRemoteEchoAsync,
                ConsumeTransportEofAsync, receiveFailed: ReceiveFailedAsync, abortSession: Disconnect);
            terminal.Replies.Bind(inputUnits, inputBytes, transport.IsTelnet);
            recordings.Bind(profile);
        }
        catch
        {
            terminal.ReleaseNativeState();
            throw;
        }
        if (macro is not null)
        {
            terminal.ReceiveObserver = macro.ObserveReceive;
            macro.ObserveSession(this);
        }
    }

    public string DisplayName => profile.DisplayName;
    public int RetainedRows { get; }
    public bool ApplicationKeypad => terminal.ApplicationKeypad;
    public event Action? Bell
    {
        add => terminal.Bell += value;
        remove => terminal.Bell -= value;
    }
    public Guid? HighlightSetId => profile.HighlightSetId;
    public string? RecordingError => recordings.Failure;
    internal RecordingPartNotice[] DrainRecordingNotices() => recordings.DrainNotices();
    internal event Action? RecordingNoticesChanged
    {
        add => recordings.NoticesChanged += value;
        remove => recordings.NoticesChanged -= value;
    }
    internal string? RecordingStartFailure => Volatile.Read(ref recordingStartFailure);
    internal string SessionBackend => transport.SessionBackend;
    internal RecordingStatus RecordingStatus => recordings.Status;
    internal Task RecordingActualRelease => recordings.ActualRelease;
    internal TransportStatus TransportStatus => transport.Status;
    internal Task TransportActualRelease => transport.ActualRelease;
    internal event Action? InputSendQueued;
    public bool RecordsOutput => profile.RecordsOutput;
    internal bool IsSsh => transport.IsSsh;
    internal CredentialReference? ConfiguredSshPassword => IsSsh ? profile.SshPassword : null;
    public bool IsSerial => transport.IsSerial;
    public bool CanTransfer => SendDirectionAvailable && transport.IsSsh;

    public Task<SftpClient> OpenFileTransferAsync(CancellationToken cancellationToken = default)
    {
        EnsureConnected();
        return transport.OpenTransferAsync(profile.TransmitEncoding, cancellationToken);
    }

    public string FileTransferEndpoint => $"{profile.SshUsername}@{SshDestination.Parse(profile.Host, profile.Port)}";
    public TimeSpan FileTransferWait => TimeSpan.FromSeconds(profile.WaitSeconds);
    public bool IsTelnet => transport.IsTelnet;
    public bool SupportsEchoChange => profile.Type != "ssh";
    public string EchoPolicy => echoPolicy;
    public bool LocalEchoEnabled => LocalEcho;
    public bool CanSetDtr => transport.CanSetDtr;
    public bool CanSetRts => transport.CanSetRts;
    internal SshNegotiatedAlgorithms? SshAlgorithms => transport.SshAlgorithms;
    internal SshRemoteExit? SshExit => transport.SshExit;
    public string ConnectionDetails => IsSsh ? $"{SshAlgorithms}{SshExit}" :
        (profile.Type == "serial" ? profile.Serial.PortName : $"{profile.Host}:{profile.Port}");

    public static async Task<TerminalSession> ConnectAsync(string path, CancellationToken cancellationToken = default,
        SshInteraction? ssh = null, Action<ConnectionProfile>? opened = null, int defaultRetainedRows = 5000,
        Func<CancellationToken, Task<(int Columns, int Rows)>>? viewport = null)
        => await ConnectCoreAsync(path, cancellationToken, ssh, opened, defaultRetainedRows, viewport, null).ConfigureAwait(false);

    internal static Task<TerminalSession> ConnectReviewedAsync(string path, ConnectionProfile profile, MacroRun? macro,
        CancellationToken token, SshInteraction? ssh = null, Action<ConnectionProfile>? opened = null, int defaultRetainedRows = 5000,
        Func<CancellationToken, Task<(int Columns, int Rows)>>? viewport = null,
        Func<RecordingPreparation, Task<SessionRecording>>? prepareRecording = null,
        Action<TerminalSession>? retainReceiveFailure = null, TimeProvider? preparationClock = null) =>
        ConnectCoreAsync(path, token, ssh, opened, defaultRetainedRows, viewport, macro, profile,
            prepareRecording, retainReceiveFailure, preparationClock);

    private static async Task<TerminalSession> ConnectCoreAsync(string path, CancellationToken cancellationToken,
        SshInteraction? ssh, Action<ConnectionProfile>? opened, int defaultRetainedRows,
        Func<CancellationToken, Task<(int Columns, int Rows)>>? viewport, MacroRun? macro,
        ConnectionProfile? reviewed = null, Func<RecordingPreparation, Task<SessionRecording>>? prepareRecording = null,
        Action<TerminalSession>? retainReceiveFailure = null, TimeProvider? preparationClock = null)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(defaultRetainedRows, 100);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(defaultRetainedRows, 100_000);
        using var loadDeadline = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        loadDeadline.CancelAfter(TimeSpan.FromSeconds(30));
        ConnectionProfile profile;
        try { profile = reviewed ?? await ConnectionProfile.LoadAsync(path, loadDeadline.Token).ConfigureAwait(false); }
        catch (Exception error) when (macro is not null && !cancellationToken.IsCancellationRequested &&
            error is IOException or UnauthorizedAccessException or ArgumentException or InvalidDataException or
                System.Text.Json.JsonException or OperationCanceledException)
        { throw new MacroError(MacroErrorCode.ProfileLoad); }
        if (profile.HasPostConnectionMacro && macro is null)
            throw new InvalidOperationException("This connection cannot run the configured post-connection macro.");
        opened?.Invoke(profile);
        if (profile.Type == "ssh" && ssh is null)
            throw new InvalidOperationException("SSH requires host verification and authentication interaction.");
        SessionRecording? recording = null;
        try
        {
            if (profile.RecordsOutput)
            {
                var budget = new RecordingPreparation(cancellationToken, preparationClock ?? TimeProvider.System);
                recording = await (prepareRecording?.Invoke(budget) ?? budget.OpenAsync(token =>
                    SessionRecording.Open(path, profile, macro?.RecordingMacroName, token: token))).ConfigureAwait(false);
            }
        }
        catch (Exception error) when (!cancellationToken.IsCancellationRequested && error is
            (IOException or UnauthorizedAccessException or ArgumentException or InvalidDataException or NotSupportedException or
             OperationCanceledException or FormatException))
        { throw new RecordingStartException(error.Message, error); }

        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        deadline.CancelAfter(TimeSpan.FromSeconds(profile.WaitSeconds));
        TerminalSession? session = null;
        (int Columns, int Rows) grid = (80, 24);
        try
        {
            if (profile.Type != "ssh") grid = await GetGridAsync(deadline.Token).ConfigureAwait(false);
            session = new TerminalSession(null, profile, recording, defaultRetainedRows, grid, macro);
            await session.transport.StartAsync(deadline.Token, ssh, GetSshGridAsync, ConsumeStartupAsync, cancellationToken)
                .ConfigureAwait(false);
            cancellationToken.ThrowIfCancellationRequested();
            if (profile.Type == "ssh")
            {
                using var replyDeadline = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
                replyDeadline.CancelAfter(TimeSpan.FromSeconds(profile.WaitSeconds));
                var pty = grid;
                var latest = await GetSshGridAsync(replyDeadline.Token).ConfigureAwait(false);
                cancellationToken.ThrowIfCancellationRequested();
                session.EnsureSshStartupActive();
                if (latest != pty)
                {
                    var geometry = session.transport.CommitGeometry(latest.Columns, latest.Rows);
                    var result = await session.transport.ApplyGeometryAsync(geometry, replyDeadline.Token).ConfigureAwait(false);
                    if (result.Error is { } error) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(error);
                }
                // Admit startup replies before the first key. The receive consumer
                // must be free to return channel credit while writes await the peer.
                cancellationToken.ThrowIfCancellationRequested();
                session.EnsureSshStartupActive();
                session.QueueRepliesAfterConsumption();
                session.EnsureSshStartupActive();
            }
            if (session.RecordingStartFailure is { } failure) throw new RecordingStartException(failure);
            return session;
        }
        catch (Exception exception)
        {
            if (session is not null)
            {
                bool receiveFailure = exception is ReceiveConverterInitializationException;
                if (receiveFailure) session.FailTerminalOperation(exception);
                else if (exception is ResourceLimitException) session.recordings.MarkIncomplete(RecordingFailure.FromReceive(exception));
                try
                {
                    if (macro is not null) await session.ReleaseMacroObservationsAsync(macro).ConfigureAwait(false);
                    await session.DisposeAsync().ConfigureAwait(false);
                }
                finally
                {
                    if ((receiveFailure || session.hasReceivedOutput) && retainReceiveFailure is not null) retainReceiveFailure(session);
                    else await session.ReleaseRetainedOutputAsync().ConfigureAwait(false);
                }
            }
            else if (recording is not null) await recording.FinishAsync().ConfigureAwait(false);
            if (session?.RecordingStartFailure is { } failure && exception is not RecordingStartException)
                throw new RecordingStartException(failure, exception);
            throw;
        }

        async Task ConsumeStartupAsync(TerminalReceiveSource source, byte[] bytes, CancellationToken token)
        {
            var owner = session!;
            await owner.state.WaitAsync(token).ConfigureAwait(false);
            try { await owner.ProcessPayloadAsync(source, bytes, token).ConfigureAwait(false); }
            finally { owner.state.Release(); }
        }

        async Task<(int Columns, int Rows)> GetSshGridAsync(CancellationToken token)
        {
            var prior = grid;
            var next = await GetGridAsync(token).ConfigureAwait(false);
            if (next != prior)
            {
                var owner = session!;
                await owner.state.WaitAsync(token).ConfigureAwait(false);
                try
                {
                    await ProcessBatchAsync(() => owner.recordings.Resize(next.Columns, next.Rows), token).ConfigureAwait(false);
                }
                finally { owner.state.Release(); }
            }
            return next;
        }

        async Task<(int Columns, int Rows)> GetGridAsync(CancellationToken token)
        {
            if (viewport is null) return grid;
            var requested = await viewport(token).WaitAsync(token).ConfigureAwait(false);
            grid = (Math.Clamp(requested.Columns, 2, 1024),
                Math.Clamp(requested.Rows, 1, Math.Min(512, profile.RetainedRows ?? defaultRetainedRows)));
            return grid;
        }
    }

    // One receive consumer owns the transport read buffer. Sends may run concurrently.
    public async Task<IReadOnlyList<string>?> ReadOutputAsync(CancellationToken cancellationToken = default)
    {
        if (!await ProcessOutputAsync(cancellationToken).ConfigureAwait(false)) return null;
        return await GetOutputAsync(cancellationToken).ConfigureAwait(false);
    }

    public Task<bool> ProcessOutputAsync(CancellationToken cancellationToken = default) =>
        ProcessOutputAsync(cancellationToken, waitForRecording: true);

    private async Task<bool> ProcessOutputAsync(CancellationToken cancellationToken, bool waitForRecording)
    {
        if (ended) return false;
        try
        {
            var outcome = await transport.ReceiveAsync(cancellationToken).ConfigureAwait(false);
            // A direct reader may open the completed log immediately after EOF.
            if (outcome == ReceiveOutcome.Completed && waitForRecording && !transport.CanSendAfterEof &&
                recordings.Status.Disposition == RecordingDisposition.Saving)
                await recordings.ActualRelease.WaitAsync(cancellationToken).ConfigureAwait(false);
            return outcome != ReceiveOutcome.Ended;
        }
        catch (Exception exception) when (exception is ResourceLimitException or NativeTerminalExecutionException)
        {
            await state.WaitAsync().ConfigureAwait(false);
            try { if (!ended) FailTerminalOperation(exception); }
            finally { state.Release(); }
            throw;
        }
    }

    private Task ConsumeTransportPayloadAsync(TerminalReceiveSource source, byte[] payload, CancellationToken token) =>
        ConsumeTransportReceiveAsync(source, payload, token);

    private async Task ApplyRemoteEchoAsync(bool enabled, CancellationToken token)
    {
        await state.WaitAsync(token).ConfigureAwait(false);
        try { if (!ended) transport.Progress.SetRemoteEcho(enabled); }
        finally { state.Release(); }
    }

    private Task ConsumeTransportEofAsync(byte[] tail, CancellationToken token) =>
        ConsumeTransportReceiveAsync(null, tail, token);

    private Task ReceiveFailedAsync(byte[] prefix, Exception error) =>
        ConsumeTransportReceiveAsync(null, prefix, CancellationToken.None, error);

    private async Task ConsumeTransportReceiveAsync(TerminalReceiveSource? source, byte[] bytes, CancellationToken token,
        Exception? receiveLoss = null)
    {
        await state.WaitAsync(token).ConfigureAwait(false);
        try
        {
            if (ended) return;
            if (source is { } origin)
            {
                manualInputOrder.BeginReceive();
                try
                {
                    await ProcessPayloadAsync(origin, bytes, token).ConfigureAwait(false);
                    QueueRepliesAfterConsumption();
                }
                finally { manualInputOrder.EndReceive(); }
            }
            else
            {
                recordings.ReceiveEnding();
                await ProcessBatchAsync(() => CompleteReceive(bytes,
                    keepInterval: receiveLoss is null && transport.CanSendAfterEof && !disconnected, receiveLoss),
                    token).ConfigureAwait(false);
                ended = true;
                SignalAiActivity();
            }
        }
        catch (Exception exception) when (exception is ResourceLimitException or NativeTerminalExecutionException)
        {
            FailTerminalOperation(exception);
            throw;
        }
        finally { state.Release(); }
    }

    private void CompleteReceive(byte[] tail, bool keepInterval, Exception? failure = null)
    {
        Receive(TerminalReceiveSource.Data, tail);
        recordings.CompleteReceive(keepInterval, failure);
        terminal.ReceiveObserver?.Invoke(new(TerminalReceiveEventKind.Eof));
    }

    // The receive operation holds the state grant until all replies are admitted.
    private void QueueRepliesAfterConsumption()
    {
        if (!terminal.Replies.HasPending) return;
        var replies = terminal.Replies.Claim(() => !pasteActive && !disconnected);
        if (replies is null) return;
        var delivery = DeliverRepliesAsync(replies);
        if (!IsSsh) Volatile.Write(ref terminalReplies, delivery);
    }

    private async Task DeliverRepliesAsync(TerminalReplyQueue.Batch replies)
    {
        using (var deadline = PasteWriteDeadline(CancellationToken.None))
        {
            try
            {
                await WriteOrderedRepliesAsync(replies, deadline.Token).ConfigureAwait(false);
            }
            catch (Exception problem) when (problem is IOException or SocketException or OperationCanceledException or ObjectDisposedException)
            {
                if (!disconnected) Disconnect();
            }
            catch (SerialBreakInProgressException) { } // A line controlled outside the session refused this write.
        }
    }

    internal async Task ProcessPayloadAsync(TerminalReceiveSource source, byte[] payload, CancellationToken token)
    {
        const int batchBytes = TerminalOutput.ReceiveBatchBytes;
        for (int offset = 0; offset < payload.Length; offset += batchBytes)
        {
            byte[] batch = payload.Length <= batchBytes ? payload : payload.AsSpan(offset, Math.Min(batchBytes, payload.Length - offset)).ToArray();
            await ProcessBatchAsync(() => Receive(source, batch, token), token).ConfigureAwait(false);
        }
    }

    private static async Task ProcessBatchAsync(Action process, CancellationToken token, SemaphoreSlim? slots = null)
    {
        slots ??= ProcessingSlots;
        await slots.WaitAsync(token).ConfigureAwait(false);
        try { await Task.Run(process, token).ConfigureAwait(false); }
        finally { slots.Release(); }
    }

    private void Receive(TerminalReceiveSource source, byte[] payload, CancellationToken token = default)
    {
        recordings.Receive(source, payload, token);
        Interlocked.Add(ref receivedPayloadBytes, payload.Length);
        // A later batch can fail, or the first output can arrive during the final drain.
        if (payload.Length != 0) hasReceivedOutput = true;
        terminal.ReceiveObserver?.Invoke(new(TerminalReceiveEventKind.Batch));
        if (payload.Length != 0) SignalAiActivity();
    }

    private void Echo(ReadOnlySpan<byte> payload, ResourceReservation? prepaid = null)
    {
        try
        {
            recordings.Echo(payload, prepaid);
        }
        catch (Exception exception) when (exception is ResourceLimitException or NativeTerminalExecutionException)
        {
            FailTerminalOperation(exception);
            throw;
        }
        SignalAiActivity();
    }

    private void FailTerminalOperation(Exception exception)
    {
        ended = true;
        recordings.MarkIncomplete(RecordingFailure.FromReceive(exception));
        Disconnect();
    }

    // The second viewport measurement and the UI dispatch can both yield to CLOSE.
    internal void EnsureSshStartupActive()
    {
        if (!IsSsh) return;
        if (RecordingStartFailure is { } failure) throw new RecordingStartException(failure);
        Volatile.Read(ref replyFailure)?.Throw();
        if (transport.PeerCloseFailure is { } error)
            System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(error);
        if (disconnected || !transport.Status.Ready || transport.PeerClosed.IsCompleted)
            throw SessionProtocolErrors.Connection(SessionProtocolError.SshChannelClosed);
    }

    internal async Task ReceiveUntilClosedAsync(Action updated, CancellationToken token)
    {
        // A directional connection drains accepted input through peer close
        // even if the view has already stopped accepting new operations.
        var readLifetime = transport.Progress.DrainThroughClose ? CancellationToken.None : token;
        // Let the owner drain replies and dispose the transport while DisposeAsync
        // independently joins the recording writer.
        while (await ProcessOutputAsync(readLifetime, waitForRecording: false).ConfigureAwait(false))
            updated();
        await WaitForTerminalPeerCloseAsync(token).ConfigureAwait(false);
    }

    internal async Task WaitForTerminalPeerCloseAsync(CancellationToken token)
    {
        if (!transport.Progress.DrainThroughClose)
        {
            await Volatile.Read(ref terminalReplies).WaitAsync(token).ConfigureAwait(false);
            await transport.CompleteControlWritesAsync(token).ConfigureAwait(false);
            Volatile.Read(ref replyFailure)?.Throw();
            if (HasExternalMacro)
                await Task.Delay(Timeout.Infinite, token).ConfigureAwait(false);
            else if (macro is not null)
                await macro.Completion.WaitAsync(token).ConfigureAwait(false);
            return;
        }
        await transport.PeerClosed.WaitAsync(token).ConfigureAwait(false);
        Volatile.Read(ref replyFailure)?.Throw();
        if (!HasExternalMacro && transport.PeerCloseFailure is { } failure)
            throw new IOException(failure.Message, failure);
    }

    private async Task WriteOrderedRepliesAsync(TerminalReplyQueue.Batch replies, CancellationToken token,
        bool deferred = false)
    {
        using var reservation = replies;
        bool entered = false;
        try
        {
            await replies.EnterAsync(manualInputOrder, token).ConfigureAwait(false);
            entered = true;
            if (disconnected) throw new TransportClosedException();
            // Each waiting reply occupies a slot. The sole ordered writer submits
            // one indivisible batch and retains the full byte charge until completion.
            replies.BeginWrite();
            await transport.WriteBatchAsync(replies.Replies, token).ConfigureAwait(false);
        }
        catch (IOException error) when (IsSsh && SessionProtocolErrors.Code(error) == SessionProtocolError.SshChannelClosed)
        {
            // Final buffered output can request a reply after CLOSE. The
            // channel rejected it before submission and still owns shutdown.
        }
        catch (Exception error) when (error is not SerialBreakInProgressException)
        {
            // A queued reply has no awaiting sender. Telnet may already have
            // invalidated input under the writer grant after a partial send.
            if (!deferred && (IsSsh && !disconnected || (IsTelnet || IsSerial) && error is not TransportClosedException))
                Interlocked.CompareExchange(ref replyFailure,
                    System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(error), null);
            // An incomplete control sequence can consume the next key. Invalidate
            // the generation before transferring the grant to a waiting writer.
            Disconnect();
            throw;
        }
        finally { if (entered) manualInputOrder.Release(); }
    }

    public async Task SendBreakAsync(CancellationToken cancellationToken = default)
    {
        EnsureManualInput();
        if (transport.IsSerial)
        {
            using var unit = inputUnits.Reserve(1);
            EnsureManualInput();
            await transport.SendSerialBreakAsync(cancellationToken).ConfigureAwait(false);
        }
        else
            await SendTelnetCommandAsync(isBreak: true, cancellationToken).ConfigureAwait(false);
    }

    public Task SendAreYouThereAsync(CancellationToken cancellationToken = default) =>
        SendTelnetCommandAsync(isBreak: false, cancellationToken);

    private readonly ReportedMouse manualMouseButtons = new();

    // Register the input operation while holding the same state grant that
    // admits a paste. Earlier registrants keep their turn after paste admission.
    private enum DuringPaste { Reject, Ignore, WaitForRelease }

    private async Task<bool> EnterOrderedInputAsync(CancellationToken token, DuringPaste policy = DuringPaste.Reject)
    {
        while (true)
        {
            Task wait;
            bool ordered;
            await state.WaitAsync(token).ConfigureAwait(false);
            try
            {
                var paste = Volatile.Read(ref pasteCompletion);
                if (disconnected) throw new TransportClosedException();
                ordered = paste is null;
                if (paste is null) wait = manualInputOrder.WaitAsync(token);
                else if (policy == DuringPaste.Ignore) return false;
                else if (policy == DuringPaste.WaitForRelease) wait = paste.Task.WaitAsync(token);
                else throw new InvalidOperationException("A paste is in progress.");
            }
            finally { state.Release(); }
            await wait.ConfigureAwait(false);
            if (ordered) return true;
            // Recheck the active paste under state before joining the ordered writer.
        }
    }

    public Task SendMouseAsync(TerminalMouseInput input, CancellationToken cancellationToken = default) =>
        DeliverMouseAsync(input, cancellationToken, null);

    internal async Task ReleaseManualMouseAsync(CancellationToken token, Action<TransportSendResult> record)
    {
        foreach (var press in manualMouseButtons.Held())
            await DeliverMouseAsync(press with { Release = true }, token, record).ConfigureAwait(false);
    }

    internal async Task DeliverMouseAsync(TerminalMouseInput input, CancellationToken cancellationToken,
        Action<TransportSendResult>? recordSubmission)
    {
        // The mouse pump retains the release in its bounded queue until a slot opens.
        // Retry admission only, never a write whose outcome may be uncertain.
        bool release = input.Release && input.Button is >= 0 and < 3;
        using var unit = release
            ? await inputUnits.ReserveUnitWhenAvailableAsync(cancellationToken).ConfigureAwait(false)
            : inputUnits.Reserve(1);
        var policy = release ? DuringPaste.WaitForRelease : DuringPaste.Ignore;
        if (!await EnterOrderedInputAsync(cancellationToken, policy).ConfigureAwait(false)) return;
        try
        {
            TerminalMouseReport report;
            ValueTask<TransportSendResult> submission;
            var previous = manualMouseButtons.Find(input.Button);
            using var control = IsSerial && input.Release && previous.HasValue
                ? await transport.EnterSerialControlAsync(cancellationToken).ConfigureAwait(false) : default;
            TerminalMouseMode mode;
            await state.WaitAsync(cancellationToken).ConfigureAwait(false);
            try
            {
                EnsureConnected();
                if (IsMacroOwned || HasAiInputOwner) return;
                mode = terminal.MouseMode;
                if (!manualMouseButtons.Allows(input, mode)) return;
                report = terminal.PlanMouse(input, previous);
                if (report.Payload.Length == 0) return;
                submission = SubmitMouseReportAsync(report, cancellationToken);
            }
            finally { state.Release(); }
            var result = await submission.ConfigureAwait(false);
            manualMouseButtons.Complete(report.Effective, mode, result.Status);
            recordSubmission?.Invoke(result);
            if (result.Error is { } error) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(error);
        }
        catch (TransportAdmissionRejectedException)
        {
            // A changed tracking generation retires its presses and releases.
        }
        finally { manualInputOrder.Release(); }
    }

    // Plan under state, then validate again at the first physical write.
    // A mode disabled and re-enabled during the wait is a new gesture.
    private void RequireMouseGeneration(int generation)
    {
        if (terminal.MouseMode.Generation != generation)
            throw new MouseTrackingChangedException();
    }

    internal sealed class MouseTrackingChangedException() :
        TransportAdmissionRejectedException("Mouse tracking changed before submission.");

    private sealed class MouseGridChangedException() :
        TransportAdmissionRejectedException("The target grid changed before mouse submission.");

    private async ValueTask<TransportSendResult> SubmitMouseReportAsync(TerminalMouseReport report,
        CancellationToken token, PreparedInput? request = null, CancellationToken? completion = null)
    {
        var original = report.Effective;
        while (true)
        {
            try
            {
                int length = report.Payload.Length;
                InputCutoff? cutoff = completion.HasValue
                    ? new(new(token), offset => offset == 0 ? 0 : length, null)
                    : null;
                return await transport.SubmitPayloadAsync(report.Payload, token, () =>
                {
                    RequireMouseGeneration(original.Generation);
                    if (report.Effective.Column >= terminal.AiColumns || report.Effective.Row >= terminal.AiRows)
                        throw new MouseGridChangedException();
                    request?.MarkWriteStarted();
                }, cutoff, completion, singleOperation: true).ConfigureAwait(false);
            }
            catch (MouseGridChangedException)
            {
                // No byte was issued. Keep the input turn while the encoder
                // bounds a matching release or skips a now out-of-grid press.
                await state.WaitAsync(token).ConfigureAwait(false);
                try
                {
                    EnsureConnected();
                    RequireMouseGeneration(original.Generation);
                    report = terminal.PlanMouse(original, original.Release ? original : null);
                    if (report.Payload.Length == 0) return new(TransportSubmission.NotIssued, 0, null);
                    request?.SetMouseReport(report.Effective);
                }
                finally { state.Release(); }
            }
        }
    }

    private async Task SendTelnetCommandAsync(bool isBreak, CancellationToken cancellationToken)
    {
        using var unit = inputUnits.Reserve(1);
        ValueTask notification;
        await state.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            EnsureConnected();
            EnsureManualInput();
            if (pasteActive) throw new InvalidOperationException("A paste is in progress.");
            notification = transport.TelnetCommandAsync(isBreak, cancellationToken);
        }
        finally { state.Release(); }
        await notification.ConfigureAwait(false);
    }

    public void SetSerialLine(bool dtr, bool enabled)
    {
        using var unit = inputUnits.Reserve(1);
        EnsureManualInput();
        transport.SetSerialLine(dtr, enabled);
    }

    private bool LocalEcho => transport.Progress.LocalEcho(echoPolicy, IsTelnet);

    public async Task SetLocalEchoAsync(string policy, CancellationToken cancellationToken = default)
    {
        if (policy != "off" && (profile.Type == "ssh" ||
            (profile.Type == "telnet" ? policy != "followRemote" : policy != "on")))
            throw new ArgumentException("Unsupported local echo policy.", nameof(policy));
        await state.WaitAsync(cancellationToken).ConfigureAwait(false);
        try { EnsureConnected(); echoPolicy = policy; }
        finally { state.Release(); }
    }

    private static void ValidateTransmitText(string text, string? parameter)
    {
        const int maxSourceUnits = 1_048_576;
        if (text.Length > maxSourceUnits) throw new TerminalInputSizeException(parameter);
        if (text.Any(char.IsControl)) throw new TerminalInputControlException(parameter);
    }

    private static int EchoByteCount(string text)
    {
        try { return StrictUtf8.GetByteCount(text); }
        catch (EncoderFallbackException)
        {
            throw SessionProtocolErrors.EncodingFailure(SessionProtocolError.TerminalInputEncoding);
        }
    }

    private Task SendTextCoreAsync(string text, CancellationToken cancellationToken, bool altPrefix,
        Action<TransportSendResult>? recordSubmission)
    {
        ValidateTransmitText(text, nameof(text));
        if (transmitter.IsUtf8)
        {
            int size = NativeTerminalCore.CheckUtf8Input(text);
            var memory = inputBytes.Reserve(size + (altPrefix ? size + 1L : 0L));
            try
            {
                var (payload, echo) = NativeTerminalCore.InputText(text, NativeTerminalCore.PrepareUtf8Input(text, size), altPrefix, true);
                return SendAsync(() => (payload, echo), cancellationToken, memory,
                    payloadAlreadyCharged: true, text: text, altPrefix: altPrefix, recordSubmission: recordSubmission);
            }
            catch { memory.Dispose(); throw; }
        }
        var echoMemory = inputBytes.Reserve(EchoByteCount(text));
        try { return SendAsync(() =>
        {
            byte[] encoded = EncodeText(text);
            return NativeTerminalCore.InputText(text, encoded, altPrefix, false);
        }, cancellationToken, echoMemory, text: text, altPrefix: altPrefix, recordSubmission: recordSubmission); }
        catch { echoMemory.Dispose(); throw; }
    }

    internal Task DeliverInputAsync(TerminalInput input, CancellationToken token = default) =>
        DeliverInputAsync(input, token, null);

    internal Task DeliverInputAsync(TerminalInput input, CancellationToken token, Action<TransportSendResult>? recordSubmission) =>
        input.Kind == TerminalInputKind.Text
            ? SendTextCoreAsync(input.Text, token, input.Alt, recordSubmission)
            : SendAsync(() => EncodeOperation(input), token, recordSubmission: recordSubmission);

    public async Task ValidatePasteAsync(TerminalPaste paste, CancellationToken cancellationToken = default)
    {
        using var unit = inputUnits.Reserve(1);
        using var preflight = ReservePasteWork(paste);
        await state.WaitAsync(cancellationToken).ConfigureAwait(false);
        try { EnsureConnected(); }
        finally { state.Release(); }
        await Task.Run(() => PreflightPasteText(paste, 0, 0, cancellationToken), cancellationToken).ConfigureAwait(false);
    }

    public async Task<bool> SendPasteAsync(TerminalPaste paste, int characterDelay, int lineDelay,
        CancellationToken stopToken = default, CancellationToken cancellationToken = default,
        IProgress<int>? progress = null)
    {
        using var unit = inputUnits.Reserve(1);
        using var memory = ReservePasteWork(paste);
        var delivery = new PasteDelivery();
        try
        {
            return await SendReservedPasteAsync(paste, characterDelay, lineDelay, stopToken, cancellationToken, progress,
                delivery: delivery).ConfigureAwait(false);
        }
        catch (PasteWriteException failure)
        {
            failure.ConfirmedPayloadBytes = delivery.DefinitePayloadBytes;
            throw;
        }
    }

    private const int PasteReservationSize = 64 * 1024;

    private IDisposable ReservePasteWork(TerminalPaste paste)
    {
        var session = inputBytes.Reserve(PasteReservationSize);
        IDisposable? source = null;
        try
        {
            source = paste.HoldSource();
            return new PasteWork(session, ApplicationResources.TerminalState.Reserve(PasteReservationSize), source);
        }
        catch
        {
            source?.Dispose();
            session.Dispose();
            throw;
        }
    }

    private sealed class PasteWork(ResourceReservation session, ResourceReservation application, IDisposable source) : IDisposable
    {
        public void Dispose()
        {
            application.Dispose();
            session.Dispose();
            source.Dispose();
        }
    }

    private async Task<bool> SendReservedPasteAsync(TerminalPaste paste, int characterDelay, int lineDelay,
        CancellationToken stopToken, CancellationToken cancellationToken, IProgress<int>? progress,
        bool preflightComplete = false, AiInputAttempt? ai = null, bool framePaste = true, PasteAdmission? admission = null,
        PasteDelivery? delivery = null)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(characterDelay);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(characterDelay, 10_000);
        ArgumentOutOfRangeException.ThrowIfNegative(lineDelay);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(lineDelay, 10_000);
        if (paste.CharacterCount == 0)
        {
            if (admission is null) return true;
            admission.CheckCommit = () => AcceptsInput && !cancellationToken.IsCancellationRequested;
            admission.Ready.TrySetResult(true);
            return await admission.Commit.WaitAsync(stopToken).ConfigureAwait(false);
        }
        using var pacing = CancellationTokenSource.CreateLinkedTokenSource(stopToken, cancellationToken);
        if (!preflightComplete)
        {
            try
            {
                await Task.Run(() => PreflightPasteText(paste, characterDelay, lineDelay, pacing.Token),
                    pacing.Token).ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (stopToken.IsCancellationRequested &&
                !cancellationToken.IsCancellationRequested) { return false; }
        }
        var frame = new PasteFrame();
        byte[] opener;
        ResourceReservation? echoAllowance = null;
        using var opening = admission is null ? PasteWriteDeadline(cancellationToken) :
            CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        using var claim = CancellationTokenSource.CreateLinkedTokenSource(opening.Token, stopToken);
        PasteWriteException OpeningTimeout(Exception cause) =>
            new(new PasteOpeningTimeoutException(cause), 0, TransportSubmission.NotIssued);
        try
        {
            await state.WaitAsync(claim.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (stopToken.IsCancellationRequested && !cancellationToken.IsCancellationRequested)
        { return false; }
        catch (OperationCanceledException error) when (!cancellationToken.IsCancellationRequested)
        { throw OpeningTimeout(error); }
        try
        {
            EnsureConnected();
            if (ai is null) EnsureManualInput();
            else CheckAiInput(ai);
            if (pasteActive) throw new InvalidOperationException("A paste is already in progress.");
            if (stopToken.IsCancellationRequested) return false;
            opener = frame.Prepare(framePaste, terminal.BracketedPaste);
            bool localEcho = LocalEcho;
            if (admission is not null)
            {
                if (localEcho)
                {
                    var first = paste.GetChunks(characterDelay, lineDelay).First();
                    var source = paste.Text.AsSpan(first.Offset, first.Length);
                    byte[] echoBytes = NativeTerminalCore.PrepareUtf8Input(source, NativeTerminalCore.CheckUtf8Input(source));
                    echoAllowance = terminal.ReserveEcho(echoBytes);
                }
                admission.CheckCommit = () => AcceptsInput && !cancellationToken.IsCancellationRequested &&
                    frame.Current(framePaste, terminal.BracketedPaste) && localEcho == LocalEcho;
            }
            Volatile.Write(ref pasteCompletion, new(TaskCreationOptions.RunContinuationsAsynchronously));
        }
        finally { state.Release(); }
        using var reservedEcho = echoAllowance;

        Action? markWriteStarted = delivery is null ? null : delivery.MarkWriteStarted;
        bool openingSettled = false;
        try
        {
            if (admission is not null)
            {
                admission.Ready.TrySetResult(true);
                if (!await admission.Commit.WaitAsync(pacing.Token).ConfigureAwait(false))
                    return false;
                opening.CancelAfter(TimeSpan.FromSeconds(profile.WaitSeconds));
            }
            // Earlier replies share manual input ordering. Later ones remain in
            // the terminal until the closing bracket. Keep reception independent.
            try
            {
                var preceding = manualInputOrder.WaitAsync(claim.Token);
                if (!preceding.IsCompleted) InputSendQueued?.Invoke();
                await preceding.ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (stopToken.IsCancellationRequested && !cancellationToken.IsCancellationRequested)
            {
                return false;
            }
            try
            {
                // A preceding reply may have invalidated this generation while we waited.
                EnsureConnected();
                if (opener.Length != 0)
                {
                    int submitted = await transport.WriteBoundedPayloadAsync(opener, [opener.Length], opening.Token,
                        ai?.StopSignals(stopToken) ?? new(stopToken),
                        onFirstSubmission: ai is null ? markWriteStarted : () => AdmitAiWrite(ai),
                        onQueued: InputSendQueued).ConfigureAwait(false);
                    if (submitted == 0) return false;
                    if (!frame.Opened(submitted))
                        throw new PasteWriteException(new TransportClosedException(), submitted, TransportSubmission.Partial);
                    ai?.CompleteWrite();
                    delivery?.MarkOpened();
                }
                openingSettled = true;
            }
            finally { manualInputOrder.Release(); }
        }
        catch (OperationCanceledException error) when (admission is null && opening.IsCancellationRequested && !cancellationToken.IsCancellationRequested)
        { throw OpeningTimeout(error); }
        catch (PasteWriteException error) when (error is { Submission: TransportSubmission.NotIssued, InnerException: OperationCanceledException } &&
            admission is null && opening.IsCancellationRequested && !cancellationToken.IsCancellationRequested)
        { throw OpeningTimeout(error); }
        catch (PasteWriteException failure) when (failure.Submission != TransportSubmission.NotIssued)
        {
            Disconnect();
            openingSettled = true;
            EndPaste();
            throw;
        }
        finally
        {
            if (!openingSettled)
            {
                frame.Opened(0);
                frame.Release(0);
                await ReleaseUnopenedPasteAsync().ConfigureAwait(false);
            }
        }

        int submittedSourceLength = 0;
        Func<byte[]>? interruptedClosure = null;
        try
        {
            int sent = 0;
            int delay = 0;
            foreach (var chunk in paste.GetChunks(characterDelay, lineDelay))
            {
                if (stopToken.IsCancellationRequested) break;
                if (delay != 0)
                {
                    try { await Task.Delay(delay, pacing.Token).ConfigureAwait(false); }
                    catch (OperationCanceledException) when (stopToken.IsCancellationRequested &&
                        !cancellationToken.IsCancellationRequested) { break; }
                }

                using var writing = PasteWriteDeadline(cancellationToken);
                ValueTask<int> submission;
                byte[] payload;
                TerminalEncoding.PasteBoundaries boundaries;
                Func<int, byte[]>? closeCodec;
                EncodedEchoProgress? echo;
                using var preparing = CancellationTokenSource.CreateLinkedTokenSource(writing.Token, stopToken);
                try { await state.WaitAsync(preparing.Token).ConfigureAwait(false); }
                catch (OperationCanceledException) when (stopToken.IsCancellationRequested && !cancellationToken.IsCancellationRequested)
                {
                    break;
                }
                catch (OperationCanceledException error) when (!cancellationToken.IsCancellationRequested)
                {
                    throw new PasteWriteException(new TimeoutException("Timed out preparing the next paste unit.", error),
                        0, TransportSubmission.NotIssued);
                }
                try
                {
                    if (stopToken.IsCancellationRequested) break;
                    if (!SendDirectionAvailable)
                        throw new PasteWriteException(new TransportClosedException(), 0, TransportSubmission.NotIssued);
                    var text = paste.Text.AsMemory(chunk.Offset, chunk.Length);
                    payload = transmitter.Encode(text.Span, profile.TransmitSevenBitKana);
                    (boundaries, closeCodec, echo) = MapEncodedChunk(text, payload, LocalEcho, reservedEcho);

                    Func<int, ValueTask>? advance = echo is null ? null : echo.AdvanceAsync;
                    if (ai is null)
                        submission = transport.WriteBoundedPayloadAsync(payload, boundaries.Bytes, writing.Token, new(stopToken),
                            onFirstSubmission: markWriteStarted, onConfirmed: advance);
                    else
                    {
                        CheckAiInput(ai);
                        submission = transport.WriteBoundedPayloadAsync(payload, boundaries.Bytes, writing.Token, ai.StopSignals(stopToken),
                            onFirstSubmission: () => AdmitAiWrite(ai), onQueued: InputSendQueued,
                            onConfirmed: advance);
                    }
                }
                finally { state.Release(); }
                int submitted;
                try { submitted = await submission.ConfigureAwait(false); }
                catch (PasteWriteException failure) when (failure is
                    { Submission: TransportSubmission.NotIssued, InnerException: OperationCanceledException } &&
                    writing.IsCancellationRequested && !stopToken.IsCancellationRequested && !cancellationToken.IsCancellationRequested)
                {
                    throw new PasteWriteException(new TimeoutException("Timed out waiting to send paste data.", failure.InnerException),
                        0, TransportSubmission.NotIssued);
                }
                catch (PasteWriteException failure)
                {
                    int prefix = failure.DefiniteBytes;
                    if (frame.CanFinish(failure, boundaries.CompletePrefix(prefix) == prefix) && prefix != 0)
                    {
                        interruptedClosure = () => closeCodec?.Invoke(prefix) ?? [];
                    }
                    delivery?.AddPayload(failure.DefiniteBytes);
                    await ApplySubmittedPasteAsync(failure.DefiniteBytes, echo, ai).ConfigureAwait(false);
                    throw;
                }
                delivery?.AddPayload(submitted);
                // During pacing, the next chunk has not reached the transport.
                // Preserve that boundary even if cancellation interrupts the delay.
                delivery?.FinishBody(submitted == payload.Length && chunk.Offset + chunk.Length == paste.Text.Length);
                await ApplySubmittedPasteAsync(submitted, echo, ai).ConfigureAwait(false);
                if (submitted != payload.Length)
                {
                    if (submitted > 0 && closeCodec is not null) interruptedClosure = () => closeCodec(submitted);
                    break;
                }

                submittedSourceLength = chunk.Offset + chunk.Length;
                sent += chunk.CompletedGraphemes;
                delay = chunk.Delay;
                progress?.Report(sent);
            }
        }
        catch (PasteWriteException failure) when (failure.Submission != TransportSubmission.NotIssued && interruptedClosure is null)
        {
            Disconnect();
            EndPaste();
            throw;
        }
        catch (Exception error)
        {
            try { await ClosePasteFrameAsync(frame, cancellationToken, delivery, interruptedClosure).ConfigureAwait(false); }
            catch (PasteCompletionException close) when (error is PasteWriteException failure)
            {
                failure.CloseFailure = close;
            }
            catch (Exception cleanup) when (cleanup is not PasteCompletionException &&
                cleanup is IOException or SocketException or OperationCanceledException or InvalidOperationException)
            {
                // Releasing paste ownership can observe the disconnect caused by the original failure.
            }
            throw;
        }
        bool complete = submittedSourceLength == paste.Text.Length;
        delivery?.FinishBody(complete);
        await ClosePasteFrameAsync(frame, cancellationToken, delivery, interruptedClosure).ConfigureAwait(false);
        return complete;
    }

    private static ValueTask ApplySubmittedPasteAsync(int submitted, EncodedEchoProgress? echo, AiInputAttempt? ai)
    {
        if (submitted > 0) ai?.CompleteWrite(submitted);
        return echo?.AdvanceAsync(submitted) ?? ValueTask.CompletedTask;
    }

    private (TerminalEncoding.PasteBoundaries Boundaries, Func<int, byte[]>? Close, EncodedEchoProgress? Echo)
        MapEncodedChunk(ReadOnlyMemory<char> source, byte[] payload, bool echo, ResourceReservation? reservedEcho = null)
    {
        var boundaries = transmitter.MapPasteBoundaries(source.Span, payload, profile.TransmitSevenBitKana);
        byte[] Close(int bytes) => transmitter.ClosePrefix(source.Span[..boundaries.SourcePrefix(bytes)],
            payload.AsSpan(0, bytes), profile.TransmitSevenBitKana);
        return (boundaries, transmitter.CanClosePrefix ? Close : null,
            echo ? new EncodedEchoProgress(this, source, payload, boundaries, reservedEcho) : null);
    }

    private sealed class EncodedEchoProgress(TerminalSession session, ReadOnlyMemory<char> source,
        byte[] payload, TerminalEncoding.PasteBoundaries boundaries, ResourceReservation? reservedEcho)
    {
        private int echoed;

        internal ValueTask AdvanceAsync(int confirmed)
        {
            int end = boundaries.CompletePrefix(confirmed);
            if (end <= echoed) return ValueTask.CompletedTask;
            int previous = echoed;
            echoed = end;
            return session.EchoEncodedRangeAsync(source, payload, boundaries, previous, end, reservedEcho);
        }
    }

    private async ValueTask EchoEncodedRangeAsync(ReadOnlyMemory<char> source, byte[] payload,
        TerminalEncoding.PasteBoundaries boundaries, int previous, int submitted, ResourceReservation? reservedEcho)
    {
        await state.WaitAsync(CancellationToken.None).ConfigureAwait(false);
        try
        {
            if (terminalReleased) return;
            if (transmitter.IsUtf8)
            {
                int end = boundaries.CompletePrefix(submitted);
                if (end > previous) Echo(payload.AsSpan(previous, end - previous), reservedEcho);
            }
            else
            {
                int start = boundaries.SourcePrefix(previous);
                int sourceCount = boundaries.SourcePrefix(submitted);
                if (sourceCount <= start) return;
                var echoedText = source.Span.Slice(start, sourceCount - start);
                byte[] utf8 = NativeTerminalCore.PrepareUtf8Input(echoedText, NativeTerminalCore.CheckUtf8Input(echoedText));
                Echo(utf8, reservedEcho);
            }
        }
        finally { state.Release(); }
    }

    private async Task ClosePasteFrameAsync(PasteFrame frame, CancellationToken cancellationToken, PasteDelivery? delivery,
        Func<byte[]>? interruptedClosure = null)
    {
        using var closing = PasteWriteDeadline(cancellationToken);
        bool released = false;
        try
        {
            byte[] end = frame.Finish();
            bool bracketed = end.Length != 0;
            if (bracketed || interruptedClosure is not null)
            {
                bool restoring = interruptedClosure is not null;
                try
                {
                    // A started frame owns input until its closing marker can follow BREAK.
                    if (!SendDirectionAvailable) throw new TransportClosedException();
                    byte[] reset = interruptedClosure?.Invoke() ?? [];
                    restoring = reset.Length != 0;
                    if (IsSerial)
                    {
                        if (restoring || bracketed)
                            await transport.WriteBatchAsync(Closure(), closing.Token).ConfigureAwait(false);
                    }
                    else
                    {
                        foreach (byte[] message in Closure())
                        {
                            var outcome = await transport.SubmitPayloadAsync(message, closing.Token).ConfigureAwait(false);
                            if (outcome.Error is { } error) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(error);
                        }
                    }

                    // Keep the serial lease across both writes. On network
                    // transports each write must still track partial submission.
                    IEnumerable<byte[]> Closure()
                    {
                        if (restoring) yield return reset;
                        restoring = false;
                        if (bracketed) yield return end;
                    }
                    if (bracketed) delivery?.MarkClosed();
                }
                catch (Exception error) when (error is IOException or SocketException or OperationCanceledException or InvalidOperationException)
                {
                    // The peer may still be interpreting subsequent input as paste content.
                    Disconnect();
                    long confirmed = delivery?.DefinitePayloadBytes ?? 0;
                    PasteCompletionException failure = restoring
                        ? new PasteEncodingResetException(error, confirmed)
                        : new PasteCloseException(error, confirmed);
                    delivery?.RecordCloseFailure(failure);
                    throw failure;
                }
            }
            frame.Release(end.Length);
            // Reserve the reply's position before admitting keys. A screen observer
            // can hold state for the entire close deadline without blocking this handoff.
            var replies = terminal.Replies.FinishPaste(manualInputOrder, closing.Token, EnsureConnected,
                EndPaste);
            released = true;
            if (replies is null) return;
            try { await WriteOrderedRepliesAsync(replies, closing.Token, deferred: true).ConfigureAwait(false); }
            catch (Exception error) when (error is IOException or SocketException or OperationCanceledException or InvalidOperationException)
            {
                var failure = new PasteReplyException(error, delivery?.DefinitePayloadBytes ?? 0);
                delivery?.RecordCloseFailure(failure);
                throw failure;
            }
        }
        finally { if (!released) EndPaste(); }
    }

    private async Task ReleaseUnopenedPasteAsync()
    {
        await state.WaitAsync().ConfigureAwait(false);
        try
        {
            EndPaste();
            QueueRepliesAfterConsumption();
        }
        catch (ResourceLimitException error)
        {
            FailTerminalOperation(error);
            throw;
        }
        finally { state.Release(); }
    }

    private CancellationTokenSource PasteWriteDeadline(CancellationToken lifetime)
    {
        var deadline = CancellationTokenSource.CreateLinkedTokenSource(lifetime);
        deadline.CancelAfter(TimeSpan.FromSeconds(profile.WaitSeconds));
        return deadline;
    }

    public Task<IReadOnlyList<string>> GetOutputAsync(CancellationToken cancellationToken = default) =>
        GetOutputAsync(cancellationToken, ProcessingSlots);

    internal Task<IReadOnlyList<string>> GetViewportOutputAsync() => GetOutputAsync(default, ViewportSlot);

    private async Task<IReadOnlyList<string>> GetOutputAsync(CancellationToken cancellationToken, SemaphoreSlim slots)
    {
        await state.WaitAsync(cancellationToken).ConfigureAwait(false);
        try { return await CaptureSnapshotAsync(cancellationToken, slots).ConfigureAwait(false); }
        finally { state.Release(); }
    }

    private async Task<TerminalSnapshot> CaptureSnapshotAsync(CancellationToken token, SemaphoreSlim? slots = null)
    {
        ObjectDisposedException.ThrowIf(terminalReleased, this);
        TerminalSnapshot? snapshot = null;
        await ProcessBatchAsync(() => snapshot = terminal.GetRows(), token, slots).ConfigureAwait(false);
        return snapshot!;
    }

    // A rejected reflow and a failed post-commit snapshot can report the same quota error.
    // Read the committed dimensions under the session gate without allocating a snapshot.
    internal async Task<((int Columns, int Rows) Grid, long Epoch)> GetCommittedLayoutAsync()
    {
        await state.WaitAsync(CancellationToken.None).ConfigureAwait(false);
        try { return ((terminal.AiColumns, terminal.AiRows), terminal.AiLayoutEpoch); }
        finally { state.Release(); }
    }

    public async Task<TerminalSnapshot> ResizeAsync(int columns, int rows, CancellationToken cancellationToken = default)
    {
        await ResizeGridAsync(columns, rows, cancellationToken).ConfigureAwait(false);
        return (TerminalSnapshot)await GetOutputAsync(cancellationToken).ConfigureAwait(false);
    }

    internal async Task ResizeGridAsync(int columns, int rows, CancellationToken cancellationToken)
    {
        SessionTransport.GeometryUpdate geometry;
        await state.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            EnsureConnected();
            rows = Math.Clamp(rows, 1, Math.Min(512, RetainedRows));
            await ProcessBatchAsync(() =>
            {
                long prior = terminal.AiLayoutEpoch;
                recordings.Resize(columns, rows);
                if (prior != terminal.AiLayoutEpoch) SignalAiActivity();
            }, cancellationToken).ConfigureAwait(false);
            geometry = transport.CommitGeometry(columns, rows);
        }
        finally { state.Release(); }
        var notification = await transport.ApplyGeometryAsync(geometry, cancellationToken).ConfigureAwait(false);
        if (notification.Error is { } error) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(error);
    }

    private bool SendDirectionAvailable => !disconnected && transport.AcceptsTerminalWork &&
        (!ended || HasExternalMacro || transport.CanSendAfterEof);

    private void EnsureConnected()
    {
        if (!SendDirectionAvailable) throw new TransportClosedException();
    }

    private byte[] EncodeText(string text) => transmitter.Encode(text, profile.TransmitSevenBitKana);

    private void PreflightPasteText(TerminalPaste paste, int characterDelay, int lineDelay, CancellationToken token)
    {
        foreach (var chunk in paste.GetChunks(characterDelay, lineDelay))
        {
            token.ThrowIfCancellationRequested();
            var text = paste.Text.AsSpan(chunk.Offset, chunk.Length);
            transmitter.PreflightPasteChunk(text, profile.TransmitSevenBitKana);
        }
        token.ThrowIfCancellationRequested();
    }

    private async Task SendAsync(Func<(byte[] Payload, byte[] Echo)> encode,
        CancellationToken cancellationToken, ResourceReservation? queued = null,
        bool payloadAlreadyCharged = false, string? text = null, bool altPrefix = false,
        Action<TransportSendResult>? recordSubmission = null)
    {
        using var queuedMemory = queued ?? inputBytes.Reserve(0);
        using var unit = inputUnits.Reserve(1);
        using var transmitMemory = inputBytes.Reserve(0);
        await SubmitOrderedManualInputAsync(async () =>
        {
            (byte[] Payload, byte[] Echo) input = ([], []);
            await ProcessBatchAsync(() => input = encode(), cancellationToken).ConfigureAwait(false);
            if (queued is null) queuedMemory.Resize(input.Echo.LongLength);
            transmitMemory.Resize(input.Payload.LongLength * (IsTelnet ? 3 : payloadAlreadyCharged ? 0 : 1));
            return input;
        }, cancellationToken, text, altPrefix, recordSubmission: recordSubmission).ConfigureAwait(false);
    }

    private async Task<bool> SubmitOrderedManualInputAsync(
        Func<ValueTask<(byte[] Payload, byte[] Echo)?>> prepare, CancellationToken cancellationToken,
        string? text = null, bool altPrefix = false, Action? admit = null, Action<TransportSendResult>? recordSubmission = null,
        bool matchingMouseRelease = false, CancellationToken? completion = null, PreparedInput? mouseRequest = null)
    {
        await EnterOrderedInputAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            using var control = IsSerial && matchingMouseRelease
                ? await transport.EnterSerialControlAsync(cancellationToken).ConfigureAwait(false) : default;
            ValueTask<TransportSendResult> submission;
            byte[] payload, echo;
            InputCutoff? cutoff = null;
            await state.WaitAsync(cancellationToken).ConfigureAwait(false);
            try
            {
                EnsureConnected();
                EnsureManualInput();
                if (await prepare().ConfigureAwait(false) is not { } input) return false;
                (payload, echo) = input;
                if (completion.HasValue || (IsSerial || IsTelnet) && text is not null)
                {
                    var stop = completion.HasValue ? new InputStop(cancellationToken) : default;
                    cutoff = text is null
                        ? new(stop, offset => offset == 0 ? 0 : payload.Length, null)
                        : CreateTextCutoff(text, payload, altPrefix ? 1 : 0, stop);
                }
                submission = mouseRequest?.MouseReport is { } mouse
                    ? SubmitMouseReportAsync(new(payload, mouse), cancellationToken, mouseRequest, completion)
                    : SubmitOrderedPayloadAsync(payload, echo, text, altPrefix, cancellationToken,
                        admit, cutoff, completion, recordSubmission);
            }
            finally { state.Release(); }
            var result = await submission.ConfigureAwait(false);
            mouseRequest?.RecordOrdinarySubmission(result);
            if (result.Error is { } error) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(error);
            return result.Status != TransportSubmission.NotIssued;
        }
        finally { manualInputOrder.Release(); }
    }

    // Start under the state grant, then await completion after the caller releases
    // that grant. The ordered input turn spans recovery and the last echo.
    private async ValueTask<TransportSendResult> SubmitOrderedPayloadAsync(byte[] payload, byte[] echo, string? text,
        bool alt, CancellationToken token, Action? admit, InputCutoff? cutoff, CancellationToken? completion,
        Action<TransportSendResult>? recordSubmission)
    {
        bool localEcho = echo.Length != 0 && LocalEcho;
        TextEchoProgress? partial = localEcho && text is not null &&
            (IsTelnet || IsSerial && payload.Length > SerialWrite.WriteRequestLength(payload.Length))
            ? new(this, text, payload, echo, alt) : null;
        var result = await transport.SubmitPayloadAsync(payload, token, admit, cutoff, completion,
            partial is null ? null : partial.AdvanceAsync, singleOperation: text is null).ConfigureAwait(false);
        if (text is not null && result.Error is not null && !result.PrefixClosed)
            result = await RestoreInputPrefixAsync(result, payload, text.AsMemory(), alt)
                .ConfigureAwait(false);
        recordSubmission?.Invoke(result);
        if (localEcho)
        {
            int length = NativeTerminalCore.ResolveInput(transmitter.NativePage, text, payload,
                profile.TransmitSevenBitKana, alt, result.DefiniteBytes, echoBytes: echo.Length, key: text is null).EchoBytes;
            await state.WaitAsync().ConfigureAwait(false);
            try { await EchoSubmittedInputAsync(echo, length, partial?.Applied ?? 0).ConfigureAwait(false); }
            finally { state.Release(); }
        }
        return result;
    }

    private async ValueTask<TransportSendResult> RestoreInputPrefixAsync(TransportSendResult result, byte[] payload,
        ReadOnlyMemory<char> source, bool alt = false)
    {
        if (result.Error is InputEncodingResetException)
        {
            Disconnect();
            return result;
        }
        if (disconnected) return result;
        try
        {
            // A failed write may have stopped anywhere in the issued range.
            // The transport has already excluded incomplete Telnet escaping.
            int start = result.DefiniteBytes;
            int pending = result.Status == TransportSubmission.Uncertain ? result.PendingBytes : 0;
            var progress = NativeTerminalCore.ResolveInput(transmitter.NativePage, source.Span, payload,
                profile.TransmitSevenBitKana, alt, start, pending, failure: result.Error);
            if (!progress.Reusable)
            {
                Disconnect();
                return result;
            }
            byte[] reset = progress.Reset;
            if (reset.Length != 0)
            {
                using var deadline = PasteWriteDeadline(CancellationToken.None);
                await transport.WriteBatchAsync([reset], deadline.Token).ConfigureAwait(false);
            }
            return result;
        }
        catch (Exception error) when (error is IOException or OperationCanceledException or InvalidOperationException or InvalidDataException)
        {
            Disconnect();
            return result with { Error = new InputEncodingResetException(error) };
        }
    }

    // Complete one driver's confirmed prefix before issuing another write.
    private sealed class TextEchoProgress(TerminalSession session, string text, byte[] payload, byte[] echo, bool alt)
    {
        internal int Applied { get; private set; }

        internal async ValueTask AdvanceAsync(int confirmed)
        {
            int length = NativeTerminalCore.ResolveInput(session.transmitter.NativePage, text, payload,
                session.profile.TransmitSevenBitKana, alt, confirmed, echoBytes: echo.Length).EchoBytes;
            if (length <= Applied) return;
            await session.state.WaitAsync().ConfigureAwait(false);
            try
            {
                int start = Applied;
                Applied = length;
                await session.EchoSubmittedInputAsync(echo, length, start).ConfigureAwait(false);
            }
            finally { session.state.Release(); }
        }
    }

    private ValueTask EchoSubmittedInputAsync(byte[] echo, int length, int start = 0) =>
        terminalReleased || length <= start ? ValueTask.CompletedTask :
            new ValueTask(ProcessBatchAsync(() => Echo(echo.AsSpan(start, length - start)), CancellationToken.None));

    private InputCutoff CreateTextCutoff(string text, byte[] payload, int alt, InputStop stop)
    {
        NativeTerminalCore.InputProgress At(int confirmed) =>
            NativeTerminalCore.ResolveInput(transmitter.NativePage, text, payload, profile.TransmitSevenBitKana, alt != 0, confirmed);
        return new(stop, offset => At(offset).NextBoundary, transmitter.CanClosePrefix ? count => At(count).Reset : null);
    }

    public async Task PauseRecordingAsync(CancellationToken cancellationToken = default)
    {
        var outcome = await recordings.PauseAsync(cancellationToken).ConfigureAwait(false);
        if (outcome.Status.Failure is { } failure) throw new RecordingOperationException(failure);
    }
    public Task ResumeRecordingAsync(CancellationToken cancellationToken = default) => recordings.ResumeAsync(cancellationToken);
    internal Task RetryRecordingAsync(CancellationToken cancellationToken = default) => recordings.RetryAsync(cancellationToken);

    internal Task<RecordingOperationResult> ChangeRecordingAsync(bool resume, CancellationToken token) =>
        !resume ? recordings.PauseAsync(token) : recordings.Failure is null ? recordings.ResumeAsync(token) : recordings.RetryAsync(token);

    private void RecordingStartFailed(string message)
    {
        if (Interlocked.CompareExchange(ref recordingStartFailure, message, null) is null) Disconnect();
    }

    public void Disconnect()
    {
        disconnected = true;
        manualInputOrder.Close();
        // Wake releases waiting outside the writer queue. The paste still owns cleanup.
        Volatile.Read(ref pasteCompletion)?.TrySetResult();
        lock (closeGate) transportClose ??= transport.DisconnectAsync();
        SignalAiActivity();
        macro?.Disconnected();
    }

    public bool RecordingReleasePending => recordings.Status.ReleasePending;
    public void ProtectRecordingClose() => recordings.ProtectClose();
    internal bool AbandonCleanup() => recordings.RequestLoss();

    public void Dispose() => _ = DisposeAsync();

    public async ValueTask DisposeAsync()
    {
        Disconnect();
        Task close;
        lock (closeGate) close = transportClose!;
        await transport.DeliverySettled.ConfigureAwait(false);
        await Task.WhenAll(recordings.CompleteDisconnectAsync(), close).ConfigureAwait(false);
        receiveFinalizationFailure?.Throw();
    }

    internal async Task ReleaseRetainedOutputAsync()
    {
        await state.WaitAsync().ConfigureAwait(false);
        try
        {
            if (terminalReleased) return;
            FinalizeReceive();
            terminalReleased = true;
            terminal.ReleaseNativeState();
            SignalAiActivity();
        }
        finally { state.Release(); }
    }

    internal async Task ReleaseMacroObservationsAsync(MacroRun owner)
    {
        await state.WaitAsync().ConfigureAwait(false);
        try
        {
            if (terminal.ReceiveObserver == owner.ObserveReceive) terminal.ReceiveObserver = null;
        }
        finally { state.Release(); }
    }

    // The caller holds state. Finishing reception does not wait for the file writer.
    private void FinalizeReceive()
    {
        if (ended)
        {
            recordings.Cutoff();
            return;
        }
        try
        {
            byte[] tail = transport.CompleteReceive(out var failure);
            CompleteReceive(tail, keepInterval: false, failure);
        }
        catch (ReceiveConverterInitializationException exception)
        {
            receiveFinalizationFailure = System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(exception);
            recordings.MarkIncomplete(RecordingFailure.FromReceive(exception));
        }
        catch (Exception exception) when (exception is InvalidDataException or InvalidOperationException or
            ResourceLimitException or NativeTerminalExecutionException)
        {
            recordings.MarkIncomplete(RecordingFailure.FromReceive(exception));
        }
        finally
        {
            ended = true;
        }
    }
}
