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
        ushort DisplayWrapColumns = 0)
    {
        public ReadOnlyMemory<TerminalCell> Cells => DeferredCells is null ? EagerCells : DeferredCells.GetCells();
    }
    private readonly Row[] rows;
    private readonly ResourceReservation? memory;
    private readonly Dictionary<long, int>? indices;
    private Dictionary<long, int>? logicalIndices;
    public bool IsAlternateScreen { get; }
    internal long LayoutEpoch { get; init; }
    public int Count => rows.Length;
    internal int TextRowCount { get; init; }
    internal long RetiredDisplayUnits { get; init; }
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
        int left = index < spans.Length ? spans[index].Column : spans[^1].Column + spans[^1].Width;
        if (end <= start || index == spans.Length) return (left, left);
        TerminalTextPosition last = spans[SpanIndex(spans, end - 1)];
        return (left, last.Column + last.Width);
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

    // Anchor a selection before a resize or a received line break can turn
    // a paint-only row into a different row of text.
    internal TerminalMatch? TextSelection(TerminalMatch range)
    {
        if (range.StartRow < 0 || range.StartRow >= TextRowCount ||
            range.EndRow < range.StartRow || range.EndRow >= Count) return null;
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
        if (IsAlternateScreen != previous.IsAlternateScreen ||
            previous.TextSelection(match) is not { } selected) return null;
        match = selected;
        int length = match.EndRow - match.StartRow + 1;
        long anchor = previous.rows[match.StartRow].Id;
        if (TryGetIndex(anchor, out int start) && start + length <= TextRowCount)
        {
            bool sameRows = true;
            for (int index = 0; index < length; index++)
            {
                Row now = rows[start + index], old = previous.rows[match.StartRow + index];
                sameRows &= now.Id == old.Id && (index == length - 1 || now.SoftWrapToNext == old.SoftWrapToNext);
            }
            var candidate = match with { StartRow = start, EndRow = start + length - 1 };
            if (sameRows && match.StartOffset <= rows[start].Text.Length &&
                match.EndOffset <= rows[start + length - 1].Text.Length && EqualRange(previous, match, candidate))
                return candidate;
        }
        // A coalesced resize can return to the original width after reflow
        // replaced every physical row between the two displayed snapshots.
        if (Columns == previous.Columns && LayoutEpoch == previous.LayoutEpoch) return null;
        var first = MapPoint(previous, match.StartRow, match.StartOffset, end: false);
        var last = MapPoint(previous, match.EndRow, match.EndOffset, end: true);
        if (first is null || last is null || last.Value.Row >= TextRowCount) return null;
        var remapped = new TerminalMatch(first.Value.Row, first.Value.Offset, last.Value.Row, last.Value.Offset);
        return EqualRange(previous, match, remapped) ? remapped : null;
    }

    public int MapViewportRowFrom(TerminalSnapshot previous, int row)
    {
        if (previous.IsAlternateScreen != IsAlternateScreen || Count == 0) return 0;
        if (row < 0 || row >= previous.Count) return 0;
        if (Columns == previous.Columns && TryGetIndex(previous.rows[row].Id, out int index)) return index;
        return MapPoint(previous, row, 0, end: false)?.Row ?? 0;
    }

    private (int Row, int Offset)? MapPoint(TerminalSnapshot previous, int row, int offset, bool end)
    {
        if ((uint)offset > (uint)previous[row].Length) return null;
        var lookup = LazyInitializer.EnsureInitialized(ref logicalIndices, () =>
        {
            var result = new Dictionary<long, int>();
            for (int index = 0; index < rows.Length; index++) result.TryAdd(rows[index].LogicalId, index);
            return result;
        });
        long line = previous.rows[row].LogicalId;
        if (!lookup.TryGetValue(line, out int target)) return null;
        // Only the first line can have a retired prefix. Count it in displayed
        // UTF-16 units too, including expanded spaces omitted from history.
        long position = offset;
        while (row > 0 && previous.rows[row - 1].LogicalId == line)
            position += previous.rows[--row].Text.Length;
        if (row == 0) position += previous.RetiredDisplayUnits;
        long relative = target == 0 ? position - RetiredDisplayUnits : position;
        while (target + 1 < TextRowCount && rows[target + 1].LogicalId == line &&
            (relative > rows[target].Text.Length || !end && relative == rows[target].Text.Length))
        {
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
            if (left.IsEmpty || right.IsEmpty) return left.IsEmpty && right.IsEmpty;
            int count = Math.Min(left.Length, right.Length);
            if (!left.Span[..count].SequenceEqual(right.Span[..count])) return false;
            left = left[count..];
            right = right[count..];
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
