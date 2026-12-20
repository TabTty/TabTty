using System.Buffers.Binary;
using System.Threading.Channels;
using TabTty.Core;

internal static class SshChannelRoutingTests
{
    private const uint TerminalPeer = 7, TransferPeer = 11, InitialCredit = 1024;

    public static async Task RunAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        await CheckDelayedNotificationAsync(token);
        var profile = ConnectionProfile.CreateSsh("SSH channels", "localhost", "fixture");
        var interaction = new SshInteraction((_, _) => Task.FromResult(true), (_, _) => Task.FromResult<VaultSecret?>(null));
        using var packets = new PacketStream();
        using var wire = new SshSessionWire(packets, packets, SshDestination.Parse("localhost", 22), profile, interaction);
        wire.CommitTerminalOpen();
        await wire.ProcessAsync(Frame(91, 0, TerminalPeer), token);
        await RejectAsync([20], SessionProtocolError.SshControlMessage, duringExchange: true);

        var original = await BeginTransferAsync(token);
        await RejectAsync(Frame(99, 0), SessionProtocolError.SshChannelFrame);
        await RejectAsync(Frame(100, 0), SessionProtocolError.SshChannelFrame);
        await RefuseSubsystemAsync(original);

        var replacement = await BeginTransferAsync(token);
        if (replacement.Id <= original.Id) throw new InvalidOperationException("Reused a retired SSH recipient.");
        for (byte kind = 91; kind <= 100; kind++)
        {
            if (kind is 96 or 97 or 99 or 100)
                await wire.ProcessAsync(Frame(kind, original.Id), token);
            else
                await RejectAsync(Frame(kind, original.Id), SessionProtocolError.SshChannelFrame);
            await RejectAsync(Frame(kind, replacement.Id + 1), SessionProtocolError.SshChannelFrame);
        }

        // Both channels still own their original balances while the subsystem request is pending.
        await CheckSendCreditAsync(0);
        await CheckSendCreditAsync(replacement.Id);
        await CheckReceiveCreditAsync(0, TerminalPeer);
        await CheckReceiveCreditAsync(replacement.Id, TransferPeer);
        await RefuseSubsystemAsync(replacement);

