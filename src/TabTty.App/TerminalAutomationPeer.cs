using System.Text;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Automation.Provider;
using System.Windows.Automation.Text;
using TabTty.Core;

namespace TabTty.App;

internal sealed class TerminalAutomationPeer : FrameworkElementAutomationPeer, ITextProvider
{
    private const long SnapshotBudget = 64 * 1024 * 1024;
    private static long snapshotBytes;
    private static readonly ConditionalWeakTable<TerminalSnapshot, Document> Documents = new();
    private static readonly Document EmptyDocument = new(null);
    private readonly TerminalSurface surface;
    private readonly List<WeakReference<TextRange>> ranges = [];
    private Document document;

    public TerminalAutomationPeer(TerminalSurface owner) : base(owner)
    {
        surface = owner;
        document = owner.Snapshot is { } view ? DocumentFor(view) : EmptyDocument;
    }

    protected override string GetClassNameCore() => "TabTty.Terminal";
    protected override AutomationControlType GetAutomationControlTypeCore() => AutomationControlType.Document;
    protected override string GetNameCore() => AutomationProperties.GetName(surface) is { Length: > 0 } name
        ? name : App.Text("Terminal");
    protected override List<AutomationPeer>? GetChildrenCore() => null;
    protected override bool IsKeyboardFocusableCore() => true;
    protected override bool HasKeyboardFocusCore() => surface.IsKeyboardFocusWithin;
    protected override void SetFocusCore() => surface.Focus();
    public override object? GetPattern(PatternInterface patternInterface) =>
        patternInterface == PatternInterface.Text ? this : base.GetPattern(patternInterface);
    public SupportedTextSelection SupportedTextSelection => SupportedTextSelection.Single;

    public ITextRangeProvider DocumentRange => OnUi(() =>
    {
        var (start, end) = document.Bounds;
        return Range(start, end);
    });
    public ITextRangeProvider[] GetSelection() => OnUi(() =>
    {
        if (surface.SelectionAnchor is not { } selected) return new ITextRangeProvider[] { Caret() };
        var match = selected.Match;
        var range = Range(document.At(match.StartRow, match.StartOffset), document.At(match.EndRow, match.EndOffset));
        range.First = new(range.Start, selected.Start);
        range.Last = new(range.End, selected.End);
        return new ITextRangeProvider[] { range };
    });
    public ITextRangeProvider[] GetVisibleRanges() => OnUi(() =>
    {
        var (first, end) = surface.VisibleRows();
        end = Math.Min(end, document.RowCount);
        if (first >= end) return Array.Empty<ITextRangeProvider>();
        var (left, right) = surface.VisibleColumns();
        return Enumerable.Range(first, end - first).Select(row =>
        {
            var (start, finish) = document.View![row].Length == 0 ? (0, 0) : document.View.VisibleText(row, left, right);
            return (ITextRangeProvider)Range(document.At(row, start), document.At(row, finish));
        }).ToArray();
    });
    public ITextRangeProvider RangeFromChild(IRawElementProviderSimple childElement) =>
        throw new ArgumentException("The terminal has no text-provider children.", nameof(childElement));
    public ITextRangeProvider RangeFromPoint(Point screenLocation) => OnUi(() =>
    {
        var point = surface.TextBoundary(surface.PointFromScreen(screenLocation));
        var offset = document.At(point.Row, point.Offset);
        return (ITextRangeProvider)Range(offset, offset);
    });
    public void SetDocument(TerminalSnapshot updated)
    {
        Document previous = document;
        var next = DocumentFor(updated);
        foreach (var reference in ranges)
        {
            if (!reference.TryGetTarget(out TextRange? range)) continue;
            if (previous.View is not { TextRowCount: > 0 } old)
            {
                range.First = range.Last = default;
                continue;
            }
            var anchored = previous.Anchor(range.First, range.Last);
            TerminalMatch before = anchored.Match;
            var mapped = updated.MapNavigationRangeFrom(old, anchored);
            // A line can end at the next row's start. If appending text
            // moved that boundary, retain the original text instead.
            if (mapped is null && old.TextSelection(before) is { } text && text != before)
            {
                before = text;
                mapped = updated.MapNavigationRangeFrom(old, old.AnchorRange(before, anchored.Start));
            }
            if (mapped is { } valid)
            {
                range.First = new(next.At(valid.Match.StartRow, valid.Match.StartOffset), valid.Start);
                range.Last = new(next.At(valid.Match.EndRow, valid.Match.EndOffset), valid.End);
            }
            else
            {
                var start = updated.MapMatchFrom(old, before with { EndRow = before.StartRow, EndOffset = before.StartOffset });
                var end = updated.MapMatchFrom(old, before with { StartRow = before.EndRow, StartOffset = before.EndOffset });
                // If one endpoint disappeared, collapse at the survivor.
                // A missing start must not select the whole document prefix.
                var survivor = start ?? end;
                var boundary = survivor is { } a ? next.At(a.StartRow, a.StartOffset)
                    : updated.NearestBoundary(old, before) is { } nearest
                        ? next.At(nearest.Row, nearest.Offset) : next.Bounds.Start;
                // A replacement can leave both endpoints intact. Joining
                // them again would expose the replacement as selected text.
                range.First = range.Last = new Endpoint(boundary);
            }
        }
        ranges.RemoveAll(reference => !reference.TryGetTarget(out _));
        document = next;
        RaiseAutomationEvent(AutomationEvents.TextPatternOnTextChanged);
    }

