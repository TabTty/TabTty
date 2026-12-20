using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using System.Threading.Channels;

namespace TabTty.Core;

public sealed record SshPasswordRequest(SshDestination Destination, string Username,
    CredentialReference? SavedPassword, int Attempt);
public sealed record SshPrivateKeyRequest(SshDestination Destination, string Username, CredentialReference? SavedKey,
    bool CanTryAnotherMethod = false);
public sealed record SshPrompt(string Text, bool Echo);
public sealed record SshChallenge(SshDestination Destination, string Name, string Instruction, SshPrompt[] Prompts);
public sealed record SshSavedCredentialRequest(CredentialReference? Password, CredentialReference? PrivateKey);
public sealed record SshCredentialAvailability(IReadOnlyDictionary<string, string> Unavailable);

public sealed record SshInteraction(
    Func<SshHostKey, CancellationToken, Task<bool>> ApproveHost,
    Func<SshPasswordRequest, CancellationToken, Task<VaultSecret?>> RequestPassword,
    Action<string>? Message = null,
    Func<SshChallenge, CancellationToken, Task<VaultSecret[]?>>? RequestChallenge = null,
    Func<SshPrivateKeyRequest, CancellationToken, Task<VaultSecret?>>? RequestPrivateKey = null,
    Func<SshDestination, IReadOnlyList<string>>? ApprovedHostFormats = null,
    Func<SshSavedCredentialRequest, CancellationToken, Task<SshCredentialAvailability>>? CheckSavedCredentials = null,
    Action<string>? CredentialNotice = null);

public sealed class SshInteractionCancelledException() : OperationCanceledException("SSH interaction was cancelled.");
internal sealed class SshCredentialFailureException(string message, Exception? source = null) : IOException(message, source);
internal sealed class SshMethodUnavailableException(string? reason, bool forAttempt = false) : Exception(reason)
{
    internal string? Reason { get; } = reason;
    internal bool ForAttempt { get; } = forAttempt;
}

internal sealed partial class SshSessionWire : ISessionWire
{
    private const int ReceiveWindow = 1024 * 1024;
    private const int MaxChunk = 32768;
    private readonly IDisposable client;
    // Includes the 64 KiB held-reply queue bounded by the Rust pump. The
    // current packet is already covered by the packet reader's workspace.
    private readonly ResourceReservation receiveMemory =
        ApplicationResources.Receive.Reserve(2 * 1024 * 1024 - SessionTransport.ReceiveWorkspace);
    private readonly SshPackets packets;
    private readonly SshKeyExchange exchange;
    private readonly SshInteraction interaction;
    private readonly SshDestination destination;
    private readonly TimeSpan wait;
    private readonly bool livenessEnabled;
    private readonly long livenessInterval;
    private readonly Queue<(long Ticket, byte[] Packet)> deferredControls = new();
    private TaskCompletionSource rekeyCompleted = NewSignal();
    // Replies from earlier idle intervals can still arrive after ordinary output.
    private NativeSshControl.Extensions extensions;
    private readonly CancellationTokenSource stop = new();
    private readonly SshPacketWriterOrder send;
    private readonly SemaphoreSlim receive = new(1);
    private readonly TaskCompletionSource packetKeysCleared = NewSignal();
    private readonly object creditGate = new();
    // Receive credit bounds bytes independently of the peer's packet fragmentation.
    // Record the two receive sources in a bitset rather than queueing a node per packet.
    private byte[] incoming = new byte[ReceiveWindow];
    private System.Collections.BitArray standardErrorBytes = new(ReceiveWindow);
    private readonly Channel<bool> incomingReady = Channel.CreateBounded<bool>(1);
    private int incomingStart, incomingCount;
    private TaskCompletionSource creditChanged = NewSignal();
    private readonly SshChannelWindow channelWindow;
    private uint peerChannel => mux.TerminalPeer;
    private int columns = 80;
    private int rows = 24;
    private int closed;
    private readonly SshChannelClosure channelClosure;
    private readonly NativeSshMux mux;
    private readonly SshChannelRequests terminalRequests;
    private long enqueuedTerminalBytes, deliveredTerminalBytes;
    private TaskCompletionSource startupProgress = NewSignal();
    private readonly NativeSshChannelStartup terminalStartup = new();
    private ulong startupAttempt;
    internal bool StartupEofPending { get; private set; }
    private TaskCompletionSource? resumeDelivery;
    private readonly object shutdownGate = new();
    private Task? shutdown;
    private Task? pump;
    private readonly object startupGate = new();
    private SshRemoteDeadline? channelStartup;
    private readonly SshRemoteDeadline.Group transferDeadlines = new();
    private readonly NativeSshTrust trust = new();
    private int messages;
    private int messageBytes;

    public SshNegotiatedAlgorithms? Algorithms => exchange.Algorithms;
    // Record each exit request at its position in the terminal stream.
    // The packet pump must be free to answer it before the UI catches up.
    internal SshRemoteExit RemoteExit
    {
        get
        {
            lock (creditGate) return channelClosure.ExitAt(deliveredTerminalBytes);
        }
    }

    internal SshSessionWire(IDisposable client, Stream packetStream, SshDestination destination,
        ConnectionProfile profile, SshInteraction interaction)
    {
        this.client = client;
        send = new();
        mux = new();
        terminalRequests = new(mux);
        channelClosure = new();
        channelWindow = new SshChannelWindow(ReceiveWindow, MaxChunk);
        this.destination = destination;
        this.interaction = interaction;
        wait = TimeSpan.FromSeconds(profile.WaitSeconds);
        livenessEnabled = profile.SshLivenessEnabled;
        livenessInterval = profile.SshLivenessInterval * 1000L;
        packets = new SshPackets(packetStream);
        exchange = new SshKeyExchange(packets, destination, interaction.ApprovedHostFormats?.Invoke(destination) ?? []);
    }

    public static async Task<ISessionWire> OpenAsync(ConnectionProfile profile, SshInteraction interaction,
        Func<CancellationToken, Task<(int Columns, int Rows)>> getGrid,
        TerminalPayloadConsumer consumeStartup,
        CancellationToken connectToken, CancellationToken sessionToken, Func<Stream, Stream>? wrapPacketStream = null)
    {
        var destination = SshDestination.Parse(profile.Host, profile.Port);
        IDisposable? client = null;
        SshSessionWire? wire = null;
        try
        {
            var tcp = await NativeTcpSessionWire.OpenAsync(destination.NetworkHost, destination.Port, connectToken).ConfigureAwait(false);
            client = tcp;
            var stream = new SessionWireStream(tcp);
            wire = new SshSessionWire(client, wrapPacketStream?.Invoke(stream) ?? stream, destination, profile, interaction);
            await wire.exchange.IdentifyAsync(stream, connectToken).ConfigureAwait(false);
            SshHostKey host = await wire.exchange.ExchangeAsync(connectToken).ConfigureAwait(false);
            await wire.ApproveAsync(new(host, wire.trust.Register(host)), sessionToken).ConfigureAwait(false);
            await wire.AuthenticateAsync(profile, sessionToken).ConfigureAwait(false);
            using var startup = new SshRemoteDeadline(sessionToken, wire.wait);
            await wire.OpenChannelAsync(profile, startup, getGrid, consumeStartup).ConfigureAwait(false);
            return wire;
        }
        catch
        {
            if (wire is null) client?.Dispose();
            else
            {
                wire.Dispose();
                await wire.packetKeysCleared.Task.ConfigureAwait(false);
                await wire.ReleaseReceiveAsync().ConfigureAwait(false);
                wire.stop.Dispose();
            }
            throw;
        }
    }

