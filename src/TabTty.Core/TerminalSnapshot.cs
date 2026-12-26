using System.Collections;
using System.Runtime.InteropServices;

namespace TabTty.Core;

public readonly record struct TerminalMatch(int StartRow, int StartOffset, int EndRow, int EndOffset);

[StructLayout(LayoutKind.Sequential)]
internal readonly record struct TerminalTextPosition(int Start, int End, ushort Column, ushort Width);

public sealed class TerminalSnapshot : IReadOnlyList<string>
{
    internal readonly record struct Row(long Id, long LogicalId, long LogicalOffset, string Text,
        bool SoftWrapToNext, ReadOnlyMemory<TerminalCell> EagerCells,
        ResourceReservation? TextMemory, ResourceReservation? CellMemory, long DisplayRevision,
        CompactTerminalCells? DeferredCells = null, TerminalTextPosition[]? Positions = null,
        ushort DisplayWrapColumns = 0, ulong FirstGlyphId = 0, ulong[]? ElementIds = null)
    {
        public long EntryRevision { get; init; }
        public (long Row, long Revision) IncomingBreak => (Id, EntryRevision);

        public ReadOnlyMemory<TerminalCell> Cells => DeferredCells is null ? EagerCells : DeferredCells.GetCells();

        public ulong ElementId(int index) => ElementIds != null ? ElementIds[index]
            : FirstGlyphId == 0 ? 0 : FirstGlyphId + (uint)index;

        public int ElementCount => ElementIds?.Length ?? Text.Length;
        public ulong HighestElementId => ElementCount == 0 ? 0 : ElementIds?.Max() ?? ElementId(ElementCount - 1);
        public int ElementIndex(int offset) => Positions == null ? offset : SpanIndex(Positions, offset);
        public int ElementStart(int index) => Positions?[index].Start ?? index;
        public int ElementColumn(int index) => Positions?[index].Column ?? index;

        public int ClippedTextEnd(int limit, ulong lastElementId)
        {
            if (Positions is not { } spans) return Math.Min(limit, Text.Length);
            for (int i = 0; i < spans.Length; i++)
            {
                var span = spans[i];
                // Discard a straddling glyph in full. At the margin only
                // marks already present at the cut belong to the prefix.
                if (span.Column + span.Width > limit ||
                    span.Column == limit && ElementId(i) > lastElementId)
                    return span.Start;
            }
            return Text.Length;
        }

        public ulong WideGlyphAt(int column)
        {
            if (Positions is not { } spans) return 0;
            for (int i = 0; i < spans.Length && spans[i].Column <= column; i++)
                if (spans[i].Width > 1 && spans[i].Column + spans[i].Width > column)
                    return ElementId(i);
            return 0;
        }

        public bool HasNarrowGlyph(ulong id, int before = int.MaxValue)
        {
            int index = IndexOf(id);
            return index >= 0 && index < before && (Positions == null || Positions[index].Width == 1);
        }

        public ulong LastNarrowGlyph()
        {
            int index = ElementCount - 1;
            while (index >= 0 && Positions?[index].Width == 0) index--;
            return index >= 0 && (Positions == null || Positions[index].Width == 1) ? ElementId(index) : 0;
        }

        public int? WideGlyphEnd(ulong id)
        {
            int index = IndexOf(id);
            return index >= 0 && Positions is { } spans && spans[index].Width > 1 ? spans[index].End : null;
        }

        // Only explicit ID arrays can carry marks and tab columns that
        // are absent from the cut's glyph records. A mark in the second
        // cell of a wide glyph can outlive it without being its successor.
        public bool HasSurvivingSuccessor(int index, Row after, ulong ceiling)
        {
            if (ElementIds == null || after.ElementIds == null ||
                after.LastCommonElement(this, after.ElementCount, ceiling) is not { There: var old })
                return false;
            return old > index && (Positions is not { } spans ||
                spans[old].Column >= spans[index].Column + spans[index].Width);
        }

        public int IndexOf(ulong id)
        {
            if (ElementIds != null) return Array.IndexOf(ElementIds, id);
            return FirstGlyphId != 0 && id >= FirstGlyphId && id - FirstGlyphId < (ulong)Text.Length
                ? (int)(id - FirstGlyphId) : -1;
        }

        // Look back in display order. Inserts, overwrites and format marks
        // can leave the IDs in either row out of sequence.
        public (int Here, int There)? LastCommonElement(Row other, int end, ulong ceiling = ulong.MaxValue)
        {
            bool allowIndex = other.ElementIds is { Length: > 1024 };
            for (int i = end - 1; i >= 0; i--)
            {
                ulong id = ElementId(i);
                if (id == 0 || id > ceiling) continue;
                int found = other.IndexOf(id);
                if (found >= 0) return (i, found);
                // Dense rows have constant-time lookup. For a large explicit
                // row, avoid scanning all its surviving marks for every loss.
                if (!allowIndex || i == 0 || other.ElementIds is not { } ids) continue;
                ResourceReservation memory;
                try { memory = ApplicationResources.LayoutCache.Reserve(24L + sizeof(ulong) * ids.LongLength); }
                catch (ResourceLimitException) { allowIndex = false; continue; }
                using (memory)
                {
                    var sorted = (ulong[])ids.Clone();
                    Array.Sort(sorted);
                    for (int j = i - 1; j >= 0; j--)
                    {
                        id = ElementId(j);
                        if (id != 0 && id <= ceiling && Array.BinarySearch(sorted, id) >= 0)
                            return (j, other.IndexOf(id));
                    }
                    return null;
                }
            }
            return null;
        }
    }
    private readonly Row[] rows;
    private readonly ResourceReservation? memory;
    private readonly Dictionary<long, int>? indices;
    private Dictionary<long, int>? logicalIndices;
    private readonly object terminalIdentity;
    internal bool IsSameScreen(TerminalSnapshot previous) =>
        terminalIdentity == previous.terminalIdentity && IsAlternateScreen == previous.IsAlternateScreen;
    public bool IsAlternateScreen { get; }
    internal long LayoutEpoch { get; init; }
    internal DisplayLayout? Layout { get; init; }
    [StructLayout(LayoutKind.Sequential)]
    internal readonly record struct GlyphRun(ulong First, ulong Last);
    internal readonly record struct ClipEdge(bool Split, int TextEnd, GlyphRun Rightmost, GlyphRun[]? Earlier);
    internal sealed record AlternateClip(long Epoch, int Columns, ulong LastElementId,
        Dictionary<long, ClipEdge>? Edges, AlternateClip? Previous, ResourceReservation Memory)
    {
        internal int RetainedEnd(long rowId) =>
            Edges != null && Edges.TryGetValue(rowId, out var edge) && edge.Split ? Columns - 1 : Columns;

        // A format mark at the cut can survive past the last intact glyph.
        internal int VisibleEnd(long rowId) =>
            Edges != null && Edges.TryGetValue(rowId, out var edge) ? edge.TextEnd : Columns;

        internal AlternateClip? FirstRemovingClip(long previousEpoch, Row before, int index, Row after)
        {
            if (Epoch <= previousEpoch) return null;
            ulong ceiling = before.HighestElementId;
            if (before.HasSurvivingSuccessor(index, after, ceiling)) return null;

            // An insertion can push an element past a wider cut after it
            // survived a narrower one. Walk backwards to the last cut that
            // retained the element or an original successor.
            AlternateClip? removed = null;
            for (var cut = this; cut != null && cut.Epoch > previousEpoch; cut = cut.Previous)
            {
                if (cut.KeptGlyphAtOrAfter(before, index, ceiling)) break;
                removed = cut;
            }
            return removed;
        }

        private bool KeptGlyphAtOrAfter(Row before, int index, ulong ceiling)
        {
            if (Edges == null || !Edges.TryGetValue(before.Id, out var edge) || edge.Rightmost.Last == 0)
                return false;
            // A newer export may have skipped presentation. IDs are assigned
            // monotonically, so the first run reaching this row's last issued
            // ID contains the rightmost glyph from that older presentation.
            var run = edge.Rightmost;
            if (run.First > ceiling && edge.Earlier != null)
                foreach (var prior in edge.Earlier)
                    if (prior.First <= ceiling) { run = prior; break; }
            return run.First <= ceiling && before.IndexOf(Math.Min(run.Last, ceiling)) >= index;
        }
    }
    internal AlternateClip? Clip { get; init; }

    private AlternateClip? NarrowestClip(TerminalSnapshot previous)
    {
        AlternateClip? narrowest = null;
        for (var cut = Clip; cut != null && cut.Epoch > previous.LayoutEpoch; cut = cut.Previous)
            narrowest = cut;
        return narrowest;
    }
    internal BoundaryChanges? CurrentChanges { get; init; }

    [StructLayout(LayoutKind.Sequential)]
    internal readonly record struct ReflowOrigin(long RowId, long Columns, long TrailingMarks,
        long CellMarks, long Line)
        : IComparable<ReflowOrigin>
    {
        public int CompareTo(ReflowOrigin other) => RowId.CompareTo(other.RowId);
        public long PrecedingMarks(bool atCell) => atCell ? CellMarks : TrailingMarks;
    }

    // Keep only edits between layouts. Unchanged resizes share a single
    // tail and no snapshot holds a reference to a later snapshot.
    internal sealed class DisplayLayout
    {
        internal ReflowPath? Following;
        internal volatile ReflowOrigins? Origins;
    }

    internal sealed class ReflowPath
    {
        internal volatile BoundaryChanges? Changes;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal readonly record struct ReflowChange(long Line, long Start, long Marks, long Delta,
        long MarkDelta, long CellMarks, long CellMarkDelta, long Destination)
    {
        internal long PrecedingMarks(bool atCell) => atCell ? CellMarks : Marks;
    }

    internal readonly record struct DisplayPosition(long Line, long Column, long Ordinal, bool AtCell, bool End)
    {
        // At an exact boundary only an exclusive end belongs to the prefix.
        internal bool Precedes(ReflowChange change)
        {
            if (Column != change.Start) return Column < change.Start;
            long preceding = change.PrecedingMarks(AtCell);
            return Ordinal < preceding || End && Ordinal == preceding;
        }
    }

    internal readonly record struct DisplayInterval(DisplayPosition First, DisplayPosition Last);

