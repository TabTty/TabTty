using System.Windows;
using TabTty.Core;

namespace TabTty.App;

internal sealed partial class TerminalTab
{
    // The count and navigation scan retained text independently. Only the
    // yellow overlay uses the same per-pane scope as the regular expressions.
    private const long SearchWorkspace = TerminalSearch.Limit * 96L;
    private const long VisibleWorkspace = SearchWorkspace * TerminalHighlightView.WorkerLimit;
    private enum SearchPass { Visible, Reallocate, Prefetch }
    private enum SearchCoverage { Unscanned, Partial, Complete }
    private static readonly HashSet<TerminalTab> retainedSearchTabs = [];
    private CancellationTokenSource? colorWork;
    // An incomplete line lost at least one hit to the cap. Remember it
    // independently of later scans, including prefetches with no hits.
    private Dictionary<int, SearchCoverage> searchCovered = [];

    private bool NeedsSearch(int first, SearchPass pass) => searchCovered.GetValueOrDefault(first) switch
    {
        SearchCoverage.Unscanned => pass != SearchPass.Reallocate,
        SearchCoverage.Partial => true,
        _ => false
    };

    private sealed class PendingLine(TerminalMatch source)
    {
        internal TerminalMatch Source = source;
        internal TerminalMatch Current = source;
        // Worker-only. Even if a started scan is later discarded, never
        // submit both its output and the old hits for the same line.
        internal bool Started { get; private set; }
        private enum State { Waiting, Started, Dropped }
        private int state;
        internal bool Dropped => Volatile.Read(ref state) == (int)State.Dropped;
        internal void Drop() => Volatile.Write(ref state, (int)State.Dropped);
        internal void DropIfWaiting() => Interlocked.CompareExchange(ref state, (int)State.Dropped, (int)State.Waiting);
        internal bool TryStart()
        {
            if (Started) return !Dropped;
            Started = Interlocked.CompareExchange(ref state, (int)State.Started, (int)State.Waiting) == (int)State.Waiting;
            return Started;
        }
    }

    private readonly record struct SearchOwner(PaneState Pane, long Generation, bool Prefetch)
    {
        internal bool CanStart(int row)
        {
            var scope = Pane.SearchScope;
            if (scope.Generation != Generation || row < scope.Scope.First || row >= scope.Scope.End) return false;
            return Prefetch == (row < scope.Rows.First || row >= scope.Rows.End);
        }
    }

    private PendingLine[]? pendingLines;
    private SearchOwner[] pendingOwners = [];
    private bool searchCapped;

    private void ResetSearchColors()
    {
        colorWork?.Cancel();
        colorWork = null;
        retainedSearchTabs.Remove(this);
        pendingLines = null;
        pendingOwners = [];
        searchCovered = [];
        searchCapped = false;
        foreach (var pane in panes.Values)
        {
            pane.SearchScope = default;
            pane.SearchDue = null;
            pane.Pass = SearchPass.Visible;
        }
    }

    private void RemapSearchCoverage(TerminalSnapshot previous, TerminalSnapshot current, bool rowTextChanged,
        bool editedHitLine)
    {
        if (searchCapped || colorWork is not null)
        {
            foreach (var pane in panes.Values)
            {
                // Edits have their own idle deadline. Revisit the cap only
                // if they affected cached hits or unchanged text moved.
                if (editedHitLine || !current.SameSearchLayout(previous, pane.Viewport))
                    pane.PositionRevision++;
            }
        }
        if (!rowTextChanged) return;
        var mapped = new Dictionary<int, SearchCoverage>();
        foreach (var (first, coverage) in searchCovered)
            if (current.MapHighlightLine(previous, previous.LogicalLine(first)) is { } line)
                mapped[line.StartRow] = coverage;
        searchCovered = mapped;
        if (pendingLines is null) return;
        foreach (var item in pendingLines)
        {
            if (item.Dropped) continue;
            if (current.MapHighlightLine(previous, item.Current) is { } line) item.Current = line;
            else item.Drop();
        }
    }

