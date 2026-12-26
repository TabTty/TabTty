using System.Globalization;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using System.Windows.Automation.Peers;
using TabTty.Core;

namespace TabTty.App;

internal static class TerminalMouseButtons
{
    internal const int Left = 0, Middle = 1, Right = 2;

    internal static string Label(int button) => App.Text(button switch
    {
        Left => "MouseButtonLeft",
        Middle => "MouseButtonMiddle",
        Right => "MouseButtonRight",
        _ => throw new ArgumentOutOfRangeException(nameof(button))
    });
}

internal sealed partial class TerminalSurface : FrameworkElement
{
    private FontFamily font = new("Consolas");
    private readonly Dictionary<uint, Brush> brushes = [];
    private readonly Dictionary<(string Text, uint Color, TerminalStyleFlags Style), GlyphEntry> glyphs = [];
    private Dictionary<Point, TranslateTransform> cellTranslations = [];
    private readonly ResourceReservation translationMemory = ApplicationResources.LayoutCache.Reserve(0);
    private readonly ResourceReservation brushMemory = ApplicationResources.LayoutCache.Reserve(0);
    private TerminalSnapshot? snapshot;
    private long snapshotVersion;
    private long renderedSnapshotVersion = -1;
    private TerminalMatch? search;
    private IReadOnlyList<TerminalMatch> searchMatches = [];
    private IReadOnlyDictionary<int, ReadOnlyMemory<TerminalHighlightSpan>> highlights = new Dictionary<int, ReadOnlyMemory<TerminalHighlightSpan>>();
    private DragAnchor? dragStart;
    private bool connected;
    private bool mouseSnapshotCurrent = true;
    private bool sendMouseToHost = true;
    private bool remoteGesture => remoteButtons.Count != 0;
    private readonly List<int> remoteButtons = [];
    private bool movingHost;
    private bool captureLostDuringMove;
    private int gestureGeneration;
    private (int Button, int Column, int Row)? lastMouseCell;
    private bool suppressContext;
    private double cellWidth;
    private double rowHeight;
    private double dpi;
    private string composition = "";
    private TextComposition? activeComposition;
    internal bool HasComposition => activeComposition is not null;
    private TextComposition? discardedComposition;
    private bool imeCleanupScheduled;
    // The default WPF text store is shared by the UI thread. Its result can
    // arrive as a new, result-only composition on the pane taking focus.
    [ThreadStatic] private static TextComposition? terminatingComposition;
    private readonly TextBox imeInput;
    private readonly VisualCollection visuals;
    private readonly DispatcherTimer blink;
    private bool presentationEnabled = true;
    private bool cursorOn = true;
    private double fontSize = App.DefaultTerminalFontSize * 96 / 72;
    private const double HorizontalInset = 4;
    // A null row targets the bottom. Keep explicit navigation distinct from output following.
    private readonly record struct VerticalScroll(int? Row, bool Automatic);
    private VerticalScroll? pendingScroll;
    private readonly TranslateTransform viewportTranslation = new();
    private readonly RectangleGeometry viewportClip = new();

    public ScrollViewer Scroller { get; }
    internal TerminalSnapshot? Snapshot => snapshot;
    private bool waitingForRestore;
    internal bool IsCurrentSnapshotRendered => !waitingForRestore && snapshot is not null && snapshotVersion == renderedSnapshotVersion;
    internal void WaitForRestoredSnapshot() => waitingForRestore = true;
    internal void CancelRestoreWait()
    {
        if (!waitingForRestore) return;
        waitingForRestore = false;
        InvalidateVisual();
    }
    internal event Action? ViewportRendered;
    internal Action? DrawingStarted { get; set; }
    internal TerminalSnapshot.AnchoredRange? SelectionAnchor { get; private set; }
    internal TerminalMatch? Selection => SelectionAnchor?.Match;
    internal string AutomationFontFamily => font.Source;
    internal double AutomationFontPoints => fontSize * 72 / 96;
    public bool UsesFontFallback { get; private set; }
    public bool IsPresentationActive => presentationEnabled && IsVisible;
    public event Action? PresentationChanged;
    internal event Action? InputAvailabilityChanged;
    public event Action<bool>? ViewportChanged;
    public event Action<TerminalMouseInput>? MouseInput;
    private long mouseCapture;
    internal long ActiveMouseCapture { get; private set; }
    public event Action<long>? RemoteGestureStarted;
    public event Action<long>? RemoteGestureEnded;
    public event Action<long>? RemoteCaptureLost;
    public event Action? RemoteCaptureFailed;
    public double VerticalOffset => Scroller.VerticalOffset - viewportTranslation.Y;
    public double ExtentHeight => Scroller.ExtentHeight;
    public double ViewportHeight => Scroller.ViewportHeight;
    private bool FollowsEnd => AtEnd(Scroller.VerticalOffset, Scroller.ScrollableHeight);
    // A null anchor follows live output. A requested row belongs to the most
    // recent snapshot, even while WPF is still showing an earlier offset.
    internal int? HistoryAnchor => pendingScroll is { } request ? request.Row :
        FollowsEnd ? null : VisibleRows().First;