    private readonly record struct HostDecision(SshHostKey Key, long Generation);
    private readonly TaskCompletionSource terminalOpen = NewSignal();
    internal enum OpenState : uint { NotRequested, Pending, Confirmed, Refused }
    private OpenState terminalState => mux.TerminalState;
    internal void CommitTerminalOpen() => mux.Open(0);

    private async Task ApproveAsync(HostDecision host, CancellationToken token)
    {
        var decisions = new Queue<HostDecision>();
        decisions.Enqueue(host);
        await ApprovePendingAsync(decisions, token).ConfigureAwait(false);
    }

    // A rekey may finish during any prompt. Only present its decision once
    // the current prompt has succeeded, before any credentials can be sent.
    private async Task ApprovePendingAsync(Queue<HostDecision> decisions, CancellationToken token)
    {
        while (decisions.TryDequeue(out var presented))
        {
            token.ThrowIfCancellationRequested();
            if (trust.Present(presented.Generation))
            {
                try
                {
                    await AwaitPromptAsync(ct => interaction.ApproveHost(presented.Key, ct), token,
                        approvals: decisions, presented: presented).ConfigureAwait(false);
                    token.ThrowIfCancellationRequested();
                    trust.Approve(presented.Generation);
                }
                catch
                {
                    trust.Reject(presented.Generation);
                    throw;
                }
            }
            if (!trust.Allowed(presented.Generation)) throw new SshInteractionCancelledException();
            await PublishApprovedAsync(token).ConfigureAwait(false);
        }
    }

    // Only the channel reader can dispatch held frames. During rekey it
    // owns the writer, so responses must wait for the new traffic keys.
    private async ValueTask PublishApprovedAsync(CancellationToken token)
    {
        if (terminalState == OpenState.NotRequested) return;
        while (heldReplies.TryPeek(out var held) && trust.Allowed(held.Generation))
            await DispatchApprovedAsync(DequeueReply()).ConfigureAwait(false);
        // The packet which filled the queue is also already received. Keep
        // the writer until its CLOSE (if any) has stopped new admissions.
        if (promptBackpressure != 0 && trust.Allowed(promptBackpressure))
            await DispatchApprovedAsync(await TakePromptRead()!.ConfigureAwait(false)).ConfigureAwait(false);

        async ValueTask DispatchApprovedAsync(byte[] packet)
        {
            CountOpenControl();
            await ProcessAsync(packet, token, duringExchange: true).ConfigureAwait(false);
        }
    }

    private async Task AuthenticateAsync(ConnectionProfile profile, CancellationToken token)
    {
        IReadOnlyList<string> preferred = profile.SshMethods;
        if (profile.SshAllowsKeyboardInteractive) preferred = [.. preferred, "keyboardInteractive"];
        var unavailable = new HashSet<string>(StringComparer.Ordinal);
        string? unavailableReason = null;
        var saved = new SshSavedCredentialRequest(
            preferred.Contains("password") ? profile.SshPassword : null,
            preferred.Contains("publicKey") ? profile.SshPrivateKey : null);
        if ((saved.Password is not null || saved.PrivateKey is not null) && interaction.CheckSavedCredentials is { } check)
        {
            var availability = await AwaitPromptAsync(ct => check(saved, ct), token).ConfigureAwait(false);
            foreach (var (methodName, reason) in availability.Unavailable)
            {
                unavailable.Add(methodName);
                ReportUnavailable(reason);
            }
        }
        if (preferred.All(unavailable.Contains)) throw new SshCredentialFailureException(unavailableReason!);

        var order = preferred.Where(name => !unavailable.Contains(name) &&
            (name != "publicKey" || interaction.RequestPrivateKey is not null) &&
            (name != "keyboardInteractive" || interaction.RequestChallenge is not null))
            .Select(SshAuthProgress.Method).ToArray();
        if (order.Length == 0) throw SessionProtocolErrors.Connection(SessionProtocolError.SshAuthenticationFailed);
        await AuthenticateNativeAsync(profile, order, unavailableReason, token).ConfigureAwait(false);

        void ReportUnavailable(string reason)
        {
            if (reason == unavailableReason) return;
            unavailableReason = reason;
            interaction.CredentialNotice?.Invoke(reason);
        }
    }

    private async Task RespondToChallengeAsync(AuthDriver state, SshChallenge challenge, CancellationToken token)
    {
        VaultSecret[] answers = await AwaitCredentialAsync<VaultSecret[]>(ct => interaction.RequestChallenge!(challenge, ct),
            static values => { foreach (var value in values) value.Dispose(); }, token).ConfigureAwait(false);
        try
        {
            int size = CheckCredentialSize(in state, answers.Select(a => a.Bytes.Length).ToArray());
            using var response = new SshWriter(size + 5);
            foreach (VaultSecret answer in answers) response.String(answer.Bytes.Span);
            foreach (VaultSecret answer in answers) answer.Dispose();
            using var packet = EncodeAuth(AuthMessage.Answers, response);
            // Only the complete packet is needed across the asynchronous send.
            response.Clear();
            await SendAuthenticationAsync(packet.Memory, state, token).ConfigureAwait(false);
        }
        finally
        {
            foreach (VaultSecret answer in answers) answer.Dispose();
        }
    }

    // A read may already own part of an encrypted packet when the dialog
    // finishes. Pass that same read to the protocol loop, never restart it.
    private Task<byte[]>? promptRead;
    private readonly Queue<(long Generation, byte[] Packet)> heldReplies = new();
    private long promptBackpressure;

    // Retain at most the unused 64 KiB of the receive budget plus the
    // current packet. Never start a second read on the encrypted stream.
    private bool HoldReply(byte[] packet)
    {
        if (mux.Advance(NativeSshMux.Event.Hold, packet.Length) == NativeSshMux.Decision.Backpressure)
        {
            promptRead = Task.FromResult(packet);
            promptBackpressure = trust.Hold();
            return false;
        }
        heldReplies.Enqueue((trust.Hold(), packet));
        return true;
    }

    private byte[] DequeueReply()
    {
        trust.Drain(heldReplies.Peek().Generation);
        var packet = heldReplies.Dequeue().Packet;
        mux.Advance(NativeSshMux.Event.Drain, packet.Length);
        return packet;
    }

    private Task<byte[]>? TakePromptRead()
    {
        if (heldReplies.Count != 0) return Task.FromResult(DequeueReply());
        if (promptBackpressure != 0) trust.Drain(promptBackpressure);
        promptBackpressure = 0;
        var pending = promptRead;
        promptRead = null;
        return pending;
    }

    private async Task<T> AwaitCredentialAsync<T>(Func<CancellationToken, Task<T?>> request, Action<T> clear,
        CancellationToken token) where T : class =>
        await AwaitPromptAsync(request, token, value =>
        {
            if (value is not null) clear(value);
        }, authenticate: true).ConfigureAwait(false) ?? throw new SshInteractionCancelledException();

