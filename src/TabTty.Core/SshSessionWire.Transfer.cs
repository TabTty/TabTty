namespace TabTty.Core;

internal sealed partial class SshSessionWire
{
    private static readonly ResourceQuota TransferBuffers = new(32 * 1024 * 1024, trackPeak: true);
    internal static long TransferBytesReserved => TransferBuffers.Used;
    internal static long PeakTransferBytesReserved => TransferBuffers.Peak;
    private readonly object transferGate = new();
    private TransferChannel? transfer;

    internal static ResourceReservation ReserveTransferStorage(int bytes)
    {
        try { return TransferBuffers.Reserve(bytes); }
        catch (ResourceLimitException error) { throw new SftpException(SftpFailure.Capacity, error); }
    }

    public async Task<SftpClient> OpenTransferAsync(string encoding, CancellationToken token)
    {
        TransferChannel channel;
        using var lifetime = CancellationTokenSource.CreateLinkedTokenSource(token, stop.Token);
        using var deadline = new SshRemoteDeadline(lifetime.Token, wait, transferDeadlines);
        bool ownsReopen = false;
        try
        {
            while (true)
            {
                Task previous;
                lock (transferGate)
                {
                    if (!AcceptsTerminalWork) throw new SftpException(SftpFailure.Disconnected);
                    deadline.Token.ThrowIfCancellationRequested();
                    uint id = mux.Reserve(transfer?.Closing == true, ownsReopen);
                    if (id != 0)
                    {
                        try { channel = new TransferChannel(this, id); }
                        catch { mux.Release(id); throw; }
                        transfer = channel;
                        break;
                    }
                    ownsReopen = true;
                    previous = transfer!.ActualRelease;
                }
                await previous.WaitAsync(deadline.Token).ConfigureAwait(false);
            }
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested && !stop.IsCancellationRequested)
        {
            throw new SftpException(SftpFailure.Timeout);
        }
        finally
        {
            if (ownsReopen) lock (transferGate) mux.LeaveWait();
        }
        bool sent = false;
        try
        {
            var sftp = new SftpClient(channel, encoding, wait);
            channel.BindParser(sftp);
            var startup = new NativeSshChannelStartup();
            await OpenAsync(startup.Open(channel.Id, ReceiveWindow, MaxChunk, sftp: true)).ConfigureAwait(false);
            var request = startup.Confirm(channel.PeerId);
            while (!request.IsEmpty)
            {
                await RequestAsync(request).ConfigureAwait(false);
                request = startup.Accepted();
            }
            await sftp.InitializeAsync(deadline).ConfigureAwait(false);
            return sftp;

            async Task OpenAsync(ReadOnlyMemory<byte> packet)
            {
                await SendTransferPacketAsync(packet, deadline.Token, () => channel.IsUsable, () =>
                {
                    channel.CommitOpen();
                    sent = true;
                }).ConfigureAwait(false);
                await channel.Opened.Task.WaitAsync(deadline.Token).ConfigureAwait(false);
            }

            async Task RequestAsync(ReadOnlyMemory<byte> packet)
            {
                var requested = await channel.Requests.RequestAsync(commit => SendTransferPacketAsync(packet, deadline.Token,
                    () => channel.IsUsable, commit), deadline.Token).ConfigureAwait(false);
                if (!requested.Success) throw new SftpException(SftpFailure.SubsystemRefused);
            }
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested && !stop.IsCancellationRequested)
        {
            if (sent) channel.Close(); else ReleaseTransferChannel(channel);
            throw new TimeoutException("SFTP startup timed out.");
        }
        catch { if (sent) channel.Close(); else ReleaseTransferChannel(channel); throw; }
    }