    public TerminalSurface()
    {
        Focusable = true;
        KeyboardNavigation.SetIsTabStop(this, false);
        ClipToBounds = true;
        imeInput = new TextBox
        {
            Background = Brushes.Transparent, Foreground = Brushes.Transparent, BorderThickness = new Thickness(0),
            Padding = new Thickness(0), FontFamily = font, FontSize = fontSize, IsUndoEnabled = false,
            IsHitTestVisible = false, Opacity = 0.01,
        };
        // Let Windows translate these keys into text instead of the TextBox inserting a space directly.
        imeInput.InputBindings.Add(new KeyBinding(ApplicationCommands.NotACommand, Key.Space, ModifierKeys.None));
        imeInput.InputBindings.Add(new KeyBinding(ApplicationCommands.NotACommand, Key.Space, ModifierKeys.Shift));
        visuals = new VisualCollection(this) { imeInput, rowLayer, cursorLayer };
        uint blinkTime = GetCaretBlinkTime();
        blink = new DispatcherTimer(DispatcherPriority.Render, Dispatcher)
        {
            Interval = TimeSpan.FromMilliseconds(blinkTime is 0 or uint.MaxValue ? 530 : Math.Clamp(blinkTime, 50, 5000)),
        };
        blink.Tick += (_, _) => { cursorOn = !cursorOn; InvalidateVisual(); };
        void UpdateBlink()
        {
            bool enabled = blinkTime is not (0 or uint.MaxValue) && connected && IsPresentationActive &&
                IsKeyboardFocusWithin && !HasComposition && snapshot is { CursorVisible: true, CursorBlink: true };
            if (enabled && !blink.IsEnabled) blink.Start();
            if (!enabled) blink.Stop();
            cursorOn = true;
        }
        IsVisibleChanged += (_, _) => UpdatePresentation();
        IsKeyboardFocusWithinChanged += (_, _) => UpdateBlink();
        updateBlink = UpdateBlink;
        PreviewMouseDown += (_, e) =>
        {
            if (e.ChangedButton == MouseButton.Right) suppressContext = false;
            if (dragStart is not null || !CanReportMouse) return;
            Point point = e.GetPosition(this);
            if (!remoteGesture && !IsActiveScreenPoint(point)) return;
            int button = Button(e.ChangedButton);
            if (button < 0) return;
            if (e.ChangedButton == MouseButton.Right) suppressContext = true;
            Focus();
            if (!remoteGesture && !CaptureMouse())
            {
                e.Handled = true;
                RemoteCaptureFailed?.Invoke();
                return;
            }
            if (remoteButtons.Contains(button)) return;
            if (!remoteGesture)
            {
                ActiveMouseCapture = ++mouseCapture;
                RemoteGestureStarted?.Invoke(ActiveMouseCapture);
            }
            remoteButtons.Add(button);
            gestureGeneration = snapshot!.Mouse.Generation;
            lastMouseCell = null;
            ReportMouse(point, button, release: false, motion: false);
            e.Handled = true;
        };
        PreviewMouseUp += (_, e) =>
        {
            int button = Button(e.ChangedButton);
            if (!remoteButtons.Remove(button)) return;
            if (snapshot?.Mouse.Generation == gestureGeneration)
                ReportMouse(e.GetPosition(this), button, release: true, motion: false);
            if (!remoteGesture)
            {
                EndMouseRoute();
                if (IsMouseCaptured) ReleaseMouseCapture();
            }
            e.Handled = true;
        };
        LostMouseCapture += (_, _) =>
        {
            dragStart = null;
            if (movingHost)
            {
                captureLostDuringMove |= remoteGesture;
                return;
            }
            CancelRemoteGesture(notify: true);
        };
        ContextMenuOpening += (_, e) =>
        {
            if (e.CursorLeft < 0 || !suppressContext) return;
            e.Handled = true;
            suppressContext = false;
        };
        InputMethod.SetIsInputMethodEnabled(this, true);
        Scroller = new ScrollViewer
        {
            Content = this,
            Background = Brushes.Black,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            Focusable = false,
        };
        RenderTransform = viewportTranslation;
        double viewportRowHeight = 0;
        Scroller.ScrollChanged += (_, change) =>
        {
            // The IME text box has a nested ScrollViewer. Its routed size
            // changes say nothing about whether the terminal follows output.
            if (change.OriginalSource != Scroller) return;
            double oldHeight = viewportRowHeight;
            bool rowHeightChanged = oldHeight > 0 && oldHeight != rowHeight;
            viewportRowHeight = rowHeight;
            double oldOffset = change.VerticalOffset - change.VerticalChange;
            bool wasFollowing = AtEnd(oldOffset,
                Math.Max(0, change.ExtentHeight - change.ExtentHeightChange -
                    (change.ViewportHeight - change.ViewportHeightChange)));
            // The same pixel offset can point at another line after zoom.
            // A shorter extent can also clamp the old offset before this event.
            bool restoreRow = rowHeightChanged && !wasFollowing && pendingScroll is null;
            if (restoreRow)
                RequestScroll((int)Math.Floor(oldOffset / oldHeight + 1e-8), automatic: true);
            else if (wasFollowing && (change.ExtentHeightChange != 0 || change.ViewportHeightChange != 0) &&
                !FollowsEnd && pendingScroll is null)
                RequestScroll(null, automatic: true);
            UpdateViewport();
            InvalidateVisual();
            if (change.VerticalChange != 0 && !restoreRow)
            {
                bool automatic = pendingScroll is { Automatic: true } request && AtScrollTarget(request.Row);
                pendingScroll = null;
                ViewportChanged?.Invoke(automatic);
            }
            else if (change.ViewportHeightChange != 0)
                ViewportChanged?.Invoke(false);
            else if (rowHeightChanged)
                ViewportChanged?.Invoke(true);
        };
        TextCompositionManager.AddPreviewTextInputStartHandler(this, (_, e) =>
        {
            if (e.TextComposition.AutoComplete == TextCompositionAutoComplete.Off) ShowComposition(e);
        });
        TextCompositionManager.AddPreviewTextInputUpdateHandler(this, (_, e) => ShowComposition(e));
        TextCompositionManager.AddPreviewTextInputHandler(this, (_, e) =>
        {
            if (ReferenceEquals(discardedComposition, e.TextComposition) ||
                terminatingComposition is { } terminating && terminating.GetType() == e.TextComposition.GetType())
            {
                e.Handled = true;
            }
            ClearComposition();
        });
        imeInput.TextChanged += (_, _) => ScheduleImeCleanup();
        IsKeyboardFocusWithinChanged += (_, _) =>
        {
            InvalidateVisual();
        };
        PreviewLostKeyboardFocus += (_, e) =>
        {
            if (e.NewFocus is DependencyObject next &&
                (MainWindow.Ancestor<TerminalSurface>(next) is { } pane && pane != this ||
                    next is TabItem { IsSelected: false })) CancelComposition();
        };
    }

    public void SetPresentationEnabled(bool value)
    {
        if (presentationEnabled == value) return;
        presentationEnabled = value;
        UpdatePresentation();
    }

    private void UpdatePresentation()
    {
        waitingForRestore = false;
        updateBlink();
        if (IsPresentationActive) InvalidateVisual();
        else
        {
            ClearRowDrawings();
            ClearGlyphs();
            cellTranslations = [];
            translationMemory.Resize(0);
            brushes.Clear();
            brushMemory.Resize(0);
        }
        PresentationChanged?.Invoke();
    }

    public void SetSnapshot(TerminalSnapshot value)
    {
        waitingForRestore = false;
        if (snapshot is { } prior && (value.IsAlternateScreen != prior.IsAlternateScreen ||
            value.Columns != prior.Columns || value.ScreenRows != prior.ScreenRows)) ClearRowDrawings();
        if (remoteGesture && value.Mouse.Generation != gestureGeneration) CancelRemoteGesture(notify: true);
        var previousSelection = Selection;
        SelectionAnchor = SelectionAnchor is { } selected && snapshot is { } old
            ? value.MapNavigationRangeFrom(old, selected) : null;
        if (dragStart is { } start && snapshot is { } previous && !ReferenceEquals(previous, value))
        {
            dragStart = MapDragStart(previous, value, start, previousSelection, Selection);
            if (dragStart == null)
            {
                SelectionAnchor = null;
                if (IsMouseCaptured) ReleaseMouseCapture();
            }
        }
        if (!ReferenceEquals(snapshot, value)) snapshotVersion++;
        snapshot = value;
        mouseSnapshotCurrent = true;
        if (UIElementAutomationPeer.FromElement(this) is TerminalAutomationPeer automation) automation.SetDocument(value);
        updateBlink();
        InvalidateMeasure();
        InvalidateVisual();
    }

