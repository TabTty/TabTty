#if RENDER_DIAGNOSTICS
using System.Diagnostics;
using System.IO;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json;
using System.Windows;
using System.Windows.Media;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    [DllImport("kernel32.dll")]
    private static extern bool GetSystemTimes(out long idle, out long kernel, out long user);

    private static async Task WaitUntilAsync(Stopwatch clock, double dueMilliseconds, CancellationToken token)
    {
        while (clock.Elapsed.TotalMilliseconds < dueMilliseconds) await Task.Delay(1, token);
    }

    private readonly record struct ResourceSample(double Time, long Received, double Cpu, long Allocated,
        double Gc, long Busy, long Total)
    {
        public static ResourceSample Read(double time, TerminalSession session)
        {
            long received = session.ReceivedPayloadBytes;
            using var process = Process.GetCurrentProcess();
            if (!GetSystemTimes(out long idle, out long kernel, out long user))
                throw new InvalidOperationException("System CPU counters unavailable.");
            return new(time, received,
                process.TotalProcessorTime.TotalMilliseconds, GC.GetTotalAllocatedBytes(), GC.GetTotalPauseDuration().TotalMilliseconds,
                kernel + user - idle, kernel + user);
        }
    }

    private readonly record struct DrawingCounts(long Runs, long Grouped, int Reused, int Built)
    {
        internal static DrawingCounts Read(TerminalSurface pane) =>
            new(pane.TextRuns, pane.GroupedCells, pane.ReusedRows, pane.RebuiltRows);
    }

    private sealed class RenderPhase
    {
        public List<double> Draw { get; } = [];
        public List<double> Snapshot { get; } = [];
        public List<double> Scroll { get; } = [];
        public List<double> Accept { get; } = [];
        public long TextRuns { get; private set; }
        public long GroupedCells { get; private set; }
        public long ReusedRows { get; private set; }
        public long RebuiltRows { get; private set; }

        internal void RecordDrawing(double ms, DrawingCounts before, DrawingCounts after)
        {
            Draw.Add(ms);
            TextRuns += after.Runs - before.Runs;
            GroupedCells += after.Grouped - before.Grouped;
            ReusedRows += after.Reused - before.Reused;
            RebuiltRows += after.Built - before.Built;
        }
        public long Bytes { get; private set; }
        public double ElapsedMs { get; private set; }
        public double BytesPerSecond => 1000 * Bytes / Math.Max(ElapsedMs, 0.001);
        public double CpuMs { get; private set; }
        public double? BackgroundCpuPercent { get; private set; }
        public long Allocated { get; private set; }
        public double GcMs { get; private set; }

        internal void Finish(ResourceSample start, ResourceSample end)
        {
            Bytes = end.Received - start.Received;
            ElapsedMs = end.Time - start.Time;
            CpuMs = end.Cpu - start.Cpu;
            Allocated = end.Allocated - start.Allocated;
            GcMs = end.Gc - start.Gc;
            if (end.Total > start.Total)
                BackgroundCpuPercent = Math.Max(0, (end.Busy - start.Busy - CpuMs * 10000) * 100 / (end.Total - start.Total));
        }
    }

    private readonly record struct TailObservation(int StaleDrawings, bool Changed, long RequiredBytes, long RenderedBytes);

    private sealed class RenderInterval(int duration, TerminalSession session, TerminalTab tab, TerminalSurface[] panes)
    {
        private long tailThrough = -1;
        private int staleTailDrawings;
        private bool tailChanged;
        public TailObservation? tailBeforeEnd { get; private set; }
        public TailObservation tailAtSettlement { get; private set; }

        internal static bool ShowsTail(TerminalSurface pane, TerminalSnapshot expected)
        {
            if (!pane.IsCurrentSnapshotRendered || pane.Snapshot is not { Count: > 0 } view ||
                pane.PaintedRows.End != expected.Count || view.Count != expected.Count ||
                pane.Selection is not null || pane.PaintedMatch is not null) return false;
            int last = expected.Count - 1;
            return view.DisplayIdentity(last) == expected.DisplayIdentity(last) && view[last] == expected[last];
        }

        internal void CheckTailBeforeEnd(long searchBytes) => tailBeforeEnd = RequireTailProgress(searchBytes);

        private TailObservation RequireTailProgress(long requiredBytes)
        {
            if (staleTailDrawings != 0 || !tailChanged || tailThrough < requiredBytes)
                throw new InvalidOperationException($"Tail freshness failed with {staleTailDrawings} stale drawings, " +
                    $"changed={tailChanged}, painted through {tailThrough} of at least {requiredBytes} bytes.");
            return new(staleTailDrawings, tailChanged, requiredBytes, tailThrough);
        }

        public RenderPhase active { get; } = new();
        public RenderPhase drain { get; } = new();
        public int durationMs => duration;
        public int offered { get; private set; }
        private double writeBoundary;
        public double lastWriteMs => Volatile.Read(ref writeBoundary);
        public double writeDeltaMs => lastWriteMs - duration;
        public double offeredBytesPerSecond => offered * 1000d / lastWriteMs;
        internal Stopwatch Clock { get; } = new();
        internal RenderPhase Current => lastWriteMs == 0 ? active : drain;

        public async Task Measure(NetworkStream stream, byte[] bytes, int chunk, Func<Task> schedule,
            Func<Task> settle, CancellationToken token)
        {
            offered = bytes.Length;
            var tail = panes[0];
            var initialLast = tail.Snapshot!.DisplayIdentity(tail.Snapshot.Count - 1);
            var observers = new List<Action<double>>();
            foreach (var pane in panes)
            {
                var before = DrawingCounts.Read(pane);
                void Draw(double ms)
                {
                    var phase = Current;
                    var after = DrawingCounts.Read(pane);
                    phase.RecordDrawing(ms, before, after);
                    before = after;
                    if (pane.Snapshot?.Count != 5000)
                        throw new InvalidOperationException("Early history eviction during output.");
                    if (pane == tail)
                    {
                        // The latest ordered capture is the boundary, not bytes still in flight.
                        long through = tab.CapturedThrough(pane.Snapshot);
                        if (through < 0 || through < tailThrough || tab.PresentedSnapshot is not { } expected ||
                            !ShowsTail(pane, expected))
                            staleTailDrawings++;
                        else
                        {
                            tailThrough = through;
                            tailChanged |= pane.Snapshot.DisplayIdentity(pane.Snapshot.Count - 1) != initialLast;
                        }
                    }
                }
                observers.Add(Draw);
                pane.DrawingPrepared += Draw;
            }
            void Snapshot(double ms) => Current.Snapshot.Add(ms);
            tab.SnapshotAcquired += Snapshot;
            var start = ResourceSample.Read(0, session);
            Clock.Start();
            var producer = Task.Run(async () =>
            {
                for (int offset = 0; offset < bytes.Length; offset += chunk)
                {
                    double due = duration * (double)offset / bytes.Length;
                    await WaitUntilAsync(Clock, due, token);
                    await stream.WriteAsync(bytes.AsMemory(offset, Math.Min(chunk, bytes.Length - offset)), token);
                }
                // Publish a single boundary to the UI thread at the last completed write.
                double finished = Clock.Elapsed.TotalMilliseconds;
                Volatile.Write(ref writeBoundary, finished);
                return ResourceSample.Read(finished, session);
            }, token);
            try
            {
                await Task.WhenAll(producer, schedule());
                await settle();
                Clock.Stop();
                var end = ResourceSample.Read(Clock.Elapsed.TotalMilliseconds, session);
                tailAtSettlement = RequireTailProgress(end.Received);
                active.Finish(start, producer.Result);
                drain.Finish(producer.Result, end);
            }
            finally
            {
                tab.SnapshotAcquired -= Snapshot;
                for (int i = 0; i < panes.Length; i++) panes[i].DrawingPrepared -= observers[i];
            }
        }
    }

    private static string Digest(byte[] bytes) => Convert.ToHexString(SHA256.HashData(bytes));

    private static object Checkpoint(string phase, TerminalSurface pane, TerminalSurface tail)
    {
        if (!pane.IsCurrentSnapshotRendered || pane.Snapshot is not { Count: 5000 } view)
            throw new InvalidOperationException("Checkpoint did not paint current output.");
        var (first, end) = pane.VisibleRows();
        using var bytes = new MemoryStream();
        using var writer = new BinaryWriter(bytes);
        for (int i = 0; i < view.Count; i++)
        {
            writer.Write(view[i]);
            writer.Write(view.IsSoftWrapped(i));
        }
        string retained = Digest(bytes.ToArray());
        bytes.SetLength(0);
        for (int i = first; i < end; i++) writer.Write(JsonSerializer.Serialize(view.GetCells(i)));
        string cells = Digest(bytes.ToArray());
        bytes.SetLength(0);
        Visit(SurfaceDrawing(pane), Matrix.Identity);
        return new { phase, pane = pane == tail ? "tail" : "history", first, end, view.CursorRow, view.CursorColumn,
            retained, cells, drawing = Digest(bytes.ToArray()) };

        // Normalize the WPF drawing tree to visible glyphs and geometry.
        // A space advances the grid but the single-cell path does not submit it.
        void Visit(Drawing drawing, Matrix transform)
        {
            if (drawing is DrawingGroup group)
            {
                if (group.Transform is { } local) transform.Prepend(local.Value);
                foreach (var child in group.Children) Visit(child, transform);
            }
            else if (drawing is GlyphRunDrawing text)
            {
                var run = text.GlyphRun;
                double x = run.BaselineOrigin.X;
                run.GlyphTypeface.CharacterToGlyphMap.TryGetValue(' ', out ushort space);
                for (int i = 0; i < run.GlyphIndices.Count; i++)
                {
                    if (run.GlyphIndices[i] != space || space == 0)
                    {
                        Point offset = run.GlyphOffsets?[i] ?? default;
                        Point origin = transform.Transform(new Point(x + offset.X, run.BaselineOrigin.Y - offset.Y));
                        writer.Write(Math.Round(origin.X, 4));
                        writer.Write(Math.Round(origin.Y, 4));
                        writer.Write(run.GlyphTypeface.FontUri.ToString());
                        writer.Write(run.GlyphIndices[i]);
                        writer.Write(text.ForegroundBrush.ToString());
                    }
                    x += run.AdvanceWidths[i];
                }
            }
            else if (drawing is GeometryDrawing shape)
            {
                writer.Write(transform.Transform(shape.Bounds.TopLeft).ToString());
                writer.Write(transform.Transform(shape.Bounds.BottomRight).ToString());
                writer.Write(shape.Brush?.ToString() ?? "");
                writer.Write(shape.Pen?.Brush.ToString() ?? "");
            }
        }
    }
}
#endif