    private bool InSearchScope(int row, bool visibleOnly = false)
    {
        foreach (var pane in panes.Values)
        {
            var range = visibleOnly ? pane.SearchScope.Rows : pane.SearchScope.Scope;
            if (row >= range.First && row < range.End) return true;
        }
        return false;
    }

    internal static void ReleaseSearchPrefetch(long requested)
    {
        foreach (var tab in retainedSearchTabs.ToArray())
        {
            tab.PruneSearchColors(visibleOnly: true);
            if (ApplicationResources.SearchCache.Available >= requested) break;
        }
    }

    private void UpdateSearchScopes(bool immediate = false)
    {
        if (removed || snapshot is not { IsAlternateScreen: false } ||
            searchBar.Visibility != Visibility.Visible || searchQuery.Text.Length == 0) return;
        var now = SearchNow;
        bool priorityChanged = false;
        foreach (var (surface, pane) in panes)
        {
            var scope = visibleHighlights.ScopeOf(surface);
            var (left, right) = surface.VisibleColumns();
            var viewport = new TerminalSearch.Viewport(scope.Viewport.First, scope.Viewport.End, left, right);
            if (scope.Rows == default)
            {
                pane.SearchDue = null;
                pane.Pass = SearchPass.Visible;
            }
            else if (immediate || scope.Generation != pane.SearchScope.Generation || pane.SearchScope.Rows == default)
            {
                pane.SearchDue = immediate ? now : now + TerminalHighlightView.IdleDelay;
                pane.Pass = SearchPass.Visible;
            }
            priorityChanged |= pane.PositionRevision != pane.LastPositionRevision || viewport != pane.Viewport;
            pane.Viewport = viewport;
            pane.LastPositionRevision = pane.PositionRevision;
            pane.SearchScope = scope;
        }
        PruneSearchColors(visibleOnly: false);
        if (priorityChanged) ReallocateSearchColors();
        ArmSearchRefresh();
    }

    private void ReallocateSearchColors()
    {
        if (!searchCapped) return;
        // A scroll can free space for an uncached match in another pane
        // whose own viewport did not move. Preserve pending idle deadlines.
        foreach (var pane in panes.Values)
        {
            var rows = pane.SearchScope.Rows;
            if (rows == default || pane.SearchDue is not null && pane.Pass != SearchPass.Prefetch) continue;
            if (!searchCovered.Any(item => item.Value == SearchCoverage.Partial &&
                item.Key >= rows.First && item.Key < rows.End)) continue;
            // Continue an outstanding prefetch after reprioritizing, but
            // do not restart a completed one on another pane's edits.
            pane.Pass = pane.SearchDue is null ? SearchPass.Reallocate : SearchPass.Visible;
            pane.SearchDue = SearchNow;
        }
    }

    private static long SearchCacheBytes(int matches, int lines) => matches * 128L + lines * 64L;

    // The regex worker shares the budget and can reserve memory between
    // checking available space and growing our reservation.
    private static bool TryGrowSearchMemory(ResourceReservation memory, long bytes, bool prefetch)
    {
        long extra = bytes - memory.Size;
        if (extra <= 0) return true;
        if (ApplicationResources.SearchCache.Available < extra + (prefetch ? VisibleWorkspace : 0)) return false;
        try { memory.Resize(bytes); return true; }
        catch (ResourceLimitException) { return false; }
    }

    private void SetSearchMatches(TerminalMatch[] matches)
    {
        if (removed) return;
        long bytes = SearchCacheBytes(matches.Length, searchCovered.Count);
        retainedSearchTabs.Remove(this);
        TerminalHighlightView.MakeRoom(bytes - searchMemory.Size);
        try { searchMemory.Resize(bytes); }
        catch (ResourceLimitException)
        {
            matches = [];
            searchCovered = [];
            searchCapped = false;
            searchMemory.Resize(0);
        }
        searchMatches = matches;
        if (searchMemory.Size != 0) retainedSearchTabs.Add(this);
    }