    public void UpdateSnapshotPosition(TerminalSnapshot value)
    {
        // A native ScrollViewer command can supersede a row request without
        // exposing its destination. Resolve an outstanding arrange against the
        // previous snapshot, even when the surface has yet to paint it.
        if (snapshot is not null && Scroller.IsMeasureValid && !Scroller.IsArrangeValid)
            Scroller.UpdateLayout();
        int previousCount = snapshot?.Count ?? 0;
        var row = HistoryAnchor;
        bool automatic = pendingScroll?.Automatic ?? true;
        int? anchor = row is int first && snapshot is { } previous ? value.MapViewportRowFrom(previous, first) : null;
        SetSnapshot(value);
        if (row is null && value.Count != previousCount)
            RequestScroll(null, automatic);
        else if (anchor is { } mapped && mapped != row)
            RequestScroll(mapped, automatic);
    }

    public void BeginHostMove()
    {
        captureLostDuringMove = false;
        movingHost = true;
    }

    public bool EndHostMove()
    {
        movingHost = false;
        if (!remoteGesture) return false;
        // A physical release delivered during the move is already reflected in
        // remoteButtons. Button state alone cannot bridge a gap in capture.
        if (!captureLostDuringMove && IsMouseCaptured && IsVisible && PresentationSource.FromVisual(this) is not null)
            return false;
        CancelRemoteGesture(notify: true);
        return true;
    }

    public void CancelRemoteGesture(bool notify = false)
    {
        if (!remoteGesture) return;
        remoteButtons.Clear();
        if (IsMouseCaptured) ReleaseMouseCapture();
        if (notify) RemoteCaptureLost?.Invoke(ActiveMouseCapture);
        EndMouseRoute();
    }

    private void EndMouseRoute()
    {
        long capture = ActiveMouseCapture;
        ActiveMouseCapture = 0;
        if (capture != 0) RemoteGestureEnded?.Invoke(capture);
    }

    protected override int VisualChildrenCount => visuals.Count;
    protected override Visual GetVisualChild(int index) => visuals[index];
    public new bool Focus() => imeInput.Focus();
    protected override AutomationPeer OnCreateAutomationPeer() => new TerminalAutomationPeer(this);

    internal void AutomationSelect(TerminalMatch? range) =>
        SetAutomationSelection(range is { } match && snapshot?.TextSelection(match) is { } text
            ? snapshot.AnchorRange(text) : null);

    internal void SetAutomationSelection(TerminalSnapshot.AnchoredRange? range)
    {
        SelectionAnchor = range;
        InvalidateVisual();
    }

    internal void ScrollTextRange(TerminalMatch range, bool top)
    {
        UpdateMetrics();
        int lastCoveredRow = range.EndRow > range.StartRow && range.EndOffset == 0 ? range.EndRow - 1 : range.EndRow;
        int row = top ? range.StartRow : lastCoveredRow + 1;
        RequestScroll(top ? row : row - VisibleRowCount);
        if (snapshot is { } view)
        {
            while (range.EndRow > range.StartRow && range.EndOffset == 0)
                range = range with { EndRow = range.EndRow - 1, EndOffset = view[range.EndRow - 1].Length };
        }
        RevealHorizontal(range, backwards: !top);
    }

    internal double[] TextRectangles(TerminalMatch range)
    {
        if (snapshot is null || range.StartRow == range.EndRow && range.StartOffset == range.EndOffset) return [];
        var result = new List<double>();
        var (first, end) = VisibleRows();
        for (int row = Math.Max(first, range.StartRow); row < Math.Min(end, range.EndRow + 1); row++)
        {
            var (start, finish) = snapshot.RowOffsets(range, row);
            if (start == finish) continue;
            var (leftColumn, rightColumn) = snapshot.ColumnRange(row, start, finish);
            Rect visible = viewportClip.Rect;
            double left = Math.Max(leftColumn * cellWidth + HorizontalInset, visible.Left);
            double right = Math.Min(rightColumn * cellWidth + HorizontalInset, visible.Right);
            if (left >= right) continue;
            var a = PointToScreen(new Point(left, Math.Max(row * rowHeight, visible.Top)));
            var b = PointToScreen(new Point(right, Math.Min((row + 1) * rowHeight, visible.Bottom)));
            result.AddRange([a.X, a.Y, b.X - a.X, b.Y - a.Y]);
        }
        return result.ToArray();
    }

    internal (int Row, int Offset) TextBoundary(Point point)
    {
        UpdateMetrics();
        if (snapshot is not { Count: > 0 }) return (0, 0);
        var boundary = Boundary(point);
        return (boundary.Row, boundary.Leading);
    }

    public void ConfigureFont(string family, double points)
    {
        string actual = FontCatalog.Resolve(family);
        UsesFontFallback = !string.Equals(actual, family, StringComparison.OrdinalIgnoreCase);
        font = new FontFamily(actual);
        fontSize = points * 96 / 72;
        imeInput.FontFamily = font;
        imeInput.FontSize = fontSize;
        dpi = 0;
        InvalidateMeasure();
        InvalidateVisual();
    }

    public void SetConnected(bool value)
    {
        bool changed = connected != value;
        connected = value;
        updateBlink();
        if (!value) CancelComposition();
        if (!value) CancelRemoteGesture(notify: true);
        InvalidateVisual();
        if (changed) InputAvailabilityChanged?.Invoke();
    }

    internal void ResetMouseTracking() => mouseSnapshotCurrent = false;

    internal void SetMouseRouting(bool sendToHost)
    {
        sendMouseToHost = sendToHost;
        lastMouseCell = null;
        // Presses already sent retain their matching physical releases.
    }

    public void SetSearch(TerminalMatch? value, IReadOnlyList<TerminalMatch> matches, bool scroll, bool backwards = false)
    {
        search = value;
        searchMatches = matches;
        if (scroll && value is { } current)
        {
            var (first, _) = SearchRows();
            if (current.EndRow - current.StartRow + 1 > VisibleRowCount)
                RequestScroll(backwards ? current.EndRow + 1 - VisibleRowCount : current.StartRow);
            else if (current.StartRow < first)
                RequestScroll(current.StartRow);
            else if (current.EndRow >= first + VisibleRowCount)
                RequestScroll(current.EndRow + 1 - VisibleRowCount);
            RevealHorizontal(current, backwards);
        }
        InvalidateVisual();
    }

    public void SetHighlights(IReadOnlyDictionary<int, ReadOnlyMemory<TerminalHighlightSpan>> value, bool repaint = true)
    {
        highlights = value;
        if (repaint) InvalidateVisual();
    }

