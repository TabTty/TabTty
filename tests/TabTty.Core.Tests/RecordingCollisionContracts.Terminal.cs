using System.Text.Json.Nodes;
using TabTty.Core;

internal static partial class RecordingCollisionContracts
{
    private static async Task TerminalExamplesFlushAsync()
    {
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        var original = ConnectionProfile.CreateTelnet("Terminal", "localhost", recordTerminal: true);
        var json = JsonNode.Parse(original.ToEditorJson())!;
        var ids = new HashSet<string>();
        int runs = 0;
        var examples = BasicExamples().Concat(RetirementExamples()).Concat(ThresholdExamples())
            .Concat(ReflowExamples()).Concat(AlternateResizeExamples());
        foreach (var example in examples)
        {
            ids.Add(example.Id);
            json["logging"]!["terminalUnwrittenCellThreshold"] = example.Threshold;
            var profile = original.Edit(json.ToJsonString());
            string path = Path.Combine(folder.Path, $"{example.Id}-{++runs}");
            try
            {
                await CheckExampleAsync(profile, path, example, null, deadline.Token);
            }
            catch (Exception error)
            {
                throw new InvalidOperationException(
                    $"{example.Id}, run {runs}, {example.Columns}x{example.Rows}, threshold {example.Threshold}. {error.Message}", error);
            }
        }
        var required = Enumerable.Range(1, 57).Select(i => $"T{i:00}")
            .Concat(Enumerable.Range(1, 42).Select(i => $"S{i:00}"));
        if (!ids.SetEquals(required))
            throw new InvalidOperationException("Terminal writer cases must cover T01–T57 and S01–S42.");
        Console.WriteLine($"PASS Terminal writer double flush for {ids.Count} examples ({runs} runs per encoding, UTF-16 LE and UTF-8)");
    }

    private const string Esc = "\u001b";
    private const string Enter = Esc + "[?1049h";
    private const string Leave = Esc + "[?1049l";
    private const string Mark = "\uFEFF";
    private static string Next(int rows) => string.Concat(Enumerable.Repeat(Esc + "E", rows));