    private void PruneSearchColors(bool visibleOnly)
    {
        foreach (int first in searchCovered.Keys)
            if (!InSearchScope(first, visibleOnly)) searchCovered.Remove(first);
        if (searchCovered.Count == 0) searchCovered = [];
        else if (searchCovered.Capacity > 2 * searchCovered.Count) searchCovered.TrimExcess();
        searchCapped = searchCovered.ContainsValue(SearchCoverage.Partial);
        if (pendingLines is not null)
        {
            // A pane that moved can retain a completed hit, but its old
            // deadline cannot authorize new work. An overlapping pane may
            // still own the same line under its original deadline.
            pendingOwners = pendingOwners.Where(owner => panes.ContainsValue(owner.Pane)).ToArray();
            foreach (var item in pendingLines)
            {
                if (!InSearchScope(item.Current.StartRow, visibleOnly)) item.Drop();
                else if (!HasOwner(item.Current.StartRow)) item.DropIfWaiting();
            }

            bool HasOwner(int row)
            {
                foreach (var owner in pendingOwners)
                    if (owner.CanStart(row)) return true;
                return false;
            }
        }
        if (searchMatches.Any(hit => !InSearchScope(hit.StartRow, visibleOnly)))
        {
            SetSearchMatches(searchMatches.Where(hit => InSearchScope(hit.StartRow, visibleOnly)).ToArray());
            PublishSearchColors();
        }
        else if (searchMemory.Size > SearchCacheBytes(searchMatches.Length, searchCovered.Count))
            SetSearchMatches(searchMatches);
    }

    private void PublishSearchColors()
    {
        foreach (var (surface, pane) in panes)
            surface.SetSearch(pane.CurrentMatch, searchMatches, scroll: false);
    }

