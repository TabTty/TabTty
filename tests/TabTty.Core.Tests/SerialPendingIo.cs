using System.Buffers;
using System.IO.Pipes;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
using TabTty.Core;

internal static class SerialPendingIo
{
    internal static async Task RejectControlsAfterDisconnectAsync(bool readFailure)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var peer = new BreakPeer();
        var transport = new SessionTransport(peer, ConnectionProfile.CreateSerial("Signals", new("COM1")),
            (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        await transport.StartAsync(timeout.Token);
        Task pending, closing;
        using (await transport.EnterSerialControlAsync(timeout.Token))
        {
            pending = transport.SendSerialBreakAsync(timeout.Token);
            if (pending.IsCompleted) throw new IOException("BREAK bypassed the current reply.");
            if (readFailure)
            {
                peer.FailRead = true;
                try { await transport.ReceiveAsync(timeout.Token); throw new IOException("No read error."); }
                catch (SerialLineException) { }
                if (transport.Progress.CanSubmit) throw new IOException("Read failure left submission open.");
                closing = transport.ActualRelease;
            }
            else closing = transport.DisconnectAsync();
        }
        try { await pending.WaitAsync(timeout.Token); throw new IOException("Queued BREAK completed after disconnect."); }
        catch (TransportClosedException) { }
        if (peer.Started.Task.IsCompleted) throw new IOException("Queued BREAK ran after disconnect.");
        foreach (bool dtr in new[] { true, false })
        {
            try { transport.SetSerialLine(dtr, false); throw new IOException("Accepted a closed line change."); }
            catch (TransportClosedException) { }
        }
        await closing.WaitAsync(timeout.Token);
    }

    internal static async Task RejectDuringReceiveFinalizationAsync(bool overrun)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var token = timeout.Token;
        var peer = new BreakPeer { FailRead = !overrun, ReceiveError = overrun ? new SerialLineException(SerialReceiveFault.Overrun) : null };
        var entered = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        var finish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var transport = new SessionTransport(peer, ConnectionProfile.CreateSerial("Fault", new("COM1")),
            (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask,
            receiveFailed: (bytes, _) => { entered.SetResult(bytes); return finish.Task; });
        await transport.StartAsync(token);
        Task pending;
        Task<ReceiveOutcome> read;
        try
        {
            using (await transport.EnterSerialControlAsync(token))
            {
                pending = transport.SendSerialBreakAsync(token);
                read = transport.ReceiveAsync(token);
                var prefix = await entered.Task.WaitAsync(token);
                if (transport.Progress.CanSubmit || transport.Status.Ready || transport.AcceptsTerminalWork ||
                    transport.Progress.ReceiveEnded || read.IsCompleted ||
                    !(overrun ? prefix.AsSpan().SequenceEqual("\u001b[5n"u8) : prefix.Length == 0))
                    throw new IOException("Serial receive loss must seal submission before preserving the prefix.");
                foreach (bool dtr in new[] { true, false })
                {
                    try { transport.SetSerialLine(dtr, false); throw new IOException("Accepted line change during finalization."); }
                    catch (TransportClosedException) { }
                }
            }
            try { await pending.WaitAsync(token); throw new IOException("BREAK ran during finalization."); }
            catch (TransportClosedException) { }
            if (peer.Started.Task.IsCompleted) throw new IOException("Device received BREAK.");
        }
        finally { finish.TrySetResult(); }
        try { await read.WaitAsync(token); throw new IOException("Receive loss was hidden."); }
        catch (SerialLineException error) when (!overrun || ReferenceEquals(error, peer.ReceiveError)) { }
        await transport.ActualRelease.WaitAsync(token);
    }

    internal static async Task RejectBeforeDriverWriteAsync()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var token = timeout.Token;
        foreach (int prefix in new[] { 0, 1024 })
        foreach (bool paste in new[] { false, true })
        {
            var peer = new BreakPeer { RejectAt = prefix };
            var transport = new SessionTransport(peer, ConnectionProfile.CreateSerial("Stopped", new("COM1")),
                (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
            await transport.StartAsync(token);
            try
            {
                var expected = prefix == 0 ? TransportSubmission.NotIssued : TransportSubmission.Partial;
                byte[] bytes = new byte[1025];
                if (paste)
                {
                    try
                    {
                        await transport.WriteBoundedPayloadAsync(bytes, Enumerable.Range(1, bytes.Length).ToArray(),
                            token, default);
                        throw new IOException("The stopped paste succeeded.");
                    }
                    catch (PasteWriteException error) when (error.InnerException is TransportClosedException &&
                        error.Submission == expected && error.LastWrite == TransportSubmission.NotIssued &&
                        error.DefiniteBytes == prefix && error.PendingBytes == 0) { }
                }
                else
                {
                    var result = await transport.SubmitPayloadAsync(bytes, token);
                    if (result.Status != expected || result.DefiniteBytes != prefix || result.PendingBytes != 0 ||
                        result.Error is not TransportClosedException)
                        throw new IOException($"Misreported a pre-driver rejection at {prefix}: {result.Status}.");
                }
                if (peer.Bytes.Length != prefix) throw new IOException("The stopped write reached the driver.");
            }
            finally { await transport.DisconnectAsync().WaitAsync(token); }
        }
    }

    internal static async Task CancelBeforeDriverWriteAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var wire = new NativeSerialSessionWire(new SafeFileHandle(), new("COM1"));
        var transport = new SessionTransport(wire, ConnectionProfile.CreateSerial("Cancel", new("COM1")),
            (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        await transport.StartAsync(deadline.Token);
        try
        {
            using var normal = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
            var result = await transport.SubmitPayloadAsync([1], normal.Token, onFirstSubmission: normal.Cancel);
            if (!result.DefinitelyUnsent || result.PendingBytes != 0 || result.Error is not OperationCanceledException)
                throw new IOException($"Cancelled before driver submission: {result.Status}.");
            using var paste = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
            try
            {
                await transport.WriteBoundedPayloadAsync([1], [1], paste.Token, default,
                    onFirstSubmission: paste.Cancel);
                throw new IOException("Cancelled paste reached the driver.");
            }
            catch (PasteWriteException error) when (error.InnerException is OperationCanceledException &&
                error.Submission == TransportSubmission.NotIssued && error.LastWrite == TransportSubmission.NotIssued &&
                error.DefiniteBytes == 0 && error.PendingBytes == 0) { }
        }
        finally { await transport.DisconnectAsync().WaitAsync(deadline.Token); }
    }

    // A small Windows pipe exercises real overlapped completion and cancellation.
    // The COM driver and its modem signals require separate device acceptance.
    internal static async Task CheckAsync()
    {
        if (!OperatingSystem.IsWindows()) return;
        await SoftStopBeforeWriteAsync();
        await BreakBeforeWriteAsync();
        await StopBeforeWriteAsync(disconnect: false);
        await StopBeforeWriteAsync(disconnect: true);
        await CheckPipeAsync(closeDuringWrite: true);
        await CheckPipeAsync(closeDuringWrite: false);
    }

    private static async Task BreakBeforeWriteAsync()
    {
        using var folder = new TemporaryDirectory();
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        string path = Path.Combine(folder.Path, "break.bin");
        using var device = CreateFile(path, 0x40000000, 0, 0, 1, 0x40000000, 0);
        if (device.IsInvalid) throw new Win32Exception(Marshal.GetLastPInvokeError());
        var calls = new List<SerialSignal>();
        var control = new SerialControl(signal => { calls.Add(signal); return 0; });
        using var wire = new NativeSerialSessionWire(device, new("COM1"), control);
        using var held = new HeldWrite(limit.Token);
        var writing = wire.WriteSomeAsync(held.Memory, limit.Token);
        await held.Entered.Task.WaitAsync(limit.Token);
        var pulse = wire.SendBreakAsync(limit.Token);
        held.Continue.Set();
        try { await writing; throw new IOException("A write held before driver issuance overtook BREAK."); }
        catch (SerialBreakInProgressException) { }
        await pulse.WaitAsync(limit.Token);
        await wire.WriteAsync("K"u8.ToArray(), limit.Token);
        await wire.CloseAsync();
        if (!(await File.ReadAllBytesAsync(path, limit.Token)).AsSpan().SequenceEqual("K"u8) ||
            !calls.SequenceEqual([SerialSignal.StartBreak, SerialSignal.ClearBreak]))
            throw new IOException("Unexpected bytes or signal order across BREAK.");
        foreach (var (flow, allowed, signals) in new[]
        {
            ("rtsCts", true, new[] { SerialSignal.SetDtr, SerialSignal.ClearDtr }),
            ("dsrDtr", false, new[] { SerialSignal.SetRts, SerialSignal.ClearRts })
        })
        {
            calls.Clear();
            using var reopened = CreateFile(path, 0x40000000, 0, 0, 3, 0x40000000, 0);
            if (reopened.IsInvalid) throw new Win32Exception(Marshal.GetLastPInvokeError());
            var settings = new SerialSettings("COM1", FlowControl: flow);
            await using var next = new TerminalSession(new NativeSerialSessionWire(reopened, settings, control),
                ConnectionProfile.CreateSerial("Reopen", settings), null, 100);
            if (next.CanSetDtr != allowed || next.CanSetRts == allowed) throw new IOException("Wrong line ownership.");
            try { next.SetSerialLine(!allowed, true); throw new IOException("Handshake line was changed."); }
            catch (InvalidOperationException) { }
            next.SetSerialLine(allowed, true);
            next.SetSerialLine(allowed, false);
            if (!calls.SequenceEqual(signals)) throw new IOException("The driver received an unexpected signal.");
            await next.DeliverInputAsync(new(TerminalInputKind.Text, "R"), limit.Token);
            await next.DisposeAsync();
            await next.ReleaseRetainedOutputAsync();
            if (!(await File.ReadAllBytesAsync(path, limit.Token)).AsSpan().SequenceEqual("R"u8))
                throw new IOException("The replacement session did not own the port.");
        }
    }

    // Pin runs after worker admission, but before native submission.
    private sealed class HeldWrite(CancellationToken token) : MemoryManager<byte>
    {
        private readonly byte[] payload = [42];
        internal readonly TaskCompletionSource Entered = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal readonly ManualResetEventSlim Continue = new();
        public override Span<byte> GetSpan() => payload;
        public override MemoryHandle Pin(int elementIndex = 0)
        {
            Entered.TrySetResult();
            Continue.Wait(token);
            return payload.AsMemory(elementIndex).Pin();
        }
        public override void Unpin() { }
        protected override void Dispose(bool disposing) => Continue.Dispose();
    }

    private sealed class SerialPipe(PipeDirection direction) : IDisposable
    {
        private readonly string name = "TabTty-serial-" + Guid.NewGuid().ToString("N");
        private NamedPipeServerStream? peer;
        internal NamedPipeServerStream Peer => peer ?? throw new InvalidOperationException();

        internal async Task<NativeSerialSessionWire> ConnectAsync(CancellationToken token)
        {
            peer = new NamedPipeServerStream(name, direction, 1,
                PipeTransmissionMode.Byte, PipeOptions.Asynchronous, 1024, 1024);
            var connected = peer.WaitForConnectionAsync(token);
            // Open the native end without binding it to the CLR's completion port.
            uint access = direction switch
            {
                PipeDirection.In => 0x40000000,
                PipeDirection.Out => 0x80000000,
                _ => 0xC0000000,
            };
            var handle = CreateFile(@"\\.\pipe\" + name, access, 0, 0, 3, 0x40000000, 0);
            try
            {
                if (handle.IsInvalid) throw new Win32Exception(Marshal.GetLastPInvokeError());
                await connected;
                return new NativeSerialSessionWire(handle, new("COM1"));
            }
            catch
            {
                handle.Dispose();
                throw;
            }
        }

        public void Dispose() => peer?.Dispose();
    }

    private static async Task SoftStopBeforeWriteAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        using var pipe = new SerialPipe(PipeDirection.In);
        using var wire = await pipe.ConnectAsync(token);
        var transport = new SessionTransport(wire, ConnectionProfile.CreateSerial("Soft stop", new("COM1")),
            (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        await transport.StartAsync(token);
        try
        {
            using var stop = new CancellationTokenSource();
            int count = await transport.WriteBoundedPayloadAsync("AB"u8.ToArray(), [1, 2], token, new(stop.Token),
                onFirstSubmission: stop.Cancel);
            if (count != 0) throw new IOException("Stopped paste reached the driver.");

            using var revoked = new CancellationTokenSource();
            var result = await transport.SubmitPayloadAsync("C"u8.ToArray(), token, revoked.Cancel,
                new(new(default, revoked.Token), offset => offset, null));
            if (!result.DefinitelyUnsent) throw new IOException("Revocation lost before driver admission.");

            // The worker is already inside Pin. Only the native admission check can stop it.
            foreach (bool revokeLease in new[] { true, false })
            {
                using var held = new HeldWrite(token);
                using var source = new CancellationTokenSource();
                var signals = revokeLease ? new InputStop(default, source.Token) : new InputStop(default, default, source.Token);
                var pending = wire.WriteSomeAsync(held.Memory, token, signals).AsTask();
                await held.Entered.Task.WaitAsync(token);
                source.Cancel();
                held.Continue.Set();
                try { await pending; throw new IOException("Issued after pin cancellation."); }
                catch (WriteNotIssuedException) { }
            }

            if (await wire.WriteSomeAsync("K"u8.ToArray(), token, new(token)) != 1)
                throw new IOException("Shared stop and lifetime token prevented submission.");
            var received = new byte[1];
            await pipe.Peer.ReadExactlyAsync(received, token);
            if (received[0] != 'K') throw new IOException("Stopped input reached the peer.");
        }
        finally { await transport.DisconnectAsync().WaitAsync(token); }
    }

    private static async Task StopBeforeWriteAsync(bool disconnect)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        using var pipe = new SerialPipe(PipeDirection.InOut);
        using var wire = await pipe.ConnectAsync(token);
        var peer = pipe.Peer;
        var faulted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var drain = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var transport = new SessionTransport(wire, ConnectionProfile.CreateSerial("Stop", new("COM1")),
            (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask,
            receiveFailed: (bytes, error) =>
            {
                if (!bytes.AsSpan().SequenceEqual("A"u8) || error is not SerialLineException { Fault: SerialReceiveFault.StatusQuery })
                    throw new IOException("Missing serial prefix or line status error.");
                faulted.TrySetResult();
                return drain.Task.WaitAsync(token);
            });
        await transport.StartAsync(token);
        using var held = new HeldWrite(token);
        var write = transport.SubmitPreparedAsync(held.Memory, token).AsTask();
        Task<ReceiveOutcome>? read = null;
        try
        {
            await held.Entered.Task.WaitAsync(token);
            if (disconnect) _ = transport.DisconnectAsync();
            else
            {
                read = transport.ReceiveAsync(token);
                await peer.WriteAsync("A"u8.ToArray(), token);
                if (await Task.WhenAny(faulted.Task, read).WaitAsync(token) == read)
                    throw new IOException("Reader exited before staging the fault.", read.Exception);
            }
            held.Continue.Set();
            var result = await write.WaitAsync(token);
            if (result.Status != TransportSubmission.NotIssued || result.DefiniteBytes != 0 || result.PendingBytes != 0)
                throw new IOException($"Worker issued a stopped write: {result.Status}.");
        }
        finally
        {
            held.Continue.Set();
            drain.TrySetResult();
            await transport.DisconnectAsync().WaitAsync(TimeSpan.FromSeconds(5));
        }
        if (read is not null)
        {
            try { await read.WaitAsync(token); throw new IOException("Missing read failure."); }
            catch (SerialLineException error) when (error.Fault == SerialReceiveFault.StatusQuery) { }
        }
        if (await peer.ReadAsync(new byte[1], token) != 0) throw new IOException("Stopped byte reached the peer.");
    }

    private static async Task CheckPipeAsync(bool closeDuringWrite)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var pipe = new SerialPipe(PipeDirection.In);
        using var wire = await pipe.ConnectAsync(deadline.Token);
        var peer = pipe.Peer;
        await wire.WriteAsync("probe"u8.ToArray(), deadline.Token);
        var observed = new byte[5];
        await peer.ReadExactlyAsync(observed, deadline.Token);
        if (!observed.AsSpan().SequenceEqual("probe"u8)) throw new IOException("Wrong overlapped write payload.");

        byte[] block = new byte[1024];
        await wire.WriteAsync(block, deadline.Token);
        using var wait = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
        var pending = wire.WriteSomeAsync(block, wait.Token).AsTask();
        await Task.Delay(50, deadline.Token);
        if (pending.IsCompleted) throw new InvalidOperationException("The pipe did not hold the write.");
        if (closeDuringWrite)
        {
            await wire.CloseAsync().AsTask().WaitAsync(deadline.Token);
            try { await pending; throw new InvalidOperationException("Close did not settle the outstanding write."); }
            catch (IOException) { }
            await wire.CloseAsync();
            return;
        }
        using var breakWait = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
        var sendBreak = wire.SendBreakAsync(breakWait.Token);
        breakWait.Cancel();
        try { await sendBreak; throw new InvalidOperationException("BREAK passed a pending write."); }
        catch (OperationCanceledException) when (!deadline.IsCancellationRequested) { }
        // Hold the native write open across admission. Device release must
        // not be needed to prevent a stale signal when the write drains.
        var stale = wire.SendBreakAsync(deadline.Token);
        if (stale.IsCompleted) throw new IOException("Expected a pending native write.");
        wire.StopSubmissions();
        wait.Cancel();
        try { await pending.WaitAsync(deadline.Token); throw new InvalidOperationException("Pending write survived cancellation."); }
        catch (OperationCanceledException) when (wait.IsCancellationRequested && !deadline.IsCancellationRequested) { }
        try { await stale.WaitAsync(deadline.Token); throw new IOException("BREAK issued after shutdown."); }
        catch (TransportClosedException) { }
        try { await wire.WriteSomeAsync(block, deadline.Token); throw new IOException("Write admitted after shutdown."); }
        catch (TransportClosedException) { }
    }

    [DllImport("kernel32.dll", EntryPoint = "CreateFileW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafeFileHandle CreateFile(string name, uint access, uint share, nint attributes,
        uint disposition, uint flags, nint template);

    internal static async Task ReadWithFailedStatusAsync(bool closePeer = false)
    {
        if (!OperatingSystem.IsWindows()) return;
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = timeout.Token;
        using var pipe = new SerialPipe(PipeDirection.Out);
        using ISerialSessionWire wire = await pipe.ConnectAsync(token);
        var peer = pipe.Peer;
        if (!closePeer)
        {
            foreach (bool dtr in new[] { true, false })
            {
                var signal = dtr ? SerialSignal.SetDtr : SerialSignal.SetRts;
                try { wire.SetLine(dtr, true); throw new IOException("A pipe accepted a modem command."); }
                catch (SerialSignalException error) when (error.Signal == signal && error.InnerException is Win32Exception { NativeErrorCode: not 0 }) { }
            }
            try { await wire.SendBreakAsync(token); throw new IOException("A pipe accepted BREAK."); }
            catch (SerialSignalException error) when (error.Signal == SerialSignal.StartBreak && error.InnerException is Win32Exception { NativeErrorCode: not 0 }) { }
        }
        var file = new ArchitectureOwnershipContracts.HeldRecordingFile(holdFlush: true);
        file.CompleteFlush.SetResult();
        var recording = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => file);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateSerial("Status", new("COM1"), recordRaw: true), recording, 100);
        if (closePeer)
        {
            peer.Dispose();
            try { await session.ProcessOutputAsync(token); throw new InvalidOperationException("Missing read failure."); }
            catch (SerialLineException error) when (error.Fault == SerialReceiveFault.Read && error.InnerException is Win32Exception driver)
            {
                await session.DisposeAsync();
                if (session.RecordingStatus.Disposition != RecordingDisposition.Incomplete ||
                    !session.DrainRecordingNotices().Any(n => n.Failure.SerialFault == SerialReceiveFault.Read && n.Failure.Message == driver.Message))
                    throw new IOException("The recording notice lost the read operation or driver detail.");
            }
            await session.ReleaseRetainedOutputAsync();
            return;
        }
        var write = peer.WriteAsync("read-completed"u8.ToArray(), token);
        try { await session.ProcessOutputAsync(token); throw new InvalidOperationException("Missing COM status error."); }
        catch (SerialLineException error) when (error.Fault == SerialReceiveFault.StatusQuery) { }
        await write;
        await session.DisposeAsync();
        if (!file.Bytes.ToArray().AsSpan().SequenceEqual("read-completed"u8) ||
            !(await session.GetOutputAsync(token)).Contains("read-completed") ||
            session.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete, Failure.SerialFault: SerialReceiveFault.StatusQuery } ||
            !session.DrainRecordingNotices().Any(n => n.Failure.SerialFault == SerialReceiveFault.StatusQuery))
            throw new InvalidOperationException("The COM status failure lost received data or the recording failure reason.");
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task ReplyAndPasteAfterBreakAsync()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = timeout.Token;
        var wire = new BreakPeer();
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateSerial("BREAK", new("COM1")), null, 100);
        var breaking = session.SendBreakAsync(token);
        await wire.Started.Task.WaitAsync(token);
        try { await session.ProcessOutputAsync(token); }
        finally { wire.End.TrySetResult(); }
        await breaking;
        using var text = TerminalPaste.Create("paste");
        for (int i = 0; i < 2; i++)
            if (!await session.SendPasteAsync(text, 0, 0, cancellationToken: token))
                throw new IOException("A paste was rejected after BREAK.");
        if (!wire.Bytes.ToArray().AsSpan().SequenceEqual("\u001b[0npastepaste"u8))
            throw new IOException("Terminal response or paste was lost after BREAK.");
    }

    internal static async Task FailedBreakReleaseBlocksWritesAsync()
    {
        if (!OperatingSystem.IsWindows()) return;
        using var folder = new TemporaryDirectory();
        using var device = File.OpenHandle(Path.Combine(folder.Path, "serial.bin"), FileMode.CreateNew,
            FileAccess.ReadWrite, FileShare.None, FileOptions.Asynchronous);
        using var stop = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var started = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var calls = new List<SerialSignal>();
        var control = new SerialControl(signal =>
        {
            calls.Add(signal);
            if (signal == SerialSignal.StartBreak) started.TrySetResult();
            return signal == SerialSignal.ClearBreak && calls.Count == 2 ? 31 : 0;
        });
        using ISerialSessionWire wire = new NativeSerialSessionWire(device, new("COM1"), control);
        var sending = wire.SendBreakAsync(stop.Token);
        await started.Task.WaitAsync(stop.Token);
        stop.Cancel();
        try { await sending; throw new IOException("Missing BREAK release failure."); }
        catch (SerialSignalException error) when (error.Signal == SerialSignal.ClearBreak && error.InnerException is Win32Exception { NativeErrorCode: 31 }) { }
        try { await wire.WriteAsync("X"u8.ToArray(), CancellationToken.None); throw new IOException("Write accepted with BREAK unconfirmed."); }
        catch (SerialBreakInProgressException) { }
        await wire.CloseAsync();
        if (!calls.SequenceEqual(new[] { SerialSignal.StartBreak, SerialSignal.ClearBreak, SerialSignal.ClearBreak }))
            throw new IOException("The device closed without retrying BREAK release.");
    }

    internal static async Task DisconnectDuringBreakAsync(bool releaseSucceedsOnRetry)
    {
        if (!OperatingSystem.IsWindows()) return;
        using var folder = new TemporaryDirectory();
        using var device = File.OpenHandle(Path.Combine(folder.Path, "closing.bin"), FileMode.CreateNew,
            FileAccess.ReadWrite, FileShare.None, FileOptions.Asynchronous);
        int attempts = 0, releases = 0;
        var control = new SerialControl(signal =>
        {
            if (signal != SerialSignal.ClearBreak) return 0;
            if (++attempts == 1 || !releaseSucceedsOnRetry) return 31;
            releases++;
            return 0;
        });
        using ISerialSessionWire wire = new NativeSerialSessionWire(device, new("COM1"), control);
        var sending = wire.SendBreakAsync(CancellationToken.None);
        await CheckOutcome(async () => await wire.CloseAsync());
        await CheckOutcome(() => sending.WaitAsync(TimeSpan.FromSeconds(5)));
        if (!device.IsClosed || attempts != 2 || releases != (releaseSucceedsOnRetry ? 1 : 0))
            throw new IOException($"Close during BREAK made {attempts} release attempts with {releases} successful.");

        async Task CheckOutcome(Func<Task> operation)
        {
            try { await operation(); }
            catch (SerialSignalException error) when (!releaseSucceedsOnRetry && error.Signal == SerialSignal.ClearBreak &&
                error.InnerException is Win32Exception { NativeErrorCode: 31 }) { return; }
            if (!releaseSucceedsOnRetry) throw new IOException("An unconfirmed BREAK release reported success.");
        }
    }

    internal static async Task BreakKeepsConfirmedBroadcastPrefixAsync()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = timeout.Token;
        var peer = new BreakPeer(holdFirstWrite: true);
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateSerial("Prefix", new("COM1")), null, 100);
        await session.SetLocalEchoAsync("on", token);
        using var first = await session.PrepareInputAsync(new(TerminalInputKind.Text, new string('X', 2048)), null, token)
            ?? throw new IOException("Broadcast rejected during preparation.");
        var sending = first.SendAsync(token);
        await peer.WriteStarted.Task.WaitAsync(token);
        var breaking = session.SendBreakAsync(token);
        try
        {
            await peer.Started.Task.WaitAsync(token);
            peer.CompleteWrite.SetResult();
            await ExpectBreakAsync(sending);
            using var second = await session.PrepareInputAsync(new(TerminalInputKind.Text, "Y"), null, token)
                ?? throw new IOException("Second broadcast rejected during preparation.");
            await ExpectBreakAsync(second.SendAsync(token));
            if (first.DefinitePayloadBytes != 1024 || first.Submission != TransportSubmission.Partial ||
                second.DefinitePayloadBytes != 0 || second.Submission != TransportSubmission.NotIssued ||
                !peer.Bytes.ToArray().SequenceEqual(Enumerable.Repeat((byte)'X', 1024)) ||
                string.Concat(await session.GetOutputAsync(token)).Count(c => c == 'X') != 1024)
                throw new IOException($"Incorrect BREAK delivery: {first.DefinitePayloadBytes}/{first.Submission}, {second.DefinitePayloadBytes}/{second.Submission}.");
        }
        finally
        {
            peer.CompleteWrite.TrySetResult();
            peer.End.TrySetResult();
            await breaking;
        }