    private static IEnumerable<WriterExample> BasicExamples()
    {
        yield return new("T01", [Data("KY"), Data("\bX\bY\r"), Data("\n", "KY\r\n")]);
        foreach (var (id, saved, edit, output) in new[]
        {
            ("T02", "KY", Esc + "[1;3H\bX\bY", "Y"),
            ("T03", "ABC", Esc + "[1;2HX", "X"),
            ("T04", "ABC", Esc + "[1;2H" + Esc + "[P", ""),
            ("T05", "ABC", Esc + "[1;2HB", "B"),
            ("T06", "ABCDE", Esc + "[1;2HX" + Esc + "[1;4HY", "XY"),
            ("T07", "ABCDE", Esc + "[1;2HX Y", "X Y"),
            ("T09", "結果:10", Esc + "[1;6H20", "20"),
            ("T10", "結果:10", Esc + "[H" + Esc + "[2K結果:20", "結果:20")
        })
            yield return new(id, [Data(saved), Data("\r\n", saved + "\r\n"), Data(edit), Data("\r\n", output + "\r\n")]);
        yield return new("T08", [Data("結果:10"), Data("\r結果:20"), Data("\n", "結果:20\n")]);
        yield return new("T11", [Data("ABC"), Data("\r"), Stop("ABC")]);
        yield return new("T12", [Data("ABC"), Data("\r"), Data("\n", "ABC\r\n")]);
        yield return new("T13", [Data("A"), Data(Esc + "[2;1HB"), Data("\n", "A\r\nB\n")]);

        var wrap = Data("ABCDEF\r\n", "ABCDEF\r\n");
        var insert = Data(Esc + "[2;1H" + Esc + "[L");
        var second = Data(Esc + "[3;1H\r\n", "\r\n");
        yield return new("T18", [wrap, insert, Data(Esc + "[H\r\n", "\r\n"), second], 4, 6);
        yield return new("T19", [wrap, Data(Esc + "[HX"), insert, Data(Esc + "[H\r\n", "X\r\n"), second], 4, 6);
        yield return new("T20", [Data("ABC"), Data(Esc + "[2G" + Esc + "[X"), Data("\r\n", "A C\r\n")]);
        yield return new("T21", [Data("ABC"), Data(Esc + "[2G" + Esc + "[P"), Data("\r\n", "AC\r\n")]);
        yield return new("T22", [Data("ABC"), Data(Esc + "[3G" + Esc + "[X"), Stop("AB")]);
        yield return new("T23", [Data("ABC"), Data(Esc + "[3G "), Stop("AB ")]);
        yield return new("T24", [Data("A\tB"), Data("\n", "A\tB\n")]);
        yield return new("T25", [Data("A\tB"), Data(Esc + "[4GX"), Data("\n", "A  X    B\n")]);

        var resume = new LogStep(LogOperation.Resume, [], "");
        yield return new("T28", [Data(Enter), Data("X"), Data(Leave, "X")]);
        yield return new("T29", [Echo("ABC"), Echo("\r\n", "ABC\r\n")]);
        yield return new("T30", [Data("A"), Stop("A"), Data("B"), resume, Data("C\r"), Data("\n", "C\r\n")]);
        yield return new("T31", [Data("界e\u0301"), Resize(4, 3), Data("\n", "界e\u0301\n")]);
        yield return new("T32", [Data("A"), Data(Enter, "A")]);
        var erase = Data(Esc + "[2J" + Esc + "[H");
        yield return new("T33", [Data(Enter), Data("X\n"), erase, Stop()]);
        yield return new("T34", [Data(Enter), Data("X\n"), erase, Data("done"), Data(Leave, "done")]);
        var alternate = Data(Enter + "A");
        yield return new("T35", [alternate, Stop("A"), Data(Leave)]);
        yield return new("T36", [alternate, Stop("A"), Data("\rB"), resume, Data(Leave, "B")]);
        yield return new("T37", [alternate, Stop("A"), resume, Data(Leave, "A")]);
        yield return new("T38", [Data("A\n", "A\n"), Data(Enter), Data("X"), Data(Leave, "X")]);
        yield return new("T39", [alternate, Stop("A"), Data("\rB"), Data(Leave), resume, Stop()]);
        yield return new("T40", [Stop(), RawBytes([0xc3]), resume, RawBytes([0xa9]), Data("\n", "é\n")]);
        yield return new("T41", [Data("Ae"), Stop("Ae"), resume, Data("\u0301"), Data("\n", "e\u0301\n")]);
        yield return new("T42", [Stop(), Data("あは"), resume, Data("\u3099"), Data("\n", "は\u3099\n")]);
        yield return new("T43", [Data("A"), Data(Enter, "A"), Data("X"), Data(Leave, "\r\nX"), Data("B"), Stop("\r\nB")]);
    }

