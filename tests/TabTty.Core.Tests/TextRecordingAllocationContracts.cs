using System.Text;
using TabTty.Core;

internal static class TextRecordingAllocationContracts
{
    private static async Task TextChargesAreIndependentOfRetentionAsync()
    {
        var shortHistory = await Increment(100);
        var longHistory = await Increment(100_000);
        if (shortHistory != longHistory)
            throw new InvalidOperationException($"Text charges changed with retention from {shortHistory} to {longHistory}.");
        Console.WriteLine($"PASS Text charges at 100 and 100000 rows start={shortHistory.Start} received={shortHistory.Received} peak={shortHistory.Peak}");

        static async Task<(long Start, long Received, long Peak)> Increment(int retained)
        {
            var raw = await Measure(retained, false);
            var both = await Measure(retained, true);
            return (both.Start - raw.Start, both.Received - raw.Received, both.Peak - raw.Peak);
        }

        static async Task<(long Start, long Received, long Peak)> Measure(int retained, bool text)
        {
            var quota = new ResourceQuota(2L * 1024 * 1024 * 1024, collectOnPressure: false, trackPeak: true);
            var profile = ConnectionProfile.CreateTelnet("Text retention", "localhost", recordRaw: true, recordText: text);
            var files = new Dictionary<RecordingFormat, ArchitectureOwnershipContracts.HeldRecordingFile>();
            var part = new SessionRecording(text ? [RecordingFormat.Raw, RecordingFormat.Text] : [RecordingFormat.Raw],
                TimeProvider.System, format =>
                {
                    var file = new ArchitectureOwnershipContracts.HeldRecordingFile(holdFlush: true);
                    file.CompleteFlush.SetResult();
                    return files[format] = file;
                });
            await using var session = new TerminalSession(new PausedSendWire(), profile, part, retained, (80, 5),
                terminalState: quota);
            try
            {
                long start = quota.Used;
                byte[] payload = "received\u001b["u8.ToArray();
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data, payload, default);
                var charges = (start, quota.Used, quota.Peak);
                await session.DisposeAsync();
                if (quota.Used == 0 || !files[RecordingFormat.Raw].Bytes.ToArray().SequenceEqual(payload) ||
                    text && !files[RecordingFormat.Text].Bytes.ToArray().AsSpan().SequenceEqual(Encoding.Unicode.GetBytes("received!![[FRG:hex=1B5B]]!!")))
                    throw new InvalidOperationException("Disconnect lost retained output or changed an eligible recording tail.");
                return charges;
            }
            finally
            {
                await session.ReleaseRetainedOutputAsync();
                if (quota.Used != 0) throw new InvalidOperationException("Recorded output retained a reservation after release.");
            }
        }
    }

    internal static async Task RunAsync()
    {
        TextRecordingContinuesBeyondRetention();
        ReceivedEditsRetainEveryOperation();
        OversizedTextStopsRecordingButPreservesTerminalEffects();
        CutoffReservesTheCompleteFragmentBeforeDelivery();
        await TextChargesAreIndependentOfRetentionAsync();
    }

    private sealed class TextPart : IDisposable
    {
        private readonly TerminalOutput display = new(120, 100, 4);

        public TextPart(StringBuilder recorded)
        {
            display.BeginPart(1, null, new() { Text = value => recorded.Append(Encoding.Unicode.GetString(value)) },
                _ => throw new InvalidOperationException("Text recording was refused."));
        }

        public void Receive(ReadOnlySpan<byte> bytes) =>
            display.Receive(TerminalReceiveSource.Data, bytes);

        public void CompleteReceive()
        {
            if (!display.TryCompleteReceive())
                throw new InvalidOperationException("Text recording did not complete.");
        }

        public void Dispose()
        {
            try { display.EndPart(1, 2, abort: false); }
            finally { display.ReleaseNativeState(); }
        }
    }

    private static void OversizedTextStopsRecordingButPreservesTerminalEffects()
    {
        var display = new TerminalOutput(80, 100, 5);
        try
        {
            var failures = new List<RecordingFailure>();
            int bells = 0;
            display.Bell += () => bells++;
            display.BeginPart(1, null, new() { Text = UnexpectedChunk, Terminal = UnexpectedChunk }, failures.Add);
            // Interrupting the OSC produces a Text fragment four bytes over the 512 KiB limit.
            display.Receive(TerminalReceiveSource.Data, "\u001b]"u8);
            foreach (byte[] chunk in Encoding.ASCII.GetBytes(new string('a', 131_063)).Chunk(1024))
                display.Receive(TerminalReceiveSource.Data, chunk);
            display.Receive(TerminalReceiveSource.Data, "\u001b[31mA\a\u001b[6n\r\n"u8);
            if (failures is not [{ Kind: RecordingFailureKind.ResourceLimit }])
                throw new InvalidOperationException("Expected one recording refusal for the oversized Text fragment.");
            display.EndPart(1, 2, abort: true);
            if (display.GetRows()[0] != "A" || bells != 1 ||
                display.TakeReplies() is not [var reply] || !reply.AsSpan().SequenceEqual("\u001b[1;2R"u8))
                throw new InvalidOperationException("Recording refusal changed the display, bell or cursor reply.");
        }
        finally { display.ReleaseNativeState(); }

        static void UnexpectedChunk(byte[] _) =>
            throw new InvalidOperationException("A refused recording group delivered Text or Terminal data.");
    }

    private static void CutoffReservesTheCompleteFragmentBeforeDelivery()
    {
        const int limit = 64 * 1024 * 1024;
        var quota = new ResourceQuota(limit, collectOnPressure: false);
        var model = new TerminalOutput(80, 100, 5, "utf-8", false, 1, quota);
        var bytes = new List<byte>();
        long atDelivery = 0;
        void RecordText(byte[] chunk)
        {
            atDelivery = quota.Used;
            bytes.AddRange(chunk);
        }
        void Begin(int part) => model.BeginPart(part, null, new() { Text = RecordText },
            _ => throw new InvalidOperationException("The Text fragment was refused."));
        try
        {
            Begin(1);
            model.Receive(TerminalReceiveSource.Data, "\u001b[0;0;0;0;0;0;0m"u8);
            bytes.Clear();
            model.Receive(TerminalReceiveSource.Data, "\u001b]"u8);
            foreach (byte[] chunk in Encoding.ASCII.GetBytes(new string('a', 90_000)).Chunk(1024))
                model.Receive(TerminalReceiveSource.Data, chunk);

            long before = quota.Used;
            using (quota.Reserve(limit - before))
            {
                try
                {
                    model.EndPart(1, 2, abort: false);
                    throw new InvalidOperationException("Cutoff ran without its reservation.");
                }
                catch (ResourceLimitException) { }
            }
            if (quota.Used != before || bytes.Count != 0)
                throw new InvalidOperationException("A refused cutoff emitted a prefix or retained memory.");
            model.EndPart(1, 2, abort: false);
            if (bytes.Count != 360_040 || atDelivery - quota.Used < bytes.Count)
                throw new InvalidOperationException("The complete fragment was not covered through writer handoff.");
            Begin(3);
            model.Receive(TerminalReceiveSource.Data, "\u0007Z"u8);
            model.EndPart(3, 4, abort: false);
            if (!bytes.Skip(360_040).SequenceEqual(Encoding.Unicode.GetBytes("!![[FRG:hex=07]]!!Z")))
                throw new InvalidOperationException("Resuming duplicated the previous fragment or lost the terminator.");
        }
        finally { model.ReleaseNativeState(); }
        if (quota.Used != 0) throw new InvalidOperationException("Text cutoff leaked a reservation.");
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

    private static void TextRecordingContinuesBeyondRetention()
    {
        var recorded = new StringBuilder();
        using var terminal = new TextPart(recorded);
        string line = new('X', 96);
        byte[] row = Encoding.UTF8.GetBytes(line + "\r\n");
        for (int i = 0; i < 120; i++) terminal.Receive(row);
        terminal.CompleteReceive();
        if (recorded.ToString() != string.Concat(Enumerable.Repeat(line + "\r\n", 120)))
            throw new InvalidOperationException("Text recording changed when completed rows retired.");
    }

}
