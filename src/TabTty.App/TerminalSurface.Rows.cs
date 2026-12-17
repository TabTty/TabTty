using System.Windows.Media;
using TabTty.Core;

namespace TabTty.App;

internal sealed partial class TerminalSurface
{
    private readonly ContainerVisual rowLayer = new();
    private readonly DrawingVisual cursorLayer = new();
    private sealed record CachedRow(long Revision, DrawingVisual Body, ResourceReservation Charge,
        TerminalHighlightSpan[] Highlights);
    private readonly Dictionary<long, CachedRow> rowDrawings = [];

    private void ClearLayers()
    {
        renderedSnapshotVersion = -1;
        rowLayer.Children.Clear();
        using (cursorLayer.RenderOpen()) { }
    }

    private void ClearRowDrawings()
    {
        ClearLayers();
        foreach (var entry in rowDrawings.Values) entry.Charge.Dispose();
        rowDrawings.Clear();
    }

    private static TerminalCell? CursorCell(ReadOnlySpan<TerminalCell> cells, int column)
    {
        int first = 0, end = cells.Length;
        while (first < end)
        {
            int mid = first + (end - first) / 2;
            var cell = cells[mid];
            if (column < cell.Column) end = mid;
            else if (column >= cell.Column + cell.Width) first = mid + 1;
            else return cell;
        }
        return null;
    }

    private (uint Foreground, uint Background, TerminalStyleFlags Flags, bool Current) ResolveStyle(
        int row, TerminalCell cell, ReadOnlySpan<TerminalHighlightSpan> rules, List<TerminalMatch>? found)
    {
        TerminalStyle style = cell.Style;
        uint foreground = style.Foreground ?? 0xFFFFFF;
        uint background = style.Background ?? 0;
        var flags = style.Flags;
        if (flags.HasFlag(TerminalStyleFlags.Inverse)) (foreground, background) = (background, foreground);
        if (flags.HasFlag(TerminalStyleFlags.Faint)) foreground = (foreground >> 1) & 0x7F7F7F;
        foreach (TerminalHighlightSpan rule in rules)
        {
            if (rule.Start >= cell.TextOffset + cell.Text.Length || rule.End <= cell.TextOffset) continue;
            foreground = rule.Style.Foreground ?? foreground;
            background = rule.Style.Background ?? background;
            if (rule.Style.Bold is { } bold) flags = Set(flags, TerminalStyleFlags.Bold, bold);
            if (rule.Style.Underline is { } underline) flags = Set(flags, TerminalStyleFlags.Underline, underline);
            break;
        }
        bool current = search is { } item && Covers(item, row, cell);
        if (current || (found?.Any(match => Covers(match, row, cell)) ?? false))
            (foreground, background) = (0, 0xFFD54F);
        if (selection is { } selected && Covers(selected, row, cell))
            (foreground, background) = (0xFFFFFF, 0x0050A0);
        return (foreground, background, flags, current);
    }

    private void PrepareRows(TerminalSnapshot view, int first, int end, bool reuse)
    {
        if (rowDrawings.Count == 0) return;
        // Native row IDs are unique across sessions and screens. Retain only the
        // visible overlap and free the old rows before admitting the new edge.
        var current = new HashSet<long>();
        if (reuse)
        {
            for (int row = first; row < end; row++)
            {
                var identity = view.DisplayIdentity(row);
                if (rowDrawings.TryGetValue(identity.Id, out var entry) && entry.Revision == identity.Revision &&
                    highlights.GetValueOrDefault(row).Span.SequenceEqual(entry.Highlights))
                    current.Add(identity.Id);
            }
        }
        foreach (var (id, entry) in rowDrawings)
        {
            if (current.Contains(id)) continue;
            rowDrawings.Remove(id);
            entry.Charge.Dispose();
        }
    }

    private ResourceReservation? ReserveRow(TerminalSnapshot view, int row)
    {
        // Include the cell drawing, transform and brush even if their own
        // caches later evict them while this visual still refers to them.
        long charge = 4096L + view.GetCells(row).Length * 10240L + view[row].Length * 32L +
            highlights.GetValueOrDefault(row).Length * 128L;
        try { return ApplicationResources.LayoutCache.Reserve(charge); }
        catch (ResourceLimitException) { return null; }
    }
}