    private async Task<T> AwaitPromptAsync<T>(Func<CancellationToken, Task<T>> request, CancellationToken token,
        Action<T>? clear = null, bool authenticate = false, Queue<HostDecision>? approvals = null, HostDecision? presented = null)
    {
        token.ThrowIfCancellationRequested();
        using var dialog = CancellationTokenSource.CreateLinkedTokenSource(token);
        var pendingKeys = approvals ?? new Queue<HostDecision>();
        var prompt = request(dialog.Token);
        T answer;
        try
        {
            var budget = new NativeSshControl.ReplyBudget();
            while (!prompt.IsCompleted || promptRead?.IsCompleted == true)
            {
                token.ThrowIfCancellationRequested();
                if (promptBackpressure != 0) break;
                var read = promptRead ??= packets.ReadAsync(stop.Token).AsTask();
                await Task.WhenAny(read, prompt).WaitAsync(token).ConfigureAwait(false);
                if (!read.IsCompleted) break;
                promptRead = null;
                var packet = await read.ConfigureAwait(false);
                read = null;
                var phase = authenticate ? ControlPhase.Authentication : ControlPhase.Transport;
                if (approvals is not null && trust.HasApproval)
                {
                    lock (startupGate)
                        phase = channelStartup is null ? ControlPhase.Approval : ControlPhase.StartupApproval;
                }
                var decoded = extensions.Read(packet, ref budget, ExtensionPhase.Prompt, phase, pendingKeys.Count);
                if (decoded.Action == ControlAction.Extension) continue;
                if (decoded.Action == ControlAction.StartupClosed)
                    throw SessionProtocolErrors.Connection(SessionProtocolError.SshChannelClosed);
                if (decoded.Action == ControlAction.Hold)
                {
                    if (!HoldReply(packet)) break;
                    continue;
                }
                if (decoded.Action == ControlAction.ApprovalLimit)
                    throw SessionProtocolErrors.Limit(SessionProtocolError.SshApprovalLimit);
                if (decoded.Action == ControlAction.PromptLimit) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshAuthenticationReply);
                long? trustGeneration = presented?.Generation;
                var control = HandleControlAsync(packet, decoded, dialog.Token, null, pendingKeys);
                packet = [];
                if (!await WaitForPromptControlAsync(control, prompt, dialog, trustGeneration).ConfigureAwait(false))
                    throw SessionProtocolErrors.Invalid(SessionProtocolError.SshAuthenticationReply);
            }
            try { answer = await prompt.WaitAsync(token).ConfigureAwait(false); }
            catch (SshMethodUnavailableException)
            {
                // The next method can still send a credential on this connection.
                await ApprovePendingAsync(pendingKeys, token).ConfigureAwait(false);
                throw;
            }
            if (PromptRejected(answer)) throw new SshInteractionCancelledException();
            if (approvals is null) await ApprovePendingAsync(pendingKeys, token).ConfigureAwait(false);
        }
        catch
        {
            dialog.Cancel();
            _ = ClearLateAnswerAsync();
            throw;
        }
        if (token.IsCancellationRequested)
        {
            clear?.Invoke(answer);
            token.ThrowIfCancellationRequested();
        }
        return answer;