    private async Task UpdateSearchColorsAsync()
    {
        if (colorWork is not null || removed || snapshot is not { IsAlternateScreen: false } captured ||
            searchBar.Visibility != Visibility.Visible || searchQuery.Text.Length == 0) return;
        var now = SearchNow;
        var due = panes.Values.Where(pane => pane.SearchDue <= now).ToArray();
        if (due.Length == 0) return;
        bool prefetch = due.All(pane => pane.Pass == SearchPass.Prefetch);
        var selected = due.Where(pane => (pane.Pass == SearchPass.Prefetch) == prefetch).ToArray();
        foreach (var pane in selected) pane.SearchDue = null;
        if (prefetch && ApplicationResources.SearchCache.Available < SearchWorkspace + VisibleWorkspace) return;

        using var memory = ApplicationResources.SearchCache.Reserve(0);
        Dictionary<int, PendingLine>? lines = null;
        var continuations = new List<(PaneState Pane, (long? Above, long? Below) Last)>();
        foreach (var pane in selected)
        {
            // Reflow can change both the number and the distance of
            // preceding lines. Resume from the last row ID on each side.
            var last = pane.LastPrefetched;
            int above = last.Above is { } up && captured.TryGetIndex(up, out int a) ? a : captured.Count;
            int below = last.Below is { } down && captured.TryGetIndex(down, out int b) ? b : -1;
            foreach (var line in TerminalHighlightView.Lines(captured, pane.SearchScope, prefetch))
            {
                if (!NeedsSearch(line.StartRow, pane.Pass) || lines?.ContainsKey(line.StartRow) == true) continue;
                if (prefetch)
                {
                    bool upper = line.StartRow < pane.SearchScope.Rows.First;
                    if (upper ? line.StartRow >= above : line.StartRow <= below) continue;
                    if (lines?.Count == 256)
                    {
                        continuations.Add((pane, last));
                        break;
                    }
                    long id = captured.DisplayIdentity(line.StartRow).Id;
                    if (upper) last.Above = id;
                    else last.Below = id;
                }
                // Charge the bounded priority queue, sorted output, prior
                // hits and each unique candidate before allocating them.
                long bytes = SearchWorkspace + searchMatches.Length * 16L + ((lines?.Count ?? 0) + 1) * 256L;
                if (!prefetch) TerminalHighlightView.MakeRoom(bytes - memory.Size);
                if (!TryGrowSearchMemory(memory, bytes, prefetch))
                {
                    if (!prefetch)
                        foreach (var waiting in selected) waiting.SearchDue = SearchNow + TimeSpan.FromMilliseconds(500);
                    return;
                }
                (lines ??= []).Add(line.StartRow, new PendingLine(line));
            }
        }
        if (!prefetch)
            foreach (var pane in selected)
            {
                if (pane.Pass == SearchPass.Reallocate) continue;
                pane.Pass = SearchPass.Prefetch;
                pane.LastPrefetched = default;
                pane.SearchDue = now;
            }
        if (lines is null) { ArmSearchRefresh(); return; }

        string query = searchQuery.Text;
        bool caseSensitive = matchCase.IsChecked == true;
        using var work = new CancellationTokenSource();
        colorWork = work;
        var candidates = pendingLines = lines.Values.ToArray();
        pendingOwners = selected.Select(pane => new SearchOwner(pane, pane.SearchScope.Generation, prefetch)).ToArray();
        try
        {
            while (true)
            {
                if (prefetch)
                {
                    if (!TerminalHighlightView.TryAcquirePrefetchWorker())
                    {
                        foreach (var pane in selected)
                            if (pane.Pass == SearchPass.Prefetch && pane.SearchDue is null)
                                pane.SearchDue = SearchNow + TimeSpan.FromMilliseconds(20);
                        return;
                    }
                }
                else await TerminalHighlightView.Workers.WaitAsync(work.Token);
                // Capture cache, candidates and viewport coordinates together
                // after waiting for a worker. Remapping can move any of them.
                var positions = panes.Values.Select(pane => (Pane: pane, pane.PositionRevision, pane.Viewport)).ToArray();
                var previousMatches = searchMatches;
                (TerminalMatch[] Matches, HashSet<int> Incomplete) result;
                try
                {
                    work.Token.ThrowIfCancellationRequested();
                    if (snapshot is null) return;
                    captured = snapshot;
                    lines.Clear();
                    foreach (var item in candidates)
                    {
                        if (item.Dropped) continue;
                        item.Source = item.Current;
                        lines.TryAdd(item.Source.StartRow, item);
                    }
                    if (lines.Count == 0)
                    {
                        ContinuePrefetch();
                        return;
                    }
                    candidates = pendingLines = lines.Values.ToArray();
                    var old = previousMatches.ToArray();
                    var views = positions.Select(item => item.Viewport).ToArray();
                    result = await Task.Run(() => TerminalSearch.Prioritize(captured,
                        SearchHits(captured, candidates, old, query, caseSensitive, work.Token), views, work.Token), work.Token);
                }
                finally { TerminalHighlightView.Workers.Release(); }
                if (work.IsCancellationRequested || snapshot is not { } current) return;
                if (candidates.All(item => item.Dropped))
                {
                    ContinuePrefetch();
                    return;
                }
                bool moved = panes.Count != positions.Length || positions.Any(item =>
                    item.PositionRevision != item.Pane.PositionRevision || item.Viewport != item.Pane.Viewport ||
                    !panes.ContainsValue(item.Pane));
                var hits = result.Matches;
                bool editedHitLine = false;
                if (!current.TryMapSearchResults(captured, hits, out _))
                    hits = current.KeepSearchHighlights(captured, hits, out editedHitLine);
                if (candidates.Any(line => line.Dropped) || !ReferenceEquals(current, captured) ||
                    !ReferenceEquals(previousMatches, searchMatches))
                    hits = KeepCurrentSearchHits(hits, candidates);
                // Filtering superseded hits leaves vacancies if they had
                // displaced valid ones. Revisit the cap only when needed.
                if (result.Incomplete.Count != 0 && (hits.Length < TerminalSearch.Limit ||
                    moved && searchMatches.Length > 0 && TerminalSearch.LosesHigherPriorityHit(current,
                        searchMatches, hits, panes.Values.Select(pane => pane.Viewport).ToArray())))
                    continue;
                // A dense result can cost more than the scan. Reclaim
                // speculative hits only for results that still apply.
                var beforeReclaim = searchMatches;
                if (!prefetch)
                    TerminalHighlightView.MakeRoom(SearchCacheBytes(hits.Length, searchCovered.Count + lines.Count)
                        - searchMemory.Size - memory.Size);
                if (!ReferenceEquals(beforeReclaim, searchMatches))
                    hits = KeepCurrentSearchHits(hits, candidates);
                long bytes = SearchCacheBytes(hits.Length, searchCovered.Count + lines.Count) - searchMemory.Size;
                if (!TryGrowSearchMemory(memory, bytes, prefetch))
                {
                    DeferVisible();
                    return;
                }
                ContinuePrefetch();
                foreach (var line in candidates)
                    if (!line.Dropped) searchCovered[line.Current.StartRow] = SearchCoverage.Complete;
                foreach (int first in result.Incomplete)
                    if ((!lines.TryGetValue(first, out var pending) || !pending.Dropped) &&
                        current.MapHighlightLine(captured, captured.LogicalLine(first)) is { } line &&
                        searchCovered.ContainsKey(line.StartRow))
                        searchCovered[line.StartRow] = SearchCoverage.Partial;
                searchCapped = searchCovered.ContainsValue(SearchCoverage.Partial);
                searchMemory.Absorb(memory);
                SetSearchMatches(hits);
                PublishSearchColors();
                if (editedHitLine || moved) ReallocateSearchColors();
                return;
            }
        }
        catch (OperationCanceledException) when (work.IsCancellationRequested) { }
        catch (ResourceLimitException) { DeferVisible(); }
        finally
        {
            if (colorWork == work)
            {
                colorWork = null;
                pendingLines = null;
                pendingOwners = [];
                ArmSearchRefresh();
            }
        }

        void ContinuePrefetch()
        {
            // A pane may have no candidates in this batch. Its remaining
            // work survives even when every candidate was superseded.
            foreach (var (pane, last) in continuations)
            {
                if (pane.Pass == SearchPass.Reallocate)
                {
                    // Finish the visible update before resuming prefetch.
                    pane.Pass = SearchPass.Visible;
                }
                else if (pane.Pass == SearchPass.Prefetch && pane.SearchDue is null)
                {
                    pane.LastPrefetched = last;
                    pane.SearchDue = now;
                }
            }
        }

        void DeferVisible()
        {
            if (prefetch) return;
            foreach (var pane in selected.Where(pane => pane.Pass != SearchPass.Visible))
            {
                if (pane.Pass == SearchPass.Prefetch) pane.Pass = SearchPass.Visible;
                pane.SearchDue = SearchNow + TimeSpan.FromMilliseconds(500);
            }
        }
    }

