using System.Text;
using TabTty.Core;
using static TabTty.Core.TerminalReceiveSource;

internal static class MacroReceiveContracts
{
    internal static async Task RunAsync()
    {
        foreach (bool recording in new[] { false, true })
        {
            await SourceLocalCrLfAsync(recording);
            await PendingJisDesignationsAsync(recording);
            await InterruptedStringsAsync(recording);
            await InterruptedControlWaitsAsync(recording);
        }
        Console.WriteLine("PASS MacroReceiveSourceLocalDelimitersAndInterruptedStrings");
    }

    private static async Task SourceLocalCrLfAsync(bool recording)
    {
        foreach (var (encoding, kana, middle) in new (string, bool, byte[])[]
        {
            ("cp932", true, []), ("jis", true, []),
            ("cp932", true, [14]), ("cp932", true, [15]), ("cp932", false, [14]),
            ("jis", true, [14]), ("jis", true, [15]), ("jis", false, [7]),
            ("jis", true, [27, 36, 66]), ("jis", false, [27, 36, 66]),
            ("jis", true, [27, 46, 65]), ("jis", false, [27, 46, 65])
        })
        {
            byte[] input = [120, 13, .. middle];
            bool complete = middle.Length != 0;
            string marker = middle switch
            {
                [] => "", [14] => "!![[SO]]!!", [15] => "!![[SI]]!!", [7] => "!![[BEL]]!!",
                [27, 36, 66] => "!![[ESC:\"$B\"]]!!",
                [27, 46, 65] => "!![[ESC:\".A\"]]!!",
                _ => throw new InvalidOperationException("Missing Text expectation.")
            };
            for (int split = 0; split <= input.Length; split++)
            {
                var snapshot = Capture(encoding, kana, recording, input, split, ($"x\r{marker}y\n", "y\n"), tail: [10]);
                await CheckSecondLineAsync(snapshot, complete);
            }
        }
    }

    private static async Task PendingJisDesignationsAsync(bool recording)
    {
        foreach (var (prefix, suffix) in new (string, string)[]
        {
            ("1B", "2842"), ("1B28", "42"), ("1B24", "42"),
            ("1B2428", "44"), ("1B2E", "41"), ("1B26", "40")
        })
        {
            byte[] pending = Convert.FromHexString(prefix);
            byte[] tail = [10, .. Convert.FromHexString(suffix)];
            // A CR can precede, interrupt or follow the buffered bytes. Only
            // the last position makes the LF adjacent on this source.
            for (int cr = 0; cr <= pending.Length; cr++)
            {
                byte[] input = [120, .. pending[..cr], 13, .. pending[cr..]];
                bool complete = cr != pending.Length;
                string before = Fragment(prefix[..(2 * cr)]);
                string after = Fragment(prefix[(2 * cr)..]);
                string text = $"x{before}\r{after}y\n{Fragment(suffix)}";
                foreach (bool kana in new[] { false, true })
                foreach (var source in new[] { Data, StandardError })
                for (int split = 0; split <= input.Length; split++)
                for (int rest = 0; rest <= tail.Length; rest++)
                {
                    var snapshot = Capture("jis", kana, recording, input, split, (text, "y\n"), tail, rest, source);
                    await CheckSecondLineAsync(snapshot, complete);
                }
            }
        }
    }

    private static string Fragment(string hex) => hex.Length == 0 ? "" : $"!![[FRG:hex={hex}]]!!";

    private static async Task InterruptedControlWaitsAsync(bool recording)
    {
        foreach (var (encoding, bytes, scalar, text) in new (string, byte[], string, string)[]
        {
            ("utf-8", "界"u8.ToArray(), "界", "界"),
            ("utf-8", [0xff], "�", "!![[BAD:hex=FF]]!!"),
            ("utf-8", "�"u8.ToArray(), "�", "�"),
            ("jis", [0xb1], "ｱ", "ｱ")
        })
        {
            byte[] input = [27, 91, .. bytes, 113];
            foreach (var source in new[] { Data, StandardError })
            for (int split = 0; split <= input.Length; split++)
            {
                var snapshot = Capture(encoding, false, recording, input, split,
                    ($"!![[FRG:hex=1B5B]]!!{text}q", "q"), source: source);
                CheckLines(snapshot, [("q", false)]);
                await CheckWaitAsync(snapshot, scalar, false, prompt: true);
                await CheckWaitAsync(snapshot, "q", true, prompt: true);
            }
        }
    }