    private async Task SendTransferPacketAsync(ReadOnlyMemory<byte> packet, CancellationToken token,
        Func<bool>? canSend = null, Action? committed = null, bool payload = false,
        SshSendProgress? progress = null, int count = 0)
    {
        using var linked = CancellationTokenSource.CreateLinkedTokenSource(token, stop.Token);
        if (payload) await send.WaitForTransferAsync(linked.Token).ConfigureAwait(false);
        else await send.WaitAsync(linked.Token).ConfigureAwait(false);
        try
        {
            await SubmitPacketAsync(packet, linked.Token, () =>
            {
                if (canSend is not null && !canSend()) throw new SftpException(SftpFailure.Disconnected);
                committed?.Invoke();
            }, progress, count).ConfigureAwait(false);
        }
        finally { send.Release(); }
    }

    private async Task ProcessTransferAsync(SshChannelFrame frame, byte[] packet, CancellationToken token, bool defer)
    {
        TransferChannel? channel;
        lock (transferGate)
        {
            channel = transfer;
            if (channel is null || channel.Id != frame.Recipient)
            {
                if (mux.Route(frame, null) == SshChannelFrame.Route.Ignore) return;
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
            }
        }
        byte[]? response = channel.Process(frame, packet, out int discardedCredit);
        if (response is not null) await RespondAsync(response, token, defer).ConfigureAwait(false);
        channel.ScheduleDiscardedCredit(discardedCredit);
        if (channel.Finished) ReleaseTransferChannel(channel);
    }

    private void ReleaseTransferChannel(TransferChannel channel)
    {
        if (channel.BeginRelease()) _ = ReleaseTransferChannelAsync(channel);
    }

    private async Task ReleaseTransferChannelAsync(TransferChannel channel)
    {
        await channel.ReleaseAsync().ConfigureAwait(false);
        lock (transferGate)
        {
            if (transfer == channel)
            {
                mux.Release(channel.Id);
                transfer = null;
            }
        }
        channel.EndRelease();
    }

    private void EndTransferChannel()
    {
        TransferChannel? channel;
        lock (transferGate) channel = transfer;
        if (channel is not null) ReleaseTransferChannel(channel);
    }

    internal sealed class TransferChannel(SshSessionWire owner, uint id)
    {
        // The writer owns one frame (at most two paths plus protocol fields)
        // and one SSH DATA packet. Each response, partial or complete, belongs
        // to one occupied slot. VERSION precedes all other requests.
        private const int Capacity = 2 * 1024 * 1024;
        private const int FrameCapacity = 2 * 32768 + 64;
        private const int ReplyCapacity = SftpClient.ControlSlots * 262144 +
            SftpClient.FileSlots * (SftpClient.BlockSize + 9);
        // Copies handed to a provider can outlive both their request and the
        // channel. Charge a full block before each read, including short reads.
        private const int ConsumerSlots = 3;
        private const int Required = ReceiveWindow + MaxChunk + 5 + ReplyCapacity + FrameCapacity + MaxChunk + 32
            + ConsumerSlots * SftpClient.BlockSize;
        private readonly ResourceReservation memory = ReserveTransferStorage(
            Required <= Capacity ? Capacity : throw new SftpException(SftpFailure.Capacity));
        private byte[] outgoing = new byte[FrameCapacity];
        // One reference for the channel plus one per admitted response. Closing
        // can retire the channel while a continuation still owns its frame.
        private int memoryOwners = 1, consumers;

        internal void RetainResponse(bool consumer = false)
        {
            lock (gate)
            {
                if (memoryOwners == 0 || Closing || Finished)
                    throw new SftpException(SftpFailure.Disconnected);
                if (consumer)
                {
                    if (consumers >= ConsumerSlots) throw new SftpException(SftpFailure.Capacity);
                    consumers++;
                }
                memoryOwners++;
            }
        }

