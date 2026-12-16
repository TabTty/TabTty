using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace TabTty.Core;

internal sealed class NativeTcpSessionWire : ISessionWire
{
    private readonly object gate = new();
    private readonly AutoResetEvent ready = new(false);
    private readonly SocketHandle socket = new();
    private readonly TaskCompletionSource<int> connected = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private RegisteredWaitHandle? registration;
    private TaskCompletionSource? readable, writable;
    private bool closed;
    private int eventError;

    internal static async Task<ISessionWire> OpenAsync(string host, int port, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        var addresses = IPAddress.TryParse(host, out var literal)
            ? new[] { literal } : await Dns.GetHostAddressesAsync(host, token).ConfigureAwait(false);
        NativeTcpSessionWire? wire = null;
        int index = -1, status = 0;
        try
        {
            while (true)
            {
                int next = Native.Candidate(addresses.Length, index, status, token.IsCancellationRequested);
                switch (next)
                {
                    case -1:
                        status = await wire!.connected.Task.WaitAsync(token).ConfigureAwait(false);
                        break;
                    case -2:
                        var accepted = wire!;
                        wire = null;
                        return accepted;
                    case -3:
                        throw new OperationCanceledException(token);
                    case -4:
                        throw new SocketException(index < 0 ? (int)SocketError.HostNotFound : status);
                    default:
                        wire?.Dispose();
                        wire = new NativeTcpSessionWire();
                        index = next;
                        status = wire.Begin(new IPEndPoint(addresses[index], port));
                        break;
                }
            }
        }
        finally { wire?.Dispose(); }
    }

    private unsafe int Begin(IPEndPoint endpoint)
    {
        var address = endpoint.Serialize();
        int status;
        fixed (byte* bytes = address.Buffer.Span)
        {
            status = Native.Open(bytes, address.Size, ready.SafeWaitHandle, out nint handle);
            if (handle == 0) return status;
            socket.Adopt(handle);
        }
        registration = ThreadPool.RegisterWaitForSingleObject(ready,
            static (state, _) => ((NativeTcpSessionWire)state!).OnReady(), this, Timeout.Infinite, false);
        return status;
    }

    private void OnReady()
    {
        lock (gate)
        {
            if (closed) return;
            eventError = Native.Events(socket, out int bits, out int connectError);
            if (eventError != 0) connected.TrySetResult(eventError);
            else if (connectError != (int)SocketError.WouldBlock) connected.TrySetResult(connectError);
            Notify(ref readable, bits, false);
            Notify(ref writable, bits, true);
        }
    }

    private void Notify(ref TaskCompletionSource? waiter, int bits, bool writing)
    {
        if (waiter is null || eventError == 0 && Native.Resume((int)SocketError.WouldBlock, bits, writing, false, closed) == -1)
            return;
        waiter.TrySetResult();
        waiter = null;
    }

    public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token) =>
        TransferAsync(buffer, default, token);

    public ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> buffer, CancellationToken token) =>
        WriteSomeAsync(buffer, token, default);

    internal async ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> buffer, CancellationToken token,
        InputStop stop)
    {
        // The native send is synchronous. Cancellation can only win before
        // send or while waiting for readiness after a zero-progress WouldBlock.
        try { return await TransferAsync(default, buffer, token, stop).ConfigureAwait(false); }
        catch (OperationCanceledException error) { throw new WriteNotIssuedException(error); }
    }

    private async ValueTask<int> TransferAsync(Memory<byte> destination, ReadOnlyMemory<byte> source,
        CancellationToken token, InputStop stop = default)
    {
        if (destination.IsEmpty && source.IsEmpty) return 0;
        while (true)
        {
            Task wait;
            lock (gate)
            {
                bool writing = destination.IsEmpty;
                int action = Native.Resume(eventError, 0, writing, token.IsCancellationRequested || stop.IsRequested, closed);
                if (action == -2) throw new OperationCanceledException(token.IsCancellationRequested ? token : stop.Token);
                ObjectDisposedException.ThrowIf(action == -3, this);
                if (action != 0) throw new SocketException(eventError);
                int status, count;
                unsafe
                {
                    if (!destination.IsEmpty)
                    {
                        fixed (byte* data = destination.Span)
                            status = Native.Read(socket, data, destination.Length, out count);
                    }
                    else
                    {
                        fixed (byte* data = source.Span)
                            status = Native.Write(socket, data, source.Length, out count);
                    }
                }
                if (status == 0) return count;
                if (Native.Resume(status, 0, writing, false, false) != -1) throw new SocketException(status);
                wait = writing
                    ? (writable ??= new(TaskCreationOptions.RunContinuationsAsynchronously)).Task
                    : (readable ??= new(TaskCreationOptions.RunContinuationsAsynchronously)).Task;
            }
            using var waiting = stop.Token.CanBeCanceled && stop.Token != token
                ? CancellationTokenSource.CreateLinkedTokenSource(token, stop.Token) : null;
            await wait.WaitAsync(waiting?.Token ?? token).ConfigureAwait(false);
        }
    }

    public async ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
    {
        while (!buffer.IsEmpty)
        {
            int sent = await WriteSomeAsync(buffer, token).ConfigureAwait(false);
            buffer = buffer[sent..];
        }
    }

    public void Dispose()
    {
        lock (gate)
        {
            if (closed) return;
            closed = true;
            registration?.Unregister(null);
            socket.Dispose();
            ready.Dispose();
            Notify(ref readable, 0, false);
            Notify(ref writable, 0, true);
        }
    }

    private sealed class SocketHandle() : SafeHandleZeroOrMinusOneIsInvalid(true)
    {
        internal void Adopt(nint value) => SetHandle(value);
        protected override bool ReleaseHandle() { Native.Close(handle); return true; }
    }

    private static unsafe class Native
    {
        [DllImport("tabtty_terminal", EntryPoint = "tc_tcp_resume")]
        internal static extern int Resume(int status, int bits, bool writing, bool cancelled, bool closed);
        [DllImport("tabtty_terminal", EntryPoint = "tc_tcp_candidate")]
        internal static extern int Candidate(int count, int current, int status, bool cancelled);
        [DllImport("tabtty_terminal", EntryPoint = "tc_tcp_open")]
        internal static extern int Open(byte* address, int length, SafeWaitHandle ready, out nint handle);
        [DllImport("tabtty_terminal", EntryPoint = "tc_tcp_events")]
        internal static extern int Events(SocketHandle socket, out int bits, out int connectError);
        [DllImport("tabtty_terminal", EntryPoint = "tc_tcp_read")]
        internal static extern int Read(SocketHandle socket, byte* bytes, int length, out int count);
        [DllImport("tabtty_terminal", EntryPoint = "tc_tcp_write")]
        internal static extern int Write(SocketHandle socket, byte* bytes, int length, out int count);
        [DllImport("tabtty_terminal", EntryPoint = "tc_tcp_close")]
        internal static extern void Close(nint socket);
    }
}