    public void SelectionChanged() => RaiseAutomationEvent(AutomationEvents.TextPatternOnTextSelectionChanged);

    private TextRange Caret()
    {
        TerminalSnapshot? view = document.View;
        if (view is null || view.TextRowCount == 0) return Range(0, 0);
        if (view.CursorRow >= view.TextRowCount) return Range(document.Length, document.Length);
        int row = view.CursorRow;
        // Expanded tab spaces have text positions even without painted cells.
        int column = view.CaretAfterMargin ? view.Columns : view.CursorColumn;
        var (offset, affinity) = view.CaretAt(row, column);
        var position = document.At(row, offset);
        var caret = Range(position, position);
        caret.First = caret.Last = new(position, affinity);
        return caret;
    }

    private TextRange Range(int start, int end)
    {
        var first = document.At(start);
        return Range(first, document.TextEnd(first, end));
    }

    private TextRange Range(Location start, Location end)
    {
        ranges.RemoveAll(reference => !reference.TryGetTarget(out _));
        if (ranges.Count >= 4096) throw new InvalidOperationException("The terminal text-range budget is exhausted.");
        var result = new TextRange(this, start, end);
        ranges.Add(new WeakReference<TextRange>(result));
        return result;
    }

    private T OnUi<T>(Func<T> action) => Dispatcher.CheckAccess() ? action() : Dispatcher.Invoke(action);
    private void OnUi(Action action)
    {
        if (Dispatcher.CheckAccess()) action();
        else Dispatcher.Invoke(action);
    }

    private string ReadText(int start, int end, int maximum)
    {
        if (maximum < -1) throw new ArgumentOutOfRangeException(nameof(maximum));
        int count = Math.Min(end - start, maximum < 0 ? end - start : maximum);
        long reservation = (long)count * sizeof(char) + 64;
        long owned = Interlocked.Add(ref snapshotBytes, reservation);
        try
        {
            if (owned > SnapshotBudget) throw new InvalidOperationException("The UI Automation snapshot budget is exhausted.");
            return document.Read(start, count);
        }
        finally { Interlocked.Add(ref snapshotBytes, -reservation); }
    }

    private static Document DocumentFor(TerminalSnapshot view) => Documents.GetValue(view, static value => new Document(value));

