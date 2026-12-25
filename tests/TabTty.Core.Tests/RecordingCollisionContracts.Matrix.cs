using System.Text;
using TabTty.Core;

internal static partial class RecordingCollisionContracts
{
    private static async Task RecordingMatrixAsync()
    {
        foreach (bool utf8 in new[] { false, true })
        foreach (var selection in Selections())
        {
            using var folder = new TemporaryDirectory();
            var initial = ConnectionProfile.CreateSerial("matrix", new("COM1"), localEcho: true,
                recordRaw: selection.Raw, recordText: selection.Text, recordTerminal: selection.Terminal);
            var profile = WithLogEncoding(initial, utf8);
            string path = Path.Combine(folder.Path, "matrix.ttty");
            await profile.SaveNewAsync(path);
            var writer = profile.RecordsOutput ? SessionRecording.Open(path, profile) : null;
            var display = new TerminalOutput(80, 100, 5);
            var raw = new List<byte>();
            var text = new List<byte>();
            var terminal = new List<byte>();
            try
            {
                if (writer != null)
                    display.BeginPart(1, selection.Raw ? Raw : null, new()
                    {
                        Text = selection.Text ? bytes => Capture(text, RecordingFormat.Text, bytes) : null,
                        Terminal = selection.Terminal ? bytes => Capture(terminal, RecordingFormat.Terminal, bytes) : null
                    }, _ => throw new InvalidOperationException("Recording was refused."));

                display.Receive(TerminalReceiveSource.Data, [0x41, 0xe7]);
                writer?.FlushReceived();
                display.Receive(TerminalReceiveSource.Data, [0x95, 0x8c, .. "😀e\u0301"u8]);
                display.EchoUtf8("L"u8);
                display.Receive(TerminalReceiveSource.StandardError, "B"u8);
                display.Receive(TerminalReceiveSource.Data, "\bC\r\n"u8);
                display.Resize(5, 5);
                display.Resize(80, 5);
                display.Receive(TerminalReceiveSource.Data, [0xc3]);
                display.CompleteReceive();
                display.CompleteReceive();
                if (writer != null) display.EndPart(1, 2, abort: false);
                if (display.GetRows()[0] != "A界😀e\u0301LC")
                    throw new InvalidOperationException("Recording changed the reflowed row.");
            }
            finally
            {
                display.ReleaseNativeState();
                if (writer != null) await writer.FinishAsync().WaitAsync(TimeSpan.FromSeconds(10));
            }
            if (writer?.Failure is { } failure) throw new InvalidOperationException(failure);

            byte[] payload = [.. "A界😀e\u0301B\bC\r\n"u8, 0xc3];
            string received = "A界😀e\u0301B!![[BS]]!!C\r\n!![[FRG:hex=C3]]!!";
            // EOF replaces the incomplete character once on screen. Text preserves its byte as FRG.
            string edited = "A界😀e\u0301LC\r\n\ufffd";
            Check(".raw.tttylog", selection.Raw, raw, payload, payload, []);
            CheckTextual(".log", selection.Text, text, received);
            CheckTextual(".term.tttylog", selection.Terminal, terminal, edited);

            void Raw(int owner, ReadOnlySpan<byte> bytes)
            {
                if (owner != 1) throw new InvalidOperationException("Unexpected Raw owner.");
                raw.AddRange(bytes);
                writer!.EnqueueRaw(bytes);
            }

            void Capture(List<byte> collected, RecordingFormat format, byte[] bytes)
            {
                collected.AddRange(bytes);
                writer!.Enqueue(format, bytes);
            }

            void CheckTextual(string suffix, bool selected, List<byte> captured, string expected) =>
                Check(suffix, selected, captured, Encoding.Unicode.GetBytes(expected),
                    (utf8 ? Encoding.UTF8 : Encoding.Unicode).GetBytes(expected), utf8 ? [] : [0xff, 0xfe]);

            void Check(string suffix, bool selected, List<byte> captured, byte[] native, byte[] body, byte[] setup)
            {
                var files = Directory.GetFiles(folder.Path, "*" + suffix, SearchOption.AllDirectories);
                if (files.Length != (selected ? 1 : 0))
                    throw new InvalidDataException($"{selection}, {profile.LogEncoding}: unexpected {suffix} file count.");
                Bytes(captured.ToArray(), selected ? native : []);
                if (selected) CheckFile(files.Single(), [.. setup, .. body]);
            }
        }
        Console.WriteLine("PASS native bodies and complete files for eight selections in both log encodings");
    }