    public (int First, int End) VisibleRows()
    {
        UpdateMetrics();
        int count = snapshot?.Count ?? 0;
        int first = Math.Clamp((int)Math.Round(VerticalOffset / rowHeight), 0, count);
        int end = Math.Min(count, first + (int)Math.Ceiling(VisibleGridHeight / rowHeight - 1e-8));
        return (first, end);
    }

    // During output following and history retention the new rows already
    // belong to the snapshot, but WPF applies the new offset during layout.
    internal (int First, int End) HighlightRows()
    {
        if (pendingScroll is not { Automatic: true } request || snapshot is null) return VisibleRows();
        UpdateMetrics();
        int bottom = Math.Max(0, snapshot.Count - VisibleRowCount);
        if (request.Row is not int first || first >= bottom) return (bottom, snapshot.Count);
        int count = (int)Math.Ceiling(ViewportHeight / rowHeight - 1e-8);
        return (first, Math.Min(snapshot.Count, first + count));
    }

    private (int First, int End) SearchRows()
    {
        // A resize can also change the scrollbars and the number of cells
        // that fit. Settle the automatic adjustment before starting or
        // revealing a search move, without forcing pending manual commands.
        if (pendingScroll is { Automatic: true }) Scroller.UpdateLayout();
        return VisibleRows();
    }

    internal TerminalSearch.Viewport SearchViewport()
    {
        var (first, end) = SearchRows();
        var (left, right) = VisibleColumns();
        return new(first, end, left, right);
    }

    internal (int First, int End) VisibleColumns()
    {
        UpdateMetrics();
        int first = (int)Math.Round(FittedOffset(Scroller.HorizontalOffset, Scroller.ScrollableWidth, cellWidth) / cellWidth);
        int columns = FittedCells(Scroller.ViewportWidth - 2 * HorizontalInset, cellWidth);
        return (first, first + columns);
    }

    private void RevealHorizontal(TerminalMatch range, bool backwards)
    {
        if (snapshot is not { Count: > 0 } view) return;
        var (first, end) = VisibleColumns();
        int columns = end - first;
        if (columns == 0) return;
        int left = int.MaxValue, right = 0, firstCell = 0, lastCellEnd = 0;
        for (int row = range.StartRow; row <= range.EndRow; row++)
        {
            var (start, finish) = view.RowOffsets(range, row);
            var covered = view.ColumnRange(row, start, finish);
            if (covered.Start == covered.End) continue;
            if (left == int.MaxValue) firstCell = covered.Start;
            lastCellEnd = covered.End;
            left = Math.Min(left, covered.Start);
            right = Math.Max(right, covered.End);
        }
        if (left == int.MaxValue)
        {
            left = view.ColumnRange(range.StartRow, range.StartOffset, range.StartOffset).Start;
            right = left + 1;
        }
        int desired = right - left > columns ? backwards ? lastCellEnd - columns : firstCell
            : left < first ? left : right > end ? right - columns : first;
        if (desired != first) Scroller.ScrollToHorizontalOffset(Math.Max(0, desired) * cellWidth);
    }

    protected override Size ArrangeOverride(Size finalSize)
    {
        UpdateMetrics();
        imeInput.Arrange(CellRect(snapshot?.CursorRow ?? 0, snapshot?.CursorColumn ?? 0, 1));
        UpdateViewport();
        return finalSize;
    }

    private static int FittedCells(double available, double cellSize) =>
        (int)Math.Max(0, Math.Floor(available / cellSize + 1e-8));

    private int VisibleRowCount => FittedCells(ViewportHeight, rowHeight);
    internal int PageRowCount
    {
        get
        {
            UpdateMetrics();
            return Math.Max(1, VisibleRowCount);
        }
    }

    // Leave the fractional height black at the end. In history it can show part of the next row.
    private double VisibleGridHeight => FollowsEnd ? VisibleRowCount * rowHeight : ViewportHeight;
    private static bool AtEnd(double offset, double limit) => offset >= limit - 0.01;

    private void UpdateViewport()
    {
        int columns = FittedCells(Scroller.ViewportWidth - 2 * HorizontalInset, cellWidth);
        double y = FittedOffset(Scroller.VerticalOffset, Scroller.ScrollableHeight, rowHeight);
        double x = FittedOffset(Scroller.HorizontalOffset, Scroller.ScrollableWidth, cellWidth);
        viewportTranslation.X = Scroller.HorizontalOffset - x;
        viewportTranslation.Y = Scroller.VerticalOffset - y;
        viewportClip.Rect = new Rect(HorizontalInset + x, y, columns * cellWidth, VisibleGridHeight);
        Clip = viewportClip;
    }

    private static double FittedOffset(double offset, double limit, double cellSize)
    {
        double units = offset / cellSize;
        return (AtEnd(offset, limit) ? Math.Ceiling(units - 1e-8) : Math.Floor(units + 1e-8)) * cellSize;
    }

    public (int Columns, int Rows) ViewportGrid(double width, double height)
    {
        UpdateMetrics();
        return (Math.Clamp(FittedCells(width - 2 * HorizontalInset, cellWidth), 2, 1024),
            Math.Clamp(FittedCells(height, rowHeight), 1, 512));
    }

    public Size PaneMinimum()
    {
        UpdateMetrics();
        return new Size(Math.Max(160, cellWidth * 2 + HorizontalInset * 2) + SystemParameters.VerticalScrollBarWidth,
            Math.Max(96, rowHeight) + SystemParameters.HorizontalScrollBarHeight);
    }

    public void RevealCursor()
    {
        if (snapshot is not { } view) return;
        UpdateMetrics();
        var (first, _) = VisibleRows();
        if (view.CursorRow < first) RequestScroll(view.CursorRow);
        else if (view.CursorRow >= first + VisibleRowCount)
            RequestScroll(view.CursorRow + 1 - VisibleRowCount);
        int firstColumn = (int)Math.Round((Scroller.HorizontalOffset - viewportTranslation.X) / cellWidth);
        int columns = FittedCells(Scroller.ViewportWidth - 2 * HorizontalInset, cellWidth);
        if (view.CursorColumn < firstColumn) Scroller.ScrollToHorizontalOffset(view.CursorColumn * cellWidth);
        else if (view.CursorColumn >= firstColumn + columns)
            Scroller.ScrollToHorizontalOffset((view.CursorColumn + 1 - columns) * cellWidth);
    }

    public void ScrollToEnd() => RequestScroll(null);
    internal void ScrollToRow(int row) => RequestScroll(row);

    private bool AtScrollTarget(int? row) =>
        Math.Abs(Scroller.VerticalOffset - Math.Min(row * rowHeight ?? double.PositiveInfinity,
            Scroller.ScrollableHeight)) < 0.01;

