using System.Diagnostics;
using System.Runtime.CompilerServices;
using System.Text;
using System.Windows.Threading;
using TabTty.Core;

namespace TabTty.App;

internal sealed class TerminalHighlightView
{
    internal const int WorkerLimit = 2;
    internal static readonly TimeSpan IdleDelay = TimeSpan.FromMilliseconds(100);
    internal static SemaphoreSlim Workers { get; } = new(WorkerLimit, WorkerLimit);
    internal static bool TryAcquirePrefetchWorker() => Workers.CurrentCount == WorkerLimit && Workers.Wait(0);
    private const long MatchWorkspace = 65536 * 4 + 4096 * 128 + 256;
    // Keep workspace for concurrent visible matches and searches even while
    // projecting prefetched spans into per-row overlays.
    private static bool CanPrefetch => ApplicationResources.SearchCache.Available >= MatchWorkspace * (WorkerLimit + 1);
    // All tab caches and search reservations are published on the WPF dispatcher.
    private static readonly HashSet<TerminalHighlightView> prefetchOwners = [];

    internal static void MakeRoom(long bytes)
    {
        if (ApplicationResources.SearchCache.Available >= bytes) return;
        foreach (var owner in prefetchOwners.ToArray())
        {
            owner.ReplaceCache(owner.cached.Where(line => !owner.CanReclaim(line)).ToList());
            owner.PublishProjected();
            if (ApplicationResources.SearchCache.Available >= bytes) break;
        }
        if (ApplicationResources.SearchCache.Available < bytes) TerminalTab.ReleaseSearchPrefetch(bytes);
    }

    private sealed class Pane(Action<bool> viewport, Action presentation)
    {
        internal Action<bool> Viewport { get; } = viewport;
        internal Action Presentation { get; } = presentation;
        internal (int First, int End) ViewportRows;
        internal int PageRows;
        internal (int First, int End) Rows;
        internal (int First, int End) Scope;
        internal double ViewportHeight;
        internal long Generation;
        internal PaneScope CurrentScope => new(Generation, ViewportRows, Rows, Scope);
        internal TimeSpan? Due;
        internal bool Prefetch;
        internal CancellationTokenSource? Work;
    }

    private readonly Dictionary<TerminalSurface, Pane> surfaces = [];
    internal event Action? ScopesChanged;
    internal readonly record struct PaneScope(long Generation, (int First, int End) Viewport,
        (int First, int End) Rows, (int First, int End) Scope);

    internal PaneScope ScopeOf(TerminalSurface surface) => surfaces.TryGetValue(surface, out var pane)
        ? pane.CurrentScope : default;
    private readonly DispatcherTimer timer;
    private readonly TerminalHighlightState state;
    private readonly TimeProvider clock;
    private readonly TimeSpan idleDelay;
    private readonly long origin;
    private TimeSpan Now => clock.GetElapsedTime(origin);
    internal bool IsHighlighting => running || rules is { IsEmpty: false } && surfaces.Values.Any(pane => pane.Due is not null);
    internal Action<TerminalSnapshot, int>? PrefetchStarted { get; init; }
    internal Action<Guid>? RuleTimedOut { get; init; }
    internal Action<TerminalSnapshot, int>? EvaluationStarted { get; init; }
    internal Action? EvaluationFinished { get; init; }
    internal Action<int>? EvaluationsDiscarded { get; init; }
    private TerminalSnapshot? snapshot;
    private TerminalHighlightRules? rules;
    private bool running;
    private Action<TerminalSnapshot>? prunePending;
    private List<LineResult> cached = [];
    private Dictionary<int, ReadOnlyMemory<TerminalHighlightSpan>> rowOverlays = [];
    private long evaluationRevision;
    private long cacheRevision;
    private bool changingLayout;
    private TimeSpan? projectAfter;

