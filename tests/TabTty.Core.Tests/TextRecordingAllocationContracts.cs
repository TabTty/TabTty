using System.Text;
using TabTty.Core;

internal static class TextRecordingAllocationContracts
{
    internal static void Run()
    {
        OrdinaryFlushesDoNotAllocateForRetainedRows();
        ReceivedEditsRetainEveryOperation();
    }

    private static void ReceivedEditsRetainEveryOperation()
    {
        var recorded = new StringBuilder();
        var terminal = new TerminalOutput(120, 100, 4);
        terminal.ConfigureReceiveOnly();
        terminal.BeginRecording(true, 1, value => recorded.Append(Encoding.UTF8.GetString(value)));
        terminal.Receive(TerminalReceiveSource.Data, "A\r\n"u8);
        terminal.Receive(TerminalReceiveSource.Data, "\u001b[1;1HB\r\n"u8);
        terminal.Receive(TerminalReceiveSource.Data, "\u001b[1;1HB\r\n"u8);
        terminal.Receive(TerminalReceiveSource.Data, "\u001b[1;1H\u001b[31mB\u001b[0m\r\n"u8);
        terminal.CompleteReceive();
        if (recorded.ToString() != "A\r\n!![[CUP:1;1]]!!B\r\n!![[CUP:1;1]]!!B\r\n!![[CUP:1;1]]!!!![[SGR:31]]!!B!![[SGR:0]]!!\r\n")
            throw new InvalidOperationException("Received cursor moves, style changes, or repeated writes were lost.");
    }

    private static void OrdinaryFlushesDoNotAllocateForRetainedRows()
    {
        var recorded = new StringBuilder();
        var terminal = new TerminalOutput(120, 100, 4);
        terminal.ConfigureReceiveOnly();
        terminal.BeginRecording(true, 1, value => recorded.Append(Encoding.UTF8.GetString(value)));
        string line = new('X', 96);
        byte[] row = Encoding.UTF8.GetBytes(line + "\r\n");
        for (int i = 0; i < 90; i++) terminal.Receive(TerminalReceiveSource.Data, row);
        terminal.FlushText();
        string expected = string.Concat(Enumerable.Repeat(line + "\r\n", 90));
        if (recorded.ToString() != expected) throw new InvalidOperationException("Initial Text recording changed.");

        long before = GC.GetAllocatedBytesForCurrentThread();
        for (int i = 0; i < 100; i++) terminal.FlushText();
        long allocated = GC.GetAllocatedBytesForCurrentThread() - before;
        if (allocated > 100_000)
            throw new InvalidOperationException($"Unchanged Text rows allocated {allocated} bytes while being revisited.");
        if (recorded.ToString() != expected) throw new InvalidOperationException("Unchanged Text rows were recorded again.");

        // Continuing beyond the display retention limit must preserve receive order.
        for (int i = 0; i < 30; i++) terminal.Receive(TerminalReceiveSource.Data, row);
        terminal.CompleteReceive();
        if (recorded.ToString() != string.Concat(Enumerable.Repeat(line + "\r\n", 120)))
            throw new InvalidOperationException("Text recording changed when completed rows retired.");
    }

}