    internal sealed record BoundaryChanges(ReflowChange[] Rows, ResourceReservation Memory)
    {
        internal long Epoch;
        internal ReflowOrigins? Joins;
        internal readonly ReflowPath Next = new();
        internal readonly bool HasRemovals = Array.Exists(Rows, change => change.Destination == 0);

        // A split puts the two ends on different lines. Carry each piece
        // separately so a later deletion in either one remains visible.
        internal DisplayInterval? MapInterval(DisplayInterval interval, ref List<DisplayInterval>? pieces)
        {
            var (first, last) = interval;
            if (Apply(first, false) is not { } left || Apply(last, false) is not { } right) return null;
            long destination = first.Line;
            foreach (var change in Rows)
            {
                if (change.Line != first.Line) continue;
                if (!first.Precedes(change))
                {
                    destination = change.Destination;
                    continue;
                }
                if (last.Precedes(change)) break;
                if (change.Destination == 0) return null;
                if (change.Destination == destination) continue;
                var cut = new DisplayPosition(first.Line, change.Start, change.Marks, false, true);
                if (Apply(cut, false) is not { } end) return null;
                (pieces ??= []).Add(new(left, end));
                if (Apply(cut with { End = false }, false) is not { } start) return null;
                left = start;
                destination = change.Destination;
            }
            return new(left, right);
        }

        internal DisplayPosition? Apply(DisplayPosition point, bool collapseRemoved)
        {
            var (line, column, ordinal, atCell, end) = point;
            long delta = 0, marks = 0, destination = line;
            DisplayPosition? removed = null;
            foreach (var change in Rows)
            {
                if (change.Line != line) continue;
                if (point.Precedes(change))
                {
                    // During an undisplayed layout a later fragment may
                    // shift left over removed cells. Its new start bounds
                    // the preceding fragment, including its exclusive end.
                    if (removed.HasValue) break;
                    long limit = change.Start + change.Delta;
                    if (change.Destination == destination && change.Delta < delta &&
                        (column + delta > limit || column + delta == limit && !end))
                        return null;
                    break;
                }
                if (change.Destination == 0)
                {
                    // The preceding fragment owns the exclusive end at the
                    // beginning of a run of removed continuations.
                    removed ??= new(destination, change.Start + delta, change.Marks, false, true);
                    continue;
                }
                removed = null;
                if (change.Start == column) marks = atCell ? change.CellMarkDelta : change.MarkDelta;
                delta = change.Delta;
                destination = change.Destination;
            }
            // Wrap edits are relative to the former head. Only then can
            // the endpoint be placed in the line that absorbed that head.
            if (removed is { } boundary)
            {
                if (!collapseRemoved) return null;
                (line, column, ordinal, atCell, end) = boundary;
            }
            else
            {
                column += delta;
                ordinal += marks;
                line = destination;
            }
            if (Joins?.Find(line) is { } join)
            {
                line = join.Line;
                if (column == 0) ordinal += join.PrecedingMarks(atCell);
                column += join.Columns;
            }
            return new(line, column, ordinal, atCell, end);
        }
    }

    internal sealed record ReflowOrigins(ReflowOrigin[] Rows, ResourceReservation Memory)
    {
        internal ReflowOrigin? Find(long id)
        {
            int index = Array.BinarySearch(Rows, new ReflowOrigin(id, 0, 0, 0, 0));
            return index < 0 ? null : Rows[index];
        }
    }
    public int Count => rows.Length;
    internal int TextRowCount { get; init; }
    internal long RetiredDisplayUnits { get; init; }
    internal long RetiredDisplayColumns { get; init; }
    internal long RetiredTrailingMarks { get; init; }
    internal long RetiredCellMarks { get; init; }
    public string this[int index] => rows[index].Text;
    public int CursorRow { get; }
    public int CursorColumn { get; }
    internal bool CaretAfterMargin { get; init; }
    public int Columns { get; }
    public int ScreenRows { get; }
    public int ScreenStartRow { get; }
    public bool CursorVisible { get; }
    public TerminalCursorShape CursorShape { get; }
    public bool CursorBlink { get; }
    public TerminalMouseMode Mouse { get; }
    internal (int Start, int End) StoredSpanAt(int row, int offset)
    {
        var content = rows[row];
        if (offset >= content.Text.Length) return (offset, offset);
        if (content.Positions is not { } spans) return (offset, offset + 1);
        TerminalTextPosition span = spans[SpanIndex(spans, offset)];
        return (span.Start, span.End);
    }

    private static int SpanIndex(TerminalTextPosition[] spans, int offset)
    {
        int low = 0, high = spans.Length;
        while (low < high)
        {
            int mid = low + (high - low) / 2;
            if (spans[mid].End <= offset) low = mid + 1;
            else high = mid;
        }
        return low;
    }

    internal (int Start, int End) ColumnRange(int row, int start, int end)
    {
        var content = rows[row];
        if (content.Positions is not { } spans) return (start, end);
        int index = SpanIndex(spans, start);
        int left = index < spans.Length ? spans[index].Column : ColumnEnd(spans, 0, spans.Length - 1);
        if (end <= start || index == spans.Length) return (left, left);
        return (left, ColumnEnd(spans, index, SpanIndex(spans, end - 1)));
    }

    private static int ColumnEnd(TerminalTextPosition[] spans, int first, int last)
    {
        // Glyphs do not overlap, but trailing format marks can sit in
        // the second cell of the last wide glyph in this range.
        int end = spans[last].Column;
        while (last > first && spans[last].Width == 0) last--;
        return Math.Max(end, spans[last].Column + spans[last].Width);
    }

    internal (int Leading, int Trailing) TextBoundary(int row, double column)
    {
        var content = rows[row];
        if (content.Positions is not { } spans)
        {
            int offset = Math.Clamp((int)Math.Floor(column + 0.5), 0, content.Text.Length);
            return (offset, offset);
        }
        int trailing = 0;
        foreach (var span in spans)
        {
            if (span.Width == 0) continue;
            if (column < span.Column + span.Width / 2.0) return (span.Start, trailing);
            trailing = span.End;
        }
        return (content.Text.Length, trailing);
    }

    // A wrap has two hit-test positions for the same text boundary. Marks
    // on either side of it are outside a drag that starts or ends there.
    internal TerminalMatch? MouseSelection(int first, int start, int last, int end)
    {
        while (first < last && start == this[first].Length && IsSoftWrapped(first))
            start = TextBoundary(++first, 0).Leading;
        while (last > first && end == 0 && IsSoftWrapped(last - 1))
            end = TextBoundary(--last, Columns).Trailing;
        if (first == last && start >= end) return null;
        return new(first, start, last, MouseSelectionEnd(last, end));
    }

    // TextBoundary keeps the whole trailing mark run separate for reflow.
    // A mouse selection includes marks inside the last selected wide glyph.
    private int MouseSelectionEnd(int row, int trailing)
    {
        if (trailing == 0 || rows[row].Positions is not { } spans) return trailing;
        int index = SpanIndex(spans, trailing - 1);
        int endColumn = spans[index].Column + spans[index].Width;
        while (++index < spans.Length && spans[index].Width == 0 && spans[index].Column < endColumn)
            trailing = spans[index].End;
        return trailing;
    }

    internal (int Start, int End) VisibleText(int row, int firstColumn, int endColumn)
    {
        var content = rows[row];
        if (content.Positions is not { } spans)
            return (Math.Min(firstColumn, content.Text.Length), Math.Min(endColumn, content.Text.Length));
        int first = content.Text.Length, end = first;
        foreach (var span in spans)
        {
            if (span.Column >= endColumn) break;
            if (span.Width == 0 ? span.Column < firstColumn : span.Column + span.Width <= firstColumn) continue;
            if (first == content.Text.Length) first = span.Start;
            end = span.End;
        }
        return (first, end);
    }

    internal (int Start, int End) RowOffsets(TerminalMatch range, int row) =>
        (row == range.StartRow ? range.StartOffset : 0,
         row == range.EndRow ? range.EndOffset : this[row].Length);

    internal int? ZeroWidthColumn(int row, int start, int end)
    {
        if (rows[row].Positions is not { } spans) return null;
        int index = SpanIndex(spans, start);
        if (index == spans.Length || spans[index].Start >= end || spans[index].Width != 0) return null;
        int column = spans[index].Column;
        for (; index < spans.Length && spans[index].Start < end; index++)
            if (spans[index].Width != 0) return null;
        return column;
    }

    public bool IsSoftWrapped(int row) => rows[row].SoftWrapToNext;
    public ReadOnlyMemory<TerminalCell> GetCells(int row) => rows[row].Cells;
    internal (long Id, long Revision) DisplayIdentity(int row) => (rows[row].Id, rows[row].DisplayRevision);

    internal bool TryGetIndex(long id, out int index)
    {
        if (indices is not null) return indices.TryGetValue(id, out index);
        index = 0;
        return rows.Length == 1 && rows[0].Id == id;
    }

    internal bool TryGetRow(long id, out Row row)
    {
        bool found = TryGetIndex(id, out int index);
        row = found ? rows[index] : default;
        return found;
    }

    private static Dictionary<long, int>? IndexRows(Row[] rows, TerminalSnapshot? previous)
    {
        if (rows.Length <= 1) return null;
        // The index is immutable and can outlive the rows it originally described.
        if (previous is not null && previous.Count == rows.Length)
        {
            int index = 0;
            while (index < rows.Length && rows[index].Id == previous.rows[index].Id) index++;
            if (index == rows.Length) return previous.indices;
        }
        var result = new Dictionary<long, int>(rows.Length);
        for (int index = 0; index < rows.Length; index++) result.Add(rows[index].Id, index);
        return result;
    }

    internal bool HasSameHighlightText(TerminalSnapshot previous)
    {
        if (ReferenceEquals(this, previous)) return true;
        if (TextRowCount != previous.TextRowCount) return false;
        // Trailing rows added only for background paint cannot change matches in the retained text.
        return HasSameHighlightText(previous, (0, TextRowCount), (0, TextRowCount));
    }

    internal bool HasSameHighlightText(TerminalSnapshot previous, (int First, int End) before,
        (int First, int End) after)
    {
        if (!IsSameScreen(previous) || before.End - before.First != after.End - after.First) return false;
        // New output normally changes the tail. Shared row text makes unchanged rows cheap to compare.
        for (int index = after.End - 1, prior = before.End - 1; index >= after.First; index--, prior--)
        {
            Row current = rows[index], old = previous.rows[prior];
            // Reflow may replace a continuation's physical row even when
            // the next published frame restores the original text offsets.
            if (!SameRowStart(current, old)) return false;
            if (current.SoftWrapToNext != old.SoftWrapToNext || current.Text != old.Text)
                return false;
        }
        return true;
    }