    public TerminalHighlightView(Dispatcher dispatcher, TerminalHighlightState state,
        TimeProvider? clock = null, TimeSpan? idleDelay = null)
    {
        this.clock = clock ?? TimeProvider.System;
        origin = this.clock.GetTimestamp();
        this.idleDelay = idleDelay ?? IdleDelay;
        this.state = state;
        state.Changed += RulesChanged;
        timer = new DispatcherTimer(DispatcherPriority.Background, dispatcher);
        timer.Tick += async (_, _) => await UpdateAsync();
        RulesChanged(HighlightChange.Rules);
    }

    // Reparenting a scroller during a split can briefly hide it. Only the
    // final arrangement determines which lines still belong to the tab.
    internal IDisposable ChangeLayout(System.Windows.FrameworkElement parent)
    {
        changingLayout = true;
        return new LayoutChange(this, parent);
    }

    private sealed class LayoutChange(TerminalHighlightView view, System.Windows.FrameworkElement parent) : IDisposable
    {
        public void Dispose()
        {
            // A newly inserted ScrollViewer connects its content on layout.
            try { parent.UpdateLayout(); }
            finally { view.changingLayout = false; }
            view.UpdateScope();
        }
    }

    internal void Attach(TerminalSurface surface)
    {
        var pane = new Pane(automatic => UpdateScope(scrolled: automatic ? null : surface), () => UpdateScope());
        surfaces.Add(surface, pane);
        surface.ViewportChanged += pane.Viewport;
        surface.PresentationChanged += pane.Presentation;
        surface.SetHighlights(rowOverlays);
        UpdateScope();
    }

    internal void Detach(TerminalSurface surface)
    {
        if (!surfaces.Remove(surface, out var pane)) return;
        surface.ViewportChanged -= pane.Viewport;
        surface.PresentationChanged -= pane.Presentation;
        pane.Work?.Cancel();
        surface.SetHighlights(new Dictionary<int, ReadOnlyMemory<TerminalHighlightSpan>>());
        UpdateScope();
    }

    public void Detach()
    {
        state.Changed -= RulesChanged;
        foreach (var surface in surfaces.Keys.ToArray()) Detach(surface);
        ResetForSession();
    }

    internal void ResetForSession()
    {
        evaluationRevision++;
        timer.Stop();
        foreach (var pane in surfaces.Values)
        {
            pane.Work?.Cancel();
            pane.Due = null;
            pane.ViewportRows = default;
            pane.PageRows = 0;
            pane.Rows = default;
            pane.Scope = default;
            pane.Prefetch = false;
        }
        snapshot = null;
        ReplaceCache([]);
        Publish();
    }

    private void RulesChanged(HighlightChange change)
    {
        rules = state.Matcher;
        if (change == HighlightChange.Styles)
        {
            foreach (var line in cached)
                if (line.Projection is { } projection) projection.UpdateStyles(state);
            foreach (var surface in surfaces.Keys) surface.SetHighlights(rowOverlays);
            return;
        }
        cacheRevision++;
        if (change == HighlightChange.Rules)
        {
            evaluationRevision++;
            ReplaceCache([]);
        }
        else
        {
            ReplaceCache(cached.Where(line => line.Status == LineStatus.Complete).ToList());
            foreach (var line in cached)
                line.Projection?.RemoveSuspended(state.Suspended);
        }
        foreach (var pane in surfaces.Values)
        {
            pane.Work?.Cancel();
            if (pane.Rows != default && (change == HighlightChange.Rules || pane.Due is null || pane.Prefetch))
            {
                pane.Prefetch = false;
                pane.Due = Now;
            }
        }
        Publish();
        Schedule();
    }

    public void SetSnapshot(TerminalSnapshot updated)
    {
        var previous = snapshot;
        bool textChanged = rules is { IsEmpty: false } && (previous is null || !updated.HasSameHighlightText(previous));
        if (textChanged && previous is not null && cached.Count > 0)
            ReplaceCache(Remap(updated, previous, cached));
        snapshot = updated;
        UpdateScope(previous, textChanged);
    }