    private static IEnumerable<WriterExample> RetirementExamples()
    {
        // NEL scrolls without introducing an LF capture boundary.
        LogStep[] retire = [Data("A" + Next(99) + "B"), Data(Next(1), "A")];
        yield return new("T14", [.. retire, Stop("\r\nB")], Rows: 2, Retained: 100);
        yield return new("T15", [.. retire, Data(Next(98)), Data(Next(1), "\r\nB")], Rows: 2, Retained: 100);
        LogStep[] saved = [Data("A\r\n", "A\r\n"), Data(Next(98) + "B"), Data(Next(1))];
        yield return new("T16", [.. saved, Data(Next(1)), Stop("B")], Rows: 2, Retained: 100);
        yield return new("T17", [.. saved, Stop("B")], Rows: 2, Retained: 100);
        LogStep[] wrapped = [Data("ABCDEF"), Resize(4, 99), Data(Esc + "[99;1H" + Next(1)), Data(Next(1), "ABCD")];
        yield return new("T26", [.. wrapped, Stop("EF")], Columns: 4, Rows: 100, Retained: 100);
        yield return new("T27", [.. wrapped, Data("\n", "EF\n")], Columns: 4, Rows: 100, Retained: 100);

        var margin = Data(Esc + "[1;2rA" + Esc + "[2;1HB" + Esc + "[H");
        yield return new("T44", [margin, Data(Esc + "[M"), Stop("B")], Rows: 4, Retained: 100);
        yield return new("T45", [margin, Data(Esc + "[S", "A\r\nB")], Rows: 4, Retained: 100);
        foreach (var (id, outside) in new[] { ("T46", "H"), ("T56", Mark) })
            yield return new(id, [Data("\r" + outside + Next(4)), margin,
                Data(Esc + "[S", outside + "\r\nA"), Stop("\r\nB")], Rows: 4, Retained: 100);
        yield return new("T47", [.. retire, Data(Esc + "[HC\n", "\r\nC\n")], Rows: 2, Retained: 100);
        yield return new("T48", [margin, Data(Esc + "[2;1H\n", "A\r\nB\n")], Rows: 4, Retained: 100);
        yield return new("T49", [.. retire, Data(Esc + "[H" + Esc + "[2K")], Rows: 2, Retained: 100);
        yield return new("T50", [margin, Data(Esc + "[1;100r" + Esc + "[S", "A\r\nB")], Rows: 100, Retained: 100);
        foreach (var (id, threshold) in new[] { ("T51", 1_000), ("T54", 0) })
            yield return new(id, [Data("A" + Next(4_999) + "BBBBBBBBB"), Data(Next(1), "A"),
                Stop("\r\nBBBBBBBBB")], Threshold: threshold);
        yield return new("T52", [.. retire, Stop("\r\nB")], Columns: 80, Rows: 99, Retained: 100, Threshold: 7_921);
        yield return new("T53", [Data("A\n", "A\n"), Data("\rB"), Data(Esc + "[S"), Stop("B")],
            Columns: 80, Rows: 100, Retained: 100);
        foreach (var view in new[] { ReadRow(true, 0, "A"), ReadRow(false, 0, "old") })
            yield return new("T55", [Data("old\r\n", "old\r\n"), Data(Next(4_998)),
                Data(Esc + "[1;2rA" + Esc + "[2;1HBBBBBBBBB" + Esc + "[H"), view,
                Data(Esc + "[S", "A\r\nBBBBBBBBB")], Threshold: 1_000);
        // A hidden tab requests no snapshot.
        foreach (LogStep[] view in new LogStep[][] { [ReadRow(true, 1, "B")], [ReadRow(false, 0, "A")], [] })
            yield return new("T57", [Data("A" + Next(2) + "B" + Next(97)), .. view,
                Data(Next(1), "A"), Stop("\r\nB")], Columns: 80, Rows: 99, Retained: 100);
    }

