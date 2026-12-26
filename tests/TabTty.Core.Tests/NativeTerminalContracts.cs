using System.Diagnostics;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json.Nodes;
using TabTty.Core;

internal static class NativeTerminalContracts
{
    internal static void Run()
    {
        CheckBundle();
        TransmitCapacityIsNotAnUnsupportedOperation();
        VerifyRecordingChunkContract();
        RejectInvalidRecordingBodies();
        RejectedOperationPublishesNothingAndOwnedSnapshotSurvives();
        RefusedCreationDoesNotStartAManagedTerminal();
        RefusedSnapshotKeepsTheNativeTerminal();
        EmptySnapshotAfterAlternateClipHasNoRowCost();
        // At 300 lines, reclaiming the snapshot alone is insufficient without its row data.
        ReleasedSnapshotMakesRoomForTheAlternateScreen(300);
        ReleasedSnapshotMakesRoomForTheAlternateScreen(301);
        ReleasedSnapshotMakesRoomForTheAlternateScreen(2_000);
        LiveSnapshotSharesUnchangedRows();
        AlternateSnapshotAllocationIsIndependentOfCachedHistory();
        DisplayResizeHoldsOnlyItsOwnPeakUntilConsumed();
        ReflowOriginsPublishOnlyForCommittedResizes();
        ParkedOriginsWaitForNormalReflow();
        SuccessiveWrapEditsMoveTheSameSelectedCell();
        ReflowKeepsReceiveOrderAndEchoSeparate();
        RecordingTextPreservesDisplayRepliesAndTerminal();
        RecordingDeliversRawTextAndTerminalInOrder();
        RepeatedRecordingEndsLeaveTerminalModesIntact();
        HeightOnlyResizeKeepsRetainedRowIdentities();
        HeightResizeAdmitsDeferredRecordingOutput();
        ReflowCoversTheWriterHandoff();
        LegacyNativeAdmissionDoesNotConsumeTheLiveDecoder();
        FragmentedReceiveSurvivesResizeAndEof();
        CommonShellControlsKeepTheNativePath();
        NormalScreenEditingPreservesSourceAndCursorState();
        HeldSnapshotsAndSearchAnchorsSurviveNativeMutation();
        PlainAsciiSnapshotsPreserveOwnedCellFacts();
        SnapshotPositionsPreserveZeroWidthText();
        DenseSnapshotPositionsSurviveEditingAndRelease();
        SingleGraphemeSnapshotsOwnTheirPositions();
        PastePreviewCarriesStateAcrossBoundedPages();
        ObserversSeeOnlyNewInput();
        LegacyEncodingsUseNativeModels();
    }

    private static void TransmitCapacityIsNotAnUnsupportedOperation()
    {
        const int limit = 1_048_576;
        string oversized = new('a', limit + 1);
        byte[] wire = Encoding.ASCII.GetBytes(oversized);
        long before = NativeTerminalCoreDiagnostics.UnsupportedErrors;

        static void CapacityError(Action call)
        {
            try { call(); }
            catch (InvalidDataException e) when (e.Message.Contains("capacity", StringComparison.Ordinal)) { return; }
            throw new InvalidOperationException("Expected a transmit capacity error.");
        }

        CapacityError(() => NativeTerminalCore.TransmitBoundaries(0, oversized, wire, false, [], []));
        CapacityError(() => NativeTerminalCore.TransmitClosure(0, "x", wire, false));
        CapacityError(() => NativeTerminalCore.InputText(oversized, wire, alt: true, utf8: true));
        CapacityError(() => NativeTerminalCore.ResolveInput(0, oversized, wire, false, false, 0));
        CapacityError(() => NativeTerminalCore.InputText("aa", [97], alt: true, utf8: true));
        byte[] reset = new byte[NativeTerminalCore.MaxTransmitClosureBytes];
        foreach (int capacity in new[] { 0, 1, 2, 3, reset.Length })
        {
            Array.Fill(reset, (byte)0xcc);
            int Close() => NativeTerminalCore.TransmitClosure(50220, "あ", "\x1b$B$\""u8, false,
                reset.AsSpan(0, capacity));
            if (capacity < 3)
            {
                CapacityError(() => Close());
                if (reset.AsSpan().ContainsAnyExcept((byte)0xcc))
                    throw new InvalidOperationException($"A partial JIS reset was written at capacity {capacity}.");
            }
            else if (Close() != 3 || !reset.AsSpan(0, 3).SequenceEqual("\x1b(B"u8) ||
                reset.AsSpan(3).ContainsAnyExcept((byte)0xcc))
                throw new InvalidOperationException($"Incorrect JIS reset at capacity {capacity}.");
        }
        if (NativeTerminalCore.TransmitClosure(50220, "あ", "\x1b$B$\"\x1b(B"u8, false, []) != 0 ||
            NativeTerminalCore.TransmitClosure(0, "x", "x"u8, false, []) != 0)
            throw new InvalidOperationException("A completed payload required more closure bytes.");
        foreach (uint page in new uint[] { 0, 932, 51932, 50220 })
        {
            try
            {
                _ = page == 0 ? NativeTerminalCore.CheckUtf8Input(oversized)
                    : NativeTerminalCore.CheckLegacyInput(page, oversized, false);
                throw new InvalidOperationException("Oversized text passed preflight.");
            }
            catch (ArgumentException e) when (e.ParamName == "text" && e is not EncoderFallbackException) { }
        }
        if (NativeTerminalCoreDiagnostics.UnsupportedErrors != before)
            throw new InvalidOperationException("Transmit limits changed unsupported-operation diagnostics.");
    }

