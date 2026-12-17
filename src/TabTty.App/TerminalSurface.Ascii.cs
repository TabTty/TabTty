using System.Windows;
using System.Windows.Media;
using TabTty.Core;

namespace TabTty.App;

internal sealed partial class TerminalSurface
{
    private readonly record struct StyledCell(TerminalCell Cell, uint Foreground, TerminalStyleFlags Flags, bool Current);
    private GlyphTypeface? asciiFace;
    private double asciiBaseline;
    partial void ConfigureAsciiBatching(ref bool batch);

    private readonly struct AsciiGlyph(ushort index)
    {
        public static readonly AsciiGlyph Unavailable = new(0);
        public bool Checked { get; } = true;
        public bool Usable => index != 0;
        public ushort Index => Usable ? index : throw new InvalidOperationException("Unvalidated ASCII glyph.");
    }

    // Pin validated indices for one frame. Layouts can be evicted between scanning and submission.
    private sealed class FrameAsciiGlyphs(TerminalSurface owner)
    {
        private const char First = ' ', Last = '~';
        private readonly AsciiGlyph[] entries = new AsciiGlyph[Last - First + 1];
        private ref AsciiGlyph Entry(char character) => ref entries[character - First];
        public ushort Index(char character) => Entry(character).Index;

        public bool CanBatch(StyledCell item)
        {
            var cell = item.Cell;
            if (item.Flags != 0 || item.Current || cell.IsErased || cell.Width != 1 || cell.Text.Length != 1 ||
                cell.Text[0] is < First or > Last || owner.asciiFace is not { } face) return false;
            ref var glyph = ref Entry(cell.Text[0]);
            if (!glyph.Checked) glyph = owner.ResolveAsciiGlyph(cell.Text, face);
            return glyph.Usable;
        }
    }

    private AsciiGlyph ResolveAsciiGlyph(string character, GlyphTypeface face)
    {
        var text = Glyph(character, 0xFFFFFF, 0);
        if (!glyphs.TryGetValue((character, 0xFFFFFF, 0), out var entry)) return AsciiGlyph.Unavailable;
        if (!entry.Ascii.Checked) entry.Ascii = new(CheckGlyph(text, character[0], face));
        return entry.Ascii;
    }

    private ushort CheckGlyph(FormattedText text, char character, GlyphTypeface face)
    {
        if (text.WidthIncludingTrailingWhitespace != cellWidth ||
            !face.CharacterToGlyphMap.TryGetValue(character, out ushort index) || index == 0) return 0;
        var sample = new DrawingGroup();
        using (var context = sample.Open()) context.DrawText(text, new Point());
        while (sample.Children is [DrawingGroup inner])
        {
            if (inner.Transform is not null || inner.ClipGeometry is not null) return 0;
            sample = inner;
        }
        if (sample.Children is not [GlyphRunDrawing { GlyphRun: var run }] ||
            !run.GlyphTypeface.Equals(face) || run.GlyphIndices is not [var actual] || actual != index ||
            run.FontRenderingEmSize != fontSize || run.BaselineOrigin != new Point(0, asciiBaseline) ||
            run.GlyphOffsets is { Count: > 0 } offsets && offsets[0] != new Point()) return 0;
        var bounds = run.BuildGeometry().Bounds;
        return bounds.IsEmpty || new Rect(0, 0, cellWidth, rowHeight).Contains(bounds) ? index : (ushort)0;
    }

    private int DrawAsciiRun(DrawingContext drawing, List<StyledCell> cells, int start, FrameAsciiGlyphs ascii,
        ref GuidelineSet? baseline)
    {
        var first = cells[start];
        int length = 0;
        while (start + length < cells.Count)
        {
            var item = cells[start + length];
            if (item.Foreground != first.Foreground || item.Cell.Column != first.Cell.Column + length ||
                !ascii.CanBatch(item)) break;
            length++;
        }
        if (length < 2) return 0;
        var indices = new ushort[length];
        var advances = new double[length];
        Array.Fill(advances, cellWidth);
        for (int j = 0; j < length; j++) indices[j] = ascii.Index(cells[start + j].Cell.Text[0]);
        var origin = new Point(HorizontalInset + first.Cell.Column * cellWidth, asciiBaseline);
        var run = new GlyphRun(asciiFace!, 0, false, fontSize, (float)dpi, indices, origin, advances,
            null, null, null, null, null, null);
        if (baseline is null)
        {
            baseline = new GuidelineSet(null, [asciiBaseline]);
            baseline.Freeze();
        }
        drawing.PushGuidelineSet(baseline);
        drawing.DrawGlyphRun(BrushFor(first.Foreground), run);
        ObserveText(length);
        drawing.Pop();
        return length;
    }
}
