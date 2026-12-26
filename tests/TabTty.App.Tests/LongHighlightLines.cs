using System.Diagnostics;
using System.IO;
using System.Text;
using System.Text.Json;
using System.Windows;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    // Keep these rows separate from the candidate comparison. The single logical
    // line spans 547 physical rows. Only its last fragment changes between samples.
    private static async Task LongHighlightLines(string report)
    {
        using var results = new StreamWriter(Path.ChangeExtension(report, "long.jsonl")) { AutoFlush = true };
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        foreach (char fill in new[] { 'A', 'X' })
        foreach (int count in new[] { 10, 100 })
        {
            var terminal = new TerminalOutput(120, 5000, 40);
            var surface = new TerminalSurface();
            var window = new Window { Content = surface.Scroller, Width = 1250, Height = 420, ShowActivated = false, ShowInTaskbar = false };
            var state = new TerminalHighlightState();
            var cost = new HighlightCost();
            const int delay = 100;
            var view = cost.CreateView(window.Dispatcher, state, delay);
            try
            {
                window.Show();
                await Dispatcher.Yield(DispatcherPriority.ContextIdle);
                view.Attach(surface);
                state.SetRules(new HighlightSet(Guid.NewGuid(), "Long line", true, HighlightPatterns(count)));
                string prefix = new(fill, 65520);
                terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(prefix));
                for (int sample = 0; sample <= 10; sample++)
                {
                    string tail = "ERROR abcdefgh" + (char)('a' + sample);
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(sample == 0 ? tail : "\r" + tail));
                    var snapshot = terminal.GetRows();
                    if (snapshot.Count != 547 || string.Concat(snapshot) != prefix + tail ||
                        !Enumerable.Range(0, 546).All(snapshot.IsSoftWrapped))
                        throw new InvalidDataException("Expected one 65,535-unit logical line.");
                    // Verify the expected match count or limit independently of WPF.
                    // This check is outside the worker timing and evaluation count.
                    var match = await Task.Run(() => state.Matcher!.Match(prefix + tail, new HashSet<Guid>(), timeout.Token));
                    bool limited = count == 100 && fill == 'X';
                    int expected = limited ? 0 : fill == 'X' ? 4096 : 1;
                    if (match.LimitReached != limited || match.Spans.Length != expected || match.TimedOut.Length != 0)
                        throw new InvalidDataException("Unexpected long-line matching result.");

                    var text = Completion();
                    var colored = Completion();
                    cost.Reset();
                    surface.ViewportRendered += Painted;
                    long changed = Stopwatch.GetTimestamp();
                    surface.UpdateSnapshotPosition(snapshot);
                    view.SetSnapshot(snapshot);
                    long first = await text.Task.WaitAsync(timeout.Token);
                    long? highlight = limited ? null : await colored.Task.WaitAsync(timeout.Token);
                    await WaitForHighlightIdle(view, timeout.Token);
                    surface.ViewportRendered -= Painted;
                    var evaluation = cost.Starts.Single();
                    if (evaluation.Key != snapshot.DisplayIdentity(0) || cost.Discarded != (limited ? 1 : 0) ||
                        cost.Prefetched.Count != 0 || cost.Timeouts != 0 ||
                        limited && (colored.Task.IsCompleted || view.CaptureAiRow(40) != null))
                        throw new InvalidDataException("Incorrect evaluation or partial overlay on a long line.");
                    results.WriteLine(JsonSerializer.Serialize(new
                    {
                        sample, fill, count, units = 65535, delay, evaluations = cost.Starts.Count, discarded = cost.Discarded,
                        limited = match.LimitReached, spans = match.Spans.Length, timeouts = cost.Timeouts,
                        evaluationMs = Ms(changed, evaluation.Start), matchMs = cost.MatchMs, cpuMs = cost.CpuMs,
                        cycles = cost.Cycles, textMs = Ms(changed, first),
                        drawMs = highlight is long draw ? Ms(changed, draw) : (double?)null
                    }));

                    void Painted()
                    {
                        long at = Stopwatch.GetTimestamp();
                        if (!surface.IsCurrentSnapshotRendered || surface.VisibleRows().End != snapshot.Count) return;
                        text.TrySetResult(at);
                        if (DrawsError(surface, snapshot.Count - 1)) colored.TrySetResult(at);
                    }
                }
            }
            finally { view.Detach(); window.Close(); terminal.ReleaseNativeState(); }
        }

        static TaskCompletionSource<long> Completion() => new(TaskCreationOptions.RunContinuationsAsynchronously);
    }
}