    private static bool SameRowStart(in Row current, in Row old) =>
        current.Id == old.Id || current.LogicalId == old.LogicalId && current.LogicalOffset == old.LogicalOffset;

    internal bool HasSameLogicalText(TerminalSnapshot previous, (int First, int End) before, (int First, int End) after) =>
        HasSameHighlightText(previous, before, after) || SameTextAcrossWraps(previous, before, after);

    // A zero-width mark can cross a wrap on rewrite even at a fixed width.
    // Start at the tail so new output normally fails on the first comparison.
    private bool SameTextAcrossWraps(TerminalSnapshot previous, (int First, int End) before, (int First, int End) after)
    {
        if (!IsSameScreen(previous)) return false;
        int sourceEnd = before.End, targetEnd = after.End;
        while (sourceEnd > before.First && targetEnd > after.First)
        {
            int source = previous.LineStart(sourceEnd - 1);
            int target = LineStart(targetEnd - 1);
            if (source < before.First || target < after.First ||
                !SameLine(previous, source, sourceEnd, target, targetEnd)) return false;
            sourceEnd = source;
            targetEnd = target;
        }
        return sourceEnd == before.First && targetEnd == after.First;
    }

    // Row ranges are half open. A TerminalMatch instead names the row
    // containing its exclusive UTF-16 end offset.
    internal (int First, int End) WholeLines(int first, int end)
    {
        first = Math.Max(first, 0);
        end = Math.Min(end, Count);
        return first >= end ? default : (LineStart(first), LineEnd(end - 1));
    }

    internal TerminalMatch LogicalLine(int row) => LineAnchor(LineStart(row), LineEnd(row));

    private TerminalMatch LineAnchor(int first, int end) => new(first, 0, end - 1, this[end - 1].Length);

    private int LineStart(int row)
    {
        while (row > 0 && IsSoftWrapped(row - 1)) row--;
        return row;
    }

    private int LineEnd(int first)
    {
        while (first + 1 < Count && IsSoftWrapped(first)) first++;
        return first + 1;
    }

    // Compare displayed UTF-16 units across arbitrary wrap boundaries.
    // Physical gaps, empty continuations and mark offsets need no joined string.
    private bool SameLine(TerminalSnapshot previous, int source, int sourceEnd, int target, int targetEnd)
    {
        if (!SameRowStart(rows[target], previous.rows[source])) return false;
        if (source + 1 == sourceEnd && target + 1 == targetEnd) return previous[source] == this[target];
        int left = 0, right = 0;
        while (true)
        {
            while (source < sourceEnd && left == previous[source].Length) { source++; left = 0; }
            while (target < targetEnd && right == this[target].Length) { target++; right = 0; }
            if (source == sourceEnd || target == targetEnd) return source == sourceEnd && target == targetEnd;
            int length = Math.Min(previous[source].Length - left, this[target].Length - right);
            if (!previous[source].AsSpan(left, length).SequenceEqual(this[target].AsSpan(right, length))) return false;
            left += length;
            right += length;
        }
    }

    private TerminalMatch? MapUnchangedLine(TerminalSnapshot previous, TerminalMatch anchor)
    {
        if (!IsSameScreen(previous)) return null;
        var old = previous.rows[anchor.StartRow];
        if (!TryGetIndex(old.Id, out int first) && !LogicalIndices.TryGetValue(old.LogicalId, out first)) return null;
        if (first > 0 && IsSoftWrapped(first - 1)) return null;
        int end = LineEnd(first);
        return SameLine(previous, anchor.StartRow, anchor.EndRow + 1, first, end)
            ? LineAnchor(first, end) : null;
    }

    internal TerminalMatch? MapHighlightLine(TerminalSnapshot previous, TerminalMatch anchor)
    {
        // An identical rewrite can replace input identities. Prefer matching
        // by logical text, just as for the shared search highlights.
        if (MapUnchangedLine(previous, anchor) is { } line) return line;
        if (MapMatchFrom(previous, anchor) is not { StartOffset: 0 } match ||
            match.EndOffset != this[match.EndRow].Length) return null;
        // An input-based mapping ends at the selected text. Reflow can
        // restore empty continuations on either side of that text.
        var (first, end) = WholeLines(match.StartRow, match.EndRow + 1);
        for (int row = first; row < match.StartRow; row++)
            if (this[row].Length != 0) return null;
        for (int row = match.EndRow + 1; row < end; row++)
            if (this[row].Length != 0) return null;
        return LineAnchor(first, end);
    }

    // Shared hits and the result of a pending move follow the text. An
    // established outline follows the original elements through MapMatchFrom.
    internal bool TryMapSearchResults(TerminalSnapshot previous, Span<TerminalMatch> matches, out bool rowTextChanged)
    {
        rowTextChanged = !HasSameHighlightText(previous);
        if (!rowTextChanged) return true;
        if (!SameTextAcrossWraps(previous, (0, previous.TextRowCount), (0, TextRowCount))) return false;
        ProjectSearchRun(previous, matches, 0, 0);
        return true;
    }

    // Compare layout row by row. An edit elsewhere in the same pane
    // cannot mask a change to a wrap or a combining mark at a pane edge.
    internal bool SameSearchLayout(TerminalSnapshot previous, TerminalSearch.Viewport view)
    {
        if (ReferenceEquals(this, previous)) return true;
        if (view.End > Count || view.End > previous.Count) return false;
        int end = Math.Min(view.End, Math.Min(TextRowCount, previous.TextRowCount));
        for (int row = view.First; row < end; row++)
        {
            ref readonly var current = ref rows[row];
            ref readonly var old = ref previous.rows[row];
            if (!SameRowStart(current, old) || current.SoftWrapToNext != old.SoftWrapToNext) return false;
            if (current.Text != old.Text)
            {
                // A fragment can exchange text with its neighbors without
                // changing the logical line. Edits to unwrapped lines with
                // cached hits are already detected by KeepSearchHighlights.
                if (current.SoftWrapToNext || row > 0 && IsSoftWrapped(row - 1)) return false;
                continue;
            }
            if (current.Positions != old.Positions &&
                VisibleText(row, view.Left, view.Right) != previous.VisibleText(row, view.Left, view.Right))
                return false;
        }
        return true;
    }

    internal bool TryMapSearchMove(TerminalSnapshot previous, ref TerminalMatch? found)
    {
        Span<TerminalMatch> hits = found is { } hit ? [hit] : [];
        if (!TryMapSearchResults(previous, hits, out _)) return false;
        if (!hits.IsEmpty) found = hits[0];
        return true;
    }

    // Group adjacent hits on a logical line so an unrelated text change
    // requires just one comparison and projection per unchanged line.
    internal TerminalMatch[] KeepSearchHighlights(TerminalSnapshot previous, TerminalMatch[] matches,
        out bool editedHitLine)
    {
        editedHitLine = false;
        int kept = 0;
        for (int i = 0; i < matches.Length;)
        {
            var line = previous.LogicalLine(matches[i].StartRow);
            int start = i++;
            while (i < matches.Length && matches[i].StartRow <= line.EndRow)
                i++;
            if (MapUnchangedLine(previous, line) is { } mapped)
            {
                var run = matches.AsSpan(start, i - start);
                ProjectSearchRun(previous, run, line.StartRow, mapped.StartRow);
                run.CopyTo(matches.AsSpan(kept));
                kept += run.Length;
            }
            else
            {
                // Even when every input survives, insertion or deletion can
                // move an existing hit across a pane edge.
                editedHitLine = true;
                for (int j = start; j < i; j++)
                    if (MapMatchFrom(previous, matches[j]) is { } hit) matches[kept++] = hit;
            }
        }
        return kept == matches.Length ? matches : matches[..kept];
    }

    private void ProjectSearchRun(TerminalSnapshot previous, Span<TerminalMatch> matches, int source, int target)
    {
        var starts = new SearchOffset(source, target);
        var ends = new SearchOffset(source, target);
        foreach (ref var match in matches)
        {
            var start = starts.Project(previous, this, match.StartRow, match.StartOffset, end: false);
            var end = ends.Project(previous, this, match.EndRow, match.EndOffset, end: true);
            match = new(start.Row, start.Offset, end.Row, end.Offset);
        }
    }

    // Retained literal matches are sorted in document order. Advance each
    // endpoint independently so adjacent matches can overlap.
    private struct SearchOffset(int sourceStart, int targetStart)
    {
        private int source = sourceStart, target = targetStart;
        private long sourceBase, targetBase;

        internal (int Row, int Offset) Project(TerminalSnapshot previous, TerminalSnapshot latest,
            int row, int offset, bool end)
        {
            while (source < row) sourceBase += previous[source++].Length;
            long last = sourceBase + offset;
            // At a boundary the exclusive end belongs to the preceding
            // fragment, while a start skips any empty continuations.
            while (target + 1 < latest.TextRowCount &&
                last - targetBase >= latest[target].Length + (end ? 1L : 0L))
                targetBase += latest[target++].Length;
            return (target, (int)(last - targetBase));
        }
    }

    internal TerminalSnapshot(Row[] rows, bool isAlternateScreen, int cursorRow, int cursorColumn, int columns,
        int screenRows, int screenStartRow, bool cursorVisible, TerminalCursorShape cursorShape, bool cursorBlink,
        TerminalMouseMode mouse, ResourceQuota? budget = null, ResourceReservation? admittedCopies = null,
        TerminalSnapshot? previous = null, object? terminalIdentity = null)
    {
        this.terminalIdentity = terminalIdentity ?? new();
        long charge = rows.LongLength * 264 + 256;
        memory = admittedCopies?.Separate(charge) ?? budget?.Reserve(charge);
        this.rows = rows;
        TextRowCount = rows.Length;
        indices = IndexRows(rows, previous);
        IsAlternateScreen = isAlternateScreen;
        CursorRow = cursorRow;
        CursorColumn = cursorColumn;
        Columns = columns;
        ScreenRows = screenRows;
        ScreenStartRow = screenStartRow;
        CursorVisible = cursorVisible;
        CursorShape = cursorShape;
        CursorBlink = cursorBlink;
        Mouse = mouse;
    }