    // Empty soft wraps share a UTF-16 offset. Row distinguishes their
    // navigation positions without introducing separators into the text.
    private readonly record struct Location(int Offset, int Row) : IComparable<Location>
    {
        public int CompareTo(Location other) => Offset == other.Offset
            ? Row.CompareTo(other.Row) : Offset.CompareTo(other.Offset);
    }

    private sealed class Document
    {
        private readonly int[] starts;
        public int RowCount => starts.Length;
        public TerminalSnapshot? View { get; }
        public int Length { get; }
        public (Location Start, Location End) Bounds => (At(0, 0), At(Length));

        public Document(TerminalSnapshot? view)
        {
            View = view;
            starts = new int[view?.TextRowCount ?? 0];
            long length = 0;
            for (int row = 0; row < starts.Length; row++)
            {
                starts[row] = checked((int)length);
                length += view![row].Length;
                if (row + 1 < starts.Length && !view.IsSoftWrapped(row)) length++;
            }
            Length = checked((int)length);
        }

        public int Offset(int row, int offset) => starts.Length == 0 ? 0 : row >= starts.Length ? Length :
            starts[Math.Max(0, row)] + Math.Clamp(offset, 0, View![Math.Max(0, row)].Length);

        public (int Row, int Offset) Point(int offset)
        {
            if (starts.Length == 0) return (0, 0);
            offset = Math.Clamp(offset, 0, Length);
            int row = Array.BinarySearch(starts, offset);
            if (row < 0) row = Math.Max(0, ~row - 1);
            while (row + 1 < starts.Length && starts[row + 1] == offset) row++;
            return (row, Math.Min(offset - starts[row], View![row].Length));
        }

        public Location At(int row, int offset) =>
            new(Offset(row, offset), Math.Clamp(row, 0, Math.Max(0, RowCount - 1)));

        public Location At(int offset) => new(Math.Clamp(offset, 0, Length), Point(offset).Row);

        public Location TextEnd(Location start, int offset)
        {
            if (offset == start.Offset) return start;
            var match = Match(start, At(offset));
            return At(match.EndRow, match.EndOffset);
        }

        public TerminalSnapshot.AnchoredRange Anchor(Endpoint first, Endpoint last) =>
            View!.AnchorRange(NavigationRange(first.Position, last.Position), first.Affinity, last.Affinity);

        public TerminalSnapshot.AnchoredRange? Selection(Endpoint first, Endpoint last)
        {
            if (RowCount == 0) return null;
            var navigation = NavigationRange(first.Position, last.Position);
            if (View!.TextSelection(navigation) is not { } text) return null;
            // A normalized end can move off an empty continuation.
            return View.AnchorRange(text, first.Affinity, text == navigation ? last.Affinity : null);
        }

        private TerminalMatch NavigationRange(Location start, Location end)
        {
            if (RowCount == 0) return default;
            return new TerminalMatch(start.Row, start.Offset - starts[start.Row],
                end.Row, end.Offset - starts[end.Row]);
        }

        public TerminalMatch Match(Location start, Location end)
        {
            var match = NavigationRange(start, end);
            return View?.TextSelection(match) ?? match;
        }

        public char CharacterAt(int position)
        {
            var (row, offset) = Point(position);
            string text = View![row];
            return offset < text.Length ? text[offset] : '\n';
        }

        public string Read(int start, int count) => string.Create(count, (Document: this, Start: start),
            static (destination, state) =>
            {
                Document document = state.Document;
                if (destination.IsEmpty || document.View is null) return;
                var point = document.Point(state.Start);
                int row = point.Row, offset = point.Offset;
                while (!destination.IsEmpty && row < document.RowCount)
                {
                    ReadOnlySpan<char> content = document.View[row].AsSpan(offset);
                    int length = Math.Min(content.Length, destination.Length);
                    content[..length].CopyTo(destination);
                    destination = destination[length..];
                    if (destination.IsEmpty) break;
                    if (row + 1 < document.RowCount && !document.View.IsSoftWrapped(row))
                    {
                        destination[0] = '\n';
                        destination = destination[1..];
                    }
                    row++;
                    offset = 0;
                }
            });
    }

