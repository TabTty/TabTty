using System.ComponentModel;
using System.Globalization;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace TabTty.Core;

internal sealed class NativeSerialSessionWire(SafeFileHandle device, SerialSettings settings, SerialControl control) : ISerialSessionWire
{
    internal NativeSerialSessionWire(SafeFileHandle device, SerialSettings settings)
        : this(device, settings, new SerialControl(signal => Native.Control(device, (int)signal))) { }

    private readonly object gate = new();
    private readonly ManualResetEvent stopping = new(false);
    private readonly TaskCompletionSource released = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private bool closed;
    private int closeError;
    private readonly WriteGate writeGate = Native.CreateWriteGate();
    private bool submissionsStopped;
    private TaskCompletionSource? writesDrained;
    private int operations;
    private IOException? receiveError;
    public IOException? ReceiveError => receiveError;

    private static byte Flow(SerialSettings settings) => settings.FlowControl switch
    {
        "none" => 0, "rtsCts" => 1, "dsrDtr" => 2, "xonXoff" => 3,
        _ => throw new InvalidDataException("Invalid COM flow control.")
    };

    internal static NativeSerialSessionWire Open(SerialSettings settings)
    {
        if (!OperatingSystem.IsWindows()) throw new PlatformNotSupportedException("COM ports require Windows.");
        if (!ConnectionProfile.IsComPortName(settings.PortName)) throw new InvalidDataException("Invalid COM port name.");
        uint port = uint.Parse(settings.PortName.AsSpan(3), CultureInfo.InvariantCulture);
        byte parity = settings.Parity switch { "none" => 0, "odd" => 1, "even" => 2, "mark" => 3, "space" => 4,
            _ => throw new InvalidDataException("Invalid COM parity.") };
        byte flow = Flow(settings);
        int status = Native.Open(port, settings.BaudRate, checked((byte)settings.DataBits), parity,
            checked((byte)settings.StopBits), flow, (byte)((settings.Dtr ? 1 : 0) | (settings.Rts ? 2 : 0)), out nint handle, out uint configuring);
        if (status != 0)
        {
            var cause = new Win32Exception(status);
            throw new SerialOpenException(settings.PortName, new IOException(cause.Message, cause), configuring != 0);
        }
        return new(new SafeFileHandle(handle, ownsHandle: true), settings);
    }

    public bool CanSetDtr => Native.Line(Flow(settings), true, true) != 0;
    public bool CanSetRts => Native.Line(Flow(settings), false, true) != 0;