    public IEnumerator<string> GetEnumerator() => rows.Select(static row => row.Text).GetEnumerator();
    IEnumerator IEnumerable.GetEnumerator() => GetEnumerator();

    public TerminalMatch? Find(string query, bool matchCase, TerminalMatch? current = null, bool backwards = false,
        CancellationToken cancellationToken = default)
    {
        TerminalMatch? first = null;
        TerminalMatch? last = null;
        TerminalMatch? previous = null;
        foreach (TerminalMatch match in FindMatches(query, matchCase, cancellationToken))
        {
            first ??= match;
            last = match;
            int relation = current is { } anchor
                ? match.StartRow != anchor.StartRow ? match.StartRow.CompareTo(anchor.StartRow) :
                    match.StartOffset.CompareTo(anchor.StartOffset)
                : 0;
            if (!backwards && (current is null || relation > 0)) return match;
            if (backwards && relation < 0) previous = match;
        }
        return backwards ? previous ?? last : first;
    }

    internal IEnumerable<TerminalMatch> FindMatchesBackwards(string query, bool matchCase, CancellationToken token,
        int? startRow = null)
    {
        if (query.Length is 0 or > 1024 || query.Contains('\n') || query.Contains('\r') || IsAlternateScreen)
            yield break;
        var comparison = matchCase ? StringComparison.Ordinal : StringComparison.OrdinalIgnoreCase;
        string carry = "";
        int firstRow = startRow ?? Count - 1;
        for (int row = firstRow + 1; row < Count && rows[row - 1].SoftWrapToNext && carry.Length < query.Length - 1; row++)
        {
            token.ThrowIfCancellationRequested();
            string next = rows[row].Text;
            carry += next[..Math.Min(next.Length, query.Length - 1 - carry.Length)];
        }
        for (int row = firstRow; row >= 0; row--)
        {
            token.ThrowIfCancellationRequested();
            string prefix = rows[row].Text;
            string text = prefix + (rows[row].SoftWrapToNext ? carry : "");
            for (int limit = Math.Min(text.Length, prefix.Length + query.Length - 1); limit >= query.Length;)
            {
                int offset = text.AsSpan(0, limit).LastIndexOf(query.AsSpan(), comparison);
                if (offset < 0) break;
                limit = offset + query.Length - 1;
                int endRow = row;
                int endOffset = offset + query.Length;
                while (endOffset > rows[endRow].Text.Length)
                    endOffset -= rows[endRow++].Text.Length;
                yield return new(row, offset, endRow, endOffset);
            }
            carry = text[..Math.Min(text.Length, query.Length - 1)];
        }
    }

    public IEnumerable<TerminalMatch> FindMatches(string query, bool matchCase,
        CancellationToken cancellationToken = default)
        => FindMatchesFrom(query, matchCase, 0, cancellationToken);

    internal IEnumerable<TerminalMatch> FindMatchesFrom(string query, bool matchCase, int firstRow,
        CancellationToken cancellationToken, int endRow = int.MaxValue)
    {
        if (query.Length is 0 or > 1024 || query.Contains('\n') || query.Contains('\r') || IsAlternateScreen)
            yield break;

        var comparison = matchCase ? StringComparison.Ordinal : StringComparison.OrdinalIgnoreCase;
        string carry = "";
        for (int row = firstRow; row < Math.Min(Count, endRow); row++)
        {
            cancellationToken.ThrowIfCancellationRequested();
            string text = carry + rows[row].Text;
            int search = 0;
            while (search <= text.Length - query.Length)
            {
                int offset = text.IndexOf(query, search, comparison);
                if (offset < 0) break;
                int end = offset + query.Length;
                int startRow = row;
                int startOffset = offset - carry.Length;
                while (startOffset < 0)
                    startOffset += rows[--startRow].Text.Length;
                yield return new TerminalMatch(startRow, startOffset, row, end - carry.Length);
                search = offset + 1;
            }

            carry = rows[row].SoftWrapToNext ? text[^Math.Min(text.Length, query.Length - 1)..] : "";
        }
    }

    // A drag can outlive the text that supplied either endpoint.
    private bool ContainsRange(TerminalMatch range) =>
        (uint)range.StartRow < (uint)TextRowCount &&
        range.EndRow >= range.StartRow && range.EndRow < Count &&
        (uint)range.StartOffset <= (uint)rows[range.StartRow].Text.Length &&
        (uint)range.EndOffset <= (uint)rows[range.EndRow].Text.Length &&
        (range.StartRow != range.EndRow || range.StartOffset <= range.EndOffset);

    // Anchor a selection before a resize or a received line break can turn
    // a paint-only row into a different row of text.
    internal TerminalMatch? TextSelection(TerminalMatch range)
    {
        if (!ContainsRange(range)) return null;
        int last = range.EndRow, offset = range.EndOffset;
        if (last >= TextRowCount)
        {
            if (offset != 0) return null;
            last = TextRowCount - 1;
            offset = rows[last].Text.Length;
        }
        // At a soft boundary the exclusive end belongs to the preceding
        // text. A hard break, even before an empty line, is selectable.
        while (last > range.StartRow && offset == 0 && rows[last - 1].SoftWrapToNext)
            offset = rows[--last].Text.Length;
        return range with { EndRow = last, EndOffset = offset };
    }

    public TerminalMatch? MapMatchFrom(TerminalSnapshot previous, TerminalMatch match)
    {
        return previous.TextSelection(match) is { } selected
            ? MapNavigationRangeFrom(previous, previous.AnchorRange(selected))?.Match : null;
    }

    // Keep the side of a soft boundary even while a wider layout has
    // joined its rows. Empty rows can share both the offset and the side.
    internal readonly record struct WrapAffinity(bool Trailing, long? EmptyColumns,
        bool WideContinuation = false, bool IsCaret = false);
    internal readonly record struct AnchoredRange(TerminalMatch Match, WrapAffinity Start, WrapAffinity End);

    internal AnchoredRange AnchorRange(TerminalMatch match, WrapAffinity? start = null, WrapAffinity? end = null)
    {
        var first = start ?? AffinityAt(match.StartRow, match.StartOffset, end: false);
        bool collapsed = match.StartRow == match.EndRow && match.StartOffset == match.EndOffset;
        return new(match, first, end ?? (collapsed ? first : AffinityAt(match.EndRow, match.EndOffset, end: true)));
    }

    internal (int Offset, WrapAffinity Affinity) CaretAt(int row, int column)
    {
        var (leading, trailing) = TextBoundary(row, column);
        // At the midpoint of a wide glyph the text offset already points
        // past it, but the caret still belongs to the glyph's second cell.
        if (trailing > 0 && ColumnRange(row, trailing - 1, trailing).End > column)
            return (leading, new(true, null, WideContinuation: true, IsCaret: true));
        return (leading, AffinityAt(row, leading, end: false, column: column) with { IsCaret = true });
    }

    internal WrapAffinity AffinityAt(int row, int offset, bool end, int? column = null)
    {
        bool margin = column is > 0 && column == rows[row].DisplayWrapColumns && rows[row].SoftWrapToNext;
        if (rows[row].Text.Length != 0)
        {
            if (column is int cursor && offset == rows[row].Text.Length)
            {
                // The outgoing margin stays on the preceding row at an
                // exact fit, even if an erase left a gap before it.
                int textEnd = ColumnRange(row, 0, offset).End;
                return new(margin, Math.Max(0, cursor - textEnd));
            }
            return new(offset != 0 && (end || offset == rows[row].Text.Length), null);
        }
        return new(margin, GapBeforeEmptyRow(row) + column.GetValueOrDefault());
    }

    private long GapBeforeEmptyRow(int row)
    {
        // A wide glyph can wrap before the margin. Only the columns
        // traversed by the native cursor separate these fragments.
        long gap = 0;
        while (row > 0 && rows[row - 1].SoftWrapToNext)
        {
            var prior = rows[--row];
            gap += prior.DisplayWrapColumns;
            if (prior.Text.Length == 0) continue;
            gap -= ColumnRange(row, 0, prior.Text.Length).End;
            break;
        }
        return gap;
    }

    private bool StartsWithBreak(TerminalMatch match) =>
        match.StartRow < match.EndRow && match.StartOffset == this[match.StartRow].Length &&
        !IsSoftWrapped(match.StartRow);

    private bool FitsClip(TerminalMatch match, int width, AlternateClip? clip)
    {
        for (int row = match.StartRow; row <= match.EndRow; row++)
        {
            // A mark on the clipped boundary can outlive a wide glyph
            // that occupied the same cell before the cut.
            var (start, end) = RowOffsets(match, row);
            int boundary = start == end && clip != null ? clip.RetainedEnd(rows[row].Id) : width;
            if (ColumnRange(row, start, end).End > boundary) return false;
        }
        return true;
    }

    // A line range can end at the start of the following physical row.
    // Preserve that boundary until the range is used as a text selection.
    internal AnchoredRange? MapNavigationRangeFrom(TerminalSnapshot previous, AnchoredRange range)
    {
        var match = range.Match;
        if (!IsSameScreen(previous) || !previous.ContainsRange(match) ||
            match.EndRow >= previous.TextRowCount) return null;
        bool caret = match.StartRow == match.EndRow && match.StartOffset == match.EndOffset;
        return MapByPosition(previous, range, caret) ??
            (caret ? null : FindShiftedRange(previous, match));
    }