    private void UpdateScope(TerminalSnapshot? previous = null, bool textChanged = false, TerminalSurface? scrolled = null)
    {
        if (changingLayout || snapshot is not { } view) return;
        TimeSpan deadline = Now + idleDelay;
        foreach (var (surface, pane) in surfaces)
        {
            var (first, end) = view.IsAlternateScreen || !surface.IsPresentationActive
                ? default : surface.HighlightRows();
            var rows = view.WholeLines(first, end);
            int pageRows = surface.PageRowCount;
            int distance = 10 * pageRows;
            pane.Scope = rows == default ? default : view.WholeLines(first - distance, end + distance);
            // Following output can move within a wrapped line even when only
            // the background changed. Compare the top row's mapped position
            // so history retention alone does not restart the wait.
            bool rangeChanged = previous is null
                ? pane.Rows != rows || pane.ViewportRows != (first, end) || pane.PageRows != pageRows
                : !view.HasSameLogicalText(previous, TextRows(previous, pane.Rows), TextRows(view, rows)) ||
                    pane.ViewportRows.First != first && view.MapViewportRowFrom(previous, pane.ViewportRows.First) != first;
            if (surface == scrolled || pane.ViewportHeight != surface.ViewportHeight || rangeChanged)
            {
                pane.Generation++;
                pane.Work?.Cancel();
                pane.Prefetch = false;
                pane.Due = rows == default ? null : deadline;
            }
            else if (previous is not null && rows.End > view.TextRowCount &&
                rows.End - view.TextRowCount > pane.Rows.End - previous.TextRowCount)
            {
                // New paint-only rows need their own result without delaying
                // pending work or interrupting matching on unchanged text.
                if (pane.Prefetch || pane.Due is null) pane.Due = pane.Work is null ? deadline : Now;
                pane.Prefetch = false;
            }
            pane.ViewportRows = (first, end);
            pane.PageRows = pageRows;
            pane.Rows = rows;
            pane.ViewportHeight = surface.ViewportHeight;
        }
        if (surfaces.Values.All(pane => pane.Scope == default)) cacheRevision++;
        prunePending?.Invoke(view);
        bool evicted = cached.Any(line => !InScope(line));
        if (evicted) ReplaceCache(cached.Where(InScope).ToList());
        else TrackPrefetch();
        if (evicted || textChanged) Publish();
        ScopesChanged?.Invoke();
        Schedule();

        static (int First, int End) TextRows(TerminalSnapshot snapshot, (int First, int End) range) =>
            (Math.Min(range.First, snapshot.TextRowCount), Math.Min(range.End, snapshot.TextRowCount));
    }

    // Scope boundaries include whole logical lines.
    private bool InScope(LineResult line) => InScope(line.Anchor.StartRow);
    private bool InScope(int first) => surfaces.Values.Any(pane =>
        first >= pane.Scope.First && first < pane.Scope.End);

    private bool Visible(LineResult line) => surfaces.Values.Any(pane =>
        line.Anchor.StartRow < pane.Rows.End && line.Anchor.EndRow >= pane.Rows.First);

    internal static IEnumerable<TerminalMatch> Lines(TerminalSnapshot view, PaneScope pane, bool prefetch)
    {
        var (_, viewport, rows, scope) = pane;
        if (!prefetch)
        {
            for (int row = rows.First; row < rows.End;)
            {
                var line = view.LogicalLine(row);
                yield return line;
                row = line.EndRow + 1;
            }
            yield break;
        }
        // A visible line can span many rows outside the pane. Measure the
        // nearest fragment of each candidate from the actual viewport.
        int above = rows.First, below = rows.End;
        while (above > scope.First || below < scope.End)
        {
            if (above > scope.First && (below >= scope.End || viewport.First - above <= below - viewport.End))
            {
                var line = view.LogicalLine(above - 1);
                yield return line;
                above = line.StartRow;
            }
            else
            {
                var line = view.LogicalLine(below);
                yield return line;
                below = line.EndRow + 1;
            }
        }
    }

