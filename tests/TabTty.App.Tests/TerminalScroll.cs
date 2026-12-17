using System.Reflection;
using System.Text;
using System.Windows;
using System.Windows.Automation.Peers;
using System.Windows.Automation.Provider;
using System.Windows.Media;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static bool ShowsRequestedRow(TerminalSurface pane, (long Id, long Revision) requested) =>
        pane.IsCurrentSnapshotRendered && pane.Snapshot is { } view && pane.VisibleRows() is var (first, end) &&
        first < end && view.DisplayIdentity(first) == requested;

    // A changed scroll offset can be visible to the caller before WPF draws the new rows.
    private sealed class ScrollDrawing : IDisposable
    {
        private static readonly FieldInfo Search = typeof(TerminalSurface).GetField("search",
            BindingFlags.NonPublic | BindingFlags.Instance)!;
        private readonly TerminalSurface pane;
        private TerminalSnapshot? snapshot;
        private (int First, int End) columns;
        public (int First, int End) Rows { get; private set; }
        public TerminalMatch? Match { get; private set; }

        public ScrollDrawing(TerminalSurface pane)
        {
            this.pane = pane;
            pane.ViewportRendered += Capture;
        }

        private void Capture()
        {
            snapshot = pane.Snapshot;
            Rows = pane.VisibleRows();
            columns = pane.VisibleColumns();
            Match = (TerminalMatch?)Search.GetValue(pane);
        }

        public void RequireCurrent(TerminalSnapshot view)
        {
            if (!pane.IsCurrentSnapshotRendered || !ReferenceEquals(view, snapshot) ||
                !ReferenceEquals(view, pane.Snapshot) || Rows != pane.VisibleRows() || columns != pane.VisibleColumns())
                throw new InvalidOperationException($"Expected a current drawing at {pane.VisibleRows()}, saw {Rows}.");
        }

        public void RequireFirst(TerminalSnapshot view, (long Id, long Revision) expected)
        {
            RequireCurrent(view);
            if (!ShowsRequestedRow(pane, expected))
                throw new InvalidOperationException($"Expected row {expected}, saw '{view[Rows.First]}' at {Rows}.");
        }

        public int? VisibleSearchRow()
        {
            if (Match is not { } match || match.StartRow != match.EndRow ||
                match.StartRow < Rows.First || match.EndRow >= Rows.End) return null;
            var (start, end) = snapshot!.ColumnRange(match.StartRow, match.StartOffset, match.EndOffset);
            return columns.First <= start && start < end && end <= columns.End ? match.StartRow : null;
        }

        public void Dispose() => pane.ViewportRendered -= Capture;
    }

    private static void CheckTailAfterEviction()
    {
        foreach (double scale in new[] { 1d, 1.25d }) CheckScrollDuringEviction(scale);
    }

    private static void CheckScrollDuringEviction(double scale)
    {
        var output = new TerminalOutput(columns: 120, screenRows: 40, retainedRowLimit: 5000);
        try
        {
            output.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(
                string.Join("\r\n", Enumerable.Range(0, 5000))));
            var before = output.GetRows();
            var first = Append(5000);
            var second = Append(5001);
            var third = Append(5002);

            RowViewport OpenPane(TerminalSnapshot view) => new(view, width: 60, initialScale: scale);
            TerminalSnapshot Append(int row)
            {
                output.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes($"\r\n{row}"));
                return output.GetRows();
            }

            foreach (bool top in new[] { false, true })
            {
                var pane = OpenPane(before);
                pane.ScrollTo(4960);
                var surface = pane.Surface;
                using var paint = new ScrollDrawing(surface);
                var provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(surface);
                var range = provider.DocumentRange.FindText(top ? "4960" : "4999", false, false)
                    ?? throw new InvalidOperationException("Missing visible automation range.");
                range.ScrollIntoView(top);
                surface.Scroller.UpdateLayout();
                foreach (var next in new[] { first, second })
                {
                    pane.Follow(next);
                    paint.RequireCurrent(next);
                    if (paint.Rows.End != next.Count || next[^1] == before[^1])
                        throw new InvalidOperationException("The pane showed an old tail at the same end offset.");
                }
                surface.SetPresentationEnabled(false);
            }

            // Once an anchor reaches the oldest surviving row, further eviction advances both panes alike.
            foreach (int start in new[] { 0, 1 })
            {
                var pane = OpenPane(before);
                pane.ScrollTo(start);
                using var paint = new ScrollDrawing(pane.Surface);
                foreach (var (next, oldest) in new[] { (first, 1), (second, 2) })
                {
                    pane.Surface.UpdateSnapshotPosition(next);
                    pane.Surface.Scroller.UpdateLayout();
                    paint.RequireFirst(next, before.DisplayIdentity(oldest));
                }
                pane.Surface.SetPresentationEnabled(false);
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

            void CheckHistory(int expected, Action<TerminalSurface> navigate)
            {
                var pane = OpenPane(before);
                pane.ScrollTo(4399);
                var surface = pane.Surface;
                using var paint = new ScrollDrawing(surface);
                navigate(surface);
                foreach (var next in new[] { first, second })
                {
                    surface.UpdateSnapshotPosition(next);
                    surface.Scroller.UpdateLayout();
                    paint.RequireFirst(next, before.DisplayIdentity(expected));
                }
                surface.SetPresentationEnabled(false);
            }

            // A native page move can also arrive between two unpainted snapshots.
            var history = OpenPane(before);
            history.ScrollTo(4399);
            using var historyPaint = new ScrollDrawing(history.Surface);
            history.Surface.UpdateSnapshotPosition(first);
            history.Surface.Scroller.PageUp();
            history.Surface.UpdateSnapshotPosition(second);
            history.Surface.Scroller.UpdateLayout();
            historyPaint.RequireFirst(second, before.DisplayIdentity(4359));

            // A split copies the source position before the new pane's first measure.
            var added = new TerminalSurface();
            using var addedPaint = new ScrollDrawing(added);
            added.ConfigureFont("Consolas", 11);
            VisualTreeHelper.SetRootDpi(added, new DpiScale(scale, scale));
            SetTerminalTestDpi(added.Scroller, added, scale);
            added.SetSnapshot(second);
            added.ScrollToRow(history.Surface.HistoryAnchor ?? throw new InvalidOperationException("Expected history."));
            added.UpdateSnapshotPosition(third);
            var size = history.Surface.Scroller.RenderSize;
            added.Scroller.Measure(size);
            added.Scroller.Arrange(new Rect(size));
            added.Scroller.UpdateLayout();
            addedPaint.RequireFirst(third, before.DisplayIdentity(4359));
            added.SetPresentationEnabled(false);
            history.Surface.SetPresentationEnabled(false);

            CheckSearchDuringEviction(OpenPane(first), first, second, third, Append);
        }
        finally { output.ReleaseNativeState(); }
    }

    private static void CheckSearchDuringEviction(RowViewport pane, TerminalSnapshot first, TerminalSnapshot second,
        TerminalSnapshot third, Func<int, TerminalSnapshot> append)
    {
        var surface = pane.Surface;
        using var paint = new ScrollDrawing(surface);
        var match = new TerminalMatch(4970, 0, 4970, 4);
        surface.SetSearch(match, [match], scroll: false);
        pane.ScrollTo(4960);
        paint.RequireCurrent(first);
        if (paint.VisibleSearchRow() != match.StartRow)
            throw new InvalidOperationException("A visible match below the first row was missed.");
        surface.Scroller.ScrollToRightEnd();
        surface.Scroller.UpdateLayout();
        paint.RequireCurrent(first);
        if (surface.VisibleColumns().First < 4 || paint.Match != match || paint.VisibleSearchRow() is not null)
            throw new InvalidOperationException("A match left of the visible columns passed the search check.");
        surface.Scroller.ScrollToLeftEnd();
        pane.ScrollTo(4900);
        paint.RequireCurrent(first);
        if (paint.Match != match || paint.VisibleSearchRow() is not null)
            throw new InvalidOperationException("A retained but off-screen match passed the visibility check.");

        // Two updates can arrive before ScrollViewer applies the first remapped offset.
        var target = new TerminalMatch(4930, 0, 4930, 4);
        surface.SetSearch(target, [target], scroll: false);
        pane.ScrollTo(4930);
        foreach (var next in new[] { second, third })
        {
            surface.UpdateSnapshotPosition(next);
            var remapped = next.MapMatchFrom(first, target)!.Value;
            surface.SetSearch(remapped, [remapped], scroll: false);
        }
        surface.Scroller.UpdateLayout();
        paint.RequireFirst(third, first.DisplayIdentity(4930));
        if (paint.VisibleSearchRow() != 4928)
            throw new InvalidOperationException($"Consecutive captures lost the search anchor at 4928 in {paint.Rows}.");
        var earlier = new TerminalMatch(4850, 0, 4850, 4);
        surface.SetSearch(earlier, [earlier], scroll: true);
        ReceiveBeforeLayout(5003);
        if (paint.VisibleSearchRow() != 4849)
            throw new InvalidOperationException($"A new snapshot overrode the requested search move in {paint.Rows}.");
        surface.ScrollTextRange(earlier, top: true);
        ReceiveBeforeLayout(5004);
        if (paint.Rows.First != 4849)
            throw new InvalidOperationException("A new snapshot overrode UI Automation scrolling.");
        surface.ScrollToEnd();
        ReceiveBeforeLayout(5005);
        if (paint.Rows.End != 5000)
            throw new InvalidOperationException("A new snapshot overrode End.");
        surface.SetPresentationEnabled(false);
        if (surface.IsCurrentSnapshotRendered)
            throw new InvalidOperationException("Cleared drawing layers still reported a completed viewport.");

        void ReceiveBeforeLayout(int row)
        {
            var next = append(row);
            var remapped = next.MapMatchFrom(surface.Snapshot!, earlier)!.Value;
            surface.UpdateSnapshotPosition(next);
            surface.SetSearch(remapped, [remapped], scroll: false);
            surface.Scroller.UpdateLayout();
            paint.RequireCurrent(next);
        }
    }
}