    private AnchoredRange? MapByPosition(TerminalSnapshot previous, AnchoredRange range, bool caret)
    {
        var (match, startAffinity, endAffinity) = range;
        bool reflowed = Columns != previous.Columns || LayoutEpoch != previous.LayoutEpoch;
        if (IsAlternateScreen)
        {
            var clip = NarrowestClip(previous);
            int limit = clip?.Columns ?? Columns;
            if (limit <= previous.Columns && !previous.FitsClip(match, limit, clip))
            {
                // Cells may shift both before the cut and after expansion.
                // Their IDs survive only if they were present at the cut.
                return null;
            }
        }
        int length = match.EndRow - match.StartRow + 1;
        long anchor = previous.rows[match.StartRow].Id;
        // Height changes retain physical rows, including empty continuations.
        // Width changes can reuse the first row ID after the caret wraps.
        // After a width round trip the same ID and text may refer to a
        // different cell. Follow the recorded edits even for repeated text.
        bool projectsGap = reflowed && (startAffinity.EmptyColumns > 0 || endAffinity.EmptyColumns > 0);
        // Alternate rows are clipped in place. A width change can remove
        // their soft wraps without moving any surviving cell.
        bool physicalRows = IsAlternateScreen ||
            !projectsGap && Columns == previous.Columns && previous.Layout == Layout;
        if (physicalRows &&
            TryGetIndex(anchor, out int start) && start + length <= TextRowCount)
        {
            bool sameRows = true;
            for (int index = 0; index < length; index++)
            {
                Row now = rows[start + index], old = previous.rows[match.StartRow + index];
                sameRows &= now.Id == old.Id && (index == length - 1 || now.SoftWrapToNext == old.SoftWrapToNext);
            }
            var candidate = match with { StartRow = start, EndRow = start + length - 1 };
            var left = startAffinity;
            var right = endAffinity;
            if (sameRows && !ReferenceEquals(this, previous))
            {
                int Rebase(Endpoint endpoint, ref WrapAffinity affinity)
                {
                    var (before, offset) = EndpointOf(match, endpoint);
                    int after = EndpointOf(candidate, endpoint).Row;
                    if (previous.rows[before].DisplayRevision == rows[after].DisplayRevision ||
                        previous.rows[before].Positions == null && rows[after].Positions == null) return offset;
                    var local = LocateDisplayAnchor(new(previous, before, before), offset, affinity,
                        end: endpoint == Endpoint.End && !caret);
                    return (int)MapDisplayOffset(local, new(after, after), ref affinity);
                }
                candidate = candidate with
                {
                    StartOffset = Rebase(Endpoint.Start, ref left),
                    EndOffset = Rebase(Endpoint.End, ref right)
                };
            }
            if (sameRows && ContainsRange(candidate) && EqualRange(previous, match, candidate))
            {
                // An edit can change the gap before a surviving blank row.
                // Preserve the column within that row, including a caret
                // carried from a wider layout.
                WrapAffinity Refresh(Endpoint endpoint, WrapAffinity affinity)
                {
                    int oldRow = EndpointOf(match, endpoint).Row;
                    int newRow = EndpointOf(candidate, endpoint).Row;
                    if (affinity.EmptyColumns is not long gap || previous[oldRow].Length != 0 ||
                        ReferenceEquals(previous, this)) return affinity;
                    // The preceding gap is now part of the displayed text.
                    // Stay before any spaces received on this continuation.
                    if (this[newRow].Length != 0) return AffinityAt(newRow, 0, end: false);
                    long column = gap - previous.GapBeforeEmptyRow(oldRow);
                    return affinity with { EmptyColumns = GapBeforeEmptyRow(newRow) + Math.Max(0, column) };
                }
                left = Refresh(Endpoint.Start, left);
                right = caret && startAffinity == endAffinity ? left : Refresh(Endpoint.End, right);
                return new(candidate, left, right);
            }
        }
        // A coalesced resize can return to the original width after reflow
        // replaced every physical row between the two displayed snapshots.
        bool startsWithBreak = previous.StartsWithBreak(match);
        if (!caret && !SelectedFragmentsSurvive(previous, match)) return null;
        // Editing the preceding line can move a hard break even without reflow.
        if (!reflowed && !startsWithBreak) return null;
        bool singlePoint = caret && startAffinity == endAffinity;
        var first = MapPoint(previous, match.StartRow, match.StartOffset, ref startAffinity,
            startsWithBreak ? PointKind.BeforeBreak : PointKind.Start);
        var last = singlePoint ? first : MapPoint(previous, match.EndRow, match.EndOffset, ref endAffinity,
            caret ? PointKind.Start : PointKind.End);
        if (first is null || last is null || last.Value.Row >= TextRowCount || first.Value.Row >= TextRowCount)
            return null;
        // A range spanning only a wrap can collapse when that wrap vanishes.
        if (last.Value.CompareTo(first.Value) < 0) last = first;
        var remapped = new TerminalMatch(first.Value.Row, first.Value.Offset, last.Value.Row, last.Value.Offset);
        return EqualRange(previous, match, remapped)
            ? new(remapped, startAffinity, singlePoint ? startAffinity : endAffinity)
            : null;
    }

    // ICH and DCH move surviving input within a row. Look up the original
    // elements only if the ordinary display coordinates no longer match.
    private AnchoredRange? FindShiftedRange(TerminalSnapshot previous, TerminalMatch match)
    {
        // A deleted interval in the old coordinates may have contained
        // different input by the time it was removed. Rows without input
        // identities still need their original boundaries.
        if (match.StartRow != match.EndRow && !SelectedFragmentsSurvive(previous, match, byIdentity: true))
            return null;

        if (FindShiftedEndpoint(previous, match, Endpoint.Start) is not { } left ||
            FindShiftedEndpoint(previous, match, Endpoint.End) is not { } right) return null;
        var shifted = new TerminalMatch(left.Row, left.Offset, right.Row, right.Offset);
        return ContainsRange(shifted) && EqualRange(previous, match, shifted) ? AnchorRange(shifted) : null;
    }

    private enum Endpoint { Start, End }

    private static (int Row, int Offset) EndpointOf(TerminalMatch match, Endpoint endpoint) =>
        endpoint == Endpoint.Start ? (match.StartRow, match.StartOffset) : (match.EndRow, match.EndOffset);

    private (int Row, int Offset)? FindShiftedEndpoint(TerminalSnapshot previous, TerminalMatch match,
        Endpoint endpoint)
    {
        bool end = endpoint != Endpoint.Start;
        var (source, offset) = EndpointOf(match, endpoint);
        // A layout gap has no identity. Measure inwards to the first
        // selected input, crossing soft wraps but never a hard break.
        int gap = 0;
        int step = end ? -1 : 1;
        while (end ? source > match.StartRow || offset > match.StartOffset
                   : source < match.EndRow || offset < match.EndOffset)
        {
            var old = previous.rows[source];
            if (end ? offset == 0 : offset == old.Text.Length)
            {
                int before = end ? source - 1 : source;
                if (!previous.IsSoftWrapped(before))
                {
                    var affinity = new WrapAffinity(true, null);
                    if (MapPoint(previous, before, previous[before].Length, ref affinity, PointKind.BeforeBreak)
                        is not { } boundary) return null;
                    return end ? WithGap(boundary.Row + 1, 0, gap, forward: true)
                        : WithGap(boundary.Row, boundary.Offset, gap, forward: false);
                }
                source += step;
                offset = end ? previous[source].Length : 0;
                continue;
            }
            int unit = end ? offset - 1 : offset;
            int index = old.ElementIndex(unit);
            ulong id = old.ElementId(index);
            if (id != 0)
            {
                foreach (int row in ElementRows(previous, source))
                {
                    int found = rows[row].IndexOf(id);
                    if (found < 0) continue;
                    int within = offset - old.ElementStart(index);
                    return WithGap(row, rows[row].ElementStart(found) + within, gap, forward: end);
                }
                return null;
            }
            gap++;
            offset += step;
        }
        return null;
    }

    private (int Row, int Offset)? WithGap(int row, int offset, int gap, bool forward)
    {
        if ((uint)row >= (uint)TextRowCount || (uint)offset > (uint)this[row].Length) return null;
        // Count only layout gaps still present beside the shifted input.
        // An old gap can now be part of a multi-unit glyph.
        while (gap > 0)
        {
            int unit = forward ? offset : offset - 1;
            if ((uint)unit < (uint)this[row].Length)
            {
                if (rows[row].ElementId(rows[row].ElementIndex(unit)) != 0) return null;
                offset += forward ? 1 : -1;
                gap--;
            }
            else if (forward && row + 1 < TextRowCount && IsSoftWrapped(row))
            {
                row++;
                offset = 0;
            }
            else if (!forward && row > 0 && IsSoftWrapped(row - 1))
                offset = this[--row].Length;
            else return null;
        }
        return (row, offset);
    }

    private IEnumerable<int> ElementRows(TerminalSnapshot previous, int source)
    {
        if (Layout == previous.Layout)
        {
            int continuation = -1;
            if (TryGetIndex(previous.rows[source].Id, out int row) && row < TextRowCount)
            {
                yield return row;
                // A variation selector can widen the last glyph and wrap it
                // onto the next row without changing the layout or its ID.
                if (row + 1 < TextRowCount && IsSoftWrapped(row))
                {
                    continuation = row + 1;
                    yield return continuation;
                }
            }
            // The wrap may have appeared and disappeared between snapshots.
            // A new break can separate the same rows after the glyph moved.
            if (source + 1 < previous.TextRowCount &&
                TryGetIndex(previous.rows[source + 1].Id, out int next) &&
                next != continuation && next < TextRowCount &&
                (previous.IsSoftWrapped(source) || rows[next].EntryRevision != previous.rows[source + 1].EntryRevision))
                yield return next;
            yield break;
        }
        var from = SourceFor(previous, source);
        // A resize can put the last narrow glyph at the margin before
        // it widens. The next row may have been a separate line then.
        var nextRow = source + 1 < previous.TextRowCount &&
            (previous.IsSoftWrapped(source) || previous.rows[source].LastNarrowGlyph() != 0)
            ? SourceFor(previous, source + 1) : null;
        if ((from ?? nextRow) is not { } fragment) yield break;
        long? nextLine = nextRow is { } following
            ? following.Origin?.Line ?? previous.rows[following.Row].LogicalId : null;
        foreach (long line in DestinationLines(fragment, nextLine))
        {
            if (!LogicalIndices.TryGetValue(line, out int first)) continue;
            for (int i = first; i < TextRowCount && rows[i].LogicalId == line; i++)
                yield return i;
        }
    }

    private (int Row, int Offset)? SurvivingPrefixEnd(TerminalSnapshot previous, int source, int end)
    {
        while (true)
        {
            var old = previous.rows[source];
            int best = -1;
            (int Row, int Offset)? result = null;
            foreach (int row in ElementRows(previous, source))
            {
                if (old.LastCommonElement(rows[row], end) is not { } match || match.Here <= best) continue;
                // A collapse uses the current end, including any new marks.
                best = match.Here;
                int start = rows[row].ElementStart(match.There);
                result = (row, StoredSpanAt(row, start).End);
                if (best == end - 1) break;
            }
            if (result != null || source == 0) return result;
            if (!previous.IsSoftWrapped(source - 1)) return WidenedEndAcrossBreak(previous, source - 1);
            end = previous.rows[--source].ElementCount;
            if (Layout != previous.Layout && source > 0 && previous.IsSoftWrapped(source - 1))
                return ReflowedPrefixEnd(previous, source);
        }
    }

