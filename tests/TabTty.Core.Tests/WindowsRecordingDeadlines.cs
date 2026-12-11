using System.Buffers;
using System.IO.Pipes;
using System.IO.MemoryMappedFiles;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using Microsoft.Win32.SafeHandles;
using TabTty.Core;

internal static partial class ArchitectureOwnershipContracts
{
    [SupportedOSPlatform("windows")]
    private static async Task WindowsNativeIssueDeadlineAsync(bool usePipe, bool append = false, bool competingLock = false,
        bool discard = false, bool rejectLock = false)
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var directory = new TemporaryDirectory();
        var path = Path.Combine(directory.Path, "payload.raw");
        var pipeName = $"TabTty-deadline-{Guid.NewGuid():N}";
        using var server = usePipe ? new NamedPipeServerStream(pipeName, PipeDirection.Out, 1,
            PipeTransmissionMode.Byte, PipeOptions.Asynchronous, 4096, 4096) : null;
        using var client = usePipe ? new NamedPipeClientStream(".", pipeName, PipeDirection.In, PipeOptions.Asynchronous) : null;
        if (usePipe)
        {
            var connected = server!.WaitForConnectionAsync(guard.Token);
            await client!.ConnectAsync(guard.Token);
            await connected;
        }
        byte[] prefix = append ? [0x12] : [];
        if (append) File.WriteAllBytes(path, prefix);
        using var stream = usePipe ? null : new FileStream(path, append ? FileMode.Append : FileMode.CreateNew, FileAccess.Write, FileShare.Read,
            1, FileOptions.Asynchronous);
        using var reader = competingLock ? new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite) : null;
        reader?.Lock(prefix.Length, 1);
        using var mappedStream = append ? new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite) : null;
        using var mapping = append ? MemoryMappedFile.CreateFromFile(mappedStream!, null, 0, MemoryMappedFileAccess.Read,
            HandleInheritability.None, leaveOpen: true) : null;
        using var view = mapping?.CreateViewAccessor(0, prefix.Length, MemoryMappedFileAccess.Read);
        using var pipeHandle = usePipe ? new SafeFileHandle(server!.SafePipeHandle.DangerousGetHandle(), ownsHandle: false) : null;
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var resume = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int? nativeResult = null;
        int rejectedLocks = 0;
        using var io = new WindowsRecordingIo((handle, pin, length, address) =>
        {
            entered.SetResult();
            resume.Task.WaitAsync(guard.Token).GetAwaiter().GetResult();
            int result = WindowsRecordingIo.Issue(handle, pin, length, address);
            nativeResult = result;
            return result;
        }, rejectLock ? (_, _, _) => { Interlocked.Increment(ref rejectedLocks); return 1; } : null);
        IRecordingFile file = usePipe ? new PipeRecordingFile(pipeHandle!, io) : new SessionRecording.RecordingFile(stream!, io);
        var clock = new RecordingClock();
        var cancelled = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => new InspectBeforeClose(file, InspectRelease, cancelled));
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateTelnet("Native issue deadline", "localhost", 23, recordRaw: true);
        await using var session = new TerminalSession(wire, profile, part, 100);
        byte[] payload = usePipe ? new byte[1024 * 1024] : [0x41];
        payload[0] = 0x41;

        part.Enqueue(RecordingFormat.Raw, payload);
        var finished = part.FinishAsync();
        try
        {
            await entered.Task.WaitAsync(guard.Token);
            if (discard)
            {
                session.ProtectRecordingClose();
                if (!session.AbandonCleanup()) throw new InvalidOperationException("Discard refused.");
                await cancelled.Task.WaitAsync(guard.Token);
            }
            else
            {
                await Task.Run(clock.ExpireIo).WaitAsync(guard.Token);
                if (part.Failure != SessionRecording.WriteTimedOut || !session.AcceptsInput)
                    throw new InvalidOperationException("Expiry before native issue must stop only recording.");
            }
            CheckDestination();
        }
        finally
        {
            reader?.Unlock(prefix.Length, 1);
            resume.TrySetResult();
        }
        await finished.WaitAsync(guard.Token);
        CheckDestination();
        if (rejectLock && (rejectedLocks != 1 || nativeResult != 995))
            throw new InvalidOperationException("A rejected range lock did not revoke the unissued native write.");
        if (nativeResult is null || (!usePipe && !competingLock && nativeResult == 0))
            throw new InvalidOperationException("Expected the resumed file request to reach Windows and respect the range lock.");
        if (wire.CloseCalls != 0 || part.StartFailure)
            throw new InvalidOperationException("Resuming the file call disconnected the session.");
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), guard.Token);

        void InspectRelease()
        {
            CheckDestination();
            if (usePipe || rejectLock) return;
            // Keep the original file open so closing it cannot release the tested lock.
            using var probe = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            io.Dispose();
            probe.Lock(prefix.Length, 1);
            probe.Unlock(prefix.Length, 1);
        }

        void CheckDestination()
        {
            if (client is null)
            {
                using var input = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, bufferSize: 1);
                var observed = new byte[prefix.Length];
                input.ReadExactly(observed);
                if (input.Length != prefix.Length || !observed.AsSpan().SequenceEqual(prefix))
                    throw new InvalidOperationException("The expired payload reached the file.");
                if (view is not null && view.ReadByte(0) != prefix[0])
                    throw new InvalidOperationException("The mapped prefix changed during withdrawal.");
                return;
            }
            if (PeekNamedPipe(client.SafePipeHandle, 0, 0, 0, out uint available, 0))
            {
                if (available != 0) throw new InvalidOperationException("The expired payload reached the pipe.");
            }
            else if (Marshal.GetLastPInvokeError() is not (109 or 233)) // Broken or disconnected pipe.
                throw new InvalidOperationException("The destination pipe could not be inspected.");
        }
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool PeekNamedPipe(SafePipeHandle pipe, nint buffer, uint size, nint read,
        out uint available, nint left);

    private static async Task WindowsBorrowedSubmissionWithdrawalAsync()
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var directory = new TemporaryDirectory();
        string path = Path.Combine(directory.Path, "borrowed.raw");
        using var stream = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.Read, 1, FileOptions.Asynchronous);
        var borrowed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var resume = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var rejected = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        using var io = new WindowsRecordingIo((handle, pin, length, address) =>
        {
            // Model the interop stub after it has acquired its SafeHandle reference.
            bool held = false;
            handle.DangerousAddRef(ref held);
            try
            {
                using var reference = new SafeFileHandle(handle.DangerousGetHandle(), ownsHandle: false);
                borrowed.SetResult();
                resume.Task.WaitAsync(guard.Token).GetAwaiter().GetResult();
                return WindowsRecordingIo.Issue(reference, pin, length, address);
            }
            finally { handle.DangerousRelease(); }
        }, (_, _, _) => { rejected.SetResult(); return 1; }); // ERROR_INVALID_FUNCTION
        var write = new RecordingWrite(guard.Token);
        var writing = Task.Run(async () => await io.WriteAsync(stream.SafeFileHandle, write, new byte[] { 0x41 }, 0, guard.Token));
        await borrowed.Task.WaitAsync(guard.Token);
        if (write.Snapshot(out var withdraw) != RecordingWriteState.Unissued || withdraw is null)
            throw new InvalidOperationException("Borrowing a handle must not count as pending file I/O.");
        var stopping = Task.Run(() =>
        {
            withdraw();
            if (write.State == RecordingWriteState.Unissued)
                throw new InvalidOperationException("Withdrawal acknowledged a still usable native reference.");
        });
        try
        {
            await rejected.Task.WaitAsync(guard.Token);
            await Task.WhenAny(stopping, Task.Delay(100, guard.Token));
            if (stopping.IsCompleted) await stopping;
        }
        finally { resume.SetResult(); }
        await Task.WhenAll(stopping, writing).WaitAsync(guard.Token);
        using var reader = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        if (reader.Length != 1 || reader.ReadByte() != 0x41)
            throw new InvalidOperationException("Expected the append that completed during withdrawal.");
    }

    private static async Task WindowsWriteDuringWithdrawalAsync()
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var directory = new TemporaryDirectory();
        string path = Path.Combine(directory.Path, "race.raw");
        File.WriteAllBytes(path, [0x12]);
        using var mappedStream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        using var mapping = MemoryMappedFile.CreateFromFile(mappedStream, null, 0, MemoryMappedFileAccess.Read,
            HandleInheritability.None, leaveOpen: true);
        using var view = mapping.CreateViewAccessor(0, 1, MemoryMappedFileAccess.Read);
        var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var issue = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var io = new WindowsRecordingIo((handle, pin, length, address) =>
        {
            ready.SetResult();
            issue.Task.WaitAsync(guard.Token).GetAwaiter().GetResult();
            return WindowsRecordingIo.Issue(handle, pin, length, address);
        });
        var stream = new FileStream(path, FileMode.Append, FileAccess.Write, FileShare.Read, 1, FileOptions.Asynchronous);
        var file = new PausedWithdrawal(new SessionRecording.RecordingFile(stream, io), guard.Token);
        var clock = new RecordingClock();
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => file);
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateTelnet("Mapped append", "localhost", 23, recordRaw: true);
        await using var session = new TerminalSession(wire, profile, part, 100);
        part.Enqueue(RecordingFormat.Raw, [0x41]);
        part.FlushReceived();
        await ready.Task.WaitAsync(guard.Token);
        var expiry = Task.Run(clock.ExpireIo);
        try
        {
            await file.Withdrawing.Task.WaitAsync(guard.Token);
            long before = ApplicationResources.LogPayload.Used;
            part.Enqueue(RecordingFormat.Raw, [0x42]);
            if (!part.Incomplete.IsCompleted || part.Failure != SessionRecording.WriteTimedOut ||
                part.ActualRelease.IsCompleted || ApplicationResources.LogPayload.Used != before)
                throw new InvalidOperationException("The deadline must stop admissions before file withdrawal finishes.");
            issue.SetResult();
            await file.Written.Task.WaitAsync(guard.Token);
        }
        finally
        {
            issue.TrySetResult();
            file.Resume.TrySetResult();
            try { await expiry.WaitAsync(guard.Token); }
            finally { file.ReleaseWriter.TrySetResult(); }
            await part.FinishAsync().WaitAsync(guard.Token);
        }
        if (!File.ReadAllBytes(path).AsSpan().SequenceEqual(new byte[] { 0x12, 0x41 }) || view.ReadByte(0) != 0x12)
            throw new InvalidOperationException("The completed append and mapped prefix must survive cleanup.");
        if (part.StartFailure || wire.CloseCalls != 0 || !session.AcceptsInput)
            throw new InvalidOperationException("The racing append disconnected the session.");
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), guard.Token);
    }

    private sealed class PausedWithdrawal(IRecordingFile file, CancellationToken guard) : IRecordingFile
    {
        internal TaskCompletionSource Withdrawing { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Resume { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Written { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource ReleaseWriter { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public async ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token)
        {
            var inner = new RecordingWrite(token);
            write.Observe(() => inner.State, () =>
            {
                if (inner.Snapshot(out var withdraw) != RecordingWriteState.Unissued || withdraw is null)
                    throw new InvalidOperationException("The native write must still be unissued at the deadline.");
                Withdrawing.SetResult();
                Resume.Task.WaitAsync(guard).GetAwaiter().GetResult();
                withdraw();
            });
            await file.WriteAsync(inner, payload, offset, token);
            Written.SetResult();
            await ReleaseWriter.Task.WaitAsync(guard);
        }
        public ValueTask FlushAsync(CancellationToken token) => file.FlushAsync(token);
        public ValueTask DisposeAsync() => file.DisposeAsync();
    }

    private sealed class InspectBeforeClose(IRecordingFile file, Action inspect, TaskCompletionSource cancelled) : IRecordingFile
    {
        public async ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token)
        {
            using var notice = token.Register(() => cancelled.TrySetResult());
            await file.WriteAsync(write, payload, offset, token);
        }
        public ValueTask FlushAsync(CancellationToken token) => file.FlushAsync(token);
        public async ValueTask DisposeAsync()
        {
            try { inspect(); }
            finally { await file.DisposeAsync(); }
        }
    }

    private static async Task UnissuedRecordingErrorAfterDeadlineAsync()
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var file = new LateAdmissionErrorFile();
        var clock = new RecordingClock();
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => file);
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateTelnet("Late admission error", "localhost", 23, recordRaw: true);
        await using var session = new TerminalSession(wire, profile, part, 100);
        part.Enqueue(RecordingFormat.Raw, [0x41]);
        var finished = part.FinishAsync();
        try
        {
            await file.BeforeCall.Task.WaitAsync(guard.Token);
            clock.ExpireIo();
        }
        finally { file.Resume.TrySetResult(); }
        await finished.WaitAsync(guard.Token);
        if (part.Failure != SessionRecording.WriteTimedOut || part.StartFailure || wire.CloseCalls != 0)
            throw new InvalidOperationException("A late file error promoted the nonfatal timeout.");
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), guard.Token);
    }

    private sealed class LateAdmissionErrorFile : IRecordingFile
    {
        internal TaskCompletionSource BeforeCall { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Resume { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public async ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token)
        {
            int completed = 0;
            write.Observe(() => Volatile.Read(ref completed) == 0 ? RecordingWriteState.Unissued : RecordingWriteState.Completed);
            BeforeCall.SetResult();
            await Resume.Task;
            Volatile.Write(ref completed, 1);
            throw new IOException("Late cancellation of file I/O.");
        }
        public ValueTask FlushAsync(CancellationToken token) => ValueTask.CompletedTask;
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
    }

    private static async Task WindowsRecordingBoundaryAsync(bool beforeIssue)
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var directory = new TemporaryDirectory();
        var path = Path.Combine(directory.Path, "payload.raw");
        var clock = new RecordingClock();
        using var stream = new PausedHandleStream(path);
        using var memory = new PausedPayload(beforeIssue);
        var opening = Task.Run(() => new SessionRecording([RecordingFormat.Raw], clock,
            _ => new PinnedPayloadFile(new SessionRecording.RecordingFile(stream), memory)));
        try
        {
            await stream.GettingHandle.Task.WaitAsync(guard.Token);
            clock.ExpireIo();
            if (clock.Armed.Task.IsCompleted || opening.IsCompleted || ReadBytes().Length != 0)
                throw new InvalidOperationException("A recording write began during handle preparation.");
        }
        finally { stream.ReleaseHandle.TrySetResult(); }

        var part = await opening.WaitAsync(guard.Token);
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateTelnet("Windows payload deadline", "localhost", 23, recordRaw: true);
        await using var session = new TerminalSession(wire, profile, part, 100);
        part.Enqueue(RecordingFormat.Raw, [0x41]);
        var finished = part.FinishAsync();
        try
        {
            await memory.Stopped.Task.WaitAsync(guard.Token);
            CheckBytes();
            await Task.Run(clock.ExpireIo).WaitAsync(guard.Token);
            if (finished.IsCompleted || part.StartFailure || !session.AcceptsInput)
                throw new InvalidOperationException("The blocked writer caused a false start failure.");
        }
        finally { memory.Resume.TrySetResult(); }
        await finished.WaitAsync(guard.Token);
        CheckBytes();
        if (stream.HandleRequests != 1 || wire.CloseCalls != 0 || part.StartFailure ||
            part.Failure != (beforeIssue ? SessionRecording.WriteTimedOut : null))
            throw new InvalidOperationException("The Windows file adapter changed the recording outcome.");
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), guard.Token);

        byte[] ReadBytes()
        {
            using var reader = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            var bytes = new byte[reader.Length];
            reader.ReadExactly(bytes);
            return bytes;
        }
        void CheckBytes()
        {
            byte[] expected = beforeIssue ? [] : [0x41];
            if (!ReadBytes().AsSpan().SequenceEqual(expected))
                throw new InvalidOperationException("Unexpected bytes at the Windows write boundary.");
        }
    }

    private sealed class PausedHandleStream(string path)
        : FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.Read, 1, FileOptions.Asynchronous)
    {
        internal TaskCompletionSource GettingHandle { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource ReleaseHandle { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal int HandleRequests;
        public override SafeFileHandle SafeFileHandle
        {
            get
            {
                HandleRequests++;
                GettingHandle.TrySetResult();
                ReleaseHandle.Task.GetAwaiter().GetResult();
                return base.SafeFileHandle;
            }
        }
    }

    private sealed class PinnedPayloadFile(SessionRecording.RecordingFile file, PausedPayload memory) : IRecordingFile
    {
        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token)
        {
            payload.Span.CopyTo(memory.GetSpan());
            return file.WriteAsync(write, memory.Memory, offset, token);
        }
        public ValueTask FlushAsync(CancellationToken token) => file.FlushAsync(token);
        public ValueTask DisposeAsync() => file.DisposeAsync();
    }

    private sealed class PausedPayload(bool beforeIssue) : MemoryManager<byte>
    {
        private readonly byte[] bytes = new byte[1];
        internal TaskCompletionSource Stopped { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Resume { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public override Span<byte> GetSpan() => bytes;
        public override unsafe MemoryHandle Pin(int elementIndex = 0)
        {
            if (beforeIssue) Pause();
            var pin = GCHandle.Alloc(bytes, GCHandleType.Pinned);
            return new((byte*)pin.AddrOfPinnedObject() + elementIndex, pin, this);
        }
        public override void Unpin() { if (!beforeIssue) Pause(); }
        protected override void Dispose(bool disposing) { }
        private void Pause()
        {
            Stopped.SetResult();
            Resume.Task.GetAwaiter().GetResult();
        }
    }

    private static async Task WindowsPendingRecordingIoAsync()
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var name = $"TabTty-recording-{Guid.NewGuid():N}";
        using var server = new NamedPipeServerStream(name, PipeDirection.Out, 1, PipeTransmissionMode.Byte,
            PipeOptions.Asynchronous, 4096, 4096);
        using var client = new NamedPipeClientStream(".", name, PipeDirection.In, PipeOptions.Asynchronous);
        var connected = server.WaitForConnectionAsync(guard.Token);
        await client.ConnectAsync(guard.Token);
        await connected;
        using var handle = new SafeFileHandle(server.SafePipeHandle.DangerousGetHandle(), ownsHandle: false);
        using var io = new WindowsRecordingIo();
        var write = new RecordingWrite(guard.Token);
        var bytes = new byte[1024 * 1024];
        bytes[^1] = 0x41;
        var pending = io.WriteAsync(handle, write, bytes, 0, guard.Token);
        if (pending.IsCompleted || write.State != RecordingWriteState.Pending)
            throw new InvalidOperationException("The outstanding Windows pipe write was not observable.");
        var received = new byte[bytes.Length];
        await client.ReadExactlyAsync(received, guard.Token);
        await pending;
        if (write.State != RecordingWriteState.Completed || !received.AsSpan().SequenceEqual(bytes))
            throw new InvalidOperationException("The Windows write result did not follow I/O completion.");

        var clock = new RecordingClock();
        var file = new PipeRecordingFile(handle, io);
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => file);
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateTelnet("Pending Windows write", "localhost", 23, recordRaw: true);
        await using var session = new TerminalSession(wire, profile, part, 100);
        part.Enqueue(RecordingFormat.Raw, bytes);
        part.FlushReceived();
        try
        {
            var receipt = await file.Submitted.Task.WaitAsync(guard.Token);
            if (receipt.State != RecordingWriteState.Pending)
                throw new InvalidOperationException("Expected the first payload to be outstanding.");
            await Task.Run(clock.ExpireIo).WaitAsync(guard.Token);
            await wire.CloseStarted.Task.WaitAsync(guard.Token);
            await part.ActualRelease.WaitAsync(guard.Token);
            if (!part.StartFailure || wire.CloseCalls != 1 || session.AcceptsInput || part.Failure != SessionRecording.WriteTimedOut)
                throw new InvalidOperationException("The outstanding Windows write did not disconnect the original session once.");
        }
        finally { client.Dispose(); }
    }

    private sealed class PipeRecordingFile(SafeFileHandle handle, WindowsRecordingIo io) : IRecordingFile
    {
        internal TaskCompletionSource<RecordingWrite> Submitted { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token)
        {
            var completion = io.WriteAsync(handle, write, payload, offset, token);
            Submitted.SetResult(write);
            return completion;
        }
        public ValueTask FlushAsync(CancellationToken token) => ValueTask.CompletedTask;
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
    }
}