    private static IEnumerable<WriterExample> ThresholdExamples()
    {
        string history = new('A', 10_240);
        var scroll = Data(Next(24));
        yield return new("S01", [Data(history), scroll, Stop(history)], Threshold: 10_240);
        yield return new("S02", [Data(history), scroll, Data("B", history), Stop("\r\nB")], Threshold: 10_240);
        yield return new("S03", [Data("ABC"), Data(Esc + "[2GX"), Data("\bX"), Stop("AXC")], Threshold: 3);
        yield return new("S04", [Data("ABC"), Data(Esc + "[3G" + Esc + "[X"), Data("D"), Stop("ABD")], Threshold: 3);
        yield return new("S05", [Data("AB"), Data("界", "AB界")], Threshold: 3);
        yield return new("S06", [Data("A"), Data("\t", "A\t")], Threshold: 3);
        yield return new("S07", [Data("ABC"), Data("\u0301"), Stop("ABC\u0301")], Threshold: 3);
        yield return new("S08", [Data(history + "A"), Stop(history + "A")]);
        yield return new("S09", [Data(Enter), Data("ABCDE"), Data("\n"), Data(Leave, "ABCDE")], Threshold: 3);
        foreach (var view in new[] { ReadRow(true, 0, "A"), ReadRow(true, 23, "BC"), ReadRow(false, 0, "old") })
            yield return new("S10", [Data("old\r\n", "old\r\n"), Data(Next(23)),
                Data(Esc + "[HA" + Esc + "[24;1HBC"), view, Data("D", "A\r\nBCD")], Threshold: 3);
        // ProfileThresholdAsync also changes the saved value between connections.
        yield return new("S11", [Data("ABC"), Data("D", "ABCD")], Threshold: 3);
        yield return new("S11", [Data("ABC"), Data("D"), Stop("ABCD")], Threshold: 0);
        yield return new("S12", [Data(history), scroll, Data("B", history), Data("\n", "\r\nB\n")], Threshold: 10_240);

        string active = new('A', 1_919);
        var fill = Data(Esc + "[H" + active);
        var tail = Stop("\r\n" + active + "B");
        yield return new("S13", [Data("H"), scroll, fill, Data("B", "H"), tail], Threshold: 1_920);
        yield return new("S14", [Data("HH"), scroll, fill, Data("B", "HH"), tail], Threshold: 1_921);
        yield return new("S15", [Data("HH"), scroll, fill, Data("B", "HH"), Data(Esc + "[2J")], Threshold: 1_921);
        yield return new("S16", [Data("A"), scroll, Data(Esc + "[HBC"), Data("D", "A"),
            Data("\n", "\r\nBCD\n")], Threshold: 3);

        // The leading CR makes the first U+FEFF content, distinct from the file preamble.
        var deferred = Data("\r" + Mark + Next(24) + "ABC");
        var cross = Data("D", Mark);
        var overwrite = Data(Esc + "[2GX", "\r\nAXCD");
        yield return new("S17", [deferred, cross, Stop("\r\nABCD")], Threshold: 3);
        yield return new("S18", [deferred, cross, overwrite], Threshold: 3);
        yield return new("S19", [deferred, cross, Data(Esc + "[2G" + Esc + "[X"), Data("\n", "\r\nA CD\n")], Threshold: 3);
        yield return new("S21", [deferred, cross, Data(Esc + "[80G"), Data("\t"), overwrite], Threshold: 3);
        foreach (string erase in new[] { "[X", "[K" })
            yield return new("S24", [deferred, cross, Data(Esc + erase), overwrite], Threshold: 3);
        foreach (int width in new[] { 79, 81 })
            yield return new("S30", [deferred, cross, Resize(width, 24), overwrite], Threshold: 3);

        const string repeated = "\r\nABCD" + Mark;
        LogStep[][] repetitions =
        [
            [Error(Esc + "[2b", repeated)],
            [Error(Esc + "[b", repeated), Error(Esc + "[b")],
            [Error(Mark, repeated), Error(Mark)]
        ];
        foreach (var repeat in repetitions)
            yield return new("S31", [Error("\r" + Mark), Data(Next(24) + "ABCD", Mark), .. repeat, Data(Esc + "[X")],
                Threshold: 3);

        string letters = new string('A', 511) + "B";
        yield return new("S35", [Data("\r" + Mark + Next(24) + letters, Mark),
            Resize(80, 25, "\r\n" + letters)], Threshold: 511);
        foreach (var (edit, output) in new[] { (Esc + "[P", "\r\nABCD"), (Esc + "[@", "\r\nA  BCD") })
            yield return new("S42", [Data("\r" + Mark + Next(24) + "A" + Esc + "[CBC"), cross,
                Data(string.Concat(Enumerable.Repeat(edit, 300))), Data(Esc + "[2G"), Data(edit, output)], Threshold: 3);
    }

