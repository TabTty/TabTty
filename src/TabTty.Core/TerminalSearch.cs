namespace TabTty.Core;

internal static class TerminalSearch
{
    internal const int Limit = 10_000;

    internal readonly record struct Viewport(int First, int End, int Left, int Right);

    // Reuse the clipped text range for consecutive hits on the same row,
    // including wide characters cut by an edge of the pane.
    private sealed class PaneVisibility(TerminalSnapshot snapshot, Viewport view)
    {
        private int row = -1;
        private (int Start, int End) offsets;

        internal int Distance((int First, int End) line)
        {
            // Ranks 0 and 1 belong to visible hits and their logical lines.
            // All hits on a prefetched line share its nearest row's rank.
            if (line.End <= view.First) return view.First - line.End + 2;
            if (line.First >= view.End) return line.First - view.End + 2;
            return 1;
        }

        internal bool Intersects(TerminalMatch match)
        {
            for (int i = Math.Max(view.First, match.StartRow); i < view.End && i <= match.EndRow; i++)
            {
                if (row != i)
                {
                    row = i;
                    offsets = snapshot.VisibleText(i, view.Left, view.Right);
                }
                var (start, end) = snapshot.RowOffsets(match, i);
                if (Math.Max(start, offsets.Start) < Math.Min(end, offsets.End)) return true;
            }
            return false;
        }
    }

    internal static TerminalMatch? FindNext(TerminalSnapshot snapshot, string query, bool matchCase,
        TerminalMatch? anchor, bool backwards, CancellationToken token)
    {
        foreach (var match in OrderedMatches(snapshot, query, matchCase, anchor, backwards, token))
            return match;
        return null;
    }

    internal static int Count(TerminalSnapshot snapshot, string query, bool matchCase, CancellationToken token) =>
        snapshot.FindMatches(query, matchCase, token).Take(Limit + 1).Count();

    private sealed class HitPriority(TerminalSnapshot snapshot, Viewport[] viewports)
    {
        private readonly PaneVisibility[] panes = viewports.Where(view => view.Left < view.Right && view.First < view.End)
            .Select(view => new PaneVisibility(snapshot, view)).ToArray();
        private (int First, int End) line;
        private int lineDistance;
        internal int LineStart => line.First;

        internal (int Distance, int Row, int Offset) Rank(TerminalMatch match)
        {
            // Both new and retained hits arrive grouped by logical line.
            // Walk the wraps once per group, including on dense lines.
            if (match.StartRow < line.First || match.StartRow >= line.End)
            {
                line = snapshot.WholeLines(match.StartRow, match.StartRow + 1);
                lineDistance = int.MaxValue;
                foreach (var pane in panes) lineDistance = Math.Min(lineDistance, pane.Distance(line));
            }
            int distance = lineDistance;
            if (distance == 1)
                foreach (var pane in panes)
                    if (pane.Intersects(match)) { distance = 0; break; }
            // Higher ranks win. Evict the most distant hit first, breaking
            // ties in document order.
            return (-distance, -match.StartRow, -match.StartOffset);
        }
    }

    // A viewport can change while the worker is running. Check only the
    // two bounded, sorted sets of ranges. Unrelated activity must not make
    // us repeatedly scan the same text when the winning set still fits.
    internal static bool LosesHigherPriorityHit(TerminalSnapshot snapshot, TerminalMatch[] cached,
        TerminalMatch[] proposed, Viewport[] viewports)
    {
        var priority = new HitPriority(snapshot, viewports);
        (int Distance, int Row, int Offset)? bestOmitted = null;
        int index = 0;
        foreach (var hit in cached)
        {
            while (index < proposed.Length && (proposed[index].StartRow, proposed[index].StartOffset)
                .CompareTo((hit.StartRow, hit.StartOffset)) < 0) index++;
            if (index < proposed.Length && proposed[index] == hit) continue;
            var rank = priority.Rank(hit);
            if (bestOmitted is null || rank.CompareTo(bestOmitted.Value) > 0) bestOmitted = rank;
        }
        if (bestOmitted is null) return false;
        foreach (var hit in proposed)
            if (priority.Rank(hit).CompareTo(bestOmitted.Value) < 0) return true;
        return false;
    }

    internal static (TerminalMatch[] Matches, HashSet<int> Incomplete) Prioritize(TerminalSnapshot snapshot,
        IEnumerable<TerminalMatch> matches, Viewport[] viewports, CancellationToken token)
    {
        var ranking = new HitPriority(snapshot, viewports);
        var retained = new PriorityQueue<(TerminalMatch Hit, int Line), (int Distance, int Row, int Offset)>(Limit);
        var incomplete = new HashSet<int>();
        foreach (var match in matches)
        {
            token.ThrowIfCancellationRequested();
            var priority = ranking.Rank(match);
            var entry = (match, ranking.LineStart);
            if (retained.Count < Limit) retained.Enqueue(entry, priority);
            else incomplete.Add(retained.EnqueueDequeue(entry, priority).Line);
        }
        var result = new TerminalMatch[retained.Count];
        int index = 0;
        foreach (var item in retained.UnorderedItems) result[index++] = item.Element.Hit;
        Array.Sort(result, static (x, y) => (x.StartRow, x.StartOffset).CompareTo((y.StartRow, y.StartOffset)));
        return (result, incomplete);
    }

    private static IEnumerable<TerminalMatch> OrderedMatches(TerminalSnapshot snapshot, string query, bool matchCase,
        TerminalMatch? anchor, bool backwards, CancellationToken token)
    {
        var all = backwards ? snapshot.FindMatchesBackwards(query, matchCase, token)
            : snapshot.FindMatches(query, matchCase, token);
        if (anchor is not { } from)
        {
            foreach (var match in all) yield return match;
            yield break;
        }

        bool BeyondAnchor(TerminalMatch match)
        {
            int relation = (match.StartRow, match.StartOffset).CompareTo((from.StartRow, from.StartOffset));
            return backwards ? relation < 0 : relation > 0;
        }
        var near = backwards ? snapshot.FindMatchesBackwards(query, matchCase, token, from.StartRow)
            : snapshot.FindMatchesFrom(query, matchCase, from.StartRow, token);
        foreach (var match in near)
            if (BeyondAnchor(match)) yield return match;
        foreach (var match in all)
        {
            if (BeyondAnchor(match)) yield break;
            yield return match;
        }
    }
}