    // A variation selector can turn an explicit break into a wrap and
    // replace the next row's first cells with the same, now wider glyph.
    private (int Row, int Offset)? WidenedEndAcrossBreak(TerminalSnapshot previous, int outgoing)
    {
        var before = previous.rows[outgoing];
        ulong id = before.LastNarrowGlyph();
        if (id == 0) return null;
        var affinity = new WrapAffinity(true, null);
        if (MapPoint(previous, outgoing, before.Text.Length, ref affinity, PointKind.BeforeBreak) != null)
            return null;
        // The glyph must have moved into the following line. An insertion
        // can replace a break while the widened glyph stays on its own line.
        foreach (int row in ElementRows(previous, outgoing + 1))
            if (rows[row].WideGlyphEnd(id) is int end) return (row, end);
        return null;
    }

    // Reflow can retire thousands of fragments of a single logical line.
    // Search the remaining prefix in batches, in reverse display order,
    // instead of scanning every destination row for each lost fragment.
    private (int Row, int Offset)? ReflowedPrefixEnd(TerminalSnapshot previous, int source)
    {
        // Bound the two arrays to 3 MiB. Under layout cache pressure use
        // smaller stack batches and keep the same search order.
        const int batchLimit = 256 * 1024, stackLimit = 512;
        int first = previous.LogicalIndices[previous.rows[source].LogicalId];
        int count = 0;
        for (int i = source; i >= first && count < batchLimit; i--)
            count = Math.Min(batchLimit, count + previous.rows[i].ElementCount);

        ResourceReservation? memory = null;
        if (count > stackLimit)
        {
            long bytes = 48L + (sizeof(ulong) + sizeof(int)) * count;
            try { memory = ApplicationResources.LayoutCache.Reserve(bytes); }
            catch (ResourceLimitException) { count = stackLimit; }
        }
        using (memory)
        {
            Span<ulong> ids = memory == null ? stackalloc ulong[count] : new ulong[count];
            Span<int> order = memory == null ? stackalloc int[count] : new int[count];
            int used = 0;
            for (int row = source; row >= first; row--)
            {
                var old = previous.rows[row];
                for (int i = old.ElementCount - 1; i >= 0; i--)
                {
                    ulong id = old.ElementId(i);
                    if (id == 0) continue;
                    ids[used] = id;
                    order[used] = used;
                    if (++used < count) continue;
                    if (LastSurvivingElement(ids, order) is { } match) return match;
                    used = 0;
                }
            }
            return used == 0 ? null : LastSurvivingElement(ids[..used], order[..used]);
        }
    }

    // IDs are unique within a terminal, including across splits and joins.
    // A smaller ordinal means a later element in the old prefix.
    private (int Row, int Offset)? LastSurvivingElement(Span<ulong> ids, Span<int> order)
    {
        ids.Sort(order);
        int best = ids.Length;
        (int Row, int Offset)? result = null;
        for (int row = 0; row < TextRowCount; row++)
        {
            var current = rows[row];
            for (int i = 0; i < current.ElementCount; i++)
            {
                ulong id = current.ElementId(i);
                if (id < ids[0] || id > ids[^1]) continue;
                int found = ids.BinarySearch(id);
                if (found < 0 || order[found] >= best) continue;
                best = order[found];
                result = (row, StoredSpanAt(row, current.ElementStart(i)).End);
                if (best == 0) return result;
            }
        }
        return result;
    }

    public int MapViewportRowFrom(TerminalSnapshot previous, int row)
    {
        if (!IsSameScreen(previous) || Count == 0) return 0;
        if (row < 0 || row >= previous.Count) return 0;
        if (Columns == previous.Columns && TryGetIndex(previous.rows[row].Id, out int index)) return index;
        var affinity = previous.AffinityAt(row, 0, end: false);
        return MapPoint(previous, row, 0, ref affinity)?.Row ?? 0;
    }

    private readonly record struct SourceRows(TerminalSnapshot View, int First, int Row,
        ReflowOrigin? Origin = null);
    private readonly record struct DestinationRows(int First, int Last);
    private readonly record struct RetiredPrefix(long Columns, long TrailingMarks, long CellMarks);

    private SourceRows? SourceFor(TerminalSnapshot previous, int row)
    {
        if (previous.Layout == Layout || previous.Layout == null) return new(previous, row, row);
        // Line heads have an implicit origin. A missing continuation was
        // removed before reflow, even if its old column now contains text.
        var origin = previous.Layout.Origins?.Find(previous.rows[row].Id);
        if (origin == null && row > 0 && previous.IsSoftWrapped(row - 1)) return null;
        return new(previous, row, row, origin);
    }

    private IEnumerable<BoundaryChanges> ChangesSince(ReflowPath path)
    {
        while (path.Changes is { } edits && edits.Epoch <= LayoutEpoch)
        {
            yield return edits;
            path = edits.Next;
        }
        if (CurrentChanges != null) yield return CurrentChanges;
    }

    // A shift can put the element on either side of a later split. Only
    // search lines reached from this fragment, including subsequent joins.
    private HashSet<long> DestinationLines(SourceRows from, long? continuation = null)
    {
        HashSet<long> lines = [from.Origin?.Line ?? from.View.rows[from.Row].LogicalId];
        if (continuation is long next) lines.Add(next);
        if (from.View.Layout?.Following is not { } path) return lines;
        foreach (var edits in ChangesSince(path))
        {
            foreach (var change in edits.Rows)
                if (change.Destination != 0 && lines.Contains(change.Line))
                    lines.Add(change.Destination);
            if (edits.Joins is { } joins)
                foreach (var join in joins.Rows)
                    if (lines.Contains(join.RowId)) lines.Add(join.Line);
        }
        return lines;
    }

    // Two consecutive marks in the string can belong to different cells
    // of a wide glyph and its following boundary. Anchor the endpoint to
    // the selected mark, including for an exclusive end.
    private (int Column, int Ordinal)? MarkAt(int row, int offset, bool end)
    {
        int unit = end ? offset - 1 : offset;
        if (unit < 0 || rows[row].Positions is not { } spans) return null;
        int index = SpanIndex(spans, unit);
        if (index >= spans.Length || spans[index].Width != 0) return null;
        int first = index, column = spans[index].Column;
        while (first > 0 && spans[first - 1].Column == column && spans[first - 1].Width == 0) first--;
        return (column, index - first);
    }

    private long FindMark(int row, int last, long column, long ordinal, long prefix, bool end)
    {
        for (int i = row; i <= last && rows[i].LogicalId == rows[row].LogicalId; i++)
        {
            if (rows[i].Positions is { } spans)
                foreach (var span in spans)
                {
                    if (span.Column > column) break;
                    if (span.Column == column && span.Width == 0 && ordinal-- == 0)
                        return prefix + (end ? span.End : span.Start);
                }
            if (column != ColumnRange(i, 0, this[i].Length).End) break;
            prefix += this[i].Length;
            column = 0;
        }
        return -1;
    }

    private long LeadingMarksAfterWrap(int row, int last)
    {
        long count = 0;
        for (int next = row + 1; next <= last && rows[next].LogicalId == rows[row].LogicalId; next++)
        {
            int marks = TextBoundary(next, 0).Leading;
            count += marks;
            if (marks < this[next].Length) break;
        }
        return count;
    }

    private readonly record struct DisplayAnchor(DisplayPosition Position, long OriginalMarks,
        int WithinSpan, bool StartsGlyph);

    // Capture the stored cell and the offset within its glyph separately.
    // Marks inside a wide glyph participate in the trailing run of text,
    // but only marks at the same cell contribute to an individual mark's ordinal.
    private static DisplayAnchor LocateDisplayAnchor(SourceRows from, int offset, WrapAffinity affinity, bool end)
    {
        var (view, first, row, origin) = from;
        var span = view.StoredSpanAt(row, offset);
        var mark = affinity.IsCaret ? null : view.MarkAt(row, offset, end);
        int column = mark?.Column ?? view.ColumnRange(row, 0, span.Start).End;
        var boundary = view.TextBoundary(row, column);
        long columns = column + (origin?.Columns ?? 0);
        long preceding = column == 0 && origin is { } incoming
            ? incoming.PrecedingMarks(mark.HasValue) : 0;
        for (int prior = row - 1; origin == null && prior >= first; prior--)
        {
            int width = view.ColumnRange(prior, 0, view[prior].Length).End;
            if (columns == 0)
            {
                if (!mark.HasValue) preceding += view[prior].Length - view.TextBoundary(prior, width).Trailing;
                else if (view.MarkAt(prior, view[prior].Length, end: true) is { } last && last.Column == width)
                    preceding += last.Ordinal + 1;
            }
            columns += width;
        }
        long ordinal = preceding + (mark is { } cell ? cell.Ordinal + (end ? 1 : 0) : span.Start - boundary.Trailing);
        var point = new DisplayPosition(origin?.Line ?? view.rows[row].LogicalId, columns, ordinal, mark.HasValue, end);
        return new(point, preceding + boundary.Leading - boundary.Trailing, offset - span.Start,
            !end && span.Start == boundary.Leading && span.End > span.Start);
    }

    // The two endpoints can both survive while a continuation between
    // them is removed and replaced with identical text. Check each original
    // fragment in the coordinate system of the edit that removed it.
    private bool SelectedFragmentsSurvive(TerminalSnapshot previous, TerminalMatch match, bool byIdentity = false)
    {
        if (previous.Layout == Layout)
        {
            // Neither height changes nor alternate-page resizes reflow rows.
            // MapPoint checks the two outer rows, but not those between them.
            for (int row = match.StartRow + 1; row < match.EndRow; row++)
                if (!TryGetIndex(previous.rows[row].Id, out _)) return false;
            return true;
        }
        if (previous.Layout?.Following is not { } path) return true;
        bool checkIntervals = ChangesSince(path).Any(edits => edits.HasRemovals);
        if (!checkIntervals && match.StartRow == match.EndRow) return true;

        for (int row = match.StartRow; row <= match.EndRow; row++)
        {
            var (start, end) = previous.RowOffsets(match, row);
            bool interior = row > match.StartRow && row < match.EndRow;
            if (start == end && !interior) continue;
            if (SourceFor(previous, row) is not { } from) return false;
            // A hard line head has no explicit origin. Follow it through
            // joins and splits before checking that its line still exists.
            if (!checkIntervals && !interior) continue;
            if (byIdentity && start < end &&
                previous.SelectedElements(new(row, start, row, end)).Any(id => id != 0)) continue;
            if (TrackPosition(from, start, default, PointKind.Start, intervalEnd: end) is not { } mapped ||
                !LogicalIndices.ContainsKey(mapped.Position.Line)) return false;
        }
        return true;
    }