        static async Task ExpectBreakAsync(Task send)
        {
            try { await send; throw new IOException("A write spanning BREAK succeeded."); }
            catch (SerialBreakInProgressException) { }
        }
    }

    internal static async Task MatchingReleaseWaitsForBreakAsync(bool modeChanges)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        var peer = new BreakPeer();
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateSerial("Mouse", new("COM1")), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1000h\u001b[?1006h"u8.ToArray(), token);
        var frame = (TerminalSnapshot)await session.GetOutputAsync(token);
        var press = new TerminalMouseInput(0, 1, 1, false, false, TerminalModifiers.None, frame.Mouse.Generation);
        await session.SendMouseAsync(press, token);
        var breaking = session.SendBreakAsync(token);
        await peer.Started.Task.WaitAsync(token);
        var release = session.SendMouseAsync(press with { Release = true }, token);
        var key = session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        try
        {
            if (modeChanges) await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1000l"u8.ToArray(), token);
        }
        finally { peer.End.TrySetResult(); }
        await Task.WhenAll(breaking, release, key).WaitAsync(token);
        await session.SendMouseAsync(press with { Release = true }, token);
        if (!peer.Bytes.ToArray().AsSpan().SequenceEqual(modeChanges ? "\u001b[<0;2;2MK"u8 : "\u001b[<0;2;2M\u001b[<0;2;2mK"u8))
            throw new IOException("The peer received the wrong mouse release or key order.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task StopWithFailedResetAsync()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        using var stop = new CancellationTokenSource();
        var token = timeout.Token;
        var peer = new BreakPeer { StopBeforeReset = stop.Cancel };
        var profile = ConnectionProfile.CreateSerial("Stop", new("COM1"), transmitEncoding: "jis");
        await using var session = new TerminalSession(peer, profile, null, 100);
        string text = "A" + new string('日', 510) + "Z";
        using var input = (await session.PrepareInputAsync(new(TerminalInputKind.Text, text), null, token))!;
        try { await input.SendAsync(stop.Token, token); throw new IOException("Missing ASCII reset failure."); }
        catch (InputEncodingResetException) { }
        if (session.AcceptsInput || input.DefinitePayloadBytes != 1024 || peer.Bytes.Length != 1024)
            throw new IOException("Failed reset left the stream writable or lost its confirmed prefix.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task EchoBeforeFollowingWriteAsync(bool paste)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        var peer = new BreakPeer { HoldAtOffset = 1024 };
        var profile = ConnectionProfile.CreateSerial("Echo", new("COM1"), localEcho: true, transmitEncoding: "cp932");
        await using var session = new TerminalSession(peer, profile, null, 100);
        string prefix = new('日', 512), suffix = new('本', 512);
        using var text = TerminalPaste.Create(prefix + suffix);
        Task sending = paste ? session.SendPasteAsync(text, 0, 0, cancellationToken: token)
            : session.DeliverInputAsync(new(TerminalInputKind.Text, prefix + suffix), token);
        try
        {
            await peer.WriteStarted.Task.WaitAsync(token);
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "PEER"u8.ToArray(), token);
            if (string.Concat(await session.GetOutputAsync(token)) != prefix + "PEER")
                throw new IOException("Received output overtook a confirmed serial prefix.");
        }
        finally { peer.CompleteWrite.TrySetResult(); }
        await sending.WaitAsync(token);
        if (string.Concat(await session.GetOutputAsync(token)) != prefix + "PEER" + suffix)
            throw new IOException("A serial write lost or repeated a local echo.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task StopDuringFirstWriteAsync(bool asciiOnly)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        using var stop = new CancellationTokenSource();
        var peer = new BreakPeer(holdFirstWrite: true);
        var profile = ConnectionProfile.CreateSerial("Pending", new("COM1"), transmitEncoding: "cp932");
        await using var session = new TerminalSession(peer, profile, null, 100);
        string request = asciiOnly ? new string('A', 1024) + "日" : "日";
        using var input = (await session.PrepareInputAsync(new(TerminalInputKind.Text, request), null, timeout.Token))!;
        var sending = input.SendAsync(stop.Token, timeout.Token);
        await peer.WriteStarted.Task.WaitAsync(timeout.Token);
        stop.Cancel();
        try { await sending.WaitAsync(timeout.Token); throw new IOException("Expected a cancelled pending write."); }
        catch (OperationCanceledException) when (!timeout.IsCancellationRequested) { }
        if (input.Submission != TransportSubmission.Uncertain || input.DefinitePayloadBytes != 0 ||
            peer.Bytes.Length != 0 || session.AcceptsInput != asciiOnly)
            throw new IOException($"The serial cutoff reported {input.Submission}, {input.DefinitePayloadBytes} confirmed, " +
                $"{peer.Bytes.Length} received by the peer.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task DisconnectAfterFirstWriteAsync()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var peer = new BreakPeer(holdBlock: true);
        var profile = ConnectionProfile.CreateSerial("Cut", new("COM1"), transmitEncoding: "cp932");
        await using var session = new TerminalSession(peer, profile, null, 100);
        using var text = TerminalPaste.Create(new string('日', 512) + new string('本', 512));
        var sending = session.SendPasteAsync(text, 0, 0, cancellationToken: timeout.Token);
        await peer.WriteStarted.Task.WaitAsync(timeout.Token);
        session.Disconnect();
        peer.CompleteWrite.SetResult();
        try { await sending; throw new IOException("The paste completed after disconnect."); }
        catch (PasteWriteException error) when (error.DefiniteBytes == 1024 && error.LastWrite == TransportSubmission.NotIssued) { }
        if (peer.Bytes.Length != 1024) throw new IOException("The unissued paste suffix reached the peer.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task StopWithFailedCompletionAsync()
    {
        foreach (string encoding in new[] { "cp932", "utf-8", "jis" })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            using var stop = new CancellationTokenSource();
            var peer = new BreakPeer { StopBeforeReset = stop.Cancel, FailCompletion = true };
            var profile = ConnectionProfile.CreateSerial("Stop", new("COM1"), transmitEncoding: encoding);
            await using var session = new TerminalSession(peer, profile, null, 100);
            string text = (encoding == "cp932" ? "A" : "") + new string('日', 512) + "Z";
            using var input = (await session.PrepareInputAsync(new(TerminalInputKind.Text, text), null, timeout.Token))!;
            try { await input.SendAsync(stop.Token, timeout.Token); throw new IOException("Missing completion failure."); }
            catch (SerialWriteException error) when (error.CompletedBytes == 0) { }
            if (session.AcceptsInput || input.DefinitePayloadBytes != 1024 || peer.Bytes.Length != 1024)
                throw new IOException($"Unsafe {encoding} prefix after failed character completion.");
            await session.DisposeAsync();
            await session.ReleaseRetainedOutputAsync();
        }
    }

    internal static async Task BreakAtTextBoundaryAsync()
    {
        await CheckBreakAsync("jis", "A" + new string('日', 510) + "Z", "\u001b(BK"u8.ToArray());
        await CheckBreakAsync("cp932", new string('日', 512) + "Z", "K"u8.ToArray());
        await CheckBreakAsync("cp932", "A" + new string('日', 512) + "Z", null);
        await CheckBreakAsync("utf-8", new string('日', 342), null);
    }

    private static async Task CheckBreakAsync(string encoding, string text, byte[]? expected)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        var peer = new BreakPeer(holdBlock: true);
        var profile = ConnectionProfile.CreateSerial("BREAK", new("COM1"), transmitEncoding: encoding);
        await using var session = new TerminalSession(peer, profile, null, 100);
        using var input = (await session.PrepareInputAsync(new(TerminalInputKind.Text, text), null, token))!;
        var sending = input.SendAsync(token, token);
        await peer.WriteStarted.Task.WaitAsync(token);
        var breaking = session.SendBreakAsync(token);
        try
        {
            await peer.Started.Task.WaitAsync(token);
            peer.CompleteWrite.SetResult();
            await peer.Refused.Task.WaitAsync(token);
        }
        finally { peer.End.TrySetResult(); }
        await breaking;
        try { await sending; throw new IOException("BREAK did not refuse Z."); }
        catch (SerialBreakInProgressException) { }
        bool disconnected = false;
        try { await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token); }
        catch (IOException) { disconnected = true; }
        if (disconnected != (expected is null) || input.DefinitePayloadBytes != 1024 ||
            !peer.Bytes.ToArray().AsSpan(1024).SequenceEqual(expected ?? []))
            throw new IOException($"Unsafe {encoding} input after BREAK.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task BreakAtPasteBoundaryAsync(bool complete, bool bracketed = true)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        var peer = new BreakPeer(holdBlock: true);
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateSerial("Boundary", new("COM1")), null, 100);
        if (bracketed) await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        string body = new string('日', 341) + (complete ? "\nZ" : "日Z");
        using var text = TerminalPaste.Create(body);
        var sending = session.SendPasteAsync(text, 0, 0, cancellationToken: token);
        await peer.WriteStarted.Task.WaitAsync(token);
        var breaking = session.SendBreakAsync(token);
        try
        {
            await peer.Started.Task.WaitAsync(token);
            peer.CompleteWrite.SetResult();
            await peer.Refused.Task.WaitAsync(token);
            if (!bracketed && await Task.WhenAny(sending, Task.Delay(1500, token)) != sending)
                throw new IOException("An empty paste closure waited for BREAK.");
        }
        finally { peer.End.TrySetResult(); }
        await breaking;
        try { await sending; throw new IOException("BREAK did not stop paste."); }
        catch (PasteWriteException error) when (error.InnerException is SerialBreakInProgressException) { }
        if (session.AcceptsInput != complete)
            throw new IOException($"Unexpected send state after BREAK at a complete character boundary: {complete}.");
        if (complete) await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        byte[] expected = [.. (bracketed ? "\u001b[200~"u8 : ReadOnlySpan<byte>.Empty),
            .. System.Text.Encoding.UTF8.GetBytes(body).AsSpan(0, 1024),
            .. (complete ? bracketed ? "\u001b[201~K"u8 : "K"u8 : ReadOnlySpan<byte>.Empty)];
        if (!peer.Bytes.ToArray().SequenceEqual(expected)) throw new IOException("Unexpected paste prefix or framing after BREAK.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task BreakDuringBracketedPasteAsync(bool rejectClosingMarker)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        var peer = new BreakPeer(rejectClosingMarker: rejectClosingMarker);
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateSerial("Framed input", new("COM1")), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        using var text = TerminalPaste.Create("AB");
        Task breaking = Task.CompletedTask;
        var send = session.SendPasteAsync(text, 20, 0, cancellationToken: token, progress: new PasteProgress(count =>
        {
            if (count == 1) breaking = session.SendBreakAsync(token);
        }));
        await peer.Refused.Task.WaitAsync(token);
        try
        {
            if (await Task.WhenAny(send, Task.Delay(100, token)) == send)
                throw new IOException("Paste released an open bracket while BREAK was active.");
        }
        finally { peer.End.TrySetResult(); }
        await breaking;
        try { await send; throw new IOException("The refused paste body was reported as sent."); }
        catch (PasteWriteException error) when (error.Submission == TransportSubmission.NotIssued) { }
        if (rejectClosingMarker && session.AcceptsInput)
            throw new IOException("Input remained available after the closing marker failed.");
        if (!rejectClosingMarker) await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        if (!peer.Bytes.ToArray().AsSpan().SequenceEqual(rejectClosingMarker ? "\u001b[200~A"u8 : "\u001b[200~A\u001b[201~K"u8))
            throw new IOException("Wrong bracketed prefix, closing marker or subsequent key.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    private sealed class PasteProgress(Action<int> update) : IProgress<int>
    {
        public void Report(int count) => update(count);
    }

    private sealed class BreakPeer(bool holdFirstWrite = false, bool rejectClosingMarker = false,
        bool holdBlock = false) : ISerialSessionWire
    {
        internal TaskCompletionSource Started { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource End { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal MemoryStream Bytes { get; } = new();
        internal TaskCompletionSource WriteStarted { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource CompleteWrite { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal Action? StopBeforeReset { get; init; }
        internal bool FailCompletion { get; init; }
        internal bool FailRead { get; set; }
        internal int? RejectAt { get; init; }
        internal long? HoldAtOffset { get; init; }
        internal TaskCompletionSource Refused { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public IOException? ReceiveError { get; init; }
        public bool CanSetDtr => false;
        public bool CanSetRts => false;
        public void SetLine(bool dtr, bool enabled) => throw new NotSupportedException();
        public async Task SendBreakAsync(CancellationToken token)
        {
            Started.SetResult();
            await End.Task.WaitAsync(token);
        }
        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token)
        {
            if (FailRead) throw new SerialLineException(new Win32Exception(31), SerialReceiveFault.Read);
            "\u001b[5n"u8.CopyTo(buffer.Span);
            return ValueTask.FromResult(4);
        }
        public async ValueTask WriteAsync(ReadOnlyMemory<byte> bytes, CancellationToken token)
        {
            if (Started.Task.IsCompleted && !End.Task.IsCompleted)
            {
                Refused.TrySetResult();
                throw new SerialBreakInProgressException();
            }
            if (RejectAt == Bytes.Length) throw new TransportClosedException();
            if (FailCompletion && Bytes.Length == 1024) throw new SerialWriteException(0);
            if (StopBeforeReset is not null && bytes.Span.SequenceEqual("\u001b(B"u8)) throw new IOException("Reset refused.");
            if (rejectClosingMarker && bytes.Span.SequenceEqual("\u001b[201~"u8)) throw new IOException("Closing marker refused.");
            if ((holdFirstWrite || holdBlock && bytes.Length == 1024 || HoldAtOffset == Bytes.Length) && WriteStarted.TrySetResult())
                await CompleteWrite.Task.WaitAsync(token);
            Bytes.Write(bytes.Span);
            if (bytes.Length == 1024) StopBeforeReset?.Invoke();
        }
        public void Dispose() { End.TrySetResult(); }
    }
}
