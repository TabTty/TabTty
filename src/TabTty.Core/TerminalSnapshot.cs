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
        public ReadOnlyMemory<TerminalCell> Cells => DeferredCells is null ? EagerCells : DeferredCells.GetCells();

        public ulong ElementId(int index) => ElementIds != null ? ElementIds[index]
            : FirstGlyphId == 0 ? 0 : FirstGlyphId + (uint)index;
    }
    private readonly Row[] rows;
    private readonly ResourceReservation? memory;
    private readonly Dictionary<long, int>? indices;
    private Dictionary<long, int>? logicalIndices;
    public bool IsAlternateScreen { get; }
    internal long LayoutEpoch { get; init; }
    internal DisplayLayout? Layout { get; init; }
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

    private bool TryGetIndex(long id, out int index)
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
        if (IsAlternateScreen != previous.IsAlternateScreen || Count != previous.Count) return false;
        // New output normally changes the tail. Shared row text makes unchanged rows cheap to compare.
        for (int index = Count - 1; index >= 0; index--)
        {
            Row current = rows[index], old = previous.rows[index];
            if (current.Id != old.Id || current.SoftWrapToNext != old.SoftWrapToNext || current.Text != old.Text)
                return false;
        }
        return true;
    }

    internal TerminalSnapshot(Row[] rows, bool isAlternateScreen, int cursorRow, int cursorColumn, int columns,
        int screenRows, int screenStartRow, bool cursorVisible, TerminalCursorShape cursorShape, bool cursorBlink,
        TerminalMouseMode mouse, ResourceQuota? budget = null, ResourceReservation? admittedCopies = null,
        TerminalSnapshot? previous = null)
    {
        long charge = rows.LongLength * 256 + 256;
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
        CancellationToken cancellationToken)
    {
        if (query.Length is 0 or > 1024 || query.Contains('\n') || query.Contains('\r') || IsAlternateScreen)
            yield break;

        var comparison = matchCase ? StringComparison.Ordinal : StringComparison.OrdinalIgnoreCase;
        string carry = "";
        for (int row = firstRow; row < Count; row++)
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

    // A line range can end at the start of the following physical row.
    // Preserve that boundary until the range is used as a text selection.
    internal AnchoredRange? MapNavigationRangeFrom(TerminalSnapshot previous, AnchoredRange range)
    {
        var (match, startAffinity, endAffinity) = range;
        if (IsAlternateScreen != previous.IsAlternateScreen || !previous.ContainsRange(match) ||
            match.EndRow >= previous.TextRowCount) return null;
        bool reflowed = Columns != previous.Columns || LayoutEpoch != previous.LayoutEpoch;
        bool caret = match.StartRow == match.EndRow && match.StartOffset == match.EndOffset;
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
                int Rebase(int before, int after, int offset, ref WrapAffinity affinity, bool end)
                {
                    if (previous.rows[before].DisplayRevision == rows[after].DisplayRevision ||
                        previous.rows[before].Positions == null && rows[after].Positions == null) return offset;
                    var local = LocateDisplayAnchor(new(previous, before, before), offset, affinity, end);
                    return (int)MapDisplayOffset(local, new(after, after), ref affinity);
                }
                candidate = candidate with
                {
                    StartOffset = Rebase(match.StartRow, candidate.StartRow, match.StartOffset, ref left, end: false),
                    EndOffset = Rebase(match.EndRow, candidate.EndRow, match.EndOffset, ref right, end: !caret)
                };
            }
            if (sameRows && ContainsRange(candidate) && EqualRange(previous, match, candidate))
            {
                // An edit can change the gap before a surviving blank row.
                // Preserve the column within that row, including a caret
                // carried from a wider layout.
                WrapAffinity Refresh(WrapAffinity affinity, int oldRow, int newRow)
                {
                    if (affinity.EmptyColumns is not long gap || previous[oldRow].Length != 0 ||
                        ReferenceEquals(previous, this)) return affinity;
                    // The preceding gap is now part of the displayed text.
                    // Stay before any spaces received on this continuation.
                    if (this[newRow].Length != 0) return AffinityAt(newRow, 0, end: false);
                    long column = gap - previous.GapBeforeEmptyRow(oldRow);
                    return affinity with { EmptyColumns = GapBeforeEmptyRow(newRow) + Math.Max(0, column) };
                }
                left = Refresh(left, match.StartRow, candidate.StartRow);
                right = caret && startAffinity == endAffinity ? left
                    : Refresh(right, match.EndRow, candidate.EndRow);
                return new(candidate, left, right);
            }
        }
        // A coalesced resize can return to the original width after reflow
        // replaced every physical row between the two displayed snapshots.
        bool startsWithBreak = match.StartRow < match.EndRow &&
            match.StartOffset == previous[match.StartRow].Length && !previous.IsSoftWrapped(match.StartRow);
        // Editing the preceding line can move a hard break even without reflow.
        if (!reflowed && !startsWithBreak) return null;
        if (!caret && !SelectedFragmentsSurvive(previous, match)) return null;
        bool singlePoint = caret && startAffinity == endAffinity;
        var first = MapPoint(previous, match.StartRow, match.StartOffset, ref startAffinity, startsWithBreak);
        var last = singlePoint ? first : MapPoint(previous, match.EndRow, match.EndOffset, ref endAffinity, end: !caret);
        if (first is null || last is null || last.Value.Row >= TextRowCount || first.Value.Row >= TextRowCount) return null;
        // A range spanning only a wrap can collapse when that wrap vanishes.
        if (last.Value.CompareTo(first.Value) < 0) last = first;
        var remapped = new TerminalMatch(first.Value.Row, first.Value.Offset, last.Value.Row, last.Value.Offset);
        return EqualRange(previous, match, remapped)
            ? new(remapped, startAffinity, singlePoint ? startAffinity : endAffinity) : null;
    }

    public int MapViewportRowFrom(TerminalSnapshot previous, int row)
    {
        if (previous.IsAlternateScreen != IsAlternateScreen || Count == 0) return 0;
        if (row < 0 || row >= previous.Count) return 0;
        if (Columns == previous.Columns && TryGetIndex(previous.rows[row].Id, out int index)) return index;
        var affinity = previous.AffinityAt(row, 0, end: false);
        return MapPoint(previous, row, 0, ref affinity)?.Row ?? 0;
    }

    private readonly record struct SourceRows(TerminalSnapshot View, int First, int Row,
        ReflowOrigin? Origin = null);
    private readonly record struct DestinationRows(int First, int Last);
    private readonly record struct RetiredPrefix(long Columns, long TrailingMarks, long CellMarks);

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
    private bool SelectedFragmentsSurvive(TerminalSnapshot previous, TerminalMatch match)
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
        bool checkIntervals = CurrentChanges?.HasRemovals == true;
        for (var step = path; !checkIntervals && step.Changes is { } edits && edits.Epoch <= LayoutEpoch;)
        {
            checkIntervals = edits.HasRemovals;
            step = edits.Next;
        }
        if (!checkIntervals && match.StartRow == match.EndRow) return true;

        for (int row = match.StartRow; row <= match.EndRow; row++)
        {
            int start = row == match.StartRow ? match.StartOffset : 0;
            int end = row == match.EndRow ? match.EndOffset : previous[row].Length;
            bool interior = row > match.StartRow && row < match.EndRow;
            if (start == end && !interior) continue;
            var origin = previous.Layout.Origins?.Find(previous.rows[row].Id);
            if (origin == null && row > 0 && previous.IsSoftWrapped(row - 1)) return false;
            // A hard line head has no explicit origin. Follow it through
            // joins and splits before checking that its line still exists.
            if (!checkIntervals && !interior) continue;
            var from = new SourceRows(previous, row, row, origin);
            var first = LocateDisplayAnchor(from, start, default, end: false);
            var last = LocateDisplayAnchor(from, end, default, end: true);
            if (FollowReflows(from, first, collapseRemoved: false, last.Position) is not { } mapped ||
                !LogicalIndices.ContainsKey(mapped.Position.Line)) return false;
        }
        return true;
    }

    private DisplayAnchor? FollowReflows(SourceRows from, DisplayAnchor anchor, bool collapseRemoved,
        DisplayPosition? end = null)
    {
        if (from.View.Layout == Layout || from.View.Layout?.Following is not { } path) return anchor;
        long prefix = from.Origin == null && from.First == 0 ? from.View.RetiredDisplayColumns : 0;
        var point = anchor.Position with { Column = anchor.Position.Column + prefix };
        if (end is { } limit) end = limit with { Column = limit.Column + prefix };

        List<DisplayInterval>? pieces = null;
        bool Advance(BoundaryChanges edits)
        {
            if (end is { } last)
            {
                // New pieces are already in the destination layout.
                int count = pieces?.Count ?? 0;
                for (int i = 0; i < count; i++)
                {
                    if (edits.MapInterval(pieces![i], ref pieces) is not { } part) return false;
                    pieces![i] = part;
                }
                if (edits.MapInterval(new(point, last), ref pieces) is not { } mappedInterval) return false;
                point = mappedInterval.First;
                end = mappedInterval.Last;
                return true;
            }
            if (edits.Apply(point, collapseRemoved) is not { } mapped) return false;
            point = mapped;
            return true;
        }

        while (path.Changes is { } edits && edits.Epoch <= LayoutEpoch)
        {
            if (!Advance(edits)) return null;
            path = edits.Next;
        }
        if (CurrentChanges != null && !Advance(CurrentChanges)) return null;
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
        if (IsAlternateScreen != previous.IsAlternateScreen || !previous.ContainsRange(lost)) return null;
        for (int row = lost.StartRow; row >= 0; row--)
        {
            // A wider row can contain both the preceding text and a
            // replacement. Map its old exclusive end, not its new length.
            if (!IsAlternateScreen && previous.Layout != Layout)
            {
                var affinity = new WrapAffinity(true, null);
                int offset = row == lost.StartRow ? lost.StartOffset : previous[row].Length;
                if (MapPoint(previous, row, offset, ref affinity, end: true, collapseRemoved: true)
                    is { } boundary && boundary.Row < TextRowCount) return boundary;
            }
            else if (TryGetIndex(previous.rows[row].Id, out int retained) && retained < TextRowCount)
            {
                // Appended text cannot move a former neighbour's end.
                int limit = previous.ColumnRange(row, 0, previous[row].Length).End;
                return (retained, TextBoundary(retained, limit).Leading);
            }
        }
        return null;
    }

    private Dictionary<long, int> LogicalIndices =>
        LazyInitializer.EnsureInitialized(ref logicalIndices, () =>
        {
            var result = new Dictionary<long, int>();
            for (int index = 0; index < rows.Length; index++) result.TryAdd(rows[index].LogicalId, index);
            return result;
        });

    private (int Row, int Offset)? MapPoint(TerminalSnapshot previous, int row, int offset,
        ref WrapAffinity affinity, bool beforeBreak = false, bool end = false, bool collapseRemoved = false)
    {
        if ((uint)offset > (uint)previous[row].Length) return null;
        // Height-only resizes and alternate-page clipping preserve row IDs.
        // A removed row cannot be replaced by another at the same column.
        if (Layout == previous.Layout && (Layout != null || IsAlternateScreen))
        {
            if (!TryGetIndex(previous.rows[row].Id, out int outgoing)) return null;
            // Clearing a soft wrap above this row can change its logical ID
            // without changing the hard break between these physical rows.
            if (beforeBreak)
            {
                if (outgoing + 1 >= TextRowCount || IsSoftWrapped(outgoing) ||
                    rows[outgoing + 1].Id != previous.rows[row + 1].Id) return null;
                return (outgoing, this[outgoing].Length);
            }
        }
        var lookup = LogicalIndices;
        int source = row;
        long oldLine = previous.rows[source].LogicalId;
        while (row > 0 && previous.rows[row - 1].LogicalId == oldLine) row--;
        // Published origins include the whole prefix as edited immediately
        // before reflow. Blank rows instead carry a physical gap.
        var origin = previous.Layout != Layout
            ? previous.Layout?.Origins?.Find(previous.rows[source].Id) : null;
        // A line head has an implicit origin. Every surviving continuation
        // has a published origin, including one detached by a hard break.
        if (previous.Layout != null && previous.Layout != Layout && source > row && origin == null)
            return null;
        if (previous[source].Length == 0) origin = null;
        // When an old fragment survives at the head, measure from it directly.
        // The retired UTF-16 length may include edits absent from the old view.
        int survivor = 0;
        bool sameHead = origin == null && RetiredDisplayUnits > 0 && TextRowCount > 0 &&
            rows[0].LogicalId == oldLine && previous.TryGetIndex(rows[0].Id, out survivor) &&
            survivor > row && previous.rows[survivor].LogicalId == oldLine;
        if (sameHead)
        {
            if (source < survivor) return null;
            row = survivor;
        }
        var from = new SourceRows(previous, row, source, origin);
        var original = LocateDisplayAnchor(from, offset, affinity, end);
        if (FollowReflows(from, original, collapseRemoved) is not { } anchor) return null;
        long line = anchor.Position.Line;
        if (!lookup.TryGetValue(line, out int target)) return null;
        // An exposed trailing tab can lengthen the line before a selected
        // newline. Bind that newline to the two lines it separates.
        if (beforeBreak)
        {
            if (!lookup.TryGetValue(previous.rows[source + 1].LogicalId, out int next) ||
                next <= target || next >= TextRowCount || rows[next - 1].LogicalId != line ||
                rows[next - 1].SoftWrapToNext) return null;
            return (next - 1, this[next - 1].Length);
        }
        RetiredPrefix retired = default;
        if (target == 0 && !sameHead && RetiredDisplayUnits > 0)
        {
            bool relativeToOldHead = origin == null && line == oldLine && row == 0;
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

    // The same UTF-16 text can contain newly typed replacements. Follow
    // selected glyphs, marks and tab columns across breaks independently
    // of the endpoint mapping. Only layout gaps lack an input identity.
    private IEnumerable<ulong> SelectedElements(TerminalMatch range)
    {
        for (int row = range.StartRow; row <= range.EndRow; row++)
        {
            var content = rows[row];
            int first = row == range.StartRow ? range.StartOffset : 0;
            int end = row == range.EndRow ? range.EndOffset : content.Text.Length;
            if (first >= end) continue;
            if (content.Positions is { } spans)
            {
                first = SpanIndex(spans, first);
                end = SpanIndex(spans, end - 1) + 1;
            }
            for (int i = first; i < end; i++)
            {
                ulong id = content.ElementId(i);
                if (id != 0) yield return id;
            }
        }
    }

    private IEnumerable<ReadOnlyMemory<char>> RangePieces(TerminalMatch range)
    {
        for (int row = range.StartRow; row <= range.EndRow; row++)
        {
            int first = row == range.StartRow ? range.StartOffset : 0;
            int end = row == range.EndRow ? range.EndOffset : this[row].Length;
            if (end > first) yield return this[row].AsMemory(first, end - first);
            if (row < range.EndRow && !rows[row].SoftWrapToNext) yield return "\n".AsMemory();
        }
    }
}