    private void RequestScroll(int? row, bool automatic = false)
    {
        UpdateMetrics();
        if (row < 0) row = 0;
        // WPF raises no vertical change for an already aligned range. Still enqueue
        // the command to supersede earlier requests, even when it needs no tracking.
        pendingScroll = snapshot is { } view && Math.Abs(ExtentHeight - view.Count * rowHeight) < 0.01 &&
            AtScrollTarget(row) ? null : new(row, automatic);
        if (row is int first) Scroller.ScrollToVerticalOffset(first * rowHeight);
        else Scroller.ScrollToBottom();
    }

    internal void EnableReadOnlyCopy()
    {
        imeInput.IsReadOnly = true;
        KeyboardNavigation.SetIsTabStop(this, true);
        InputBindings.Add(new KeyBinding(ApplicationCommands.Copy, Key.C, ModifierKeys.Control));
        // Keyboard focus can be on the IME text box. Use the terminal selection
        // before the text box handles the routed command.
        CommandManager.AddPreviewCanExecuteHandler(this, (_, e) =>
        {
            if (e.Command != ApplicationCommands.Copy) return;
            e.CanExecute = Selection is { } range &&
                (range.StartRow != range.EndRow || range.StartOffset != range.EndOffset);
            e.Handled = true;
        });
        CommandManager.AddPreviewExecutedHandler(this, (_, e) =>
        {
            if (e.Command != ApplicationCommands.Copy) return;
            Copy();
            e.Handled = true;
        });
        ContextMenu = new ContextMenu();
        ContextMenu.Items.Add(new MenuItem
        {
            Header = App.Text("Copy"), Command = ApplicationCommands.Copy, CommandTarget = this
        });
    }

    internal Action<string> CopyTarget { get; set; } = Clipboard.SetText;

    public void Copy()
    {
        if (snapshot is null || Selection is not { } range) return;
        var text = new StringBuilder();
        for (int row = range.StartRow; row <= range.EndRow; row++)
        {
            var (first, end) = snapshot.RowOffsets(range, row);
            text.Append(snapshot[row].AsSpan(first, end - first));
            if (row < range.EndRow && !snapshot.IsSoftWrapped(row)) text.AppendLine();
        }
        if (text.Length > 0)
        {
            try { CopyTarget(text.ToString()); }
            catch (ExternalException) { }
        }
    }

    protected override Size MeasureOverride(Size availableSize)
    {
        UpdateMetrics();
        imeInput.Measure(new Size(cellWidth, rowHeight));
        int count = Math.Max(1, Math.Max(snapshot?.Count ?? 0, (snapshot?.CursorRow ?? 0) + 1));
        return new Size((snapshot?.Columns ?? 80) * cellWidth + HorizontalInset * 2, count * rowHeight);
    }

    protected override void OnDpiChanged(DpiScale oldDpi, DpiScale newDpi)
    {
        base.OnDpiChanged(oldDpi, newDpi);
        dpi = 0;
        InvalidateMeasure();
        InvalidateVisual();
    }

    protected override void OnRender(DrawingContext drawing)
    {
        base.OnRender(drawing);
        if (!presentationEnabled) return;
        drawing.DrawRectangle(Brushes.Black, null, new Rect(RenderSize));
        if (snapshot is null || waitingForRestore)
        {
            ClearRowDrawings();
            return;
        }
        var (first, end) = VisibleRows();
        // ScrollViewer applies a bottom request after laying out the new extent.
        // Wait for ScrollChanged instead of expanding and drawing the old range.
        if (pendingScroll is { Row: null } && (!FollowsEnd || end < snapshot.Count))
        {
            ClearLayers();
            return;
        }
        DrawingStarted?.Invoke();
        var matches = new Dictionary<int, List<TerminalMatch>>();
        foreach (TerminalMatch match in searchMatches)
        {
            for (int row = Math.Max(first, match.StartRow); row < Math.Min(end, match.EndRow + 1); row++)
            {
                if (!matches.TryGetValue(row, out var list)) matches[row] = list = [];
                list.Add(match);
            }
        }
        PrepareRows(snapshot, first, end);
        // A full screen of new output has no retained bodies to move.
        // Replace the commands in place without rebuilding the visual tree.
        bool overwrite = rowDrawings.Count == 0 && rowLayer.Children.Count == end - first;
        if (!overwrite) rowLayer.Children.Clear();
        var ascii = new FrameAsciiGlyphs(this);
        GuidelineSet? baseline = null;
        var styledCells = new List<StyledCell>();
        for (int row = first; row < end; row++)
        {
            bool cache = !matches.ContainsKey(row) &&
                !(search is { } match && row >= match.StartRow && row <= match.EndRow) &&
                !(Selection is { } selected && row >= selected.StartRow && row <= selected.EndRow);
            var identity = snapshot.DisplayIdentity(row);
            DrawingVisual body;
            if (cache && rowDrawings.TryGetValue(identity.Id, out var saved))
            {
                body = saved.Body;
            }
            else
            {
                var charge = cache ? ReserveRow(snapshot, row) : null;
                try
                {
                    // Record directly into the WPF visual, avoiding a Freezable
                    // object tree for each cell in a newly exposed row.
                    body = overwrite ? (DrawingVisual)rowLayer.Children[row - first] : new DrawingVisual();
                    using (DrawingContext context = body.RenderOpen()) DrawRow(context, row);
                    if (charge is not null)
                    {
                        // Rule style edits mutate the projected spans in place.
                        rowDrawings.Add(identity.Id, new CachedRow(identity.Revision, body, charge,
                            highlights.GetValueOrDefault(row).ToArray()));
                    }
                }
                catch { charge?.Dispose(); throw; }
            }
            body.Offset = new Vector(0, row * rowHeight);
            if (!overwrite) rowLayer.Children.Add(body);
        }

        void DrawRow(DrawingContext drawing, int row)
        {
            var rules = highlights.GetValueOrDefault(row).Span;
            matches.TryGetValue(row, out var found);
            int backgroundStart = 0, backgroundEnd = 0;
            uint runBackground = 0;
            styledCells.Clear();
            foreach (TerminalCell cell in snapshot.GetCells(row).Span)
            {
                var (foreground, background, flags, current) = ResolveStyle(row, cell, rules, found);
                if (background != runBackground || cell.Column != backgroundEnd)
                {
                    PaintBackground();
                    backgroundStart = cell.Column;
                    runBackground = background;
                }
                backgroundEnd = cell.Column + cell.Width;
                styledCells.Add(new(cell, foreground, flags, current));
            }
            PaintBackground();
            for (int i = 0; i < styledCells.Count;)
            {
                if (DrawAsciiRun(drawing, styledCells, i, ascii, ref baseline) is > 0 and var count)
                {
                    i += count;
                    continue;
                }
                var (cell, foreground, flags, current) = styledCells[i++];
                Rect rect = CellRect(0, cell.Column, cell.Width);
                if (!flags.HasFlag(TerminalStyleFlags.Conceal)) DrawGlyph(drawing, rect, cell.Text, foreground, flags);
                if (current) drawing.DrawRectangle(null, new Pen(Brushes.White, 1), rect);
            }
            if (search is { } zero && row >= zero.StartRow && row <= zero.EndRow)
            {
                var (start, finish) = snapshot.RowOffsets(zero, row);
                if (snapshot.ZeroWidthColumn(row, start, finish) is { } marker)
                {
                    double x = HorizontalInset + marker * cellWidth;
                    drawing.DrawLine(new Pen(Brushes.White, 1), new Point(x, 0), new Point(x, rowHeight));
                }
            }
            void PaintBackground()
            {
                if (runBackground != 0)
                    drawing.DrawRectangle(BrushFor(runBackground), null,
                        CellRect(0, backgroundStart, backgroundEnd - backgroundStart));
            }
        }
        using (var overlay = cursorLayer.RenderOpen()) DrawOverlay(overlay, first, end, matches);
        renderedSnapshotVersion = snapshotVersion;
        ViewportRendered?.Invoke();
    }

