using System.Text;
using System.Windows;
using System.Windows.Automation.Peers;
using System.Windows.Automation.Provider;
using System.Windows.Automation.Text;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static void CheckTerminalText()
    {
        static void Run(Action test)
        {
            long before = ApplicationResources.LayoutCache.Used;
            test();
            long retained = ApplicationResources.LayoutCache.Used - before;
            if (retained > 0)
                throw new InvalidOperationException($"{test.Method.Name} retained {retained} bytes of layout cache.");
            Console.WriteLine($"PASS {test.Method.Name}");
        }

        Run(CopyAndAutomationExcludePaintOnlyRows);
        Run(HeldRangesRestartAtTheNewTerminal);
        Run(NewTerminalDropsSelectionAndDrag);
        Run(PageEndpointsFollowRetainedRows);
        Run(PagesUseWholeRowsAcrossSoftWraps);
        Run(TextProviderNavigatesEmptyWrapContinuations);
        Run(CollapsedLineMovesToTheAdjacentBoundary);
        Run(CaretStaysCollapsedAcrossReflow);
        Run(SearchEndsInsideTheRequestedRow);
        Run(RepeatedSnapshotsKeepLineEndpoints);
        Run(WrapBoundariesRemainOrdered);
        Run(CaretInErasedSuffixKeepsItsColumn);
        Run(LineEndpointsSurviveWidthRoundTrips);
        Run(UnsuccessfulMovesPreserveTheRange);
        Run(HeightChangesKeepTheCaretOnItsEmptyRow);
        Run(CaretUsesTheActualWrapWidthBeforeAnEmptyRow);
        Run(CaretKeepsItsSideOfAnEarlyWrap);
        Run(RetainedUnitsExcludeAppendedText);
        Run(EmptyWrapCaretsSurviveWidthRoundTrips);
        Run(DocumentEndpointsIncludeEmptyContinuations);
        Run(CopiedLineEndpointsSurviveReflow);
        Run(LineEndpointFollowsARepopulatedContinuation);
        Run(SelectedEmptyRowsSurviveReflow);
        Run(EmptyRowSelectionTracksEditsBeforeTheWrap);
        Run(FillingAnEmptyContinuationKeepsTheSelectionBeforeItsFirstSpace);
        Run(SelectedBreakFollowsAnExpandedTab);
        Run(SelectedBreakTracksEditsToThePrecedingLine);
        Run(SelectionTracksCellsAfterPrefixEdits);
        Run(ShorteningRowsInvalidatesStaleSelectionEndpoints);
        Run(DraggingStopsWhenEitherBoundaryIsLost);
        Run(DragFromFormatOnlyRowSurvivesRefresh);
        Run(DragFromAnEmptyRowTracksItsHardBreak);
        Run(DragAndAutomationFollowAnEmptyRowJoinedBeforeReflow);
        Run(BrowsingPaneFollowsAnEmptyRowJoinedBeforeReflow);
        Run(ReturningToTheDragStartDoesNotRestoreTheOriginalBreak);
        Run(DragFromPaintOnlyRowTracksTheOriginalTextEnd);
        Run(DragToPaintOnlyRowsExcludesTrailingMarks);
        Run(DragAcrossSoftWrapExcludesBoundaryMarks);
        Run(SelectionSurvivesMarksInsideWideCells);
        Run(CaretStaysOnTheSecondCellOfWideGlyphs);
        Run(CaretInErasedEarlyWrapGap);
        Run(CaretFollowsMarksWhenAWrapDisappears);
        Run(CaretKeepsTheOutgoingSideOfAnEmptyWrap);
        Run(SelectionTracksFilledEarlyWrapMargins);
        Run(SelectionTracksEditedWideWraps);
        Run(SelectionFollowsShortenedWrap);
        Run(LaterResizesDoNotChangeQueuedSelections);
        Run(AlternateResizeKeepsOnlySurvivingCells);
        Run(ReplacingClippedAlternateCellsDoesNotRestoreSelection);
        Run(AlternateClipSurvivesBatchedPageSwitches);
        Run(SplitWideGlyphClipsAtItsFirstCell);
        Run(AlternateClipKeepsOnlyMarksOnSurvivingBoundaries);
        Run(AlternateResizeCollapsesAtTheLastSurvivingRow);
        Run(DeletedLineFollowsTheLastSurvivingInput);
        Run(DeletedLineKeepsTheCaretAfterSurvivingInput);
        Run(DeletedContinuationKeepsTheCaretOnItsLogicalLine);
        Run(DeletedBreakFollowsTheShiftedPredecessor);
        Run(BreakReplacedByWrapKeepsItsLinePosition);
        Run(RecreatedBreakDoesNotRecoverTheSelection);
        Run(WideningAGlyphRetiresTheOriginalBreak);
        Run(DeletedRangeStartKeepsFollowingLinesReadable);
        Run(DeletedContinuationDoesNotSelectItsReplacement);
        Run(DeletedTailCannotBeReselectedByNewInput);
        Run(SelectionCannotSpanAReplacedContinuation);
        Run(SelectionCannotSpanAReplacedHardLine);
        Run(SelectionCannotFollowRetypedTabsOrMarks);
        Run(SelectionFollowsShiftedText);
        Run(ShiftedSelectionFollowsLineChanges);
        Run(SelectionFollowsTextShiftedBeforeLineSplit);
        Run(InsertedBreakCollapsesAtShiftedStart);
        Run(SelectionSurvivesDeletionOfFormerRow);
        Run(SelectionFollowsShiftedLayoutGaps);
        Run(ShiftedSelectionKeepsGapOrder);
        Run(TabInExistingGapRefreshesSelection);
        Run(ShiftedSelectionIncludesTheHardBreak);
        Run(AlternateClipKeepsShiftedElements);
        Run(AlternateClipDistinguishesRestoredColumns);
        Run(AlternateClipCollapsesAfterShiftedPrefix);
        Run(SelectionCannotSpanARetypedCell);
        Run(SelectionCannotKeepPartOfAnExtendedGlyph);
        Run(PartialGlyphMatchTracksItsWholeGlyph);
        Run(PartialGlyphEndpointsSurviveReflow);
        Run(SelectedBreakFollowsTheFinalFragment);
        Run(ClippedSelectionUsesTheVisibleEnd);
        Run(ClippedSelectionStopsBeforeNewFormatMarks);
        Run(ClippedSuffixKeepsTheShiftedGapBoundary);
        Run(OverwrittenSelectionDoesNotFollowAnUnrelatedCut);
        Run(OverwrittenSelectionFollowsItsShiftedPredecessor);
        Run(OverwrittenSelectionFollowsThePrefixAcrossWraps);
        Run(OverwrittenSelectionFollowsTheCurrentGraphemeEnd);
        Run(ErasedMarksCollapseClonesAfterTheSurvivingInput);
        Run(LostMatchUsesTheNearestGraphemeBoundary);
        Run(OverwrittenSelectionFollowsAWidenedGlyphAcrossAWrap);
        Run(WidenedGlyphReplacesTheHardBreakBeforeSelection);
        Run(RecreatedBreakStillFollowsTheWidenedGlyph);
        Run(InsertingALineKeepsAnUnrelatedWidenedGlyphOutOfThePrefix);
        Run(AlternateClipDistinguishesWideningFromShifting);
        Run(OverwrittenSelectionFollowsAWidenedGlyphAcrossASplit);
        Run(SelectionRetiredByReflowOfALongLine);
        Run(OverwrittenSelectionSkipsLayoutGaps);
        Run(EvictedLineStaysCollapsedWhenMoved);
        Run(OverwrittenSelectionSurvivedTheCut);
        Run(AlternateClipFollowsTheCutThatRemovedTheSelection);
        Run(OverwrittenSelectionPrecedesASurvivingMark);
        Run(IndistinguishableEditsCollapseAtTheClippedEnd);
        Run(SelectionCannotSpanADeletedFragmentAfterSplit);
        Run(AlternateClipUsesTheGlyphAtResizeTime);
        Run(ShiftedContinuationsKeepTheirOwnCells);
        Run(SelectionTracksEditsBetweenResizes);
        Run(SelectionTracksOneReflowOnReturnFromAlternate);
        Run(SelectionDistinguishesMarksInsideAndAfterWideGlyphs);
        Run(SelectionKeepsMarksOnTheIncomingRow);
        Run(SelectionAfterRetiringEditedWraps);
        Run(SelectionDistinguishesRetiredFormatMarks);
        Run(NewlyReceivedMarksCannotInheritARetiredSelection);
        Run(ReplacingWideGlyphUpdatesCaretAffinity);
        Run(SelectionSurvivesEditedPrefixRetirement);
        Run(SelectionKeepsMarksAtWrapBoundaries);
        Run(SelectionExcludesNewMarksAtEitherEdge);
        Run(CaretFollowsAnExpandedTab);
        Run(CaretBeyondTheMarginStaysAfterTheText);
        Run(DocumentExpansionIncludesEmptyWraps);
        Run(ReceivedBlankLinesReplaceDisplayOnlyRows);
        Run(SelectionEndsAtTheOriginalTextBoundary);
        Run(SelectionEndsBeforeEmptyWrapContinuations);
        Run(SelectionSurvivesSkippedReflowSnapshots);
        Run(SelectionOmitsErasedWrapPadding);
        Run(SelectionOmitsGapsBeforeErasedContinuations);
        Run(ReusingAnErasedWrapRestoresTheCopiedGap);
        Run(WideMarginEraseLeavesNoCopyText);
        Run(SelectionKeepsExpandedTabAcrossReflow);
        Run(SelectionKeepsSplitTabWhenItRejoins);
        Run(SelectionKeepsTabSuffixAfterPrefixRetires);
        Run(ReflowPaintDoesNotChangeCopiedInput);
        Run(TextProviderKeepsLogicalTextAndSurvivingRanges);
        Run(TextProviderMovesByPinnedUnicodeCharacters);
    }

    private static void CaretInErasedEarlyWrapGap()
    {
        CheckCaretAcrossReflow(4, "ABC界\x1b[1;2H\x1b[J\x1b[1;4H");
        CheckCaretAcrossReflow(3, "AB界界\x1b[1;2H\x1b[J\x1b[1;3H");
    }

    private static void TextProviderKeepsLogicalTextAndSurvivingRanges() =>
        WithTerminal(6, 3, TextProviderKeepsLogicalTextAndSurvivingRanges);

    private static void WithTerminal(int columns, int rows, Action<TerminalOutput> check)
    {
        var terminal = new TerminalOutput(columns, retainedRowLimit: 100, screenRows: rows);
        try { check(terminal); }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void RestoreErasedWrapCursor(TerminalOutput terminal, string color)
    {
        terminal.Receive(TerminalReceiveSource.Data,
            Encoding.UTF8.GetBytes($"AAAAAAA\x1b[2;1H{color}\x1b[J\x1b[3;2H\x1b[s\x1b[H"));
        foreach (int width in new[] { 8, 2, 7, 3 }) terminal.Resize(width, 6);
        terminal.Receive(TerminalReceiveSource.Data, "\x1b[u"u8);
    }

    private static (TerminalSurface Surface, ITextProvider Provider) CreateTextProvider(TerminalSnapshot snapshot)
    {
        var surface = new TerminalSurface();
        surface.SetSnapshot(snapshot);
        return (surface, (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface));
    }

    private const int TextProviderWidth = 320;
    private const int TextProviderHeight = 240;

    private static (TerminalSurface Surface, ITextProvider Provider) LayoutTextProvider(TerminalOutput terminal)
    {
        var (surface, provider) = CreateTextProvider(terminal.GetRows());
        ArrangeTextViewport(surface, TextProviderHeight);
        // Text navigation needs measured cells and scrolling. Release the initial
        // WPF drawings so detached viewports do not fill the shared layout cache.
        surface.SetPresentationEnabled(false);
        return (surface, provider);
    }

    private static (TerminalSurface Surface, ITextProvider Provider) LayoutPagedTextProvider(
        TerminalOutput terminal, int retainedRows, int pageRows)
    {
        var (surface, provider) = LayoutTextProvider(terminal);
        double rowHeight = surface.ExtentHeight / retainedRows;
        // Leave a partial row so the page must count only whole rows.
        ArrangeTextViewport(surface, rowHeight * (pageRows + 0.5));
        return (surface, provider);
    }

    private static void ArrangeTextViewport(TerminalSurface surface, double height)
    {
        var size = new Size(TextProviderWidth, height);
        surface.Scroller.Measure(size);
        surface.Scroller.Arrange(new Rect(size));
        surface.Scroller.UpdateLayout();
    }

    private static (TerminalSurface Surface, ITextProvider Provider, ITextRangeProvider Held)
        LayoutWithCaret(TerminalOutput terminal)
    {
        var (surface, provider) = LayoutTextProvider(terminal);
        return (surface, provider, provider.GetSelection().Single());
    }

    private static void HeldRangesRestartAtTheNewTerminal()
    {
        WithTerminal(4, 3, previous =>
        {
            previous.Receive(TerminalReceiveSource.Data, "ABCDEFGHI"u8);
            var (surface, provider) = LayoutTextProvider(previous);
            var held = provider.DocumentRange.FindText("I", false, false)!;
            var clone = held.Clone();
            WithTerminal(4, 3, current =>
            {
                current.Receive(TerminalReceiveSource.Data, "XYZ"u8);
                surface.UpdateSnapshotPosition(current.GetRows());
                foreach (var range in new[] { held, clone })
                {
                    if (range.GetText(-1) != "" ||
                        range.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Character, 1) != 1 ||
                        range.GetText(-1) != "X")
                        throw new InvalidOperationException("A held range skipped the first character of the new terminal.");
                }
            });
        });
    }

    private static void NewTerminalDropsSelectionAndDrag()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (bool extended in new[] { true, false })
        WithTerminal(4, 3, previous =>
        {
            var text = Encoding.UTF8.GetBytes(page + "ABCDEFGHI");
            previous.Receive(TerminalReceiveSource.Data, text);
            var (surface, provider) = LayoutTextProvider(previous);
            surface.BeginSelectionDrag(PointAtTextBoundary(surface, 1, 1));
            if (extended)
            {
                surface.ExtendSelectionDrag(PointAtTextBoundary(surface, 1, 2));
                CheckDragSelection(surface, provider, "F");
            }
            var held = provider.DocumentRange.FindText("F", false, false)!;
            WithTerminal(4, 3, current =>
            {
                current.Receive(TerminalReceiveSource.Data, text);
                surface.UpdateSnapshotPosition(current.GetRows());
                if (surface.ExtendSelectionDrag(PointAtTextBoundary(surface, 1, 3)))
                    throw new InvalidOperationException("A drag continued on a new terminal with identical text.");
                CheckDragSelection(surface, provider, null);
                Equal(held.GetText(-1), "");
            });
        });
    }

    private static void RetainedUnitsExcludeAppendedText()
    {
        foreach (string update in new[] { "Z", "\r\nZ", "\x1b[2;1HZ" })
        WithTerminal(4, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCDE\x1b[1;2H\x1b[J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var character = provider.DocumentRange.Clone();
            character.ExpandToEnclosingUnit(TextUnit.Character);
            var line = provider.DocumentRange.Clone();
            line.ExpandToEnclosingUnit(TextUnit.Line);
            var endpoint = character.Clone();
            endpoint.MoveEndpointByRange(TextPatternRangeEndpoint.End, character, TextPatternRangeEndpoint.Start);
            if (endpoint.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Character, 1) != 1)
                throw new InvalidOperationException("Could not cover the first character.");
            var found = provider.DocumentRange.FindText("A", false, false)!;
            character.Select();
            var ranges = new[] { character, endpoint, line, found, provider.GetSelection().Single() };
            foreach (var range in ranges) Equal(range.GetText(-1), "A");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(update));
            surface.SetSnapshot(terminal.GetRows());
            foreach (var range in ranges) Equal(range.GetText(-1), "A");
            Equal(provider.GetSelection().Single().GetText(-1), "A");
        });
    }

    private static void EmptyWrapCaretsSurviveWidthRoundTrips()
    {
        foreach (int[] widths in new int[][] { [4, 3], [2, 3], [8, 2, 7, 3] })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2;1H\x1b[J"u8);
            var (surface, provider, held) = LayoutWithCaret(terminal);
            var empty = provider.GetVisibleRanges().Skip(1).ToArray();
            foreach (int width in widths)
            {
                terminal.Resize(width, 6);
                if (intermediate || width == widths[^1]) surface.SetSnapshot(terminal.GetRows());
            }
            var current = provider.GetSelection().Single();
            var restored = provider.GetVisibleRanges().Skip(1).ToArray();
            if (!held.Compare(current) || empty.Length != 2 || restored.Length != empty.Length ||
                !empty[0].Compare(restored[0]) || !empty[1].Compare(restored[1]))
                throw new InvalidOperationException($"Lost the empty row across {string.Join(",", widths)}, intermediate={intermediate}.");
        });
    }

    private const string WrappedText = "ABCDEF";
    private static readonly string[] ErasedContinuationInputs = ["AAAAAAA\x1b[2;1H\x1b[J", "AAAAAAA\x1b[2J"];
    private static readonly string[] LineEndpointInputs = [WrappedText, .. ErasedContinuationInputs];

    private static ITextRangeProvider FirstLine(ITextProvider provider)
    {
        var line = provider.DocumentRange;
        line.ExpandToEnclosingUnit(TextUnit.Line);
        return line;
    }

    private static (TerminalSurface Surface, ITextProvider Provider, ITextRangeProvider Line)
        LayoutWithFirstLine(TerminalOutput terminal, string input)
    {
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
        var (surface, provider) = LayoutTextProvider(terminal);
        return (surface, provider, FirstLine(provider));
    }

    private static void DocumentEndpointsIncludeEmptyContinuations()
    {
        const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
        foreach (string input in ErasedContinuationInputs)
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var document = provider.DocumentRange;
            foreach (var unit in new[] { TextUnit.Document, TextUnit.Format })
            {
                var range = document.Clone();
                range.MoveEndpointByRange(end, range, start);
                if (range.MoveEndpointByUnit(end, unit, 1) != 1 || !range.Compare(document) ||
                    range.MoveEndpointByUnit(end, TextUnit.Line, 1) != 0)
                    throw new InvalidOperationException($"{unit} skipped the last empty row.");
                range.MoveEndpointByRange(start, range, end);
                if (range.MoveEndpointByUnit(start, unit, -1) != -1 || !range.Compare(document) ||
                    range.MoveEndpointByUnit(start, unit, -1) != 0)
                    throw new InvalidOperationException($"{unit} skipped the first row.");
            }
        });
    }

    private static void CopiedLineEndpointsSurviveReflow()
    {
        const TextPatternRangeEndpoint end = TextPatternRangeEndpoint.End;
        foreach (string input in LineEndpointInputs)
        WithTerminal(3, 6, terminal =>
        {
            var (surface, provider, first) = LayoutWithFirstLine(terminal, input);
            terminal.Resize(8, 6);
            surface.SetSnapshot(terminal.GetRows());
            var copy = provider.DocumentRange;
            copy.MoveEndpointByRange(end, first, end);
            if (!copy.Compare(first)) throw new InvalidOperationException("Endpoint copy changed the range.");
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (!copy.Compare(first) || copy.MoveEndpointByUnit(end, TextUnit.Line, 1) != 1 ||
                first.MoveEndpointByUnit(end, TextUnit.Line, 1) != 1 || !copy.Compare(first))
                throw new InvalidOperationException("Copied endpoint lost its side of the wrap.");
            if (input == WrappedText) Equal(copy.GetText(-1), input);
        });
    }

    private static void LineEndpointFollowsARepopulatedContinuation()
    {
        foreach (int width in new[] { 4, 6, 8 })
        foreach (bool notify in new[] { true, false })
        WithTerminal(3, 6, terminal =>
        {
            var (surface, provider, held) = LayoutWithFirstLine(terminal, "AAAAAAA\x1b[2;1H\x1b[J");
            terminal.Receive(TerminalReceiveSource.Data, "X"u8);
            if (notify) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            var current = FirstLine(provider);
            if (!held.Compare(current) || held.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Line, 1) != 1)
                throw new InvalidOperationException($"Lost the boundary before X via {width}, notify={notify}.");
            Equal(held.GetText(-1), "AAAX");
        });
    }

    private static void EmptyRowSelectionTracksEditsBeforeTheWrap()
    {
        foreach (bool notify in new[] { false, true })
        foreach (int row in new[] { 1, 2 })
        foreach (int column in new[] { 3, 2, 1 })
        WithTerminal(3, 6, terminal =>
        {
            string input = new string('A', row * 3 + 1) + "\x1b[2;1H\x1b[J";
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var held = provider.GetVisibleRanges()[row];
            held.Select();
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"\x1b[1;{column}H\x1b[K\x1b[2;1H"));
            if (notify) surface.SetSnapshot(terminal.GetRows());
            foreach (int width in new[] { 4, 3 })
            {
                terminal.Resize(width, 6);
                surface.SetSnapshot(terminal.GetRows());
            }
            var expected = provider.GetVisibleRanges()[row];
            foreach (var range in new[] { held, provider.GetSelection().Single() })
            {
                if (!range.Compare(expected) || range.Clone().Move(TextUnit.Line, -row) != -row)
                    throw new InvalidOperationException($"Lost empty row {row} after erasing from column {column}, notify={notify}.");
                range.ExpandToEnclosingUnit(TextUnit.Line);
                Equal(range.GetText(-1), "");
            }
        });
    }

    private static void FillingAnEmptyContinuationKeepsTheSelectionBeforeItsFirstSpace()
    {
        foreach (bool notify in new[] { true, false })
        foreach (string input in new[] { " Z", "  Z" })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCD\x1b[1;2H\x1b[J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var held = provider.GetVisibleRanges()[1];
            held.Select();
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[2;1H" + input));
            if (notify) surface.SetSnapshot(terminal.GetRows());
            ResizeRoundTrip(terminal, surface, 4, true, width =>
            {
                foreach (var range in new[] { held, provider.GetSelection().Single() })
                {
                    var prefix = provider.DocumentRange;
                    prefix.MoveEndpointByRange(TextPatternRangeEndpoint.End, range, TextPatternRangeEndpoint.Start);
                    Equal(prefix.GetText(-1), "A  ");
                    var next = range.Clone();
                    next.ExpandToEnclosingUnit(TextUnit.Character);
                    Equal(next.GetText(-1), " ");
                }
            });
        });
    }

    private static void ResizeRoundTrip(TerminalOutput terminal, TerminalSurface surface,
        int via, bool intermediate, Action<int>? check = null)
    {
        var original = surface.Snapshot!;
        foreach (int width in new[] { via, original.Columns })
        {
            terminal.Resize(width, original.ScreenRows);
            if (!intermediate && width == via) continue;
            surface.SetSnapshot(terminal.GetRows());
            check?.Invoke(width);
        }
    }

    private static void CaretFollowsAnExpandedTab()
    {
        foreach (int columns in new[] { 4, 8, 10 })
        foreach (string input in new[] { "A\t", "ABC\t", "A\t\t", "A　\t", "\t", "A\t\x1b[1D", "A\t\x1b[2D" })
            CheckCaretAcrossReflow(columns, input);
    }

    private static void CaretStaysOnTheSecondCellOfWideGlyphs()
    {
        foreach (string input in new[] { "界A\x1b[1;2H", "AB界D\x1b[1;4H", "AB界\ufeffD\x1b[1;4H",
            "ABC界DEF\x1b[1;5H", "界XYZ\x1b[1;2H\ufeff" })
            CheckCaretAcrossReflow(8, input);
    }

    private static void ReplacingWideGlyphUpdatesCaretAffinity()
    {
        foreach (var (before, after, column) in new[]
        {
            ("界A", "XY", 2), ("XYA", "界", 2),
            ("XYAB", "界\ufeff", 3), ("界\ufeffAB", "XY", 3)
        })
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(8, 6, terminal =>
        {
            string move = $"\x1b[1;{column}H";
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(before + move));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[H" + after + move));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            ResizeRoundTrip(terminal, surface, 2, true, width =>
            {
                CheckCaret(held, provider, $"after writing {after} at width {width}");
            });
        });
    }

    private static void CaretKeepsTheOutgoingSideOfAnEmptyWrap()
    {
        foreach (var (width, input, final) in new[]
        {
            (2, "ABC界\x1b[1;2H\x1b[J\x1b[2;2H", 3),
            (4, "ABCDEFG界\x1b[2;1H\x1b[J\x1b[2;4H", 7)
        })
        WithTerminal(width, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Resize(final, 6);
            surface.SetSnapshot(terminal.GetRows());
            CheckCaret(held, provider, $"after widening an empty wrap from {width} to {final}");
        });
    }

    private static void CaretFollowsMarksWhenAWrapDisappears()
    {
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                "ABC界\x1b[2;1H" + marks + "\x1b[1;4H"));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Resize(5, 6);
            surface.SetSnapshot(terminal.GetRows());
            CheckCaret(held, provider, "after joining a wrap with leading marks");
            held.ExpandToEnclosingUnit(TextUnit.Character);
            Equal(held.GetText(-1), "界");
        });
    }

    private static void CheckCaretAcrossReflow(int columns, string input)
    {
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(columns, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            ResizeRoundTrip(terminal, surface, 2, intermediate, width =>
            {
                CheckCaret(held, provider, $"after {input} at {columns} -> {width}, intermediate={intermediate}");
            });
        });
    }

    private static void CheckCaret(ITextRangeProvider held, ITextProvider provider, string context)
    {
        var live = provider.GetSelection().Single();
        if (!held.Compare(live)) throw new InvalidOperationException($"Caret position changed {context}.");
        var heldLine = held.Clone();
        var liveLine = live.Clone();
        heldLine.ExpandToEnclosingUnit(TextUnit.Line);
        liveLine.ExpandToEnclosingUnit(TextUnit.Line);
        if (!heldLine.Compare(liveLine)) throw new InvalidOperationException($"Caret reads a different line {context}.");
    }

    private static void CaretBeyondTheMarginStaysAfterTheText()
    {
        foreach (var (input, width) in new[] { ("AAA\x1b[1;6H", 3), ("A\t\x1b[1C", 4) })
        WithTerminal(10, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            ResizeRoundTrip(terminal, surface, width, true, _ =>
            {
                var live = provider.GetSelection().Single();
                if (!held.Compare(live) ||
                    live.CompareEndpoints(TextPatternRangeEndpoint.Start, provider.DocumentRange, TextPatternRangeEndpoint.End) != 0)
                    throw new InvalidOperationException("A clamped cursor moved the caret into the last character.");
            });
        });
    }

    private static void SelectedBreakFollowsAnExpandedTab()
    {
        foreach (bool intermediate in new[] { true, false })
        foreach (string text in new[] { "\n", "\nX" })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "A\t\r\nX", text);
            ResizeRoundTrip(terminal, surface, 2, intermediate, _ => selection.CheckMatch(text));
        });
    }

    private static void ShorteningRowsInvalidatesStaleSelectionEndpoints()
    {
        foreach (string erase in new[] { "\x1b[1;3H\x1b[K", "\x1b[H\x1b[2K" })
        WithTerminal(8, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "界ABCDEF\r\nX"u8);
            var (surface, _) = LayoutTextProvider(terminal);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(erase));
            var shortened = terminal.GetRows();
            surface.SetSnapshot(shortened);
            // The drag started before the first row was shortened.
            var stale = new TerminalMatch(0, 6, 1, 1);
            surface.AutomationSelect(stale);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;1H語"u8);
            var updated = terminal.GetRows();
            surface.SetSnapshot(updated);
            if (surface.Selection != null) throw new InvalidOperationException("Stale drag survived an erase.");
            foreach (var match in new[] { stale, new TerminalMatch(0, 0, 0, 6), new TerminalMatch(0, -1, 1, 1),
                new TerminalMatch(0, 0, 1, -1), new TerminalMatch(1, 1, 1, 0) })
                if (updated.MapMatchFrom(shortened, match) != null)
                    throw new InvalidOperationException($"Invalid range survived an edit: {match}.");
        });
    }

    private static void SelectionSurvivesMarksInsideWideCells()
    {
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        foreach (string query in new[] { "XYZ", "界", marks, "界" + marks, marks + "X" })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "界XYZ\x1b[1;2H" + marks, query);
            ResizeRoundTrip(terminal, surface, 2, true, _ => selection.CheckMatch(query));
        });
    }

    private static (TerminalSurface Surface, SelectionCheck Selection) SelectAndEditPrefix(
        TerminalOutput terminal, string edit, bool intermediate, string query, bool backward = false)
    {
        var (surface, provider) = LayoutTextProvider(terminal);
        var selection = new SelectionCheck(surface, provider, query, backward);
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
        if (intermediate) surface.SetSnapshot(terminal.GetRows());
        return (surface, selection);
    }

    private static void AdvanceHistory(TerminalOutput terminal, int lines) =>
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Concat(Enumerable.Repeat("\u001bEX", lines))));

    private static void AdvanceHistoryAndReflow(TerminalOutput terminal, TerminalSurface surface, int lines, int width)
    {
        AdvanceHistory(terminal, lines);
        terminal.Resize(width, surface.Snapshot!.ScreenRows);
        surface.SetSnapshot(terminal.GetRows());
    }

    private static void SelectionFollowsShortenedWrap()
    {
        foreach (string suffix in new[] { "ZZ", "Z" })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "AB界界" + suffix, "Z");
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;3HY界"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            ResizeRoundTrip(terminal, surface, 8, true, _ =>
            {
                Equal(selection.Document, "ABY界" + suffix);
                selection.CheckMatch("Z");
            });
        });
    }

    private static void LaterResizesDoNotChangeQueuedSelections()
    {
        WithTerminal(8, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCD"u8);
            var before = terminal.GetRows();
            var (surface, provider) = CreateTextProvider(before);
            var selection = new SelectionCheck(surface, provider, "B");
            terminal.Receive(TerminalReceiveSource.Data, "EF"u8);
            var queued = terminal.GetRows();
            var match = new TerminalMatch(0, 1, 0, 2);
            foreach (int width in new[] { 8, 4, 8 })
            {
                terminal.Resize(width, 6);
                if (queued.MapMatchFrom(before, match) != match)
                    throw new InvalidOperationException($"Queued selection changed at width {width}.");
            }
            surface.SetSnapshot(queued);
            selection.CheckMatch("B");
        });
    }

    private static void AlternateResizeKeepsOnlySurvivingCells()
    {
        // A null prefix means the original selection survives.
        foreach (var (width, query, prefix) in new[]
        {
            (2, "XY", (string?)null), (2, "C", "AB"), (2, "D", "AB"), (2, "CD", "AB"),
            (3, "XY", null), (3, "C", null), (3, "D", "ABC"), (3, "CD", "AB"),
            (5, "XY", null), (5, "D", null), (5, "CD", null),
            (6, "XY", null), (6, "D", null), (6, "CD", null),
        })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hABCDXY", query);
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, prefix == null, prefix);
        });
    }

    private static void ReplacingClippedAlternateCellsDoesNotRestoreSelection() =>
        CheckReplacedAlternateSuffix(4, 2, "ABCD", ["CD", "XY", "XD"],
            [("B", true), ("AB", true), ("CD", false), ("D", false)]);

    private static void SplitWideGlyphClipsAtItsFirstCell() =>
        CheckReplacedAlternateSuffix(6, 3, "AB界Z", ["界", "XY"],
            [("B", true), ("AB", true), ("界", false), ("Z", false)]);

    private static void CheckReplacedAlternateSuffix(int width, int cut, string input,
        string[] replacements, (string Query, bool Survives)[] cases)
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (string replacement in replacements)
        foreach (var (query, survives) in cases)
        WithTerminal(width, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47h" + input, query);
            terminal.Resize(cut, 6);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 6);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[1;3H" + replacement));
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, survives, "AB");
        });
    }

    private static void AlternateClipSurvivesBatchedPageSwitches()
    {
        var switches = "\x1b[?47h\x1b[?47l"u8.ToArray();
        foreach (int cut in Enumerable.Range(1, switches.Length))
        foreach (var (query, survives) in new[] { ("AB", true), ("CD", false), ("D", false) })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hABCD", query);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47l"u8);
            terminal.Resize(2, 6);
            terminal.Receive(TerminalReceiveSource.Data, switches.AsSpan(0, cut));
            if (cut < switches.Length) terminal.Receive(TerminalReceiveSource.Data, switches.AsSpan(cut));
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47h\x1b[1;3HCD"u8);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, survives, "AB");
        });
    }

    private static void AlternateClipKeepsOnlyMarksOnSurvivingBoundaries()
    {
        foreach (int limit in new[] { 3, 2, 4 })
        foreach (bool intermediate in new[] { false, true })
        foreach (string marks in new[] { "\uFEFF", "\uFEFF\uFEFF" })
        WithTerminal(6, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hAB界X\x1b[1;4H" + marks, marks);
            terminal.Resize(limit, 6);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(6, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(marks, limit >= 3, "AB");
        });
    }

    private static void AlternateResizeCollapsesAtTheLastSurvivingRow()
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (string query in new[] { "CC", "DD" })
        foreach (bool extendPrevious in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hAA\r\nBB\r\nCC\r\nDD", query);
            terminal.Resize(4, 2);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(4, 6);
            if (extendPrevious) terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;3HZZZ"u8);
            else terminal.Receive(TerminalReceiveSource.Data, "\x1b[3;1HXX\r\nYY"u8);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, extendPrevious ? "AA\nBBZZZ" : "AA\nBB\nXX\nYY");
            selection.CheckRetired("AA\nBB");
        });
    }

    private static void DeletedLineFollowsTheLastSurvivingInput()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (var (initial, width) in new[] { (4, 4), (4, 8), (8, 8) })
        foreach (string query in new[] { "CC", "\nCC" })
        foreach (var (edit, prefix) in new[]
        {
            ("", "AA\nBB"),
            ("\x1b[2;1H\x1b[2@", "AA\n  BB"),
            ("\x1b[2;1H\x1b[@\x1b[2;4HZ", "AA\n BB"),
            ("\x1b[2;1HXX", "AA"),
            ("\x1b[2;1H\x1b[2KBB", "AA"),
            ("\x1b[2;1H\x1b[2K", "AA"),
            ("\x1b[H\x1b[@\x1b[2;1HXX", " AA"),
        })
        WithTerminal(initial, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "AA\r\nBB\r\nCC\r\nDD", query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit + "\x1b[3;1H\x1b[M"));
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired(prefix);
        });
    }

    private static void DeletedLineKeepsTheCaretAfterSurvivingInput()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (int width in new[] { 8, 4 })
        foreach (var (middle, edit, prefix) in new[]
        {
            ("BB", "\x1b[2;1HXX", "AA"),
            ("", "", "AA"),
            ("BB", "\x1b[H\x1b[@\x1b[2;1HXX", " AA"),
            ("BB", "\x1b[2;3HXX", "AA\nBB"),
        })
        WithTerminal(8, 6, terminal =>
        {
            var input = page + "AA\r\n" + middle + "\r\nCC\r\nDD";
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            CheckRangeAndCaretAfterDeletion(terminal, "CC", edit + "\x1b[3;1H\x1b[M", width, prefix);
        });
    }

    private static void DeletedContinuationKeepsTheCaretOnItsLogicalLine()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (int width in new[] { 4, 8 })
        foreach (var (line, query, edit, prefix) in new[]
        {
            ("ABCDEFG", "E", "\x1b[3;1H\x1b[M", "P\nABCD"),
            ("ABCDEFG", "G", "\x1b[2;4HX\x1b[3;1H\x1b[M", "P\nABC"),
            ("ABCDEFGHIJ", "I", "\x1b[3;1H\x1b[2M", "P\nABCD"),
            ("ABCDEFG", "E", "\x1b[2;1HWXYZ\x1b[3;1H\x1b[M", "P\nWXYZ"),
            ("ABCDEFGHIJ", "I", "\x1b[2;1HWXYZ\x1b[3;1H\x1b[2M", "P\nWXYZ"),
            ("ABCDEFG\r\nK", "K", "\x1b[2;1HWXYZ123\x1b[4;1H\x1b[M", "P"),
            ("ABCDEFG", "E", "\x1b[2;1H\x1b[2M", "P"),
        })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(page + "P\r\n" + line + "\r\nQ"));
            CheckRangeAndCaretAfterDeletion(terminal, query, edit, width, prefix);
        });
    }

    private static void CheckRangeAndCaretAfterDeletion(TerminalOutput terminal, string query, string edit,
        int width, string prefix)
    {
        const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
        var (surface, provider) = LayoutTextProvider(terminal);
        var range = provider.DocumentRange.FindText(query, false, false)!;
        var caret = range.Clone();
        caret.MoveEndpointByRange(end, caret, start);
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
        if (width != surface.Snapshot!.Columns) terminal.Resize(width, surface.Snapshot.ScreenRows);
        surface.SetSnapshot(terminal.GetRows());
        var expected = provider.DocumentRange.FindText(prefix, false, false)!;
        foreach (var held in new[] { range, caret })
        {
            if (held.CompareEndpoints(start, expected, end) != 0 || held.CompareEndpoints(end, expected, end) != 0)
                throw new InvalidOperationException($"After deleting [{query}], the {(held == caret ? "caret" : "range")} did not follow [{prefix}].");
            Equal(held.GetText(-1), "");
        }
    }

    private static void DeletedBreakFollowsTheShiftedPredecessor()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (int width in new[] { 8, 4 })
        foreach (string query in new[] { "\nCD", "\n" })
        foreach (var (edit, prefix) in new[]
        {
            ("\x1b[H\x1b[@", " AB"),
            ("\x1b[H\x1b[@\x1b[4GZ", " AB"),
            ("\x1b[H\x1b[P", "B"),
        })
        WithTerminal(8, 4, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "AB\r\nCD\r\nEF", query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit + "\x1b[2;1H\x1b[M"));
            if (width != 8) terminal.Resize(width, 4);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired(prefix);
        });
    }

    private static void BreakReplacedByWrapKeepsItsLinePosition()
    {
        foreach (var (page, width) in new[] { ("", 4), ("\x1b[?47h", 4), ("", 3), ("", 8) })
        foreach (string query in new[] { "\nCD", "\n" })
        foreach (var (line, replacement, prefix) in new[]
        {
            ("AB", "WXYZQ", "P\nWX"),
            ("ABCD", "WXYZQ", "P\nWXYZ"),
            ("A", "😀YZQ", "P\n"),
        })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "P\r\n" + line + "\r\nCD", query, backward: true);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[2;1H" + replacement));
            if (width != 4) terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "P\n" + replacement + "D");
            selection.CheckRetired(prefix);
        });
    }

    private static void RecreatedBreakDoesNotRecoverTheSelection()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (int width in new[] { 4, 8 })
        foreach (string query in new[] { "\n", "D\nE" })
        WithTerminal(4, 3, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "ABCD\r\nEF", query);
            // Redraw the same margin cells, wrapping onto E, then restore
            // the break without displaying the joined line.
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;4HDE\x1b[H\r\n"u8);
            if (width != 4) terminal.Resize(width, 3);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "ABCD\nEF");
            selection.CheckRetired(query == "\n" ? "ABCD" : "ABC");
        });
    }

    private static void WideningAGlyphRetiresTheOriginalBreak()
    {
        foreach (bool archived in new[] { false, true })
        foreach (bool intermediate in new[] { false, true })
        foreach (bool restore in new[] { false, true })
        WithTerminal(4, 2, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\r\nBCDE", "\n");
            var (drag, provider) = LayoutTextProvider(terminal);
            drag.BeginSelectionDrag(PointAtRowStart(drag, 0));
            void Refresh()
            {
                var snapshot = terminal.GetRows();
                surface.SetSnapshot(snapshot);
                drag.SetSnapshot(snapshot);
            }
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[Habc❤"u8);
            if (archived) terminal.Resize(4, 1);
            terminal.Receive(TerminalReceiveSource.Data, "\ufe0f"u8);
            if (intermediate)
            {
                Refresh();
                Equal(selection.Document, "abc❤️DE");
            }
            if (archived) terminal.Resize(4, 2);
            if (restore) terminal.Receive(TerminalReceiveSource.Data, "\x1b[H\n"u8);
            Refresh();
            Equal(selection.Document, restore ? "abc\n❤️DE" : "abc❤️DE");
            bool extended = drag.ExtendSelectionDrag(PointAtTextBoundary(drag, 0, 3));
            if (extended || surface.Selection != null)
                throw new InvalidOperationException($"Replaced break survived: selection={surface.Selection}, " +
                    $"drag={drag.Selection}, archived={archived}, intermediate={intermediate}, restore={restore}.");
            selection.CheckRetired();
            CheckDragSelection(drag, provider, null);
        });
    }

    private static void DeletedRangeStartKeepsFollowingLinesReadable()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (int width in new[] { 4, 8 })
        foreach (var (prior, edit, prefix) in new[]
        {
            ("BB\r\n", "\x1b[2;1H", "BB"),
            ("BB\r\n", "\x1b[H\x1b[@\x1b[2;1H", " BB"),
            ("AA\r\nBB\r\n", "\x1b[2;1HXX\x1b[3;1H", "AA"),
            ("AA\r\n\r\n", "\x1b[3;1H", "AA"),
            ("", "\x1b[H", ""),
        })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + prior + "CC\r\nDD\r\nEE\r\nFF", "CC\nDD\nEE\nFF");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit + "\x1b[M"));
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired(prefix);
        });
    }

    private static void DeletedContinuationDoesNotSelectItsReplacement()
    {
        foreach (int initial in new[] { 4, 12 })
        foreach (var (width, height) in new[] { (12, 6), (4, 5), (4, 7) })
        foreach (bool intermediate in new[] { false, true })
        foreach (var (query, survivor) in new[] { ("Z", false), ("Z1", false), ("Z", true), ("Z4", true) })
        WithTerminal(initial, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDZ123Z456", query, backward: survivor);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[M"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, height);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, survivor, "ABCD");
        });
    }

    private static void SelectionCannotSpanAReplacedContinuation()
    {
        foreach (int initial in new[] { 4, 12 })
        foreach (string replacement in new[] { "EFGH", "wxyz" })
        foreach (bool intermediate in new[] { false, true })
        foreach (var (query, survives) in new[]
        {
            ("CD", true), ("IJK", true), ("F", false), ("CDEFGHIJ", false), ("CDEFGHIJK", false),
        })
        WithTerminal(initial, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGHIJKL", query);
            terminal.Resize(12, 6);
            terminal.Resize(4, 6);
            if (intermediate && initial == 12) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data,
                Encoding.UTF8.GetBytes("\x1b[2;1H\x1b[M\x1b[2;1H\x1b[L\x1b[1;4HD" + replacement + "I"));
            if (intermediate && initial == 4) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, survives);
        });
    }

    private static void SelectionCannotSpanAReplacedHardLine()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (bool intermediate in new[] { false, true })
        foreach (var (query, survivesReplacement) in new[]
        {
            ("A\nBB\nC", false), ("AA\nBB\nCC", false), ("AA", true), ("BB", false), ("CC", true),
        })
        foreach (bool replace in new[] { false, true })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "AA\r\nBB\r\nCC", query);
            terminal.Resize(4, 6);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            if (replace) terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[M\x1b[LBB"u8);
            terminal.Resize(8, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, !replace || survivesReplacement);
        });
    }

    private static void SelectionCannotFollowRetypedTabsOrMarks()
    {
        foreach (var (input, query, erase, restore) in new[]
        {
            ("A\tB", "A       B", "\x1b[2G\x1b[7P", "\x1b[7@\t"),
            ("A\tB", "   ", "\x1b[2G\x1b[K", "\tB"),
            ("AB\ufeffCD", "\ufeff", "\x1b[3G\x1b[X", "\ufeffC"),
            ("A\ufeff\x1b[4GZ", "A\ufeff  Z", "\x1b[2G\x1b[X", "\ufeff"),
        })
        foreach (bool intermediate in new[] { false, true })
        foreach (bool resize in new[] { false, true })
        WithTerminal(12, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, input, query);
            string document = selection.Document;
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(erase));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(restore));
            if (resize) terminal.Resize(20, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, document);
            selection.CheckRetired();
        });
    }

    private static void TabInExistingGapRefreshesSelection()
    {
        foreach (bool cached in new[] { false, true })
        WithTerminal(10, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "A\x1b[9GB"u8);
            var previous = cached ? terminal.GetRows() : null;
            var (surface, selection) = SelectInput(terminal, "\x1b[2G\t", "       ");
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch("       ");
            GC.KeepAlive(previous);
        });
    }

    private static void ShiftedSelectionKeepsGapOrder()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        WithTerminal(12, 6, terminal =>
        {
            // Two layout gaps, one received space, then another gap.
            var (surface, selection) = SelectInput(terminal, page + "A\x1b[4G \x1b[6GB", "   ");
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[H\x1b[P"u8);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch("   ");
        });
    }

    private static void SelectionFollowsShiftedLayoutGaps()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (string edit in new[] { "\x1b[P", "\x1b[@" })
        foreach (var (input, query) in new[]
        {
            ("AB\x1b[5GDE", "  DE"), ("AB\x1b[5GDE", "B  "),
            ("A\x1b[4GBCD", " B"), ("AB\x1b[5G界\x1b[9GZ", "  界  "),
        })
        WithTerminal(12, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + input, query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[H" + edit));
            if (page.Length == 0) terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query);
        });
    }

    private static void SelectionSurvivesDeletionOfFormerRow()
    {
        foreach (var (width, edit, query, expected) in new[]
        {
            (4, "P", "E", "BCDE"),
            (4, "2P", "EF", "CDEF"),
            (3, "2@", "EF", "  AEFGH"),
        })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(12, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGH", query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[H\x1b[" + edit));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[M"u8);
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document.Split('\n')[0], expected);
            selection.CheckMatch(query);
        });
    }

    private static void InsertBreakAtFirstWrap(TerminalOutput terminal, TerminalSurface surface,
        bool showEdit, int finalWidth)
    {
        if (showEdit) surface.SetSnapshot(terminal.GetRows());
        terminal.Resize(4, 6);
        terminal.Receive(TerminalReceiveSource.Data, "\x1b[H\r\n"u8);
        terminal.Resize(finalWidth, 6);
        surface.SetSnapshot(terminal.GetRows());
    }

    private static void InsertedBreakCollapsesAtShiftedStart()
    {
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGH", "EF");
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[H\x1b[P"u8);
            InsertBreakAtFirstWrap(terminal, surface, intermediate, finalWidth: 8);
            selection.CheckRetired("BCD");
        });
    }

    private static void SelectionFollowsTextShiftedBeforeLineSplit()
    {
        foreach (var (edit, query) in new[]
        {
            ("\x1b[P", "E"), ("\x1b[2P", "EF"), ("\x1b[@", "D"), ("\x1b[2@", "CD"),
        })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGH", query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[H" + edit));
            InsertBreakAtFirstWrap(terminal, surface, intermediate, finalWidth: 8);
            selection.CheckMatch(query);
        });
    }

    private static void ShiftedSelectionFollowsLineChanges()
    {
        foreach (var (input, query, edit) in new[]
        {
            ("ABCDEFG", "FG", "\x1b[H\r\n\x1b[P"),
            ("ABCDEFG", "FG", "\x1b[H\r\n\x1b[@"),
            ("AB\r\nXYZ", "Z", "\x1b[1;3HCDX\x1b[2;1H\x1b[P"),
            ("AB\r\nXYZ", "Z", "\x1b[1;3HCDX\x1b[2;1H\x1b[@"),
        })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, input, query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(8, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query);
        });
    }

    private static void ShiftedSelectionIncludesTheHardBreak()
    {
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            // Widening the alternate page also detaches the second row
            // from its old logical line. The break after it survives.
            var (surface, selection) = SelectInput(terminal, "\x1b[?47h1234ABC\r\nXY", "BC\n");
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[P"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(8, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch("BC\n");
        });

        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (string edit in new[] { "\x1b[P", "\x1b[@" })
        foreach (string query in new[] { "BC", "BC\n", "BC\n\n", "BC\n\nX", "\n\nX" })
        foreach (bool resize in new[] { false, true })
        WithTerminal(6, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "ABC\r\n\r\nXYZ", query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[H" + edit));
            if (resize) terminal.Resize(8, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query);
        });
    }

    private static (TerminalSurface Surface, SelectionCheck Selection) SelectInput(
        TerminalOutput terminal, string input, string query, bool backward = false)
    {
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
        var (surface, provider) = LayoutTextProvider(terminal);
        return (surface, new SelectionCheck(surface, provider, query, backward));
    }

    private static void CheckAlternateClipAfterShift(string input, string query, int width,
        string shift, Action<SelectionCheck> check)
    {
        const int originalWidth = 8;
        var edit = Encoding.UTF8.GetBytes(shift);
        foreach (bool showShift in new[] { false, true })
        foreach (bool restoreWidth in new[] { false, true })
        WithTerminal(originalWidth, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47h" + input, query);
            terminal.Receive(TerminalReceiveSource.Data, edit);
            if (showShift) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 6);
            if (restoreWidth) terminal.Resize(originalWidth, 6);
            surface.SetSnapshot(terminal.GetRows());
            check(selection);
        });
    }

    private static void AlternateClipCollapsesAfterShiftedPrefix()
    {
        foreach (var (input, query, width, prefix) in new[]
        {
            ("ABCD", "B", 3, "  A"), ("ABCD", "C", 4, "  AB"),
            ("ABC界", "界", 6, "  ABC"), ("AB", "B", 3, "  A"),
        })
            CheckAlternateClipAfterShift(input, query, width, "\x1b[H\x1b[2@",
                selection => selection.CheckRetired(prefix));
    }

    private static void AlternateClipDistinguishesRestoredColumns()
    {
        foreach (var (input, query, width, edit, cut, restore, survives) in new[]
        {
            ("ABCDEFGH", "GH", 8, "\x1b[H\x1b[2P", 6, "\x1b[H\x1b[2@", true),
            ("ABCDE", "DE", 8, "\x1b[H\x1b[2P", 3, "\x1b[H\x1b[2@", true),
            ("ABC界", "界", 8, "\x1b[H\x1b[P", 4, "\x1b[H\x1b[@", true),
            ("A\tZ", "   ", 12, "", 4, "\x1b[9GZ\x1b[H\x1b[4P", false),
        })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(width, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47h" + input, query, backward: true);
            if (edit.Length != 0) terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            terminal.Resize(cut, 6);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 6);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(restore));
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, survives, " ");
        });
    }

    private static void AlternateClipKeepsShiftedElements()
    {
        foreach (var (input, query, width) in new[]
        {
            ("ABCDE", "DE", 3), ("ABC界", "界", 3), ("AB\tZ", "Z", 6),
            ("ABCDE\ufeffF", "E\ufeff", 3), ("ABCDE\r\nX", "DE\n", 3),
        })
            CheckAlternateClipAfterShift(input, query, width, "\x1b[H\x1b[2P",
                selection => selection.CheckMatch(query));
    }

    private static void SelectionFollowsShiftedText()
    {
        foreach (string edit in new[] { "\x1b[P", "\x1b[@" })
        foreach (int width in new[] { 12, 20, 3 })
        foreach (bool intermediate in new[] { false, true })
        foreach (var (input, query) in new[]
        {
            ("ABCDCD", "C"), ("ABCDCD", "CD"), ("AB界D", "界D"),
            ("AB\ufeffCD", "\ufeffC"), ("AB\tZ", "   Z"),
        })
        WithTerminal(12, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, input, query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[2G" + edit));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query, $"input={input}, edit={edit}, width={width}, intermediate={intermediate}");
        });
    }

    private static void SelectionCannotKeepPartOfAnExtendedGlyph()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (var (glyph, suffix) in new[] { ("e", "\u0301"), ("e\u0301", "\u0308"),
            ("界", "\u0301"), ("❤", "\ufe0f"), ("😎", "\u0301") })
        foreach (string move in new[] { "", "\x1b[H\x1b[@", "\x1b[H\x1b[P" })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "XY" + glyph, glyph);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(suffix + move));
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired();
        });
    }

    private static Point PointAtRowStart(TerminalSurface surface, int row, int? offset = null)
    {
        return Enumerable.Range(0, TextProviderHeight).Select(y => new Point(1, y)).First(point =>
        {
            var boundary = surface.TextBoundary(point);
            return boundary.Row == row && (offset is null || boundary.Offset == offset);
        });
    }

    private static Point PointAtTextBoundary(TerminalSurface surface, int row, int offset)
    {
        double y = row == 0 ? 1 : PointAtRowStart(surface, row).Y;
        return Enumerable.Range(0, TextProviderWidth).Select(x => new Point(x, y))
            .First(point => surface.TextBoundary(point) == (row, offset));
    }

    private static void CheckDragSelection(TerminalSurface surface, ITextProvider provider, string? expectedCopy)
    {
        CheckCopy(surface, expectedCopy);
        Equal(provider.GetSelection().Single().GetText(-1), expectedCopy?.Replace("\r\n", "\n") ?? "");
    }

    private static void CheckDragBothWays(TerminalSurface surface, ITextProvider provider,
        Point from, Point to, string? expectedCopy)
    {
        foreach (var (start, end) in new[] { (from, to), (to, from) })
        {
            surface.BeginSelectionDrag(start);
            surface.ExtendSelectionDrag(end);
            CheckDragSelection(surface, provider, expectedCopy);
        }
    }

    private static void DraggingStopsWhenEitherBoundaryIsLost()
    {
        foreach (var (start, end, move, edit, expected) in new[]
        {
            (1, 1, 3, "\x1b[H😀", (string?)null),
            (1, 1, 0, "\x1b[H😀", null),
            (1, 2, 3, "\x1b[H😀", null),
            (2, 1, 0, "\x1b[H😀", null),
            (2, 1, 0, "\x1b[2G😀", null),
            (1, 2, 3, "\x1b[2G😀", null),
            (1, 1, 3, "X", "BC"),
            (1, 2, 3, "X", "BC"),
            (2, 1, 0, "X", "AB"),
        })
        WithTerminal(8, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABC"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            Point At(int offset) => PointAtTextBoundary(surface, 0, offset);
            var next = At(move);
            surface.BeginSelectionDrag(At(start));
            if (end != start)
            {
                surface.ExtendSelectionDrag(At(end));
                CheckDragSelection(surface, provider, "B");
            }
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            surface.SetSnapshot(terminal.GetRows());
            surface.ExtendSelectionDrag(next);
            CheckDragSelection(surface, provider, expected);
        });
    }

    private static void DragFromFormatOnlyRowSurvivesRefresh()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (bool erase in new[] { false, true })
        foreach (var (input, row, targetRow, offset, expected) in new[]
        {
            ("A\r\n\ufeff\r\nBC", 1, 2, 2, "\r\nBC"),
            ("A\r\n\ufeff\ufeff\r\nBC", 1, 0, 0, "A\r\n"),
            ("\x1b[H\ufeff\r\nB", 0, 1, 1, "\r\nB"),
        })
        WithTerminal(8, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(page + input));
            var (surface, provider) = LayoutTextProvider(terminal);
            surface.BeginSelectionDrag(PointAtRowStart(surface, row));
            terminal.Receive(TerminalReceiveSource.Data, erase
                ? Encoding.UTF8.GetBytes($"\x1b[{row + 1};1H\x1b[2K") : "X"u8);
            surface.SetSnapshot(terminal.GetRows());
            if (erase) Equal(provider.DocumentRange.GetText(-1), row == 0 ? "\nB" : "A\n\nBC");
            surface.ExtendSelectionDrag(PointAtTextBoundary(surface, targetRow, offset));
            CheckDragSelection(surface, provider, expected);
        });
    }

    private static void DragFromAnEmptyRowTracksItsHardBreak()
    {
        const string home = "\x1b[2;1H";
        const string newBreak = home + "\r\n";
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (var (mark, replace) in new[] { ("", home), ("\ufeff", home + "\x1b[2K") })
        foreach (var (intermediate, edit, document, keepsBreak) in new[]
        {
            ("", replace + "WXYZQ", "A\nWXYZQC", false),
            (replace + "WXYZ", "Q", "A\nWXYZQC", false),
            ("", replace + "WXYZQ" + newBreak, "A\nWXYZ\nQC", false),
            (replace + "WXYZQ", newBreak, "A\nWXYZ\nQC", false),
            ("", replace + "WXYZB" + newBreak, "A\nWXYZ\nBC", false),
            ("", replace + "WXYZ" + newBreak, "A\nWXYZ\nBC", true),
            ("", replace + "WXYZ", "A\nWXYZ\nBC", true),
            (replace + "T", replace + "WXYZ", "A\nWXYZ\nBC", true),
        })
        WithTerminal(4, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(page + "A\r\n" + mark + "\r\nBC"));
            var (surface, provider) = LayoutTextProvider(terminal);
            surface.BeginSelectionDrag(PointAtRowStart(surface, 1));
            if (intermediate.Length != 0)
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(intermediate));
                surface.SetSnapshot(terminal.GetRows());
            }
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            surface.SetSnapshot(terminal.GetRows());
            Equal(provider.DocumentRange.GetText(-1), document);
            if (surface.ExtendSelectionDrag(PointAtTextBoundary(surface, 1, 4)) != keepsBreak)
                throw new InvalidOperationException($"Unexpected drag state for alternate={page.Length != 0}, " +
                    $"marks={mark.Length}, intermediate={intermediate.Length != 0}, " +
                    $"restored={edit.EndsWith(newBreak, StringComparison.Ordinal)}, keepsBreak={keepsBreak}.");
            CheckDragSelection(surface, provider, keepsBreak ? "WXYZ" : null);
        });
    }

    private static void BrowsingPaneFollowsAnEmptyRowJoinedBeforeReflow()
    {
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(4, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "P\r\nR\r\nA\r\n\r\nBC"u8);
            var (history, browsing) = LayoutPagedTextProvider(terminal, retainedRows: 5, pageRows: 1);
            var (tail, following) = LayoutPagedTextProvider(terminal, retainedRows: 5, pageRows: 1);
            history.ScrollToRow(3);
            tail.ScrollToEnd();
            history.Scroller.UpdateLayout();
            tail.Scroller.UpdateLayout();
            Equal(browsing.GetVisibleRanges()[0].GetText(-1), "");
            Equal(following.GetVisibleRanges()[0].GetText(-1), "BC");

            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;2H123W"u8);
            if (intermediate)
            {
                RefreshPanes();
                Equal(browsing.GetVisibleRanges()[0].GetText(-1), "W");
            }
            terminal.Resize(5, 3);
            RefreshPanes();
            Equal(browsing.DocumentRange.GetText(-1), "P\nR\nA123W\nBC");
            Equal(following.GetVisibleRanges()[0].GetText(-1), "BC");
            string first = browsing.GetVisibleRanges()[0].GetText(-1);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[3;1H\r\nD"u8);
            RefreshPanes();
            Equal(following.GetVisibleRanges()[0].GetText(-1), "D");
            if (first != "A123W")
                throw new InvalidOperationException($"Expected A123W at the top, got [{first}], intermediate={intermediate}.");
            Equal(browsing.GetVisibleRanges()[0].GetText(-1), first);

            void RefreshPanes()
            {
                var next = terminal.GetRows();
                history.UpdateSnapshotPosition(next);
                tail.UpdateSnapshotPosition(next);
                history.Scroller.UpdateLayout();
                tail.Scroller.UpdateLayout();
            }
        });
    }

    private static void DragAndAutomationFollowAnEmptyRowJoinedBeforeReflow()
    {
        foreach (var (width, row, afterW) in new[] { (5, 0, 5), (3, 1, 2), (2, 2, 1) })
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(4, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "A\r\n\r\nBC"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var position = provider.GetVisibleRanges()[1];
            Equal(position.GetText(-1), "");
            var lineBreak = provider.DocumentRange.FindText("\n", true, false)
                ?? throw new InvalidOperationException("Missing the break after the empty row.");
            surface.BeginSelectionDrag(PointAtRowStart(surface, 1));
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;2H123W"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 3);
            surface.SetSnapshot(terminal.GetRows());
            Equal(provider.DocumentRange.GetText(-1), "A123W\nBC");
            Equal(lineBreak.GetText(-1), "\n");
            Equal(position.GetText(-1), "");
            position.ExpandToEnclosingUnit(TextUnit.Character);
            Equal(position.GetText(-1), "W");
            if (!surface.ExtendSelectionDrag(PointAtTextBoundary(surface, row, afterW)))
                throw new InvalidOperationException($"Lost the joined row, width={width}, intermediate={intermediate}.");
            CheckDragSelection(surface, provider, "W");
        });
    }

    private static void ReturningToTheDragStartDoesNotRestoreTheOriginalBreak()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (string mark in new[] { "", "\ufeff" })
        foreach (bool refresh in new[] { false, true })
        foreach (var (initial, edit, expected) in new (string?, string, string?)[]
        {
            ("WX", "Q", "WXYZ"),
            ("WX", "\x1b[2;1HU", null),
            ("A\r\n", "Q", "WXYZ"),
            ("A\r\n", "\x1b[2;1HU", null),
            (null, "Q", null),
            (null, "\x1b[2;1HU", "UXYZ"),
        })
        WithTerminal(4, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(page + "A\r\n" + mark + "\r\nBC"));
            var (surface, provider) = LayoutTextProvider(terminal);
            var origin = PointAtRowStart(surface, 1);
            surface.BeginSelectionDrag(origin);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[2KWXYZ"u8);
            surface.SetSnapshot(terminal.GetRows());
            surface.ExtendSelectionDrag(initial switch
            {
                "WX" => PointAtTextBoundary(surface, 1, 2),
                null => new Point(origin.X + 1, origin.Y),
                _ => PointAtRowStart(surface, 0)
            });
            CheckDragSelection(surface, provider, initial);
            if (refresh) surface.SetSnapshot(terminal.GetRows());
            if (!surface.ExtendSelectionDrag(origin))
                throw new InvalidOperationException("The drag ended before returning to its start.");
            CheckDragSelection(surface, provider, null);

            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            surface.SetSnapshot(terminal.GetRows());
            Equal(provider.DocumentRange.GetText(-1), edit == "Q" ? "A\nWXYZQC" : "A\nUXYZ\nBC");
            if (surface.ExtendSelectionDrag(PointAtTextBoundary(surface, 1, 4)) != (expected != null))
                throw new InvalidOperationException($"Unexpected drag state after returning to the start, " +
                    $"initial={initial?.Length}, refresh={refresh}, expected={expected}.");
            CheckDragSelection(surface, provider, expected);
        });
    }

    private static void DragFromPaintOnlyRowTracksTheOriginalTextEnd()
    {
        foreach (var (edit, expected) in new[]
        {
            ("X", "BC"), ("\r\nX", "BC"), ("\x1b[3GX", (string?)null)
        })
        WithTerminal(8, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABC\x1b[44m\x1b[J\x1b[m"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var paint = PointAtRowStart(surface, 2, 0);
            var afterA = PointAtTextBoundary(surface, 0, 1);
            surface.BeginSelectionDrag(paint);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            surface.SetSnapshot(terminal.GetRows());
            surface.ExtendSelectionDrag(afterA);
            CheckDragSelection(surface, provider, expected);
        });
    }

    private static void DragToPaintOnlyRowsExcludesTrailingMarks()
    {
        foreach (var (text, expected) in new[]
        {
            ("A\ufeff", "A"),
            ("A\ufeffB\ufeff\ufeff", "A\ufeffB"),
            ("A\ufeff\r\n", "A\ufeff\r\n"),
            ("界\x1b[1;2H\ufeff", "界\ufeff"),
            ("界\ufeff\x1b[1;2H\ufeff\ufeff", "界\ufeff\ufeff"),
        })
        WithTerminal(8, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data,
                Encoding.UTF8.GetBytes(text + "\x1b[2;1H\x1b[44m\x1b[J\x1b[m"));
            var (surface, provider) = LayoutTextProvider(terminal);
            var paint = PointAtRowStart(surface, 2, 0);
            var start = new Point(1, 1);
            CheckDragBothWays(surface, provider, start, paint, expected);
            if (!text.Contains('\n'))
                CheckDragBothWays(surface, provider, start, new Point(TextProviderWidth - 1, 1), expected);
        });
    }

    private static void DragAcrossSoftWrapExcludesBoundaryMarks()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (var (text, left, marks, incoming) in new[]
        {
            ("XYZA\ufeffB", "A", "\ufeff", 0),
            ("XYZA\ufeff\ufeffB", "A", "\ufeff\ufeff", 0),
            ("XYZAB\x1b[2;1H\ufeff", "A", "\ufeff", 1),
            ("XYZA\ufeffB\x1b[2;1H\ufeff", "A", "\ufeff\ufeff", 1),
            ("XY界\ufeffB\x1b[1;4H\ufeff", "界\ufeff", "\ufeff", 0),
        })
        WithTerminal(4, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(page + text));
            var (surface, provider) = LayoutTextProvider(terminal);
            var beforeLeft = PointAtTextBoundary(surface, 0, left == "A" ? 3 : 2);
            var afterLeft = new Point(TextProviderWidth - 1, 1);
            var beforeB = PointAtRowStart(surface, 1, incoming);
            var afterB = new Point(TextProviderWidth - 1, beforeB.Y);
            CheckDragBothWays(surface, provider, beforeLeft, beforeB, left);
            CheckDragBothWays(surface, provider, afterLeft, afterB, "B");
            CheckDragBothWays(surface, provider, beforeLeft, afterB, left + marks + "B");
            CheckDragBothWays(surface, provider, afterLeft, beforeB, null);
            // Continuing the drag after a refresh keeps the original edge.
            surface.BeginSelectionDrag(afterLeft);
            surface.ExtendSelectionDrag(afterB);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;2HC"u8);
            surface.SetSnapshot(terminal.GetRows());
            surface.ExtendSelectionDrag(afterB);
            CheckDragSelection(surface, provider, "BC");
        });
    }

    private static void PartialGlyphMatchTracksItsWholeGlyph()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (string query in new[] { "e", "\u0301", "Be", "\u0301\u0308" })
        foreach (string edit in new[] { "X", "\x1b[H\x1b[@", "\u0300" })
        WithTerminal(8, 6, terminal =>
        {
            string input = query == "e" ? "e\u0301" : "ABe\u0301\u0308";
            var (surface, selection) = SelectInput(terminal, page + input, query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, edit != "\u0300");
        });
    }

    private static void PartialGlyphEndpointsSurviveReflow()
    {
        WithTerminal(6, 3, terminal =>
        {
            // Both endpoints lie inside stored glyphs. Narrowing puts
            // them on different rows and changes both UTF-16 offsets.
            var (surface, selection) = SelectInput(terminal, "ABCe\u0301f\u0308", "\u0301f");
            terminal.Resize(2, 3);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch("\u0301f");
        });
    }

    private static void SelectedBreakFollowsTheFinalFragment()
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (string query in new[] { "C\n", "\nX", "C\nX", "\n" })
        foreach (int width in new[] { 4, 8 })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABC\r\nX", query, backward: true);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[H\x1b[2@"u8);
            InsertBreakAtFirstWrap(terminal, surface, intermediate, width);
            selection.CheckMatch(query, $"width={width}, intermediate={intermediate}");
        });

        foreach (bool intermediate in new[] { false, true })
        foreach (int width in new[] { 3, 8 })
        foreach (string query in new[] { "\nX", "\n" })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABC\r\n\r\nX", query, backward: true);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;4HAZ"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query);
        });
    }

    private static void ClippedSelectionUsesTheVisibleEnd()
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (var (input, query, edit, prefix) in new[]
        {
            ("ABCD", "B", "\x1b[2G\x1b[2@XY", "AXY"),
            ("ABCD", "B", "\x1b[H\x1b[2@\x1b[1;3HZ", "  Z"),
            ("AB界X\x1b[1;4H\ufeff", "X", "", "AB \ufeff"),
            ("AB界X\x1b[1;4H\ufeff", "界", "", "AB \ufeff"),
            ("AB界X\x1b[1;4H\ufeff\ufeff", "X", "", "AB \ufeff\ufeff"),
        })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47h" + input, query);
            if (edit.Length != 0) terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired(prefix);
        });
    }

    private static void ClippedSelectionStopsBeforeNewFormatMarks()
    {
        foreach (var intermediate in Enum.GetValues<IntermediateSnapshot>())
        foreach (string kept in new[] { "", "\ufeff", "\ufeff\ufeff" })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hAB" + kept + "CDE", "E");
            terminal.Resize(2, 6);
            UpdateSnapshot(terminal, surface, intermediate);
            terminal.Resize(8, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[3G\ufeff"u8);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "AB" + kept + "\ufeff");
            selection.CheckRetired("AB" + kept);
        });
    }

    private static void ClippedSuffixKeepsTheShiftedGapBoundary()
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (var (query, prefix) in new[] { (" BC", " A "), ("  BC", " A") })
        WithTerminal(12, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hA\x1b[4GBCD", query);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[H\x1b[@"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(5, 6);
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired(prefix);
        });
    }

    private enum IntermediateSnapshot { None, ExportOnly, Display }

    private static void UpdateSnapshot(TerminalOutput terminal, TerminalSurface surface, IntermediateSnapshot update)
    {
        if (update == IntermediateSnapshot.None) return;
        var snapshot = terminal.GetRows();
        if (update == IntermediateSnapshot.Display) surface.SetSnapshot(snapshot);
    }

    private static void OverwrittenSelectionDoesNotFollowAnUnrelatedCut()
    {
        foreach (var intermediate in Enum.GetValues<IntermediateSnapshot>())
        foreach (var (edit, width) in new[]
        {
            ("\x1b[2GX", 3), ("\x1b[2G\x1b[X", 3), ("\x1b[2GX\x1b[4GY", 4),
        })
        foreach (bool overwriteSuccessor in new[] { false, true })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hABCDE", "B");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            UpdateSnapshot(terminal, surface, intermediate);
            terminal.Resize(width, 6);
            terminal.Resize(8, 6);
            if (overwriteSuccessor) terminal.Receive(TerminalReceiveSource.Data, "\x1b[3GZ"u8);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired("A");
        });
    }

    private static void OverwrittenSelectionFollowsItsShiftedPredecessor()
    {
        foreach (var intermediate in Enum.GetValues<IntermediateSnapshot>())
        foreach (var (query, edit, width, document, prefix) in new[]
        {
            ("B", "\x1b[H\x1b[@\x1b[3GX", 4, " AXC", " A"),
            ("C", "\x1b[H\x1b[3@\x1b[5GXY", 7, "   AXYD", "   A"),
        })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hABCDE", query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            UpdateSnapshot(terminal, surface, intermediate);
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, document);
            selection.CheckRetired(prefix);
        });
    }

    private static void OverwrittenSelectionFollowsThePrefixAcrossWraps()
    {
        foreach (var (input, query, replacement) in new[]
        {
            ("ABCDEFG", "F", "XY"),
            ("ABCDEFG", "E", "XY"),
            ("ABCDEFGHIJK", "J", "UVWXYZ"),
        })
        foreach (int width in new[] { 4, 8 })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, input, query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[2;1H" + replacement));
            if (width != 4) terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired("ABCD");
        });
    }

    private static void OverwrittenSelectionFollowsTheCurrentGraphemeEnd()
    {
        foreach (var intermediate in Enum.GetValues<IntermediateSnapshot>())
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (var (input, marks, replacement, query, prefix) in new[]
        {
            ("ZBC\rA", "\u0301", "X", "B", "A\u0301"),
            ("ZABC\rZA", "\u0301", "X", "B", "ZA\u0301"),
            ("Z界BC\rZ界", "\u0301", "X", "B", "Z界\u0301"),
            ("ZBC\rA\u0308", "\u0301", "X", "B", "A\u0308\u0301"),
            ("ZABC\r界", "\u0301", "X", "B", "界\u0301"),
            ("ZBC\rA", "\u0301\u0308", "XY", "C", "A\u0301\u0308"),
        })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + input, query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(marks));
            UpdateSnapshot(terminal, surface, intermediate);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(replacement));
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired(prefix);
        });
    }

    private static void LostMatchUsesTheNearestGraphemeBoundary()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (int width in page.Length == 0 ? new[] { 8, 3, 10 } : new[] { 8 })
        foreach (var (input, query, replacement, document, prefix) in new[]
        {
            ("\x1b[H\ufeff\ufeffABCD", "\ufeff", "\x1b[X", " BCD", ""),
            ("P\r\n\ufeff\ufeffABCD", "\ufeff", "\x1b[X", "P\n BCD", "P\n"),
            ("AB", "B", "😀", "😀", ""),
            ("P\r\nAB", "B", "😀", "P\n😀", "P\n"),
            ("ABC", "C", "😀\u0308X", "😀\u0308X", "😀\u0308"),
            ("e\u0301", "\u0301", "😀", "😀", ""),
            ("e\u0301", "\u0301", "😀\u0308", "😀\u0308", ""),
            ("e\u0308\u0301", "\u0301", "😀\u0308", "😀\u0308", "😀\u0308"),
        })
        WithTerminal(8, 3, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + input, query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\r" + replacement));
            if (width != 8) terminal.Resize(width, 3);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, document);
            selection.CheckRetired(prefix);
        });
    }

    private static void ErasedMarksCollapseClonesAfterTheSurvivingInput()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        WithTerminal(32, 3, terminal =>
        {
            var unit = Encoding.UTF8.GetBytes(new string('\ufeff', 128) + "x");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(page + "A"));
            for (int i = 0; i < 10; i++) terminal.Receive(TerminalReceiveSource.Data, unit);
            terminal.Receive(TerminalReceiveSource.Data, "B"u8);
            for (int i = 0; i < 10; i++) terminal.Receive(TerminalReceiveSource.Data, unit);
            var (surface, provider) = CreateTextProvider(terminal.GetRows());
            var selection = new SelectionCheck(surface, provider, "B");
            var held = provider.GetSelection().Single();
            var clone = held.Clone();
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2G\x1b[11X"u8);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired("A");
            var prefix = provider.DocumentRange.FindText("A", false, false)!;
            Equal(clone.GetText(-1), "");
            if (!clone.Compare(held) ||
                clone.CompareEndpoints(TextPatternRangeEndpoint.Start, prefix, TextPatternRangeEndpoint.End) != 0)
                throw new InvalidOperationException("The cloned range did not collapse after A.");
        });
    }

    private static void OverwrittenSelectionFollowsAWidenedGlyphAcrossAWrap()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (var (width, tail, extension, expectedTail) in new[]
        {
            (4, "", "\ufe0f", ""),
            (5, "CQ", "\ufe0f", "Q"),
            (3, "CQ", "\ufe0f", "Q"),
            // A newly received Q cannot identify B's original successor.
            (3, "", "\ufe0fQ", "Q"),
        })
        WithTerminal(4, 3, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "XYZ❤B" + tail + "\x1b[1;4H❤", "B");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(extension));
            if (width != 4) terminal.Resize(width, 3);
            surface.SetSnapshot(terminal.GetRows());
            string prefix = page.Length != 0 && width != 4 ? "XYZ\n❤️" : "XYZ❤️";
            Equal(selection.Document, prefix + expectedTail);
            selection.CheckRetired(prefix);
        });
    }

    private static void WidenedGlyphReplacesTheHardBreakBeforeSelection()
    {
        foreach (var (page, width) in new[] { ("", 4), ("\x1b[?47h", 4), ("", 3), ("", 5) })
        foreach (var (line, query, tail) in new[] { ("B", "B", ""), ("BC", "B", "Q"), ("BC", "C", "Q") })
        WithTerminal(4, 3, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "XYZ❤\r\n" + line + "\x1b[1;4H❤", query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\ufe0f" + tail));
            if (width != 4) terminal.Resize(width, 3);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "XYZ❤️" + tail);
            selection.CheckRetired("XYZ❤️");
        });
    }

    private static void RecreatedBreakStillFollowsTheWidenedGlyph()
    {
        foreach (var intermediate in Enum.GetValues<IntermediateSnapshot>())
        foreach (string query in new[] { "B", "C", "\n" })
        foreach (var (page, columns, height, width, restore) in new[]
        {
            ("", 4, 3, 4, true),
            ("", 4, 1, 4, true),
            ("", 4, 3, 5, true),
            ("", 5, 3, 4, true),
            ("\x1b[?47h", 4, 3, 4, true),
            ("\x1b[?47h", 4, 3, 5, false),
            ("\x1b[?47h", 4, 3, 3, false),
        })
        WithTerminal(columns, 3, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "XYZ❤\r\nBC\x1b[1;4H❤", query);
            if (columns != 4 || height != 3) terminal.Resize(4, height);
            if (restore && height == 3 && intermediate == IntermediateSnapshot.None)
                terminal.Receive(TerminalReceiveSource.Data, "\ufe0f\x1b[H\r\n"u8);
            else
            {
                // On the alternate screen a resize alone can detach the
                // second row. The collapsed range must still precede Q.
                terminal.Receive(TerminalReceiveSource.Data, restore ? "\ufe0f"u8 : "\ufe0fQ"u8);
                UpdateSnapshot(terminal, surface, intermediate);
                if (height != 3) terminal.Resize(4, 3);
                if (restore) terminal.Receive(TerminalReceiveSource.Data, "\x1b[H\r\n"u8);
            }
            if (width != 4) terminal.Resize(width, 3);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, restore ? "XYZ\n❤️" : "XYZ\n❤️Q");
            selection.CheckRetired("XYZ\n❤️");
        });
    }

    private static void InsertingALineKeepsAnUnrelatedWidenedGlyphOutOfThePrefix()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        WithTerminal(5, 3, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + "XYZ❤\r\nBC\x1b[1;4H❤", "B");
            terminal.Receive(TerminalReceiveSource.Data, "\ufe0f\x1b[2;1H\x1b[L\x1b[3;1HX"u8);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "XYZ❤️\n\nXC");
            selection.CheckRetired("XYZ❤️\n\n");
        });
    }

    private static void AlternateClipDistinguishesWideningFromShifting()
    {
        foreach (var (input, edit, width, document, prefix) in new[]
        {
            ("❤B\r❤", "\ufe0fQ", 3, "❤️Q", "❤️"),
            // Moving an already wide glyph over B's old column does not
            // overwrite B. Both insertions shift B before the cut.
            ("界B", "\r\x1b[@\x1b[4G\x1b[@Q", 4, " 界Q", " 界Q"),
        })
        WithTerminal(5, 3, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47h" + input, "B");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            terminal.Resize(width, 3);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, document);
            selection.CheckRetired(prefix);
        });
    }

    private static void OverwrittenSelectionFollowsAWidenedGlyphAcrossASplit()
    {
        foreach (var (input, edit, expected) in new[]
        {
            ("XYZ❤B\x1b[1;4H❤", "\ufe0f\x1b[H\r\n", "XYZ\n❤️"),
            ("1234XYZ❤B\x1b[2;4H❤", "\ufe0f\x1b[2;1H\r\n", "1234XYZ\n❤️"),
        })
        foreach (int width in new[] { 5, 3, 4 })
        WithTerminal(4, 3, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, input, "B");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            if (width == 4) terminal.Resize(5, 3);
            terminal.Resize(width, 3);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, expected);
            selection.CheckRetired(expected);
        });
    }

    private static void SelectionRetiredByReflowOfALongLine()
    {
        const int limit = 4096;
        var terminal = new TerminalOutput(4, retainedRowLimit: limit, screenRows: 3);
        try
        {
            // Narrowing retires the first half of one continuous logical line.
            string input = new string('A', 2 * limit - 8) + "B" + new string('C', 2 * limit + 7);
            var (surface, selection) = SelectInput(terminal, input, "B");
            terminal.Resize(2, 3);
            var snapshot = terminal.GetRows();
            var timer = System.Diagnostics.Stopwatch.StartNew();
            surface.SetSnapshot(snapshot);
            selection.CheckRetired("");
            Console.WriteLine($"UIA reflow update and range check ({limit} rows): {timer.Elapsed.TotalMilliseconds:F2} ms");
            Equal(selection.Document, new string('C', 2 * limit));
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void OverwrittenSelectionSkipsLayoutGaps()
    {
        foreach (string page in new[] { "", "\x1b[?47h" })
        foreach (var (input, query, edit, document, prefix) in new[]
        {
            ("A\x1b[3GB", "B", "\x1b[2G😀", "A😀", "A"),
            ("A\x1b[4GB", "B", "\x1b[3G😀", "A 😀", "A"),
            ("A \x1b[4GB", "B", "\x1b[3G😀", "A 😀", "A "),
            ("A\x1b[4GB", " B", "\x1b[2G😀", "A😀B", "A"),
            ("A\x1b[3GB", "B", "\x1b[2Ge\u0301X", "Ae\u0301X", "A"),
            ("A\x1b[3GB", "B", "\x1b[2G X", "A X", "A"),
            ("A\x1b[3GB", "B", "\x1b[3GX", "A X", "A"),
            ("A B", "B", "\x1b[3GX", "A X", "A "),
        })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, page + input, query);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, document);
            selection.CheckRetired(prefix);
        });
    }

    private static void EvictedLineStaysCollapsedWhenMoved()
    {
        foreach (bool reverse in new[] { false, true })
        WithTerminal(8, 3, terminal =>
        {
            var (surface, _, line) = LayoutWithFirstLine(terminal, "A\r\nB");
            if (reverse) line.Move(TextUnit.Line, 1);
            Equal(line.GetText(-1), reverse ? "B" : "A\n");
            terminal.Receive(TerminalReceiveSource.Data, reverse ? "\x1b[2;1HX"u8 : "\x1b[HX"u8);
            surface.SetSnapshot(terminal.GetRows());
            Equal(line.GetText(-1), "");
            int step = reverse ? -1 : 1;
            if (line.Move(TextUnit.Line, step) != step)
                throw new InvalidOperationException("The collapsed range did not move by one row.");
            Equal(line.GetText(-1), "");
            line.ExpandToEnclosingUnit(TextUnit.Line);
            Equal(line.GetText(-1), reverse ? "A\n" : "B");
        });
    }

    private static (TerminalSurface Surface, SelectionCheck Selection) SelectBAndClipToTwoColumns(
        TerminalOutput terminal, IntermediateSnapshot intermediate)
    {
        var (surface, selection) = SelectInput(terminal, "\x1b[?47hABCDE", "B");
        terminal.Resize(2, 6);
        UpdateSnapshot(terminal, surface, intermediate);
        if (intermediate == IntermediateSnapshot.Display)
        {
            // A premature collapse after A can look correct after the next edit.
            Equal(selection.Document, "AB");
            selection.CheckMatch("B");
        }
        return (surface, selection);
    }

    private static void OverwrittenSelectionSurvivedTheCut()
    {
        foreach (var intermediate in Enum.GetValues<IntermediateSnapshot>())
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectBAndClipToTwoColumns(terminal, intermediate);
            terminal.Resize(8, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2GX"u8);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "AX");
            selection.CheckRetired("A");
        });
    }

    private static void AlternateClipFollowsTheCutThatRemovedTheSelection()
    {
        foreach (var (intermediate, width, laterCut, document, prefix) in new[]
        {
            // Without an export at width 2, the cut records cannot
            // distinguish losing B at width 3 from overwriting it.
            (IntermediateSnapshot.None, 3, false, "AXZ", "A"),
            (IntermediateSnapshot.ExportOnly, 3, false, "AXZ", "AXZ"),
            (IntermediateSnapshot.Display, 3, false, "AXZ", "AXZ"),
            // Both AXZY results look alike. At width 3 the cut removed B.
            // At width 4 B survived the cut until Y overwrote it.
            (IntermediateSnapshot.ExportOnly, 3, true, "AXZY", "AXZ"),
            (IntermediateSnapshot.Display, 3, true, "AXZY", "AXZ"),
            (IntermediateSnapshot.ExportOnly, 4, false, "AXZY", "A"),
            (IntermediateSnapshot.Display, 4, false, "AXZY", "A"),
        })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectBAndClipToTwoColumns(terminal, intermediate);
            terminal.Resize(8, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2G\x1b[2@XZ"u8);
            terminal.Resize(width, 6);
            if (laterCut)
            {
                UpdateSnapshot(terminal, surface, intermediate);
                terminal.Resize(8, 6);
            }
            if (laterCut || width == 4) terminal.Receive(TerminalReceiveSource.Data, "\x1b[4GY"u8);
            if (laterCut) terminal.Resize(4, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, document);
            selection.CheckRetired(prefix);
        });
    }

    private static void OverwrittenSelectionPrecedesASurvivingMark()
    {
        foreach (var intermediate in Enum.GetValues<IntermediateSnapshot>())
        foreach (int width in new[] { 2, 4 })
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hAB" + marks, "B");
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2GX"u8);
            UpdateSnapshot(terminal, surface, intermediate);
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "AX" + marks);
            selection.CheckRetired("A");
        });
    }

    private static void IndistinguishableEditsCollapseAtTheClippedEnd()
    {
        foreach (var intermediate in Enum.GetValues<IntermediateSnapshot>())
        foreach (bool insert in new[] { false, true })
        WithTerminal(8, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hABCDE", "B");
            terminal.Receive(TerminalReceiveSource.Data, insert ? "\x1b[2G\x1b[@X"u8 : "\x1b[2GX"u8);
            UpdateSnapshot(terminal, surface, intermediate);
            terminal.Resize(2, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "AX");
            // Only a displayed edit distinguishes AXCDE from AXBCDE here.
            selection.CheckRetired(!insert && intermediate == IntermediateSnapshot.Display ? "A" : "AX");
        });
    }

    private static void SelectionCannotSpanARetypedCell()
    {
        foreach (int initial in new[] { 4, 12 })
        foreach (bool intermediate in new[] { false, true })
        foreach (string edit in new[] { "\x1b[XG", "\x1b[P\x1b[@G", "\x1b[Xx" })
        // Only the original G is removed.
        foreach (var (query, survives) in new[]
        {
            ("CDEFGHIJ", false), ("G", false), ("F", true), ("EF", true), ("HIJ", true),
        })
        WithTerminal(initial, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGHIJKL", query);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[2;3H" + edit));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(initial, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, survives);
        });
    }

    private static void SelectionCannotSpanADeletedFragmentAfterSplit()
    {
        foreach (int via in new[] { 5, 8 })
        // The deleted row contains EFGH. Retyping it cannot restore those inputs.
        foreach (var (query, survives) in new[]
        {
            ("CDEFGHIJ", false), ("FG", false), ("E", false), ("F", false), ("G", false), ("H", false),
            ("CD", true), ("I", true), ("J", true),
        })
        WithTerminal(10, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEFGHIJ", query);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\r\n"u8);
            terminal.Resize(via, 6);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2;1H\x1b[M\x1b[L\x1b[1;4HDEFGHI"u8);
            terminal.Resize(10, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, survives);
        });
    }

    private static void AlternateClipUsesTheGlyphAtResizeTime()
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (var (query, survives) in new[] { ("E", false), ("C", false), ("AB", true) })
        WithTerminal(6, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "\x1b[?47hABCDE", query);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;3H界"u8);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(3, 6);
            terminal.Resize(6, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;3HCDE"u8);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, survives, "AB");
        });
    }

    private static void DeletedTailCannotBeReselectedByNewInput()
    {
        foreach (bool intermediate in new[] { false, true })
        foreach (string replacement in new[] { "Z123", "XY" })
        foreach (string query in new[] { "Z1", "23" })
        WithTerminal(12, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDZ123", query);
            terminal.Resize(4, 6);
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data,
                Encoding.UTF8.GetBytes("\x1b[2;1H\x1b[M\x1b[1;4HD" + replacement));
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckRetired("ABCD");
        });
    }

    private static void ShiftedContinuationsKeepTheirOwnCells()
    {
        foreach (string shift in new[] { "\x1b[2;1H\x1b[L", "\x1b[2;6r\x1b[T", "\x1b[2;6r\x1b[2;1H\x1bM" })
        foreach (int initial in new[] { 4, 8 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(initial, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDZXY", "Z", backward: true);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(shift + "\x1b[1;4HDZ"));
            if (intermediate) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(12, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, "ABCDZ\nZXY\n\n\n");
            selection.CheckMatch("Z");
        });
    }

    private static void SelectionTracksEditsBetweenResizes()
    {
        foreach (var (columns, middle, input, edit, expected, query, backward) in new[]
        {
            (2, 4, "ABC\x1b[2;1H\ufeff", "\x1b[H界\x1b[1;2H\ufeff", "界\ufeff\ufeffC", "\ufeffC", false),
            (2, 4, "ABC\x1b[2;1H\ufeff", "\x1b[H界\x1b[1;2H\ufeff", "界\ufeff\ufeffC", "\ufeff", true),
            (8, 2, "界\ufeffB", "\x1b[1;2H\ufeff", "界\ufeff\ufeffB", "\ufeffB", false),
            (8, 2, "界\ufeffB", "\x1b[1;2H\ufeff", "界\ufeff\ufeffB", "\ufeff", true),
            (8, 4, "AB\r\nXY", "\x1b[1;3HCDX", "ABCDXY", "AB", false),
            (8, 4, "AB\r\nXY", "\x1b[1;3HCDAB", "ABCDAB", "AB", false),
            (8, 4, "AB\r\nXY", "\x1b[1;3HCDX", "ABCDXY", "Y", false),
            (8, 4, "AB\r\nXYZ123", "\x1b[1;3HCD12", "ABCD12Z123", "Z", false),
            (8, 4, "AB\r\nXYZ123", "\x1b[1;3HCD12", "ABCD12Z123", "23", true),
            (8, 4, "AB\r\nAB界界ZX", "\x1b[1;3HCDABY界", "ABCDABY界ZX", "Z", false),
            (8, 4, "AB\r\nAB界界ZZ", "\x1b[1;3HCDABY界", "ABCDABY界ZZ", "Z", false),
            (8, 4, "AB\r\nABC界DDZ", "\x1b[2;4HX\x1b[1;3HCD1", "ABCD1BCX界DDZ", "Z", false),
            (8, 4, "AB\r\nABC界DZZ", "\x1b[2;4HX\x1b[1;3HCD1", "ABCD1BCX界DZZ", "Z", true),
            (8, 4, "AB界界ZZ", "\x1b[1;3HY界", "ABY界ZZ", "Z", false),
            (8, 4, "ABCD\ufeffCD", "\x1b[1;4HD\ufeff", "ABCD\ufeff\ufeffCD", "\ufeffC", false),
            (8, 4, "AB界界Z", "\x1b[1;3HY界", "ABY界Z", "Z", false),
            (4, 4, "ABCDEFG", "\x1b[H\r\n", "ABCD\nEFG", "FG", false),
            (8, 4, "ABCDEFG", "\x1b[H\r\n", "ABCD\nEFG", "E", false),
            (8, 4, "ABCDEFG", "\x1b[2;1H\x1b[L12345", "ABCD\n12345FG\n\n\n", "FG", false),
            (8, 4, "ABCDEFG", "\x1b[H\r\n", "ABCD\nEFG", "ABCD", false),
            (8, 4, "ABCDXYZTUV", "\x1b[H\r\n", "ABCD\nXYZTUV", "UV", false),
            (8, 4, "ABCDAB界界ZX", "\x1b[H\r\n\x1b[2;3HY界", "ABCD\nABY界ZX", "Z", false),
            (8, 4, "ABCDEFGHZZ", "\x1b[H\r\n\x1b[2;1H\r\n", "ABCD\nEFGH\nZZ", "Z", true),
            (5, 4, "ABC界DDZ", "\x1b[1;4HX", "ABCX界DDZ", "Z", false),
            (5, 4, "ABC界DDZ", "\x1b[1;4HX", "ABCX界DDZ", "D", true)
        })
        foreach (int final in new[] { columns, middle, 10 })
        foreach (bool showResize in new[] { false, true })
        foreach (bool showEdit in new[] { false, true })
        WithTerminal(columns, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, input, query, backward);
            terminal.Resize(middle, 6);
            if (showResize) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            if (showEdit) surface.SetSnapshot(terminal.GetRows());
            terminal.Resize(final, 6);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, expected);
            selection.CheckMatch(query, $"{input} at {middle}/{final}, updates {showResize}/{showEdit}");
        });
    }

    private static void SelectionTracksOneReflowOnReturnFromAlternate()
    {
        foreach (var (width, input, expected) in new[]
        {
            (12, "AB界界DDDZZ", "ABY界DDDZZ"),
            (8, "AB界界Z", "ABY界Z")
        })
        foreach (bool backward in new[] { true, false })
        foreach (bool showEdit in new[] { false, true })
        foreach (bool restoreWidth in new[] { false, true })
        WithTerminal(width, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, input, "Z", backward);
            terminal.Resize(4, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;3HY界"u8);
            if (showEdit) surface.SetSnapshot(terminal.GetRows());
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47h"u8);
            terminal.Resize(width == 12 ? 8 : 5, 6);
            terminal.Resize(restoreWidth ? 4 : width, 6);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47l"u8);
            surface.SetSnapshot(terminal.GetRows());
            Equal(selection.Document, expected);
            selection.CheckMatch("Z");
            terminal.Resize(10, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch("Z");
        });
    }

    private static void SelectionDistinguishesMarksInsideAndAfterWideGlyphs()
    {
        foreach (bool erase in new[] { true, false })
        foreach (bool last in new[] { false, true })
        foreach (int width in new[] { 8, 2, 3 })
        WithTerminal(8, 6, terminal =>
        {
            string input = "界\ufeffB" + (erase ? "\x1b[1;2H\ufeff" : "");
            string query = !erase && !last ? "\ufeffB" : "\ufeff";
            var (surface, selection) = SelectInput(terminal, input, query, backward: last);
            terminal.Receive(TerminalReceiveSource.Data, erase ? "\x1b[1;2H\x1b[X"u8 : "\x1b[1;2H\ufeff"u8);
            if (width != 8) terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckAfterEdit(query, !erase || last);
        });
    }

    private static void SelectionKeepsMarksOnTheIncomingRow()
    {
        foreach (bool retire in new[] { false, true })
        foreach (bool intermediate in new[] { false, true })
        foreach (bool parked in new[] { false, true })
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        WithTerminal(retire ? 4 : 2, 6, terminal =>
        {
            string input = retire ? "ABCDCDEF" : "ABCD";
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input + "\x1b[2;1H" + marks));
            string query = marks + (retire ? "CD" : "C");
            string edit = retire ? "\x1b[1;4HD\ufeff\x1b[2;1H" : "\x1b[1;2HB\ufeff";
            var (surface, selection) = SelectAndEditPrefix(terminal, edit, intermediate, query);
            if (retire) AdvanceHistory(terminal, 98);
            if (parked) terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47h"u8);
            terminal.Resize(retire ? 2 : 4, 6);
            if (parked) terminal.Receive(TerminalReceiveSource.Data, "\x1b[?47l"u8);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query);
        });
    }

    private static void NewlyReceivedMarksCannotInheritARetiredSelection()
    {
        // Exercise both eviction before reflow and eviction by reflow itself.
        foreach (var (columns, input, lines, width) in new[]
        {
            (2, "AB\ufeffCD", 99, 3),
            (4, "ABCD\ufeffCDEF", 98, 2),
        })
        foreach (bool intermediate in new[] { false, true })
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        WithTerminal(columns, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, selection) = SelectAndEditPrefix(terminal, "\x1b[2;1H" + marks, intermediate, "\ufeff");
            AdvanceHistoryAndReflow(terminal, surface, lines, width);
            Equal(surface.Snapshot![0], marks + "CD");
            selection.CheckRetired();
        });
    }

    private static void SelectionDistinguishesRetiredFormatMarks()
    {
        foreach (var (input, edit) in new[]
        {
            ("AB\ufeffCD", ""), ("AB\ufeff\ufeffCD", ""), ("界CD\x1b[1;2H\ufeff", ""),
            ("AB\ufeffCD", "e\u0301B"), ("AB\ufeffCD", "界"), ("e\u0301B\ufeffCD", "AB")
        })
        foreach (string marks in new[] { "\ufeff", "\ufeff\ufeff" })
        foreach (bool retired in new[] { false, true })
        WithTerminal(2, 6, terminal =>
        {
            string query = retired ? "\ufeff" : marks + "CD";
            var (surface, selection) = SelectInput(terminal, input + "\x1b[2;1H" + marks, query);
            if (edit.Length != 0)
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes("\x1b[H" + edit + "\x1b[2;1H"));
            AdvanceHistoryAndReflow(terminal, surface, lines: 99, width: 3);
            selection.CheckAfterEdit(query, !retired);
        });
    }

    private static void SelectionAfterRetiringEditedWraps()
    {
        foreach (string edit in new[] { "\x1b[1;4HX", "\x1b[1;4HX\x1b[2;1HYZ", "\x1b[2;1HY界" })
        foreach (int lines in new[] { 97, 98, 99 })
        foreach (int width in new[] { 2, 8 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABC界DDEF"u8);
            var (surface, selection) = SelectAndEditPrefix(terminal, edit + "\x1b[3;1H", intermediate, "EF");
            AdvanceHistoryAndReflow(terminal, surface, lines, width);
            if (lines == 99) Equal(surface.Snapshot![0], "EF");
            selection.CheckMatch("EF");
        });
    }

    private static void SelectionTracksEditedWideWraps()
    {
        foreach (var (input, edit, query, width) in new[]
        {
            ("ABC界DEF", "\x1b[1;4HX\x1b[2;1HYZ", "DEF", 9),
            ("ABC界DEF", "\x1b[1;4HX\x1b[2;1H\x1b[2X", "DEF", 9),
            ("ABC界DDDEF", "\x1b[2;1HY界", "E", 10),
            ("ABC界DDDEF", "\x1b[2;1HY界", "D", 10),
            ("ABC界DD", "\x1b[1;4HX\x1b[2;1HYZ", "D", 9),
            ("ABC界DD", "\x1b[2;1HYZ", "D", 9),
        })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, selection) = SelectAndEditPrefix(terminal, edit, intermediate, query, backward: true);
            ResizeRoundTrip(terminal, surface, width, true, _ => selection.CheckMatch(query));
        });
    }

    private static void SelectionTracksFilledEarlyWrapMargins()
    {
        foreach (string query in new[] { "D", "界", "界D", "DD" })
        foreach (bool intermediate in new[] { false, true })
        foreach (string prefix in new[] { "e\u0301BC", "ABC", "界B" })
        WithTerminal(4, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(prefix + "界DD"));
            var (surface, selection) = SelectAndEditPrefix(terminal, "\x1b[1;1HABCX", intermediate, query, backward: true);
            ResizeRoundTrip(terminal, surface, 9, true, _ =>
            {
                Equal(selection.Document, "ABCX界DD");
                selection.CheckMatch(query);
            });
        });
    }

    private static void SelectionTracksCellsAfterPrefixEdits()
    {
        foreach (var (prefix, replacement) in new[]
        {
            ("ABC", "e\u0301"), ("ABC", "A\ufeff"), ("e\u0301BC", "A"), ("ABC", "界"),
            ("ABC", "\x1b[1;3HC\ufeff"),
        })
        foreach (int columns in new[] { 3, 6 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(columns, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(prefix + "DEF"));
            var (surface, selection) = SelectAndEditPrefix(terminal, "\x1b[1;1H" + replacement, intermediate, "DEF");
            foreach (int width in new[] { 4, columns })
            {
                terminal.Resize(width, 6);
                surface.SetSnapshot(terminal.GetRows());
                selection.CheckMatch("DEF");
            }
        });
    }

    private static void SelectionSurvivesEditedPrefixRetirement()
    {
        foreach (string replacement in new[] { "e\u0301", "界", "A\ufeff" })
        foreach (int lines in new[] { 99, 98 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(6, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCDEF"u8);
            var (surface, selection) = SelectAndEditPrefix(terminal, "\x1b[1;1H" + replacement, intermediate, "DEF");
            AdvanceHistoryAndReflow(terminal, surface, lines, width: 3);
            selection.CheckMatch("DEF");
        });
    }

    private static void SelectionKeepsMarksAtWrapBoundaries()
    {
        foreach (var (text, query) in new[]
        {
            ("ABC\ufeffDEF", "DEF"), ("AB\ufeff界EF", "界"), ("ABC\ufeffDEF", "\ufeff"),
            ("ABC\ufeff\ufeffDEF", "C\ufeff"), ("ABC\ufeff\ufeffDEF", "\ufeffD"),
        })
        WithTerminal(6, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, text, query);
            ResizeRoundTrip(terminal, surface, 3, true, _ => selection.CheckMatch(query));
        });
    }

    private static void SelectionExcludesNewMarksAtEitherEdge()
    {
        foreach (string query in new[] { "ABC", "DEF" })
        foreach (int width in new[] { 6, 3, 4 })
        foreach (bool intermediate in new[] { false, true })
        WithTerminal(6, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABCDEF", query);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[1;4H\ufeff"u8);
            if (intermediate)
            {
                surface.SetSnapshot(terminal.GetRows());
                selection.CheckMatch(query);
            }
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            selection.CheckMatch(query);
        });
    }

    private static void SelectedBreakTracksEditsToThePrecedingLine()
    {
        foreach (bool notify in new[] { true, false })
        foreach (string text in new[] { "\n", "\nX" })
        foreach (string edit in new[] { "\x1b[1;4HZ", "\x1b[1;2H\x1b[K" })
        WithTerminal(4, 6, terminal =>
        {
            var (surface, selection) = SelectInput(terminal, "ABC\r\nX", text);
            void CheckBreak()
            {
                surface.SetSnapshot(terminal.GetRows());
                selection.CheckMatch(text);
            }
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
            if (notify) CheckBreak();
            terminal.Resize(2, 6);
            CheckBreak();
        });
    }

    private static void SelectedEmptyRowsSurviveReflow()
    {
        foreach (int row in new[] { 1, 2 })
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2;1H\x1b[J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var held = provider.GetVisibleRanges()[row];
            held.Select();
            ResizeRoundTrip(terminal, surface, 8, intermediate);
            var selected = provider.GetSelection().Single();
            if (!selected.Compare(held) || !selected.Compare(provider.GetVisibleRanges()[row]))
                throw new InvalidOperationException($"Lost selected row {row}, intermediate={intermediate}.");
            selected.ExpandToEnclosingUnit(TextUnit.Line);
            Equal(selected.GetText(-1), "");
        });
    }

    private static void DocumentExpansionIncludesEmptyWraps()
    {
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2J"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var doc = provider.DocumentRange;
            var all = doc.Clone();
            all.ExpandToEnclosingUnit(TextUnit.Document);
            Equal(all.GetText(-1), "");
            if (!all.Compare(doc)) throw new InvalidOperationException("Document expansion skipped empty rows.");
            all.ExpandToEnclosingUnit(TextUnit.Line);
            if (all.Move(TextUnit.Line, 1) != 1 || all.Move(TextUnit.Line, 1) != 1 || all.Move(TextUnit.Line, 1) != 0)
                throw new InvalidOperationException("Could not visit every empty line.");
        });
    }

    private static void SearchEndsInsideTheRequestedRow()
    {
        foreach (string input in new[] { "ABCDEF", "ABCDEFG\x1b[2;1H\x1b[J", "ABC\r\nDEF" })
        WithTerminal(3, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider) = LayoutTextProvider(terminal);
            var first = provider.GetVisibleRanges()[0];
            foreach (bool backward in new[] { false, true })
            {
                var match = first.FindText("ABC", backward, false)
                    ?? throw new InvalidOperationException("Missing first-row match.");
                Equal(match.GetText(-1), "ABC");
                const TextPatternRangeEndpoint end = TextPatternRangeEndpoint.End;
                if (match.CompareEndpoints(end, first, end) != 0)
                    throw new InvalidOperationException("Search escaped the first row.");
                match.Select();
                if (!provider.GetSelection().Single().Compare(match))
                    throw new InvalidOperationException("Selecting the match changed its endpoints.");
            }
        });
    }

    private static void CaretInErasedSuffixKeepsItsColumn()
    {
        foreach (int column in new[] { 4, 3, 2 })
        WithTerminal(4, 6, terminal =>
        {
            string input = $"AAAAA\x1b[1;{column}H\x1b[J" + (column == 4 ? "" : "\x1b[4G");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Resize(3, 6);
            surface.SetSnapshot(terminal.GetRows());
            var live = provider.GetSelection().Single();
            if (!held.Compare(live) || held.Clone().Move(TextUnit.Line, -1) != -1)
                throw new InvalidOperationException($"Lost the caret after erasing from column {column}.");
            held.ExpandToEnclosingUnit(TextUnit.Line);
            Equal(held.GetText(-1), "");
        });
    }

    private static void WrapBoundariesRemainOrdered()
    {
        const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
        foreach (int width in new[] { 2, 3, 4, 5, 6, 7, 8 })
        foreach (string erase in new[] { "\x1b[2;1H\x1b[J", "\x1b[2J\x1b[2;1H", "\x1b[2J\x1b[3;1H" })
        foreach (int column in new[] { 1, 2, 3 })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"AAAAAAA{erase}\x1b[{column}G"));
            var (surface, provider) = LayoutTextProvider(terminal);
            var visible = provider.GetVisibleRanges();
            var boundary = visible[0].Clone();
            boundary.MoveEndpointByRange(start, visible[0], end);
            boundary.MoveEndpointByRange(end, visible[1], start);
            var held = provider.GetSelection().Single();
            if (boundary.CompareEndpoints(start, boundary, end) >= 0)
                throw new InvalidOperationException("The two sides of the initial wrap must be distinct.");
            terminal.Resize(width, 6);
            surface.SetSnapshot(terminal.GetRows());
            if (boundary.CompareEndpoints(start, boundary, end) > 0)
                throw new InvalidOperationException($"Inverted wrap at width {width}.");
            Equal(boundary.GetText(-1), "");
            CheckCaret(held, provider, $"at width {width}, column {column}, {erase}");
        });
    }

    private static void LineEndpointsSurviveWidthRoundTrips()
    {
        foreach (int width in new[] { 2, 4, 6, 8 })
        foreach (bool intermediate in new[] { true, false })
        foreach (string input in LineEndpointInputs)
        WithTerminal(3, 6, terminal =>
        {
            var (surface, provider, line) = LayoutWithFirstLine(terminal, input);
            ResizeRoundTrip(terminal, surface, width, intermediate);
            var current = FirstLine(provider);
            if (!line.Compare(current) || line.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Line, 1) != 1)
                throw new InvalidOperationException($"Lost the line boundary via {width}, intermediate={intermediate}, {input}.");
            Equal(line.GetText(-1), input == WrappedText ? input : current.GetText(-1));
        });
    }

    private static void UnsuccessfulMovesPreserveTheRange()
    {
        static void Check(ITextRangeProvider range, TextUnit unit, int count)
        {
            var before = range.Clone();
            if (range.Move(unit, count) != 0 || !range.Compare(before))
                throw new InvalidOperationException($"Unexpected move by {count} {unit} from '{before.GetText(-1)}'.");
        }
        WithTerminal(3, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "ABCDEF"u8);
            var (surface, provider) = LayoutTextProvider(terminal);
            var document = provider.DocumentRange;
            var e = document.FindText("E", false, false)!;
            Check(e, TextUnit.Line, 0);
            Check(e, TextUnit.Line, 1);
            Check(document, TextUnit.Character, 0);
            Check(document, TextUnit.Character, -1);
            Check(document.FindText("F", false, false)!, TextUnit.Character, 1);
            terminal.Receive(TerminalReceiveSource.Data, "\x1b[2J"u8);
            surface.SetSnapshot(terminal.GetRows());
            var last = provider.GetVisibleRanges()[^1];
            Check(last, TextUnit.Line, 0);
            Check(last, TextUnit.Line, 1);
            Check(last, TextUnit.Character, 1);
        });
    }

    private static void RepeatedSnapshotsKeepLineEndpoints()
    {
        foreach (string input in new[] { "ABCDEF", "AAABBBCCC" })
        WithTerminal(3, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var view = terminal.GetRows();
            var (surface, provider) = CreateTextProvider(view);
            foreach (var snapshot in new[] { view, terminal.GetRows() })
            {
                var line = FirstLine(provider);
                surface.SetSnapshot(snapshot);
                if (line.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Line, 1) != 1)
                    throw new InvalidOperationException("Could not extend the first line.");
                Equal(line.GetText(-1), input[..6]);
            }
        });
    }

    private static void CaretKeepsItsSideOfAnEarlyWrap()
    {
        foreach (var (input, expected) in new[]
        {
            ("AA界\x1b[1;3H", "AA"),
            ("AA界界\x1b[1;3H\x1b[J", "AA"),
            ("AA界\x1b[2;1H", "界"),
            ("AA界界\x1b[2;1H\x1b[J", ""),
        })
        foreach (int via in new[] { 2, 4 })
        foreach (bool intermediate in new[] { true, false })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            ITextRangeProvider? narrow = null;
            ResizeRoundTrip(terminal, surface, via, intermediate, width =>
            {
                var current = provider.GetSelection().Single();
                if (width == 2) narrow = current;
                if (!held.Compare(current) || narrow != null && !narrow.Compare(current))
                    throw new InvalidOperationException($"Caret mismatch at width {width} for {input}.");
            });
            var live = provider.GetSelection().Single();
            foreach (var range in new[] { held, live })
            {
                range.ExpandToEnclosingUnit(TextUnit.Line);
                Equal(range.GetText(-1), expected);
            }
            if (!held.Compare(live)) throw new InvalidOperationException($"Caret changed sides via {via} for {input}.");
        });
    }

    private static void CaretUsesTheActualWrapWidthBeforeAnEmptyRow()
    {
        foreach (var (input, expected) in new[]
        {
            ("AA界界\x1b[2;1H", "AA"),
            ("AAAAAAA\x1b[1;3H", ""),
            ("AAAAAAA\x1b[2;1H", ""),
        })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input + "\x1b[J\x1b[2;2H"));
            var (surface, provider, held) = LayoutWithCaret(terminal);
            terminal.Resize(4, 6);
            surface.SetSnapshot(terminal.GetRows());
            var live = provider.GetSelection().Single();
            foreach (var range in new[] { live, held })
            {
                var line = range.Clone();
                line.ExpandToEnclosingUnit(TextUnit.Line);
                Equal(line.GetText(-1), expected);
            }
            if (!held.Compare(live)) throw new InvalidOperationException($"Caret moved after {input}.");
        });
    }

    private static void HeightChangesKeepTheCaretOnItsEmptyRow()
    {
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AAAAAAA\x1b[2;1H\x1b[J"u8);
            var (surface, provider) = CreateTextProvider(terminal.GetRows());
            var held = provider.GetSelection().Single();
            foreach (int height in new[] { 7, 5, 6 })
            {
                terminal.Resize(3, height);
                surface.SetSnapshot(terminal.GetRows());
                if (!held.Compare(provider.GetSelection().Single()))
                    throw new InvalidOperationException("Height change moved the retained caret to a different continuation.");
            }
        });
    }

    private static void CollapsedLineMovesToTheAdjacentBoundary()
    {
        const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
        foreach (var (input, query, step, moved, prefix) in new[]
        {
            ("ABC", "B", -1, -1, ""),
            ("ABC", "B", 1, 1, "ABC"),
            ("ABC", "A", -1, 0, ""),
            ("ABCDEF", "B", 1, 1, "ABC"),
            ("ABCDEF", "E", -1, -1, "ABC"),
            ("ABCDEF", "D", -1, -1, ""),
            ("ABCDEF", "E", 1, 1, "ABCDEF"),
            ("AB\r\n", "B", 2, 1, "AB\n"),
            ("AB\r\n\r\nCD", "B", 1, 1, "AB\n"),
            ("AB\r\n\r\nCD", "D", int.MinValue, -3, ""),
            ("AB\r\n\r\nCD", "B", int.MaxValue, 3, "AB\n\nCD"),
        })
        WithTerminal(3, 6, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input));
            var (_, provider) = LayoutTextProvider(terminal);
            var caret = provider.DocumentRange.FindText(query, false, false)!;
            caret.MoveEndpointByRange(end, caret, start);
            if (caret.Move(TextUnit.Line, step) != moved || caret.CompareEndpoints(start, caret, end) != 0)
                throw new InvalidOperationException($"Moving {step} lines before {query} did not preserve the caret.");
            var throughCaret = provider.DocumentRange;
            throughCaret.MoveEndpointByRange(end, caret, start);
            Equal(throughCaret.GetText(-1), prefix);
        });
    }

    private static void CaretStaysCollapsedAcrossReflow()
    {
        foreach (var (width, input, column, resized, lineAtBoundary) in new[]
        {
            (8, "ABCDEFG", 7, 3, "DEF"),
            (8, "ABCDEFG", 4, 3, "ABC"),
            (8, "ABCDEFG", 6, 3, "DEF"),
            (4, "ABCD", 3, 2, "AB"),
        })
        {
            WithTerminal(width, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"{input}\x1b[1;{column}H"));
                var (surface, provider) = CreateTextProvider(terminal.GetRows());
                var caret = provider.GetSelection().Single();
                terminal.Resize(resized, 3);
                for (int snapshot = 0; snapshot < 2; snapshot++)
                {
                    surface.SetSnapshot(terminal.GetRows());
                    if (caret.CompareEndpoints(TextPatternRangeEndpoint.Start, caret, TextPatternRangeEndpoint.End) != 0)
                        throw new InvalidOperationException($"Reflow at column {column} separated the caret endpoints.");
                    var moved = caret.Clone();
                    if (moved.Move(TextUnit.Line, -1) != -1)
                        throw new InvalidOperationException("The retained caret did not move to the preceding line boundary.");
                    Equal(moved.GetText(-1), "");
                    moved.ExpandToEnclosingUnit(TextUnit.Line);
                    Equal(moved.GetText(-1), lineAtBoundary);
                }
            });
        }
    }

    private static void PageEndpointsFollowRetainedRows()
    {
        WithTerminal(8, 20, terminal =>
        {
            var lines = Enumerable.Range(1, 100).Select(row => $"R{row:D3}");
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Join("\r\n", lines)));
            var (surface, provider) = LayoutPagedTextProvider(terminal, retainedRows: 100, pageRows: 20);
            surface.ScrollToEnd();
            surface.Scroller.UpdateLayout();
            if (surface.VisibleRows() != (80, 100))
                throw new InvalidOperationException($"Expected rows 81–100 in view, got {surface.VisibleRows()}.");

            var held = provider.DocumentRange.FindText("R045", false, false)!;
            foreach (string first in new[] { "R041", "R021" })
            {
                if (held.MoveEndpointByUnit(TextPatternRangeEndpoint.Start, TextUnit.Page, -1) != -1)
                    throw new InvalidOperationException("Could not move back one page boundary in scrollback.");
                Equal(held.GetText(4), first);
            }
            const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
            if (held.MoveEndpointByUnit(start, TextUnit.Page, -2) != -1 ||
                held.MoveEndpointByUnit(start, TextUnit.Page, -1) != 0 ||
                held.MoveEndpointByUnit(end, TextUnit.Page, int.MaxValue) != 3 ||
                held.MoveEndpointByUnit(end, TextUnit.Page, 1) != 0 || !held.Compare(provider.DocumentRange))
                throw new InvalidOperationException("Page movement did not stop at the document boundaries.");
        });
    }

    private static void PagesUseWholeRowsAcrossSoftWraps()
    {
        WithTerminal(2, 2, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, "AABBCCDDE"u8);
            var (surface, provider) = LayoutPagedTextProvider(terminal, retainedRows: 5, pageRows: 2);
            var frame = surface.Scroller;
            frame.ScrollToTop();
            frame.UpdateLayout();

            var range = provider.DocumentRange.FindText("DD", false, false)!;
            range.ExpandToEnclosingUnit(TextUnit.Page);
            Equal(range.GetText(-1), "CCDD");
            surface.ScrollToEnd();
            frame.UpdateLayout();
            range.ExpandToEnclosingUnit(TextUnit.Page);
            Equal(range.GetText(-1), "CCDD");
            if (range.Move(TextUnit.Page, 2) != 1 || range.Move(TextUnit.Page, 1) != 0)
                throw new InvalidOperationException("Could not reach the partial last page.");
            Equal(range.GetText(-1), "E");
            if (range.Move(TextUnit.Page, int.MinValue) != -2)
                throw new InvalidOperationException("Could not return to the first page.");
            Equal(range.GetText(-1), "AABB");

            const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start, end = TextPatternRangeEndpoint.End;
            var caret = provider.DocumentRange.FindText("DD", false, false)!;
            caret.MoveEndpointByRange(end, caret, start);
            if (caret.Move(TextUnit.Page, -1) != -1 ||
                caret.CompareEndpoints(start, range, end) != 0 || caret.CompareEndpoints(start, caret, end) != 0)
                throw new InvalidOperationException("The insertion point did not move to the preceding page boundary.");
        });
    }

    private static void TextProviderNavigatesEmptyWrapContinuations()
    {
        foreach (string color in EraseBackgrounds)
        {
            WithTerminal(3, 6, terminal =>
            {
                RestoreErasedWrapCursor(terminal, color);
                var (surface, provider) = LayoutTextProvider(terminal);
                Equal(provider.DocumentRange.GetText(-1), "AAA");
                var visible = provider.GetVisibleRanges();
                if (visible.Length != 3) throw new InvalidOperationException("Expected three retained rows.");
                foreach (var range in visible.Skip(1).Append(provider.GetSelection().Single()))
                {
                    var line = range.Clone();
                    line.ExpandToEnclosingUnit(TextUnit.Line);
                    Equal(line.GetText(-1), "");
                }
                var current = FirstLine(provider);
                Equal(current.GetText(-1), "AAA");
                for (int i = 1; i < visible.Length; i++)
                {
                    if (current.Move(TextUnit.Line, 1) != 1 ||
                        current.CompareEndpoints(TextPatternRangeEndpoint.Start, visible[i], TextPatternRangeEndpoint.Start) != 0)
                        throw new InvalidOperationException($"Could not reach continuation row {i + 1}.");
                    Equal(current.GetText(-1), "");
                }
                if (current.Move(TextUnit.Line, 1) != 0 || current.Move(TextUnit.Line, -3) != -2)
                    throw new InvalidOperationException("Line movement did not stop at the document edges.");
                Equal(current.GetText(-1), "AAA");
                var caret = provider.GetSelection().Single();
                if (caret.MoveEndpointByUnit(TextPatternRangeEndpoint.Start, TextUnit.Line, -1) != -1 ||
                    caret.CompareEndpoints(TextPatternRangeEndpoint.Start, visible[1], TextPatternRangeEndpoint.Start) != 0)
                    throw new InvalidOperationException("The caret skipped an empty wrapped row.");
            });

            WithTerminal(3, 6, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data,
                    Encoding.UTF8.GetBytes($"AAAAAAA\x1b[2;1H{color}\x1b[J\x1b[3;2H\x1b[s\x1b[H\x1b[u\r\nX"));
                var (surface, provider) = CreateTextProvider(terminal.GetRows());
                var line = provider.DocumentRange;
                Equal(line.GetText(-1), "AAA\nX");
                foreach (string expected in new[] { "AAA", "", "\n", "X" })
                {
                    line.ExpandToEnclosingUnit(TextUnit.Line);
                    Equal(line.GetText(-1), expected);
                    if (line.Move(TextUnit.Line, 1) != (expected == "X" ? 0 : 1))
                        throw new InvalidOperationException("Unexpected line boundary after a soft wrap.");
                }
            });
        }
    }

    private static void CopyAndAutomationExcludePaintOnlyRows()
    {
        foreach (string color in EraseBackgrounds)
        {
            WithTerminal(3, 6, terminal =>
            {
                RestoreErasedWrapCursor(terminal, color);
                TerminalSnapshot view = terminal.GetRows();
                if (view.Count != (color.Length == 0 ? 3 : 6) || view.ScreenStartRow != 0 ||
                    view.CursorRow != 2 || view.CursorColumn != 1)
                    throw new InvalidOperationException("Page paint changed the restored cursor or snapshot extent.");
                var surface = new TerminalSurface();
                CheckDocument(surface, view, "AAA", "AAA");
                surface.AutomationSelect(new TerminalMatch(0, 0, view.Count - 1, 0));
                var selected = new SelectionCheck(surface);
                terminal.Receive(TerminalReceiveSource.Data, "Z"u8);
                surface.SetSnapshot(terminal.GetRows());
                selected.Check("AAA", "AAA");
            });
        }

        foreach (string edit in new[] { "J", "K", "X", "@", "P" })
        {
            WithTerminal(8, 3, terminal =>
            {
                var surface = new TerminalSurface();
                terminal.Receive(TerminalReceiveSource.Data,
                    Encoding.UTF8.GetBytes($"A\x1b[44m\x1b[J\x1b[3;1H\x1b[{edit}"));
                CheckDocument(surface, terminal.GetRows(), "A", "A");
                terminal.Resize(8, 2);
                var resized = terminal.GetRows();
                if (resized.ScreenStartRow != 0)
                    throw new InvalidOperationException($"Editing an unused row with CSI {edit} added scrollback.");
                CheckDocument(surface, resized, "A", "A");
            });
        }
    }

    private static void ReceivedBlankLinesReplaceDisplayOnlyRows()
    {
        WithTerminal(8, 3, terminal =>
        {
            var surface = new TerminalSurface();
            terminal.Receive(TerminalReceiveSource.Data, "A\x1b[44m\x1b[J\x1b[m"u8);
            terminal.Resize(9, 3);
            TerminalSnapshot painted = terminal.GetRows();
            int blue = 0;
            for (int row = 0; row < painted.Count; row++)
                foreach (TerminalCell cell in painted.GetCells(row).Span)
                    if (cell.IsErased && cell.Style.Background == 0x0000ee) blue++;
            if (blue != 23) throw new InvalidOperationException($"Expected 23 blue cells, got {blue}.");
            CheckDocument(surface, painted, "A", "A");
            surface.AutomationSelect(new TerminalMatch(1, 0, 2, 0));
            CheckCopy(surface, null);
            var provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface);
            Equal(provider.GetSelection().Single().GetText(-1), "");

            terminal.Receive(TerminalReceiveSource.Data, "\r\n"u8);
            CheckDocument(surface, terminal.GetRows(), "A\n", "A\r\n");
            terminal.Receive(TerminalReceiveSource.Data, "\r\n  "u8);
            CheckDocument(surface, terminal.GetRows(), "A\n\n  ", "A\r\n\r\n  ");
            CheckDocument(surface, painted, "A", "A");
        });
    }

    private static (TerminalSurface Surface, SelectionCheck Selected) SelectRange(
        TerminalSnapshot snapshot, TerminalMatch range)
    {
        var surface = new TerminalSurface();
        surface.SetSnapshot(snapshot);
        surface.AutomationSelect(range);
        return (surface, new SelectionCheck(surface));
    }

    private static void SelectionEndsAtTheOriginalTextBoundary()
    {
        foreach (bool blankLine in new[] { false, true })
        foreach (string update in new[] { "", "\r\n", "\r\nTEST" })
        {
            WithTerminal(8, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, "A\x1b[44m\x1b[J\x1b[m"u8);
                if (blankLine) terminal.Receive(TerminalReceiveSource.Data, "\r\n"u8);
                var before = terminal.GetRows();
                var selection = new TerminalMatch(0, 0, 2, 0);
                var (surface, selected) = SelectRange(before, selection);
                string expected = blankLine ? "A\n" : "A";
                string copied = blankLine ? "A\r\n" : "A";
                selected.Check(expected, copied);
                if (update.Length == 0) terminal.Resize(9, 3);
                else terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(update));
                var after = terminal.GetRows();
                surface.SetSnapshot(after);
                selected.Check(expected, copied);
                var expectedRange = blankLine ? new TerminalMatch(0, 0, 1, 0) : new TerminalMatch(0, 0, 0, 1);
                if (after.MapMatchFrom(before, selection) != expectedRange)
                    throw new InvalidOperationException("Remapped the selection past its original text boundary.");
            });
        }
    }

    private static void SelectionEndsBeforeEmptyWrapContinuations()
    {
        foreach (string color in EraseBackgrounds)
        foreach (string update in new[] { "Z", "\r\nZ" })
        foreach (bool selectDocument in new[] { false, true })
        {
            WithTerminal(4, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"ABCDE\x1b[1;2H{color}\x1b[J\x1b[m"));
                var surface = new TerminalSurface();
                var before = terminal.GetRows();
                surface.SetSnapshot(before);
                if (selectDocument)
                    ((ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface)).DocumentRange.Select();
                else
                    surface.AutomationSelect(new TerminalMatch(0, 0, before.Count - 1, 0));
                var selected = new SelectionCheck(surface);
                selected.Check("A", "A");
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(update));
                surface.SetSnapshot(terminal.GetRows());
                Equal(selected.Document, update == "Z" ? "AZ" : "A\nZ");
                selected.Check("A", "A");
                terminal.Receive(TerminalReceiveSource.Data, "\x1b[HX"u8);
                surface.SetSnapshot(terminal.GetRows());
                CheckCopy(surface, null);
            });
        }
    }

    private static void SelectionSurvivesSkippedReflowSnapshots()
    {
        foreach (bool showIntermediate in new[] { false, true })
        {
            WithTerminal(4, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, "ABCDE\x1b[44m\x1b[J\x1b[m"u8);
                var (surface, selected) = SelectRange(terminal.GetRows(), new TerminalMatch(0, 0, 2, 0));
                selected.Check("ABCDE", "ABCDE");
                terminal.Resize(2, 3);
                if (showIntermediate) surface.SetSnapshot(terminal.GetRows());
                terminal.Resize(4, 3);
                surface.SetSnapshot(terminal.GetRows());
                selected.CheckEntireDocument("ABCDE");
                terminal.Resize(2, 3);
                terminal.Receive(TerminalReceiveSource.Data, "\x1b[HX"u8);
                terminal.Resize(4, 3);
                surface.SetSnapshot(terminal.GetRows());
                CheckCopy(surface, null);
            });
        }
    }

    private sealed class SelectionCheck
    {
        private readonly TerminalSurface surface;
        private readonly ITextProvider provider;
        private readonly ITextRangeProvider original;

        public SelectionCheck(TerminalSurface surface)
        {
            this.surface = surface;
            provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface);
            original = provider.GetSelection().Single();
        }

        public string Document => provider.DocumentRange.GetText(-1);

        private readonly bool backward;

        public SelectionCheck(TerminalSurface surface, ITextProvider provider, string query, bool backward = false)
        {
            this.surface = surface;
            this.provider = provider;
            this.backward = backward;
            original = Find(query);
            original.Select();
        }

        private ITextRangeProvider Find(string query, bool? last = null) => provider.DocumentRange.FindText(query, last ?? backward, false)
            ?? throw new InvalidOperationException($"Missing text [{query}].");

        public void CheckMatch(string query, string? context = null)
        {
            var expected = Find(query);
            foreach (var range in new[] { original, provider.GetSelection().Single() })
            {
                Equal(range.GetText(-1), query);
                if (!range.Compare(expected)) throw new InvalidOperationException($"Selection moved for [{query}]. {context}");
            }
            CheckCopy(surface, query.Replace("\n", "\r\n"));
        }

        public void CheckAfterEdit(string query, bool survives, string? survivingPrefix = null)
        {
            if (survives) CheckMatch(query);
            else CheckRetired(survivingPrefix);
        }

        public void CheckRetired(string? survivingPrefix = null)
        {
            if (surface.Selection != null) throw new InvalidOperationException("A retired range was reselected.");
            Equal(original.GetText(-1), "");
            if (survivingPrefix == "")
            {
                const TextPatternRangeEndpoint start = TextPatternRangeEndpoint.Start;
                if (original.CompareEndpoints(start, provider.DocumentRange, start) != 0)
                    throw new InvalidOperationException("The lost range did not collapse at the document start.");
            }
            else if (survivingPrefix != null)
            {
                const TextPatternRangeEndpoint end = TextPatternRangeEndpoint.End;
                var prefix = Find(survivingPrefix, false);
                var throughBoundary = original.Clone();
                throughBoundary.MoveEndpointByRange(TextPatternRangeEndpoint.Start, prefix, TextPatternRangeEndpoint.Start);
                Equal(throughBoundary.GetText(-1), survivingPrefix);
                if (original.CompareEndpoints(TextPatternRangeEndpoint.Start, prefix, end) != 0 ||
                    original.CompareEndpoints(end, prefix, end) != 0)
                    throw new InvalidOperationException($"Clipped range did not collapse after [{survivingPrefix}].");
            }
            CheckCopy(surface, null);
        }

        public void CheckEntireDocument(string expected)
        {
            Equal(Document, expected);
            Check(expected, expected);
        }

        public void Check(string expectedText, string expectedCopy)
        {
            Equal(original.GetText(-1), expectedText);
            Equal(provider.GetSelection().Single().GetText(-1), expectedText);
            CheckCopy(surface, expectedCopy);
        }
    }

    private static void CheckCopy(TerminalSurface surface, string? expected)
    {
        string? copied = null;
        surface.CopyTarget = value => copied = value;
        surface.Copy();
        if (expected is null)
        {
            if (copied is not null) throw new InvalidOperationException("Copied a display-only row.");
            return;
        }
        Equal(copied ?? throw new InvalidOperationException("Copy did not produce text."), expected);
    }

    private static readonly string[] EraseBackgrounds = ["", "\x1b[44m"];

    private static void SelectionOmitsErasedWrapPadding()
    {
        foreach (string color in EraseBackgrounds)
        foreach (var (input, expected) in new[]
        {
            ("ABCDE\x1b[1;2H", "A"),
            ("A  DE\x1b[1;4H", "A  "),
            ("界 BC\x1b[1;4H", "界 "),
        })
        {
            CheckReflowSelection(input, color, expected, [5]);
            CheckReflowSelection(input, color, expected, [2, 4]);
            CheckReflowSelection(input, color, expected, [2, 4], showIntermediate: false);
        }
    }

    private static void SelectionOmitsGapsBeforeErasedContinuations()
    {
        foreach (string color in EraseBackgrounds)
        foreach (string erase in new[] { "J", "K", "2X" })
        foreach (var (prefix, expected) in new[]
        {
            ("A\x1b[J\x1b[4G", "A"),
            ("A\x1b[4G", "A"),
            ("A\x1b[3G\t", "A  "),
            ("A  ", "A  "),
            ("A\t", "A  "),
            ("ABC", "ABC"),
        })
        {
            string input = prefix + "界\x1b[2;1H";
            CheckReflowSelection(input, color, expected, [5, 4], erase: erase);
            CheckReflowSelection(input, color, expected, [2, 4], erase: erase);
        }
    }

    private static void ReusingAnErasedWrapRestoresTheCopiedGap()
    {
        foreach (int width in new[] { 4, 8, 80 })
        foreach (string erase in new[] { "J", "K", "2X", "2P" })
        foreach (string color in EraseBackgrounds)
        foreach (bool displayErase in new[] { true, false })
            Check($"A\x1b[{width}G", "A", width, erase, color, displayErase);

        Check("A  ", "A  ", 4, "J", "", true);
        Check("A\t", "A  ", 4, "J", "", true);

        static void Check(string prefix, string erased, int width, string erase, string color, bool displayErase)
        {
            WithTerminal(width, 3, terminal =>
            {
                var surface = new TerminalSurface();
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                    $"{prefix}界\x1b[2;1H{color}\x1b[{erase}"));
                if (displayErase) CheckDocument(surface, terminal.GetRows(), erased, erased);

                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"\x1b[1;{width}H界"));
                string expected = "A" + new string(' ', width - 2) + "界";
                CheckDocument(surface, terminal.GetRows(), expected, expected);
                var selected = new SelectionCheck(surface);
                terminal.Resize(width + 1, 3);
                surface.SetSnapshot(terminal.GetRows());
                selected.CheckEntireDocument(expected);
            });
        }
    }

    private static void WideMarginEraseLeavesNoCopyText()
    {
        foreach (string color in EraseBackgrounds)
        foreach (int column in new[] { 3, 4 })
        {
            WithTerminal(4, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                    $"AB界Z\x1b[2;1H\x1b[J\x1b[1;{column}H{color}\x1b[1J\x1b[m"));
                var surface = new TerminalSurface();
                CheckDocument(surface, terminal.GetRows(), "", null);
                foreach (int width in new[] { 2, 5 })
                {
                    terminal.Resize(width, 3);
                    CheckDocument(surface, terminal.GetRows(), "", null);
                }
            });
        }
    }

    private static void SelectionKeepsExpandedTabAcrossReflow()
    {
        foreach (string color in EraseBackgrounds)
        {
            CheckReflowSelection("A\t界\x1b[2;1H", color, "A  ", [5]);
            CheckReflowSelection("A\t界\x1b[2;1H", color, "A  ", [2, 5]);
            CheckReflowSelection("界\t界\x1b[2;1H", color, "界 ", [2, 4]);
            CheckReflowSelection("A\t界\x1b[3;1H", color, "A  界", [2, 4]);
            foreach (int[] widths in new int[][] { [11], [8, 11], [2, 11] })
                CheckReflowSelection("A\tABC\x1b[1;9H", color, "A       ", widths, columns: 10);
        }
    }

    private static void CheckReflowSelection(string input, string color, string expected, int[] widths,
        bool showIntermediate = true, int columns = 4, string erase = "J")
    {
        WithTerminal(columns, 3, terminal =>
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(input + color + "\x1b[" + erase + "\x1b[m"));
            var surface = new TerminalSurface();
            SelectAllRows(surface, terminal.GetRows());
            var selected = new SelectionCheck(surface);
            selected.CheckEntireDocument(expected);
            for (int i = 0; i < widths.Length; i++)
            {
                terminal.Resize(widths[i], 3);
                if (!showIntermediate && i + 1 < widths.Length) continue;
                surface.SetSnapshot(terminal.GetRows());
                selected.CheckEntireDocument(expected);
            }
        });
    }

    private static void SelectionKeepsSplitTabWhenItRejoins()
    {
        foreach (string erase in new[] { "", "\x1b[J", "\x1b[44m\x1b[J\x1b[m" })
        foreach (var (width, narrow, text, expected) in new[]
        {
            (4, 2, "A\t", "A  "),
            (8, 4, "A\t", "A      "),
            (10, 7, "A\t\t", "A       "),
            (10, 8, "A\t\t", "A       "),
            (16, 8, "A\t\t", "A       "),
        })
        {
            WithTerminal(width, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(text + erase));
                var surface = new TerminalSurface();
                CheckDocument(surface, terminal.GetRows(), "A", "A");
                terminal.Resize(narrow, 3);
                CheckDocument(surface, terminal.GetRows(), expected, expected);
                var selected = new SelectionCheck(surface);
                terminal.Resize(width, 3);
                surface.SetSnapshot(terminal.GetRows());
                selected.CheckEntireDocument(expected);
            });
        }
    }

    private static void SelectionKeepsTabSuffixAfterPrefixRetires()
    {
        foreach (string color in EraseBackgrounds)
        foreach (int lines in new[] { 97, 98 })
        {
            WithTerminal(8, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes($"A\t界\x1b[2;1H{color}\x1b[J\x1b[m"));
                AdvanceHistory(terminal, lines);
                var before = terminal.GetRows();
                var suffix = new TerminalMatch(0, 4, 0, 7);
                var (surface, selected) = SelectRange(before, suffix);
                selected.Check("   ", "   ");
                terminal.Resize(3, 3);
                var after = terminal.GetRows();
                surface.SetSnapshot(after);
                selected.Check("   ", "   ");
                int first = lines == 98 ? 0 : 1;
                if (after.MapMatchFrom(before, suffix) != new TerminalMatch(first, 1, first + 1, 1))
                    throw new InvalidOperationException("The selected tab suffix moved within the retained text.");
                if (lines == 98 && after.MapMatchFrom(before, new TerminalMatch(0, 1, 0, 3)) is not null)
                    throw new InvalidOperationException("Retired tab spaces matched a different part of the tab.");
            });
        }
    }

    private static void ReflowPaintDoesNotChangeCopiedInput()
    {
        foreach (string input in new[] { "ABCDE", "ABCDEFGH", "ABCDEFGHI", "ABCDEFGHIJKL" })
        {
            WithTerminal(4, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data,
                    Encoding.UTF8.GetBytes($"{input}\x1b[2;2H\x1b[44m\x1b[J\x1b[m"));
                terminal.Resize(8, 3);
                CheckDocument(new TerminalSurface(), terminal.GetRows(), "ABCDE", "ABCDE");
            });
        }

        foreach (string color in EraseBackgrounds)
        foreach (var (edit, width, restore, expected) in new[]
        {
            ("\x1b[J", 7, "", "ABCDEFQ"),
            ("\x1b[J\u001b7\x1b[H", 7, "\u001b8", "ABCDEFQ"),
            ("", 8, "", "ABCDEFG  Q"),
        })
        {
            WithTerminal(8, 3, terminal =>
            {
                terminal.Receive(TerminalReceiveSource.Data,
                    Encoding.UTF8.GetBytes($"ABCDEFGH{color}\x1b[@\x1b[m界\x1b[2K"));
                terminal.Resize(3, 3);
                if (edit.Length != 0) terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(edit));
                terminal.Resize(width, 3);
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(restore + "Q"));
                CheckDocument(new TerminalSurface(), terminal.GetRows(), expected, expected);
            });
        }
    }

    private static void SelectAllRows(TerminalSurface surface, TerminalSnapshot view)
    {
        surface.SetSnapshot(view);
        surface.AutomationSelect(new TerminalMatch(0, 0, view.Count - 1, view[^1].Length));
    }

    private static void CheckDocument(TerminalSurface surface, TerminalSnapshot view, string expectedText, string? expectedCopy)
    {
        SelectAllRows(surface, view);
        CheckCopy(surface, expectedCopy);
        var provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface);
        Equal(provider.DocumentRange.GetText(-1), expectedText);
        Equal(provider.GetSelection().Single().GetText(-1), expectedText);
        provider.DocumentRange.Select();
        CheckCopy(surface, expectedCopy);
    }

    private static void TextProviderKeepsLogicalTextAndSurvivingRanges(TerminalOutput terminal)
    {
        var surface = new TerminalSurface();
        terminal.Receive(TerminalReceiveSource.Data, "ABCDEFGHIJKL\r\nZ"u8);
        surface.SetSnapshot(terminal.GetRows());
        var peer = (TerminalAutomationPeer)UIElementAutomationPeer.CreatePeerForElement(surface);
        ITextProvider provider = peer;
        ITextRangeProvider all = provider.DocumentRange;
        Equal(all.GetText(-1), "ABCDEFGHIJKL\nZ");
        Equal(all.GetText(5), "ABCDE");
        ITextRangeProvider match = all.FindText("GHI", backward: false, ignoreCase: false)!;
        Equal(match.GetText(-1), "GHI");
        terminal.Resize(3, 3);
        var resized = terminal.GetRows();
        surface.SetSnapshot(resized);
        Equal(match.GetText(-1), "GHI");
        all = provider.DocumentRange;
        Equal(all.FindText("cDeF", backward: true, ignoreCase: true)!.GetText(-1), "CDEF");
        Equal(all.FindText("L\nZ", backward: false, ignoreCase: false)!.GetText(-1), "L\nZ");
        var displayed = all.Clone();
        displayed.ExpandToEnclosingUnit(TextUnit.Line);
        Equal(displayed.GetText(-1), "ABC");
        if (displayed.Move(TextUnit.Line, 1) != 1)
            throw new InvalidOperationException("UI Automation could not move across a soft-wrap boundary.");
        Equal(displayed.GetText(-1), "DEF");
        terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(string.Concat(Enumerable.Repeat("\r\nnext", 150))));
        var retired = terminal.GetRows();
        surface.SetSnapshot(retired);
        Equal(match.GetText(-1), "");
        if (!provider.DocumentRange.GetText(-1).EndsWith("next", StringComparison.Ordinal))
            throw new InvalidOperationException("The UIA provider did not expose the complete retained range.");

        string line = "needle" + new string('x', 1018);
        var largeRows = Enumerable.Range(0, 33_000).Select(index =>
            new TerminalSnapshot.Row(index, index, 0, line, false, default, null, null, 0)).ToArray();
        surface.SetSnapshot(new TerminalSnapshot(largeRows, false, 0, 0, 1024, 1, 0,
            false, TerminalCursorShape.Block, false, default));
        all = provider.DocumentRange;
        Equal(all.FindText("Needle", backward: true, ignoreCase: true)!.GetText(-1), "needle");
        all.ExpandToEnclosingUnit(TextUnit.Character);
        if (all.Move(TextUnit.Character, 1) != 1)
            throw new InvalidOperationException("A large UIA document blocked character navigation.");
        Equal(all.GetText(-1), "e");
        try
        {
            _ = provider.DocumentRange.GetText(-1);
            throw new InvalidOperationException("The full UIA document exceeded its budget without failing.");
        }
        catch (InvalidOperationException error) when (error.Message.Contains("snapshot budget", StringComparison.Ordinal)) { }
    }

    private static void TextProviderMovesByPinnedUnicodeCharacters()
    {
        var terminal = new TerminalOutput();
        terminal.Receive(TerminalReceiveSource.Data, "A👩‍💻B"u8);
        var (surface, provider) = CreateTextProvider(terminal.GetRows());
        ITextRangeProvider range = provider.DocumentRange;
        range.ExpandToEnclosingUnit(TextUnit.Character);
        Equal(range.GetText(-1), "A");
        if (range.Move(TextUnit.Character, 1) != 1)
            throw new InvalidOperationException("The UIA range did not advance a character.");
        Equal(range.GetText(-1), "👩‍💻");
        range.MoveEndpointByUnit(TextPatternRangeEndpoint.End, TextUnit.Character, -1);
        Equal(range.GetText(-1), "");

        var saturated = new TerminalOutput(columns: 6, retainedRowLimit: 100, screenRows: 3);
        try
        {
            string retained = "👩" + new string('\u0301', 254) + "\u200D";
            byte[] bytes = Encoding.UTF8.GetBytes(retained + "💻😀");
            for (int index = 0; index < bytes.Length; index += 7)
                saturated.Receive(TerminalReceiveSource.Data, bytes.AsSpan(index, Math.Min(7, bytes.Length - index)));
            surface.SetSnapshot(saturated.GetRows());
            range = provider.DocumentRange;
            range.ExpandToEnclosingUnit(TextUnit.Character);
            Equal(range.GetText(-1), retained);
            var anchor = range.Clone();
            if (range.Move(TextUnit.Character, 1) != 1)
                throw new InvalidOperationException("The UIA range split or joined the bounded stored span.");
            Equal(range.GetText(-1), "😀");
            saturated.Resize(4, 3);
            surface.SetSnapshot(saturated.GetRows());
            Equal(anchor.GetText(-1), retained);
            saturated.Receive(TerminalReceiveSource.Data, "\u001b[?1049halternate"u8);
            surface.SetSnapshot(saturated.GetRows());
            Equal(provider.DocumentRange.GetText(-1), "alternate");
            saturated.Receive(TerminalReceiveSource.Data, "\u001b[?1049l"u8);
            surface.SetSnapshot(saturated.GetRows());
            Equal(provider.DocumentRange.GetText(-1), retained + "😀");
            byte[] tail = Encoding.UTF8.GetBytes(string.Concat(Enumerable.Repeat("\r\ntail", 120)));
            saturated.Receive(TerminalReceiveSource.Data, tail);
            surface.SetSnapshot(saturated.GetRows());
            Equal(anchor.GetText(-1), "");
        }
        finally
        {
            terminal.ReleaseNativeState();
            saturated.ReleaseNativeState();
        }
    }
}
