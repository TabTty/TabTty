using System.Diagnostics;
using TabTty.Core;
using static TabTty.Core.TerminalHistory;

internal static class TerminalContractCases
{
    internal static IEnumerable<(int Input, int Expected)> ReadPairs(string name)
    {
        foreach (string line in File.ReadLines(Path.Combine(AppContext.BaseDirectory, name)))
        {
            var fields = line.Split(' ');
            if (fields.Length != 2) throw new InvalidDataException($"Invalid {name} case.");
            yield return (int.Parse(fields[0], System.Globalization.CultureInfo.InvariantCulture),
                int.Parse(fields[1], System.Globalization.CultureInfo.InvariantCulture));
        }
    }

    internal static void Check(int input, int expected, int actual, string contract)
    {
        if (actual != expected)
            throw new InvalidOperationException($"{contract} for {input} expected {expected}, got {actual}.");
    }
}

internal static class HistoryProofs
{
    private static void VerifyDependencyLimit()
    {
        var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
        try
        {
            Write(model, "A");
            var range = Read(model, default, null, null, 1, 256, PageOutputBudget, default).Range!;
            foreach (var (count, expected) in TerminalContractCases.ReadPairs("history-dependencies.txt"))
            {
                if (expected is not (0 or 1)) throw new InvalidDataException("Expected zero or one for dependency admission.");
                var ranges = Enumerable.Repeat(range, count).ToArray();
                using var verification = new NativeTerminalCore.HistoryVerification(ranges, default);
                TerminalContractCases.Check(count, expected, verification.Ranges is null ? 0 : 1, "Dependency admission");
                Equal(Validate(model, ranges, default), expected == 1 ? null : "resource_limit");
            }
        }
        finally { model.ReleaseNativeState(); }
    }

    internal static void Run()
    {
        VerifyDependencyLimit();
        VerifyHistoryCacheBudget();
        VerifyPreparedCancellation();
        VerifyJoinedHistoryLifetime();
        VerifyErasedFormatPositions();
        VerifyTabOnlyContextAndRetirement();
        VerifyErasedWrapBoundary();
        VerifyErasedCursorPadding();
        VerifyPartialErase();
        VerifyRestoredGap();
        VerifyEditInsideGap();
        VerifyFormatGaps();
        VerifyEraseBeforeScroll();
        VerifyWriteBetweenResizes();
        VerifyTabAcrossReflow();
        VerifyInteriorSpacesAfterErase();
        VerifySharedCaptureEndpoint();
        VerifySharedCompletionEndpoints();
        VerifySharedPublicationEndpoints();
        var model = new TerminalOutput(columns: 8, retainedRowLimit: 100, screenRows: 3);
        Write(model, "abbcdefg");
        var prefix = Read(model, default, null, null, 3, 256, PageOutputBudget, default).Range!;
        Write(model, "hijkl");
        Equal(Validate(model, [prefix], default), null);
        model.Resize(6, 3);
        Warm(model);
        Equal(Validate(model, [prefix], default), null);
        Write(model, "\u001b[1;1HA\u001b[1;1Ha");
        Equal(Validate(model, [prefix], default), "range_changed");
        for (int row = 0; row < 100; row++) Write(model, "\r\nline");
        Equal(Validate(model, [prefix], default), "range_evicted");

        const int bigLimit = 100_000;
        var deep = new TerminalOutput(columns: 12, retainedRowLimit: bigLimit, screenRows: 3);
        Write(deep, "needle\r\n");
        for (int row = 1; row < bigLimit; row++) Write(deep, "filler\r\n");
        Warm(deep);
        if (deep.PrepareHistory() != bigLimit)
            throw new InvalidOperationException("The fixture did not fill the retention boundary.");
        var result = Search(deep, "absent");
        if (result.Matches.Length != 0 || result.Scanned is null || result.Next is null)
            throw new InvalidOperationException("An empty search page did not disclose validated progress.");
        Equal(Validate(deep, result.Dependencies, default), null);
        var wrapped = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 4);
        Write(wrapped, "abCDabcd\r\nEF");
        var matches = Search(wrapped, "da");
        if (matches.Matches is not [{ Text: "Da" }])
            throw new InvalidOperationException("A literal match spanning a soft wrap was lost.");
        if (Search(wrapped, "de").Matches.Length != 0)
            throw new InvalidOperationException("Literal search crossed a hard line boundary.");
        VerifyRecordingAcrossEditsAndRetirement();
        VerifySearchContinuation();
        VerifyFixedSearchContext();