    private readonly record struct Endpoint(Location Position, TerminalSnapshot.WrapAffinity? Affinity = null);

    private sealed class TextRange : ITextRangeProvider
    {
        private readonly TerminalAutomationPeer peer;
        internal Endpoint First, Last;
        internal Location Start => First.Position;
        internal Location End => Last.Position;
        private TextUnit? expandedRowUnit;
        public TextRange(TerminalAutomationPeer peer, Location start, Location end)
        {
            this.peer = peer;
            First = new(start);
            Last = new(end);
        }

        internal void Collapse(Location boundary)
        {
            First = Last = new(boundary);
            expandedRowUnit = null;
        }

        public ITextRangeProvider Clone() => peer.OnUi(() =>
        {
            var clone = peer.Range(Start, End);
            clone.expandedRowUnit = expandedRowUnit;
            clone.First = First;
            clone.Last = Last;
            return clone;
        });
        public bool Compare(ITextRangeProvider range) => peer.OnUi(() =>
            range is TextRange other && other.peer == peer && other.Start == Start && other.End == End);
        public int CompareEndpoints(TextPatternRangeEndpoint endpoint, ITextRangeProvider targetRange,
            TextPatternRangeEndpoint targetEndpoint) => peer.OnUi(() =>
            Position(endpoint).CompareTo(Other(targetRange).Position(targetEndpoint)));
        public void ExpandToEnclosingUnit(TextUnit unit) => peer.OnUi(() =>
        {
            if (RowsPerUnit(unit) is int rows)
            {
                SetRowRange(unit, Start.Row / rows, rows, expand: true);
                return;
            }
            var bounds = Enclosing(Start.Offset, unit);
            First = new(bounds.Start);
            Last = new(bounds.End);
            expandedRowUnit = null;
        });
        public ITextRangeProvider? FindAttribute(int attributeId, object value, bool backward) =>
            Equals(GetAttributeValue(attributeId), value) ? Clone() : null;
        public ITextRangeProvider? FindText(string text, bool backward, bool ignoreCase) => peer.OnUi(() =>
        {
            ArgumentNullException.ThrowIfNull(text);
            if (text.Length == 0) return null;
            if (text.Length > End.Offset - Start.Offset) return null;
            var comparison = ignoreCase ? StringComparison.OrdinalIgnoreCase : StringComparison.Ordinal;
            int lastStart = End.Offset - text.Length;
            const int batchSize = 4096;
            for (int position = backward ? lastStart : Start.Offset; position >= Start.Offset && position <= lastStart;)
            {
                int first = backward ? Math.Max(Start.Offset, position - (batchSize - 1)) : position;
                int last = backward ? position : (int)Math.Min(lastStart, position + (long)batchSize - 1);
                string batch = peer.ReadText(first, last + text.Length, -1);
                int index = backward ? batch.LastIndexOf(text, comparison) : batch.IndexOf(text, comparison);
                if (index >= 0) return (ITextRangeProvider)peer.Range(first + index, first + index + text.Length);
                position = backward ? first - 1 : last + 1;
            }
            return null;
        });
        public object GetAttributeValue(int attributeId) => peer.OnUi(() =>
            attributeId == TextPatternIdentifiers.IsReadOnlyAttribute.Id ? (object)true :
            attributeId == TextPatternIdentifiers.FontNameAttribute.Id ? peer.surface.AutomationFontFamily :
            attributeId == TextPatternIdentifiers.FontSizeAttribute.Id ? peer.surface.AutomationFontPoints :
            AutomationElement.NotSupported);
        public double[] GetBoundingRectangles() => peer.OnUi(() =>
            peer.surface.TextRectangles(peer.document.Match(Start, End)));
        public IRawElementProviderSimple GetEnclosingElement() => peer.OnUi(() => peer.ProviderFromPeer(peer));
        public string GetText(int maxLength) => peer.OnUi(() => peer.ReadText(Start.Offset, End.Offset, maxLength));
        public int Move(TextUnit unit, int count) => peer.OnUi(() =>
        {
            if (count == 0) return 0;
            if (RowsPerUnit(unit) is int rows)
            {
                bool expand = expandedRowUnit == unit || Start != End;
                if (!expand && unit == TextUnit.Page)
                {
                    var insertion = Start;
                    int moved = MoveRowBoundary(ref insertion, rows, count);
                    if (moved != 0) Collapse(insertion);
                    return moved;
                }
                int from = Start.Row / rows;
                int last = Math.Max(0, peer.document.RowCount - 1) / rows;
                int target = (int)Math.Clamp((long)from + count, 0, last);
                if (target == from) return 0;
                SetRowRange(unit, target, rows, expand);
                return target - from;
            }
            bool empty = Start == End;
            var first = empty ? Start : Enclosing(Start.Offset, unit).Start;
            int actual = MovePoint(ref first, unit, count, allowDocumentEnd: empty);
            if (actual == 0) return 0;
            First = new(first);
            Last = empty ? First : new(Enclosing(first.Offset, unit).End);
            expandedRowUnit = null;
            return actual;
        });
        public int MoveEndpointByUnit(TextPatternRangeEndpoint endpoint, TextUnit unit, int count) => peer.OnUi(() =>
        {
            var position = Position(endpoint);
            int actual = RowsPerUnit(unit) is int rows
                ? MoveRowBoundary(ref position, rows, count)
                : MovePoint(ref position, unit, count, textEnd: endpoint == TextPatternRangeEndpoint.End);
            if (actual != 0) Set(endpoint, new(position));
            return actual;
        });
        public void MoveEndpointByRange(TextPatternRangeEndpoint endpoint, ITextRangeProvider targetRange,
            TextPatternRangeEndpoint targetEndpoint) => peer.OnUi(() => Set(endpoint, Other(targetRange).Anchor(targetEndpoint)));
        public void Select() => peer.OnUi(() =>
        {
            peer.surface.SetAutomationSelection(peer.document.Selection(First, Last));
            peer.SelectionChanged();
        });
        public void AddToSelection() => Select();
        public void RemoveFromSelection() => peer.OnUi(() =>
        {
            peer.surface.AutomationSelect(null);
            peer.SelectionChanged();
        });
        public void ScrollIntoView(bool alignToTop) => peer.OnUi(() =>
            peer.surface.ScrollTextRange(peer.document.Match(Start, End), alignToTop));
        public IRawElementProviderSimple[] GetChildren() => [];