    private void DrawOverlay(DrawingContext drawing, int first, int end, Dictionary<int, List<TerminalMatch>> matches)
    {
        if (snapshot is null) return;
        // The cursor can be on a blank row beyond the retained text.
        TerminalCell? cursorCell = connected && snapshot.CursorRow >= first && snapshot.CursorRow < end
            ? CursorCell(snapshot.GetCells(snapshot.CursorRow).Span, snapshot.CursorColumn) : null;
        double cursorTop = snapshot.CursorRow * rowHeight;
        if (connected && composition.Length > 0 && cursorTop < viewportClip.Rect.Bottom &&
            cursorTop + rowHeight > viewportClip.Rect.Top)
        {
            Rect caret = CellRect(snapshot.CursorRow, cursorCell?.Column ?? snapshot.CursorColumn, 1);
            var text = Glyph(composition, 0xFFFFFF, TerminalStyleFlags.Underline);
            Rect overlay = new(caret.TopLeft, new Size(text.WidthIncludingTrailingWhitespace + 2, rowHeight));
            drawing.DrawRectangle(Brushes.Black, new Pen(Brushes.White, 1), overlay);
            drawing.DrawText(text, overlay.TopLeft);
        }
        else if (connected && snapshot.CursorVisible && cursorOn && snapshot.CursorRow >= first && snapshot.CursorRow < end)
        {
            matches.TryGetValue(snapshot.CursorRow, out var found);
            var (_, cursorBackground, cursorFlags, _) = cursorCell is { } under
                ? ResolveStyle(snapshot.CursorRow, under, highlights.GetValueOrDefault(snapshot.CursorRow).Span, found)
                : default;
            Rect caret = CellRect(snapshot.CursorRow, cursorCell?.Column ?? snapshot.CursorColumn, cursorCell?.Width ?? 1);
            uint cursor = ContrastCursor(cursorBackground);
            if (IsKeyboardFocusWithin)
            {
                Rect shape = snapshot.CursorShape switch
                {
                    TerminalCursorShape.Underline => new Rect(caret.X, caret.Bottom - 2, caret.Width, 2),
                    TerminalCursorShape.Bar => new Rect(caret.X, caret.Y, 2, caret.Height),
                    _ => caret,
                };
                drawing.DrawRectangle(BrushFor(cursor), null, shape);
                if (snapshot.CursorShape == TerminalCursorShape.Block && cursorCell is { } cell &&
                    !cursorFlags.HasFlag(TerminalStyleFlags.Conceal))
                    DrawGlyph(drawing, caret, cell.Text, 0xFFFFFF ^ cursor, cursorFlags);
            }
            else drawing.DrawRectangle(null, new Pen(BrushFor(cursor), 1), caret);
        }
    }

    protected override void OnMouseLeftButtonDown(MouseButtonEventArgs e)
    {
        base.OnMouseLeftButtonDown(e);
        if (e.Handled || remoteGesture) return;
        Focus();
        if (snapshot is not { Count: > 0 }) return;
        BeginSelectionDrag(e.GetPosition(this));
        CaptureMouse();
        e.Handled = true;
    }

    private readonly struct PointerBoundary
    {
        public int Row { get; }
        public int Leading { get; }
        public int Trailing { get; }

        public PointerBoundary(TerminalSnapshot snapshot, int row, double column)
        {
            Row = row;
            (Leading, Trailing) = snapshot.TextBoundary(row, column);
        }

        // Empty and format-only rows have just one pointer boundary.
        public bool IsOnlyBoundary(TerminalSnapshot view) => Trailing == 0 && Leading == view[Row].Length;
    }

    private readonly record struct DragAnchor(PointerBoundary Start, TerminalMatch? FollowingBreak);

    private static DragAnchor? MapDragStart(
        TerminalSnapshot previous, TerminalSnapshot current, DragAnchor drag,
        TerminalMatch? before, TerminalMatch? after)
    {
        DragAnchor At(int row, int offset, TerminalMatch? followingBreak = null) =>
            new(new(current, row, current.ColumnRange(row, 0, offset).End), followingBreak);

        var (start, followingBreak) = drag;
        // The mapped selection verifies both ends, including a reverse drag.
        if (before is { } range)
        {
            if (after is not { } mapped) return null;
            // The first selected glyph can be on the incoming side of
            // a wrap even if the drag started at the preceding margin.
            return (start.Row, start.Leading).CompareTo((range.StartRow, range.StartOffset)) <= 0
                ? At(mapped.StartRow, mapped.StartOffset) : At(mapped.EndRow, mapped.EndOffset);
        }

        int row = start.Row;
        if (row >= previous.TextRowCount) return null;
        // A wrap can remove the original break without removing the row.
        if (followingBreak is { } original)
        {
            followingBreak = current.MapMatchFrom(previous, original);
            if (followingBreak is null) return null;
        }
        if (followingBreak is not null || start.IsOnlyBoundary(previous))
        {
            // Stay after format marks and before new text. Replacing
            // either before a selection forms leaves the point intact.
            return current.MapMatchFrom(previous, new(row, start.Leading, row, start.Leading)) is { } point
                ? At(point.StartRow, point.StartOffset, followingBreak) : null;
        }

        // With no selection, track other boundaries by neighbouring
        // glyphs, skipping format marks.
        TerminalMatch? Neighbour(int unit)
        {
            var (left, right) = previous.StoredSpanAt(row, unit);
            return current.MapMatchFrom(previous, new(row, left, row, right));
        }
        if (start.Trailing > 0 && Neighbour(start.Trailing - 1) is { } left)
            return At(left.EndRow, left.EndOffset);
        if (start.Leading < previous[row].Length && Neighbour(start.Leading) is { } right)
            return At(right.StartRow, right.StartOffset);
        return null;
    }