    private void Schedule()
    {
        timer.Stop();
        if (running || rules is not { IsEmpty: false }) return;
        TimeSpan? next = projectAfter;
        foreach (var pane in surfaces.Values)
            if (pane.Due is { } due && (next is null || due < next)) next = due;
        if (next is null) return;
        timer.Interval = TimeSpan.FromMilliseconds(Math.Max(0, Math.Ceiling((next.Value - Now).TotalMilliseconds)));
        timer.Start();
    }

    internal async Task UpdateAsync()
    {
        timer.Stop();
        if (running || snapshot is not { } captured || rules is not { IsEmpty: false } matcher) return;
        var now = Now;
        if (projectAfter <= now) Publish();
        var pane = surfaces.Values.FirstOrDefault(candidate => !candidate.Prefetch && candidate.Due <= now)
            ?? surfaces.Values.FirstOrDefault(candidate => candidate.Due <= now);
        if (pane is null)
        {
            Schedule();
            return;
        }

        // Only this pane owns the pending work. Other panes may keep scrolling
        // while it waits for a shared worker or evaluates a slice.
        pane.Due = null;
        running = true;
        using var cancellation = new CancellationTokenSource();
        pane.Work = cancellation;
        var token = cancellation.Token;
        bool prefetch = pane.Prefetch;
        long revision = evaluationRevision;
        long capturedCache = cacheRevision;
        var calculatedResults = new List<LineResult>();
        var excluded = new HashSet<Guid>(state.Suspended);
        var timeouts = new HashSet<Guid>();
        bool retryMatch = false;
        int started = 0;
        var existing = cached.Where(line => prefetch || line.Status != LineStatus.PrefetchTimeout)
            .Select(line => line.Anchor.StartRow).ToHashSet();
        var scope = pane.CurrentScope;
        IEnumerable<TerminalMatch> Candidates() => Lines(captured, scope, prefetch)
            .Where(line => !existing.Contains(line.StartRow));
        using var pending = Candidates().GetEnumerator();
        HashSet<int>? retainedRows = null;
        prunePending = latest =>
        {
            // A worker may still hold completed lines when the dispatcher
            // handles several viewport changes. Keep only continuous coverage.
            // Publish an immutable view. The worker can be in the middle
            // of a slice while this dispatcher prunes its remaining lines.
            var next = (retainedRows ?? Candidates().Select(line => line.StartRow)).ToHashSet();
            bool unchanged = latest.HasSameHighlightText(captured);
            next.RemoveWhere(first =>
            {
                if (unchanged) return !InScope(first);
                return latest.MapHighlightLine(captured, captured.LogicalLine(first)) is not { } mapped ||
                    !InScope(mapped.StartRow);
            });
            Volatile.Write(ref retainedRows, next);
        };
        bool SkipSuperseded()
        {
            while (Volatile.Read(ref retainedRows) is { } kept && !kept.Contains(pending.Current.StartRow))
                if (!pending.MoveNext()) return false;
            return true;
        }
        try
        {
            bool more = pending.MoveNext();
            while (true)
            {
                // A dispatcher turn between slices can replace the pane's
                // deadline even if a paint-only change kept this work alive.
                if (token.IsCancellationRequested || pane.Due is not null) return;
                if (!more || !SkipSuperseded()) break;
                if (prefetch)
                {
                    if (surfaces.Values.Any(other => !other.Prefetch && other.Due <= Now) ||
                        !TryAcquirePrefetchWorker())
                    {
                        pane.Due = Now + TimeSpan.FromMilliseconds(20);
                        break;
                    }
                }
                else await Workers.WaitAsync(token);
                try
                {
                    if (!prefetch) MakeRoom(MatchWorkspace);
                    more = await Task.Run(() =>
                    {
                        long slice = Stopwatch.GetTimestamp();
                        do
                        {
                            if (!SkipSuperseded()) return false;
                            LineResult calculated = MatchLine(captured, pending.Current, matcher, excluded, token, rule =>
                            {
                                RuleTimedOut?.Invoke(rule);
                                if (prefetch) return;
                                timeouts.Add(rule);
                                excluded.Add(rule);
                            }, ref started, prefetch);
                            if (calculated.Memory is not null) calculatedResults.Add(calculated);
                            if (calculated.ResourceLimited) { retryMatch = !prefetch; return false; }
                            if (!pending.MoveNext()) return false;
                        }
                        while (Stopwatch.GetElapsedTime(slice).TotalMilliseconds < 20);
                        return true;
                    }, token);
                }
                finally { Workers.Release(); }
                // Share completed lines before a slower slice can delay a
                // waiting pane or a live-screen read. A visible timeout first
                // needs the tab-wide suspension transition below.
                if (more && timeouts.Count == 0) PublishSlice();
            }
            if (retryMatch) pane.Due = Now + TimeSpan.FromMilliseconds(500);
            else if (!prefetch && pane.Scope != pane.Rows)
            {
                pane.Prefetch = true;
                pane.Due = Now;
            }
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { }
        finally
        {
            prunePending = null;
            pane.Work = null;
            running = false;
            PublishSlice(finishing: true);
        }

        void PublishSlice(bool finishing = false)
        {
            // Moving a pane cancels unstarted work. Completed lines can still
            // belong to another pane, including one waiting for its deadline.
            bool changed = false;
            if (calculatedResults.Count != 0 && revision == evaluationRevision && capturedCache == cacheRevision &&
                snapshot is { } latest)
            {
                var kept = calculatedResults.Where(line => retainedRows is null || retainedRows.Contains(line.Anchor.StartRow));
                var updated = latest.HasSameHighlightText(captured) ? kept : Remap(latest, captured, kept);
                var merged = cached.ToDictionary(line => line.Anchor.StartRow);
                foreach (LineResult line in updated)
                {
                    if (!InScope(line)) continue;
                    merged[line.Anchor.StartRow] = line;
                    changed = true;
                }
                ReplaceCache(merged.Values.ToList());
            }
            var retained = cached.Select(line => line.Memory).ToHashSet();
            foreach (var line in calculatedResults)
                if (!retained.Contains(line.Memory)) line.Memory!.Dispose();
            EvaluationsDiscarded?.Invoke(started - calculatedResults.Count(line =>
                line.Status == LineStatus.Complete && retained.Contains(line.Memory)));
            calculatedResults.Clear();
            started = 0;
            // A viewport can leave after a regex times out, while the session and matcher still own that timeout.
            if (finishing && revision == evaluationRevision && state.Suspend(timeouts)) return;
            if (changed) Publish(repaint: false);
            if (finishing) Schedule();
        }
    }

    private void ReplaceCache(List<LineResult> next)
    {
        var retained = next.Select(line => line.Memory).ToHashSet();
        var projections = next.Select(line => line.Projection).ToHashSet();
        foreach (var line in cached)
        {
            if (!retained.Contains(line.Memory)) line.Memory?.Dispose();
            if (!projections.Contains(line.Projection)) line.Projection?.Memory.Dispose();
        }
        cached = next;
        TrackPrefetch();
    }

    // Reclaim only speculative results. The charged limit and timeout
    // markers have no color ranges and suppress repeated expensive work.
    private bool CanReclaim(LineResult line) => line.Status == LineStatus.Complete && !Visible(line);

    private void TrackPrefetch()
    {
        if (cached.Any(CanReclaim)) prefetchOwners.Add(this);
        else prefetchOwners.Remove(this);
    }

    private LineResult MatchLine(TerminalSnapshot snapshot, TerminalMatch anchor, TerminalHighlightRules matcher,
        HashSet<Guid> excluded, CancellationToken token, Action<Guid> onTimeout, ref int started, bool prefetch)
    {
        ResourceReservation? memory;
        if (prefetch && !CanPrefetch)
            return new LineResult(default, [], null, ResourceLimited: true);
        try { memory = ApplicationResources.SearchCache.Reserve(MatchWorkspace); }
        catch (ResourceLimitException) { memory = null; }
        var text = new StringBuilder();
        bool limit = false;
        try
        {
            for (int index = anchor.StartRow; index <= anchor.EndRow; index++)
            {
                token.ThrowIfCancellationRequested();
                string row = snapshot[index];
                limit |= row.Length > 65536 - text.Length;
                if (!limit && memory is not null) text.Append(row);
            }
            if (memory is null) return new LineResult(anchor, [], null, ResourceLimited: true);
            LineStatus status = LineStatus.Limited;
            TerminalHighlightSpan[] spans = [];
            if (!limit)
            {
                string input = text.ToString();
                TerminalHighlightResult matches;
                started++;
                if (prefetch) PrefetchStarted?.Invoke(snapshot, anchor.StartRow);
                EvaluationStarted?.Invoke(snapshot, anchor.StartRow);
                try { matches = matcher.MatchWithRuleIds(input, excluded, token, onTimeout); }
                finally { EvaluationFinished?.Invoke(); }
                if (prefetch && matches.TimedOut.Length != 0) status = LineStatus.PrefetchTimeout;
                else if (!matches.LimitReached)
                {
                    status = LineStatus.Complete;
                    spans = matches.Spans;
                }
            }
            memory.Resize(128 + spans.LongLength * 128);
            var result = new LineResult(anchor, spans, memory, Status: status);
            memory = null;
            return result;
        }
        finally { memory?.Dispose(); }
    }

    private static List<LineResult> Remap(TerminalSnapshot latest, TerminalSnapshot previous,
        IEnumerable<LineResult> old)
    {
        var result = new List<LineResult>();
        var mapped = new HashSet<int>();
        foreach (var line in old)
        {
            // Several empty lines can join into one wrapped line between frames.
            if (latest.MapHighlightLine(previous, line.Anchor) is not { } match || !mapped.Add(match.StartRow)) continue;
            bool sameRows = line.Anchor.EndRow - line.Anchor.StartRow == match.EndRow - match.StartRow;
            for (int offset = 0; sameRows && match.StartRow + offset <= match.EndRow; offset++)
                sameRows = previous[line.Anchor.StartRow + offset].Length == latest[match.StartRow + offset].Length;
            result.Add(sameRows && match == line.Anchor ? line :
                line with { Anchor = match, Projection = sameRows ? line.Projection : null });
        }
        return result;
    }

    private void Publish(bool repaint = true)
    {
        bool needsProjection = false;
        TimeSpan now = Now;
        if (snapshot is { } view && (projectAfter is null || now >= projectAfter))
        {
            // A visible result can fit the matcher but still need more room
            // for its wrapped overlays. Reclaim speculative entries first.
            foreach (var line in cached.Where(NeedsProjection).Where(Visible).ToArray())
            {
                try { line.Projection = ProjectLine(view, line); }
                catch (ResourceLimitException)
                {
                    MakeRoom(long.MaxValue);
                    try { line.Projection = ProjectLine(view, line); }
                    catch (ResourceLimitException) { }
                }
                needsProjection |= line.Projection is null;
                // An offscreen slice can also complete a deferred visible line.
                repaint |= line.Projection is not null;
            }
            bool drop = false;
            foreach (var line in cached.Where(NeedsProjection))
            {
                if (Visible(line)) continue;
                if (!CanPrefetch)
                {
                    drop = true;
                    break;
                }
                try { line.Projection = ProjectLine(view, line); }
                catch (ResourceLimitException) { drop = true; break; }
            }
            if (drop) ReplaceCache(cached.Where(line => !NeedsProjection(line) || Visible(line)).ToList());
        }
        else needsProjection = cached.Any(NeedsProjection);
        if (!needsProjection) projectAfter = null;
        else if (projectAfter is null || now >= projectAfter) projectAfter = now + TimeSpan.FromMilliseconds(500);
        PublishProjected(repaint);

        static bool NeedsProjection(LineResult line) => line.Spans.Length > 0 && line.Projection is null;
    }

    private void PublishProjected(bool repaint = true)
    {
        var overlays = new Dictionary<int, ReadOnlyMemory<TerminalHighlightSpan>>();
        foreach (var line in cached)
            if (line.Projection is { } projection)
                foreach (var row in projection.Rows)
                    if (!row.Spans.IsEmpty) overlays.Add(line.Anchor.StartRow + row.Offset, row.Spans);
        rowOverlays = overlays;
        foreach (var surface in surfaces.Keys) surface.SetHighlights(overlays, repaint);
    }

    private LineProjection ProjectLine(TerminalSnapshot view, LineResult line)
    {
        int first = line.Anchor.StartRow;
        int rows = line.Anchor.EndRow - first + 1;
        int spanSize = Unsafe.SizeOf<TerminalHighlightSpan>();
        using var staging = ApplicationResources.SearchCache.Reserve((rows + 1) * sizeof(int) + 32L);
        var offsets = new int[rows + 1];
        for (int row = 0; row < rows; row++) offsets[row + 1] = offsets[row] + view[first + row].Length;

        var byRow = new Dictionary<int, List<TerminalHighlightSpan>>();
        foreach (var span in line.Spans)
        {
            if (state.Suspended.Contains(span.RuleId)) continue;
            var style = state.Style(span.RuleId);
            int left = 0, right = rows;
            while (left < right)
            {
                int middle = left + (right - left) / 2;
                if (offsets[middle + 1] <= span.Start) left = middle + 1;
                else right = middle;
            }
            for (int row = left; row < rows && offsets[row] < span.End; row++)
            {
                if (offsets[row] == offsets[row + 1]) continue;
                if (!byRow.TryGetValue(row, out var spans))
                {
                    staging.Add(192);
                    byRow.Add(row, spans = []);
                }
                staging.Add(spanSize * 4L);
                spans.Add(span with { Start = Math.Max(0, span.Start - offsets[row]),
                    End = Math.Min(offsets[row + 1], span.End) - offsets[row], Style = style });
            }
        }
        var projected = ApplicationResources.SearchCache.Reserve(byRow.Values.Sum(spans => 128L + spans.Count * (long)spanSize));
        try { return new LineProjection(byRow.Select(pair => new ProjectedRow(pair.Key, pair.Value.ToArray())).ToArray(), projected); }
        catch { projected.Dispose(); throw; }
    }

    // Limited lines stay pending for observation. Only visible matching retries
    // a timeout seen while looking ahead.
    private enum LineStatus { Complete, Limited, PrefetchTimeout }

    private sealed record LineResult(TerminalMatch Anchor, TerminalHighlightSpan[] Spans, ResourceReservation? Memory,
        bool ResourceLimited = false, LineStatus Status = LineStatus.Complete)
    {
        internal LineProjection? Projection { get; set; }
    }

    private readonly record struct ProjectedRow(int Offset, Memory<TerminalHighlightSpan> Spans);

    private sealed record LineProjection(ProjectedRow[] Rows, ResourceReservation Memory)
    {
        internal void UpdateStyles(TerminalHighlightState state)
        {
            foreach (var row in Rows)
                foreach (ref var span in row.Spans.Span)
                    span = span with { Style = state.Style(span.RuleId) };
        }

        internal void RemoveSuspended(IReadOnlySet<Guid> suspended)
        {
            for (int i = 0; i < Rows.Length; i++)
            {
                var row = Rows[i];
                var spans = row.Spans.Span;
                int kept = 0;
                foreach (var span in spans)
                    if (!suspended.Contains(span.RuleId)) spans[kept++] = span;
                if (kept != spans.Length) Rows[i] = row with { Spans = row.Spans[..kept] };
            }
        }
    }

    internal (long Id, long Revision, ReadOnlyMemory<TerminalHighlightSpan> Spans)? CaptureAiRow(int row)
    {
        if (snapshot is not { } view) return null;
        int index = view.ScreenStartRow + row - 1;
        if (index >= view.Count || !cached.Any(line => line.Status == LineStatus.Complete &&
            line.Anchor.StartRow <= index && index <= line.Anchor.EndRow &&
            (line.Spans.Length == 0 || line.Projection is not null))) return null;
        var identity = view.DisplayIdentity(index);
        return (identity.Id, identity.Revision, rowOverlays.GetValueOrDefault(index));
    }
}