    internal static void CheckBundle()
    {
        CheckTerminalImports();
        using var folder = new TemporaryDirectory();
        string host = Environment.ProcessPath!;
        bool useDotnet = Path.GetFileNameWithoutExtension(host).Equals("dotnet", StringComparison.OrdinalIgnoreCase);
        const string runner = "TabTty.Core.Tests";
        foreach (string file in new[] { runner + ".dll", runner + ".deps.json", runner + ".runtimeconfig.json",
            "TabTty.Core.dll", "terminal-build.json" })
            File.Copy(Path.Combine(AppContext.BaseDirectory, file), Path.Combine(folder.Path, file));
        if (!useDotnet)
        {
            string copy = Path.Combine(folder.Path, runner + ".exe");
            File.Copy(host, copy);
            host = copy;
        }

        Probe(TerminalEngineException.Unavailable);
        const string library = "tabtty_terminal.dll";
        string path = Path.Combine(folder.Path, library);
        File.Copy(Path.Combine(AppContext.BaseDirectory, library), path);
        Probe(null);

        // A PE overlay changes the file identity but leaves all exports callable.
        using (var stream = File.Open(path, FileMode.Append)) stream.WriteByte(42);
        string metadata = Path.Combine(folder.Path, "terminal-build.json");
        var manifest = JsonNode.Parse(File.ReadAllText(metadata))!;
        manifest["librarySha256"] = Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(path)));
        File.WriteAllText(metadata, manifest.ToJsonString());
        Probe(TerminalEngineException.AbiMismatch);

        void Probe(string? error)
        {
            var start = new ProcessStartInfo(host) { WorkingDirectory = folder.Path, UseShellExecute = false,
                RedirectStandardError = true, RedirectStandardOutput = true, CreateNoWindow = true };
            if (useDotnet) start.ArgumentList.Add(Path.Combine(folder.Path, runner + ".dll"));
            start.ArgumentList.Add("--native-bundle-probe");
            using var process = Process.Start(start)!;
            var stdout = process.StandardOutput.ReadToEndAsync();
            var stderr = process.StandardError.ReadToEndAsync();
            if (!process.WaitForExit(15_000))
            {
                process.Kill();
                process.WaitForExit();
                throw new InvalidOperationException("Terminal bundle check timed out.");
            }
            if (process.ExitCode != (error is null ? 0 : 1) || stderr.Result.Trim() != (error ?? "") ||
                stdout.Result.Trim() != (error is null ? "PASS NativeBundleProbe" : ""))
                throw new InvalidOperationException($"Expected {error ?? "success"} from terminal startup. Got {process.ExitCode}: {stderr.Result}{stdout.Result}");
        }
    }

    private static void CheckTerminalImports()
    {
        ReadOnlySpan<TerminalSnapshot.GlyphRun> runs = [new(1, 2), new(3, 4)];
        if (!MemoryMarshal.Cast<TerminalSnapshot.GlyphRun, ulong>(runs).SequenceEqual([1UL, 2UL, 3UL, 4UL]))
            throw new InvalidOperationException("Unexpected terminal clip run layout.");
        if (Marshal.SizeOf<NativeSftpRequest.Plan>() != 12 ||
            Marshal.OffsetOf<NativeSftpRequest.Plan>(nameof(NativeSftpRequest.Plan.ReadLimit)) != 0 ||
            Marshal.OffsetOf<NativeSftpRequest.Plan>(nameof(NativeSftpRequest.Plan.FileData)) != 4 ||
            Marshal.OffsetOf<NativeSftpRequest.Plan>(nameof(NativeSftpRequest.Plan.Mutation)) != 8)
            throw new InvalidOperationException("Unexpected native SFTP plan layout.");
        if (Marshal.SizeOf<NativeTerminalCore.ReceivePlan>() != 16 ||
            Marshal.OffsetOf<NativeTerminalCore.ReceivePlan>(nameof(NativeTerminalCore.ReceivePlan.DisplayBytes)) != 0 ||
            Marshal.OffsetOf<NativeTerminalCore.ReceivePlan>(nameof(NativeTerminalCore.ReceivePlan.RawInterval)) != 8)
            throw new InvalidOperationException("Unexpected terminal receive plan layout.");
        NativeDependencies.EnsureTerminalLoaded();
        using var process = Process.GetCurrentProcess();
        nint library = process.Modules.Cast<ProcessModule>().Single(module =>
            module.ModuleName.Equals("tabtty_terminal.dll", StringComparison.OrdinalIgnoreCase)).BaseAddress;
        var imports = typeof(TerminalSession).Assembly.GetTypes()
            .SelectMany(type => type.GetMethods(BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic))
            .Select(method => method.GetCustomAttribute<DllImportAttribute>())
            .Where(import => import?.Value == "tabtty_terminal")
            .Select(import => import!.EntryPoint).ToHashSet(StringComparer.Ordinal);
        foreach (string entry in new[] { "tc_input_key", "tc_input_progress", "tc_transmit_boundaries", "tc_telnet_receive",
            "tc_decode_legacy_component", "tc_serial_transfer_checked",
            "tc_receive_plan", "tc_feed", "tc_complete", "tc_part_begin", "tc_part_end_required", "tc_part_end",
            "tc_snapshot_element_ids", "tc_snapshot_clip_plan", "tc_snapshot_clip_glyphs", "tc_snapshot_clip_runs" })
            if (!imports.Contains(entry) || !NativeLibrary.TryGetExport(library, entry, out _))
                throw new InvalidOperationException($"Missing terminal import or export {entry}.");
        foreach (string entry in new[] { "tc_receive_only", "tc_encode_key", "tc_transmit_cutoff", "tc_negotiation_parse",
            "tc_legacy_open", "tc_legacy_step", "tc_legacy_destroy", "tc_flush_text", "tc_serial_read_result", "tc_serial_read_fault",
            "tc_ssh_route_received", "tc_ssh_auth_eligible", "tc_ssh_auth_transition", "tc_ssh_auth_result" })
            if (imports.Contains(entry) || NativeLibrary.TryGetExport(library, entry, out _))
                throw new InvalidOperationException($"Unexpected terminal import or export {entry}.");
    }

    private static void SnapshotPositionsPreserveZeroWidthText()
    {
        var terminal = new TerminalOutput(8, screenRows: 3);
        try
        {
            const string text = "A\uFEFF\uFEFFBC";
            Feed(terminal, text);
            var snapshot = terminal.GetRows();
            var cells = snapshot.GetCells(0).Span;
            if (snapshot[0] != text || cells[1] is not { Text: "B", Column: 1, TextOffset: 3 } ||
                snapshot.Find("B", true) != new TerminalMatch(0, 3, 0, 4) ||
                snapshot.ColumnRange(0, 3, 4) != (1, 2) || snapshot.StoredSpanAt(0, 3) != (3, 4) ||
                snapshot.FindMatches("\uFEFF", true).Count() != 2 || snapshot.ZeroWidthColumn(0, 1, 3) != 1)
                throw new InvalidOperationException("The native snapshot misaligned the glyphs and embedded format characters.");
            var left = snapshot.TextBoundary(0, 0);
            var between = snapshot.TextBoundary(0, 1);
            var after = snapshot.TextBoundary(0, 2);
            if (text[left.Leading..between.Trailing] != "A" || text[between.Leading..after.Trailing] != "B" ||
                text[left.Leading..after.Trailing] != "A\uFEFF\uFEFFB")
                throw new InvalidOperationException("Cell edges lost or included the wrong format characters during selection.");
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void DenseSnapshotPositionsSurviveEditingAndRelease()
    {
        const int columns = 256;
        const int marksPerColumn = 128;
        string marks = new('\uFEFF', marksPerColumn);
        string expected = string.Join(" ", Enumerable.Repeat(marks, columns));
        foreach (bool alternate in new[] { false, true })
        {
            var terminal = new TerminalOutput(columns, retainedRowLimit: 4000, screenRows: 5);
            TerminalSnapshot snapshot;
            try
            {
                if (alternate)
                {
                    Feed(terminal, string.Concat(Enumerable.Repeat("ab\r\n", 2000)));
                    Feed(terminal, "\u001b[?47h");
                }
                for (int column = 1; column <= columns; column++)
                    Feed(terminal, $"\u001b[{column}G{marks}");

                snapshot = terminal.GetRows();
                CheckPositions(snapshot, alternate);
                Feed(terminal, "\u001b[H\u001b[2KX");
                if (terminal.GetRows()[0] != "X")
                    throw new InvalidOperationException("The dense row was not replaced.");
                CheckPositions(snapshot, alternate);
            }
            finally { terminal.ReleaseNativeState(); }
            CheckPositions(snapshot, alternate);
        }

        void CheckPositions(TerminalSnapshot snapshot, bool alternate)
        {
            if (snapshot.IsAlternateScreen != alternate || snapshot.Count != 1 || snapshot[0] != expected ||
                !snapshot.TryGetRow(snapshot.DisplayIdentity(0).Id, out var row) ||
                row.Positions is not { Length: 33_023 } positions)
                throw new InvalidOperationException("The dense snapshot lost its text or positions.");

            for (int offset = 0; offset < positions.Length; offset++)
            {
                // Each run of marks is followed by one layout space except at the last column.
                int column = offset / (marksPerColumn + 1);
                ushort width = expected[offset] == ' ' ? (ushort)1 : (ushort)0;
                if (positions[offset] != new TerminalTextPosition(offset, offset + 1, (ushort)column, width))
                    throw new InvalidOperationException($"Incorrect dense snapshot position at offset {offset} (alternate={alternate}).");
            }
        }
    }

    private static void SingleGraphemeSnapshotsOwnTheirPositions()
    {
        // No spare rows or long runs of plain cells to hide an undersized copy reservation.
        foreach (string screen in new[] { "", "\u001b[?1049h" })
        foreach (string glyph in new[] { "e\u0301", "は\u3099", "界" })
        {
            var terminal = new TerminalOutput(4, screenRows: 1);
            try
            {
                Feed(terminal, screen + glyph);
                var snapshot = terminal.GetRows();
                if (snapshot[0] != glyph || snapshot.GetCells(0).Span[0].Text != glyph ||
                    snapshot.StoredSpanAt(0, 0) != (0, glyph.Length))
                    throw new InvalidOperationException("A short row lost its grapheme or text positions.");
            }
            finally { terminal.ReleaseNativeState(); }
        }
    }

    private static void PastePreviewCarriesStateAcrossBoundedPages()
    {
        string text = new string('x', 1023) + "\r\n" + "e" + new string('\u0301', 3000) + "😀";
        using var ordinary = TerminalPaste.Create(text);
        using var cancellation = new CancellationTokenSource();
        using var cancellable = TerminalPaste.CreateOwned(text, TerminalPaste.ReserveSource(text.Length), cancellation.Token);
        if (ordinary.CharacterCount != 1026 || ordinary.LineCount != 2 ||
            ordinary.CharacterCount != cancellable.CharacterCount || ordinary.LineCount != cancellable.LineCount)
            throw new InvalidOperationException("Paste preview did not retain CRLF and grapheme state across page boundaries.");
        foreach (string invalid in new[] { text + "\u007f", text + "\ud800" })
        {
            try
            {
                using var refused = TerminalPaste.CreateOwned(invalid, TerminalPaste.ReserveSource(invalid.Length), cancellation.Token);
                throw new InvalidOperationException("Paste preview published invalid text from the final page.");
            }
            catch (ArgumentException) { }
        }
        cancellation.Cancel();
        try
        {
            using var cancelled = TerminalPaste.CreateOwned(text, TerminalPaste.ReserveSource(text.Length), cancellation.Token);
            throw new InvalidOperationException("A cancelled paste published a preview.");
        }
        catch (OperationCanceledException) { }
    }

    private static void PlainAsciiSnapshotsPreserveOwnedCellFacts()
    {
        var terminal = new TerminalOutput(8, screenRows: 4);
        Feed(terminal, "A B\r\n\u001b[7mA B\u001b[0m\r\n\u001b[2GQ");
        TerminalSnapshot snapshot = terminal.GetRows();
        terminal.ReleaseNativeState();
        var plain = snapshot.GetCells(0).Span;
        var inverse = snapshot.GetCells(1).Span;
        var padded = snapshot.GetCells(2).Span;
        if (snapshot[0] != "A B" || plain.Length != 3 ||
            plain[0] != new TerminalCell(0, 1, 0, "A", default) ||
            plain[1] != new TerminalCell(1, 1, 1, " ", default) ||
            plain[2] != new TerminalCell(2, 1, 2, "B", default) ||
            inverse[1].Style.Flags != TerminalStyleFlags.Inverse || inverse[1].IsErased ||
            !padded[0].IsErased || padded[1].Column != 1 || padded[1].Text != "Q")
            throw new InvalidOperationException("The owned ASCII snapshot lost its cells, rendition, or erased positions.");
    }

    private static void RefusedCreationDoesNotStartAManagedTerminal()
    {
        var quota = new ResourceQuota(64 * 1024, collectOnPressure: false);
        try
        {
            var terminal = new TerminalOutput(20, 100, 4, "utf-8", false, 1, quota);
            terminal.ReleaseNativeState();
            throw new InvalidOperationException("The application started a UTF-8 terminal without native admission.");
        }
        catch (ResourceLimitException) { }
        if (quota.Used != 0)
            throw new InvalidOperationException("Native creation failure started a managed terminal or retained memory.");
    }

    private static void EmptySnapshotAfterAlternateClipHasNoRowCost()
    {
        const int limit = 64 * 1024 * 1024;
        const int workspace = 128 * 1024, snapshotHeader = 256;
        const int cutWithoutRows = 128 + sizeof(ulong); // Includes the last element ID at the cut.
        foreach (int rows in new[] { 1, 512 })
        foreach (bool alternate in new[] { false, true })
        {
            var quota = new ResourceQuota(limit, collectOnPressure: false);
            var terminal = new TerminalOutput(12, 512, rows, "utf-8", false, 1, quota);
            try
            {
                Feed(terminal, "\x1b[?47h");
                terminal.Resize(8, rows);
                if (!alternate) Feed(terminal, "\x1b[?47l");
                int allowance = workspace + snapshotHeader + (alternate ? cutWithoutRows : 0);
                using var held = quota.Reserve(limit - quota.Used - allowance);
                using (quota.Reserve(1))
                {
                    try
                    {
                        _ = terminal.GetRows();
                        throw new InvalidOperationException("An empty snapshot omitted part of its fixed cost.");
                    }
                    catch (ResourceLimitException) { }
                }
                var snapshot = terminal.GetRows();
                if (snapshot.Count != 0 || snapshot.IsAlternateScreen != alternate)
                    throw new InvalidOperationException("Clipping changed the empty snapshot.");
                if (quota.Used != limit - workspace)
                    throw new InvalidOperationException("An empty snapshot retained the wrong fixed cost.");
                GC.KeepAlive(snapshot);
            }
            finally { terminal.ReleaseNativeState(); }
        }
    }

    private static void RefusedSnapshotKeepsTheNativeTerminal()
    {
        const int limit = 4 * 1024 * 1024;
        var quota = new ResourceQuota(limit, collectOnPressure: false);
        var terminal = new TerminalOutput(20, 100, 4, "utf-8", false, 1, quota);
        try
        {
            Feed(terminal, "retained");
            using (quota.Reserve(limit - quota.Used))
            {
                try
                {
                    _ = terminal.GetRows();
                    throw new InvalidOperationException("A native snapshot exceeded its ownership allowance.");
                }
                catch (ResourceLimitException) { }
            }
            Feed(terminal, " text");
            if (!terminal.UsesNativeCore || terminal.GetRows()[0] != "retained text")
                throw new InvalidOperationException("A refused snapshot changed or handed off the native terminal.");
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void ReleasedSnapshotMakesRoomForTheAlternateScreen(int lines)
    {
        const long limit = 64L * 1024 * 1024;
        var quota = new ResourceQuota(limit, collectOnPressure: false);
        var terminal = new TerminalOutput(80, 4000, 5, "utf-8", false, 1, quota);
        try
        {
            // Keep receive admission within the quota while filling history.
            // Apply pressure only after capturing the complete normal screen.
            const int batchSize = 50;
            for (int i = 0; i < lines; i += batchSize)
                Feed(terminal, string.Concat(Enumerable.Repeat("ab\r\n", Math.Min(batchSize, lines - i))));
            using var pressure = HoldRemainingBudget(terminal, quota, lines);
            GC.Collect();
            GC.WaitForPendingFinalizers();
            var alternate = terminal.GetRows();
            if (!alternate.IsAlternateScreen || alternate.Count != 1 || alternate[0] != "X")
                throw new InvalidOperationException("Reclaiming the normal snapshot changed the alternate screen.");
        }
        finally { terminal.ReleaseNativeState(); }

        [MethodImpl(MethodImplOptions.NoInlining)]
        static ResourceReservation HoldRemainingBudget(TerminalOutput terminal, ResourceQuota quota, int lines)
        {
            var normal = terminal.GetRows();
            if (normal.Count != lines + 1 || normal[lines] != "")
                throw new InvalidOperationException($"Expected {lines} completed rows and an empty cursor row.");
            Feed(terminal, "\x1b[?47hX");
            GC.Collect();
            GC.WaitForPendingFinalizers();
            var pressure = quota.Reserve(limit - quota.Used);
            GC.KeepAlive(normal);
            return pressure;
        }
    }

    private static void LiveSnapshotSharesUnchangedRows()
    {
        var terminal = new TerminalOutput(20, 100, 4);
        try
        {
            Feed(terminal, "retained 界\r\nedit");
            var before = terminal.GetRows();
            var cells = before.GetCells(0);
            Feed(terminal, "ed");
            var after = terminal.GetRows();
            if (before[1] != "edit" || after[1] != "edited" || cells.IsEmpty ||
                !ReferenceEquals(before[0], after[0]) || !cells.Equals(after.GetCells(0)))
                throw new InvalidOperationException("Editing one row lost shared text or cells from an unchanged row.");
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void AlternateSnapshotAllocationIsIndependentOfCachedHistory()
    {
        // tc_snapshot_copy_required for the single X below, including snapshot and row storage.
        const long oneRowBudget = 848;
        // 1,931 also fills a dictionary to a growth boundary on .NET 10.
        foreach (int lines in new[] { 0, 100, 1_931, 2_000, 20_000 })
        {
            long allocated = Measure(lines);
            // Exclude one-time runtime allocations. Each sample starts with a fresh terminal and cache.
            if (allocated > oneRowBudget) allocated = Math.Min(allocated, Measure(lines));
            if (allocated > oneRowBudget)
                throw new InvalidOperationException(
                    $"One alternate row allocated {allocated} bytes after caching {lines} lines, exceeding {oneRowBudget}.");
        }

        static long Measure(int lines)
        {
            var terminal = new TerminalOutput(80, 24_000, 5);
            try
            {
                if (lines > 0) Feed(terminal, string.Join("\r\n", Enumerable.Repeat("ab", lines)));
                var normal = terminal.GetRows();
                if (normal.IsAlternateScreen || normal.Count < lines)
                    throw new InvalidOperationException("The normal snapshot did not include the requested history.");

                Feed(terminal, "\x1b[?47hX");
                long before = GC.GetAllocatedBytesForCurrentThread();
                var alternate = terminal.GetRows();
                long allocated = GC.GetAllocatedBytesForCurrentThread() - before;
                if (!alternate.IsAlternateScreen || alternate.Count != 1 || alternate[0] != "X")
                    throw new InvalidOperationException("The alternate snapshot did not contain just X.");

                Feed(terminal, "\x1b[?47l");
                var restored = terminal.GetRows();
                if (restored.IsAlternateScreen || !restored.SequenceEqual(normal))
                    throw new InvalidOperationException("The normal snapshot changed across the screen switch.");
                return allocated;
            }
            finally { terminal.ReleaseNativeState(); }
        }
    }

    private static void HeightOnlyResizeKeepsRetainedRowIdentities()
    {
        var terminal = new TerminalOutput(12, 100, 4);
        try
        {
            Feed(terminal, "one\r\ntwo\r\nthree\r\nfour\r\nfive");
            var before = terminal.GetRows();
            var identities = Enumerable.Range(0, before.Count).Select(before.DisplayIdentity).ToArray();
            terminal.Resize(12, 2);
            var shorter = terminal.GetRows();
            terminal.Resize(12, 5);
            var taller = terminal.GetRows();
            foreach (var snapshot in new[] { shorter, taller })
            {
                if (!terminal.UsesNativeCore || !snapshot.SequenceEqual(before) ||
                    !Enumerable.Range(0, snapshot.Count).Select(snapshot.DisplayIdentity).SequenceEqual(identities))
                    throw new InvalidOperationException("A height-only resize changed the retained text or row identity.");
            }
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void ReflowCoversTheWriterHandoff()
    {
        const long limit = 64L * 1024 * 1024;
        foreach (bool reject in new[] { false, true })
        {
            var quota = new ResourceQuota(limit, collectOnPressure: false);
            using (var display = new NativeTerminalCore(8, 4, 600, 1, quota))
            {
                display.SetRecordingThreshold(0);
                display.BeginPart(1, 1);
                // A UTF-16 low byte in the UTF-8 continuation range must not split a code unit.
                byte[] block = Encoding.UTF8.GetBytes(new string('£', 800));
                for (int i = 0; i < 6; i++)
                    if (!display.TryFeed(0, block, 1,
                        new() { Terminal = _ => throw new InvalidOperationException("Premature retirement.") }))
                        throw new InvalidOperationException("The display refused the initial text.");

                long peak;
                using (display.PrepareResize(4, 4)) peak = quota.Used;
                using var pressure = quota.Reserve(limit - peak + 1);
                try
                {
                    using var refused = display.PrepareResize(4, 4);
                    throw new InvalidOperationException("The plan bypassed its required peak.");
                }
                catch (ResourceLimitException) { }
                pressure.Resize(limit - peak);

                var body = new List<byte>();
                long leastAtDelivery = long.MaxValue;
                using var plan = display.PrepareResize(4, 4);
                try
                {
                    plan.Apply(bytes =>
                    {
                        if (!plan.IsClosed)
                            throw new InvalidOperationException("The native resize plan remained live during writer admission.");
                        leastAtDelivery = Math.Min(leastAtDelivery, quota.Used);
                        if ((bytes.Length & 1) != 0)
                            throw new InvalidOperationException("Terminal writer received a partial UTF-16 code unit.");
                        body.AddRange(bytes);
                        if (reject) throw new ResourceLimitException();
                    });
                    if (reject) throw new InvalidOperationException("Writer refusal did not reach the caller.");
                }
                catch (ResourceLimitException) when (reject) { }
                // The new four-by-four viewport keeps 16 unwritten cells.
                const int retiredBytes = (4800 - 16) * 2;
                if (body.Count != (reject ? 4096 : retiredBytes) || display.ReadScreenState().Columns != 4 ||
                    leastAtDelivery != limit || leastAtDelivery - quota.Used < retiredBytes)
                    throw new InvalidOperationException($"Resize copy charge at delivery {leastAtDelivery}, after {quota.Used}, bytes {body.Count}.");
            }
            if (quota.Used != 0) throw new InvalidOperationException("Resize retained a charge after disposal.");
        }
    }

    private static void HeightResizeAdmitsDeferredRecordingOutput()
    {
        var quota = new ResourceQuota(32 * 1024 * 1024, collectOnPressure: false);
        using var display = new NativeTerminalCore(80, 24, 1000, 1, quota);
        display.SetRecordingThreshold(511);
        display.BeginPart(1, 1);
        var output = new List<byte>();
        string letters = new string('A', 511) + "B";
        string setup = "\r\uFEFF" + string.Concat(Enumerable.Repeat("\u001bE", 24)) + letters;
        if (!display.TryFeed(0, Encoding.UTF8.GetBytes(setup), 1, new() { Terminal = output.AddRange })
            || !output.SequenceEqual(Encoding.Unicode.GetBytes("\uFEFF")))
            throw new InvalidOperationException("Expected only the history mark before resizing.");

        output.Clear();
        using (var resize = display.PrepareResize(80, 25))
            resize.Apply(output.AddRange);
        if (!output.SequenceEqual(Encoding.Unicode.GetBytes("\r\n" + letters)))
            throw new InvalidOperationException("The admitted resize lost the deferred Terminal body.");
    }

    private static void LegacyNativeAdmissionDoesNotConsumeTheLiveDecoder()
    {
        var quota = new ResourceQuota(128 * 1024 * 1024, collectOnPressure: false);
        using var native = new NativeTerminalCore(80, 24, 100, 1, quota, 50220, receiveSevenBitKana: true);
        native.BeginPart(1, 1);
        var terminal = new List<byte>();
        var replies = new List<byte>();
        void Feed(uint source, ReadOnlySpan<byte> bytes)
        {
            if (!native.TryFeed(source, bytes, 1, new() { Terminal = terminal.AddRange }, replySink: replies.AddRange))
                throw new InvalidOperationException("The native model rejected a supported JIS receive unit.");
        }
        Feed(0, "\u001b$B$"u8);
        Feed(1, "stderr "u8);
        byte[] invalid = Encoding.ASCII.GetBytes("\u001b[" + new string('1', 4097) + "m");
        if (native.TryFeed(0, invalid, 1, new() { Terminal = terminal.AddRange }, replySink: replies.AddRange) ||
            terminal.Count != 0)
            throw new InvalidOperationException("JIS admission published effects for a rejected batch.");
        Feed(0, "\"\u001b(B\u001b[6n"u8);
        if (!native.TrySnapshot(out var snapshot) || snapshot![0] != "stderr あ" ||
            terminal.Count != 0 ||
            !replies.SequenceEqual("\u001b[1;10R"u8.ToArray()))
            throw new InvalidOperationException("A rejected batch changed JIS state, output, or cursor reports.");
        Feed(0, "\n"u8);
        if (!terminal.SequenceEqual(Encoding.Unicode.GetBytes("stderr あ\n")))
            throw new InvalidOperationException("The first LF did not capture the completed JIS character.");
    }

    private static void ReflowKeepsReceiveOrderAndEchoSeparate()
    {
        foreach (bool resize in new[] { false, true })
        {
            var display = new TerminalOutput(8, 100, 4);
            try
            {
                var text = new List<byte>();
                var terminal = new List<byte>();
                display.BeginPart(1, null, new() { Text = text.AddRange, Terminal = terminal.AddRange },
                    _ => throw new InvalidOperationException("Recording was refused."));
                display.Receive(TerminalReceiveSource.Data, "A\tB界C"u8);
                display.EchoUtf8("x"u8);
                if (resize) display.Resize(4, 4);
                display.Receive(TerminalReceiveSource.Data, "\u001b[6n"u8);
                display.EndPart(1, 2, abort: false);
                string[] expected = resize ? ["A   ", "   B", "界Cx"] : ["A      B", "界Cx"];
                if (!display.GetRows().SequenceEqual(expected) || display.TakeReplies().Length != 1 ||
                    !text.SequenceEqual(Encoding.Unicode.GetBytes("A\tB界C!![[DSR:6]]!!")) ||
                    !terminal.SequenceEqual(Encoding.Unicode.GetBytes("A\tB界Cx")))
                    throw new InvalidOperationException($"Reflow changed the display, reply count, or recordings (resize={resize}).");
            }
            finally { display.ReleaseNativeState(); }
        }
    }

    private static void RepeatedRecordingEndsLeaveTerminalModesIntact()
    {
        const int limit = 32 * 1024 * 1024;
        const uint rawFormat = NativeTerminalCore.RawRecording;
        const uint textFormat = NativeTerminalCore.TextRecording;
        const uint terminalFormat = NativeTerminalCore.TerminalRecording;
        foreach (uint mask in new[] { terminalFormat, textFormat, terminalFormat | textFormat, rawFormat,
            rawFormat | terminalFormat, rawFormat | textFormat, rawFormat | terminalFormat | textFormat })
        foreach (bool abort in new[] { false, true })
        {
            var quota = new ResourceQuota(limit, collectOnPressure: false);
            using var model = new NativeTerminalCore(8, 4, 100, 1, quota);
            string scenario = $"mask={mask}, abort={abort}";
            var unexpected = new RecordingSinks { Text = UnexpectedOutput, Terminal = UnexpectedOutput };
            var modes = "\u001b[?1h\u001b=\u001b[?1000h\u001b[?2004h"u8;
            if (!model.TryFeed(0, modes, 0, default) || !model.ApplicationCursorKeys ||
                !model.ApplicationKeypad || !model.BracketedPaste || model.MouseMode.Tracking == 0)
                throw new InvalidOperationException($"Could not establish terminal modes for {scenario}.");
            var initial = Modes();
            model.BeginPart(mask, 1);
            if (model.EndPart(mask, 1, 2, abort, default) != RecordingEnd.Applied || Modes() != initial)
                throw new InvalidOperationException($"The first recording end changed modes for {scenario}.");
            RepeatEnd(1);
            if (!model.TryFeed(0, "X"u8, 0, default) || Modes() != initial)
                throw new InvalidOperationException($"Reception after a duplicate end changed modes for {scenario}.");

            // The next interval has a nonzero layout generation and must reject the old owner.
            using (var resize = model.PrepareResize(9, 4)) resize.Apply(null);
            model.BeginPart(mask, 3);
            var active = Modes();
            try
            {
                model.EndPart(mask, 1, 2, abort, unexpected);
                throw new InvalidOperationException($"A stale owner ended a later interval for {scenario}.");
            }
            catch (InvalidDataException) { }
            var raw = new List<byte>();
            var text = new List<byte>();
            var terminal = new List<byte>();
            if ((mask & rawFormat) != 0) model.RawSink = (owner, bytes) =>
            {
                if (owner != 3) throw new InvalidOperationException($"Raw changed owners for {scenario}.");
                raw.AddRange(bytes);
            };
            var sinks = new RecordingSinks { Text = text.AddRange, Terminal = terminal.AddRange };
            if (Modes() != active || !model.TryFeed(0, "Y"u8, mask & terminalFormat, sinks) ||
                model.EndPart(mask, 3, 4, false, sinks) != RecordingEnd.Applied ||
                !raw.SequenceEqual((mask & rawFormat) != 0 ? "Y"u8.ToArray() : Array.Empty<byte>()) ||
                !text.SequenceEqual((mask & textFormat) != 0 ? Encoding.Unicode.GetBytes("Y") : Array.Empty<byte>()) ||
                !terminal.SequenceEqual((mask & terminalFormat) != 0 ? Encoding.Unicode.GetBytes("Y") : Array.Empty<byte>()) ||
                Modes() != active)
                throw new InvalidOperationException($"A rejected end disturbed the new interval for {scenario}.");
            RepeatEnd(3);

            (bool, bool, bool, TerminalMouseMode, long) Modes() =>
                (model.ApplicationCursorKeys, model.ApplicationKeypad, model.BracketedPaste, model.MouseMode, model.LayoutEpoch);
            void UnexpectedOutput(byte[] _) => throw new InvalidOperationException($"Repeated output for {scenario}.");
            void RepeatEnd(int owner)
            {
                var before = Modes();
                var screen = model.ReadScreenState();
                using (quota.Reserve(limit - quota.Used))
                    if (model.EndPart(mask, owner, owner + 1, abort, unexpected) != RecordingEnd.Inactive)
                        throw new InvalidOperationException($"A duplicate end was applied for {scenario}.");
                if (Modes() != before || model.ReadScreenState() != screen)
                    throw new InvalidOperationException($"A duplicate end changed terminal state for {scenario}.");
            }
        }
    }

    private static void RejectInvalidRecordingBodies()
    {
        byte[] valid = Encoding.Unicode.GetBytes("X\n");
        foreach (var format in new[] { RecordingFormat.Text, RecordingFormat.Terminal })
        {
            int limit = format == RecordingFormat.Text ? 512 * 1024 : 256 * 1024;
            if (NativeTerminalCore.CopyChunks(new byte[limit], format)?.Sum(c => c.Length) != limit)
                throw new InvalidOperationException($"The maximum {format} effect was truncated.");
            (string Reason, byte[] Bytes)[] invalid =
            [
                ("odd length", [65]),
                ("isolated high surrogate", [0, 0xd8]),
                ("isolated low surrogate", [0, 0xdc]),
                ("broken pair", [0, 0xd8, 65, 0]),
                ("broken pair after a full chunk", [.. new byte[4096], 0, 0xd8, 65, 0]),
                ("over limit", new byte[limit + 2])
            ];
            foreach (var (reason, bytes) in invalid)
            {
                CheckRecordingRefusal(format == RecordingFormat.Text ? bytes : valid,
                    format == RecordingFormat.Terminal ? bytes : valid, nativeRefused: false,
                    RecordingFailureKind.InvalidOutput, $"{format}, {reason}");
                try { NativeTerminalCore.CopyChunks(bytes, format); }
                catch (InvalidDataException) { continue; }
                throw new InvalidOperationException($"An invalid {format} body of {bytes.Length} bytes was accepted.");
            }
        }
        CheckRecordingRefusal([], [], nativeRefused: true, RecordingFailureKind.ResourceLimit, "native resource refusal");
    }

    private static unsafe void CheckRecordingRefusal(byte[] text, byte[] terminal, bool nativeRefused,
        RecordingFailureKind expected, string scenario)
    {
        using var model = new NativeTerminalCore(8, 4, 100, 1, new ResourceQuota(32 * 1024 * 1024, collectOnPressure: false));
        // Rust has already updated the screen when the adapter receives the borrowed effects.
        if (!model.TryFeed(0, "X\n"u8, 0, default))
            throw new InvalidOperationException("Could not establish the screen for recording refusal.");
        var failures = new List<RecordingFailure>();
        var replies = new List<byte[]>();
        var observations = new List<TerminalReceiveEvent>();
        model.RecordingRefused = failures.Add;
        model.ReceiveObserver = observations.Add;
        int bells = 0;
        void UnexpectedChunk(byte[] _) => throw new InvalidOperationException($"Partial recording for {scenario}.");
        var observation = new NativeTerminalCore.ReceiveObservation { Scalar = 'X' };
        ReadOnlySpan<byte> reply = "\u0004\u001b[0n"u8;
        fixed (byte* textBytes = text, terminalBytes = terminal, replyBytes = reply)
        {
            model.PublishEffects(new()
            {
                Text = textBytes, TextLength = (uint)text.Length,
                Terminal = terminalBytes, TerminalLength = (uint)terminal.Length,
                RecordingRefused = nativeRefused ? 1u : 0u,
                ModeFlags = 16 | 32 | 64 | (1 << 8), // Bracketed paste, cursor keys, keypad and one bell.
                MouseTracking = 1000, MouseGeneration = 2, LayoutEpoch = 3,
                Replies = replyBytes, ReplyLength = (uint)reply.Length,
                Observations = &observation, ObservationCount = 1
            }, new() { Text = UnexpectedChunk, Terminal = UnexpectedChunk }, replies.Add, () => bells++);
        }
        if (failures is not [var failure] || failure.Kind != expected)
            throw new InvalidOperationException($"Expected one {expected} refusal for {scenario}.");
        if (!model.BracketedPaste || !model.ApplicationCursorKeys || !model.ApplicationKeypad ||
            model.MouseMode != new TerminalMouseMode(1000, false, 2) || model.LayoutEpoch != 3 ||
            !model.TrySnapshot(out var screen) || screen![0] != "X")
            throw new InvalidOperationException($"Recording refusal lost display state for {scenario}.");
        if (bells != 1 || replies is not [var response] || !response.AsSpan().SequenceEqual("\u001b[0n"u8) ||
            observations is not [var received] || received != new TerminalReceiveEvent(
                TerminalReceiveEventKind.Character, TerminalReceiveSource.Data, new Rune('X')))
            throw new InvalidOperationException($"Recording refusal changed replies, bells or observations for {scenario}.");
    }

    private static void VerifyRecordingChunkContract()
    {
        foreach (var (length, expected) in TerminalContractCases.ReadPairs("recording-chunks.txt"))
        {
            var chunks = NativeTerminalCore.CopyChunks(new byte[length], RecordingFormat.Text);
            TerminalContractCases.Check(length, expected, chunks?.Capacity ?? 0, "Recording capacity");
        }
        foreach (var (format, encoding, prefix) in new[] {
            (RecordingFormat.Text, Encoding.Unicode, 2047),
            (RecordingFormat.Terminal, Encoding.Unicode, 2047)
        })
        {
            byte[] bytes = encoding.GetBytes(new string('x', prefix) + "\U0001F642");
            var chunks = NativeTerminalCore.CopyChunks(bytes, format);
            if (chunks is not [var first, var last] || last.Length != 4 ||
                !first.AsSpan().SequenceEqual(bytes.AsSpan(0, bytes.Length - 4)) ||
                !last.AsSpan().SequenceEqual(bytes.AsSpan(bytes.Length - 4)))
                throw new InvalidOperationException($"Recording split a scalar in {format}.");
        }
    }

    private static void RecordingDeliversRawTextAndTerminalInOrder()
    {
        var display = new TerminalOutput(80, 100, 5);
        try
        {
            var events = new List<RecordingFormat>();
            display.BeginPart(1, (_, _) => events.Add(RecordingFormat.Raw),
                new() { Text = _ => events.Add(RecordingFormat.Text), Terminal = _ => events.Add(RecordingFormat.Terminal) },
                _ => throw new InvalidOperationException("Combined recording was refused."));
            display.Receive(TerminalReceiveSource.Data, "one line\r\n"u8);
            if (events is not [RecordingFormat.Raw, RecordingFormat.Text, RecordingFormat.Terminal])
                throw new InvalidOperationException("Received bytes reached the recording writers out of order.");
            display.EndPart(1, 2, abort: false);
            if (events.Count != 3) throw new InvalidOperationException("Cutoff replayed a delivered recording effect.");
        }
        finally { display.ReleaseNativeState(); }
    }

    private static void RecordingTextPreservesDisplayRepliesAndTerminal()
    {
        byte[] graphics = "\u001b(0q\u001bcq"u8.ToArray();
        byte[] tail = [.. "\u001b(0q\u001b(B\u001b[6n\u001b[?1049hALT\u001b[?1049l"u8, 0xe3];
        for (int width = 1; width <= graphics.Length; width++)
        {
            var baseline = Capture(width, false);
            var recorded = Capture(width, true);
            if (!baseline.Rows.SequenceEqual(recorded.Rows) || baseline.Cursor != recorded.Cursor ||
                !baseline.Terminal.SequenceEqual(recorded.Terminal) ||
                !recorded.Terminal.SequenceEqual(Encoding.Unicode.GetBytes("qX─\r\nALT\r\n\uFFFD")))
                throw new InvalidOperationException($"Text recording changed terminal effects at fragment width {width}.");
        }

        (string[] Rows, (int Row, int Column) Cursor, byte[] Terminal) Capture(int width, bool recordText)
        {
            var display = new TerminalOutput(80, 100, 5);
            var raw = new List<byte>();
            var text = new List<byte>();
            var terminal = new List<byte>();
            var observed = new StringBuilder();
            try
            {
                display.ReceiveObserver = unit =>
                {
                    if (unit.Kind == TerminalReceiveEventKind.Character && unit.Literal && unit.Character.Value == 'q')
                        observed.Append('q');
                };
                display.BeginPart(7, (owner, bytes) =>
                {
                    if (owner != 7) throw new InvalidOperationException("Raw bytes reached another recording part.");
                    raw.AddRange(bytes);
                }, new() { Text = recordText ? text.AddRange : null, Terminal = terminal.AddRange },
                    _ => throw new InvalidOperationException("Combined recording was refused."));
                foreach (byte[] chunk in graphics.Chunk(width)) display.Receive(TerminalReceiveSource.Data, chunk);
                display.EchoUtf8("X"u8);
                foreach (byte[] chunk in tail.Chunk(width)) display.Receive(TerminalReceiveSource.Data, chunk);
                display.CompleteReceive();
                display.CompleteReceive();
                display.EndPart(7, 8, abort: false);
                const string expected = "!![[ESC:\"(0\"]]!!─!![[ESC:\"c\"]]!!q!![[ESC:\"(0\"]]!!─!![[ESC:\"(B\"]]!!" +
                    "!![[DSR:6]]!!!![[SM:?1049]]!!ALT!![[RM:?1049]]!!!![[FRG:hex=E3]]!!";
                if (!raw.SequenceEqual(graphics.Concat(tail)))
                    throw new InvalidOperationException($"Raw bytes changed at fragment width {width}.");
                if (observed.ToString() != "qqq")
                    throw new InvalidOperationException($"Expected three observed q characters, got {observed.Length}.");
                if (!text.SequenceEqual(Encoding.Unicode.GetBytes(recordText ? expected : "")))
                    throw new InvalidOperationException($"Unexpected Text at fragment width {width}.");
                if (display.TakeReplies() is not [var reply] || !reply.AsSpan().SequenceEqual("\u001b[1;4R"u8))
                    throw new InvalidOperationException("Expected one cursor reply after the echoed and received text.");
                var snapshot = display.GetRows();
                return (snapshot.ToArray(), (snapshot.CursorRow, snapshot.CursorColumn), terminal.ToArray());
            }
            finally { display.ReleaseNativeState(); }
        }
    }

    private static void SuccessiveWrapEditsMoveTheSameSelectedCell()
    {
        using var display = new NativeTerminalCore(12, 6, 100, 1, new ResourceQuota(8 * 1024 * 1024));
        if (!display.TryFeed(0, "AB界界DDDZZ"u8, 0, default) || !display.TrySnapshot(out var before))
            throw new InvalidOperationException("Could not prepare consecutive wrap edits.");
        using (var first = display.PrepareResize(4, 6)) first.Apply(null);
        if (!display.TryFeed(0, "\x1b[1;3HY界"u8, 0, default))
            throw new InvalidOperationException("Could not edit the first wrap.");
        using (var second = display.PrepareResize(5, 6)) second.Apply(null);
        if (!display.TryFeed(0, "\x1b[1;4HX界"u8, 0, default))
            throw new InvalidOperationException("Could not edit the second wrap.");
        using (var last = display.PrepareResize(12, 6)) last.Apply(null);
        if (!display.TrySnapshot(out var after) || after![0] != "ABYX界DZZ" ||
            after.MapMatchFrom(before!, new(0, 7, 0, 8)) != new TerminalMatch(0, 6, 0, 7))
            throw new InvalidOperationException("Two shortened wraps did not preserve the first Z.");
    }

    private static void ParkedOriginsWaitForNormalReflow()
    {
        var quota = new ResourceQuota(8 * 1024 * 1024, collectOnPressure: false);
        using var display = new NativeTerminalCore(4, 6, 100, 1, quota);
        if (!display.TryFeed(0, "ABCDXY"u8, 0, default) ||
            !display.TrySnapshot(out var before) || before?.Layout is not { } layout ||
            !display.TryFeed(0, "\x1b[?47h"u8, 0, default))
            throw new InvalidOperationException("Could not park the wrapped display.");

        foreach (int width in new[] { 5, 8, 4 })
        {
            using var resize = display.PrepareResize(width, 6);
            resize.Apply(null);
            if (layout.Origins != null || layout.Following != null)
                throw new InvalidOperationException("A parked page published a reflow.");
        }
        if (!display.TryFeed(0, "\x1b[?47l\x1b[?47h"u8, 0, default) || layout.Following != null)
            throw new InvalidOperationException("Restoring the original width published a reflow.");

        using var pending = display.PrepareResize(5, 6);
        pending.Apply(null);
        using (display.PrepareResize(8, 6)) { }
        if (!display.TryFeed(0, "\x1b[?47l\x1b[?47h"u8, 0, default) ||
            layout.Origins == null || layout.Following == null)
            throw new InvalidOperationException("The normal reflow was lost when the page was parked again.");
        var path = layout.Following;
        if (!display.TryFeed(0, "\x1b[?47l"u8, 0, default) || layout.Following != path ||
            !display.TrySnapshot(out var after) ||
            after!.MapMatchFrom(before, new(1, 0, 1, 2)) != new TerminalMatch(0, 4, 1, 1))
            throw new InvalidOperationException("The restored wrap did not preserve XY.");
    }

    private static void ReflowOriginsPublishOnlyForCommittedResizes()
    {
        const int limit = 8 * 1024 * 1024;
        var quota = new ResourceQuota(limit, collectOnPressure: false);
        using var display = new NativeTerminalCore(4, 6, 100, 1, quota);
        if (!display.TryFeed(0, "AB界界ZZ"u8, 0, default) ||
            !display.TrySnapshot(out var before) || before?.Layout is not { } layout)
            throw new InvalidOperationException("Could not prepare the wrapped display.");

        long baseline = quota.Used, peak;
        using (display.PrepareResize(8, 6)) peak = quota.Used;
        if (quota.Used != baseline || layout.Origins != null)
            throw new InvalidOperationException("Cancelled resize retained or published its origins.");
        using (quota.Reserve(limit - peak + 1))
        {
            try
            {
                using var rejected = display.PrepareResize(8, 6);
                throw new InvalidOperationException("Reflow origins bypassed peak admission.");
            }
            catch (ResourceLimitException) { }
        }
        if (quota.Used != baseline || layout.Origins != null)
            throw new InvalidOperationException("Rejected resize retained or published its origins.");

        using var stale = display.PrepareResize(8, 6);
        if (!display.TryFeed(0, "\x1b[1;3HY界"u8, 0, default))
            throw new InvalidOperationException("Could not shorten the wrap.");
        try
        {
            stale.Apply(null);
            throw new InvalidOperationException("A stale resize committed.");
        }
        catch (InvalidDataException) { }
        if (layout.Origins != null) throw new InvalidOperationException("Stale resize published its origins.");
        using var retry = display.PrepareResize(8, 6);
        retry.Apply(null);
        if (!display.TrySnapshot(out var after) ||
            after!.MapMatchFrom(before, new(1, 1, 1, 2)) != new TerminalMatch(0, 4, 0, 5))
            throw new InvalidOperationException("The first Z did not follow the committed wrap.");
    }

    private static void DisplayResizeHoldsOnlyItsOwnPeakUntilConsumed()
    {
        const int limit = 8 * 1024 * 1024;
        var quota = new ResourceQuota(limit, collectOnPressure: false);
        using var display = new NativeTerminalCore(8, 4, 100, 1, quota);
        if (!display.TryFeed(0, "display"u8, 0, default))
            throw new InvalidOperationException("Could not prepare the display.");
        long before = quota.Used;
        using (quota.Reserve(limit - before))
        {
            try
            {
                using var rejected = display.PrepareResize(4, 4);
                throw new InvalidOperationException("Resize bypassed peak admission.");
            }
            catch (ResourceLimitException) { }
        }
        long peak;
        using (display.PrepareResize(4, 4))
        {
            peak = quota.Used;
            if (peak <= before || display.ReadScreenState().Columns != 8)
                throw new InvalidOperationException("Preparing a resize must reserve its peak before mutation.");
        }
        if (quota.Used != before || display.ReadScreenState().Columns != 8)
            throw new InvalidOperationException("Cancelling the plan changed geometry or retained temporary memory.");

        using var stale = display.PrepareResize(4, 4);
        if (!display.TryFeed(0, "!"u8, 0, default) || quota.Used < peak)
            throw new InvalidOperationException("An intervening edit released a live resize plan's reservation.");
        long edited = quota.Used - (peak - before);
        try
        {
            stale.Apply(null);
            throw new InvalidOperationException("A stale display plan committed.");
        }
        catch (InvalidDataException) { }
        if (!stale.IsClosed || quota.Used != edited || display.ReadScreenState().Columns != 8)
            throw new InvalidOperationException("Rejecting the stale plan did not release its reservation.");

        using var retry = display.PrepareResize(4, 4);
        long retryPeak = quota.Used;
        using (display.PrepareResize(8, 4))
        {
            if (quota.Used <= retryPeak)
                throw new InvalidOperationException("The second resize plan reused an outstanding reservation.");
        }
        if (quota.Used != retryPeak)
            throw new InvalidOperationException("Cancelling a second plan changed the first reservation.");
        retry.Apply(null);
        if (quota.Used >= retryPeak || display.ReadScreenState().Columns != 4 ||
            !display.TrySnapshot(out var snapshot) || snapshot![0] != "disp" || snapshot[1] != "lay!")
            throw new InvalidOperationException("The resize lost an edit or kept its peak after application.");
    }

    private static void NormalScreenEditingPreservesSourceAndCursorState()
    {
        var terminal = new TerminalOutput(16, 100, 5);
        try
        {
            Feed(terminal, "\u001b[2;4r\u001b[?6h\u001b[2;3H\u001b[31m\u001b7");
            Feed(terminal, "\u001b[1;1H\u001b[32m\u001b8\u001b)");
            Feed(terminal, "0\u000e");
            terminal.Receive(TerminalReceiveSource.StandardError, "q"u8);
            Feed(terminal, "q\u000f\uFEFFx\u001b[?6n");
            var snapshot = terminal.GetRows();
            if (!terminal.UsesNativeCore || snapshot[2] != "  q─\uFEFFx" ||
                snapshot.GetCells(2).Span[2].Style.Foreground != 0xCD0000 ||
                !terminal.TakeReplies().Single().AsSpan().SequenceEqual("\u001b[?2;6R"u8))
                throw new InvalidOperationException("Native save/restore, source charset, zero-width text, or origin reply diverged.");

            Feed(terminal, "\u001b[!p\u001b[3;1H\u001b[3g\u001b[5G\u001bH\u001b[1G\tY");
            var edited = terminal.GetRows();
            if (!terminal.UsesNativeCore || edited.CursorColumn != 5 || edited[2] != "  q─\uFEFFY")
                throw new InvalidOperationException("Native reset or custom tab stops changed cursor positioning.");
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void RejectedOperationPublishesNothingAndOwnedSnapshotSurvives()
    {
        var budget = new ResourceQuota(128L * 1024 * 1024, collectOnPressure: false);
        using var native = new NativeTerminalCore(80, 24, 100, 1, budget);
        var text = new List<byte>();
        native.BeginPart(3, 1);
        var display = new List<byte>();
        var sinks = new RecordingSinks { Text = text.AddRange, Terminal = display.AddRange };
        var replies = new List<byte>();
        if (!native.TryFeed(0, "saved 界\r\n\u001b[?6n"u8, 1, sinks,
            replySink: replies.AddRange) ||
            !native.TrySnapshot(out TerminalSnapshot? before))
            throw new InvalidOperationException("The native test operation did not reach its admitted effect boundary.");
        byte[] expectedText = Encoding.Unicode.GetBytes("saved 界\r\n!![[DSR:?6]]!!");
        byte[] expectedDisplay = Encoding.Unicode.GetBytes("saved 界\r\n");
        if (!text.SequenceEqual(expectedText) || !display.SequenceEqual(expectedDisplay) || !replies.SequenceEqual("\u001b[?2;1R"u8.ToArray()))
            throw new InvalidOperationException("The admitted operation did not deliver the exact Text and Terminal bytes.");
        long beforeRejection = budget.Used;
        try
        {
            native.TryFeed(0, "cancelled\r\n"u8, 1, sinks, new CancellationToken(true));
            throw new InvalidOperationException("Cancelled native execution reached the terminal.");
        }
        catch (OperationCanceledException) { }
        try
        {
            native.TryFeed(0, "rejected\r\n\u001b[5n"u8, 1, sinks,
                replySink: replies.AddRange, pendingReplies: 128);
            throw new InvalidOperationException("A full reply queue admitted a responding operation.");
        }
        catch (ResourceLimitException) { }
        byte[] rejected = Encoding.ASCII.GetBytes(new string('x', 2048) + "\u001b[" + new string('1', 4097) + "m");
        if (native.TryFeed(0, rejected, 1, sinks) ||
            !text.SequenceEqual(expectedText) || !display.SequenceEqual(expectedDisplay) || budget.Used != beforeRejection)
            throw new InvalidOperationException("Rejected operation changed an effect or retained its preparation charge.");
        if (!native.TrySnapshot(out TerminalSnapshot? after) || !before!.SequenceEqual(after!))
            throw new InvalidOperationException("Rejected operation changed the original screen.");
        native.Dispose();
        if (budget.Used == 0 || before is null || !before.Contains("saved 界") || before.GetCells(0).IsEmpty)
            throw new InvalidOperationException("The owned snapshot lost its data or charge when native state was released.");
        GC.KeepAlive(after);
    }

    private static void HeldSnapshotsAndSearchAnchorsSurviveNativeMutation()
    {
        var terminal = new TerminalOutput(12, 100, 4);
        try
        {
            // Retire a prefix of a soft-wrapped line before transferring its logical identity.
            Feed(terminal, new string('x', 1300) + "\r\nANCHOR tail");
            var before = terminal.GetRows();
            var match = before.Find("ANCHOR", true) ?? throw new InvalidOperationException("Missing search fixture.");
            string[] frozenText = before.ToArray();
            var identities = Enumerable.Range(0, before.Count).Select(before.DisplayIdentity).ToArray();
            // Leave cells lazy until after both native mutation and destruction.
            Feed(terminal, "\r\nnext");
            var observed = terminal.ReadAiScreenState();
            _ = terminal.PrepareHistory();
            if (!terminal.UsesNativeCore) throw new InvalidOperationException("AI history transferred ownership.");
            if (terminal.ReadAiScreenState() != observed)
                throw new InvalidOperationException("An unchanged screen published a new revision during history observation.");
            var after = terminal.GetRows();
            if (after.MapMatchFrom(before, match) is not { } mapped ||
                after.MapViewportRowFrom(before, match.StartRow) != mapped.StartRow ||
                after.DisplayIdentity(mapped.StartRow).Id != before.DisplayIdentity(match.StartRow).Id)
                throw new InvalidOperationException("A retained search anchor was lost after observation.");
            if (!before.SequenceEqual(frozenText) ||
                !Enumerable.Range(0, before.Count).Select(before.DisplayIdentity).SequenceEqual(identities))
                throw new InvalidOperationException("An immutable snapshot changed after native destruction.");
            foreach (int row in Enumerable.Range(0, before.Count))
                foreach (var cell in before.GetCells(row).Span)
                    if (cell.Text is null) throw new InvalidOperationException("Lazy cells lost their owned storage.");
            Feed(terminal, "\u001b[2Jchanged");
            if (terminal.ReadAiScreenState() == observed)
                throw new InvalidOperationException("A real screen change kept the transferred observation.");
            if (!before.SequenceEqual(frozenText))
                throw new InvalidOperationException("A held snapshot changed after native mutation.");
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void ObserversSeeOnlyNewInput()
    {
        var terminal = new TerminalOutput(12, 100, 4);
        try
        {
            Feed(terminal, "prior");
            var observed = new StringBuilder();
            terminal.ReceiveObserver = update =>
            {
                if (update.Kind == TerminalReceiveEventKind.Character) observed.Append(update.Character.ToString());
            };
            Feed(terminal, "new");
            if (!terminal.UsesNativeCore || observed.ToString() != "new")
                throw new InvalidOperationException("Receive observation replayed old characters or omitted new input.");
            if (terminal.GetRows()[0] != "priornew")
                throw new InvalidOperationException("Receive observation lost terminal text.");
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void LegacyEncodingsUseNativeModels()
    {
        foreach (string id in TerminalEncodings.Identifiers)
        {
            var terminal = new TerminalOutput(20, 100, 4, receiveEncoding: id);
            try
            {
                terminal.Receive(TerminalReceiveSource.Data, "prompt\u001b[6n"u8);
                terminal.CompleteReceive();
                if (!terminal.UsesNativeCore || terminal.GetRows()[0] != "prompt" ||
                    !terminal.TakeReplies().Single().AsSpan().SequenceEqual("\u001b[1;7R"u8))
                    throw new InvalidOperationException("Native receive or VT reply failed for " + id + ".");
            }
            finally { terminal.ReleaseNativeState(); }
        }
    }

    private static void FragmentedReceiveSurvivesResizeAndEof()
    {
        var terminal = new TerminalOutput(20, 100, 4);
        try
        {
            terminal.Receive(TerminalReceiveSource.Data, [0xE3]);
            terminal.Receive(TerminalReceiveSource.StandardError, [0xF0, 0x9F]);
            terminal.Resize(16, 5);
            terminal.Receive(TerminalReceiveSource.Data, [0x81, 0x82]);
            terminal.Receive(TerminalReceiveSource.StandardError, [0x98, 0x80]);
            terminal.Receive(TerminalReceiveSource.Data, [0xF0, 0x9F]);
            terminal.CompleteReceive();
            if (terminal.GetRows()[0] != "あ😀�")
                throw new InvalidOperationException("Resize or EOF changed independent source decoding.");
        }
        finally { terminal.ReleaseNativeState(); }
    }


    private static void CommonShellControlsKeepTheNativePath()
    {
        var terminal = new TerminalOutput(40, 100, 4);
        try
        {
            Feed(terminal, "\u001b]0;shell title\a\u001b[?2004hprompt> ");
            if (!terminal.UsesNativeCore || !terminal.BracketedPaste || terminal.GetRows()[0] != "prompt> ")
                throw new InvalidOperationException("Common shell controls left the native path or lost paste mode.");
            Feed(terminal, "\u001b[?2004l");
            if (!terminal.UsesNativeCore || terminal.BracketedPaste)
                throw new InvalidOperationException("Native bracketed-paste reset was not published.");
            Feed(terminal, "\u001b[?2004h");
            if (!terminal.BracketedPaste)
                throw new InvalidOperationException("Bracketed-paste mode was not restored.");
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void Feed(TerminalOutput terminal, string text) =>
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text));

}