        var sized = new TerminalOutput(columns: 1024, retainedRowLimit: 1000, screenRows: 3);
        for (int row = 0; row < 200; row++) Write(sized, new string('あ', 500) + "\r\n");
        Warm(sized);
        HistoryPage first = Read(sized, default, null, null, 200, 256 * 1024, PageOutputBudget, default);
        if (first.Range is null || first.Next is null)
            throw new InvalidOperationException("Escaped output did not require a continuation.");
        var fragments = first.Fragments.ToList();
        Point? next = first.Next;
        for (int pages = 0; next is not null && pages < 20; pages++)
        {
            var continued = Read(sized, default, first.Range, next, 200, 256 * 1024, PageOutputBudget, default);
            if (continued.Next == next || continued.Fragments.Length == 0)
                throw new InvalidOperationException("A size-limited page did not advance.");
            fragments.AddRange(continued.Fragments);
            next = continued.Next;
        }
        if (next is not null || fragments.Any(fragment => fragment.text.Any(character => character != 'あ')) ||
            fragments.Where(fragment => fragment.text.Length != 0).GroupBy(fragment => fragment.logical_line_id)
                .Any(line => line.Count() > 1 && line.Zip(line.Skip(1)).Any(pair =>
                    pair.First.content_offset + pair.First.text.Length != pair.Second.content_offset)))
            throw new InvalidOperationException("Size-limited continuation corrupted or skipped retained text.");