        async Task ClearLateAnswerAsync()
        {
            T late;
            try { late = await prompt.ConfigureAwait(false); }
            catch { return; } // The abandoned prompt owns no submitted credential.
            clear?.Invoke(late);
        }
    }

    private static bool PromptRejected<T>(T answer) => answer is null or false;

    private async ValueTask<bool> WaitForPromptControlAsync<T>(ValueTask<bool> control, Task<T> prompt,
        CancellationTokenSource dialog, long? trustGeneration)
    {
        if (control.IsCompletedSuccessfully) return control.Result;
        var work = control.AsTask();
        await Task.WhenAny(work, prompt).ConfigureAwait(false);
        if (!prompt.IsCompleted || prompt.Exception?.InnerException is SshMethodUnavailableException)
            return await work.ConfigureAwait(false);

        // A positive answer still requires a completed exchange. On rejection
        // or cancellation, end and join the packet read before releasing keys.
        if (prompt.IsCompletedSuccessfully && !PromptRejected(await prompt.ConfigureAwait(false)))
        {
            // The next exchange may stall or fail. Its result cannot revoke
            // bytes already authenticated under the key just approved.
            if (trustGeneration is long generation)
            {
                try
                {
                    dialog.Token.ThrowIfCancellationRequested();
                    if (trust.Approve(generation))
                        await PublishApprovedAsync(dialog.Token).ConfigureAwait(false);
                }
                catch
                {
                    dialog.Cancel();
                    await ((Task)work).ConfigureAwait(ConfigureAwaitOptions.SuppressThrowing);
                    throw;
                }
            }
            return await work.ConfigureAwait(false);
        }
        dialog.Cancel();
        await ((Task)work).ConfigureAwait(ConfigureAwaitOptions.SuppressThrowing);
        await prompt.ConfigureAwait(false);
        throw new SshInteractionCancelledException();
    }

    private async Task OpenChannelAsync(ConnectionProfile profile, SshRemoteDeadline deadline,
        Func<CancellationToken, Task<(int Columns, int Rows)>> getGrid, TerminalPayloadConsumer consumeStartup)
    {
        CancellationToken token = deadline.Token;
        ulong attempt = startupAttempt = terminalStartup.BindTerminal();
        await packets.SendAsync(terminalStartup.Open(0, ReceiveWindow, MaxChunk, sftp: false), token).ConfigureAwait(false);
        using var stopDelivery = new CancellationTokenSource();
        Task? delivery = null;
        lock (startupGate) channelStartup = deadline;
        CommitTerminalOpen();
        pump = Task.Run(ReceiveAsync);
        try
        {
            await terminalOpen.Task.WaitAsync(token).ConfigureAwait(false);
            var grid = await getGrid(token).ConfigureAwait(false);
            (columns, rows) = grid;
            // The pump can buffer early output, but terminal delivery must follow the initial resize.
            delivery = DeliverStartupAsync(consumeStartup, stopDelivery.Token);
            var request = terminalStartup.Confirm(peerChannel, profile.AdvertisedType, grid.Columns, grid.Rows,
                profile.TransmitEncoding == "utf-8");
            while (!request.IsEmpty)
                request = await RequestStartupAsync(attempt, request, delivery, token).ConfigureAwait(false);
            token.ThrowIfCancellationRequested();
        }
        catch
        {
            // No further transport input is admitted. Already buffered input
            // still belongs to this startup generation and must settle there.
            Dispose();
            await pump.ConfigureAwait(false);
            ResumeStartupDelivery();
            lock (creditGate) terminalStartup.Drain(attempt, enqueuedTerminalBytes);
            delivery ??= DeliverStartupAsync(consumeStartup, stopDelivery.Token);
            if (!delivery.IsFaulted)
                await WaitForStartupDeliveryAsync(attempt, delivery, CancellationToken.None).ConfigureAwait(false);
            throw;
        }
        finally
        {
            lock (startupGate) channelStartup = null;
            stopDelivery.Cancel();
            if (delivery is not null) await delivery.ConfigureAwait(false);
            ResumeStartupDelivery();
        }
    }

    private async Task<ReadOnlyMemory<byte>> RequestStartupAsync(ulong attempt, ReadOnlyMemory<byte> payload,
        Task delivery, CancellationToken token)
    {
        ResumeStartupDelivery();
        await terminalRequests.RequestAsync(
            commit => SendControlAsync(payload, token, commit, requireTerminal: true), token).ConfigureAwait(false);
        lock (startupGate) channelStartup!.Pause();
        try { return await WaitForStartupDeliveryAsync(attempt, delivery, token).ConfigureAwait(false); }
        finally { lock (startupGate) channelStartup!.Resume(); }
    }

    private void ResumeStartupDelivery()
    {
        lock (creditGate)
        {
            resumeDelivery?.TrySetResult();
            resumeDelivery = null;
        }
    }

    private async Task<ReadOnlyMemory<byte>> WaitForStartupDeliveryAsync(ulong attempt, Task delivery, CancellationToken token)
    {
        bool ended = false;
        while (true)
        {
            Task changed;
            lock (creditGate)
            {
                switch (terminalStartup.Delivered(attempt, deliveredTerminalBytes, channelClosure.State,
                    stop.IsCancellationRequested || token.IsCancellationRequested))
                {
                    case NativeSshChannelStartup.Decision.RequestShell:
                        return terminalStartup.RequestShell();
                    case NativeSshChannelStartup.Decision.FlushEof:
                        StartupEofPending = true;
                        return default;
                    case NativeSshChannelStartup.Decision.Ready:
                    case NativeSshChannelStartup.Decision.Drained:
                        return default;
                    case NativeSshChannelStartup.Decision.Refused:
                        throw SessionProtocolErrors.Connection(SessionProtocolError.SshStartupRefused);
                    case NativeSshChannelStartup.Decision.Stopped:
                        token.ThrowIfCancellationRequested();
                        throw SessionProtocolErrors.Connection(SessionProtocolError.SshChannelClosed);
                    case NativeSshChannelStartup.Decision.Wait:
                        if (ended) throw SessionProtocolErrors.Connection(SessionProtocolError.SshChannelClosed);
                        break;
                    default:
                        throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
                }
                changed = startupProgress.Task;
            }
            if (await Task.WhenAny(changed, delivery).WaitAsync(token).ConfigureAwait(false) == delivery)
            {
                await delivery.ConfigureAwait(false);
                ended = true;
            }
        }
    }

    internal void StartupEofDelivered(CancellationToken token)
    {
        lock (creditGate)
        {
            var decision = terminalStartup.Delivered(startupAttempt, deliveredTerminalBytes, channelClosure.State,
                stop.IsCancellationRequested || token.IsCancellationRequested, eof: true);
            token.ThrowIfCancellationRequested();
            if (decision != NativeSshChannelStartup.Decision.Ready)
                throw SessionProtocolErrors.Connection(SessionProtocolError.SshChannelClosed);
            StartupEofPending = false;
        }
    }

    private async Task DeliverStartupAsync(TerminalPayloadConsumer consume, CancellationToken token)
    {
        var buffer = new byte[8192];
        try
        {
            while (!token.IsCancellationRequested)
            {
                int count = await DeliverPayloadAsync(buffer, consume, token).ConfigureAwait(false);
                if (count == 0) return;
                lock (creditGate)
                {
                    startupProgress.TrySetResult();
                    startupProgress = NewSignal();
                }
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { }
        catch (Exception error)
        {
            terminalRequests.End(error);
            Dispose();
            throw;
        }
    }

    private async ValueTask<byte[]> ReadReplyAsync(CancellationToken token, bool authenticate)
    {
        if (TakePromptRead() is not { } pending)
            return await (authenticate ? packets.ReadAsync(token) : ReadRemoteAsync(token)).ConfigureAwait(false);
        try { return await pending.WaitAsync(token).ConfigureAwait(false); }
        catch
        {
            // The read itself uses the session lifetime. Join it before clearing keys.
            promptRead = pending;
            throw;
        }
    }

    private async Task<byte[]> ReadProtocolAsync(CancellationToken token, bool authenticate, SshRemoteDeadline? stage = null)
    {
        var budget = new NativeSshControl.ReplyBudget();
        while (budget.CanRead)
        {
            // External approvals can outlive the connection deadline. The
            // caller still owns cancellation of the authentication exchange.
            byte[] packet = await ReadReplyAsync(token, authenticate).ConfigureAwait(false);
            var decoded = extensions.Read(packet, ref budget,
                authenticate ? ExtensionPhase.AuthenticationReply : ExtensionPhase.ServiceReply,
                authenticate ? ControlPhase.Authentication : ControlPhase.Transport);
            if (decoded.Action == ControlAction.Extension) continue;
            var control = HandleControlAsync(packet, decoded, token, stage);
            if (decoded.Action == ControlAction.Rekey) packet = [];
            if (!await control.ConfigureAwait(false)) return packet;
        }
        throw SessionProtocolErrors.Invalid(SessionProtocolError.SshControlMessage);
    }

    private async ValueTask<bool> HandleControlAsync(byte[] packet, NativeSshControl.Decoded decoded, CancellationToken token,
        SshRemoteDeadline? stage, Queue<HostDecision>? approvals = null)
    {
        if (decoded.Action == ControlAction.Rekey)
        {
            var rekey = ExchangeAndApproveAsync(packet, token, stage, approvals);
            packet = [];
            await rekey.ConfigureAwait(false);
            return true;
        }
        if (!HandleTransport(packet, decoded, out var response)) return false;
        if (response is not null) await packets.SendAsync(response, token).ConfigureAwait(false);
        return true;
    }

    private async ValueTask<byte[]> ReadRemoteAsync(CancellationToken token)
    {
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(wait);
        return await packets.ReadAsync(deadline.Token).ConfigureAwait(false);
    }

    private async ValueTask SendAuthenticationAsync(ReadOnlyMemory<byte> packet, AuthDriver state, CancellationToken token)
    {
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(wait);
        await packets.SendAsync(packet, deadline.Token, admission: deadline.Token,
            padCredentials: state.PadCredentials != 0).ConfigureAwait(false);
    }

    private bool HandleTransport(byte[] packet, NativeSshControl.Decoded decoded, out byte[]? response)
    {
        response = null;
        var (action, result) = decoded;
        switch (action)
        {
            case ControlAction.Pass:
                return false;
            case ControlAction.Ignore:
                break;
            case ControlAction.Message:
                Message(result.Body(packet));
                break;
            case ControlAction.Disconnect:
                Message(result.Body(packet));
                throw SessionProtocolErrors.Connection(SessionProtocolError.SshRemoteDisconnect);
            case ControlAction.Respond:
                response = result.CopyReply();
                break;
            case ControlAction.GlobalReply:
                mux.Advance(NativeSshMux.Event.Reply);
                break;
            case ControlAction.InvalidChannel:
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
            default:
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshControlMessage);
        }
        return true;
    }

    private void Message(ReadOnlySpan<byte> body)
    {
        if (messages >= 64 || messageBytes >= 256 * 1024 || interaction.Message is null) return;
        int length = Math.Min(body.Length, Math.Min(16 * 1024, 256 * 1024 - messageBytes));
        string safe = InertText(Encoding.UTF8.GetString(body[..length]));
        if (length < body.Length) safe += " [\u2026]";
        messages++;
        messageBytes += length;
        interaction.Message(safe);
    }

    private static string InertText(string text)
    {
        var safe = new StringBuilder();
        foreach (Rune rune in text.EnumerateRunes())
        {
            if (Rune.IsControl(rune) && rune.Value is not ('\r' or '\n' or '\t') ||
                Rune.GetUnicodeCategory(rune) == System.Globalization.UnicodeCategory.Format)
                safe.Append($"\\u{{{rune.Value:X}}}");
            else
                safe.Append(rune);
        }
        return safe.ToString();
    }

    // Receiving CLOSE stops admission immediately. ProtocolEnded also waits
    // for our response and is used by the receive drain.
    internal bool AcceptsTerminalWork => !channelClosure.PeerClosed && !channelClosure.CloseRequested && !stop.IsCancellationRequested;
    internal Task PeerClosed => channelClosure.ProtocolEnded;
    internal Exception? PeerCloseFailure => channelClosure.Failure;

    public async ValueTask<int> DeliverPayloadAsync(Memory<byte> buffer, TerminalPayloadConsumer consume, CancellationToken token)
    {
        await receive.WaitAsync(token).ConfigureAwait(false);
        try
        {
            var (count, source) = await ReadTerminalPayloadAsync(buffer, token).ConfigureAwait(false);
            if (count == 0) return 0;
            await consume(source, buffer[..count].ToArray(), CancellationToken.None).ConfigureAwait(false);
            lock (creditGate) deliveredTerminalBytes += count;
            Acknowledge(count);
            return count;
        }
        finally { receive.Release(); }
    }

    private async ValueTask<(int Count, TerminalReceiveSource Source)> ReadTerminalPayloadAsync(
        Memory<byte> buffer, CancellationToken token)
    {
        while (true)
        {
            Task? paused = null;
            lock (creditGate)
            {
                int limit = resumeDelivery is null ? buffer.Length : terminalStartup.Limit(deliveredTerminalBytes, buffer.Length);
                if (limit == 0 && resumeDelivery is not null) paused = resumeDelivery.Task;
                else if (incomingCount != 0) return ReadBuffered(buffer.Span[..limit]);
                else if (channelClosure.ReceiveEnded) return default;
            }
            if (paused is not null)
            {
                await paused.WaitAsync(token).ConfigureAwait(false);
                continue;
            }
            if (!await incomingReady.Reader.WaitToReadAsync(token).ConfigureAwait(false))
            {
                // Closing may race with the final buffer notification.
                lock (creditGate) if (incomingCount == 0) return default;
                continue;
            }
            incomingReady.Reader.TryRead(out _);
        }
    }

    private (int Count, TerminalReceiveSource Source) ReadBuffered(Span<byte> buffer)
    {
        bool standardError = standardErrorBytes[incomingStart];
        var source = standardError ? TerminalReceiveSource.StandardError : TerminalReceiveSource.Data;
        int limit = Math.Min(buffer.Length, incomingCount);
        int count = 0;
        int offset = incomingStart;
        while (count < limit && standardErrorBytes[offset] == standardError)
        {
            buffer[count++] = incoming[offset];
            offset = (offset + 1) & (ReceiveWindow - 1);
        }
        incomingStart = offset;
        incomingCount -= count;
        return (count, source);
    }

    private void EnqueueTerminalPayload(ReadOnlySpan<byte> bytes, bool standardError)
    {
        lock (creditGate)
        {
            if (bytes.Length > incoming.Length - incomingCount)
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelWindow);
            int start = (incomingStart + incomingCount) & (ReceiveWindow - 1);
            int first = Math.Min(bytes.Length, incoming.Length - start);
            bytes[..first].CopyTo(incoming.AsSpan(start));
            bytes[first..].CopyTo(incoming);
            for (int i = 0; i < bytes.Length; i++)
                standardErrorBytes[(start + i) & (ReceiveWindow - 1)] = standardError;
            incomingCount += bytes.Length;
            enqueuedTerminalBytes += bytes.Length;
        }
        incomingReady.Writer.TryWrite(true);
    }

    public async ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken) =>
        _ = await WriteChannelAsync(buffer, cancellationToken, new(buffer.Length)).ConfigureAwait(false);

    internal ValueTask<int> WriteChannelAsync(ReadOnlyMemory<byte> buffer, CancellationToken token, SshSendProgress progress,
        Action? onFirstSubmission = null, InputCutoff? cutoff = null) =>
        WriteObservedAsync(buffer, token, cutoff?.Token ?? default, default, progress, onFirstSubmission, cutoff: cutoff);

    internal ValueTask<int> WriteBoundedPayloadAsync(ReadOnlyMemory<byte> data, ReadOnlyMemory<int> encodedEnds, CancellationToken lifetime,
        CancellationToken stopInput, SshSendProgress progress, Action? onFirstSubmission = null,
        CancellationToken beforeFirstSubmission = default, Func<bool>? stopRequested = null) =>
        WriteObservedAsync(data, lifetime, stopInput, encodedEnds, progress, onFirstSubmission, beforeFirstSubmission, stopRequested);

    private async ValueTask<int> WriteObservedAsync(ReadOnlyMemory<byte> buffer, CancellationToken lifetime,
        CancellationToken stopInput, ReadOnlyMemory<int> encodedEnds, SshSendProgress progress,
        Action? onFirstSubmission, CancellationToken beforeFirstSubmission = default, Func<bool>? stopRequested = null,
        InputCutoff? cutoff = null)
    {
        try
        {
            return await WriteChannelBytesAsync(buffer, lifetime, stopInput, encodedEnds, progress,
                onFirstSubmission, beforeFirstSubmission, stopRequested, cutoff).ConfigureAwait(false);
        }
        finally { progress.Settle(); }
    }

    private async ValueTask<int> WriteChannelBytesAsync(ReadOnlyMemory<byte> buffer, CancellationToken lifetime,
        CancellationToken stopInput, ReadOnlyMemory<int> encodedEnds, SshSendProgress progress,
        Action? onFirstSubmission, CancellationToken beforeFirstSubmission, Func<bool>? stopRequested, InputCutoff? cutoff)
    {
        using var linked = CancellationTokenSource.CreateLinkedTokenSource(lifetime, stop.Token);
        using var beforeUnit = stopInput.CanBeCanceled
            ? CancellationTokenSource.CreateLinkedTokenSource(linked.Token, stopInput) : null;
        using var beforeFirst = beforeFirstSubmission.CanBeCanceled
            ? CancellationTokenSource.CreateLinkedTokenSource(linked.Token, beforeFirstSubmission) : null;
        int submitted = 0;
        int? stopAt = null;
        while (submitted < buffer.Length)
        {
            linked.Token.ThrowIfCancellationRequested();
            if (cutoff?.IsStopped() == true)
            {
                stopAt ??= SessionTransport.WriteLimit(submitted, buffer.Length, cutoff.BoundaryAtOrAfter(submitted),
                    true, progress.State.Uncertain is not null);
                if (stopAt == submitted) return submitted;
            }
            bool finishing = stopAt.HasValue;
            bool boundary = cutoff is not null ? !finishing : beforeUnit is null || IsCompleteBoundary(submitted);
            int unitEnd = submitted;
            if (cutoff is null && beforeUnit is not null && !boundary)
                do { unitEnd++; } while (!IsCompleteBoundary(unitEnd));
            int end = stopAt ?? SessionTransport.WriteLimit(submitted, buffer.Length, unitEnd,
                cutoff is null && InputStopped());
            if (end == submitted) return submitted;
            CancellationToken admission = submitted == 0 && beforeFirst is not null ? beforeFirst.Token :
                boundary && beforeUnit is not null ? beforeUnit.Token : linked.Token;
            try
            {
                await send.WaitAsync(admission, payload: true).ConfigureAwait(false);
                Task? waitForCredit = null;
                try
                {
                    int count;
                    lock (creditGate)
                    {
                        count = progress.Reserve(channelWindow, creditGate, end, () => AcceptsTerminalWork, exchange.IsDue);
                        if (count == SshSendProgress.AwaitRekey)
                            waitForCredit = Task.WhenAny(rekeyCompleted.Task, creditChanged.Task);
                        else if (count == 0) waitForCredit = creditChanged.Task;
                    }
                    if (count > 0)
                    {
                        using var data = SshChannelFrame.Message(ChannelCommand.Data, peerChannel,
                            buffer.Span.Slice(submitted, count));
                        try
                        {
                            await packets.SendChannelAsync(data.Memory, stop.Token, admission, () =>
                            {
                                if (!finishing && cutoff?.IsStopped() == true) throw new OperationCanceledException(cutoff.Token);
                                if (cutoff is null && boundary && InputStopped()) throw new OperationCanceledException(stopInput);
                                if (submitted == 0) onFirstSubmission?.Invoke();
                            }, progress, count).ConfigureAwait(false);
                        }
                        catch (Exception error) when (error is TransportAdmissionRejectedException ||
                            SessionProtocolErrors.Code(error) == SessionProtocolError.SshChannelClosed ||
                            error is OperationCanceledException && progress.State.Uncertain is null && !stop.IsCancellationRequested)
                        {
                            lock (creditGate) SignalCredit();
                            throw;
                        }
                        submitted = progress.State.DefiniteBytes;
                    }
                }
                catch (Exception error) when (error is TransportAdmissionRejectedException ||
                    error is OperationCanceledException && (admission.IsCancellationRequested ||
                        !finishing && cutoff?.IsStopped() == true || cutoff is null && boundary && InputStopped()) &&
                    !stop.IsCancellationRequested &&
                    progress.State.Uncertain is null)
                {
                    throw;
                }
                catch (IOException error) when (SessionProtocolErrors.Code(error) == SessionProtocolError.SshChannelClosed)
                {
                    // Admission stopped before committing credit. The peer's CLOSE
                    // reply still needs this writer and the live packet stream.
                    throw;
                }
                catch (Exception error)
                {
                    FailPacketWrite(error);
                    throw;
                }
                finally { send.Release(); }
                if (waitForCredit is not null) await waitForCredit.WaitAsync(admission).ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (!finishing && cutoff?.IsStopped() == true && !linked.IsCancellationRequested &&
                progress.State.Uncertain is null)
            {
                // A queued packet was not issued. Reenter to finish only an already-started input unit.
            }
            catch (OperationCanceledException) when (boundary && InputStopped() && !linked.IsCancellationRequested &&
                progress.State.Uncertain is null)
            {
                return submitted;
            }
        }
        return submitted;

        bool IsCompleteBoundary(int offset) => encodedEnds.IsEmpty ? Utf8Cutoff(buffer.Span, offset) :
            offset == 0 || encodedEnds.Span.BinarySearch(offset) >= 0;
        bool InputStopped() => stopInput.IsCancellationRequested || stopRequested?.Invoke() == true;
    }

    private static bool Utf8Cutoff(ReadOnlySpan<byte> encoded, int index) =>
        index == 0 || index == encoded.Length ||
        ((encoded[index] & 0xc0) != 0x80 && (encoded[index - 1] != 13 || encoded[index] != 10));

    private void Acknowledge(int count)
    {
        if (stop.IsCancellationRequested || channelClosure.PeerClosed) return;
        int adjust = CollectCredit(count);
        if (adjust != 0) _ = ReturnCreditAsync(adjust);
    }

    private int CollectCredit(int count)
    {
        lock (creditGate) return channelWindow.Consume(count);
    }

    public async Task ResizeAsync(int width, int height, CancellationToken token)
    {
        if (width == columns && height == rows) return;
        var packet = NativeSshChannelStartup.Resize(peerChannel, width, height);
        await SendControlAsync(packet, token, requireTerminal: true).ConfigureAwait(false);
        columns = width;
        rows = height;
    }

    private async Task ReturnCreditAsync(int count)
    {
        try
        {
            await SubmitReceiveGrantsAsync(count, channelWindow, creditGate, peerChannel,
                (packet, commit) => SendControlAsync(packet, stop.Token, commit, requireTerminal: true)).ConfigureAwait(false);
        }
        catch (Exception exception) when (exception is IOException or SocketException or CryptographicException
            or OperationCanceledException or ObjectDisposedException)
        {
            if (!stop.IsCancellationRequested && AcceptsTerminalWork)
            {
                channelClosure.RecordFailure(exception);
                incomingReady.Writer.TryComplete(exception);
                Dispose();
            }
        }
    }

    private static async Task SubmitReceiveGrantsAsync(int count, SshChannelWindow window, object gate,
        uint peer, Func<ReadOnlyMemory<byte>, Action, Task> submit,
        Func<bool>? canContinue = null)
    {
        while (count != 0)
        {
            using var adjust = SshChannelFrame.Message(ChannelCommand.Adjust, peer, grant: (uint)count);
            int grant = count;
            await submit(adjust.Memory, () =>
            {
                lock (gate) window.CommitGrant(grant);
            }).ConfigureAwait(false);
            lock (gate) count = canContinue?.Invoke() == false ? 0 : window.CompleteGrant();
        }
    }

    private void CountOpenControl()
    {
        if (terminalState != OpenState.Pending) return;
        mux.Advance(NativeSshMux.Event.OpenControl);
    }

    private void NoteLiveness()
    {
        mux.Advance(NativeSshMux.Event.Received, Environment.TickCount64);
    }

    private async Task ReceiveAsync()
    {
        Task<byte[]>? read = null;
        Task? transferredRead = null;
        try
        {
            NoteLiveness();
            read = TakePromptRead() ?? packets.ReadAsync(stop.Token).AsTask();
            Task timer = Task.Delay(TimeSpan.FromSeconds(1), stop.Token);
            while (!channelClosure.PeerClosed && !stop.IsCancellationRequested)
            {
                if (await Task.WhenAny(read, timer).ConfigureAwait(false) == timer)
                {
                    timer = Task.Delay(TimeSpan.FromSeconds(1), stop.Token);
                    bool starting;
                    lock (startupGate) starting = channelStartup is not null;
                    var decision = mux.Advance(NativeSshMux.Event.Timer, Environment.TickCount64,
                        livenessEnabled ? livenessInterval : 0, starting, exchange.IsDue, channelClosure.PeerClosed);
                    if (decision == NativeSshMux.Decision.Probe) await SendProbeAsync().ConfigureAwait(false);
                    if (decision != NativeSshMux.Decision.Rekey) continue;
                    // Join the I/O if rekey times out, without retaining the
                    // completed task's payload through the following reads.
                    transferredRead = ObserveReadAsync(read);
                    var rekey = RekeyAsync(null, read);
                    read = null;
                    await rekey.ConfigureAwait(false);
                    transferredRead = null;
                }
                else
                {
                    byte[] packet = await read.ConfigureAwait(false);
                    read = null;
                    CountOpenControl();
                    var processing = ProcessAsync(packet, stop.Token);
                    packet = [];
                    await processing.ConfigureAwait(false);
                    bool initiate =
                        mux.Advance(NativeSshMux.Event.Ready, due: exchange.IsDue, closed: channelClosure.PeerClosed) == NativeSshMux.Decision.Rekey;
                    if (initiate) await RekeyAsync(null, null).ConfigureAwait(false);
                }
                // A confirmation can arrive under a held key. Do not issue
                // PTY until every intervening exchange and decision succeeds.
                if (terminalState == OpenState.Confirmed) terminalOpen.TrySetResult();
                NoteLiveness();
                if (channelClosure.PeerClosed) break;
                read = TakePromptRead() ?? packets.ReadAsync(stop.Token).AsTask();
            }
            incomingReady.Writer.TryComplete();
        }
        catch (Exception exception)
        {
            if (!stop.IsCancellationRequested) channelClosure.RecordFailure(exception);
            incomingReady.Writer.TryComplete(stop.IsCancellationRequested ? null : exception);
            Dispose();
        }
        finally
        {
            var failure = channelClosure.Failure ?? SessionProtocolErrors.Connection(SessionProtocolError.SshChannelClosed);
            if (terminalOpen.TrySetException(failure)) _ = terminalOpen.Task.Exception;
            terminalRequests.End(failure);
            // A timed-out exchange may still own its original stream read.
            EndTransferChannel();
            // End that read before the packet keys can be released.
            if ((read ?? transferredRead) is { IsCompleted: false } pending)
            {
                stop.Cancel();
                client.Dispose();
                try { await pending.ConfigureAwait(false); }
                catch (Exception exception) when (exception is IOException or SocketException or
                    OperationCanceledException or ObjectDisposedException or CryptographicException) { }
            }
            channelClosure.EndProtocol();
        }

        static async Task ObserveReadAsync(Task pending) =>
            await pending.ConfigureAwait(ConfigureAwaitOptions.SuppressThrowing);
    }

    private async Task ExchangeAndApproveAsync(byte[]? init, CancellationToken token,
        SshRemoteDeadline? stage = null, Queue<HostDecision>? approvals = null,
        Func<byte[], CancellationToken, ValueTask>? inFlight = null, Task<byte[]>? pendingRead = null)
    {
        SshHostKey host;
        using (var deadline = CancellationTokenSource.CreateLinkedTokenSource(token))
        {
            deadline.CancelAfter(wait);
            var exchanging = exchange.ExchangeAsync(deadline.Token, init, inFlight, pendingRead);
            init = null;
            pendingRead = null;
            host = await exchanging.ConfigureAwait(false);
        }
        var decision = new HostDecision(host, trust.Register(host));
        if (approvals is not null)
        {
            NativeSshControl.CheckApprovalCapacity(approvals.Count);
            approvals.Enqueue(decision);
            return;
        }
        if (trust.Allowed(decision.Generation)) return;

        // PTY and shell replies are handled by the pump. Startup may finish
        // independently, so detach its deadline before the caller disposes it.
        SshRemoteDeadline? active;
        lock (startupGate)
        {
            active = stage ?? channelStartup;
            active?.Pause();
        }
        transferDeadlines.SetPaused(true);
        try { await ApproveAsync(decision, stage?.Parent ?? token).ConfigureAwait(false); }
        finally
        {
            transferDeadlines.SetPaused(false);
            lock (startupGate)
                if (stage is not null || active == channelStartup) active?.Resume();
        }
    }

    private async Task RekeyAsync(byte[]? init, Task<byte[]>? pendingRead)
    {
        await send.WaitAsync(stop.Token).ConfigureAwait(false);
        try
        {
            var exchanging = ExchangeAndApproveAsync(init, stop.Token,
                inFlight: (packet, token) => ProcessAsync(packet, token, duringExchange: true),
                pendingRead: pendingRead);
            init = null;
            pendingRead = null;
            await exchanging.ConfigureAwait(false);
            while (deferredControls.TryPeek(out var reply))
            {
                trust.Flush(reply.Ticket);
                deferredControls.Dequeue();
                mux.Advance(NativeSshMux.Event.Flush, reply.Packet.Length);
                await packets.SendAsync(reply.Packet, stop.Token).ConfigureAwait(false);
            }
            lock (creditGate)
            {
                rekeyCompleted.TrySetResult();
                rekeyCompleted = NewSignal();
            }
        }
        catch (Exception error)
        {
            // Stop queued channel writes before handing the writer over after a failed trust decision or exchange.
            if (!stop.IsCancellationRequested) channelClosure.RecordFailure(error);
            incomingReady.Writer.TryComplete(stop.IsCancellationRequested ? null : error);
            Dispose();
            throw;
        }
        finally { send.Release(); }
    }

    internal async ValueTask ProcessAsync(byte[] packet, CancellationToken token, bool duringExchange = false)
    {
        var phase = terminalState == OpenState.Pending ? ControlPhase.Opening : ControlPhase.Connected;
        var decoded = NativeSshControl.Read(packet, phase);
        if (decoded.Action == ControlAction.Rekey)
        {
            if (duringExchange) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshControlMessage);
            mux.Advance(NativeSshMux.Event.PeerInit);
            var rekey = RekeyAsync(packet, null);
            packet = [];
            await rekey.ConfigureAwait(false);
            return;
        }
        if (HandleTransport(packet, decoded, out var controlReply))
        {
            if (controlReply is not null)
                await RespondAsync(controlReply, token, duringExchange).ConfigureAwait(false);
            return;
        }
        var frame = SshChannelFrame.Read(packet, out var target);
        if (terminalState == OpenState.Pending)
        {
            var decision = mux.Route(frame, channelClosure);
            if (decision == SshChannelFrame.Route.Refuse)
                throw SessionProtocolErrors.Connection(SessionProtocolError.SshStartupRefused);
            if (decision != SshChannelFrame.Route.Confirm)
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
            channelWindow.Open(frame.Window, frame.Maximum);
            return;
        }
        if (target == SshChannelFrame.Target.Transfer)
        {
            await ProcessTransferAsync(frame, packet, token, duringExchange).ConfigureAwait(false);
            return;
        }
        var route = mux.Route(frame, channelClosure);
        switch (route)
        {
            case SshChannelFrame.Route.Ignore:
                return;
            case SshChannelFrame.Route.Credit:
                uint amount = frame.Value;
                lock (creditGate)
                {
                    channelWindow.AddSend(amount);
                    SignalCredit();
                }
                break;
            case SshChannelFrame.Route.StandardError:
            case SshChannelFrame.Route.Payload:
            case SshChannelFrame.Route.Discard:
                byte[] bytes = frame.Payload(packet).ToArray();
                lock (creditGate) channelWindow.AcceptReceive(bytes.Length);
                if (bytes.Length != 0)
                {
                    if (route != SshChannelFrame.Route.Discard) EnqueueTerminalPayload(bytes, route == SshChannelFrame.Route.StandardError);
                    else Acknowledge(bytes.Length);
                }
                break;
            case SshChannelFrame.Route.Eof:
                channelClosure.ReceiveEof();
                incomingReady.Writer.TryWrite(true);
                break;
            case SshChannelFrame.Route.Close:
                lock (creditGate)
                {
                    channelClosure.ReceiveClose();
                    SignalCredit();
                }
                incomingReady.Writer.TryWrite(true);
                using (var close = ChannelMessage(ChannelCommand.Close))
                    await RespondCloseAsync(close.Memory, token, duringExchange).ConfigureAwait(false);
                // The pump completes ProtocolEnded after the exchange has
                // flushed any deferred CLOSE or recorded the write failure.
                break;
            case SshChannelFrame.Route.Request:
                // Keep metadata separate from the receive stream. EOF and close
                // still own the lifetime of later data and recording.
                lock (creditGate) channelClosure.RecordExit(in frame, packet, enqueuedTerminalBytes);
                if (frame.Response != ChannelCommand.None)
                {
                    using var response = ChannelMessage(frame.Response);
                    await RespondAsync(response.Memory, token, duringExchange).ConfigureAwait(false);
                }
                break;
            case SshChannelFrame.Route.Success:
            case SshChannelFrame.Route.Failure:
                bool accepted = route == SshChannelFrame.Route.Success;
                lock (creditGate)
                {
                    terminalRequests.Complete(accepted);
                    terminalStartup.Reply(startupAttempt, accepted, enqueuedTerminalBytes, channelClosure.State);
                    // Do not start the next output callback until startup advances.
                    // This also separates adjacent DATA packets in the same ring.
                    resumeDelivery = NewSignal();
                }
                break;
            default:
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
        }
    }

    private async Task RespondCloseAsync(ReadOnlyMemory<byte> close, CancellationToken token, bool defer)
    {
        if (defer)
        {
            if (channelClosure.ScheduleClosePacket())
                await RespondAsync(close, token, defer: true).ConfigureAwait(false);
            return;
        }
        await send.WaitAsync(token).ConfigureAwait(false);
        try
        {
            if (Volatile.Read(ref closed) != 0 || !channelClosure.ScheduleClosePacket()) return;
            try { await packets.SendAsync(close, token).ConfigureAwait(false); }
            catch (Exception error)
            {
                FailPacketWrite(error);
                throw;
            }
        }
        finally { send.Release(); }
    }

    public async ValueTask CloseAsync()
    {
        try { await DisconnectForDeliveryAsync().ConfigureAwait(false); }
        finally { await ReleaseReceiveAsync().ConfigureAwait(false); }
    }

    internal void StopInput()
    {
        lock (creditGate)
            if (channelClosure.RequestClose()) SignalCredit();
    }

    internal Task DisconnectForDeliveryAsync()
    {
        StopInput();
        lock (shutdownGate) return shutdown ??= CloseChannelAsync();
    }

    private async Task CloseChannelAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(2));
        try
        {
            if (Volatile.Read(ref closed) == 0)
            {
                using var close = ChannelMessage(ChannelCommand.Close);
                await RespondCloseAsync(close.Memory, deadline.Token, defer: false).ConfigureAwait(false);
                await channelClosure.ProtocolEnded.WaitAsync(deadline.Token).ConfigureAwait(false);
            }
        }
        catch (Exception exception) when (exception is IOException or SocketException or OperationCanceledException
            or ObjectDisposedException or CryptographicException or InvalidDataException) { }
        finally { Dispose(); }
        await packetKeysCleared.Task.ConfigureAwait(false);
    }

    internal async Task ReleaseReceiveAsync()
    {
        if (!channelClosure.BeginRelease())
        {
            await channelClosure.ActualRelease.ConfigureAwait(false);
            return;
        }
        await receive.WaitAsync().ConfigureAwait(false);
        try
        {
            lock (creditGate)
            {
                incomingCount = incomingStart = 0;
                incoming = [];
                standardErrorBytes = new System.Collections.BitArray(0);
            }
            incomingReady.Reader.TryRead(out _);
            receiveMemory.Dispose();
        }
        finally
        {
            receive.Release();
            channelClosure.EndRelease();
        }
    }

    private async Task SendProbeAsync()
    {
        using var request = ChannelMessage(ChannelCommand.KeepAlive);
        await SendControlAsync(request.Memory, stop.Token).ConfigureAwait(false);
    }

    private Task RespondAsync(ReadOnlyMemory<byte> response, CancellationToken token, bool defer)
    {
        if (!defer) return SendControlAsync(response, token);
        mux.Advance(NativeSshMux.Event.Defer, response.Length);
        byte[] saved = response.ToArray();
        deferredControls.Enqueue((trust.Defer(), saved));
        return Task.CompletedTask;
    }

    private SshWriter ChannelMessage(ChannelCommand command) =>
        SshChannelFrame.Message(command, peerChannel);

    private async Task SendControlAsync(ReadOnlyMemory<byte> packet, CancellationToken token,
        Action? committed = null, bool requireTerminal = false)
    {
        using var admission = CancellationTokenSource.CreateLinkedTokenSource(token, stop.Token);
        await send.WaitAsync(admission.Token).ConfigureAwait(false);
        try
        {
            await SubmitPacketAsync(packet, admission.Token, requireTerminal ? CommitTerminal : committed).ConfigureAwait(false);

            void CommitTerminal()
            {
                lock (creditGate)
                {
                    if (!AcceptsTerminalWork)
                        throw SessionProtocolErrors.Connection(SessionProtocolError.SshChannelClosed);
                    committed?.Invoke();
                }
            }
        }
        finally { send.Release(); }
    }

    // Control and transfer packets share one admission boundary. A refusal
    // before commitment leaves the transport available for the CLOSE reply.
    private async Task SubmitPacketAsync(ReadOnlyMemory<byte> packet, CancellationToken token, Action? committed,
        SshSendProgress? progress = null, int count = 0)
    {
        bool issued = false;
        void Commit()
        {
            committed?.Invoke();
            issued = true;
        }

        try
        {
            if (progress is null)
                await packets.SendAsync(packet, stop.Token, token, Commit).ConfigureAwait(false);
            else
                await packets.SendChannelAsync(packet, stop.Token, token, Commit, progress, count).ConfigureAwait(false);
        }
        catch (Exception error) when (!issued && (error is OperationCanceledException or SftpException ||
            SessionProtocolErrors.Code(error) == SessionProtocolError.SshChannelClosed)) { throw; }
        catch (Exception error)
        {
            FailPacketWrite(error);
            throw;
        }
    }

    private void FailPacketWrite(Exception error)
    {
        // Dispose cancels the reader. Publish the write failure first so
        // the receive loop cannot report a clean end of stream instead.
        if (!stop.IsCancellationRequested)
        {
            channelClosure.RecordFailure(error);
            incomingReady.Writer.TryComplete(error);
        }
        Dispose();
    }

    private void SignalCredit()
    {
        creditChanged.TrySetResult();
        creditChanged = NewSignal();
    }

    private static TaskCompletionSource NewSignal() => new(TaskCreationOptions.RunContinuationsAsynchronously);

    public void Dispose()
    {
        if (Interlocked.Exchange(ref closed, 1) != 0) return;
        trust.Cancel();
        stop.Cancel();
        client.Dispose();
        _ = ClearAsync();
    }

    private async Task ClearAsync()
    {
        try
        {
            if (pump is not null) await pump.ConfigureAwait(false);
            if (promptRead is { } pending)
                await ((Task)pending).ConfigureAwait(ConfigureAwaitOptions.SuppressThrowing);
            promptRead = null;
            heldReplies.Clear();
            await send.WaitAsync().ConfigureAwait(false);
            try { packets.Dispose(); }
            finally { send.Release(); }
            packetKeysCleared.TrySetResult();
        }
        catch (Exception exception) { packetKeysCleared.TrySetException(exception); }
    }

}