    // A line can leave all panes and return before a worker publishes.
    // Keep results only for continuously eligible lines or surviving hits
    // from the old cache that the dispatcher has already validated.
    private TerminalMatch[] KeepCurrentSearchHits(TerminalMatch[] hits, PendingLine[] pending)
    {
        var valid = pending.Where(line => !line.Dropped).Select(line => line.Current)
            .OrderBy(line => line.StartRow).ToArray();
        int index = 0, old = 0, kept = 0;
        foreach (var hit in hits)
        {
            while (index < valid.Length && valid[index].EndRow < hit.StartRow) index++;
            while (old < searchMatches.Length && (searchMatches[old].StartRow, searchMatches[old].StartOffset)
                .CompareTo((hit.StartRow, hit.StartOffset)) < 0) old++;
            if (index < valid.Length && valid[index].StartRow <= hit.StartRow ||
                old < searchMatches.Length && searchMatches[old] == hit)
                hits[kept++] = hit;
        }
        return kept == hits.Length ? hits : hits[..kept];
    }

    private static IEnumerable<TerminalMatch> SearchHits(TerminalSnapshot snapshot,
        PendingLine[] lines, TerminalMatch[] old, string query, bool matchCase, CancellationToken token)
    {
        foreach (var item in lines)
            if (item.TryStart())
                foreach (var hit in snapshot.FindMatchesFrom(query, matchCase,
                    item.Source.StartRow, token, item.Source.EndRow + 1))
                    yield return hit;

        // Retain old hits on lines whose replacement did not start.
        int index = 0;
        foreach (var line in lines.Where(item => item.Started).Select(item => item.Source).OrderBy(line => line.StartRow))
        {
            while (index < old.Length && old[index].StartRow < line.StartRow) yield return old[index++];
            while (index < old.Length && old[index].StartRow <= line.EndRow) index++;
        }
        while (index < old.Length) yield return old[index++];
    }
}
