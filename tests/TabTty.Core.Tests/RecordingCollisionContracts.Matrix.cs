using System.Text;
using System.Text.Json.Nodes;
using TabTty.Core;

internal static partial class RecordingCollisionContracts
{
    private static async Task RecordingMatrixAsync()
    {
        foreach (bool utf8 in new[] { false, true })
        foreach (var selection in Selections())
        {
            using var folder = new TemporaryDirectory();
            var profile = ConnectionProfile.CreateSerial("matrix", new("COM1"), localEcho: true,
                recordRaw: selection.Raw, recordText: selection.Text, recordTerminal: selection.Terminal);
            var json = JsonNode.Parse(profile.ToEditorJson())!;
            json["logging"]!["encoding"] = utf8 ? "utf-8" : "utf-16le";
            profile = profile.Edit(json.ToJsonString());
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
}