        private void SetRowRange(TextUnit unit, int index, int rows, bool expand)
        {
            int row = index * rows;
            First = new(peer.document.At(row, 0));
            Last = expand ? new(peer.document.At(row + rows, 0)) : First;
            // A final empty line or page has coincident endpoints even when expanded.
            expandedRowUnit = expand ? unit : null;
        }

        private int? RowsPerUnit(TextUnit unit) => unit switch
        {
            TextUnit.Line => 1,
            TextUnit.Page => peer.surface.PageRowCount,
            _ => null,
        };

        private int MoveRowBoundary(ref Location point, int rows, int count)
        {
            var document = peer.document;
            if (document.RowCount == 0 || count == 0) return 0;
            int from = point.Row / rows;
            if (count < 0 && point != document.At(from * rows, 0)) from++;
            int last = (document.RowCount - 1) / rows;
            if (document.At(last * rows, 0) != document.Bounds.End) last++;
            int target = (int)Math.Clamp((long)from + count, 0, last);
            var next = document.At(target * rows, 0);
            if (next == point) return 0;
            point = next;
            return target - from;
        }

        private Location Position(TextPatternRangeEndpoint endpoint) => endpoint == TextPatternRangeEndpoint.Start ? Start : End;
        private TextRange Other(ITextRangeProvider range) => range is TextRange other && other.peer == peer
            ? other : throw new ArgumentException("Text ranges belong to different terminals.", nameof(range));
        internal Endpoint Anchor(TextPatternRangeEndpoint endpoint)
        {
            bool end = endpoint == TextPatternRangeEndpoint.End;
            var anchor = end ? Last : First;
            var document = peer.document;
            if (anchor.Affinity != null || document.RowCount == 0) return anchor;
            var point = anchor.Position;
            int offset = point.Offset - document.Offset(point.Row, 0);
            return new(point, document.View!.AffinityAt(point.Row, offset, end && Start != End));
        }
        private void Set(TextPatternRangeEndpoint endpoint, Endpoint value)
        {
            expandedRowUnit = null;
            if (endpoint == TextPatternRangeEndpoint.Start)
            {
                First = value;
                if (End.CompareTo(Start) < 0) Last = value;
            }
            else
            {
                Last = value;
                if (Start.CompareTo(End) > 0) First = value;
            }
        }