    private DisplayAnchor? TrackPosition(SourceRows from, int offset, WrapAffinity affinity,
        PointKind kind, int? intervalEnd = null)
    {
        var anchor = LocateDisplayAnchor(from, offset, affinity, kind is PointKind.End or PointKind.Collapse);
        if (from.View.Layout == Layout || from.View.Layout?.Following is not { } path) return anchor;
        DisplayPosition? limit = intervalEnd is int lastOffset
            ? LocateDisplayAnchor(from, lastOffset, default, end: true).Position : null;
        long prefix = from.Origin == null && from.First == 0 ? from.View.RetiredDisplayColumns : 0;
        var point = anchor.Position with { Column = anchor.Position.Column + prefix };
        if (limit is { } right) limit = right with { Column = right.Column + prefix };

        List<DisplayInterval>? pieces = null;
        foreach (var edits in ChangesSince(path))
        {
            if (limit is { } last)
            {
                // New pieces are already in the destination layout.
                int count = pieces?.Count ?? 0;
                for (int i = 0; i < count; i++)
                {
                    if (edits.MapInterval(pieces![i], ref pieces) is not { } part) return null;
                    pieces![i] = part;
                }
                if (edits.MapInterval(new(point, last), ref pieces) is not { } mappedInterval) return null;
                point = mappedInterval.First;
                limit = mappedInterval.Last;
                continue;
            }
            if (edits.Apply(point, kind == PointKind.Collapse) is not { } mapped) return null;
            point = mapped;
        }
        if (pieces != null)
            foreach (var part in pieces)
                if (!LogicalIndices.ContainsKey(part.First.Line)) return null;
        if (point.Line == anchor.Position.Line) point = point with { Column = point.Column - prefix };
        return anchor with { Position = point };
    }

    private long MapDisplayOffset(DisplayAnchor anchor, DestinationRows to,
        ref WrapAffinity affinity, RetiredPrefix retired = default)
    {
        var (target, last) = to;
        var point = anchor.Position;
        long columns = point.Column - retired.Columns;
        if (columns < 0) return -1;
        long prefix = 0;
        for (int i = target; i <= last && rows[i].LogicalId == rows[target].LogicalId; i++)
        {
            int width = ColumnRange(i, 0, this[i].Length).End;
            if (columns <= width)
            {
                if (point.AtCell)
                {
                    long ordinalAtCell = point.Ordinal - (point.End ? 1 : 0);
                    if (i == target && columns == 0) ordinalAtCell -= retired.CellMarks;
                    return FindMark(i, last, columns, ordinalAtCell, prefix, point.End);
                }
                // Resolve the actual cell when a pair of narrow glyphs
                // replaces a wide glyph, or the reverse.
                if (affinity.IsCaret)
                {
                    int cell = (int)columns - (affinity.WideContinuation ? 1 : 0);
                    if (cell < 0) return -1;
                    var caret = CaretAt(i, cell);
                    if (affinity.WideContinuation || caret.Affinity.WideContinuation)
                        affinity = caret.Affinity;
                    // At the incoming side the insertion point follows any
                    // marks carried onto the next row by the new wrap.
                    if (cell == width && !affinity.Trailing && affinity.EmptyColumns is not > 0)
                        return prefix + caret.Offset + LeadingMarksAfterWrap(i, last);
                    return prefix + caret.Offset;
                }
                var boundary = TextBoundary(i, columns);
                // Marks at this column may be on either side of a soft
                // wrap, including a fragment containing only marks.
                long leading = boundary.Leading;
                if (columns == width) leading += LeadingMarksAfterWrap(i, last);
                // Keep a character's start after any marks newly inserted
                // before it. A range within the marks keeps its local offset.
                long ordinal = point.Ordinal;
                if (i == target && columns == 0 && retired.TrailingMarks > 0)
                {
                    ordinal -= Math.Min(anchor.OriginalMarks, retired.TrailingMarks);
                    if (ordinal < 0) return -1;
                }
                long mapped = anchor.StartsGlyph ? leading : Math.Min(leading, boundary.Trailing + ordinal);
                return prefix + mapped + anchor.WithinSpan;
            }
            columns -= width;
            prefix += this[i].Length;
        }
        return prefix + columns + anchor.WithinSpan;
    }

    internal (int Row, int Offset)? NearestBoundary(TerminalSnapshot previous, TerminalMatch lost)
    {
        if (CollapsePosition(previous, lost) is not { } point) return null;
        // FindText can start inside a grapheme. Once its range is lost,
        // never leave the insertion point inside the replacement.
        var span = StoredSpanAt(point.Row, point.Offset);
        int offset = point.Offset - span.Start <= span.End - point.Offset ? span.Start : span.End;
        return (point.Row, offset);
    }

    // The alternate resize can break a wrap after a widening glyph
    // displaced the selected cell. Follow that glyph across the old wrap.
    private bool CoveredByWidenedPredecessor(int row, int index, Row current)
    {
        ulong id = current.WideGlyphAt(rows[row].ElementColumn(index));
        if (id == 0) return false;
        return rows[row].HasNarrowGlyph(id, index) ||
            row > 0 && rows[row - 1].HasNarrowGlyph(id);
    }

    private (int Row, int Offset)? CollapsePosition(TerminalSnapshot previous, TerminalMatch lost)
    {
        if (!IsSameScreen(previous) || !previous.ContainsRange(lost)) return null;
        var first = previous.rows[lost.StartRow];
        int index = first.ElementIndex(lost.StartOffset);
        bool hasText = lost.StartRow != lost.EndRow || lost.StartOffset < lost.EndOffset;
        if (hasText)
        {
            // A later edit can invalidate the range while its first
            // glyph, layout gap or hard break still survives.
            if (FindShiftedEndpoint(previous, lost, Endpoint.Start) is { } start) return start;
            // A deleted break has the whole row as its prefix but no
            // cell of its own that could have been clipped.
            if (IsAlternateScreen && index < first.ElementCount &&
                TryGetIndex(first.Id, out int current) && current < TextRowCount &&
                Clip?.FirstRemovingClip(previous.LayoutEpoch, first, index, rows[current]) is { } clip &&
                !previous.CoveredByWidenedPredecessor(lost.StartRow, index, rows[current]))
            {
                // An insertion can push the selection out even when the
                // entire surviving prefix consists of newly received text.
                return (current, rows[current].ClippedTextEnd(clip.VisibleEnd(first.Id), clip.LastElementId));
            }
        }

        var position = LostTextStart(previous, lost.StartRow, lost.StartOffset);
        // A caret on a surviving row keeps its insertion point. When a
        // continuation is deleted, both kinds of range follow the same
        // surviving prefix across the original soft wraps.
        if ((hasText || position == null) &&
            SurvivingPrefixEnd(previous, lost.StartRow, index) is { } prior)
            return prior;

        // A rewritten fragment still belongs to the original logical line.
        // With no surviving input, resume at its old exclusive end.
        bool deletedBreak = previous.StartsWithBreak(lost) &&
            LostTextStart(previous, lost.StartRow + 1, 0) == null;
        if (position == null && !deletedBreak)
        {
            for (int row = lost.StartRow - 1; row >= 0 && previous.IsSoftWrapped(row); row--)
                if (LostTextStart(previous, row, previous[row].Length) is { } boundary)
                    return boundary;
        }

        // A wrap can replace a hard break without deleting either row.
        // Only a deleted line or its deleted break allows crossing into
        // earlier logical lines in search of surviving input.
        if (position == null || deletedBreak)
        {
            for (int row = lost.StartRow - 1; row >= 0; row--)
                if (!previous.IsSoftWrapped(row) &&
                    SurvivingPrefixEnd(previous, row, previous.rows[row].ElementCount) is { } preceding)
                    return preceding;
        }
        if (hasText && position != null) return position;

        // Resume reading at the original start or its predecessor. A
        // surviving end can be several lines past the deleted start.
        var insertion = lost with { EndRow = lost.StartRow, EndOffset = lost.StartOffset };
        if (MapMatchFrom(previous, insertion) is { } point) return (point.StartRow, point.StartOffset);
        for (int row = lost.StartRow; row >= 0; row--)
        {
            // A wider row can contain both the preceding text and a
            // replacement. Map its old exclusive end, not its new length.
            if (!IsAlternateScreen && previous.Layout != Layout)
            {
                var affinity = new WrapAffinity(true, null);
                int offset = row == lost.StartRow ? lost.StartOffset : previous[row].Length;
                if (MapPoint(previous, row, offset, ref affinity, PointKind.Collapse)
                    is { } boundary && boundary.Row < TextRowCount) return boundary;
            }
            else if (TryGetIndex(previous.rows[row].Id, out int retained) && retained < TextRowCount)
            {
                // Appended text cannot move a former neighbour's end.
                int limit = previous.ColumnRange(row, 0, previous[row].Length).End;
                if (IsAlternateScreen)
                {
                    var cut = NarrowestClip(previous);
                    limit = Math.Min(limit, cut?.VisibleEnd(previous.rows[row].Id) ?? Columns);
                    return (retained, rows[retained].ClippedTextEnd(limit, cut?.LastElementId ?? ulong.MaxValue));
                }
                return (retained, TextBoundary(retained, limit).Leading);
            }
        }
        return null;
    }

    // With no surviving prefix, the old column can now bisect a wide
    // glyph or refer to a missing mark. Keep the UTF-16 distance from
    // the fragment start until NearestBoundary rounds the result.
    private (int Row, int Offset)? LostTextStart(TerminalSnapshot previous, int source, int offset)
    {
        int row;
        if (Layout == previous.Layout)
        {
            if (!TryGetIndex(previous.rows[source].Id, out row) || row >= TextRowCount) return null;
        }
        else
        {
            var affinity = new WrapAffinity(true, null);
            if (MapPoint(previous, source, 0, ref affinity, PointKind.Collapse)
                is not { } origin || origin.Row >= TextRowCount) return null;
            row = origin.Row;
            offset += origin.Offset;
            while (offset > this[row].Length && row + 1 < TextRowCount && IsSoftWrapped(row))
                offset -= this[row++].Length;
        }
        return (row, Math.Min(offset, this[row].Length));
    }

