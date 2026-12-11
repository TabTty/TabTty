using System.Buffers;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace TabTty.Core;

// One overlapped request at a time on a recording file. The writer owns the
// request and pinned payload until Windows has returned its final result.
internal sealed class WindowsRecordingIo(Func<SafeHandle, MemoryHandle, int, nint, int>? issue = null,
    Func<SafeFileHandle, uint, nint, int>? lockRange = null) : IDisposable
{
    private const int ErrorIoPending = 997;
    private const int StatusPending = 0x103;
    private readonly ManualResetEvent completed = new(false);
    private readonly OverlappedRequest[] request = GC.AllocateArray<OverlappedRequest>(1, pinned: true);
    private bool failed;
    private uint? fileType;
    private WithdrawnAppend? withdrawn;
    private SubmissionHandle? submission;

    [StructLayout(LayoutKind.Sequential)]
    private struct OverlappedRequest
    {
        internal nint Status, Transferred;
        internal long Offset;
        internal nint Event;
    }

    private unsafe nint Address { get { fixed (OverlappedRequest* p = request) return (nint)p; } }

    private RecordingWriteState FileStatus()
    {
        if (Volatile.Read(ref failed)) return RecordingWriteState.Completed;
        nint status = Volatile.Read(ref request[0].Status);
        if (status == StatusPending) return RecordingWriteState.Pending;
        // All payloads are nonempty. A zeroed OVERLAPPED before WriteFile is
        // distinct from successful completion, which supplies a byte count.
        return status != 0 || Volatile.Read(ref request[0].Transferred) != 0
            ? RecordingWriteState.Completed : RecordingWriteState.Unissued;
    }

    internal async ValueTask WriteAsync(SafeFileHandle handle, RecordingWrite write, ReadOnlyMemory<byte> payload,
        long offset, CancellationToken token)
    {
        completed.Reset();
        failed = false;
        // Tag the event to suppress delivery to FileStream's I/O completion port.
        request[0] = new() { Offset = offset, Event = completed.SafeWaitHandle.DangerousGetHandle() | 1 };
        using var pin = payload.Pin();
        nint address = Address;
        using var cancellation = token.Register(() => CancelIoEx(handle, address));

        int length = payload.Length;
        submission ??= new SubmissionHandle(handle);
        fileType ??= GetFileType(handle);
        write.Observe(FileStatus, () => Withdraw(handle, offset, length));
        token.ThrowIfCancellationRequested();
        int error = (issue ?? Issue)(submission, pin, length, address);
        if (error == ErrorIoPending)
        {
            // Cancellation may have run just before the OS accepted the request.
            if (token.IsCancellationRequested) CancelIoEx(handle, address);
            try { await WaitForCompletionAsync().ConfigureAwait(false); }
            catch
            {
                GetOverlappedResult(handle, address, out _, true);
                throw;
            }
        }
        else if (error != 0) ThrowFileError(error);

        if (!GetOverlappedResult(handle, address, out uint count, false))
            ThrowFileError(Marshal.GetLastPInvokeError());
        if (count != payload.Length) ThrowFileError(29); // ERROR_WRITE_FAULT
    }

    private async Task WaitForCompletionAsync()
    {
        if (completed.WaitOne(0)) return;
        var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var wait = ThreadPool.RegisterWaitForSingleObject(completed,
            static (state, _) => ((TaskCompletionSource)state!).SetResult(), ready, Timeout.Infinite, true);
        try { await ready.Task.ConfigureAwait(false); }
        finally { wait.Unregister(null); }
    }

    internal static unsafe int Issue(SafeHandle handle, MemoryHandle pin, int length, nint address)
    {
        try { return WriteFile(handle, pin.Pointer, (uint)length, 0, address) ? 0 : Marshal.GetLastPInvokeError(); }
        catch (ObjectDisposedException) when (handle.IsClosed) { return 995; } // ERROR_OPERATION_ABORTED
    }

    // Only payload submission borrows this handle. Cancellation and completion
    // continue to use the recording file's original handle after revocation.
    private sealed class SubmissionHandle : SafeHandleZeroOrMinusOneIsInvalid
    {
        private readonly SafeFileHandle file;
        private readonly TaskCompletionSource released = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal SubmissionHandle(SafeFileHandle file) : base(ownsHandle: true)
        {
            this.file = file;
            bool added = false;
            file.DangerousAddRef(ref added);
            SetHandle(file.DangerousGetHandle());
        }
        internal Task Revoke()
        {
            Dispose();
            return released.Task;
        }
        protected override bool ReleaseHandle()
        {
            file.DangerousRelease();
            released.SetResult();
            return true;
        }
    }

    // A thread can be parked inside the interop stub after its last token check.
    // Keep the OS restriction in force until the writer releases this part.
    private void Withdraw(SafeFileHandle handle, long offset, int length)
    {
        // A submission can succeed between the deadline observation and this
        // call. A completed append belongs to the recorded prefix.
        if (FileStatus() == RecordingWriteState.Completed) return;
        const uint fileTypePipe = 3;
        if (fileType == fileTypePipe)
        {
            // The server's first payload has no earlier pipe data to drain.
            if (offset == 0 && DisconnectNamedPipe(handle)) return;
        }
        else
        {
            withdrawn = new WithdrawnAppend(handle, offset, (uint)length);
            if (withdrawn.Acquire(lockRange ?? RequestLock)) return;
        }

        // An interop stub holding a reference can still enter WriteFile. Wait
        // for its release, completion, or confirmation that Windows found the
        // request for cancellation. The part already reports incomplete.
        var released = submission!.Revoke();
        while (!released.IsCompleted)
        {
            var state = FileStatus();
            if (state == RecordingWriteState.Completed ||
                (state == RecordingWriteState.Pending && CancelIoEx(handle, Address))) return;
            released.Wait(TimeSpan.FromMilliseconds(25));
        }
    }

    private static int RequestLock(SafeFileHandle file, uint length, nint request) =>
        LockFileEx(file, 0, 0, length, 0, request) ? 0 : Marshal.GetLastPInvokeError();

    private sealed class WithdrawnAppend(SafeFileHandle file, long offset, uint length) : IDisposable
    {
        private readonly ManualResetEvent locked = new(false);
        private readonly OverlappedRequest[] range = GC.AllocateArray<OverlappedRequest>(1, pinned: true);
        private bool pending, acquired;

        internal unsafe bool Acquire(Func<SafeFileHandle, uint, nint, int> requestLock)
        {
            range[0] = new() { Offset = offset, Event = locked.SafeWaitHandle.DangerousGetHandle() | 1 };
            fixed (OverlappedRequest* p = range)
            {
                int error = requestLock(file, length, (nint)p);
                pending = error == ErrorIoPending;
                acquired = error == 0;
                return acquired;
            }
        }

        public unsafe void Dispose()
        {
            try
            {
                fixed (OverlappedRequest* p = range)
                {
                    if (pending)
                    {
                        CancelIoEx(file, (nint)p);
                        acquired = GetOverlappedResult(file, (nint)p, out _, true);
                    }
                    if (acquired)
                    {
                        locked.Reset();
                        *p = new() { Offset = offset, Event = locked.SafeWaitHandle.DangerousGetHandle() | 1 };
                        if (!UnlockFileEx(file, 0, length, 0, (nint)p))
                        {
                            int error = Marshal.GetLastPInvokeError();
                            if (error == ErrorIoPending)
                            {
                                if (GetOverlappedResult(file, (nint)p, out _, true)) return;
                                error = Marshal.GetLastPInvokeError();
                            }
                            var detail = new Win32Exception(error);
                            throw new IOException(detail.Message, detail);
                        }
                    }
                }
            }
            finally { locked.Dispose(); }
        }
    }

    private void ThrowFileError(int error)
    {
        Volatile.Write(ref failed, true);
        var detail = new Win32Exception(error);
        throw new IOException(detail.Message, detail);
    }

    public void Dispose()
    {
        completed.Dispose();
        submission?.Dispose();
        Interlocked.Exchange(ref withdrawn, null)?.Dispose();
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern unsafe bool WriteFile(SafeHandle file, void* buffer, uint length, nint count, nint overlapped);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool LockFileEx(SafeFileHandle file, uint flags, uint reserved, uint lengthLow,
        uint lengthHigh, nint overlapped);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool UnlockFileEx(SafeFileHandle file, uint reserved, uint lengthLow, uint lengthHigh, nint overlapped);
    [DllImport("kernel32.dll")]
    private static extern uint GetFileType(SafeFileHandle file);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool DisconnectNamedPipe(SafeFileHandle pipe);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetOverlappedResult(SafeFileHandle file, nint overlapped, out uint count, bool wait);
    [DllImport("kernel32.dll")]
    private static extern bool CancelIoEx(SafeFileHandle file, nint overlapped);
}