        var cluster = new TerminalOutput(columns: 8);
        Write(cluster, "あ");
        try
        {
            _ = Read(cluster, default, null, null, 1, 2, PageOutputBudget, default);
            throw new InvalidOperationException("A complete cluster exceeded the explicit text limit.");
        }
        catch (HistoryException error) when (error.Message == "resource_limit") { }
        Write(cluster, "b");
        ulong beforeTail = NativeTerminalCore.HistoryEndpointLookups;
        var tail = Read(cluster, default, null, null, 1, 1, PageOutputBudget, default);
        ulong tailLookups = NativeTerminalCore.HistoryEndpointLookups - beforeTail;
        if (tailLookups != 4)
            throw new InvalidOperationException($"Expected 4 lookups for the tail and preceding character, got {tailLookups}.");
        if (tail.Fragments is not [{ text: "b" }] || tail.Earlier is not { } earlier)
            throw new InvalidOperationException("The backward checkpoint lost the preceding stored character.");
        try
        {
            _ = Read(cluster, default, earlier, null, 1, 1, PageOutputBudget, default);
            throw new InvalidOperationException("A backward read silently consumed a character above the byte limit.");
        }
        catch (HistoryException error) when (error.Message == "resource_limit") { }
        if (Read(cluster, default, earlier, null, 1, 3, PageOutputBudget, default).Fragments is not [{ text: "あ" }])
            throw new InvalidOperationException("Retrying the backward read did not return the remaining character.");
        VerifyMaximumSpan();
        Write(deep, "A\rB\r\u001b[K");
        // The requested range ends at the empty last row, so suffix-only appends
        // preserve its zero-width endpoint even when later overwritten.
        Equal(Validate(deep, result.Dependencies, default), null);
    }

    private static void VerifyRecordingAcrossEditsAndRetirement()
    {
        var terminalOnly = Capture(false);
        var combined = Capture(true);
        if (!terminalOnly.Rows.SequenceEqual(combined.Rows) || !terminalOnly.Log.SequenceEqual(combined.Log))
            throw new InvalidOperationException("Selecting Text changed retained rows or Terminal output.");

        static (string[] Rows, byte[] Log) Capture(bool recordText)
        {
            var model = new TerminalOutput(8, 100, 4);
            var terminal = new List<byte>();
            var text = new List<byte>();
            void Begin(int id) => model.BeginPart(id, null,
                new() { Text = recordText ? text.AddRange : null, Terminal = terminal.AddRange },
                _ => throw new InvalidOperationException("Recording was refused."));
            try
            {
                Begin(1);
                for (int i = 0; i < 101; i++)
                    model.Receive(TerminalReceiveSource.Data, "old\r\n"u8);
                model.Receive(TerminalReceiveSource.Data, "AB\bCmark\r\n"u8);
                model.EndPart(1, 2, abort: false);
                model.Receive(TerminalReceiveSource.Data, "remove\u001b[M"u8);
                Begin(3);
                model.Resize(4, 4);
                model.Receive(TerminalReceiveSource.Data, "Z"u8);
                model.EndPart(3, 4, abort: false);
                Warm(model);
                var page = Search(model, "Cmar");
                if (page.Matches is not [{ Text: "Cmar" }] || Search(model, "remove").Matches.Length != 0)
                    throw new InvalidOperationException("History search lost the surviving edit or returned a deleted row.");
                Equal(Validate(model, page.Dependencies, default), null);
                string prefix = string.Concat(Enumerable.Repeat("old\r\n", 101));
                if (System.Text.Encoding.Unicode.GetString(text.ToArray()) != (recordText ? prefix + "AB!![[BS]]!!Cmark\r\nZ" : "") ||
                    System.Text.Encoding.Unicode.GetString(terminal.ToArray()) != prefix + "ACmark\r\nZ")
                    throw new InvalidOperationException("An edit or retirement changed a recording.");
                return (model.GetRows().ToArray(), terminal.ToArray());
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyTabAcrossReflow()
    {
        var model = new TerminalOutput(columns: 3, retainedRowLimit: 100, screenRows: 5);
        try
        {
            Write(model, "界界界界界界界\u001b[4;3H  Z\u001b[2;2H\u001b[3@\u001b[3;3H\u001b[L");
            model.Resize(4, 5);
            Write(model, "\u001b[2;2H界\u001b[1;3H\t");
            CheckHistoryAcrossWidths(model, "界界界  界\n\n界界 ", [2, 9, 4], "界界界");
        }
        finally { model.ReleaseNativeState(); }
    }

    private static void VerifyWriteBetweenResizes()
    {
        foreach (var glyph in new[] { "X", "界" })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
            try
            {
                Write(model, "ABCDEFGHI\u001b[1;2H\u001b[J");
                model.Resize(5, 5);
                Write(model, "\u001b[2;4H" + glyph);
                CheckHistoryAcrossWidths(model, "A       " + glyph, [4, 8, 3, 5]);
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyFormatGaps()
    {
        foreach (var (body, position, mark, spaces) in new[]
        {
            ("ABCDE", "2;1", "\ufeff", 3),
            ("ABCDEFGHI", "3;2", "\ufeff", 8),
            ("ABCDEFGHI", "3;2", "\ufeff\t", 8),
            ("ABCDEFGHI", "3;2", "\t\ufeff", 10)
        })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
            try
            {
                Write(model, $"{body}\u001b[1;2H\u001b[J\u001b[{position}H{mark}");
                CheckHistoryAcrossWidths(model, "A" + new string(' ', spaces) + "\ufeff", [3, 5, 7, 8, 4]);
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyEditInsideGap()
    {
        foreach (string suffix in new[] { "BCDE\u001b[1;2H\u001b[K", "   E" })
        foreach (int column in new[] { 2, 3, 4 })
        foreach (string erase in new[] { "\u001b[X", "\u001b[K" })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
            try
            {
                HistoryPage Page(TerminalHistory.Span? range = null, int rows = 5) =>
                    Read(model, default, range, null, rows, 256, PageOutputBudget, default);

                Write(model, "A");
                var prefix = Page().Range!;
                Write(model, suffix + $"\u001b[1;{column}H");
                var earlier = Page(rows: 1).Earlier!;
                var whole = Page().Range!;
                var hit = Search(model, "A");
                var ranges = new[] { earlier, whole, hit.Covered!, hit.Matches.Single().Context };
                Equal(Join(Page(earlier)), "A   ");
                Equal(Validate(model, ranges, default), null);

                Write(model, $"X\u001b[1;{column}H{erase}");
                var fresh = Page();
                Equal(Join(fresh), "A   E");
                Equal(Validate(model, [prefix, fresh.Range!, Page(rows: 1).Earlier!], default), null);
                foreach (var old in ranges)
                {
                    Equal(Validate(model, [old], default), "range_changed");
                    try
                    {
                        Page(old);
                        throw new InvalidOperationException("An edit inside a restored gap was lost.");
                    }
                    catch (HistoryException error) when (error.Message == "range_changed") { }
                }
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyRestoredGap()
    {
        foreach (string suffix in new[] { "CDE\u001b[1;3H\u001b[K", "CDE\u001b[1;3H\u001b[2X", "  E" })
        foreach (bool scroll in new[] { false, true })
        foreach (bool observe in new[] { false, true })
        foreach (bool widen in new[] { false, true })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 2);
            try
            {
                Write(model, "AB");
                var prefix = Read(model, default, null, null, 1, 256, PageOutputBudget, default).Range!;
                Write(model, suffix + (scroll ? "\u001b[S" : ""));
                var earlier = Read(model, default, null, null, 1, 256, PageOutputBudget, default).Earlier!;
                if (scroll)
                    earlier = Read(model, default, earlier, null, 1, 256, PageOutputBudget, default).Earlier!;
                Equal(Join(Read(model, default, earlier, null, 1, 256, PageOutputBudget, default)), "AB  ");
                string? expected = suffix == "  E" ? null : "range_changed";
                Write(model, (scroll ? "\u001b[H" : "\u001b[2;1H") + "\u001b[K");
                if (observe) Equal(Validate(model, [earlier], default), expected);
                if (widen) model.Resize(8, 2);
                Write(model, widen ? "\u001b[1;5HE" : "E");
                var fresh = Read(model, default, null, null, 3, 256, PageOutputBudget, default);
                Equal(Join(fresh), scroll ? "AB  E\n" : "AB  E");
                Equal(Validate(model, [prefix], default), null);
                Equal(Validate(model, [earlier], default), expected);
                try
                {
                    var restored = Read(model, default, earlier, null, 1, 256, PageOutputBudget, default);
                    Equal(Join(restored), "AB  ");
                    Equal(expected, null);
                }
                catch (HistoryException error) when (error.Message == "range_changed" && expected != null) { }
                model.Resize(widen ? 4 : 8, 2);
                Equal(Validate(model, fresh.Dependencies, default), null);
                Equal(Validate(model, [earlier], default), expected);
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyEraseBeforeScroll()
    {
        foreach (bool readBeforeScroll in new[] { false, true })
        foreach (var (input, expected) in new[]
        {
            ("ABCDE\u001b[1;3H\u001b[K", "AB"),
            ("ABCDE\u001b[1;3H\u001b[2X", "AB"),
            ("AB  E", "AB  ")
        })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 2);
            try
            {
                Write(model, input + "\u001b[2;1H\u001b[K");
                if (readBeforeScroll)
                    Equal(Join(Read(model, default, null, null, 20, 256, PageOutputBudget, default)), expected);
                Write(model, "\r\nZ");
                CheckHistoryAcrossWidths(model, expected + "\nZ", [8, 4, 3, 5]);
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyInteriorSpacesAfterErase()
    {
        foreach (var (input, expected) in new[]
        {
            ("ABCDEFGHI\u001b[1;3H\u001b[K\u001b[2;1H\u001b[K\u001b[3;1H\u001b[L", "AB\n\nI\n"),
            ("ABCDE\u001b[1;3H\u001b[J\u001b[2;4H界", "AB     界"),
            ("ABCDEFGHIJKLM\u001b[1;2H\u001b[J\u001b[2;1H\t\u001b[4;1HQ", "A           Q"),
            ("A界界Z界\u001b[1;2H\u001b[J\u001b[2;1H\t", "A"),
            ("ABC界\t界Z\u001b[2;3H\u001b[@", "ABC界  界Z"),
            ("ABC界  X\u001b[3;2H\u001b[1J\u001b[3;1H\u001b[31m\u001b[J", "")
        })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
            try
            {
                Write(model, input);
                CheckHistoryAcrossWidths(model, expected, [8, 4, 3, 5, 2, 4]);
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyPartialErase()
    {
        foreach (var (input, expected) in new[]
        {
            ("ABCDEFGHI\u001b[1;2H\u001b[J", "A"),
            ("AB界界界界\u001b[1;2H\u001b[J", "A"),
            ("A  BCDEFG\u001b[1;4H\u001b[J", "A  "),
            ("界 BCDEFG\u001b[1;4H\u001b[J", "界 "),
            ("ABCDEFGHI\u001b[2;2H\u001b[J", "ABCDE"),
            ("ABCDEFGHI\u001b[H\u001b[JZ", "Z"),
            ("ABC界界X\u001b[2;1H\u001b[JZ", "ABCZ")
        })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
            try
            {
                Write(model, input + "\u001b[3;1H\u001b[s\u001b[4;1HQ");
                model.Resize(8, 5);
                CheckHistoryAcrossWidths(model, expected + "\nQ", [4, 3, 6, 4]);
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void CheckHistoryAcrossWidths(TerminalOutput model, string expected, int[] widths, string? query = null)
    {
        var first = Read(model, default, null, null, 20, 256, PageOutputBudget, default);
        Equal(Join(first), expected);
        var hits = Search(model, query ?? (expected.Length == 0 ? "A" : expected[..1]));
        if (hits.Matches.Length != (expected.Length == 0 ? 0 : 1))
            throw new InvalidOperationException("Unexpected match count before reflow.");
        CheckSpaces();
        foreach (int width in widths)
        {
            model.Resize(width, 5);
            Equal(Join(Read(model, default, null, null, 20, 256, PageOutputBudget, default)), expected);
            CheckSpaces();
            Equal(Validate(model, first.Dependencies, default), null);
            Equal(Validate(model, hits.Dependencies, default), null);
            Equal(Join(Read(model, default, first.Range, null, 20, 256, PageOutputBudget, default)), expected);
        }

        void CheckSpaces()
        {
            if (Search(model, " ", limit: 20).Matches.Length != expected.Count(c => c == ' '))
                throw new InvalidOperationException("History search changed the space count.");
        }
    }

    private static string Join(HistoryPage page) =>
        string.Concat(page.Fragments.Select(f => f.text + (f.line_end ? "\n" : "")));

    private static void VerifyHistoryCacheBudget()
    {
        long initial = WorkQuota.Used;
        var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
        try
        {
            using (WorkQuota.Reserve(60 * 1024 * 1024 - initial))
            {
                try
                {
                    model.PrepareHistory();
                    throw new InvalidOperationException("History built an endpoint cache without AI memory.");
                }
                catch (HistoryException error) when (error.Message == "resource_limit") { }
                Write(model, "data");
            }
            var page = Read(model, default, null, null, 20, 256, PageOutputBudget, default);
            if (page.Fragments is not [{ text: "data" }])
                throw new InvalidOperationException("AI memory pressure disrupted terminal input.");
            long held = WorkQuota.Used;
            if (held <= initial) throw new InvalidOperationException("The endpoint cache has no AI reservation.");
            Equal(Validate(model, page.Dependencies, default), null);
            if (WorkQuota.Used != held) throw new InvalidOperationException("Repeated verification changed the cache charge.");
            model.Resize(8, 5);
            long placements = WorkQuota.Used;
            if (placements <= initial || placements >= held)
                throw new InvalidOperationException("Reflow must retain only the placement reservation.");
            using (WorkQuota.Reserve(60 * 1024 * 1024 - placements))
            {
                try
                {
                    model.PrepareHistory();
                    throw new InvalidOperationException("Rebuilding bypassed the AI cache quota.");
                }
                catch (HistoryException error) when (error.Message == "resource_limit") { }
            }
            if (WorkQuota.Used != placements)
                throw new InvalidOperationException("Failed index preparation lost the placement reservation.");
            model.PrepareHistory();
            if (WorkQuota.Used != held) throw new InvalidOperationException("Rebuilding lost the cache charge.");
            Write(model, "\u001b[3J");
            if (WorkQuota.Used != placements) throw new InvalidOperationException("Clear lost the placement reservation.");
            model.PrepareHistory();
        }
        finally { model.ReleaseNativeState(); }
        if (WorkQuota.Used != initial) throw new InvalidOperationException("Closing the terminal retained the cache charge.");
    }

    private static string ReadBackward(TerminalOutput model, int rows, int bytes)
    {
        TerminalHistory.Span? earlier = null;
        var parts = new Stack<string>();
        do
        {
            var page = Read(model, default, earlier, null, rows, bytes, PageOutputBudget, default);
            parts.Push(Join(page));
            if (page.Earlier is not null && parts.Count >= 6)
                throw new InvalidOperationException("Backward history read did not finish within the fixture.");
            earlier = page.Earlier;
        }
        while (earlier is not null);
        return string.Concat(parts);
    }

    private static void VerifyErasedCursorPadding()
    {
        foreach (var (text, expected) in new[] {
            ("ABC界界X", "ABC\nQ"), ("ABC界abcde", "ABC\nQ"),
            ("ABC界界界", "ABC\nQ"), ("ABCDEFGHI", "ABCD\nQ")
        })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
            try
            {
                Write(model, text + "\u001b[2;1H\u001b[J\u001b[s\u001b[4;1HQ");
                Equal(Join(Read(model, default, null, null, 20, 256, PageOutputBudget, default)), expected);
                model.Resize(8, 5);
                var wide = Read(model, default, null, null, 20, 256, PageOutputBudget, default);
                var hit = Search(model, "ABC");
                if (hit.Matches.Length != 1) throw new InvalidOperationException("Missing original text.");
                model.Resize(4, 5);
                var restored = Read(model, default, null, null, 20, 256, PageOutputBudget, default);
                Equal(Join(wide), expected);
                Equal(Join(restored), expected);
                Equal(ReadBackward(model, 1, 1), expected);
                if (Search(model, " ").Matches.Length != 0)
                    throw new InvalidOperationException("Cursor padding became searchable.");
                Equal(Validate(model, wide.Dependencies, default), null);
                Equal(Validate(model, hit.Dependencies, default), null);
                Equal(Join(Read(model, default, wide.Range, null, 20, 256, PageOutputBudget, default)), expected);
            }
            finally { model.ReleaseNativeState(); }
        }

    }

    private static void VerifyErasedWrapBoundary()
    {
        foreach (int rows in new[] { 1, 2, 3 })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
            try
            {
                Write(model, "ABCDE\r\u001b[K\u001b[s\r\nZ\r\nY");
                model.Resize(8, 5);
                var page = Read(model, default, null, null, 2, 256, PageOutputBudget, default);
                var prefix = page.Earlier ?? throw new InvalidOperationException("Missing earlier line.");
                model.Resize(4, 5);
                Warm(model);
                Equal(Validate(model, page.Dependencies, default), null);
                var earlier = Read(model, default, prefix, null, 1, 256, PageOutputBudget, default);
                if (earlier.Fragments is not [{ text: "ABCD", line_end: true }])
                    throw new InvalidOperationException("Resizing detached the line break from the saved range.");

                var text = ReadBackward(model, rows, 256);
                Equal(text, "ABCD\nZ\nY");
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifySharedCaptureEndpoint()
    {
        var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
        try
        {
            var empty = Search(model, "A").Start;
            Write(model, "\u001b[LA");
            Warm(model);
            // The inserted line is context before the original empty checkpoint.
            // Its prefix ends at the same point as the fixed search interval.
            long started = Stopwatch.GetTimestamp();
            ulong before = NativeTerminalCore.HistoryEndpointLookups;
            using var window = model.CaptureHistorySearch(empty, "A", 2, started, default);
            ulong lookups = NativeTerminalCore.HistoryEndpointLookups - before;
            if (lookups != 3)
                throw new InvalidOperationException($"Expected 3 lookups for an empty checkpoint with context, got {lookups}.");
            window.Scan("A", false, 4, started, PageOutputBudget, default);
            var page = model.CompleteHistorySearch(default, window, "A", false, 4, 2, started, default);
            if (page.Matches.Length != 0 || page.Next is not null)
                throw new InvalidOperationException("Search extended an empty checkpoint into its context.");
        }
        finally { model.ReleaseNativeState(); }
    }

    private static void VerifySharedCompletionEndpoints()
    {
        var lines = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
        var boundary = new TerminalOutput(columns: 4, retainedRowLimit: 2000, screenRows: 3);
        try
        {
            Write(lines, "A\r\nA\r\nA\r\nA");
            var (first, _) = CompleteTwice(lines, null, 2, 1);
            var checkpoint = first.Next ?? throw new InvalidOperationException("The first two matches lost their checkpoint.");
            var (second, atStart) = CompleteTwice(lines, checkpoint, 2, 1);
            if (second.Matches is not [{ Text: "A" }, { Text: "A", Context: var last }] ||
                last.Start != checkpoint.Position || second.Next is not null)
                throw new InvalidOperationException("The last context did not start at the third line.");

            Write(boundary, string.Concat(Enumerable.Repeat("Z\r\n", 1023)) + "A\r\nZ");
            Warm(boundary);
            var (page, atEnd) = CompleteTwice(boundary, null, 100, 0);
            if (page.Matches is not [{ Text: "A", Context: var context }] || !context.EndBoundary ||
                page.Covered is not { EndBoundary: true } covered || context.End != covered.End ||
                page.Next is null || page.Scanned?.End != page.Next.Position)
                throw new InvalidOperationException("The last captured row lost its hard ending or continuation.");
            if (atStart != 4 || atEnd != 6)
                throw new InvalidOperationException($"Expected 4 checkpoint and 6 coverage lookups, got {atStart} and {atEnd}.");
        }
        finally
        {
            lines.ReleaseNativeState();
            boundary.ReleaseNativeState();
        }

        static (SearchPage, ulong) CompleteTwice(TerminalOutput model, SearchCursor? cursor, int limit, int context)
        {
            long started = Stopwatch.GetTimestamp();
            using var window = model.CaptureHistorySearch(cursor, "A", context, started, default);
            window.Scan("A", true, limit, started, PageOutputBudget, default);
            var (page, lookups) = Complete();
            Equal(Validate(model, page.Dependencies, default), null);
            var (again, repeated) = Complete();
            if (repeated != lookups || !page.Dependencies.SequenceEqual(again.Dependencies))
                throw new InvalidOperationException("A second completion did not resolve the same dependencies afresh.");
            return (page, lookups);

            (SearchPage, ulong) Complete()
            {
                ulong before = NativeTerminalCore.HistoryEndpointLookups;
                var page = model.CompleteHistorySearch(default, window, "A", true, limit, context, started, default);
                return (page, NativeTerminalCore.HistoryEndpointLookups - before);
            }
        }
    }

    private static void VerifySharedPublicationEndpoints()
    {
        var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 3);
        try
        {
            Write(model, "A\r\nA\r\nA");
            long started = Stopwatch.GetTimestamp();
            using var window = model.CaptureHistorySearch(null, "A", 0, started, default);
            window.Scan("A", true, 1, started, PageOutputBudget, default);
            var page = model.CompleteHistorySearch(default, window, "A", true, 1, 0, started, default);
            if (page.Matches is not [{ Context: var context }] || !context.EndBoundary ||
                page.Covered is not { } covered || page.Scanned is not { } scanned || page.Next is not { } next ||
                context.Start != covered.Start || context.Start != scanned.Start ||
                next.Position != scanned.End || next.End != covered.End)
                throw new InvalidOperationException("The three-line search lost a publication dependency.");

            var dependencies = page.Dependencies;
            for (int attempt = 0; attempt < 2; attempt++)
            {
                // Two starts and three ends. The second line starts at the scanned end.
                ulong before = NativeTerminalCore.HistoryEndpointLookups;
                Equal(Validate(model, dependencies, default), null);
                ulong lookups = NativeTerminalCore.HistoryEndpointLookups - before;
                if (lookups != 5)
                    throw new InvalidOperationException($"Expected five history endpoint lookups, got {lookups}.");
            }
            Equal(Validate(model, [covered, covered with { EndBoundary = true }], default), "range_changed");
            Equal(Validate(model, [context, context with { Proof = covered.Proof }], default), "range_changed");

            var first = Read(model, default, covered, null, 1, 16, PageOutputBudget, default);
            ulong initial = NativeTerminalCore.HistoryEndpointLookups;
            var second = Read(model, default, covered, first.Next, 1, 16, PageOutputBudget, default);
            if (NativeTerminalCore.HistoryEndpointLookups - initial != 3 ||
                second.Fragments is not [{ logical_line_id: var line }] || line != next.Position.Line)
                throw new InvalidOperationException("A distinct history continuation needs one additional lookup.");
        }
        finally { model.ReleaseNativeState(); }
    }

    private static void VerifyMaximumSpan()
    {
        var model = new TerminalOutput(columns: 8, retainedRowLimit: 100, screenRows: 3);
        try
        {
            string retained = "👩" + new string('\u0301', 254) + "\u200D";
            Write(model, retained + "💻😀");
            Warm(model);
            int capacity = System.Text.Encoding.UTF8.GetByteCount(retained);
            var entire = Read(model, default, null, null, 1, capacity + 4, PageOutputBudget, default).Range ??
                throw new InvalidOperationException("The fixture did not capture both stored spans.");
            try
            {
                _ = Read(model, default, entire, entire.Start, 1, capacity - 1, PageOutputBudget, default);
                throw new InvalidOperationException("A maximum stored span was cut at the history byte limit.");
            }
            catch (HistoryException error) when (error.Message == "resource_limit") { }
            var first = Read(model, default, entire, entire.Start, 1, capacity, PageOutputBudget, default);
            if (first.Fragments is not [{ text: var text }] || text != retained || first.Range is null || first.Next is null)
                throw new InvalidOperationException("History did not return the exact first stored span and a continuation.");
            Write(model, "\u001b[?1049halternate");
            Warm(model);
            var next = Read(model, default, first.Range, first.Next, 1, capacity, PageOutputBudget, default);
            if (next.Fragments is not [{ text: "😀" }])
                throw new InvalidOperationException("Parked normal history lost the next span while alternate output was active.");
            Write(model, "\u001b[?1049l");
            model.Resize(4, 3);
            Warm(model);
            Equal(Validate(model, [first.Range], default), null);
            for (int row = 0; row < 120; row++) Write(model, "\r\nline");
            Warm(model);
            Equal(Validate(model, [first.Range], default), "range_evicted");
            if (first.Fragments[0].text != retained)
                throw new InvalidOperationException("Retiring history mutated an already owned page.");
        }
        finally { model.ReleaseNativeState(); }
    }

    private static void Write(TerminalOutput model, string text) =>
        model.Receive(TerminalReceiveSource.Data, System.Text.Encoding.UTF8.GetBytes(text));

    private static SearchPage Search(TerminalOutput model, string query, SearchCursor? cursor = null, int limit = 4, int context = 2)
    {
        long started = Stopwatch.GetTimestamp();
        using var window = model.CaptureHistorySearch(cursor, query, context, started, default);
        window.Scan(query, false, limit, started, PageOutputBudget, default);
        return model.CompleteHistorySearch(default, window, query, false, limit, context, started, default);
    }

    private static void VerifyPreparedCancellation()
    {
        var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
        try
        {
            Write(model, "A");
            var range = Read(model, default, null, null, 1, 256, PageOutputBudget, default).Range!;
            using var cancellation = new CancellationTokenSource();
            using var prepared = new NativeTerminalCore.HistoryVerification([range], cancellation.Token);
            Equal(PrepareValidation(model, prepared), null);
            cancellation.Cancel();
            try
            {
                ValidatePrepared(model, prepared);
                throw new InvalidOperationException("Publication ignored cancellation after preparation.");
            }
            catch (OperationCanceledException error) when (error.CancellationToken == cancellation.Token) { }
        }
        finally { model.ReleaseNativeState(); }
    }

    private static void VerifyErasedFormatPositions()
    {
        const string mark = "\uFEFF";
        foreach (int width in new[] { 2, 3, 8 })
        {
            var model = new TerminalOutput(4, 100, 5);
            try
            {
                Write(model, "ABCDE\r\u001b[1J" + new string('\uFEFF', 4));
                var firstPair = Read(model, default, null, null, 1, 6, PageOutputBudget, default).Earlier!;
                var cursor = Search(model, mark, limit: 1, context: 0).Next!;
                model.Resize(width, 5);
                Equal(Validate(model, [firstPair], default), null);
                Equal(Join(Read(model, default, firstPair, null, 5, 256, PageOutputBudget, default)), mark + mark);
                var second = Search(model, mark, cursor, limit: 1, context: 0).Matches.Single();
                if (second.Position.Offset != 5) throw new InvalidOperationException("Search skipped a format mark.");
                if (width != 2) continue;
                Write(model, "\u001b[H界界");
                Equal(Validate(model, [firstPair], default), "range_changed");
                try
                {
                    Read(model, default, firstPair, null, 5, 256, PageOutputBudget, default);
                    throw new InvalidOperationException("A different pair of format marks replaced the original.");
                }
                catch (HistoryException error) when (error.Message == "range_changed") { }
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyTabOnlyContextAndRetirement()
    {
        foreach (int columns in new[] { 8, 200 })
        {
            var model = new TerminalOutput(columns, 100, 5);
            try
            {
                Write(model, "\u001b[3g\t\r\nX");
                var line = Read(model, default, null, null, 1, 256, PageOutputBudget, default).Earlier!;
                model.Resize(columns == 8 ? 4 : 2, 5);
                Equal(Validate(model, [line], default), null);
                Equal(Join(Read(model, default, line, null, 100, 256, PageOutputBudget, default)), "\n");
                var match = Search(model, "X", context: 2).Matches.Single();
                Equal(Join(Read(model, default, match.Context, null, 100, 256, PageOutputBudget, default)), "\nX");
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifyJoinedHistoryLifetime()
    {
        const string joinAndSplit = "\u001b[3;4HJK\u001b[3;1H\r\nK";
        foreach (bool distinct in new[] { false, true })
        {
            var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 5);
            try
            {
                Write(model, "ABCD\r\nE\r\nGHIJ\r\nK");
                var old = Search(model, "E", context: 0).Matches.Single().Context;
                Write(model, "\u001b[1;4HDE");
                var cycle = distinct ? "\u001b[4;1H\u001b[LK" + joinAndSplit : joinAndSplit;
                Write(model, string.Concat(Enumerable.Repeat(cycle, 513)));
                Equal(Validate(model, [old], default), "range_changed");
                model.Resize(8, 5);
                var expected = distinct ? "cursor_expired" : "range_changed";
                Equal(Validate(model, [old], default), expected);
                try
                {
                    Read(model, default, old, null, 5, 256, PageOutputBudget, default);
                    throw new InvalidOperationException("The joined context was accepted.");
                }
                catch (HistoryException error) when (error.Message == expected) { }
                var fresh = Search(model, "E", context: 0).Matches.Single().Context;
                Equal(Validate(model, [fresh], default), null);
            }
            finally { model.ReleaseNativeState(); }
        }
    }

    private static void VerifySearchContinuation()
    {
        var model = new TerminalOutput(columns: 4, retainedRowLimit: 5000, screenRows: 3);
        try
        {
            Write(model, new string('a', 4095) + "ΣY" + new string('b', 12));
            Warm(model);
            SearchPage page = Search(model, "σy");
            var found = page.Matches.ToList();
            if (page.Next is null || page.Scanned is null)
                throw new InvalidOperationException("Search did not retain a checkpoint after the first bounded window.");
            Write(model, "ΣY");
            for (int attempts = 0; page.Next is { } cursor && attempts < 64; attempts++)
            {
                page = Search(model, "σy", cursor);
                found.AddRange(page.Matches);
            }
            if (page.Next is not null || found is not [{ Text: "ΣY", Position.Offset: 4095 }])
                throw new InvalidOperationException("Search lost a cross-window match, duplicated it, or extended its fixed end.");
        }
        finally { model.ReleaseNativeState(); }
    }

    private static void VerifyFixedSearchContext()
    {
        var model = new TerminalOutput(columns: 4, retainedRowLimit: 100, screenRows: 1);
        try
        {
            Write(model, "Q");
            var started = Stopwatch.GetTimestamp();
            using var window = model.CaptureHistorySearch(null, "Q", 0, started, default);
            window.Scan("Q", true, 1, started, PageOutputBudget, default);
            Write(model, "NEW");
            var page = model.CompleteHistorySearch(default, window, "Q", true, 1, 0, started, default);
            var context = page.Matches.Single().Context;
            if (Read(model, default, context, null, 1, 10, PageOutputBudget, default).Fragments is not [{ text: "Q" }])
                throw new InvalidOperationException("Search context disclosed output appended after capture.");
            Write(model, "\rX");
            Warm(model);
            Equal(Validate(model, page.Dependencies, default), "range_changed");
        }
        finally { model.ReleaseNativeState(); }

        foreach (bool breakBeforeCapture in new[] { false, true })
        {
            var terminal = new TerminalOutput(columns: 8, retainedRowLimit: 100, screenRows: 1);
            try
            {
                Write(terminal, breakBeforeCapture ? "Q\r\n" : "Q");
                long started = Stopwatch.GetTimestamp();
                using var search = terminal.CaptureHistorySearch(null, "Q", 0, started, default);
                search.Scan("Q", true, 4, started, PageOutputBudget, default);
                if (!breakBeforeCapture) Write(terminal, "\r\nNEW");
                Span scanned = terminal.CompleteHistorySearch(default, search, "Q", true, 4, 0, started, default).Scanned!;
                var row = Read(terminal, default, scanned, null, 4, 16, PageOutputBudget, default).Fragments[0];
                if (row.text != "Q" || row.line_end != breakBeforeCapture)
                    throw new InvalidOperationException("The scanned range did not preserve the original hard ending.");
            }
            finally { terminal.ReleaseNativeState(); }
        }
    }

    private static void Warm(TerminalOutput model)
    {
        for (int attempt = 0; ; attempt++)
        {
            try { _ = model.PrepareHistory(); return; }
            catch (HistoryException error) when (error.Message == "busy" && attempt < 100) { }
        }
    }

    private static void Equal(string? actual, string? expected)
    {
        if (actual != expected)
            throw new InvalidOperationException($"Expected {expected ?? "valid"}, received {actual ?? "valid"}.");
    }
}
