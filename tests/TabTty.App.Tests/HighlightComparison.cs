using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private enum HighlightMode { Burst, Follow, Manual, Split, Cached }

    private static async Task HighlightComparison(string cyclePath, string report)
    {
        byte[] cycle = File.ReadAllBytes(cyclePath);
        string digest = CheckComparisonCycle(cycle);
        var started = DateTimeOffset.UtcNow;
        var build = ComparisonBuild();
        using var results = new StreamWriter(report) { AutoFlush = true };
        results.WriteLine(JsonSerializer.Serialize(new
        {
            started, build, os = RuntimeInformation.OSDescription,
            runtime = RuntimeInformation.FrameworkDescription, processors = Environment.ProcessorCount,
            columns = 120, rows = 40, retainedRows = 5000, cycleSha256 = digest, splits = ComparisonWire.Splits,
            rules = HighlightPatterns(100).Select(rule => new { rule.Pattern, rule.Style.Background })
        }));
        await LongHighlightLines(report);
        int[] delays = [100, 150, 200, 500];
        for (int repeat = 0; repeat < 3; repeat++)
        foreach (int count in new[] { 10, 100 })
        for (int index = 0; index < delays.Length; index++)
        {
            int delay = delays[(index + repeat + (count == 100 ? 2 : 0)) % delays.Length];
            Console.WriteLine($"Round {repeat + 1}, {count} rules, {delay} ms");
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(60));
            var wire = new ComparisonWire([]);
            await using var session = new TerminalSession(wire, ConnectionProfile.CreateSerial("test", new("COM1")), null, 5000, (120, 40));
            var replay = new HighlightReplay(session, wire, cycle, count, delay);
            try
            {
                await replay.Start(deadline.Token);
                foreach (int interval in new[] { 50, 125, 175, 250 })
                foreach (var mode in Enum.GetValues<HighlightMode>())
                    results.WriteLine(JsonSerializer.Serialize(await replay.Measure(repeat + 1, mode, interval, deadline.Token)));
                replay.CheckCycle();
            }
            finally { replay.Close(); }
        }
    }

    private sealed class HighlightReplay(TerminalSession session, ComparisonWire wire, byte[] cycle, int count, int delay)
    {
        private readonly TerminalSurface live = new();
        private readonly TerminalSurface history = new();
        private readonly Window window = new() { Width = 1250, Height = 720, ShowInTaskbar = false, ShowActivated = false };
        private readonly HighlightSet set = new(Guid.NewGuid(), "Reference", true, HighlightPatterns(count));
        private readonly string[] lines = Encoding.UTF8.GetString(cycle).Split('\n');
        private int line, batch, burst;
        private TerminalSnapshot snapshot = null!;

        internal async Task Start(CancellationToken token)
        {
            var grid = new Grid();
            grid.RowDefinitions.Add(new());
            grid.RowDefinitions.Add(new());
            Grid.SetRow(history.Scroller, 1);
            grid.Children.Add(live.Scroller);
            grid.Children.Add(history.Scroller);
            window.Content = grid;
            window.Show();
            snapshot = await wire.Receive(session, cycle, token);
            live.UpdateSnapshotPosition(snapshot);
            history.UpdateSnapshotPosition(snapshot);
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
        }

        internal void Close() => window.Close();

        internal async Task<object> Measure(int repeat, HighlightMode mode, int interval, CancellationToken token)
        {
            Func<int, byte[]>? payload = mode switch
            {
                HighlightMode.Burst => _ => Encoding.UTF8.GetBytes("\r" + lines[2 + 6 * burst++]),
                HighlightMode.Follow => i => NextBatch(finishBurst: i == 0),
                HighlightMode.Split => _ => NextBatch(finishBurst: false),
                HighlightMode.Manual or HighlightMode.Cached => null,
                _ => throw new ArgumentOutOfRangeException(nameof(mode))
            };
            bool split = mode == HighlightMode.Split, cached = mode == HighlightMode.Cached;
            bool scroll = payload is null || split;
            var pane = split ? history : live;
            history.Scroller.Visibility = split ? Visibility.Visible : Visibility.Collapsed;
            if (cached) live.ScrollToRow(ErrorRow(snapshot, 2300));
            else live.ScrollToEnd();
            if (split)
            {
                history.UpdateSnapshotPosition(snapshot);
                history.ScrollToRow(ErrorRow(snapshot, 1600));
            }
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            var state = new TerminalHighlightState();
            var work = new HighlightCost();
            var view = work.CreateView(window.Dispatcher, state, delay);
            var drawn = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var settled = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var inputs = new List<double>();
            var scrolls = new List<double>();
            var changes = new List<long>();
            (long Id, long Revision) target = default, requested = default;
            long requestTime = 0, firstDraw = 0, drawStart = 0;
            int redraws = 0, missedScrolls = 0;
            double drawingMs = 0;
            bool lastUpdate = false;
            int events = 3 + (split ? (int)Math.Ceiling(600d / interval) : 0);
            try
            {
                view.Attach(live);
                if (split) view.Attach(history);
                view.SetSnapshot(snapshot);
                state.SetRules(set);
                while (!Ready(live) || split && !Ready(history)) await Task.Delay(10, token);
                await WaitForHighlightIdle(view, token);
                int page = pane.PageRowCount;
                int anchor = pane.VisibleRows().First;
                int direction = repeat % 2 == 0 ? -1 : 1;
                int[] nearby = cached ? Enumerable.Range(1, 3)
                    .Select(i => ErrorRow(snapshot, anchor + direction * 2 * page * i)).ToArray() : [];
                foreach (int row in nearby)
                    if (!work.Prefetched.Contains(snapshot.DisplayIdentity(row)))
                        throw new InvalidOperationException("The nearby history line was never prefetched.");
                work.Reset();
                int inputsBefore = wire.Inputs;
                live.DrawingStarted = history.DrawingStarted = () => drawStart = Stopwatch.GetTimestamp();
                live.ViewportRendered += LiveDraw;
                if (split) history.ViewportRendered += HistoryDraw;
                await Task.Run(async () =>
                {
                    long origin = Stopwatch.GetTimestamp();
                    for (int i = 0; i < events; i++)
                    {
                        TerminalSnapshot? update = payload is null ? null : await wire.Receive(session, payload(i), token);
                        TimeSpan wait = TimeSpan.FromMilliseconds(i * interval) - Stopwatch.GetElapsedTime(origin);
                        if (wait > TimeSpan.Zero) await Task.Delay(wait, token);
                        long posted = Stopwatch.GetTimestamp();
                        await window.Dispatcher.InvokeAsync(() =>
                        {
                            changes.Add(Stopwatch.GetTimestamp());
                            if (update is not null)
                            {
                                snapshot = update;
                                live.UpdateSnapshotPosition(snapshot);
                                if (split) history.UpdateSnapshotPosition(snapshot);
                                view.SetSnapshot(snapshot);
                            }
                            if (scroll && i < 3)
                            {
                                // Stay outside all prior ten-page scopes for uncached jumps.
                                int row = cached ? nearby[i] : ErrorRow(snapshot, 1600 + (i + 1) * (13 * page + 20));
                                if (requestTime != 0) missedScrolls++;
                                requestTime = posted;
                                requested = snapshot.DisplayIdentity(row);
                                pane.ScrollToRow(row);
                            }
                            if (i == 2)
                            {
                                target = scroll ? requested : snapshot.DisplayIdentity(ErrorRow(snapshot, snapshot.Count - 1));
                                if (target.Id == 0) throw new InvalidDataException("Missing target identity.");
                            }
                            lastUpdate = i == events - 1;
                        }, DispatcherPriority.Input, token);
                        inputs.Add(await MeasureComparisonInputAsync(window.Dispatcher, session, token));
                    }
                }, token);
                await Task.WhenAll(drawn.Task, settled.Task).WaitAsync(TimeSpan.FromSeconds(4), token);
                await WaitForHighlightIdle(view, token);
                long changed = changes[2];
                long evaluation = cached ? 0 : work.Starts.First(entry => entry.Key == target).Start;
                if (!cached && (evaluation < changed || work.Prefetched.Contains(target)))
                    throw new InvalidOperationException("The uncached target was evaluated in advance.");
                if (split && delay == 100 && interval == 50 && evaluation >= changes[^1])
                    throw new InvalidOperationException($"History starved until {Ms(changed, evaluation)} ms.");
                if (firstDraw < evaluation || requestTime != 0 || wire.Inputs - inputsBefore != inputs.Count)
                    throw new InvalidOperationException($"Incomplete {mode} trial.");
                if (cached && (scrolls.Count != 3 || work.Starts.Any(item => nearby.Any(row => snapshot.DisplayIdentity(row) == item.Key))))
                    throw new InvalidOperationException("Expected three prefetched draws without reevaluating the target lines.");
                return new
                {
                    repeat, count, delay, mode = mode.ToString().ToLowerInvariant(), interval, events, page,
                    updatesMs = changes.Skip(1).Zip(changes, (end, start) => Ms(start, end)),
                    evaluationMs = cached ? (double?)null : Ms(changed, evaluation), drawMs = Ms(changed, firstDraw),
                    continuedMs = split ? Ms(changed, changes[^1]) : (double?)null,
                    evaluatedWhileLive = split ? evaluation < changes[^1] : (bool?)null,
                    drawnWhileLive = split ? firstDraw < changes[^1] : (bool?)null,
                    evaluations = work.Starts.Count, discarded = work.Discarded, cpuMs = work.CpuMs,
                    cycles = work.Cycles, matchMs = work.MatchMs, redraws,
                    drawingMs, timeouts = work.Timeouts, suspended = state.Suspended.Count, inputs, scrolls, missedScrolls,
                    prefetch = new { evaluations = work.Prefetched.Count, discarded = work.PrefetchDiscarded,
                        cpuMs = work.PrefetchCpuMs, cycles = work.PrefetchCycles, matchMs = work.PrefetchMatchMs }
                };
            }
            finally
            {
                live.DrawingStarted = history.DrawingStarted = null;
                live.ViewportRendered -= LiveDraw;
                history.ViewportRendered -= HistoryDraw;
                view.Detach();
            }

            bool Ready(TerminalSurface surface)
            {
                var (first, end) = surface.VisibleRows();
                return first < end && DrawsError(surface, ErrorRow(snapshot, end - 1));
            }

            void LiveDraw() => Painted(live);
            void HistoryDraw() => Painted(history);
            void Painted(TerminalSurface surface)
            {
                long at = Stopwatch.GetTimestamp();
                drawingMs += Ms(drawStart, at);
                redraws++;
                if (lastUpdate && surface == live && Ready(live) &&
                    (payload is null || live.VisibleRows().End == snapshot.Count)) settled.TrySetResult();
                if (surface != pane) return;
                if (requestTime != 0 && ShowsRequestedRow(pane, requested))
                {
                    if (cached && !DrawsError(surface, surface.VisibleRows().First))
                        drawn.TrySetException(new InvalidOperationException("The first scroll drawing lacked a prefetched highlight."));
                    scrolls.Add(Ms(requestTime, at));
                    requestTime = 0;
                }
                if (target.Id == 0 || firstDraw != 0) return;
                var (first, end) = surface.VisibleRows();
                for (int row = first; row < end; row++)
                    if (snapshot.DisplayIdentity(row) == target && DrawsError(surface, row))
                    {
                        firstDraw = at;
                        drawn.TrySetResult();
                        return;
                    }
            }
        }

        // Follow and split together replay exactly one complete cycle per candidate.
        // Each isolated burst overwrites one incomplete line. Finish it before resuming the cycle.
        private byte[] NextBatch(bool finishBurst)
        {
            int end = 4096 * ++batch / 48;
            string prefix = finishBurst ? "\r\n" : "";
            string payload = prefix + string.Join('\n', lines, line, end - line) + "\n";
            line = end;
            return Encoding.UTF8.GetBytes(payload);
        }

        internal void CheckCycle()
        {
            if (line != 4096) throw new InvalidDataException("Incomplete measured cycle.");
        }

        private static int ErrorRow(TerminalSnapshot snapshot, int from)
        {
            for (int i = from; i >= 0; i--)
                if (snapshot[i].StartsWith("ERROR code=", StringComparison.Ordinal)) return i;
            throw new InvalidDataException("No ERROR row in the reference cycle.");
        }
    }

    private static double Ms(long start, long end) => Stopwatch.GetElapsedTime(start, end).TotalMilliseconds;

    // Include deferred work and cancellation cleanup before reading or resetting worker data.
    private static async Task WaitForHighlightIdle(TerminalHighlightView view, CancellationToken token)
    {
        do
        {
            while (view.IsHighlighting) await Task.Delay(5, token);
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
        } while (view.IsHighlighting);
    }

    // One highlight view runs one slice at a time. Each timed pair brackets a synchronous
    // matcher call on the same worker, even when a later slice runs on another thread.
    private sealed class HighlightCost
    {
        internal List<((long Id, long Revision) Key, long Start)> Starts { get; } = [];
        internal List<(long Id, long Revision)> Prefetched { get; } = [];
        internal int Discarded, PrefetchDiscarded, Timeouts;
        internal double PrefetchCpuMs, PrefetchMatchMs;
        internal ulong PrefetchCycles;
        private bool prefetch, nextPrefetch;
        internal double CpuMs, MatchMs;
        internal ulong Cycles;
        private long start, cpu;
        private ulong cycles;

        internal TerminalHighlightView CreateView(Dispatcher dispatcher, TerminalHighlightState state, int delayMs) =>
            new(dispatcher, state, idleDelay: TimeSpan.FromMilliseconds(delayMs))
            {
                PrefetchStarted = Prefetch,
                RuleTimedOut = _ => Timeouts++,
                EvaluationStarted = Start,
                EvaluationFinished = Finish,
                EvaluationsDiscarded = Discard
            };

        internal void Reset()
        {
            Starts.Clear();
            Prefetched.Clear();
            Discarded = PrefetchDiscarded = Timeouts = 0;
            PrefetchCpuMs = PrefetchMatchMs = 0;
            PrefetchCycles = 0;
            CpuMs = MatchMs = 0;
            Cycles = 0;
        }

        private void Prefetch(TerminalSnapshot snapshot, int row)
        {
            nextPrefetch = true;
            Prefetched.Add(snapshot.DisplayIdentity(row));
        }

        private void Discard(int n)
        {
            Discarded += n;
            if (prefetch) PrefetchDiscarded += n;
        }

        private void Start(TerminalSnapshot snapshot, int row)
        {
            var key = snapshot.DisplayIdentity(row);
            prefetch = nextPrefetch;
            nextPrefetch = false;
            Starts.Add((key, Stopwatch.GetTimestamp()));
            (cpu, cycles) = Cost();
            start = Stopwatch.GetTimestamp();
        }

        private void Finish()
        {
            long end = Stopwatch.GetTimestamp();
            var (elapsedCpu, elapsedCycles) = Cost();
            CpuMs += TimeSpan.FromTicks(elapsedCpu - cpu).TotalMilliseconds;
            Cycles += elapsedCycles - cycles;
            MatchMs += Ms(start, end);
            if (prefetch)
            {
                PrefetchCpuMs += TimeSpan.FromTicks(elapsedCpu - cpu).TotalMilliseconds;
                PrefetchCycles += elapsedCycles - cycles;
                PrefetchMatchMs += Ms(start, end);
            }
        }

        private static (long, ulong) Cost()
        {
            nint thread = GetCurrentThread();
            if (!GetThreadTimes(thread, out _, out _, out long kernel, out long user) ||
                !QueryThreadCycleTime(thread, out ulong cycles))
                throw new System.ComponentModel.Win32Exception();
            return (user + kernel, cycles);
        }

        [DllImport("kernel32.dll")]
        private static extern nint GetCurrentThread();

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetThreadTimes(nint thread, out long created, out long exited, out long kernel, out long user);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool QueryThreadCycleTime(nint thread, out ulong cycles);
    }

    private static TerminalHighlightRule[] HighlightPatterns(int count)
    {
        string[] patterns = ["INFO", "WARN", "ERROR", "code=[0-9]+", "count=[0-9]+", "[0-9]{4}",
            "status", "progress", "接続状態", "X{16}"];
        return patterns.Concat(Enumerable.Range(1, 91).Where(n => n != 16).Select(n => $"X{{{n}}}"))
            .Take(count).Select((pattern, index) => new TerminalHighlightRule(Guid.NewGuid(), pattern, pattern,
                true, false, new(null, 0x204060u + (uint)index * 0x010101, null, null))).ToArray();
    }

    private static ContainerVisual? DrawnRowLayer(TerminalSurface surface) =>
        Enumerable.Range(0, VisualTreeHelper.GetChildrenCount(surface))
            .Select(index => VisualTreeHelper.GetChild(surface, index)).OfType<ContainerVisual>()
            .SingleOrDefault(layer => layer.Children.Count > 0 && layer.Children[0] is DrawingVisual);

    // Inspect the commands submitted to WPF for this row, including reused drawings.
    private static DrawingVisual? DrawnRow(TerminalSurface surface, int row)
    {
        var (first, end) = surface.VisibleRows();
        if (row < first || row >= end || !surface.IsCurrentSnapshotRendered) return null;
        var layer = DrawnRowLayer(surface);
        return layer?.Children.Count == end - first ? layer.Children[row - first] as DrawingVisual : null;
    }

    private static bool DrawsError(TerminalSurface surface, int row) =>
        DrawsBackground(surface, Color.FromRgb(0x22, 0x42, 0x62), row, 0, 5);

    private static bool DrawsBackground(TerminalSurface surface, Color color, int row, int column, int span)
    {
        if (DrawnRow(surface, row) is not { } body) return false;
        return Drawings<GeometryDrawing>(body.Drawing).Any(part =>
            part.Brush is SolidColorBrush brush && brush.Color == color &&
            CoversCells(surface, Rect.Offset(part.Geometry.Bounds, body.Offset), row, column, span));
    }

    private static bool CoversCells(TerminalSurface surface, Rect bounds, int row, int column, int span)
    {
        var snapshot = surface.Snapshot!;
        double width = (surface.DesiredSize.Width - 8) / snapshot.Columns;
        double height = surface.DesiredSize.Height / Math.Max(1, Math.Max(snapshot.Count, snapshot.CursorRow + 1));
        return Math.Abs(bounds.Left - (4 + column * width)) <= 0.1 && Math.Abs(bounds.Top - row * height) <= 0.1 &&
            Math.Abs(bounds.Width - span * width) <= 0.1 && Math.Abs(bounds.Height - height) <= 0.1;
    }
}
