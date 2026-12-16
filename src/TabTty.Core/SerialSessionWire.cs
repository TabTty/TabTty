using System.ComponentModel;

namespace TabTty.Core;

internal enum SerialReceiveFault { Overrun, ParityOrFraming, StatusQuery, Read, OverrunAndParityOrFraming }
internal enum SerialOpenFault { Missing, BusyOrDenied, Configuration, Other }

internal sealed class SerialLineException : IOException
{
    internal SerialReceiveFault Fault { get; }
    private const string Overrun = "COM receive overrun. Some input was lost.";
    private const string ParityOrFraming = "COM parity or framing error.";
    [System.Runtime.InteropServices.DllImport("tabtty_terminal", EntryPoint = "tc_serial_read_fault")]
    private static extern SerialReceiveFault Classify(uint errors);
    internal SerialLineException(uint errors) : this(Classify(errors)) { }

    internal SerialLineException(SerialReceiveFault fault) : base(fault switch
    {
        SerialReceiveFault.Overrun => Overrun,
        SerialReceiveFault.ParityOrFraming => ParityOrFraming,
        _ => Overrun + " " + ParityOrFraming
    }) => Fault = fault;
    internal SerialLineException(Win32Exception driver, SerialReceiveFault fault = SerialReceiveFault.StatusQuery)
        : base(driver.Message, driver) => Fault = fault;
}

internal sealed class SerialBreakInProgressException() : InvalidOperationException("A COM break is in progress.");


internal sealed class SerialWriteException : IOException
{
    internal SerialWriteException(Win32Exception driver, bool issued = true) :
        base($"Write to COM port: {driver.Message}", driver) => Issued = issued;
    internal bool Issued { get; } = true;
    internal SerialWriteException(int completedBytes) : base("COM write timed out before sending the entire chunk.") =>
        CompletedBytes = completedBytes;
    internal int? CompletedBytes { get; }
}

internal enum SerialSignal { SetRts = 3, ClearRts, SetDtr, ClearDtr, StartBreak = 8, ClearBreak }

internal sealed class SerialSignalException(SerialSignal signal, Win32Exception driver) : IOException(driver.Message, driver)
{
    internal SerialSignal Signal { get; } = signal;
}

internal sealed class SerialControl(Func<SerialSignal, int> send)
{
    internal int Send(SerialSignal signal) => send(signal);
}

internal sealed class SerialOpenException(string port, IOException cause, bool configuring = false)
    : IOException($"Open or configure {port}: {cause.Message}", cause.InnerException ?? cause)
{
    internal string Port { get; } = port;
    internal SerialOpenFault Fault { get; } = configuring ? SerialOpenFault.Configuration :
        (cause.InnerException as Win32Exception)?.NativeErrorCode switch
        {
            2 or 3 => SerialOpenFault.Missing,
            5 or 32 or 33 => SerialOpenFault.BusyOrDenied,
            _ => SerialOpenFault.Other,
        };
}

internal interface ISerialSessionWire : ISessionWire
{
    IOException? ReceiveError { get; }
    bool CanSetDtr { get; }
    bool CanSetRts { get; }
    void SetLine(bool dtr, bool enabled);
    Task SendBreakAsync(CancellationToken cancellationToken);
}

internal static class SerialWrite
{
    internal static int WriteRequestLength(int length) => Math.Min(length, 1024);

    internal static void RequireFullWrite(int count, int requested)
    {
        if (count != requested) throw new SerialWriteException(count);
    }

    internal static async ValueTask WriteAllAsync(ISerialSessionWire wire, ReadOnlyMemory<byte> buffer,
        CancellationToken cancellationToken)
    {
        while (!buffer.IsEmpty)
        {
            int requested = WriteRequestLength(buffer.Length);
            int count = await wire.WriteSomeAsync(buffer[..requested], cancellationToken).ConfigureAwait(false);
            RequireFullWrite(count, requested);
            buffer = buffer[count..];
        }
    }
}