        private (Location Start, Location End) Enclosing(int point, TextUnit unit)
        {
            if (UsesDocumentBounds(unit)) return peer.document.Bounds;
            if (peer.document.Length == 0) return (Start, Start);
            var (left, right) = TextSpan(Math.Min(point, peer.document.Length - 1), unit);
            var start = peer.document.At(left);
            return (start, peer.document.TextEnd(start, right));
        }

        private (int Start, int End) TextSpan(int point, TextUnit unit)
        {
            if (unit == TextUnit.Paragraph)
            {
                int first = point, last = point;
                while (first > 0 && peer.document.CharacterAt(first - 1) != '\n') first--;
                while (last < peer.document.Length && peer.document.CharacterAt(last++) != '\n') { }
                return (first, last);
            }
            if (unit == TextUnit.Word)
            {
                bool white = char.IsWhiteSpace(peer.document.CharacterAt(point));
                int first = point, last = point + 1;
                while (first > 0 && char.IsWhiteSpace(peer.document.CharacterAt(first - 1)) == white) first--;
                while (last < peer.document.Length && char.IsWhiteSpace(peer.document.CharacterAt(last)) == white) last++;
                return (first, last);
            }
            var (row, offset) = peer.document.Point(point);
            var (start, spanEnd) = peer.document.View!.StoredSpanAt(row, offset);
            int absolute = peer.document.Offset(row, start);
            return spanEnd == start ? (absolute, absolute + 1) : (absolute, peer.document.Offset(row, spanEnd));
        }

        private static bool UsesDocumentBounds(TextUnit unit) => unit is TextUnit.Document or TextUnit.Format;

        private int MovePoint(ref Location position, TextUnit unit, int count, bool allowDocumentEnd = true,
            bool textEnd = false)
        {
            if (count == 0) return 0;
            if (UsesDocumentBounds(unit))
            {
                var (first, last) = peer.document.Bounds;
                var target = count > 0 ? last : first;
                if (!allowDocumentEnd || position == target) return 0;
                position = target;
                return Math.Sign(count);
            }
            int point = position.Offset;
            int actual = 0;
            int direction = Math.Sign(count);
            for (long remaining = Math.Abs((long)count); remaining > 0; remaining--)
            {
                int previous = point;
                if (direction > 0)
                {
                    if (point >= peer.document.Length) break;
                    int next = Enclosing(point, unit).End.Offset;
                    if (!allowDocumentEnd && next == peer.document.Length) break;
                    point = next;
                }
                else
                {
                    if (point <= 0) break;
                    point = Enclosing(point - 1, unit).Start.Offset;
                }
                if (point == previous) break;
                actual += direction;
            }
            if (actual != 0)
                position = textEnd && point >= Start.Offset
                    ? peer.document.TextEnd(Start, point) : peer.document.At(point);
            return actual;
        }
    }
}
