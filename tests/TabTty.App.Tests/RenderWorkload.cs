#if RENDER_DIAGNOSTICS
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using System.Windows;
using System.Windows.Automation.Peers;
using System.Windows.Automation.Provider;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task<NetworkStream> ReadTelnetNegotiationAsync(TcpClient peer, CancellationToken token)
    {
        var stream = peer.GetStream();
        await stream.ReadExactlyAsync(new byte[15], token);
        return stream;
    }

    private static async Task<TerminalSnapshot> WaitForDrawingAsync(TerminalTab tab, TerminalSurface pane,
        CancellationToken token, Func<TerminalSnapshot, bool> matches, bool requireIdle = true)
    {
        while (true)
        {
            if ((!requireIdle || !tab.HasPendingFrame) && pane.IsCurrentSnapshotRendered &&
                pane.Snapshot is { } view && matches(view)) return view;
            await Task.Delay(10, token);
        }
    }

    [JsonConverter(typeof(JsonStringEnumConverter<BrowseAction>))]
    private enum BrowseAction { Row, Page, Select, Copy, Search, End }
    private readonly record struct ScrollEvidence(BrowseStep Step, long RequestedBytes, long RenderedBytes,
        bool Pending, bool Replaced);
    private readonly record struct BrowseStep(BrowseAction Action, int? SeedRow = null)
    {
        public bool Scrolls => Action is not (BrowseAction.Select or BrowseAction.Copy);
    }

    private readonly record struct ScrollRequest(TerminalSnapshot Previous, bool Pending, long Received)
    {
        internal bool Fresh(TerminalSurface pane, long captured) =>
            pane.IsCurrentSnapshotRendered && pane.Snapshot is { } current &&
            (!Pending || !ReferenceEquals(current, Previous)) && captured >= Received;

        internal bool AtEnd(TerminalSurface pane) =>
            pane.VisibleRows().End == Previous.Count && pane.Snapshot!.Count == Previous.Count;
    }

    private static void CheckScrollDuringEviction(double scale)
    {
        var output = new TerminalOutput(columns: 120, screenRows: 40, retainedRowLimit: 5000);
        try
        {
            output.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(
                string.Join("\r\n", Enumerable.Range(0, 5000))));
            var before = output.GetRows();
            output.Receive(TerminalReceiveSource.Data, "\r\n5000"u8);
            var first = output.GetRows();
            output.Receive(TerminalReceiveSource.Data, "\r\n5001"u8);
            var second = output.GetRows();

            foreach (bool top in new[] { false, true })
            {
                var pane = new RowViewport(before, true, true, width: 60, initialScale: scale);
                pane.ScrollTo(4960);
                var surface = pane.Surface;
                var provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface);
                var range = provider.DocumentRange.FindText(top ? "4960" : "4999", false, false)
                    ?? throw new InvalidOperationException("Missing visible automation range.");
                range.ScrollIntoView(top);
                surface.Scroller.UpdateLayout();
                pane.Follow(first);
                pane.Follow(second);
                surface.SetPresentationEnabled(false);
            }

            foreach (int row in new[] { 4398, 4359, 4400, 4439 })
            {
                CheckHistory(row, surface => surface.ScrollToRow(row));
                CheckHistory(row, surface => surface.Scroller.ScrollToVerticalOffset(row * (surface.ExtentHeight / 5000)));
            }
            CheckHistory(4398, surface => surface.Scroller.LineUp());
            CheckHistory(4359, surface => surface.Scroller.PageUp());
            CheckHistory(4439, surface => surface.Scroller.PageDown());
            CheckHistory(4359, surface =>
            {
                surface.ScrollToRow(4398);
                surface.Scroller.ScrollToVerticalOffset(4359 * (surface.ExtentHeight / 5000));
            });
            // A native page move can also arrive between two unpainted snapshots.
            var history = new RowViewport(before, true, true, width: 60, initialScale: scale);
            history.ScrollTo(4399);
            history.Surface.UpdateSnapshotPosition(first);
            history.Surface.Scroller.PageUp();
            history.Surface.UpdateSnapshotPosition(second);
            history.Surface.Scroller.UpdateLayout();
            if (!ShowsRequestedRow(history.Surface, before.DisplayIdentity(4359)))
                throw new InvalidOperationException($"Page move between captures lost at {history.Surface.PaintedRows}.");
            // A split copies the source position before the new pane's first measure.
            var added = new TerminalSurface();
            added.ConfigureFont("Consolas", 11);
            // Before the viewer creates its template the content is a separate visual root.
            VisualTreeHelper.SetRootDpi(added, new DpiScale(scale, scale));
            SetTerminalTestDpi(added.Scroller, added, scale);
            added.SetSnapshot(second);
            added.ScrollToRow(history.Surface.HistoryAnchor ?? throw new InvalidOperationException("Expected history."));
            output.Receive(TerminalReceiveSource.Data, "\r\n5002"u8);
            added.UpdateSnapshotPosition(output.GetRows());
            var size = history.Surface.Scroller.RenderSize;
            added.Scroller.Measure(size);
            added.Scroller.Arrange(new Rect(size));
            added.Scroller.UpdateLayout();
            if (!ShowsRequestedRow(added, before.DisplayIdentity(4359)))
                throw new InvalidOperationException($"New split lost its initial row at {added.PaintedRows}.");
            added.SetPresentationEnabled(false);
            history.Surface.SetPresentationEnabled(false);

            void CheckHistory(int expected, Action<TerminalSurface> navigate)
            {
                var pane = new RowViewport(before, true, true, width: 60, initialScale: scale);
                pane.ScrollTo(4399);
                var surface = pane.Surface;
                navigate(surface);
                foreach (var next in new[] { first, second })
                {
                    surface.UpdateSnapshotPosition(next);
                    surface.Scroller.UpdateLayout();
                    if (!ShowsRequestedRow(surface, before.DisplayIdentity(expected)))
                        throw new InvalidOperationException($"At {scale:P0} expected {expected} after eviction, " +
                            $"saw {next[surface.VisibleRows().First]} at {surface.PaintedRows}.");
                }
                surface.SetPresentationEnabled(false);
            }
        }
        finally { output.ReleaseNativeState(); }
    }

    private static void CheckTailAfterEviction()
    {
        foreach (double scale in new[] { 1d, 1.25d }) CheckScrollDuringEviction(scale);
        var output = new TerminalOutput(columns: 120, screenRows: 40, retainedRowLimit: 5000);
        try
        {
            output.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(
                string.Join("\r\n", Enumerable.Range(0, 5000))));
            var before = output.GetRows();
            var pane = new RowViewport(before, true, true, width: 60);
            pane.ScrollTo(4960);
            var request = new ScrollRequest(before, true, 30000);
            bool Complete(long bytes) => request.Fresh(pane.Surface, bytes) && request.AtEnd(pane.Surface);
            if (Complete(29990))
                throw new InvalidOperationException("Old 5000-row viewport satisfied a pending tail request.");
            if (Complete(30000))
                throw new InvalidOperationException("A pending refresh accepted the request-time snapshot.");
            output.Receive(TerminalReceiveSource.Data, "\r\n5000"u8);
            var current = output.GetRows();
            pane.Follow(current);
            if (!RenderInterval.ShowsTail(pane.Surface, current))
                throw new InvalidOperationException("The current last row failed the tail check.");
            pane.Follow(before);
            if (RenderInterval.ShowsTail(pane.Surface, current))
                throw new InvalidOperationException("An old last row at the same end index passed the tail check.");
            pane.Follow(current);
            if (Complete(29999) || !Complete(30000))
                throw new InvalidOperationException("Tail request ignored the capture boundary.");
            var match = new TerminalMatch(4970, 0, 4970, 4);
            pane.Surface.SetSearch(match, [match], scroll: false);
            pane.ScrollTo(4960);
            if (VisibleSearch(pane.Surface)?.Row != match.StartRow)
                throw new InvalidOperationException("A visible match below the first row was missed.");
            pane.Surface.Scroller.ScrollToRightEnd();
            pane.Surface.Scroller.UpdateLayout();
            if (pane.Surface.VisibleColumns().First < 4 || VisibleSearch(pane.Surface) is not null)
                throw new InvalidOperationException("A match left of the visible columns passed the search check.");
            pane.Surface.Scroller.ScrollToLeftEnd();
            pane.ScrollTo(4900);
            if (pane.Surface.PaintedMatch != match || VisibleSearch(pane.Surface) is not null)
                throw new InvalidOperationException("A retained but off-screen match passed the visibility check.");
            // Two updates can arrive before ScrollViewer applies the first remapped offset.
            var target = new TerminalMatch(4930, 0, 4930, 4);
            pane.Surface.SetSearch(target, [target], scroll: false);
            pane.ScrollTo(4930);
            var anchor = current.DisplayIdentity(4930);
            foreach (var suffix in new[] { "\r\n5001", "\r\n5002" })
            {
                output.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(suffix));
                var next = output.GetRows();
                pane.Surface.UpdateSnapshotPosition(next);
                var remapped = next.MapMatchFrom(current, target)!.Value;
                pane.Surface.SetSearch(remapped, [remapped], scroll: false);
            }
            pane.Surface.Scroller.UpdateLayout();
            if (!ShowsRequestedRow(pane.Surface, anchor) || VisibleSearch(pane.Surface)?.Row != 4928)
                throw new InvalidOperationException($"Consecutive captures lost the search anchor at 4928: {pane.Surface.PaintedRows}.");
            var earlier = new TerminalMatch(4850, 0, 4850, 4);
            pane.Surface.SetSearch(earlier, [earlier], scroll: true);
            ReceiveBeforeLayout("\r\n5003", earlier);
            if (VisibleSearch(pane.Surface)?.Row != 4849)
                throw new InvalidOperationException($"A new snapshot overrode the requested search move: {pane.Surface.PaintedRows}.");
            pane.Surface.ScrollTextRange(earlier, top: true);
            ReceiveBeforeLayout("\r\n5004", earlier);
            if (pane.Surface.PaintedRows.First != 4849)
                throw new InvalidOperationException("A new snapshot overrode UI Automation scrolling.");
            pane.Surface.ScrollToEnd();
            ReceiveBeforeLayout("\r\n5005", earlier);
            if (pane.Surface.PaintedRows.End != 5000)
                throw new InvalidOperationException("A new snapshot overrode End.");
            pane.Surface.SetPresentationEnabled(false);
            if (pane.Surface.IsCurrentSnapshotRendered)
                throw new InvalidOperationException("Cleared drawing layers still reported a completed viewport.");

            void ReceiveBeforeLayout(string text, TerminalMatch previous)
            {
                output.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(text));
                var next = output.GetRows();
                var remapped = next.MapMatchFrom(pane.Surface.Snapshot!, previous)!.Value;
                pane.Surface.UpdateSnapshotPosition(next);
                pane.Surface.SetSearch(remapped, [remapped], scroll: false);
                pane.Surface.Scroller.UpdateLayout();
            }
        }
        finally { output.ReleaseNativeState(); }
    }

    private readonly record struct SearchViewport(int Row, int First, int End,
        int MatchStart, int MatchEnd, int FirstColumn, int EndColumn);

    private static SearchViewport? VisibleSearch(TerminalSurface pane)
    {
        var (first, end) = pane.PaintedRows;
        if (!pane.IsCurrentSnapshotRendered || pane.Snapshot is not { } view ||
            pane.PaintedRows != pane.VisibleRows() || pane.PaintedColumns != pane.VisibleColumns() ||
            pane.PaintedMatch is not { } match || match.StartRow != match.EndRow ||
            match.StartRow < first || match.EndRow >= end) return null;
        var (left, right) = pane.PaintedColumns;
        var (start, finish) = view.ColumnRange(match.StartRow, match.StartOffset, match.EndOffset);
        return left <= start && start < finish && finish <= right
            ? new(match.StartRow, first, end, start, finish, left, right) : null;
    }

    private static bool ShowsRequestedRow(TerminalSurface pane, (long Id, long Revision) requested) =>
        pane.IsCurrentSnapshotRendered && pane.Snapshot is { } view &&
        pane.PaintedRows == pane.VisibleRows() && pane.PaintedRows is var (first, end) &&
        first < end && view.DisplayIdentity(first) == requested;

    private static async Task RenderWorkload(string directory, string config, string traceFile, string outputFile)
    {
        using var definitions = typeof(Program).Assembly.GetManifestResourceStream("render-paths.json")!;
        using var paths = JsonDocument.Parse(definitions);
        var selected = paths.RootElement.GetProperty(config);
        bool batch = selected.GetProperty("batch").GetBoolean(), reuse = selected.GetProperty("reuse").GetBoolean();
        TerminalSurface.Defaults = (batch, reuse);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(90));
        var token = deadline.Token;
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(directory, "render.ttty");
        await ConnectionProfile.CreateTelnet("Rendering", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
            recordRaw: true, recordText: true, recordTerminal: true).SaveNewAsync(path, token);
        var rules = new HighlightSet(Guid.NewGuid(), "Rendering", true,
            [new TerminalHighlightRule(Guid.NewGuid(), "Error", "ERROR", true, false, new(0xFFAA33, null, null, null))]);
        var tab = new TerminalTab(path, null, (120, 40), rules);
        var window = new Window { Content = tab, Width = 1030, Height = 780, ShowInTaskbar = false,
            ShowActivated = false, WindowStyle = WindowStyle.None };
        var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        tab.Connected += _ => ready.TrySetResult();
        var trace = File.ReadAllBytes(traceFile);
        var seed = Encoding.ASCII.GetBytes("\u001b[?25l" + string.Join("\r\n",
            Enumerable.Range(0, 5000).Select(i => i >= 4960 ? new string('M', 120) : $"seed-{i:D4} " + new string('M', 110))));
        var checkpoints = new List<object>();
        byte[] Payload(int size)
        {
            byte[] result = new byte[size];
            for (int i = 0; i < size; i++) result[i] = trace[i % trace.Length];
            int last = Array.LastIndexOf(result, (byte)'\n');
            return [.. "\r\n"u8, .. result.AsSpan(0, last + 1), .. "\r\n\u001b[0mEND\rDONE"u8];
        }
        byte[] payload = Payload(2 * 1024 * 1024), browsePayload = Payload(288 * 1024);
        try
        {
            window.Show();
            window.UpdateLayout();
            var tail = FindControls<TerminalSurface>(tab).Single();
            tab.Start();
            using var peer = await listener.AcceptTcpClientAsync(token);
            await ready.Task.WaitAsync(token);
            var session = tab.InputSession!;
            var stream = await ReadTelnetNegotiationAsync(peer, token);
            await stream.WriteAsync(seed, token);
            async Task Settle(long bytes, bool marker = false)
            {
                var view = await WaitForDrawingAsync(tab, tail, token, snapshot =>
                    session.ReceivedPayloadBytes >= bytes && snapshot.Count == 5000 && (!marker || snapshot[^1] == "DONE"));
                if (session.ReceivedPayloadBytes != bytes || session.SessionBackend != "rust" ||
                    view is not { Columns: 120, ScreenRows: 40 })
                    throw new InvalidOperationException("The Rust session did not retain the supplied workload.");
            }
            await Settle(seed.Length);
            double height = tail.ExtentHeight / 5000;
            window.Height += 40 * height - tail.ViewportHeight;
            window.UpdateLayout();
            await Task.Delay(800, token);
            if (tail.VisibleRows() != (4960, 5000) || tail.Snapshot![4960] != new string('M', 120))
                throw new InvalidOperationException($"Warmup viewport {tail.VisibleRows()}, row height {height}.");
            int fullRuns = Runs(SurfaceDrawing(tail)).Count();
            var follow = new RenderInterval(2000, session, tab, [tail]);
            await follow.Measure(stream, payload, 8192, () => Task.CompletedTask,
                () => Settle(seed.Length + payload.Length, true), token);
            if (follow.active.Draw.Count == 0 || follow.active.Snapshot.Count == 0 || follow.active.TextRuns == 0 ||
                batch != (follow.active.GroupedCells > 0))
                throw new InvalidOperationException("No evidence of the requested drawing path.");
            await Task.Delay(1000, token);
            checkpoints.Add(Checkpoint("follow", tail, tail));
            await stream.WriteAsync("\r\n"u8.ToArray(), token);
            await stream.WriteAsync(seed, token);
            long warmBytes = seed.Length * 2 + payload.Length + 2;
            await Settle(warmBytes);
            var menu = new MenuItem();
            tab.FillPaneCommands(menu);
            menu.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("SplitPanesSide")))
                .RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent));
            window.UpdateLayout();
            var history = FindControls<TerminalSurface>(tab).Single(p => p != tail);
            history.ScrollToRow(4400);
            await Task.Delay(800, token);
            var warm = history.Snapshot!;
            if (!ShowsRequestedRow(history, warm.DisplayIdentity(4400)) || !warm[4400].StartsWith("seed-4400"))
                throw new InvalidOperationException($"Wrong history viewport {history.VisibleRows()}.");
            int hits = history.ReusedRows, builds = history.RebuiltRows;
            var edge = new TaskCompletionSource<(int Hits, int Builds)>(TaskCreationOptions.RunContinuationsAsynchronously);
            void EdgePainted()
            {
                if (!ShowsRequestedRow(history, warm.DisplayIdentity(4399))) return;
                edge.TrySetResult((history.ReusedRows - hits, history.RebuiltRows - builds));
            }
            history.ViewportRendered += EdgePainted;
            history.ScrollToRow(4399);
            var overlap = await edge.Task.WaitAsync(token);
            history.ViewportRendered -= EdgePainted;
            int count = history.VisibleRows().End - history.VisibleRows().First;
            if (overlap != (reuse ? (count - 1, 1) : (0, count)))
                throw new InvalidOperationException($"Warm scroll got {overlap} for {count} visible rows.");
            await Task.Delay(500, token);
            checkpoints.Add(Checkpoint("warm", history, tail));
            var browse = new RenderInterval(3000, session, tab, [tail, history]);
            string copied = "";
            history.CopyTarget = text => copied = text;
            const int startMs = 150, spacingMs = 150, searchHoldMs = 500, selectionRow = 4319, searchRow = 4239;
            BrowseStep[] schedule = [
                new(BrowseAction.Row, 4398), new(BrowseAction.Row, 4397), new(BrowseAction.Row, 4396),
                new(BrowseAction.Row, 4395), new(BrowseAction.Row, 4396), new(BrowseAction.Row, 4397),
                new(BrowseAction.Row, 4398), new(BrowseAction.Row, 4399), new(BrowseAction.Page, 4359),
                new(BrowseAction.Page, selectionRow), new(BrowseAction.Select, selectionRow),
                new(BrowseAction.Copy, selectionRow), new(BrowseAction.Search, searchRow), new(BrowseAction.End)
            ];
            var visits = new List<BrowseStep>();
            var scrollEvidence = new List<ScrollEvidence>();
            long requiredTailBytes = warmBytes;
            string query = $"seed-{searchRow:D4}";
            TerminalSnapshot? atSearch = null;
            SearchViewport? searchAtCompletion = null, searchBeforeEnd = null;
            bool searchSurvived = false, searchLost = false;
            bool MatchRetained()
            {
                var view = history.Snapshot!;
                int row = view.MapViewportRowFrom(warm, searchRow);
                return view.DisplayIdentity(row) == warm.DisplayIdentity(searchRow) &&
                    history.PaintedMatch == new TerminalMatch(row, 0, row, query.Length) && tail.PaintedMatch is null;
            }
            void VerifySearch()
            {
                if (atSearch is null || ReferenceEquals(history.Snapshot, atSearch)) return;
                // ScrollViewer may still be applying the remapped offset.
                searchLost |= !MatchRetained();
                searchSurvived |= ShowsRequestedRow(history, warm.DisplayIdentity(searchRow)) && VisibleSearch(history) is not null;
            }
            history.ViewportRendered += VerifySearch;
            var watch = browse.Clock;
            Task Schedule() => Task.WhenAll(schedule.Select((step, index) => Task.Run(async () =>
            {
                double due = startMs + spacingMs * index;
                if (step.Action == BrowseAction.End) due += searchHoldMs - spacingMs;
                await WaitUntilAsync(watch, due, token);
                await window.Dispatcher.InvokeAsync(() =>
                {
                    var view = history.Snapshot!;
                    int row = 0;
                    if (step.SeedRow is int anchor)
                    {
                        row = view.MapViewportRowFrom(warm, anchor);
                        if (view.DisplayIdentity(row) != warm.DisplayIdentity(anchor))
                            throw new InvalidOperationException($"Lost history row {anchor}.");
                    }
                    void Scroll(Action start, Func<bool>? reached = null, Action? completed = null)
                    {
                        var request = new ScrollRequest(view, tab.HasPendingFrame, session.ReceivedPayloadBytes);
                        requiredTailBytes = request.Received;
                        void Painted()
                        {
                            long captured = tab.CapturedThrough(history.Snapshot);
                            if (!request.Fresh(history, captured) || !(reached?.Invoke() ?? request.AtEnd(history))) return;
                            history.ViewportRendered -= Painted;
                            browse.Current.Scroll.Add(watch.Elapsed.TotalMilliseconds - due);
                            scrollEvidence.Add(new(step, request.Received, captured, request.Pending,
                                !ReferenceEquals(view, history.Snapshot)));
                            visits.Add(step);
                            completed?.Invoke();
                        }
                        history.ViewportRendered += Painted;
                        start();
                    }

                    bool AtTarget() => ShowsRequestedRow(history, warm.DisplayIdentity(step.SeedRow!.Value));
                    switch (step.Action)
                    {
                        case BrowseAction.Select:
                        case BrowseAction.Copy:
                            if (visits.LastOrDefault().SeedRow != step.SeedRow || !AtTarget())
                                throw new InvalidOperationException($"{step} got viewport {history.VisibleRows()}.");
                            if (step.Action == BrowseAction.Select) history.AutomationSelect(new(row, 0, row + 1, 9));
                            else history.Copy();
                            break;
                        case BrowseAction.Row:
                        case BrowseAction.Page:
                            Scroll(() => history.ScrollToRow(row), AtTarget);
                            break;
                        case BrowseAction.Search:
                            Scroll(() =>
                            {
                                history.Focus();
                                tab.ShowSearch();
                                FindControls<TextBox>(tab).Single(field => field.MaxLength == 1024).Text = query;
                                FindControls<Button>(tab).Single(button => Equals(button.Content, App.Text("NextMatch")))
                                    .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                            }, () => AtTarget() && MatchRetained() && VisibleSearch(history) is not null, () =>
                            {
                                atSearch = history.Snapshot;
                                searchAtCompletion = VisibleSearch(history);
                            });
                            break;
                        case BrowseAction.End:
                            // The tail must have caught up through the search request before leaving history.
                            browse.CheckTailBeforeEnd(requiredTailBytes);
                            history.ViewportRendered -= VerifySearch;
                            searchBeforeEnd = VisibleSearch(history);
                            if (!searchSurvived || !MatchRetained() || searchBeforeEnd is null)
                                throw new InvalidOperationException($"Search was not visible before End. Updated={searchSurvived}, " +
                                    $"current={history.IsCurrentSnapshotRendered}, retained={MatchRetained()}, " +
                                    $"match={history.PaintedMatch}, painted={history.PaintedRows}, visible={history.VisibleRows()}.");
                            Scroll(history.ScrollToEnd);
                            break;
                    }
                    if (tail.VisibleRows().End != 5000 || tail.Selection != null)
                        throw new InvalidOperationException("Browsing affected the tail.");
                    browse.Current.Accept.Add(watch.Elapsed.TotalMilliseconds - due);
                }, DispatcherPriority.Input, token);
            }, token)));
            await browse.Measure(stream, browsePayload, 1024, Schedule,
                () => Settle(warmBytes + browsePayload.Length, true), token);
            Equal(copied, warm[selectionRow] + "\r\n" + warm[selectionRow + 1][..9]);
            var stale = scrollEvidence.Where(e => e.RenderedBytes < e.RequestedBytes || e.Pending && !e.Replaced);
            if (stale.Any()) throw new InvalidOperationException("Stale scrolls: " + string.Join(", ", stale.Select(e => e.Step.Action)));
            if (searchLost) throw new InvalidOperationException("The current match changed on fresh output.");
            if (!visits.SequenceEqual(schedule.Where(step => step.Scrolls)) ||
                browse.active.Scroll.Count != visits.Count || browse.active.Accept.Count != schedule.Length ||
                history.VisibleRows().End != 5000 || tail.VisibleRows().End != 5000 ||
                ApplicationResources.LayoutCache.Peak is <= 0 or > 134217728)
                throw new InvalidOperationException($"Incomplete browsing ({visits.Count} visits, {browse.active.Scroll.Count} " +
                    $"scrolls, {browse.active.Accept.Count} actions, layout {ApplicationResources.LayoutCache.Peak}).");
            await Task.Delay(1000, token);
            checkpoints.Add(Checkpoint("browse", tail, tail));
            checkpoints.Add(Checkpoint("browse", history, tail));
            var settings = new
            {
                tail.AutomationFontFamily, tail.AutomationFontPoints, rowHeight = height,
                dpi = VisualTreeHelper.GetDpi(window).PixelsPerDip,
                window.Width, window.Height, tail.ViewportHeight, tail.Scroller.ViewportWidth,
                tier = RenderCapability.Tier >> 16,
                mode = ((HwndSource)PresentationSource.FromVisual(window)).CompositionTarget.RenderMode.ToString(),
                runtime = Environment.Version.ToString(), os = Environment.OSVersion.ToString(),
                processors = Environment.ProcessorCount, traceDigest = Digest(trace), session.SessionBackend,
                schedule, startMs, spacingMs, searchHoldMs
            };
            var final = Stopwatch.StartNew();
            peer.Client.Shutdown(SocketShutdown.Send);
            await tab.Completion.WaitAsync(token);
            final.Stop();
            string Log(string pattern) => Digest(File.ReadAllBytes(Directory.EnumerateFiles(directory, pattern,
                SearchOption.AllDirectories).Single()));
            using var process = Process.GetCurrentProcess();
            var evidence = new
            {
                config, settings, fullRuns, follow, browse, warmHits = overlap.Hits, warmBuilds = overlap.Builds,
                copied, visits, scrollEvidence, checkpoints, eofMs = final.Elapsed.TotalMilliseconds,
                searchSurvived, searchLost, searchAtCompletion, searchBeforeEnd,
                peakLayout = ApplicationResources.LayoutCache.Peak, process.PeakWorkingSet64,
                payload = Digest([.. seed, .. payload, .. "\r\n"u8, .. seed, .. browsePayload]),
                raw = Log("*.raw.tttylog"), text = Log("*.log"), terminal = Log("*.term.tttylog")
            };
            File.WriteAllText(outputFile, JsonSerializer.Serialize(evidence));
            if (evidence.payload != evidence.raw) throw new InvalidOperationException("Raw recording differs from supplied bytes.");
        }
        finally
        {
            tab.Disconnect();
            window.Close();
            await tab.ReleaseRemovedOutputAsync();
        }
    }

}
#endif