    private static async Task InterruptedStringsAsync(bool recording)
    {
        foreach (var (encoding, kana, shift) in new (string, bool, byte[])[]
        {
            ("utf-8", false, []), ("cp932", true, []), ("cp932", true, [15]), ("jis", true, [15])
        })
        foreach (var (intro, name) in new (byte, string)[] { (93, "OSC"), (80, "DCS"), (88, "SOS"), (94, "PM"), (95, "APC") })
        foreach (var (delimiter, escaped, screen) in new (byte, string, string)[]
        {
            (9, @"\t", "a\tb"), (10, @"\n", "a\nb"), (13, @"\r", "b")
        })
        {
            byte[] input = [97, 27, intro, 120, 27, .. shift, delimiter, 92, 98];
            bool lineBreak = delimiter != 9;
            string shiftText = shift.Length == 0 ? "" : "!![[SI]]!!";
            string text = $"a!![[FRG:hex=1B{intro:X2}78]]!!!![[FRG:hex=1B]]!!{shiftText}{(char)delimiter}!![[FRG:hex=5C]]!!b";
            for (int split = 0; split <= input.Length; split++)
            {
                var snapshot = Capture(encoding, kana, recording, input, split, (text, screen));
                CheckLines(snapshot, lineBreak ? [("a", true), ("b", false)] : [("a\tb", false)]);
                await CheckCompletedWaitAsync(snapshot, "a", lineBreak);
            }

            // Controls inside a string stay hidden. A real ST ends the string,
            // and the following q is observed before DEC graphics substitution.
            byte[] payload = [97, 27, intro, 120, delimiter, 27, 92, 27, 40, 48, 113];
            string complete = $"a!![[{name}:\"x{escaped}\",end=ST]]!!!![[ESC:\"(0\"]]!!─";
            var terminated = Capture(encoding, kana, recording, payload, 6, (complete, "a─"));
            CheckLines(terminated, [("aq", false)]);
        }
    }

    private static MacroReceiveSnapshot Capture(string encoding, bool kana, bool recording,
        byte[] input, int split, (string Text, string Terminal) log,
        byte[]? tail = null, int tailSplit = 0, TerminalReceiveSource source = Data)
    {
        var history = new MacroReceiveHistory();
        var terminal = new TerminalOutput(20, 100, 4, encoding, kana);
        try
        {
            terminal.ReceiveObserver = update =>
            {
                if (update.Kind == TerminalReceiveEventKind.Character)
                    history.Append(update.Source, update.Character, update.Literal);
            };
            List<byte> raw = [], text = [], screen = [];
            if (recording)
                terminal.BeginPart(1, (_, bytes) => raw.AddRange(bytes),
                    new() { Text = text.AddRange, Terminal = screen.AddRange },
                    () => throw new Exception("Recording refused during macro observation."));
            void Send(byte[] bytes, int at)
            {
                if (at > 0) terminal.Receive(source, bytes.AsSpan(0, at));
                if (at < bytes.Length) terminal.Receive(source, bytes.AsSpan(at));
            }
            Send(input, split);
            if (tail is not null)
            {
                terminal.Receive(source == Data ? StandardError : Data, "y"u8);
                Send(tail, tailSplit);
            }
            if (recording)
            {
                terminal.EndPart(1, 2, false);
                byte[] expected = tail is null ? input : [.. input, 121, .. tail];
                if (!raw.SequenceEqual(expected)) throw new Exception("Macro observation changed Raw recording.");
                if (!text.SequenceEqual(Encoding.UTF8.GetBytes(log.Text)) ||
                    !screen.SequenceEqual(Encoding.Unicode.GetBytes(log.Terminal)))
                    throw new Exception($"Recording mismatch for {encoding}, input {Convert.ToHexString(input)}, split {split}.");
            }
            return history.Snapshot(-1, null);
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static Task CheckSecondLineAsync(MacroReceiveSnapshot snapshot, bool complete)
    {
        CheckLines(snapshot, complete ? [("x", true), ("y", true), ("", false)] : [("x", true), ("y", false)]);
        return CheckCompletedWaitAsync(snapshot, "y", complete);
    }

    private static void CheckLines(MacroReceiveSnapshot snapshot, (string Text, bool Complete)[] expected)
    {
        var actual = snapshot.Lines.Select(line => (line.Text, line.Complete)).ToArray();
        if (!actual.SequenceEqual(expected))
            throw new Exception($"Unexpected macro history {string.Join(", ", actual)}. Expected {string.Join(", ", expected)}.");
    }

    private static Task CheckCompletedWaitAsync(MacroReceiveSnapshot snapshot, string text, bool expected)
        => CheckWaitAsync(snapshot, text, expected, prompt: false);

    private static async Task CheckWaitAsync(MacroReceiveSnapshot snapshot, string text, bool expected, bool prompt)
    {
        var result = await MacroReceiveHistory.SearchAsync(snapshot,
            [new("line", new MacroPattern(text, false, false))], prompt, -1, () => true, default);
        if (result.Match.HasValue != expected)
            throw new Exception($"Unexpected wait result for '{text}' (prompt={prompt}).");
    }
}