    public async ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken)
    {
        if (buffer.IsEmpty) return 0;
        if (receiveError is { } error) throw error;
        while (true)
        {
            int count = await Task.Run(() => Transfer(buffer, false, cancellationToken), cancellationToken).ConfigureAwait(false);
            if (count >= 0) return count;
        }
    }

    public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken) =>
        SerialWrite.WriteAllAsync(this, buffer, cancellationToken);

    public ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken) =>
        WriteSomeAsync(buffer, cancellationToken, default);

    internal ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken,
        InputStop stop)
    {
        if (buffer.IsEmpty) return ValueTask.FromResult(0);
        var chunk = buffer[..SerialWrite.WriteRequestLength(buffer.Length)];
        // The worker must distinguish cancellation before the driver call from
        // cancellation of a pending write. Do not let Task.Run erase that distinction.
        if (cancellationToken.IsCancellationRequested)
            return ValueTask.FromException<int>(new WriteNotIssuedException(cancellationToken));
        return new(Task.Run(() => Transfer(chunk, true, cancellationToken, stop)));
    }

    private unsafe int Transfer(ReadOnlyMemory<byte> buffer, bool write, CancellationToken token, InputStop stop = default)
    {
        lock (gate)
        {
            if (write && submissionsStopped) throw new TransportClosedException();
            if (token.IsCancellationRequested)
            {
                if (write) throw new WriteNotIssuedException(token);
                token.ThrowIfCancellationRequested();
            }
            ObjectDisposedException.ThrowIf(closed, this);
            operations++;
        }
        try
        {
            if (write && stop.IsRequested) throw new WriteNotIssuedException(stop.Token);
            using var pin = buffer.Pin();
            // Native admission rechecks the original events after pinning and taking the write gate.
            int status = Native.Transfer(writeGate, device, pin.Pointer, buffer.Length, write ? 1 : 0,
                token.WaitHandle.SafeWaitHandle, stopping.SafeWaitHandle, stop.Token.WaitHandle.SafeWaitHandle,
                stop.Revoked.WaitHandle.SafeWaitHandle, stop.Cancelled.WaitHandle.SafeWaitHandle,
                out int count, out int disposition,
                out int statusError, out uint issued);
            if (status != 0)
            {
                if (write && issued == 0)
                {
                    if (disposition == -3) throw new SerialBreakInProgressException();
                    if (token.IsCancellationRequested) throw new WriteNotIssuedException(token);
                    lock (gate)
                        if (submissionsStopped || closed || Native.WriteAvailable(writeGate) == 0) throw new TransportClosedException();
                    if (stop.IsRequested) throw new WriteNotIssuedException(stop.Token);
                    throw new SerialWriteException(new Win32Exception(status), issued: false);
                }
                token.ThrowIfCancellationRequested();
                if (!write) throw FailRead(new SerialLineException(new Win32Exception(status), SerialReceiveFault.Read));
                throw new SerialWriteException(new Win32Exception(status));
            }
            if (disposition == -2) return -1;
            if (disposition >= 0)
            {
                var failure = FailRead(disposition == (int)SerialReceiveFault.StatusQuery
                    ? new SerialLineException(new Win32Exception(statusError))
                    : new SerialLineException((SerialReceiveFault)disposition));
                if (count == 0) throw failure;
            }
            return count;
        }
        finally
        {
            lock (gate)
            {
                operations--;
                if (write && writesDrained is not null && Native.BreakGate(writeGate, 2) == 1)
                    writesDrained.TrySetResult();
                if (closed && operations == 0) ReleaseDevice();
            }
        }
    }

    private IOException FailRead(IOException error)
    {
        // Do not let a queued driver operation slip through while the reader
        // continuation is waiting to run.
        lock (gate)
        {
            StopWrites();
            return receiveError = error;
        }
    }

    internal void StopSubmissions()
    {
        lock (gate) StopWrites();
    }

    // Under gate. Operations keep both native handles alive until completion.
    private void StopWrites()
    {
        if (submissionsStopped) return;
        Native.StopWrites(writeGate);
        submissionsStopped = true;
    }

    public void SetLine(bool dtr, bool enabled)
    {
        lock (gate)
        {
            ObjectDisposedException.ThrowIf(closed, this);
            if (submissionsStopped) throw new TransportClosedException();
            var signal = Native.Line(Flow(settings), dtr, enabled);
            if (signal == 0) throw new InvalidOperationException("This modem line is controlled by the selected handshake.");
            int error = control.Send(signal);
            if (error != 0) throw new SerialSignalException(signal, new Win32Exception(error));
        }
    }

    public async Task SendBreakAsync(CancellationToken cancellationToken)
    {
        Task drain;
        lock (gate)
        {
            cancellationToken.ThrowIfCancellationRequested();
            ObjectDisposedException.ThrowIf(closed, this);
            drain = Native.BreakGate(writeGate, 1) switch
            {
                1 => Task.CompletedTask,
                0 => (writesDrained = new(TaskCreationOptions.RunContinuationsAsynchronously)).Task,
                -2 => throw new TransportClosedException(),
                _ => throw new SerialBreakInProgressException()
            };
        }
        try
        {
            long started;
            int delay;
            await drain.WaitAsync(cancellationToken).ConfigureAwait(false);
            lock (gate)
            {
                cancellationToken.ThrowIfCancellationRequested();
                ObjectDisposedException.ThrowIf(closed, this);
                if (submissionsStopped) throw new TransportClosedException();
                int signal = Native.Pulse(writeGate, PulseEvent.Start, 0);
                if (signal < 0) throw new TransportClosedException();
                int error = control.Send((SerialSignal)signal);
                started = Environment.TickCount64;
                delay = Native.Pulse(writeGate, PulseEvent.Started, error);
                if (delay < 0) throw new SerialSignalException(SerialSignal.StartBreak, new Win32Exception(error));
            }
            while (delay > 0)
            {
                await Task.Delay(delay, cancellationToken).ConfigureAwait(false);
                lock (gate)
                {
                    if (closed) break;
                    delay = Native.Pulse(writeGate, PulseEvent.Elapsed,
                        (int)Math.Min(int.MaxValue, Environment.TickCount64 - started));
                }
            }
        }
        finally
        {
            lock (gate)
            {
                writesDrained = null;
                if (closed) CheckCloseResult();
                else ClearBreak(false);
            }
        }
    }

    private enum PulseEvent { Start = 1, Started, Elapsed, Finish, Cleared, Close, CloseResult }

    private void ClearBreak(bool closing)
    {
        int signal = Native.Pulse(writeGate, closing ? PulseEvent.Close : PulseEvent.Finish, 0);
        while (signal > 0)
        {
            int error = control.Send((SerialSignal)signal);
            signal = Native.Pulse(writeGate, closing ? PulseEvent.CloseResult : PulseEvent.Cleared, error);
            if (signal >= 0) continue;
            if (!closing) throw new SerialSignalException(SerialSignal.ClearBreak, new Win32Exception(error));
            closeError = error;
        }
    }

    private void CheckCloseResult()
    {
        if (closeError != 0) throw new SerialSignalException(SerialSignal.ClearBreak, new Win32Exception(closeError));
    }

    public void Dispose()
    {
        if (StartClose()) CheckCloseResult();
    }

    private bool StartClose()
    {
        lock (gate)
        {
            if (closed) return false;
            StopWrites();
            closed = true;
            ClearBreak(true);
            stopping.Set();
            if (operations == 0) ReleaseDevice();
            return true;
        }
    }

    public async ValueTask CloseAsync()
    {
        StartClose();
        await released.Task.ConfigureAwait(false);
        CheckCloseResult();
    }

    private void ReleaseDevice()
    {
        writeGate.Dispose();
        device.Dispose();
        stopping.Dispose();
        released.TrySetResult();
    }

    private sealed class WriteGate : SafeHandleZeroOrMinusOneIsInvalid
    {
        public WriteGate() : base(ownsHandle: true) { }
        protected override bool ReleaseHandle()
        {
            Native.DestroyWriteGate(handle);
            return true;
        }
    }

    private static unsafe class Native
    {
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_write_gate_create")]
        internal static extern WriteGate CreateWriteGate();
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_line")]
        internal static extern SerialSignal Line(byte flow, bool dtr, bool enabled);
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_pulse")]
        internal static extern int Pulse(WriteGate gate, PulseEvent step, int value);
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_break_gate")]
        internal static extern int BreakGate(WriteGate gate, int operation);
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_write_available")]
        internal static extern int WriteAvailable(WriteGate gate);
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_write_gate_stop")]
        internal static extern void StopWrites(WriteGate gate);
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_write_gate_destroy")]
        internal static extern void DestroyWriteGate(nint gate);
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_open_with_stage")]
        internal static extern int Open(uint port, uint baud, byte data, byte parity, byte stops, byte flow, byte lines, out nint handle, out uint configuring);
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_transfer_checked")]
        internal static extern int Transfer(WriteGate gate, SafeFileHandle device, void* buffer, int length, int write,
            SafeWaitHandle cancel, SafeWaitHandle closed, SafeWaitHandle stop,
            SafeWaitHandle revoked, SafeWaitHandle cancelled, out int count, out int disposition,
            out int statusError, out uint issued);
        [DllImport("tabtty_terminal", EntryPoint = "tc_serial_control")]
        internal static extern int Control(SafeFileHandle device, int command);
    }
}
