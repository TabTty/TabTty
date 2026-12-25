using TabTty.Core;

internal static partial class RecordingCollisionContracts
{
    // Each expected string is the additional Text from one operation in text-log-format.md.
    private static async Task TextExamplesFlushAsync()
    {
        var resume = new LogStep(LogOperation.Resume, [], "");
        const string graphics = "!![[ESC:\"(0\"]]!!";

        const string escaped = "!![[!![[]]!!";
        (int, string)[] literal = [(4, escaped), (5, escaped + "B"), (6, escaped + "BS"),
            (7, escaped + "BS]"), (8, escaped + "BS]]")];
        const string fragment = "!![[FRG:hex=1B5B]]!!";
        const string interrupted = "!![[FRG:hex=1B5B33]]!!あ";
        LogStep[][] examples =
        [
            [Data("KY", "KY", (1, "K")), Data("\b", "!![[BS]]!!"), Data("X", "X"), Data("\b", "!![[BS]]!!"),
                Data("Y", "Y"), Data("\r", "\r"), Data("\n", "\n")],
            [Data("\u001b[31m", "!![[SGR:31]]!!"), Data("R", "R"), Data("\u001b[0m", "!![[SGR:0]]!!")],
            [Data("\t", "\t"), Data("\r", "\r"), Data("X", "X"), Data("\n", "\n"), Data("\f", "!![[FF]]!!")],
            [Data("\u001b[C", "!![[CUF]]!!"), Data("\u001b[0C", "!![[CUF:0]]!!"), Data("\u001b[003C", "!![[CUF:003]]!!")],
            [Data("\u001b[;34H", "!![[CUP:;34]]!!")],
            [Data("!![[BS]]!!X", escaped + "BS]]!!X", literal)],
            [Data("abc!!", "abc", (1, "a"), (2, "ab"), (3, "abc")), Stop("!![[FRG:hex=2121]]!!")],
            [Data("\u001b[", ""), Data("31m", "!![[SGR:31]]!!")],
            [Data("\u001b[", ""), Stop("!![[FRG:hex=1B5B]]!!"), resume, Data("31m", "!![[FRG:hex=33316D]]!!")],
            [Data("\u001b[", ""), Error("ERROR", fragment + "ERROR",
                (1, fragment + "E"), (2, fragment + "ER"), (3, fragment + "ERR"), (4, fragment + "ERRO")), Data("31m", "!![[FRG:hex=33316D]]!!")],
            [Data("\u001b[31", ""), Data("\u0018", "!![[FRG:hex=1B5B3331]]!!!![[CAN]]!!")],
            [RawBytes([0xff], "!![[BAD:hex=FF]]!!"), Data("\ufffd", "\ufffd")],
            [Data("\u001b]0;a]]!!b\a", "!![[OSC:0,\"a\\u005D\\u005D!!b\",end=BEL]]!!")],
            [Data("\u001f", "!![[US]]!!")],
            [Data("\u001b[999z", "!![[UNK:hex=1B5B3939397A]]!!")],
            [Data("!![[BS]]!!", escaped + "BS]]", literal), new(LogOperation.Eof, [], "!![[FRG:hex=2121]]!!"), Stop()],
            [RawBytes([0xef], ""), RawBytes([0xbb, 0xbf], "")],
            [RawBytes([0xef], ""), Error("X", "!![[FRG:hex=EF]]!!X"), RawBytes([0xbb, 0xbf], "!![[FRG:hex=BBBF]]!!")],
            [Data("\u001b[3", ""), Data("あmZ", interrupted + "mZ", (3, interrupted), (4, interrupted + "m"))],
            [Stop(), RawBytes([0xc3], ""), resume, RawBytes([0xa9, 0x0a], "!![[FRG:hex=A9]]!!\n", (1, "!![[FRG:hex=A9]]!!"))],
            [Stop(), Data("は", ""), resume, Data("\u3099\n", "\u3099\n", (3, "\u3099"))],

            // Character sets and saved cursors.
            [Data("\u001b(0", graphics), Echo("q"), Data("q", "─")],
            [Echo("\u001b(0"), Data("q", "─")],
            [Data("\u001b(0", graphics), Error("q", "q"), Data("q", "─")],
            [Data("\u001b(", ""), Stop("!![[FRG:hex=1B28]]!!"), resume, Data("0q", "!![[FRG:hex=30]]!!─", (1, "!![[FRG:hex=30]]!!"))],
            [Data("\u001b(0", graphics), Data("\u001b7", "!![[ESC:\"7\"]]!!"), Data("\u001b(B", "!![[ESC:\"(B\"]]!!"),
                Data("\u001b[u", "!![[CSI:\"u\"]]!!"), Data("q", "─")],
            [Data("\u001b(0", graphics), Data("\u001b[s", "!![[CSI:\"s\"]]!!"), Data("\u001b[!p", "!![[CSI:\"!p\"]]!!"),
                Data("\u001b8", "!![[ESC:\"8\"]]!!"), Data("q", "q")],
            [Data("\u001b(0", graphics), Data("q", "─"), Data("\u001bc", "!![[ESC:\"c\"]]!!"), Data("q", "q")],
        ];

        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        var profile = ConnectionProfile.CreateTelnet("Text", "localhost", recordText: true);
        int runs = 0;
        for (int number = 0; number < examples.Length; number++)
        {
            var example = new WriterExample($"Text example {number + 1}", examples[number],
                Columns: 80, Rows: 5, Retained: 100);
            await Run();
            for (int i = 0; i < example.Steps.Length; i++)
            {
                int length = example.Steps[i].Input.Length;
                if (length == 0) continue;
                for (int split = 0; split <= length; split++) await Run((i, split));
            }

            async Task Run((int Step, int Offset)? split = null)
            {
                var path = Path.Combine(folder.Path, $"text-{++runs}");
                try { await CheckExampleAsync(profile, path, example, split, deadline.Token); }
                catch (Exception error)
                {
                    string input = split is { } cut ? $"step {cut.Step + 1} split at byte {cut.Offset}" : "whole input";
                    throw new InvalidOperationException(
                        $"{example.Id}, {input}. {error.Message}", error);
                }
            }
        }
        Console.WriteLine($"PASS Text writer double flush for {examples.Length} examples ({runs} runs per encoding, UTF-16 LE and UTF-8)");
    }
}
