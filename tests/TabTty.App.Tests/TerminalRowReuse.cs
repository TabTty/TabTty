#if RENDER_DIAGNOSTICS
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static void CheckChangingRows(string cycle)
    {
        string[] lines = System.IO.File.ReadAllText(cycle).Split("\r\n");
        var terminal = new TerminalOutput(columns: 120, screenRows: 40, retainedRowLimit: 100);
        try
        {
            var panes = new[] { new RowViewport(terminal.GetRows(), false, false),
                new RowViewport(terminal.GetRows(), true, true) };
            List<double>[] samples = [[], []];
            for (int i = 0; i < panes.Length; i++) panes[i].Surface.DrawingPrepared += samples[i].Add;
            for (int i = 0; i < 32; i++)
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                    "\r\n" + string.Join("\r\n", lines.Skip(i * 40).Take(40))));
                var snapshot = terminal.GetRows();
                if (i == 8) foreach (var timings in samples) timings.Clear();
                panes[i % 2].Follow(snapshot);
                panes[1 - i % 2].Follow(snapshot);
            }
            foreach (var pane in panes) pane.Surface.SetPresentationEnabled(false);
            double[] medians = samples.Select(s =>
            {
                s.Sort();
                return (s[(s.Count - 1) / 2] + s[s.Count / 2]) / 2;
            }).ToArray();
            Console.WriteLine($"Mixed turnover median ms: reference {medians[0]:F3}, combined {medians[1]:F3}.");
            if (medians[1] > 2 * medians[0])
                throw new InvalidOperationException("Full row replacements more than doubled drawing preparation.");
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void TerminalRowReuse()
    {
        ChangedTerminalViewsUseCurrentRows();
        TerminalRowsUnderPressure();
        BrowsingPaneRetainsItsOwnDecorations();
        foreach (bool batch in new[] { false, true })
        {
            long initial = ApplicationResources.LayoutCache.Used;
            var terminal = new TerminalOutput(columns: 120, screenRows: 40, retainedRowLimit: 100);
            try
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(
                    string.Join("\r\n", Enumerable.Range(0, 100).Select(i => $"line {i:D3} " + new string('M', 111)))));
                var view = terminal.GetRows();
                var candidate = new RowViewport(view, batch, reuse: true);
                var reference = new RowViewport(view, batch, reuse: false);
                candidate.ScrollTo(15);
                reference.ScrollTo(15);
                candidate.Compare(reference, "warm");
                foreach (int first in new[] { 14, 15, 15 })
                {
                    int reused = candidate.Surface.ReusedRows, built = candidate.Surface.RebuiltRows;
                    int previous = candidate.Surface.VisibleRows().First;
                    candidate.ScrollTo(first);
                    reference.ScrollTo(first);
                    int changed = Math.Abs(first - previous);
                    candidate.ExpectCounts($"scroll {previous} to {first}", reused + 40 - changed, built + changed);
                    candidate.Compare(reference, $"scroll to {first}");
                }
                candidate.ScrollTo(60);
                reference.ScrollTo(60);
                candidate.Surface.SetConnected(true);
                reference.Surface.SetConnected(true);
                candidate.Compare(reference, "connected");
                foreach (var (input, changes) in new[]
                {
                    ("\r\nappended", 1),
                    ("\u001b[5;1Hchanged", 1),
                    ("\u001b[5;1H\u001b[48;2;255;255;255mchanged\u001b[0m", 1),
                    ("\u001b[5;2H", 0),
                })
                {
                    int reused = candidate.Surface.ReusedRows, built = candidate.Surface.RebuiltRows;
                    terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(input));
                    view = terminal.GetRows();
                    candidate.Follow(view);
                    reference.Follow(view);
                    candidate.ExpectCounts($"follow {input}", reused + 40 - changes, built + changes);
                    candidate.Compare(reference, $"follow {input}");
                }
                TerminalHighlightSpan[] rules = [new(0, 6, new TerminalHighlightStyle(0x00FFFF, 0x0044AA, true, null))];
                var overlays = new Dictionary<int, ReadOnlyMemory<TerminalHighlightSpan>> { [view.CursorRow] = rules };
                foreach (var (step, changed) in new[]
                {
                    ("late highlight", 1), ("stable highlight", 0), ("recolored highlight", 1), ("removed highlight", 1),
                })
                {
                    int reused = candidate.Surface.ReusedRows, built = candidate.Surface.RebuiltRows;
                    if (step == "recolored highlight")
                        rules[0] = rules[0] with { Style = new(0x11FF44, 0x440000, false, true) };
                    if (step == "removed highlight") overlays.Clear();
                    candidate.Surface.SetHighlights(overlays);
                    reference.Surface.SetHighlights(overlays);
                    candidate.Compare(reference, step);
                    candidate.ExpectCounts(step, reused + 40 - changed, built + changed);
                }
                foreach (var (font, points, dpi) in new[]
                {
                    ("Courier New", 11d, 1d), ("Consolas", 13d, 1d), ("Consolas", 13d, 1.25d),
                })
                {
                    candidate.ChangeMetrics(font, points, dpi);
                    reference.ChangeMetrics(font, points, dpi);
                    candidate.Compare(reference, $"{font} {points}pt at {dpi}");
                }
                long warmCharge = ApplicationResources.LayoutCache.Used - initial;
                if (warmCharge <= 0)
                    throw new InvalidOperationException("No layout quota was charged for the visible drawings.");
                candidate.Surface.SetPresentationEnabled(false);
                reference.Surface.SetPresentationEnabled(false);
                if (ApplicationResources.LayoutCache.Used != initial)
                    throw new InvalidOperationException($"Suspended panes retained " +
                        $"{ApplicationResources.LayoutCache.Used - initial} bytes of the shared layout quota.");
            }
            finally { terminal.ReleaseNativeState(); }
        }
        TerminalCompositionIgnoresRemoteCursorVisibility();
    }

    private static void ChangedTerminalViewsUseCurrentRows()
    {
        var terminal = new TerminalOutput(columns: 20, screenRows: 5, retainedRowLimit: 100);
        var reconnected = new TerminalOutput(columns: 12, screenRows: 5, retainedRowLimit: 100);
        try
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                string.Join("\r\n", Enumerable.Range(0, 20).Select(i => $"entry {i:D2} 界 ABCDEFG"))));
            var view = terminal.GetRows();
            var pane = new RowViewport(view, batch: true, reuse: true, height: 5);
            var fresh = new RowViewport(view, batch: true, reuse: false, height: 5);
            pane.ScrollTo(15, 5);
            fresh.ScrollTo(15, 5);
            terminal.Resize(12, 5);
            Check(terminal.GetRows(), "reflow");
            terminal.Receive(TerminalReceiveSource.Data, "\u001b[?1049h\u001b[44mALT"u8);
            Check(terminal.GetRows(), "enter alternate screen");
            terminal.Receive(TerminalReceiveSource.Data, "\u001b[?1049l"u8);
            Check(terminal.GetRows(), "restore normal screen");
            reconnected.Receive(TerminalReceiveSource.Data, "\u001b[32mnew session"u8);
            Check(reconnected.GetRows(), "new terminal session");
            pane.Surface.SetPresentationEnabled(false);
            fresh.Surface.SetPresentationEnabled(false);

            void Check(TerminalSnapshot next, string step)
            {
                bool firstPaint = false;
                int hits = pane.Surface.ReusedRows;
                void Painted()
                {
                    pane.Surface.ViewportRendered -= Painted;
                    firstPaint = true;
                    if (pane.Surface.ReusedRows != hits)
                        throw new InvalidOperationException($"{step} reused a row from the previous view.");
                }
                pane.Surface.ViewportRendered += Painted;
                foreach (var p in new[] { pane, fresh })
                {
                    p.Surface.SetSnapshot(next);
                    p.Surface.ScrollToEnd();
                }
                pane.Compare(fresh, step);
                if (!firstPaint || !pane.Surface.IsCurrentSnapshotRendered)
                    throw new InvalidOperationException($"No current drawing after {step}.");
            }
        }
        finally
        {
            terminal.ReleaseNativeState();
            reconnected.ReleaseNativeState();
        }
    }

    private static void BrowsingPaneRetainsItsOwnDecorations()
    {
        var terminal = new TerminalOutput(columns: 20, screenRows: 5, retainedRowLimit: 100);
        try
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(
                string.Join("\r\n", Enumerable.Range(0, 100).Select(i => $"界 row {i:D2} e\u0301 👩‍💻"))));
            var view = terminal.GetRows();
            var tail = new RowViewport(view, batch: true, reuse: true, height: 5);
            var freshTail = new RowViewport(view, batch: true, reuse: false, height: 5);
            var history = new RowViewport(view, batch: true, reuse: true, height: 4.5, width: 12);
            var freshHistory = new RowViewport(view, batch: true, reuse: false, height: 4.5, width: 12);
            foreach (var pane in new[] { tail, freshTail }) pane.ScrollTo(95, 5);
            foreach (var pane in new[] { history, freshHistory })
            {
                pane.ScrollTo(12, 5);
                pane.Surface.Scroller.ScrollToHorizontalOffset(9);
                pane.Surface.AutomationSelect(new(13, 2, 13, 5));
                pane.Surface.SetSearch(view.Find("row 14", true), view.FindMatches("row", true).ToArray(), false);
            }
            history.Compare(freshHistory, "wide character and partial bottom row");
            if (history.Surface.VisibleColumns().First != 1 || history.Surface.VisibleRows() != (12, 17))
                throw new InvalidOperationException("History pane did not clip into a wide character and the last row.");
            terminal.Receive(TerminalReceiveSource.Data, "\r\nnew output"u8);
            view = terminal.GetRows();
            tail.Follow(view);
            freshTail.Follow(view);
            foreach (var pane in new[] { history, freshHistory })
            {
                pane.Surface.UpdateSnapshotPosition(view);
                pane.Surface.SetSearch(view.Find("row 14", true), view.FindMatches("row", true).ToArray(), false);
            }
            history.Compare(freshHistory, "browsing after history eviction");
            tail.Compare(freshTail, "independent tail after history eviction");
            if (history.Surface.VisibleRows() != (11, 16) || history.Surface.Selection != new TerminalMatch(12, 2, 12, 5) ||
                tail.Surface.Selection != null || tail.Surface.VisibleRows().End != 100)
                throw new InvalidOperationException("A new line disturbed independent pane positions or selection.");
            foreach (var pane in new[] { history, freshHistory })
            {
                pane.Surface.AutomationSelect(null);
                pane.Surface.SetSearch(null, [], false);
            }
            history.Compare(freshHistory, "cleared selection and matches");
            foreach (var pane in new[] { tail, freshTail, history, freshHistory })
                pane.Surface.SetPresentationEnabled(false);
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static void TerminalRowsUnderPressure()
    {
        var terminal = new TerminalOutput(columns: 20, screenRows: 1, retainedRowLimit: 100);
        try
        {
            var quota = ApplicationResources.LayoutCache;
            const long limit = 128L * 1024 * 1024;
            string line = new('M', 20);
            terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(
                string.Join("\r\n", Enumerable.Repeat(line, 100))));
            var view = terminal.GetRows();
            var fresh = new RowViewport(view, batch: false, reuse: false, height: 1);
            RowViewport pane;
            using (quota.Reserve(limit - quota.Used - 32768))
            {
                pane = new RowViewport(view, batch: false, reuse: true, height: 1);
                pane.Surface.InvalidateVisual();
                pane.Compare(fresh, "cache reservation failure");
                if (pane.Surface.ReusedRows != 0 || pane.Surface.RebuiltRows < 2 || quota.Used > limit)
                    throw new InvalidOperationException("The shared cache limit did not prevent row retention.");
                terminal.Receive(TerminalReceiveSource.Data, "\r\nMMM"u8);
                view = terminal.GetRows();
                pane.Follow(view);
                fresh.Follow(view);
                pane.Compare(fresh, "active output with no cache space");
                if (view.Count != 100 || view[0] != line || view[^1] != "MMM")
                    throw new InvalidOperationException("Layout cache pressure changed terminal retention.");
            }
            pane.Surface.InvalidateVisual();
            pane.Compare(fresh, "budget restored");
            int hits = pane.Surface.ReusedRows;
            pane.Surface.InvalidateVisual();
            pane.Compare(fresh, "warm after pressure");
            if (pane.Surface.ReusedRows != hits + 1)
                throw new InvalidOperationException("A temporary cache reservation failure disabled future reuse.");
            pane.Surface.SetPresentationEnabled(false);
            fresh.Surface.SetPresentationEnabled(false);
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private sealed class RowViewport
    {
        internal readonly TerminalSurface Surface = new();
        private readonly double rowHeight;
        private ScrollViewer Frame => Surface.Scroller;

        public RowViewport(TerminalSnapshot snapshot, bool batch, bool reuse, double height = 40, int? width = null,
            double initialScale = 1)
        {
            Surface.BatchAscii(batch);
            Surface.ReuseRows(reuse);
            Surface.ConfigureFont("Consolas", 11);
            Surface.SetSnapshot(snapshot);
            Frame.VerticalScrollBarVisibility = Frame.HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden;
            var metric = new FormattedText("M", System.Globalization.CultureInfo.InvariantCulture,
                FlowDirection.LeftToRight, new Typeface("Consolas"), 11 * 96d / 72, Brushes.White, 1);
            rowHeight = Math.Ceiling(metric.Height);
            var size = new Size(8 + Math.Ceiling((width ?? snapshot.Columns) * metric.WidthIncludingTrailingWhitespace), height * rowHeight);
            Frame.Measure(size);
            Frame.Arrange(new Rect(size));
            Frame.UpdateLayout();
            SetTerminalTestDpi(Frame, Surface, initialScale);
        }

        public void ScrollTo(int first, int rows = 40)
        {
            if (first == Surface.VisibleRows().First) Surface.InvalidateVisual();
            else Frame.ScrollToVerticalOffset(first * rowHeight);
            Frame.UpdateLayout();
            if (Surface.VisibleRows() != (first, first + rows))
                throw new InvalidOperationException($"Expected {rows} rows at {first}, saw {Surface.VisibleRows()}.");
        }

        public void ExpectCounts(string step, int reused, int rebuilt)
        {
            if (Surface.ReusedRows != reused || Surface.RebuiltRows != rebuilt)
                throw new InvalidOperationException($"{step} expected {reused} reused and {rebuilt} rebuilt rows, " +
                    $"saw {Surface.ReusedRows} reused and {Surface.RebuiltRows} rebuilt.");
        }

        public void Follow(TerminalSnapshot view)
        {
            Surface.UpdateSnapshotPosition(view);
            Frame.UpdateLayout();
            if (Surface.VisibleRows().End != view.Count || !Surface.IsCurrentSnapshotRendered)
                throw new InvalidOperationException("Tail pane did not render the latest terminal output.");
        }

        public void ChangeMetrics(string font, double points, double scale)
        {
            var size = Frame.RenderSize;
            int reused = Surface.ReusedRows, built = Surface.RebuiltRows;
            bool rendered = false;
            void OnFirstPaint()
            {
                Surface.ViewportRendered -= OnFirstPaint;
                rendered = true;
                if (Surface.ReusedRows != reused || Surface.RebuiltRows <= built)
                    throw new InvalidOperationException($"First {font} {points}pt at {scale} paint reused " +
                        $"{Surface.ReusedRows - reused} incompatible rows, rebuilt {Surface.RebuiltRows - built}.");
            }
            Surface.ViewportRendered += OnFirstPaint;
            if (Surface.AutomationFontFamily != font || Math.Abs(Surface.AutomationFontPoints - points) > 0.01)
                Surface.ConfigureFont(font, points);
            SetTerminalTestDpi(Frame, Surface, scale);
            Frame.Measure(size);
            Frame.Arrange(new Rect(size));
            Frame.UpdateLayout();
            if (!rendered)
            {
                Surface.ScrollToEnd();
                Surface.InvalidateVisual();
                Frame.UpdateLayout();
            }
            if (!rendered || VisualTreeHelper.GetDpi(Surface).PixelsPerDip != scale)
                throw new InvalidOperationException($"{font} {points}pt at {scale} did not paint at the requested scale. " +
                    $"Rendered {rendered}, scale {VisualTreeHelper.GetDpi(Surface).PixelsPerDip}, " +
                    $"viewport {Surface.VisibleRows()} offset {Surface.VerticalOffset} extent {Frame.ScrollableHeight}.");
        }

        public void Compare(RowViewport other, string step)
        {
            Frame.UpdateLayout();
            other.Frame.UpdateLayout();
            if (Surface.VisibleRows() != other.Surface.VisibleRows() || !Pixels().AsSpan().SequenceEqual(other.Pixels()))
                throw new InvalidOperationException($"{step} differed from uncached rendering.");
        }

        public byte[] Pixels() => Pixels(out _);

        public byte[] Pixels(out int width)
        {
            double scale = VisualTreeHelper.GetDpi(Frame).PixelsPerDip;
            var bitmap = new RenderTargetBitmap((int)Math.Ceiling(Frame.ActualWidth * scale),
                (int)Math.Ceiling(Frame.ActualHeight * scale), 96 * scale, 96 * scale, PixelFormats.Pbgra32);
            bitmap.Render(Frame);
            width = bitmap.PixelWidth;
            byte[] pixels = new byte[bitmap.PixelWidth * bitmap.PixelHeight * 4];
            bitmap.CopyPixels(pixels, bitmap.PixelWidth * 4, 0);
            return pixels;
        }
    }
}
#endif