        internal void ReleaseStorage(bool consumer = false)
        {
            lock (gate)
            {
                if (consumer) consumers--;
                if (--memoryOwners == 0) memory.Dispose();
            }
        }
        private byte[] input = new byte[ReceiveWindow];
        private int inputStart, inputCount;
        private TaskCompletionSource? inputChanged;
        private Task? parserDelivery;
        private readonly object gate = new();
        private readonly SemaphoreSlim write = new(1);
        private TaskCompletionSource windowChanged = NewSignal();
        private long inputReceived;
        private uint peerId => owner.mux.Transfer(Id).Peer;
        internal uint PeerId => peerId;
        private readonly SshChannelWindow window = new SshChannelWindow(ReceiveWindow, MaxChunk);
        private bool Confirmed => owner.mux.Transfer(Id).State == OpenState.Confirmed;
        public void CommitOpen()
        {
            lock (gate) owner.mux.Open(Id);
        }
        private readonly SshChannelClosure closure = new();
        public uint Id { get; } = id;
        internal SshRemoteDeadline RequestDeadline(TimeSpan duration) =>
            new(CancellationToken.None, duration, owner.transferDeadlines);
        public bool Finished => closure.ProtocolEnded.IsCompleted;
        public bool Closing => closure.CloseRequested;
        public bool IsUsable { get { lock (gate) return owner.AcceptsTerminalWork && !Closing && !closure.ReceiveEnded && !Finished; } }
        public Task ActualRelease => closure.ActualRelease;
        public TaskCompletionSource Opened { get; } = NewSignal();
        public SshChannelRequests Requests { get; } = new(owner.mux, id);


        private SshWriter Message(ChannelCommand command) => SshChannelFrame.Message(command, peerId);

        public byte[]? Process(SshChannelFrame frame, byte[] packet, out int discardedCredit)
        {
            discardedCredit = 0;
            lock (gate)
            {
                var route = owner.mux.Route(frame, closure);
                switch (route)
                {
                    case SshChannelFrame.Route.Ignore:
                        return null;
                    case SshChannelFrame.Route.CloseLateOpen:
                        window.Open(frame.Window, frame.Maximum);
                        return CloseMessage();
                    case SshChannelFrame.Route.Confirm:
                        window.Open(frame.Window, frame.Maximum);
                        Opened.TrySetResult();
                        return null;
                    case SshChannelFrame.Route.Refuse:
                        Opened.TrySetException(new SftpException(SftpFailure.ChannelRefused));
                        closure.EndProtocol();
                        return null;
                    case SshChannelFrame.Route.Credit:
                        window.AddSend(frame.Value);
                        Signal();
                        return null;
                    case SshChannelFrame.Route.Payload:
                    case SshChannelFrame.Route.Discard:
                        ReadOnlySpan<byte> bytes = frame.Payload(packet);
                        window.AcceptReceive(bytes.Length);
                        if (Closing || bytes.IsEmpty) return null;
                        if (route == SshChannelFrame.Route.Discard)
                        {
                            discardedCredit = window.Consume(bytes.Length);
                            return null;
                        }
                        if (bytes.Length > input.Length - inputCount)
                            throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelWindow);
                        int offset = (inputStart + inputCount) & (ReceiveWindow - 1);
                        int first = Math.Min(bytes.Length, input.Length - offset);
                        bytes[..first].CopyTo(input.AsSpan(offset));
                        bytes[first..].CopyTo(input);
                        inputCount += bytes.Length;
                        inputReceived += bytes.Length;
                        owner.transferDeadlines.SetDelivering(true);
                        SignalInput();
                        return null;
                    case SshChannelFrame.Route.Eof:
                        closure.ReceiveEof();
                        SignalInput();
                        return null;
                    case SshChannelFrame.Route.Close:
                        closure.ReceiveClose();
                        closure.EndProtocol();
                        return CloseMessage();
                    case SshChannelFrame.Route.Request:
                        if (frame.Response == ChannelCommand.None || Closing) return null;
                        using (SshWriter failure = Message(frame.Response)) return failure.Memory.ToArray();
                    case SshChannelFrame.Route.Success:
                    case SshChannelFrame.Route.Failure:
                        Requests.Complete(route == SshChannelFrame.Route.Success);
                        return null;
                    default:
                        throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
                }
            }
        }