    private PointerBoundary SelectionBoundary(Point point)
    {
        var boundary = Boundary(point);
        // Either end can land on a paint-only row. Resolve the current
        // text end now, excluding format marks exactly at that boundary.
        if (snapshot is not { } view || boundary.Row < view.TextRowCount ||
            view.TextSelection(new(0, 0, boundary.Row, 0)) is not { } text) return boundary;
        return new(view, text.EndRow, view.Columns);
    }

    internal void BeginSelectionDrag(Point point)
    {
        var start = SelectionBoundary(point);
        int row = start.Row;
        TerminalMatch? followingBreak = row + 1 < snapshot!.TextRowCount && !snapshot.IsSoftWrapped(row) &&
            start.IsOnlyBoundary(snapshot)
            ? new(row, start.Leading, row + 1, 0) : null;
        dragStart = new(start, followingBreak);
        SelectionAnchor = null;
        InvalidateVisual();
    }

    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);
        if (CanReportMouse && dragStart is null)
        {
            Point point = e.GetPosition(this);
            if (remoteGesture || snapshot!.Mouse.Tracking == 1003 && IsActiveScreenPoint(point))
                ReportMouse(point, remoteGesture ? remoteButtons[^1] : 3, release: false, motion: true);
            return;
        }
        if (!IsMouseCaptured || !ExtendSelectionDrag(e.GetPosition(this))) return;
        Point view = e.GetPosition(Scroller);
        if (view.Y < 0) Scroller.LineUp();
        if (view.Y > ViewportHeight) Scroller.LineDown();
    }

    internal bool ExtendSelectionDrag(Point point)
    {
        if (dragStart is not { } drag || snapshot is not { Count: > 0 }) return false;
        var start = drag.Start;
        var end = SelectionBoundary(point);
        if ((end.Row, end.Leading).CompareTo((start.Row, start.Leading)) < 0) (start, end) = (end, start);
        AutomationSelect(snapshot.MouseSelection(start.Row, start.Leading, end.Row, end.Trailing));
        // The pointer can return to the start before the next snapshot.
        // Once a selection forms, the original break no longer anchors it.
        if (Selection is not null && drag.FollowingBreak is not null)
            dragStart = drag with { FollowingBreak = null };
        if (UIElementAutomationPeer.FromElement(this) is TerminalAutomationPeer automation) automation.SelectionChanged();
        return true;
    }

    protected override void OnMouseLeftButtonUp(MouseButtonEventArgs e)
    {
        base.OnMouseLeftButtonUp(e);
        if (dragStart is null) return;
        dragStart = null;
        ReleaseMouseCapture();
        e.Handled = true;
    }

    protected override void OnMouseWheel(MouseWheelEventArgs e)
    {
        Point point = e.GetPosition(this);
        if (CanReportMouse && IsActiveScreenPoint(point))
        {
            int count = Math.Max(1, Math.Abs(e.Delta) / 120);
            for (int index = 0; index < count; index++)
                ReportMouse(point, e.Delta > 0 ? 4 : 5, release: false, motion: false);
            e.Handled = true;
            return;
        }
        base.OnMouseWheel(e);
    }

    internal bool MouseTrackingRequested => connected && mouseSnapshotCurrent && snapshot is { Mouse.Tracking: > 0 };

    internal bool CanReportMouse => sendMouseToHost && MouseTrackingRequested &&
        (remoteGesture || snapshot!.IsAlternateScreen || FollowsEnd || VisibleRows().First >= snapshot.ScreenStartRow);

    private bool IsActiveScreenPoint(Point point) => snapshot is { } view && viewportClip.Rect.Contains(point) &&
        point.Y >= view.ScreenStartRow * rowHeight;

    private void ReportMouse(Point point, int button, bool release, bool motion)
    {
        if (snapshot is not { } view) return;
        UpdateMetrics();
        int column = (int)Math.Floor((point.X - HorizontalInset) / cellWidth);
        int row = (int)Math.Floor(point.Y / rowHeight) - view.ScreenStartRow;
        if (motion && lastMouseCell == (button, column, row)) return;
        lastMouseCell = (button, column, row);
        ModifierKeys current = Keyboard.Modifiers;
        TerminalModifiers modifiers = TerminalModifiers.None;
        if (current.HasFlag(ModifierKeys.Shift)) modifiers |= TerminalModifiers.Shift;
        if (current.HasFlag(ModifierKeys.Alt)) modifiers |= TerminalModifiers.Alt;
        if (current.HasFlag(ModifierKeys.Control)) modifiers |= TerminalModifiers.Control;
        MouseInput?.Invoke(new TerminalMouseInput(button, column, row, release, motion, modifiers, view.Mouse.Generation));
    }

    private static int Button(MouseButton button) => button switch
    {
        MouseButton.Left => TerminalMouseButtons.Left,
        MouseButton.Middle => TerminalMouseButtons.Middle,
        MouseButton.Right => TerminalMouseButtons.Right,
        _ => -1,
    };

    private PointerBoundary Boundary(Point point)
    {
        int row = Math.Clamp((int)Math.Floor(point.Y / rowHeight), 0, snapshot!.Count - 1);
        double column = (point.X - HorizontalInset) / cellWidth;
        return new(snapshot, row, column);
    }

    private void UpdateMetrics()
    {
        double pixels = VisualTreeHelper.GetDpi(this).PixelsPerDip;
        if (pixels == dpi) return;
        dpi = pixels;
        ClearRowDrawings();
        ClearGlyphs();
        cellTranslations = [];
        translationMemory.Resize(0);
        var measure = Glyph("M", 0xFFFFFF, 0);
        cellWidth = Math.Max(1, measure.WidthIncludingTrailingWhitespace);
        rowHeight = Math.Max(1, Math.Ceiling(measure.Height));
        asciiBaseline = measure.Baseline;
        new Typeface(font, FontStyles.Normal, FontWeights.Normal, FontStretches.Normal)
            .TryGetGlyphTypeface(out asciiFace);
    }

    private Rect CellRect(int row, int column, int width) =>
        new(HorizontalInset + column * cellWidth, row * rowHeight, width * cellWidth, rowHeight);

    private void DrawGlyph(DrawingContext drawing, Rect cell, string text, uint foreground, TerminalStyleFlags flags)
    {
        if (text == " ") return;
        var key = (text, foreground, flags);
        if (!glyphs.TryGetValue(key, out GlyphEntry? entry))
        {
            FormattedText formatted = Glyph(text, foreground, flags);
            if (!glyphs.TryGetValue(key, out entry))
            {
                drawing.PushTransform(CellTranslation(cell.TopLeft));
                drawing.DrawDrawing(BuildCellDrawing(formatted, cell.Width, cell.Height));
                drawing.Pop();
                return;
            }
        }
        bool wide = cell.Width > cellWidth;
        DrawingGroup layout = wide
            ? entry.Wide ??= BuildCellDrawing(entry.Text, cell.Width, cell.Height)
            : entry.Narrow ??= BuildCellDrawing(entry.Text, cell.Width, cell.Height);
        drawing.PushTransform(CellTranslation(cell.TopLeft));
        drawing.DrawDrawing(layout);
        drawing.Pop();
    }

    private TranslateTransform CellTranslation(Point position)
    {
        if (cellTranslations.TryGetValue(position, out var cached)) return cached;
        if (cellTranslations.Count >= 8192)
        {
            cellTranslations = [];
            translationMemory.Resize(0);
        }
        bool cache = true;
        try { translationMemory.Add(256); }
        catch (ResourceLimitException)
        {
            cellTranslations = [];
            translationMemory.Resize(0);
            cache = false;
        }
        var transform = new TranslateTransform(position.X, position.Y);
        transform.Freeze();
        if (cache) cellTranslations.Add(position, transform);
        return transform;
    }

    private static DrawingGroup BuildCellDrawing(FormattedText text, double width, double height)
    {
        var drawing = new DrawingGroup();
        using (DrawingContext context = drawing.Open())
        {
            context.PushClip(new RectangleGeometry(new Rect(0, 0, width, height)));
            double measured = text.WidthIncludingTrailingWhitespace;
            if (measured > width) context.PushTransform(new ScaleTransform(width / measured, 1));
            context.DrawText(text, new Point());
            if (measured > width) context.Pop();
            context.Pop();
        }
        drawing.Freeze();
        return drawing;
    }

    private void ClearGlyphs()
    {
        foreach (var entry in glyphs.Values) entry.Memory.Dispose();
        glyphs.Clear();
    }

    private FormattedText Glyph(string text, uint foreground, TerminalStyleFlags flags)
    {
        var key = (text, foreground, flags);
        if (glyphs.TryGetValue(key, out var cached)) return cached.Text;
        if (glyphs.Count >= 4096) ClearGlyphs();
        ResourceReservation? memory;
        try { memory = ApplicationResources.LayoutCache.Reserve(8192 + text.Length * 32L); }
        catch (ResourceLimitException)
        {
            ClearGlyphs();
            memory = null;
        }
        if (text.Length != 0 && text[0] >= 128 &&
            NativeTerminalCore.HasDrawingMark(text.EnumerateRunes().First()))
            text = "\u25CC" + text;
        var typeface = new Typeface(font, flags.HasFlag(TerminalStyleFlags.Italic) ? FontStyles.Italic : FontStyles.Normal,
            flags.HasFlag(TerminalStyleFlags.Bold) ? FontWeights.Bold : FontWeights.Normal, FontStretches.Normal);
        var glyph = new FormattedText(text, CultureInfo.InvariantCulture, FlowDirection.LeftToRight,
            typeface, fontSize, BrushFor(foreground), dpi);
        if (flags.HasFlag(TerminalStyleFlags.Underline)) glyph.SetTextDecorations(TextDecorations.Underline);
        if (flags.HasFlag(TerminalStyleFlags.Strike)) glyph.SetTextDecorations(TextDecorations.Strikethrough);
        if (memory is not null) glyphs.Add(key, new GlyphEntry(glyph, memory));
        return glyph;
    }

    private Brush BrushFor(uint color)
    {
        if (color == 0) return Brushes.Black;
        if (color == 0xFFFFFF) return Brushes.White;
        if (brushes.TryGetValue(color, out Brush? cached)) return cached;
        if (brushes.Count >= 512) { brushes.Clear(); brushMemory.Resize(0); }
        bool cache = true;
        try { brushMemory.Add(256); }
        catch (ResourceLimitException) { brushes.Clear(); brushMemory.Resize(0); cache = false; }
        var brush = new SolidColorBrush(Color.FromRgb((byte)(color >> 16), (byte)(color >> 8), (byte)color));
        brush.Freeze();
        if (cache) brushes.Add(color, brush);
        return brush;
    }

    private sealed record GlyphEntry(FormattedText Text, ResourceReservation Memory)
    {
        public AsciiGlyph Ascii { get; set; }
        public DrawingGroup? Narrow { get; set; }
        public DrawingGroup? Wide { get; set; }
    }

    private static bool Covers(TerminalMatch match, int row, TerminalCell cell) =>
        row >= match.StartRow && row <= match.EndRow &&
        (row != match.StartRow || cell.TextOffset + cell.Text.Length > match.StartOffset) &&
        (row != match.EndRow || cell.TextOffset < match.EndOffset);

    private static TerminalStyleFlags Set(TerminalStyleFlags flags, TerminalStyleFlags bit, bool enabled) =>
        enabled ? flags | bit : flags & ~bit;

    internal static uint ContrastCursor(uint rgb)
    {
        double luminance = 0.2126 * Linear(rgb >> 16) + 0.7152 * Linear(rgb >> 8) + 0.0722 * Linear(rgb);
        double adjusted = luminance + 0.05;
        return adjusted / 0.05 >= 1.05 / adjusted ? 0u : 0xFFFFFFu;

        static double Linear(uint component)
        {
            double srgb = (component & 255) / 255.0;
            return srgb <= 0.04045 ? srgb / 12.92 : Math.Pow((srgb + 0.055) / 1.055, 2.4);
        }
    }

    private void ShowComposition(TextCompositionEventArgs e)
    {
        if (ReferenceEquals(discardedComposition, e.TextComposition)) return;
        terminatingComposition = null;
        activeComposition = e.TextComposition;
        composition = e.TextComposition.CompositionText;
        updateBlink();
        InvalidateVisual();
    }

    public void CancelComposition()
    {
        if (activeComposition is not { } composing) return;
        // WPF can deliver a composition result after the focus change has finished.
        discardedComposition = composing;
        terminatingComposition = composing;
        _ = Dispatcher.BeginInvoke(DispatcherPriority.Background, new Action(() =>
        {
            if (ReferenceEquals(terminatingComposition, composing)) terminatingComposition = null;
        }));
        try { composing.Complete(); }
        catch (ArgumentException) when (ReferenceEquals(activeComposition, composing)) { }
        finally { ClearComposition(); }
    }

    private void ClearComposition()
    {
        bool wasComposing = HasComposition;
        activeComposition = null;
        composition = "";
        ScheduleImeCleanup();
        if (!wasComposing) return;
        updateBlink();
        InvalidateVisual();
    }

    private void ScheduleImeCleanup()
    {
        if (HasComposition || imeCleanupScheduled || imeInput.Text.Length == 0) return;
        // WPF replays IME edits and events as a batch. Clear the input only after it finishes.
        imeCleanupScheduled = true;
        _ = Dispatcher.BeginInvoke(DispatcherPriority.Background, new Action(() =>
        {
            imeCleanupScheduled = false;
            if (!HasComposition && imeInput.Text.Length != 0) imeInput.Clear();
        }));
    }

    private readonly Action updateBlink;

    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    [DllImport("user32.dll", ExactSpelling = true)]
    private static extern uint GetCaretBlinkTime();
}