    private Dictionary<long, int> LogicalIndices =>
        LazyInitializer.EnsureInitialized(ref logicalIndices, () =>
        {
            var result = new Dictionary<long, int>();
            for (int index = 0; index < rows.Length; index++) result.TryAdd(rows[index].LogicalId, index);
            return result;
        });

    private enum PointKind { Start, End, BeforeBreak, Collapse }

    private (int Row, int Offset)? MapPoint(TerminalSnapshot previous, int row, int offset,
        ref WrapAffinity affinity, PointKind kind = PointKind.Start)
    {
        if ((uint)offset > (uint)previous[row].Length) return null;
        // Height-only resizes and alternate-page clipping preserve row IDs.
        // A removed row cannot be replaced by another at the same column.
        if (Layout == previous.Layout && (Layout != null || IsAlternateScreen))
        {
            if (!TryGetIndex(previous.rows[row].Id, out int outgoing)) return null;
            // Clearing a soft wrap above this row can change its logical ID
            // without changing the hard break between these physical rows.
            if (kind == PointKind.BeforeBreak)
            {
                if (outgoing + 1 >= TextRowCount || IsSoftWrapped(outgoing) ||
                    rows[outgoing + 1].IncomingBreak != previous.rows[row + 1].IncomingBreak) return null;
                return (outgoing, this[outgoing].Length);
            }
        }
        var lookup = LogicalIndices;
        int source = row;
        long oldLine = previous.rows[source].LogicalId;
        if (row > 0 && previous.rows[row - 1].LogicalId == oldLine)
            row = previous.LogicalIndices[oldLine];
        if (SourceFor(previous, source) is not { } fragment) return null;
        if (kind == PointKind.BeforeBreak)
        {
            // Edits can shift the last glyph across a new wrap. The original
            // break still precedes the same next line, after the final
            // surviving fragment of the outgoing line (even an empty one).
            if (!lookup.TryGetValue(previous.rows[source + 1].LogicalId, out int next) ||
                next <= 0 || next >= TextRowCount || IsSoftWrapped(next - 1) ||
                rows[next].IncomingBreak != previous.rows[source + 1].IncomingBreak ||
                !DestinationLines(fragment).Contains(rows[next - 1].LogicalId)) return null;
            return (next - 1, this[next - 1].Length);
        }
        // An existing empty continuation already tracks its physical gap.
        // An empty line head that joined the preceding line before reflow
        // needs the new origin to locate the start of the incoming text.
        if (source != row && previous[source].Length == 0) fragment = fragment with { Origin = null };
        // When an old fragment survives at the head, measure from it directly.
        // The retired UTF-16 length may include edits absent from the old view.
        int survivor = 0;
        bool sameHead = fragment.Origin == null && RetiredDisplayUnits > 0 && TextRowCount > 0 &&
            rows[0].LogicalId == oldLine && previous.TryGetIndex(rows[0].Id, out survivor) &&
            survivor > row && previous.rows[survivor].LogicalId == oldLine;
        if (sameHead)
        {
            if (source < survivor) return null;
            row = survivor;
        }
        fragment = fragment with { First = row };
        if (TrackPosition(fragment, offset, affinity, kind) is not { } anchor) return null;
        long line = anchor.Position.Line;
        if (!lookup.TryGetValue(line, out int target)) return null;
        RetiredPrefix retired = default;
        if (target == 0 && !sameHead && RetiredDisplayUnits > 0)
        {
            bool relativeToOldHead = fragment.Origin == null && line == oldLine && row == 0;
            long removed = RetiredDisplayColumns - (relativeToOldHead ? previous.RetiredDisplayColumns : 0);
            bool sameBoundary = relativeToOldHead && removed == 0;
            retired = new(removed,
                RetiredTrailingMarks - (sameBoundary ? previous.RetiredTrailingMarks : 0),
                RetiredCellMarks - (sameBoundary ? previous.RetiredCellMarks : 0));
        }
        long relative = MapDisplayOffset(anchor, new(target, TextRowCount - 1), ref affinity, retired);
        // An erase and a resize can arrive together. The erased suffix no
        // longer contributes text units, but still positions the blank row.
        if (affinity.EmptyColumns is long columns && previous[source].Length == 0)
        {
            long remaining = relative;
            for (int i = target; remaining > 0 && i < TextRowCount && rows[i].LogicalId == line; i++)
                remaining -= this[i].Length;
            if (remaining > 0)
            {
                relative -= remaining;
                for (int i = source - 1; remaining > 0 && i >= row; i--)
                {
                    int length = previous[i].Length;
                    int count = (int)Math.Min(remaining, length);
                    var span = previous.ColumnRange(i, length - count, length);
                    columns += span.End - span.Start;
                    remaining -= count;
                }
                affinity = affinity with { EmptyColumns = columns };
            }
        }
        while (relative >= 0)
        {
            // A trailing tab can become visible on one or more fragments.
            // Transfer each exposed column from the physical gap to text
            // once, leaving the rest available for a later reflow.
            if (relative < this[target].Length && affinity.EmptyColumns is > 0)
            {
                long remaining = affinity.EmptyColumns.Value;
                while (remaining > 0 && relative < this[target].Length && this[target][(int)relative] == ' ')
                {
                    relative++;
                    remaining--;
                }
                affinity = affinity with { EmptyColumns = remaining };
            }
            if (target + 1 >= TextRowCount || rows[target + 1].LogicalId != line ||
                relative < this[target].Length ||
                affinity.Trailing && affinity.EmptyColumns is not > 0 && relative == this[target].Length) break;
            if (relative == rows[target].Text.Length && affinity.EmptyColumns is { } gap)
            {
                if (gap > 0 && this[target + 1].StartsWith(' '))
                {
                    target++;
                    relative = 0;
                    continue;
                }
                long distance = gap + ColumnRange(target, 0, (int)relative).End;
                while (target + 1 < TextRowCount && rows[target + 1].LogicalId == line &&
                    distance >= rows[target].DisplayWrapColumns)
                {
                    if (affinity.Trailing && distance == rows[target].DisplayWrapColumns) break;
                    distance -= rows[target].DisplayWrapColumns;
                    relative = 0;
                    target++;
                    // Input may now occupy the old continuation. Its start
                    // is still a boundary, but do not skip the new text.
                    if (rows[target].Text.Length != 0) break;
                }
                break;
            }
            relative -= rows[target].Text.Length;
            target++;
        }
        return relative >= 0 && relative <= rows[target].Text.Length ? (target, (int)relative) : null;
    }

    private bool EqualRange(TerminalSnapshot previous, TerminalMatch before, TerminalMatch after)
    {
        if (before.StartRow < before.EndRow &&
            !previous.SelectedBreaks(before).SequenceEqual(SelectedBreaks(after))) return false;
        // FindText can select only part of a stored glyph. Its ID can
        // survive an extension beyond the selected substring.
        if (before.StartRow != before.EndRow || before.StartOffset != before.EndOffset)
        {
            bool SameEndpoint(Endpoint endpoint)
            {
                var (oldRow, oldOffset) = EndpointOf(before, endpoint);
                var (row, offset) = EndpointOf(after, endpoint);
                var oldSpan = previous.StoredSpanAt(oldRow, oldOffset);
                var span = StoredSpanAt(row, offset);
                int within = oldOffset - oldSpan.Start;
                return within == offset - span.Start && (within == 0 ||
                    previous[oldRow].AsSpan(oldSpan.Start, oldSpan.End - oldSpan.Start)
                        .SequenceEqual(this[row].AsSpan(span.Start, span.End - span.Start)));
            }
            if (!SameEndpoint(Endpoint.Start) || !SameEndpoint(Endpoint.End)) return false;
        }
        using var old = previous.RangePieces(before).GetEnumerator();
        using var current = RangePieces(after).GetEnumerator();
        ReadOnlyMemory<char> left = default, right = default;
        while (true)
        {
            while (left.IsEmpty && old.MoveNext()) left = old.Current;
            while (right.IsEmpty && current.MoveNext()) right = current.Current;
            if (left.IsEmpty || right.IsEmpty)
                return left.IsEmpty && right.IsEmpty &&
                    previous.SelectedElements(before).SequenceEqual(SelectedElements(after));
            int count = Math.Min(left.Length, right.Length);
            if (!left.Span[..count].SequenceEqual(right.Span[..count])) return false;
            left = left[count..];
            right = right[count..];
        }
    }

    // Reflow can move a break to a different outgoing fragment. Its
    // incoming line head and revision survive until the break is removed.
    private IEnumerable<(long Row, long Revision)> SelectedBreaks(TerminalMatch range)
    {
        for (int row = range.StartRow; row < range.EndRow; row++)
            if (!rows[row].SoftWrapToNext) yield return rows[row + 1].IncomingBreak;
    }

    // The same UTF-16 text can contain newly typed replacements. Follow
    // selected glyphs, marks and tab columns across breaks independently
    // of the endpoint mapping. Only layout gaps lack an input identity.
    private IEnumerable<ulong> SelectedElements(TerminalMatch range)
    {
        for (int row = range.StartRow; row <= range.EndRow; row++)
        {
            var content = rows[row];
            var (first, end) = RowOffsets(range, row);
            if (first >= end) continue;
            if (content.Positions is { } spans)
            {
                first = SpanIndex(spans, first);
                end = SpanIndex(spans, end - 1) + 1;
            }
            // Keep zero slots so a received space cannot trade places with
            // a layout gap without changing the sequence.
            for (int i = first; i < end; i++) yield return content.ElementId(i);
        }
    }

    private IEnumerable<ReadOnlyMemory<char>> RangePieces(TerminalMatch range)
    {
        for (int row = range.StartRow; row <= range.EndRow; row++)
        {
            var (first, end) = RowOffsets(range, row);
            if (end > first) yield return this[row].AsMemory(first, end - first);
            if (row < range.EndRow && !rows[row].SoftWrapToNext) yield return "\n".AsMemory();
        }
    }
}