        using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
        var cancelled = await BeginTransferAsync(stop.Token);
        stop.Cancel();
        try
        {
            using var client = await cancelled.Client.WaitAsync(token);
            throw new InvalidOperationException("A cancelled subsystem request opened.");
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        await packets.NextAsync(97, token);
        await wire.ProcessAsync(Frame(99, cancelled.Id), token);
        await RejectAsync(Frame(99, cancelled.Id), SessionProtocolError.SshChannelFrame);
        await RejectAsync(Frame(100, cancelled.Id), SessionProtocolError.SshChannelFrame);
        await wire.ProcessAsync(Frame(97, cancelled.Id), token);

        var ended = await BeginTransferAsync(token);
        await wire.ProcessAsync(Frame(96, ended.Id), token);
        await packets.NextAsync(97, token);
        await wire.ProcessAsync(Frame(97, ended.Id), token);
        try
        {
            using var client = await ended.Client.WaitAsync(token);
            throw new InvalidOperationException("SFTP opened after EOF during the subsystem request.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.Disconnected) { }

        async Task<(uint Id, Task<SftpClient> Client)> BeginTransferAsync(CancellationToken cancellation)
        {
            var opening = wire.OpenTransferAsync("utf-8", cancellation);
            var packet = await packets.NextAsync(90, token);
            uint id = BinaryPrimitives.ReadUInt32BigEndian(packet.AsSpan(^12));
            await wire.ProcessAsync(Frame(91, id, TransferPeer), token);
            var request = await packets.NextAsync(98, token);
            if (!request.AsSpan().SequenceEqual("\x62\0\0\0\x0b\0\0\0\x09subsystem\x01\0\0\0\x04sftp"u8))
                throw new InvalidOperationException("Expected the SFTP subsystem request with want-reply.");
            return (id, opening);
        }

        async Task RefuseSubsystemAsync((uint Id, Task<SftpClient> Client) transfer)
        {
            // Refusal gives the pending subsystem request a distinct, observable outcome.
            await wire.ProcessAsync(Frame(100, transfer.Id), token);
            try
            {
                using var client = await transfer.Client.WaitAsync(token);
                throw new InvalidOperationException("The refused subsystem opened.");
            }
            catch (SftpException error) when (error.Failure == SftpFailure.SubsystemRefused) { }
            await packets.NextAsync(97, token);
            await wire.ProcessAsync(Frame(97, transfer.Id), token);
        }

        async Task RejectAsync(byte[] packet, SessionProtocolError expected, bool duringExchange = false)
        {
            try { await wire.ProcessAsync(packet, token, duringExchange); }
            catch (InvalidDataException error) when (SessionProtocolErrors.Code(error) == expected) { return; }
            throw new InvalidOperationException($"SSH accepted unexpected message {packet[0]}.");
        }

        async Task CheckSendCreditAsync(uint id)
        {
            // A grant up to the uint32 limit must fit exactly. One more byte must fail.
            uint room = uint.MaxValue - InitialCredit;
            await RejectAsync(Frame(93, id, room + 1), SessionProtocolError.SshChannelWindow);
            await wire.ProcessAsync(Frame(93, id, room), token);
        }

        async Task CheckReceiveCreditAsync(uint id, uint peer)
        {
            // Consume half of each advertised window and check the resulting WINDOW_ADJUST.
            var block = new byte[32768];
            block[0] = 42;
            var packet = Frame(id == 0 ? (byte)94 : (byte)95, id, data: block);
            var buffer = new byte[block.Length];
            for (int i = 0; i < 16; i++)
            {
                await wire.ProcessAsync(packet, token);
                if (id == 0 && await wire.DeliverPayloadAsync(buffer, (_, _, _) => Task.CompletedTask, token) != block.Length)
                    throw new InvalidOperationException("Unexpected terminal data length.");
            }
            if (id == 0 && !buffer.AsSpan().SequenceEqual(block))
                throw new InvalidOperationException("The terminal payload changed.");
            var grant = await packets.NextAsync(93, token);
            if (!grant.AsSpan().SequenceEqual(Frame(93, peer, 512 * 1024)))
                throw new InvalidOperationException($"Incorrect receive credit for SSH peer {peer}.");
        }
    }

    private sealed class ObservedRouter(NativeSshMux mux) : ISshChannelRouter
    {
        internal Action? AfterRoute { get; set; }
        internal Action? BeforeCommit { get; set; }

        public void Commit(uint channel)
        {
            BeforeCommit?.Invoke();
            mux.Commit(channel);
        }

        public SshChannelFrame.Route Route(SshChannelFrame frame, SshChannelClosure closure)
        {
            var route = mux.Route(frame, closure);
            AfterRoute?.Invoke();
            return route;
        }
    }

    private static async Task CheckDelayedNotificationAsync(CancellationToken token)
    {
        var mux = new NativeSshMux();
        var router = new ObservedRouter(mux);
        var requests = new SshChannelRequests(router);
        var closure = new SshChannelClosure();
        mux.Open(0);
        if (Receive(91) is not { Route: SshChannelFrame.Route.Confirm, Reply: null })
            throw new InvalidOperationException("Terminal OPEN was not confirmed.");

        foreach (bool acceptFirst in new[] { true, false })
        foreach (bool cancel in new[] { false, true })
        {
            using var observation = CancellationTokenSource.CreateLinkedTokenSource(token);
            var first = requests.RequestAsync(Submit, observation.Token);
            if (cancel)
            {
                observation.Cancel();
                try
                {
                    await first;
                    throw new InvalidOperationException("The first observer did not cancel.");
                }
                catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
            }
            try
            {
                await requests.RequestAsync(Submit, token);
                throw new InvalidOperationException("A second request replaced a pending request.");
            }
            catch (InvalidDataException error) when (SessionProtocolErrors.Code(error) == SessionProtocolError.SshChannelFrame) { }

            // Observe the commit call, admission to the router and completion separately.
            // Check the writer's wait state only while it is entering the registration gate.
            var entering = new TaskCompletionSource<Thread>(TaskCreationOptions.RunContinuationsAsynchronously);
            var admitted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var registered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            Task<bool>? next = null;
            router.BeforeCommit = () => admitted.SetResult();
            router.AfterRoute = () =>
            {
                next = Task.Run(() => requests.RequestAsync(commit =>
                {
                    entering.SetResult(Thread.CurrentThread);
                    commit();
                    registered.SetResult();
                    return Task.CompletedTask;
                }, token), token);
                entering.Task.Wait(token);
                var writer = entering.Task.Result;
                var spin = new SpinWait();
                while (!admitted.Task.IsCompleted && (writer.ThreadState & ThreadState.WaitSleepJoin) == 0)
                {
                    token.ThrowIfCancellationRequested();
                    spin.SpinOnce();
                }
                if (admitted.Task.IsCompleted)
                    throw new InvalidOperationException("A new request registered before SSH captured the previous observer.");
            };
            var delayed = ReceiveReply(acceptFirst);
            router.AfterRoute = null;
            if (next is null) throw new InvalidOperationException("The competing SSH request did not start.");
            // Complete registration before notifying the first observer.
            if (await Task.WhenAny(registered.Task, next).WaitAsync(token) != registered.Task)
                throw new InvalidOperationException("The competing SSH request ended before registration.");
            if (!admitted.Task.IsCompletedSuccessfully)
                throw new InvalidOperationException("Registration completed without reaching the SSH router.");
            router.BeforeCommit = null;
            bool firstAccepted = delayed.Notify();
            bool nextAccepted = ReceiveReply(!acceptFirst).Notify();
            if (firstAccepted != acceptFirst || nextAccepted == acceptFirst)
                throw new InvalidOperationException("SSH dispatch returned the wrong channel request result.");
            if (await next.WaitAsync(token) != nextAccepted || (!cancel && await first.WaitAsync(token) != firstAccepted))
                throw new InvalidOperationException("A past SSH reply reached the new observer.");
        }

        SshChannelDispatch Receive(byte kind) =>
            requests.Dispatch(SshChannelFrame.Read(Frame(kind, 0, TerminalPeer), out _), closure);

        SshChannelReply ReceiveReply(bool accepted) =>
            Receive(accepted ? (byte)99 : (byte)100).Reply
                ?? throw new InvalidOperationException("SSH dispatch lost the channel reply.");

        static Task Submit(Action commit)
        {
            commit();
            return Task.CompletedTask;
        }
    }

    private static byte[] Frame(byte kind, uint id, uint value = 1, byte[]? data = null)
    {
        using var packet = new SshWriter();
        packet.Byte(kind);
        packet.Number(id);
        switch (kind)
        {
            case 91: packet.Number(value); packet.Number(InitialCredit); packet.Number(32768); break;
            case 92: packet.Number(1); packet.Text(""); packet.Text(""); break;
            case 93: packet.Number(value); break;
            case 94: packet.String(data ?? [1]); break;
            case 95: packet.Number(1); packet.String(data ?? [1]); break;
            case 98: packet.Text("fixture"); packet.Byte(1); break;
        }
        return packet.Memory.ToArray();
    }

    private sealed class PacketStream : MemoryStream
    {
        private readonly Channel<byte[]> writes = Channel.CreateUnbounded<byte[]>();

        public override ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token = default)
        {
            // The fixture runs without encryption. Strip the packet header and random padding.
            return writes.Writer.WriteAsync(buffer[5..^buffer.Span[4]].ToArray(), token);
        }

        public async Task<byte[]> NextAsync(byte kind, CancellationToken token)
        {
            var packet = await writes.Reader.ReadAsync(token);
            if (packet[0] != kind) throw new InvalidOperationException($"Expected SSH {kind}, got {packet[0]}.");
            return packet;
        }
    }
}