    private static IEnumerable<WriterExample> ReflowExamples()
    {
        var wideTail = Stop("\r\nC界");
        yield return new("S20", [Data(Esc + "[100;1Hxxx"), Data(Esc + "[H\n", "xxx\n"),
            Data(Esc + "[HA" + Next(1) + "H" + Next(97) + "B" + Next(1) + Esc + "[4GC"),
            Resize(4, 2), Data("界", "A\r\nH\r\nB"), wideTail], Columns: 4, Rows: 100, Retained: 100, Threshold: 4);
        yield return new("S22", [Data(Esc + "[98;1H12345\n", "12345\n"),
            Data(Esc + "[HA" + Esc + "[98;1H" + Esc + "[4XH" + Esc + "[99;1HB" + Esc + "[100;4HC"),
            Resize(4, 2), Data("界", "A\r\nH   B"), wideTail], Columns: 4, Rows: 100, Retained: 100, Threshold: 4);

        var tab = Data(Esc + "[4G\t");
        LogStep[] corner = [Data(Esc + "[100;4HC"), Resize(4, 99)];
        foreach (int threshold in new[] { 6, 7 })
        {
            yield return new("S23", [tab, Resize(4, 100), .. corner, Data("界", "\t"), wideTail],
                Columns: 9, Rows: 99, Retained: 100, Threshold: threshold);
            yield return new("S23", [tab, Data(Esc + "[6G" + Mark), Resize(4, 100), .. corner,
                Data("界", "\t" + Mark), wideTail], Columns: 9, Rows: 99, Retained: 100, Threshold: threshold);
        }
        yield return new("S23", [tab, Resize(4, 100), Data(Esc + "[2;4H" + Esc + "[X"), .. corner,
            Data("界", " "), Stop("   \r\nC界")], Columns: 9, Rows: 99, Retained: 100, Threshold: 7);
        yield return new("S23", [tab, Resize(4, 100), .. corner, Data("界", "\t"), Resize(4, 100),
            Data(Esc + "[1;2HX"), Stop("X\r\nC界")], Columns: 9, Rows: 99, Retained: 100, Threshold: 7);

        var twoCells = Data(Esc + "[1;2rA" + Esc + "[2;2HC");
        var eraseRow = Data("\r" + Esc + "[2K");
        yield return new("S25", [twoCells, Data(Esc + "[2b", "A\r\nC"), eraseRow], 2, 3, Threshold: 2);
        yield return new("S25", [twoCells, Data("C", "A\r\nC"), Data("C"), eraseRow], 2, 3, Threshold: 2);
        var margin = Data(Esc + "[1;2r" + Esc + "[2;2HD");
        foreach (int threshold in new[] { 0, 99, 10_240 })
            yield return new("S26", [Data("ABCDEFGH"), margin, Data("界", "ABCDEFGH"), Stop("界")],
                2, 4, Threshold: threshold);
        foreach (var (height, region) in new[] { (6, "[3;4r"), (5, "[2;3r") })
        {
            var place = Data(Esc + "[HH" + Esc + "[8GB" + Esc + "[4;1HZ");
            string scroll = Esc + region + Esc + "[S";
            yield return new("S27", [place, Resize(2, height), Data(scroll, "H      B"), Stop("\r\nZ")], 10, 4);
            yield return new("S27", [Data(Esc + "[4GW\n", "W\n"), place, Resize(2, height),
                Data(scroll, "H     B"), Stop("\r\nZ")], 10, 4);
        }
        foreach (int gap in new[] { 1, 2, 3 })
        {
            LogStep[] setup = [Data($"{Esc}[7G\t{Esc}[{9 + gap}GY"), Resize(7, 100),
                Data(Esc + "[100;7HC"), Resize(7, 99)];
            string body = "\t" + new string(' ', gap) + "Y";
            yield return new("S28", [.. setup, Data("界", body), wideTail],
                Columns: 16, Rows: 99, Retained: 100, Threshold: 4);
            yield return new("S28", [.. setup, Data("\n", body + "\r\nC\n")],
                Columns: 16, Rows: 99, Retained: 100, Threshold: 4);
        }
        yield return new("S29", [Data("ABCDEFG"), Data(Esc + "[1;2H" + Esc + "[X"), Data(Esc + "[4;2HH"),
            margin, Data("界", "A CD界EFGH")], 2, 4, Threshold: 7);
        foreach (int width in new[] { 2, 4, 5, 8 })
        {
            string edge = $"{Esc}[2;{width}H";
            string row = "A\r\nH" + new string(' ', width - 2) + "界";
            if (width >= 4)
                yield return new("S32", [Data(Esc + "[1;2rA" + Esc + "[2;1HH" + Esc + "[4;1HYZ"),
                    Data(edge + "界", row + "\r\nYZ")], width, 5, Threshold: 4);
            yield return new("S37", [Data(edge + "qr" + Esc + "[H\n", "qr\n"),
                Data(Esc + "[1;2rA" + Esc + "[2;1H" + Esc + "[2KH"), Data(edge + "界", row)], width, 3, Threshold: 2);
        }
    }

