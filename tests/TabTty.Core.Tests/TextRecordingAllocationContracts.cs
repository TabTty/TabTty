using System.Text;
using TabTty.Core;

internal static class TextRecordingAllocationContracts
{
    internal static void Run()
    {
        OrdinaryFlushesDoNotAllocateForRetainedRows();
        ReceivedEditsRetainEveryOperation();
    }

    private sealed class TextPart : IDisposable
    {
        private readonly TerminalOutput display = new(120, 100, 4);
        private readonly TerminalOutput text = new(120, 100, 4);

        public TextPart(StringBuilder recorded)
        {
            text.ConfigureReceiveOnly();
            display.BeginPart(text, 1, false, null, value => recorded.Append(Encoding.UTF8.GetString(value)),
                () => throw new InvalidOperationException("Text recording was refused."));
        }

        public void Receive(ReadOnlySpan<byte> bytes) =>
            display.Receive(TerminalReceiveSource.Data, bytes, default, text);

        public void FlushText() => text.FlushText();

        public void CompleteReceive()
        {
            if (!display.TryCompleteReceive(text, flushText: true))
                throw new InvalidOperationException("Text recording did not complete.");
        }

        public void Dispose()
        {
            try { display.EndPart(text, 1, 2, abort: false); }
            finally
            {
                text.ReleaseNativeState();
                display.ReleaseNativeState();
            }
        }
    }

    private static void ReceivedEditsRetainEveryOperation()
    {
        var recorded = new StringBuilder();
        using var terminal = new TextPart(recorded);
        terminal.Receive("A\r\n"u8);
        terminal.Receive("\u001b[1;1HB\r\n"u8);
        terminal.Receive("\u001b[1;1HB\r\n"u8);
        terminal.Receive("\u001b[1;1H\u001b[31mB\u001b[0m\r\n"u8);
        terminal.CompleteReceive();
        if (recorded.ToString() != "A\r\n!![[CUP:1;1]]!!B\r\n!![[CUP:1;1]]!!B\r\n!![[CUP:1;1]]!!!![[SGR:31]]!!B!![[SGR:0]]!!\r\n")
            throw new InvalidOperationException("Received cursor moves, style changes, or repeated writes were lost.");
    }

    private static void OrdinaryFlushesDoNotAllocateForRetainedRows()
    {
        var recorded = new StringBuilder();
        using var terminal = new TextPart(recorded);
        string line = new('X', 96);
        byte[] row = Encoding.UTF8.GetBytes(line + "\r\n");
        for (int i = 0; i < 90; i++) terminal.Receive(row);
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
        for (int i = 0; i < 30; i++) terminal.Receive(row);
        terminal.CompleteReceive();
        if (recorded.ToString() != string.Concat(Enumerable.Repeat(line + "\r\n", 120)))
            throw new InvalidOperationException("Text recording changed when completed rows retired.");
    }

}