        public void BindParser(SftpClient parser)
        {
            lock (gate)
            {
                if (Closing || Finished || parserDelivery is not null)
                    throw new SftpException(SftpFailure.Disconnected);
                parserDelivery = Task.Run(() => DeliverAsync(parser));
            }
        }

        private async Task DeliverAsync(SftpClient parser)
        {
            SftpException failure;
            try
            {
                byte[] chunk = new byte[MaxChunk];
                while (true)
                {
                    int count = await ReadAsync(chunk).ConfigureAwait(false);
                    await parser.ConsumeAsync(chunk.AsMemory(0, count)).ConfigureAwait(false);
                    ReturnCredit(count);
                }
            }
            catch (SftpException error) { failure = error; }
            catch (Exception error) when (error is IOException or InvalidDataException or OperationCanceledException)
            {
                failure = new SftpException(SftpFailure.InvalidReply, error);
            }
            try { parser.CompleteInput(failure); }
            finally { owner.transferDeadlines.SetDelivering(false); }
        }

        private async ValueTask<int> ReadAsync(Memory<byte> output)
        {
            while (true)
            {
                Task changed;
                lock (gate)
                {
                    // A complete reply already queued before CLOSE still belongs
                    // to its request, even if the parser runs after shutdown.
                    if (inputCount != 0)
                    {
                        int count = Math.Min(output.Length, inputCount);
                        int first = Math.Min(count, input.Length - inputStart);
                        input.AsSpan(inputStart, first).CopyTo(output.Span);
                        input.AsSpan(0, count - first).CopyTo(output.Span[first..]);
                        inputStart = (inputStart + count) & (ReceiveWindow - 1);
                        inputCount -= count;
                        return count;
                    }
                    if (Closing || closure.ReceiveEnded || Finished) throw new SftpException(SftpFailure.Disconnected);
                    changed = (inputChanged ??= NewSignal()).Task;
                }
                await changed.ConfigureAwait(false);
            }
        }

        private void SignalInput()
        {
            inputChanged?.TrySetResult();
            inputChanged = null;
        }

        public async Task WriteAsync(NativeSftpRequest request, uint requestId, int length, CancellationToken token, SshSendProgress? progress = null,
            Action<long>? committed = null, Action? advanced = null)
        {
            int size = checked(length + 4);
            if ((uint)size > FrameCapacity) throw new SftpException(SftpFailure.Capacity);
            progress ??= new(size);
            bool admitted = false;
            try
            {
                await write.WaitAsync(token).ConfigureAwait(false);
                admitted = true;
                if (!IsUsable) throw new SftpException(SftpFailure.Disconnected);
                var data = outgoing.AsMemory(0, size);
                request.EncodeFrame(requestId, data.Span);
                while (!data.IsEmpty && progress.Result == SshSendProgress.Outcome.Resume)
                {
                    token.ThrowIfCancellationRequested();
                    int offset = progress.State.DefiniteBytes;
                    Task? rekey;
                    lock (owner.creditGate) rekey = owner.exchange.IsDue ? owner.rekeyCompleted.Task : null;
                    Task signal;
                    int count;
                    lock (gate)
                    {
                        count = progress.Reserve(window, gate, data.Length, () => IsUsable, rekey is not null, isTransfer: true);
                        signal = windowChanged.Task;
                    }
                    if (count <= 0)
                    {
                        if (count == SshSendProgress.AwaitRekey) signal = Task.WhenAny(rekey!, signal);
                        await signal.WaitAsync(token).ConfigureAwait(false);
                        continue;
                    }
                    using var packet = SshChannelFrame.Message(ChannelCommand.Data, peerId, data.Span.Slice(offset, count));
                    try
                    {
                        await owner.SendTransferPacketAsync(packet.Memory, token, null,
                            () =>
                            {
                                // The channel lock also protects the incoming byte position.
                                if (progress.FinalPacket) committed?.Invoke(inputReceived);
                            },
                            payload: true, progress: progress, count: count).ConfigureAwait(false);
                    }
                    catch (Exception error) when (progress.Result == SshSendProgress.Outcome.FinalUncertain)
                    {
                        throw new SshFrameSubmissionUncertainException(error);
                    }
                    if (progress.Result == SshSendProgress.Outcome.Resume)
                    {
                        advanced?.Invoke();
                        await Task.Yield();
                    }
                }
            }
            finally
            {
                try
                {
                    progress.Settle();
                    if (progress.Result is SshSendProgress.Outcome.Interrupted or SshSendProgress.Outcome.Uncertain)
                        Close();
                }
                finally
                {
                    if (admitted)
                    {
                        if (outgoing.Length != 0) outgoing.AsSpan(0, size).Clear();
                        write.Release();
                    }
                }
            }
        }