    private static IEnumerable<WriterExample> AlternateResizeExamples()
    {
        var tab = Data(Enter + "A\tB");
        var shrink = Resize(4, 3);
        var restore = Resize(12, 3);
        yield return new("S33", [tab, shrink, Data(Leave, "A\t")], 12, 3);
        yield return new("S33", [tab, shrink, restore, Data(Esc + "[5GX"), Data(Leave, "A   X   ")], 12, 3);
        yield return new("S33", [tab, Data(Esc + "[5G" + Esc + "[K"), Data(Leave, "A   ")], 12, 3);
        yield return new("S33", [tab, shrink, Data(Esc + "[3GX"), restore, Data(Leave, "A X ")], 12, 3);

        var eraseFirst = Data(Esc + "[1G" + Esc + "[X");
        foreach (int rows in new[] { 2, 4 })
        {
            var height = Resize(2, rows);
            yield return new("S38", [Data(Enter + "AB"), height, Data("CD"), Stop("ABCD")], 2, 3);
            yield return new("S39", [Data(Enter + "e"), height, Data("\u0301"), eraseFirst], 2, 3);
        }
        foreach (bool exit in new[] { false, true })
        {
            LogStep Capture(string body) => exit ? Data(Leave, body) : Stop(body);
            foreach (int rows in new[] { 2, 4 })
            {
                yield return new("S34", [Data(Enter + "ABCD"), Resize(2, rows), Capture("ABCD")], 2, 3);
                yield return new("S34", [Data(Enter + "AB\r\nCD"), Resize(2, rows), Capture("AB\r\nCD")], 2, 3);
            }
            var edit = Data(Esc + "[1G" + Esc + "[P" + Esc + "[4GX");
            yield return new("S36", [tab, shrink, edit, Capture("   X")], 12, 3);
            yield return new("S36", [tab, shrink, edit, restore, Capture("   X")], 12, 3);
            yield return new("S40", [Data(Enter + "ABCD"), Resize(3, 3), Resize(2, 3), Capture("AB\r\nCD")], 2, 3);
            foreach (var (glyph, accent) in new[] { ("e", "\u0301"), ("は", "\u3099") })
                yield return new("S41", [Data(Enter + glyph), Resize(4, 3), Data(accent),
                    ReadRow(true, 0, glyph + accent), eraseFirst, Capture("")], 3, 3);
        }
        yield return new("S41", [Data(Enter + "AB"), Resize(3, 3), Data("\u0301"), eraseFirst, Stop("\u0301")], 2, 3);
    }
}
