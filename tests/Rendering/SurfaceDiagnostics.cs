using System.Diagnostics;

namespace TabTty.App;

internal sealed partial class TerminalTab
{
    internal Func<Task>? BeforeFinalSnapshot { get; set; }
    internal Action? BeforeStartupValidation { get; set; }
    internal Func<Task>? BeforeResizePublication { get; set; }
    private long snapshotStart;
    internal event Action<double>? SnapshotAcquired;
    internal TabTty.Core.TerminalSnapshot? PresentedSnapshot => snapshot;
    private long captureStartBytes, capturedBytes;
    private WeakReference<IReadOnlyList<string>>? captured;
    internal long CapturedThrough(IReadOnlyList<string>? view) =>
        captured is not null && captured.TryGetTarget(out var frame) && ReferenceEquals(frame, view) ? capturedBytes : -1;
    partial void BeginSnapshot(long through)
    {
        // Bytes committed before requesting the ordered Rust snapshot are a
        // lower bound. Bytes arriving while it is in flight may be newer.
        captureStartBytes = through;
        snapshotStart = Stopwatch.GetTimestamp();
    }
    partial void EndSnapshot(IReadOnlyList<string> frame)
    {
        SnapshotAcquired?.Invoke(Stopwatch.GetElapsedTime(snapshotStart).TotalMilliseconds);
        captured = new(frame);
        capturedBytes = captureStartBytes;
    }
}

internal sealed partial class TerminalSurface
{
    private long drawingStart;
    internal Action<string>? CopyTarget { get; set; }
    internal event Action<double>? DrawingPrepared;
    internal TabTty.Core.TerminalMatch? PaintedMatch { get; private set; }
    internal (int First, int End) PaintedRows { get; private set; }
    internal (int First, int End) PaintedColumns { get; private set; }
    partial void BeginDrawing() => drawingStart = Stopwatch.GetTimestamp();
    partial void EndDrawing(int first, int end)
    {
        double elapsed = Stopwatch.GetElapsedTime(drawingStart).TotalMilliseconds;
        PaintedMatch = search;
        PaintedRows = (first, end);
        PaintedColumns = search is null ? default : VisibleColumns();
        DrawingPrepared?.Invoke(elapsed);
    }
    internal static (bool Batch, bool Reuse) Defaults { get; set; } = (true, true);
    private bool reuseEnabled = Defaults.Reuse;
    internal void ReuseRows(bool enabled) => reuseEnabled = enabled;
    private bool batchEnabled = Defaults.Batch;
    internal void BatchAscii(bool enabled) => batchEnabled = enabled;
    partial void ConfigureAsciiBatching(ref bool batch) => batch = batchEnabled;
    internal int ReusedRows { get; private set; }
    internal int RebuiltRows { get; private set; }
    internal long TextRuns { get; private set; }
    internal long GroupedCells { get; private set; }
    partial void ObserveText(int cells)
    {
        TextRuns++;
        if (cells > 1) GroupedCells += cells;
    }
    partial void ConfigureRowReuse(ref bool reuse) => reuse = reuseEnabled;
    partial void ObserveRow(bool reused)
    {
        if (reused) ReusedRows++;
        else RebuiltRows++;
    }
}