    private static async Task SplitUtf8AcrossRecordingPartsAsync()
    {
        foreach (bool utf8 in new[] { false, true })
        foreach (var selection in Selections())
        {
            if (selection == default) continue;
            using var folder = new TemporaryDirectory();
            var profile = WithLogEncoding(ConnectionProfile.CreateSerial("split", new("COM1"),
                recordRaw: selection.Raw, recordText: selection.Text, recordTerminal: selection.Terminal), utf8);
            string path = Path.Combine(folder.Path, "split.ttty");
            await profile.SaveNewAsync(path);
            using var model = new NativeTerminalCore(80, 5, 100, 1, new ResourceQuota(32 * 1024 * 1024));
            model.RecordingRefused = failure => throw new InvalidOperationException(failure.Message);
            uint flags = selection.Terminal ? NativeTerminalCore.TerminalRecording : 0;
            uint formats = flags | (selection.Text ? NativeTerminalCore.TextRecording : 0)
                | (selection.Raw ? NativeTerminalCore.RawRecording : 0);
            var clock = new RecordingDateClock(DateTimeOffset.UtcNow);
            var first = SessionRecording.Open(path, profile, timeProvider: clock);
            await CheckPartAsync(first, 1, [0x41, 0xe3], [0x41, 0xe3], "A!![[FRG:hex=E3]]!!", "A");
            model.RawSink = (_, _) => throw new InvalidOperationException("Raw was delivered while paused.");
            if (!model.TryFeed(0, [0x81], 0, default))
                throw new InvalidOperationException("The paused terminal rejected a UTF-8 continuation.");
            await CheckPartAsync(first.OpenPart(2), 3, [0x82, 0xff], [0x82, 0xff],
                "!![[FRG:hex=82]]!!!![[BAD:hex=FF]]!!", "あ\ufffd");
            if (!model.TrySnapshot(out var rows) || rows![0] != "Aあ\ufffd")
                throw new InvalidOperationException("A recording cutoff interrupted the UTF-8 decoder.");

            async Task CheckPartAsync(SessionRecording writer, int owner, byte[] payload, byte[] expectedRaw,
                string expectedText, string expectedTerminal)
            {
                var raw = new List<byte>();
                var text = new List<byte>();
                var terminal = new List<byte>();
                // Observe Raw independently of the selection.
                model.RawSink = (interval, bytes) =>
                {
                    if (!selection.Raw || interval != owner)
                        throw new InvalidOperationException($"Unexpected Raw delivery for interval {interval}.");
                    raw.AddRange(bytes);
                    writer.EnqueueRaw(bytes);
                };
                var sinks = new RecordingSinks
                {
                    Text = bytes => { text.AddRange(bytes); writer.Enqueue(RecordingFormat.Text, bytes); },
                    Terminal = bytes => { terminal.AddRange(bytes); writer.Enqueue(RecordingFormat.Terminal, bytes); }
                };
                try
                {
                    model.BeginPart(formats, owner);
                    if (!model.TryFeed(0, payload, flags, sinks) ||
                        model.EndPart(formats, owner, owner + 1, false, sinks) != RecordingEnd.Applied)
                        throw new InvalidOperationException($"Recording failed for interval {owner}.");
                }
                finally { await writer.FinishAsync().WaitAsync(TimeSpan.FromSeconds(10)); }
                if (writer.Failure is { } failure) throw new InvalidOperationException(failure);
                Bytes(raw.ToArray(), selection.Raw ? expectedRaw : []);
                Bytes(text.ToArray(), selection.Text ? Encoding.Unicode.GetBytes(expectedText) : []);
                Bytes(terminal.ToArray(), selection.Terminal ? Encoding.Unicode.GetBytes(expectedTerminal) : []);
                CheckFiles(".raw.tttylog", selection.Raw, expectedRaw);
                CheckFiles(".log", selection.Text, utf8 ? Encoding.UTF8.GetBytes(expectedText) :
                    [0xff, 0xfe, .. Encoding.Unicode.GetBytes(expectedText)]);
                CheckFiles(".term.tttylog", selection.Terminal, utf8 ? Encoding.UTF8.GetBytes(expectedTerminal) :
                    [0xff, 0xfe, .. Encoding.Unicode.GetBytes(expectedTerminal)]);

                void CheckFiles(string suffix, bool selected, byte[] expected)
                {
                    var files = Directory.GetFiles(folder.Path, "*" + suffix, SearchOption.AllDirectories);
                    if (files.Length != (selected ? writer.PartNumber : 0))
                        throw new InvalidOperationException($"Unexpected {suffix} files for {selection}, interval {owner}.");
                    if (selected) CheckFile(files.Order(StringComparer.Ordinal).Last(), expected);
                }
            }
        }
        Console.WriteLine("PASS UTF-8 bytes across recording pauses at the adapter and in both parts for both encodings");
    }
}
