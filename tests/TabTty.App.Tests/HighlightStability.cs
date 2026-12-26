using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    // Separate diagnostic. Inspecting every row at every draw would bias latency measurements.
    private static async Task CheckHighlightStability()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(45));
        var token = timeout.Token;
        foreach (var (count, foreground) in new[] { (10, false), (100, false), (10, true) })
        foreach (int retained in new[] { 5000, 120 })
        {
            var output = new TerminalOutput(120, retained, 40);
            var live = new TerminalSurface();
            var history = new TerminalSurface();
            var grid = new Grid();
            grid.RowDefinitions.Add(new());
            grid.RowDefinitions.Add(new());
            grid.Children.Add(live.Scroller);
            Grid.SetRow(history.Scroller, 1);
            grid.Children.Add(history.Scroller);
            var window = new Window { Width = 1250, Height = 720, Content = grid, ShowActivated = false, ShowInTaskbar = false };
            var state = new TerminalHighlightState();
            var view = new TerminalHighlightView(window.Dispatcher, state, idleDelay: TimeSpan.FromMilliseconds(100));
            int draws = 0, comparisons = 0, changed = 0, losses = 0, frames = 0, empty = 0;
            int pendingOnEdit = 0, gainsAfterEdit = 0;
            var stats = new Dictionary<TerminalSurface, (int Kept, int Lost, int Pending, int Gained)> { [live] = default, [history] = default };
            var last = new Dictionary<TerminalSurface, Dictionary<long, (string Text, bool Colored)>>();
            string fill = new('X', 96);
            try
            {
                window.Show();
                view.Attach(live);
                view.Attach(history);
                Show(string.Join("\r\n", Enumerable.Range(0, 120).Select(Line)));
                history.ScrollToRow(45);
                await Dispatcher.Yield(DispatcherPriority.ContextIdle);
                var rules = HighlightPatterns(count);
                if (foreground)
                {
                    // Replay the ArchitectureWorkload foreground palette without starting its sessions.
                    uint[] colors = [0x80CBC4, 0xFFD54F, 0xEF5350, 0xFFAB91, 0xFFCC80, 0xC5CAE9,
                        0x81D4FA, 0xAED581, 0xF48FB1, 0xB0BEC5];
                    rules = rules.Select((rule, i) => rule with { Style = new(colors[i], null, null, null) }).ToArray();
                }
                state.SetRules(new HighlightSet(Guid.NewGuid(), "Steady", true, rules));
                await WaitForHighlightIdle(view, token);
                Inspect(live);
                Inspect(history);
                live.ViewportRendered += Live;
                history.ViewportRendered += History;
                CompositionTarget.Rendering += OnFrame;
                for (int i = 0; i < 12; i++)
                {
                    Show("\r" + Line(120 + i));
                    await Task.Delay(i < 6 ? 50 : 175, token);
                }
                await WaitForHighlightIdle(view, token);
                pendingOnEdit = stats[live].Pending;
                gainsAfterEdit = stats[live].Gained;
                for (int i = 0; i < 12; i++)
                {
                    Show("\r\n" + Line(132 + i));
                    await Task.Delay(i < 6 ? 50 : 175, token);
                }
                await WaitForHighlightIdle(view, token);
                int first = history.VisibleRows().First;
                for (int i = 1; i <= 8; i++)
                {
                    history.ScrollToRow(first + i);
                    await Task.Delay(50, token);
                }
                await WaitForHighlightIdle(view, token);
                if (foreground)
                    Console.WriteLine($"INFO/status/X during index edits only, white {pendingOnEdit}, then colored {gainsAfterEdit}.");
                Console.WriteLine($"Rules {count}, retained {retained}, draws {draws}, stable row comparisons {comparisons}, " +
                    $"new or changed {changed}, color losses {losses}, rendering callbacks {frames}, empty pane samples {empty}.");
                Console.WriteLine($"Kept, lost, new or changed without color, then gained: top {stats[live]}, bottom {stats[history]}.");
                if (stats[history].Kept == 0 || stats[live].Kept == 0 || draws < 32 || losses != 0)
                    throw new InvalidOperationException("Incomplete observations or a continuously visible line lost its highlight.");
            }
            finally
            {
                CompositionTarget.Rendering -= OnFrame;
                live.ViewportRendered -= Live;
                history.ViewportRendered -= History;
                view.Detach();
                window.Close();
                output.ReleaseNativeState();
            }

            string Line(int i) => foreground
                ? FormattableString.Invariant($"INFO status index={i:D4} {fill}")
                : FormattableString.Invariant($"ERROR code={i:D4} {fill}");

            void Show(string body)
            {
                output.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(body));
                var snapshot = output.GetRows();
                live.UpdateSnapshotPosition(snapshot);
                history.UpdateSnapshotPosition(snapshot);
                view.SetSnapshot(snapshot);
            }

            void Live() => Inspect(live);
            void History() => Inspect(history);
            void Inspect(TerminalSurface pane)
            {
                var snapshot = pane.Snapshot!;
                var (first, end) = pane.VisibleRows();
                last.TryGetValue(pane, out var previous);
                var observed = stats[pane];
                var current = new Dictionary<long, (string, bool)>();
                for (int row = first; row < end; row++)
                {
                    long id = snapshot.DisplayIdentity(row).Id;
                    string text = snapshot[row];
                    bool colored = foreground ? HasInfoColors(pane, row) : DrawsError(pane, row);
                    current.Add(id, (text, colored));
                    if (previous == null && !colored)
                        throw new InvalidOperationException("Missing initial highlight.");
                    if (previous == null) continue;
                    if (!previous.TryGetValue(id, out var old) || old.Text != text)
                    {
                        changed++;
                        if (!colored) observed.Pending++;
                    }
                    else if (old.Colored)
                    {
                        comparisons++;
                        if (colored) observed.Kept++;
                        else { losses++; observed.Lost++; }
                    }
                    else if (colored) observed.Gained++;
                }
                stats[pane] = observed;
                last[pane] = current;
                draws++;
            }

            void OnFrame(object? sender, EventArgs args)
            {
                frames++;
                if (DrawnRowLayer(live) is null) empty++;
                if (DrawnRowLayer(history) is null) empty++;
            }
        }
    }

    private static bool HasInfoColors(TerminalSurface pane, int row)
    {
        var body = DrawnRow(pane, row)?.Drawing ?? throw new InvalidOperationException($"Missing drawing for row {row}.");
        int info = 0, status = 0, filler = 0, white = 0;
        foreach (var drawing in Drawings<GlyphRunDrawing>(body))
        {
            if (drawing.ForegroundBrush is not SolidColorBrush brush) continue;
            int n = drawing.GlyphRun.GlyphIndices.Count;
            if (brush.Color == Color.FromRgb(0x80, 0xCB, 0xC4)) info += n;
            if (brush.Color == Color.FromRgb(0x81, 0xD4, 0xFA)) status += n;
            if (brush.Color == Color.FromRgb(0xB0, 0xBE, 0xC5)) filler += n;
            if (brush.Color == Colors.White) white += n;
        }
        if (info == 4 && status == 6 && filler == 96) return true;
        if (info == 0 && status == 0 && filler == 0 && white >= 106) return false;
        throw new InvalidOperationException($"Unexpected INFO/status/X/white glyph counts {info}/{status}/{filler}/{white}.");
    }
}