        private void ReturnCredit(int count)
        {
            int grant;
            lock (gate)
            {
                // Only the matching request was refreshed by ConsumeAsync.
                if (inputCount == 0) owner.transferDeadlines.SetDelivering(false);
                grant = Closing ? 0 : window.Consume(count);
            }
            if (grant != 0) _ = ReturnDiscardedAsync(grant);
        }

        public void ScheduleDiscardedCredit(int grant)
        {
            if (grant != 0) _ = ReturnDiscardedAsync(grant);
        }

        private async Task ReturnDiscardedAsync(int grant)
        {
            try { await ReturnAsync(grant).ConfigureAwait(false); }
            catch (Exception) when (owner.stop.IsCancellationRequested) { }
        }

        private async Task ReturnAsync(int count)
        {
            try
            {
                await SubmitReceiveGrantsAsync(count, window, gate, peerId,
                    (packet, commit) => owner.SendTransferPacketAsync(packet, owner.stop.Token,
                        () => !Closing && !Finished, commit), () => !Closing).ConfigureAwait(false);
            }
            catch (SftpException error) when (error.Failure == SftpFailure.Disconnected) { }
        }

        private byte[]? CloseMessage()
        {
            closure.RequestClose();
            Signal();
            SignalInput();
            if (!Confirmed || !closure.ScheduleClosePacket()) return null;
            using var packet = Message(ChannelCommand.Close);
            return packet.Memory.ToArray();
        }

        private void Signal()
        {
            windowChanged.TrySetResult();
            windowChanged = NewSignal();
        }

        public void Close()
        {
            lock (gate)
            {
                if (!closure.RequestClose()) return;
                Signal();
                SignalInput();
            }
            _ = CloseAsync();
        }

        private async Task CloseAsync()
        {
            await write.WaitAsync().ConfigureAwait(false);
            try
            {
                byte[]? packet;
                lock (gate) packet = CloseMessage();
                if (packet is not null) await owner.SendTransferPacketAsync(packet, owner.stop.Token).ConfigureAwait(false);
            }
            catch (Exception) when (owner.stop.IsCancellationRequested) { }
            finally { write.Release(); }
        }

        internal Task DrainAcceptedInputAsync()
        {
            lock (gate) return parserDelivery ?? Task.CompletedTask;
        }

        public bool BeginRelease() => closure.BeginRelease();
        public void EndRelease() => closure.EndRelease();

        public async Task ReleaseAsync()
        {
            Task parser;
            lock (gate)
            {
                closure.RequestClose();
                Signal();
                var failure = new SftpException(SftpFailure.Disconnected);
                Opened.TrySetException(failure);
                Requests.End(failure);
                SignalInput();
                parser = parserDelivery ?? Task.CompletedTask;
            }
            await parser.ConfigureAwait(false);
            lock (gate)
            {
                inputCount = 0;
                input = [];
            }
            await write.WaitAsync().ConfigureAwait(false);
            try
            {
                await owner.send.WaitAsync().ConfigureAwait(false);
                try
                {
                    outgoing = [];
                    ReleaseStorage();
                }
                finally { owner.send.Release(); }
            }
            finally { write.Release(); }
        }
    }
}

internal sealed class SshFrameSubmissionUncertainException(Exception cause)
    : IOException("The last SSH packet of an SFTP request may have been submitted.", cause);
