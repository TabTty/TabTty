#if RENDER_DIAGNOSTICS
using System.Text;
using System.Windows;
using System.Windows.Automation.Peers;
using System.Windows.Automation.Provider;
using System.Windows.Media;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    // Read the actual visual tree only outside measured callbacks. The IME
    // input control has its own visual subtree, separate from terminal text.
    private static DrawingGroup SurfaceDrawing(TerminalSurface pane)
    {
        var result = new DrawingGroup();
        using var context = result.Open();
        context.DrawDrawing(VisualTreeHelper.GetDrawing(pane));
        void Visit(DependencyObject parent)
        {
            for (int i = 0; i < VisualTreeHelper.GetChildrenCount(parent); i++)
            {
                if (VisualTreeHelper.GetChild(parent, i) is not ContainerVisual child) continue;
                if (child is DrawingVisual visual && visual.Drawing is { } drawing)
                {
                    context.PushTransform(new TranslateTransform(visual.Offset.X, visual.Offset.Y));
                    context.DrawDrawing(drawing);
                    context.Pop();
                }
                Visit(child);
            }
        }
        Visit(pane);
        return result;
    }

    private static IEnumerable<GlyphRun> Runs(Drawing drawing)
    {
        if (drawing is GlyphRunDrawing glyph) yield return glyph.GlyphRun;
        if (drawing is DrawingGroup group)
            foreach (var child in group.Children)
                foreach (var run in Runs(child)) yield return run;
    }

    private static async Task CheckAsciiDrawing()
    {
        // A green-only change in a blank cell has no red ink for the centroid.
        var pixels = new byte[1000 * 4];
        for (int i = 4; i < 10; i++) pixels[4 * i + 1] = 255;
        bool rejected = false;
        try { CheckInk(pixels, new byte[pixels.Length], 1000, 1, 8, false); }
        catch (InvalidOperationException) { rejected = true; }
        if (!rejected) throw new InvalidOperationException("Six added green pixels passed the coverage check.");

        var terminal = new TerminalOutput(columns: 120, screenRows: 1, retainedRowLimit: 100);
        try
        {
            terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(new string('M', 120)));
            var pane = new RowViewport(terminal.GetRows(), batch: true, reuse: false, height: 1);
            var runs = Runs(SurfaceDrawing(pane.Surface)).ToArray();
            if (runs.Length != 1 || runs[0].GlyphIndices.Count != 120)
                throw new InvalidOperationException($"Expected a single 120-letter run, got {runs.Length} runs.");
            foreach (bool batch in new[] { false, true })
            {
                pane.Surface.BatchAscii(batch);
                var before = (pane.Surface.TextRuns, pane.Surface.GroupedCells);
                pane.Surface.InvalidateVisual();
                pane.Surface.Scroller.UpdateLayout();
                int actual = Runs(SurfaceDrawing(pane.Surface)).Count();
                if (actual != (batch ? 1 : 120) || pane.Surface.TextRuns - before.TextRuns != actual ||
                    pane.Surface.GroupedCells - before.GroupedCells != (batch ? 120 : 0))
                    throw new InvalidOperationException("Workload counters did not match WPF text submissions.");
            }
            pane.Surface.SetPresentationEnabled(false);
            foreach (double scale in new[] { 1d, 1.25 })
                await CheckMixedRow(terminal, scale);
            terminal.Receive(TerminalReceiveSource.Data, "\r\u001b[0m\u001b[2KMMAB!"u8);
            var quota = ApplicationResources.LayoutCache;
            using var held = quota.Reserve(128L * 1024 * 1024 - quota.Used - 16500);
            var tight = new RowViewport(terminal.GetRows(), true, false, 1);
            var indices = Runs(SurfaceDrawing(tight.Surface)).SelectMany(r => r.GlyphIndices).ToArray();
            if (indices.Length != 5 || indices.Contains((ushort)0))
                throw new InvalidOperationException("Partial cache admission lost a glyph.");
            tight.Surface.SetPresentationEnabled(false);
        }
        finally { terminal.ReleaseNativeState(); }
    }

    private static async Task CheckMixedRow(TerminalOutput terminal, double scale)
    {
        var snapshot = terminal.GetRows();
        var pane = new RowViewport(snapshot, true, false, 1, initialScale: 1.25);
        var fresh = new RowViewport(snapshot, false, false, 1);
        // Start the two roots at different DPIs so both directions are exercised on any desktop.
        foreach (var item in new[] { pane, fresh })
            SetTerminalTestDpi(item.Surface.Scroller, item.Surface, scale);
        const string mixed = "AA BB界日本👩‍💻e\u0301MM";
        foreach (string line in new[] { new string('M', 120), "MMM\u001b[31mMMMM\u001b[0mMM", mixed,
            "\u001b[44mMM\u001b[8mXX\u001b[28mMM", "MM\u001b[4mAA\u001b[0mMM" })
        {
            var bytes = Encoding.UTF8.GetBytes("\r\u001b[2K\u001b[0m" + line);
            terminal.Receive(TerminalReceiveSource.Data, bytes);
            var view = terminal.GetRows();
            pane.Surface.SetSnapshot(view);
            if (ShowsRequestedRow(pane.Surface, view.DisplayIdentity(0)))
                throw new InvalidOperationException("An unpainted snapshot completed a scroll.");
            pane.Follow(view);
            if (!ShowsRequestedRow(pane.Surface, view.DisplayIdentity(0)))
                throw new InvalidOperationException("A current painted snapshot did not complete a scroll.");
            fresh.Follow(view);
            var runs = Runs(SurfaceDrawing(pane.Surface)).ToArray();
            int[] lengths = runs.Select(r => r.GlyphIndices.Count).ToArray();
            if (line.Length == 120 && !lengths.SequenceEqual([120]) ||
                line.Contains("[31m") && !lengths.SequenceEqual([3, 4, 2]) ||
                line.Contains("[4m") && !lengths.SequenceEqual([2, 1, 1, 2]) ||
                line == mixed && (lengths.First() != 5 || lengths.Last() != 2) ||
                line.Contains("XX") && !lengths.SequenceEqual([2, 2]))
                throw new InvalidOperationException($"Unexpected glyph grouping at {scale}: {string.Join(',', lengths)}");
            var active = pane.Pixels(out int width);
            if (line == mixed)
            {
                await Task.Delay(750);
                await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
            }
            pane.Surface.InvalidateVisual();
            pane.Surface.Scroller.UpdateLayout();
            if (!active.SequenceEqual(pane.Pixels())) throw new InvalidOperationException("Glyphs moved while idle.");
            var reference = fresh.Pixels(out int referenceWidth);
            if (width != referenceWidth || active.Length != reference.Length)
                throw new InvalidOperationException("The reference and batched bitmaps have different dimensions.");
            CheckInk(active, reference, width, scale, runs[0].AdvanceWidths[0], line.Contains("XX"));
            if (line == mixed)
            {
                terminal.Receive(TerminalReceiveSource.Data, bytes);
                pane.Follow(terminal.GetRows());
                if (!active.SequenceEqual(pane.Pixels()))
                    throw new InvalidOperationException($"Glyphs moved after resuming output at {scale}.");
                var provider = (ITextProvider)UIElementAutomationPeer.CreatePeerForElement(pane.Surface);
                var match = provider.DocumentRange.FindText("界日本👩‍💻e\u0301", false, false)!;
                match.Select();
                Equal(provider.GetSelection().Single().GetText(-1), "界日本👩‍💻e\u0301");
                string copied = "";
                pane.Surface.CopyTarget = value => copied = value;
                pane.Surface.Copy();
                Equal(copied, "界日本👩‍💻e\u0301");
                pane.Surface.AutomationSelect(null);
            }
        }
        pane.Surface.SetPresentationEnabled(false);
        fresh.Surface.SetPresentationEnabled(false);
    }

    // WPF antialiases a clipped cell and a run differently. Compare the ink
    // in each grid cell, including its color and position, independently.
    private static void CheckInk(byte[] pixels, byte[] reference, int width, double scale, double advance, bool blue)
    {
        for (int column = 0; column < 120; column++)
        {
            var a = Measure(pixels);
            var b = Measure(reference);
            if (Math.Abs(a.red - b.red) > 0.12 * b.red + 255 || Math.Abs(a.green - b.green) > 0.12 * b.green + 255)
                throw new InvalidOperationException($"Ink changed at {scale}, column {column}: {a} vs {b}");
            if ((a.red >= 255 || b.red >= 255) && (Math.Abs(a.x - b.x) > 0.55 || Math.Abs(a.y - b.y) > 0.55))
                throw new InvalidOperationException($"Ink moved at {scale}, column {column}: {a} vs {b}");
            (double x, double y, double red, double green) Measure(byte[] image)
            {
                double x = 0, y = 0, red = 0, green = 0;
                int left = (int)Math.Round((4 + column * advance) * scale);
                int end = (int)Math.Round((4 + (column + 1) * advance) * scale);
                for (int row = 0; row < image.Length / (4 * width); row++)
                for (int pos = left; pos < end; pos++)
                {
                    int offset = (row * width + pos) * 4;
                    if (blue && column < 6 && row == 1 && pos > 4 * scale && pos < (4 + 6 * advance) * scale - 1 && image[offset] < 200)
                        throw new InvalidOperationException("Gap in ANSI background.");
                    int weight = image[offset + 2];
                    red += weight;
                    green += image[offset + 1];
                    x += weight * (pos - left);
                    y += weight * row;
                }
                return (x / Math.Max(red, 1), y / Math.Max(red, 1), red, green);
            }
        }
    }
}
#endif
