using System.Globalization;
using System.IO;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Windows.Threading;
using TabTty.Core;
using PasteRange = TabTty.Core.TerminalSession.PasteRange;
using static TabTty.App.App;

namespace TabTty.App;

internal sealed class BroadcastInput(App app)
{
    private readonly Dictionary<MainWindow, WindowState> windows = [];
    private readonly HashSet<Mode> draining = [];
    private Mode? global;
    private long revision;

    private sealed class WindowState
    {
        public Mode? Local;
        public long SelectionRevision = -1;
    }

    private sealed class Mode(MainWindow? window, long selectionRevision)
    {
        public MainWindow? Window { get; } = window;
        public long SelectionRevision { get; } = selectionRevision;
        public CancellationTokenSource Stop { get; } = new();
        public SemaphoreSlim Queue { get; } = new(1);
        public ResourceQuota PendingText { get; } = new(2 * 1024 * 1024);
        public int Waiting;
        public Operation? Paste;
        public Gesture? Mouse;
        public bool Locked => Paste is not null || Mouse is not null;
    }

    internal sealed record Target(TerminalTab Tab, TerminalSession Session, CancellationToken Lifetime)
    {
        public bool Ready => !Lifetime.IsCancellationRequested && Tab.InputSession == Session;
    }


    private sealed record Operation(TerminalTab Source, CancellationToken SourceLifetime, Target[] Targets)
    {
        public CancellationTokenSource Stop { get; } = new();
        public TaskCompletionSource Finished { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public CancellationToken Cancellation { get; set; }
        public bool Committed { get; set; }
    }
    internal sealed record PastePreview(IReadOnlyList<string> Targets, (int Character, int Line, bool Remember) Pacing);
    internal sealed record PasteDecision(int Character, int Line, bool Remember);
    internal enum PasteOutcome { Inactive, Stopped, Submitted }

    private sealed record MouseRoute(Mode? Mode, TerminalTab Source, CancellationToken Lifetime, long Capture);
    private readonly Dictionary<TerminalSurface, MouseRoute> mouseRoutes = [];

    private sealed record MouseFailure(Exception Error, TransportSubmission Submission, long ConfirmedBytes, bool CancelledByStop)
    {
        internal static MouseFailure From(Exception error, TerminalSession.PreparedInput? request, CancellationToken stop = default) =>
            new(error, request?.Submission ?? TransportSubmission.NotIssued, request?.DefinitePayloadBytes ?? 0,
                error is OperationCanceledException && stop.IsCancellationRequested);
    }

    private enum MouseAction { Press, Drag, Release }
    private readonly record struct MouseOperation(Target Target, int Button, MouseAction Kind);
    private readonly record struct MouseOutcome(int Attempts = 0, int Submitted = 0, ulong SentMask = 0,
        int FailureNumber = 0, MouseFailure? Failure = null, Exception? InitialRefusal = null);

    private sealed class Gesture(TerminalSurface source, TerminalTab sourceTab, long capture, Target[] targets) : IDisposable
    {
        public TerminalSurface Source { get; } = source;
        public long Capture { get; private set; } = capture;
        public TerminalTab SourceTab { get; } = sourceTab;
        public Target[] Targets { get; } = targets;
        public Dictionary<Target, ReportedMouse> Presses { get; } = targets.ToDictionary(t => t, _ => new ReportedMouse());
        public Dictionary<MouseOperation, MouseOutcome> Outcomes { get; } = [];
        public object ReportKey { get; } = new();
        public bool ReportedPending;
        public MouseOperation? Sending;
        public int SendingNumber;
        public HashSet<int> Held { get; } = [];
        public List<TerminalMouseInput> PendingReleases { get; } = [];
        public CancellationTokenSource Cancellation { get; } = new();
        public bool Cancelled => Cancellation.IsCancellationRequested;
        public CancellationTokenRegistration SourceEnded;

        public void Dispose()
        {
            SourceEnded.Dispose();
            Cancellation.Dispose();
        }

        private readonly Dictionary<int, int> attempts = [];

        public bool TryPress(TerminalSurface pane, TerminalTab tab, long nextCapture, int button)
        {
            if (Cancelled || Source != pane || SourceTab != tab) return false;
            // The pane can start another click while the previous button-up
            // is still in the send queue. Keep its place behind that release.
            if (nextCapture != Capture)
            {
                if (nextCapture < Capture || Held.Count != 0 || PendingReleases.Count == 0) return false;
                Capture = nextCapture;
            }
            return Held.Add(button);
        }

        // Assign identity before filtering targets by their individual grids.
        public int BeginPress(int button)
        {
            int number = attempts[button] = attempts.GetValueOrDefault(button) + 1;
            foreach (var target in Targets)
            {
                var press = new MouseOperation(target, button, MouseAction.Press);
                var outcome = Outcomes.GetValueOrDefault(press);
                Outcomes[press] = outcome with { Attempts = number };
            }
            return number;
        }

        public void Delivered(Target target, TerminalMouseInput actual, MouseAction action, int number)
        {
            if (action == MouseAction.Press)
            {
                var press = new MouseOperation(target, actual.Button, action);
                var outcome = Outcomes[press];
                Outcomes[press] = outcome with
                {
                    Submitted = outcome.Submitted + 1,
                    SentMask = number <= 64 ? outcome.SentMask | (1UL << (number - 1)) : outcome.SentMask
                };
            }
        }

        public void Failed(MouseOperation operation, MouseFailure failure)
        {
            bool refused = failure.Submission == TransportSubmission.NotIssued;
            Outcomes[operation] = Outcomes.GetValueOrDefault(operation) with
            {
                Failure = failure,
                FailureNumber = SendingNumber,
                InitialRefusal = refused && operation.Kind == MouseAction.Release ? failure.Error : null
            };
        }
    }

    public void Register(MainWindow window)
    {
        windows.Add(window, new WindowState { SelectionRevision = global?.SelectionRevision ?? -1 });
        window.Closed += (_, _) =>
        {
            if (windows.Remove(window, out var state) && state.Local is { } local) Stop(local);
            if (windows.Count == 0 && global is { } active) Stop(active);
            Refresh();
        };
    }

    public void ScopeChanged() { revision++; Refresh(); }

    private Mode? Active(MainWindow window) => global ?? windows.GetValueOrDefault(window)?.Local;
    internal bool HasUnfinishedOperation(TerminalTab tab) => windows.Keys.Select(Active).OfType<Mode>().Concat(draining)
        .Any(mode => mode.Paste?.Source == tab ||
            mode.Paste?.Targets.Any(target => target.Tab == tab) == true ||
            mode.Mouse is { } mouse && (mouse.SourceTab == tab || mouse.Targets.Any(target => target.Tab == tab)));
    public bool CanStart(MainWindow window) => windows.ContainsKey(window) && global is null &&
        !draining.Any(mode => mode.Window is null || mode.Window == window || app.BroadcastAcrossWindows) &&
        (app.BroadcastAcrossWindows ? windows.Values.All(state => state.Local is null) : Active(window) is null);
    public bool CanStop(MainWindow window) => Active(window) is not null ||
        app.BroadcastAcrossWindows && windows.Values.Any(state => state.Local is not null);

    public void Start(MainWindow window)
    {
        if (!CanStart(window)) return;
        var mode = new Mode(app.BroadcastAcrossWindows ? null : window, revision);
        foreach (var host in Scope(mode))
        {
            var state = windows[host];
            if (state.SelectionRevision != revision)
                foreach (var tab in host.TerminalTabs) tab.BroadcastChecked = true;
            state.SelectionRevision = revision;
        }
        if (mode.Window is null) global = mode;
        else windows[window].Local = mode;
        Refresh();
    }

    public void Stop(MainWindow window)
    {
        if (global is { } active) Stop(active);
        else if (app.BroadcastAcrossWindows)
        {
            foreach (var local in windows.Values.Select(state => state.Local).OfType<Mode>().ToArray()) Stop(local);
        }
        else if (Active(window) is { } local) Stop(local);
        Refresh();
    }

    private void Stop(Mode mode, bool reportGesture = true)
    {
        if (mode.Stop.IsCancellationRequested) return;
        if (global == mode) global = null;
        if (mode.Window is { } host && windows.TryGetValue(host, out var state) && state.Local == mode)
            state.Local = null;
        draining.Add(mode);
        Task paste = mode.Paste?.Finished.Task ?? Task.CompletedTask;
        mode.Stop.Cancel();
        if (mode.Mouse is { } gesture)
        {
            if (reportGesture && !gesture.Cancelled) ReportGestureCancellation(mode, gesture);
            gesture.Cancellation.Cancel();
            gesture.Source.CancelRemoteGesture();
            _ = FinishStoppedModeAsync(mode, Task.WhenAll(paste, CancelGestureAsync(mode, gesture)));
        }
        else _ = FinishStoppedModeAsync(mode, paste);
    }

    private async Task FinishStoppedModeAsync(Mode mode, Task cleanup)
    {
        try
        {
            await cleanup;
            await mode.Queue.WaitAsync();
            mode.Queue.Release();
        }
        finally
        {
            draining.Remove(mode);
            Refresh();
        }
    }

    public void SetAll(MainWindow window, bool value)
    {
        if (Active(window) is not { Locked: false } mode) return;
        foreach (var tab in Tabs(mode)) tab.BroadcastChecked = value;
        Refresh();
    }

    public bool CanMove(MainWindow from, MainWindow to) => from == to ||
        (windows.GetValueOrDefault(from)?.Local?.Locked != true && windows.GetValueOrDefault(to)?.Local?.Locked != true);
    public bool CanMoveToNewWindow(MainWindow from) => windows.GetValueOrDefault(from)?.Local?.Locked != true;
    public void StopPaste(MainWindow host) => Active(host)?.Paste?.Stop.Cancel();

    public string Status(MainWindow host)
    {
        if (Active(host) is not { } mode)
            return draining.Any(value => value.Window is null || value.Window == host)
                ? Text("BroadcastCleanupPending") : "";
        var checkedTabs = Tabs(mode).Where(tab => tab.BroadcastChecked).ToArray();
        int ready = checkedTabs.Count(tab => tab.InputSession is not null);
        string status = string.Format(CultureInfo.CurrentCulture, Text("BroadcastStatus"),
            Text(mode.Window is null ? "BroadcastGlobal" : "BroadcastLocal"), ready, checkedTabs.Length);
        if ((mode.Window is null) != app.BroadcastAcrossWindows)
            status += "   " + string.Format(Text("BroadcastNextScope"),
                Text(app.BroadcastAcrossWindows ? "BroadcastGlobal" : "BroadcastLocal"));
        if (ready == 0) status += "   " + Text(checkedTabs.Length == 0 ? "BroadcastNone" : "BroadcastUnready");
        if (mode.Mouse is { Cancelled: true } || mode.Paste is { Committed: true, Cancellation.IsCancellationRequested: true })
            status += "   " + Text("BroadcastCleanupPending");
        return status;
    }

    public void Refresh()
    {
        foreach (var window in windows.Keys.ToArray()) window.RefreshBroadcast();
    }

    private MainWindow[] Scope(Mode mode) => mode.Window is { } local ? [local] : [.. windows.Keys];
    private IEnumerable<TerminalTab> Tabs(Mode mode) => Scope(mode).SelectMany(window => window.TerminalTabs);
    private Target[] Recipients(Mode mode) => Tabs(mode).Where(tab => tab.BroadcastChecked)
        .Select(tab => tab.InputSession is { } session ? new Target(tab, session, tab.InputLifetime) : null)
        .OfType<Target>().ToArray();

    private async Task<bool> SendAsync(Mode mode, TerminalInput input, CancellationToken sourceLifetime)
    {
        if (mode.Paste is not null) return false;
        ResourceReservation memory;
        try { memory = mode.PendingText.Reserve(input.Text.Length * 2L); }
        catch (ResourceLimitException)
        {
            ReportQueueFull(mode, Recipients(mode));
            return false;
        }
        using (memory)
            return await DispatchAsync(mode, Recipients(mode), (target, token) => target.Session.PrepareInputAsync(input, null, token),
                origin: sourceLifetime);
    }

    public Task<PasteOutcome> PasteAsync(MainWindow host, TerminalTab source, TerminalPaste text,
        Func<PastePreview, CancellationToken, Task<PasteDecision?>> preview, PasteDecision? pacing = null,
        CancellationToken origin = default) =>
        RunPasteAsync(host, source, text, null, (_, request, token) => preview(request, token), pacing, origin);

    internal Task<PasteOutcome> PasteFromClipboardAsync(MainWindow host, TerminalTab source,
        Func<CancellationToken, Task<TerminalPaste?>> capture,
        Func<TerminalPaste, PastePreview, CancellationToken, Task<PasteDecision?>> preview, CancellationToken origin) =>
        RunPasteAsync(host, source, null, capture, preview, null, origin);

    private async Task<PasteOutcome> RunPasteAsync(MainWindow host, TerminalTab source, TerminalPaste? supplied,
        Func<CancellationToken, Task<TerminalPaste?>>? capture,
        Func<TerminalPaste, PastePreview, CancellationToken, Task<PasteDecision?>> preview,
        PasteDecision? pacing, CancellationToken origin)
    {
        if (Active(host) is not { } mode) return PasteOutcome.Inactive;
        if (mode.Locked || mode.Waiting != 0 || source.InputSession is null) return PasteOutcome.Stopped;
        Target[] targets = Recipients(mode);
        if (targets.Length == 0) return PasteOutcome.Stopped;
        using var sharedSource = supplied?.HoldSource();
        var operation = new Operation(source, source.InputLifetime, targets);
        mode.Paste = operation;
        source.SetBroadcastPasteProgress(Text("Pasting"));
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(operation.Stop.Token, operation.SourceLifetime,
            mode.Stop.Token, origin);
        operation.Cancellation = stop.Token;
        using var refreshOnCancellation = stop.Token.Register(() => app.Dispatcher.InvokeAsync(Refresh));
        try
        {
            // Admission is synchronous. Preview and the broadcast status can
            // wait behind input that has already reached the dispatcher.
            await Dispatcher.Yield(DispatcherPriority.Background);
            stop.Token.ThrowIfCancellationRequested();
            Refresh();
            using var captured = capture is null ? null : await capture(stop.Token);
            TerminalPaste? text = supplied ?? captured;
            if (text is null) return PasteOutcome.Stopped;
            stop.Token.ThrowIfCancellationRequested();
            var defaults = app.PasteDefaults;
            var delays = pacing ?? new PasteDecision(defaults.Character, defaults.Line, defaults.Remember);
            if (text.RequiresConfirmation)
            {
                Task<PasteDecision?> answer = preview(text, new PastePreview(
                    Array.AsReadOnly(targets.Select(target => TerminalTab.DialogTargetLabel(target.Session)).ToArray()), defaults), stop.Token);
                try
                {
                    if (await answer.WaitAsync(stop.Token) is not { } decision) return PasteOutcome.Stopped;
                    delays = decision;
                }
                catch (OperationCanceledException) when (stop.IsCancellationRequested)
                {
                    _ = ObservePreviewAsync(answer, text.HoldSource());
                    return PasteOutcome.Stopped;
                }
                stop.Token.ThrowIfCancellationRequested();
                if (mode.Paste != operation) return PasteOutcome.Stopped;
                if (delays.Character is < 0 or > 10000 || delays.Line is < 0 or > 10000)
                    throw new ArgumentException(Text("BadDelay"));
                app.PasteDefaults = delays.Remember ? (delays.Character, delays.Line, true) : default;
            }
            stop.Token.ThrowIfCancellationRequested();
            var amounts = new Dictionary<Target, int>();
            int characters = text.CharacterCount;
            var timer = new DispatcherTimer(DispatcherPriority.Background, app.Dispatcher) { Interval = TimeSpan.FromMilliseconds(150) };
            timer.Tick += (_, _) =>
            {
                if (mode.Paste != operation) return;
                source.SetBroadcastPasteProgress(string.Join("\n", targets.Select(target =>
                    $"{target.Tab.TabCaption} — {amounts.GetValueOrDefault(target)}/{characters}")));
            };
            timer.Start();
            try
            {
                var commit = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
                bool sent = await DispatchAsync(mode, targets, async (target, token) =>
                    await target.Session.PreparePasteAsync(text, delays.Character, delays.Line, token, target.Lifetime,
                        new Progress<int>(value => { if (mode.Paste == operation) amounts[target] = value; }), commit.Task),
                    softStop: stop.Token, commitPaste: commit);
                return sent ? PasteOutcome.Submitted : PasteOutcome.Stopped;
            }
            finally { timer.Stop(); }
        }
        catch (OperationCanceledException) when (stop.IsCancellationRequested) { return PasteOutcome.Stopped; }
        finally
        {
            if (mode.Paste == operation)
            {
                mode.Paste = null;
                source.SetBroadcastPasteProgress(null);
            }
            operation.Stop.Dispose();
            operation.Finished.TrySetResult();
            Refresh();
        }
    }

    private static async Task ObservePreviewAsync(Task preview, IDisposable source)
    {
        using var retainedSource = source;
        try { await preview.ConfigureAwait(false); }
        catch (Exception) when (preview.IsFaulted || preview.IsCanceled) { }
    }

    public bool IsActive(MainWindow window) => Active(window) is not null;
    public bool IsLocal(MainWindow window) => Active(window)?.Window == window;
    public bool CanSelect(MainWindow window) => Active(window) is { Locked: false };
    public bool CanStopPaste(MainWindow window) => Active(window)?.Paste is not null;
    public void Select(MainWindow window, TerminalTab tab, bool selected)
    {
        if (!CanSelect(window) || tab.IsAiShared || !window.TerminalTabs.Contains(tab)) return;
        tab.BroadcastChecked = selected;
        Refresh();
    }

    public Task<bool>? Send(MainWindow host, TerminalInput input, CancellationToken sourceLifetime) =>
        Active(host) is { } mode ? SendAsync(mode, input, sourceLifetime) : null;

    public void StartMouse(MainWindow? host, TerminalTab source, TerminalSurface pane, long capture)
        => mouseRoutes[pane] = new(host is null ? null : Active(host), source, source.InputLifetime, capture);

    public async Task<bool> RouteMouseAsync(MainWindow? host, TerminalSurface pane, long capture, TerminalMouseInput input)
    {
        if (mouseRoutes.TryGetValue(pane, out var route))
        {
            if (route.Capture != capture) return true;
            if (route.Mode is not { } captured) return false;
            if (!route.Lifetime.IsCancellationRequested && !captured.Stop.IsCancellationRequested)
                await MouseAsync(captured, pane, route.Source, capture, input);
            return true;
        }
        if (capture != 0) return true;
        if (host is null || Active(host) is not { } mode) return false;
        await MouseAsync(mode, pane, null, 0, input);
        return true;
    }

    public void StopMouse(TerminalSurface pane, long capture)
    {
        if (mouseRoutes.TryGetValue(pane, out var route) && route.Capture == capture)
            mouseRoutes.Remove(pane);
    }

    public bool ShouldActivateDestination(MainWindow sourceHost, TerminalTab? moved) =>
        Active(sourceHost)?.Mouse is not { } gesture || moved?.OwnsPane(gesture.Source) == true;

    internal readonly record struct TabMoveOutcome(bool Placed, bool GestureCancelled);

    public TabMoveOutcome MoveTerminalTab(MainWindow from, MainWindow to, TerminalTab? tab, Func<bool> place)
    {
        if (!CanMove(from, to)) return default;
        tab?.BeginHostMove();
        bool placed, cancelled;
        try { placed = place(); }
        finally
        {
            cancelled = tab?.EndHostMove() == true;
            Refresh();
        }
        return new(placed, cancelled);
    }

    private Task MouseAsync(Mode mode, TerminalSurface source, TerminalTab? sourceTab, long capture, TerminalMouseInput input)
    {
        if (mode.Paste is not null) return Task.CompletedTask;
        if (input.Button > TerminalMouseButtons.Right)
        {
            var targets = mode.Mouse is { } active ? active.Targets.Where(target => target.Ready).ToArray() : Recipients(mode);
            return DispatchAsync(mode, targets, (target, token) =>
                target.Session.PrepareInputAsync(new(TerminalInputKind.Mouse, Mouse: input), null, token));
        }

        if (!input.Motion && !input.Release)
        {
            if (sourceTab is null) return Task.CompletedTask;
            if (mode.Mouse is null)
            {
                var started = mode.Mouse = new Gesture(source, sourceTab, capture, Recipients(mode));
                // Button-up may retire the pane route before the tab finishes
                // disconnecting. The gesture owns its own lifetime notification.
                started.SourceEnded = sourceTab.InputLifetime.Register(() =>
                    source.Dispatcher.InvokeAsync(() => CancelGesture(mode, started)));
            }
            if (!mode.Mouse.TryPress(source, sourceTab, capture, input.Button)) return Task.CompletedTask;
            Refresh();
        }
        if (mode.Mouse is not { Cancelled: false } gesture || gesture.Source != source || gesture.Capture != capture) return Task.CompletedTask;
        if (input.Release)
        {
            if (!gesture.Held.Remove(input.Button)) return Task.CompletedTask;
            gesture.PendingReleases.Add(input);
        }
        var action = input.Release ? MouseAction.Release : input.Motion ? MouseAction.Drag : MouseAction.Press;
        // Stop can cancel this operation before it enters either queue.
        int number = action == MouseAction.Press ? gesture.BeginPress(input.Button) : 0;
        return DispatchAsync(mode, gesture.Targets, (target, token) =>
        {
            if (!input.Motion && !input.Release)
                return target.Session.PrepareInputAsync(new(TerminalInputKind.Mouse, Mouse: input), null, token);
            if (gesture.Presses[target].Find(input.Button) is { } prior)
                return target.Session.PrepareInputAsync(new(TerminalInputKind.Mouse, Mouse: input), prior.Generation, token, prior);
            return Task.FromResult<TerminalSession.PreparedInput?>(null);
        }, (target, report) =>
        {
            if (report is { } actual) gesture.Delivered(target, actual, action, number);
        }, softStop: gesture.Cancellation.Token, gesture: gesture, mouse: (input.Button, action, number),
        skip: () => gesture.Cancelled, include: input.Motion || input.Release ? target => (input.Release || target.Ready) &&
            gesture.Presses[target].Find(input.Button).HasValue : null, after: () =>
        {
            if (!input.Release || mode.Stop.IsCancellationRequested || gesture.Cancelled) return;
            gesture.PendingReleases.Remove(input);
            if (gesture.Held.Count == 0 && gesture.PendingReleases.Count == 0 && mode.Mouse == gesture)
            {
                mode.Mouse = null;
                gesture.Dispose();
            }
            Refresh();
        });
    }

    public void CaptureFailed(MainWindow? host)
    {
        if (host is not null && Active(host) is { Locked: false } mode)
        {
            ReportGestureCancellation(mode, null);
        }
    }

    public void CaptureLost(TerminalSurface source, long capture)
    {
        if (!mouseRoutes.TryGetValue(source, out var route) || route.Capture != capture) return;
        if (route.Mode is not { } mode)
        {
            if (!route.Lifetime.IsCancellationRequested) route.Source.EnqueueMouse(null);
            return;
        }
        if (mode.Mouse is not { Cancelled: false } gesture ||
            gesture.Source != source || gesture.Capture != capture) return;
        CancelGesture(mode, gesture);
    }

    private void CancelGesture(Mode mode, Gesture gesture)
    {
        if (mode.Mouse != gesture || gesture.Cancelled) return;
        gesture.Cancellation.Cancel();
        ReportGestureCancellation(mode, gesture);
        Refresh();
        _ = CancelGestureAsync(mode, gesture);
    }

    private void ReportGestureCancellation(Mode mode, Gesture? gesture)
    {
        if (gesture?.Sending is { Kind: MouseAction.Press }) gesture.ReportedPending = true;
        var targets = gesture?.Targets ?? Recipients(mode);
        string details = string.Join("\n", targets.Select(target =>
            $"{TerminalTab.DialogTargetLabel(target.Session)} — {MouseDeliveryDetail(gesture, target)}"));
        ReportResult(mode, "BroadcastGestureCancelled", details, reportKey: gesture?.ReportKey);
    }

    private static string MouseDeliveryDetail(Gesture? gesture, Target target)
    {
        if (gesture is null) return Text("BroadcastNotSent");
        var presses = new List<(string Label, string Result)>();
        var errors = new List<string>();
        bool allSubmitted = true;
        for (int button = TerminalMouseButtons.Left; button <= TerminalMouseButtons.Right; button++)
        {
            var press = new MouseOperation(target, button, MouseAction.Press);
            if (!gesture.Outcomes.TryGetValue(press, out var outcome)) continue;
            string label = TerminalMouseButtons.Label(button);
            allSubmitted &= outcome.Attempts == 1 && outcome.Submitted == 1;
            string Attempt(int index) => index == 1 ? label : outcome.Attempts == 2
                ? string.Format(Text("BroadcastRepeatedPress"), label)
                : string.Format(Text("BroadcastPressNumber"), label, index);
            static string Counted(string detail, int count) => count == 1 ? detail :
                string.Format(Text("BroadcastPressCount"), detail, count);
            int pending = gesture.Sending == press && outcome.Failure is null ? gesture.SendingNumber : 0;
            string Failure(MouseFailure error) => Text("BroadcastFailedTarget") + " · " + MouseFailureDetail(error, target);
            if (outcome.Attempts <= 64)
            {
                bool Sent(int n) => (outcome.SentMask & (1UL << (n - 1))) != 0;
                for (int n = 1; n <= outcome.Attempts; n++)
                {
                    if (n == outcome.FailureNumber && outcome.Failure is { } input)
                        presses.Add((Attempt(n), Failure(input)));
                    else if (n == pending)
                        presses.Add((Attempt(n), Text("NoticeBroadcastUncertain")));
                    else
                    {
                        int first = n;
                        while (n < outcome.Attempts && n + 1 != pending && n + 1 != outcome.FailureNumber &&
                            Sent(n + 1) == Sent(first)) n++;
                        presses.Add((Attempt(first), Counted(Text(Sent(first) ? "BroadcastSubmitted" : "BroadcastNotSent"), n - first + 1)));
                    }
                }
            }
            else
            {
                // Keep long captures bounded. Counts carry no inferred ordinal.
                if (outcome.Submitted > 0) presses.Add((label, Counted(Text("BroadcastSubmitted"), outcome.Submitted)));
                if (outcome.Failure is { } input) presses.Add((Attempt(outcome.FailureNumber), Failure(input)));
                if (pending != 0) presses.Add((Attempt(pending), Text("NoticeBroadcastUncertain")));
                int unsent = outcome.Attempts - outcome.Submitted - (outcome.Failure is null && pending == 0 ? 0 : 1);
                if (unsent > 0) presses.Add((label, Counted(Text("BroadcastNotSent"), unsent)));
            }
            if (gesture.Outcomes.TryGetValue(press with { Kind = MouseAction.Drag }, out var drag) && drag.Failure is { } motion)
                errors.Add(label + " — " + string.Format(Text("BroadcastDragFailed"), MouseFailureDetail(motion, target)));
            if (!gesture.Outcomes.TryGetValue(press with { Kind = MouseAction.Release }, out var release)) continue;
            string result = release.Failure is { } failure
                ? string.Format(Text("BroadcastReleaseFailed"), MouseFailureDetail(failure, target))
                : Text("BroadcastReleaseRecovered");
            if (release.InitialRefusal is { } initial &&
                !(initial is SerialBreakInProgressException && release.Failure?.Error is SerialBreakInProgressException))
                result = FailureDetail(initial, target) + "  " + result;
            errors.Add(label + " — " + result);
        }
        if (presses.Count == 0) return Text("BroadcastNotSent");
        string summary = presses.Count == 1 || allSubmitted
            ? presses[0].Result
            : string.Join(" · ", presses.Select(p => p.Label + " — " + p.Result));
        return string.Join(" · ", errors.Prepend(summary));
    }

    private static string MouseFailureDetail(MouseFailure failure, Target target)
    {
        string result = failure.Submission switch
        {
            TransportSubmission.Partial or TransportSubmission.Uncertain =>
                Text("NoticeBroadcastUncertain") + "  " + string.Format(Text("ConfirmedInputPrefix"), failure.ConfirmedBytes),
            TransportSubmission.ZeroByteCompletion => Text("BroadcastNotSent"),
            TransportSubmission.NotIssued when failure.Error is TransportClosedException =>
                Text("BroadcastNotSent") + "  " + FailureDetail(failure.Error, target),
            _ => FailureDetail(failure.Error, target)
        };
        if (failure.Submission != TransportSubmission.NotIssued && !failure.CancelledByStop)
            result += "  " + FailureDetail(failure.Error, target);
        return result;
    }

    private static async Task ReleaseButtonAsync(Gesture gesture, Target target, ReportedMouse presses,
        int button, TerminalMouseInput? physical = null)
    {
        // A previous release may have changed the effective position for this
        // recipient, or already retired this button on the normal send path.
        if (presses.Find(button) is not { } press) return;
        var operation = new MouseOperation(target, button, MouseAction.Release);
        var refusal = gesture.Outcomes.GetValueOrDefault(operation).InitialRefusal;
        if (!target.Ready)
        {
            gesture.Outcomes[operation] = new(Failure: MouseFailure.From(new TransportClosedException(), null),
                InitialRefusal: refusal);
            return;
        }
        TerminalSession.PreparedInput? release = null;
        try
        {
            using var timeout = CancellationTokenSource.CreateLinkedTokenSource(target.Lifetime);
            timeout.CancelAfter(TimeSpan.FromSeconds(2));
            var input = physical ?? press with { Release = true, Motion = false };
            release = await target.Session.PrepareInputAsync(new(TerminalInputKind.Mouse, Mouse: input),
                press.Generation, timeout.Token, press);
            if (release is null || !await release.SendAsync(timeout.Token)) return;
            if (release.MouseReport is { } report)
                presses.CompleteBroadcast(report, release.ReportMode, TransportSubmission.Submitted);
            if (refusal is not null) gesture.Outcomes[operation] = new(InitialRefusal: refusal);
        }
        catch (Exception exception) when (IsInputError(exception))
        {
            var failure = MouseFailure.From(exception, release);
            if (release?.MouseReport is { } report)
                presses.CompleteBroadcast(report, release.ReportMode, failure.Submission);
            gesture.Outcomes[operation] = new(Failure: failure, InitialRefusal: refusal);
        }
        finally { release?.Dispose(); }
    }

    private async Task CancelGestureAsync(Mode mode, Gesture gesture)
    {
        await mode.Queue.WaitAsync();
        try
        {
            if (mode.Mouse != gesture) return;
            foreach (var (target, presses) in gesture.Presses)
            {
                // Settle physical releases in event order before synthesizing
                // any others. A refused cleanup attempt must not run twice.
                HashSet<int> attempted = [];
                foreach (var input in gesture.PendingReleases)
                    if (attempted.Add(input.Button))
                        await ReleaseButtonAsync(gesture, target, presses, input.Button, input);
                foreach (var press in presses.Held())
                    if (!attempted.Contains(press.Button))
                        await ReleaseButtonAsync(gesture, target, presses, press.Button);
            }
            if (gesture.Outcomes.Values.Any(value => value.Failure is not null || value.InitialRefusal is not null))
            {
                // Detach the completed gesture before stopping, while queued keys are still blocked.
                mode.Mouse = null;
                Stop(mode);
                ReportGestureCancellation(mode, gesture);
            }
            else if (gesture.ReportedPending) ReportGestureCancellation(mode, gesture);
        }
        finally
        {
            if (mode.Mouse == gesture) mode.Mouse = null;
            gesture.Dispose();
            mode.Queue.Release();
            Refresh();
        }
    }

    private async Task<bool> DispatchAsync(Mode mode, Target[] targets,
        Func<Target, CancellationToken, Task<TerminalSession.PreparedInput?>> prepare,
        Action<Target, TerminalMouseInput?>? delivered = null, CancellationToken softStop = default, CancellationToken origin = default,
        Func<bool>? skip = null, Func<Target, bool>? include = null,
        Action? after = null, TaskCompletionSource<bool>? commitPaste = null, Gesture? gesture = null,
        (int Button, MouseAction Kind, int Number)? mouse = null)
    {
        if (mode.Waiting >= 256)
        {
            ReportQueueFull(mode, targets);
            return false;
        }
        mode.Waiting++;
        var prepared = new Dictionary<Target, TerminalSession.PreparedInput>();
        var submitted = new HashSet<Target>();
        var attempted = new HashSet<Target>();
        var stopped = new HashSet<Target>();
        Target? failed = null;
        Dictionary<Target, Exception>? pasteFailures = null;
        bool entered = false;
        try
        {
            using var admission = CancellationTokenSource.CreateLinkedTokenSource(mode.Stop.Token, softStop, origin);
            using var preflight = CancellationTokenSource.CreateLinkedTokenSource(admission.Token);
            preflight.CancelAfter(TimeSpan.FromSeconds(30));
            await mode.Queue.WaitAsync(preflight.Token);
            entered = true;
            if (skip?.Invoke() == true) return false;
            if (include is not null) targets = targets.Where(include).ToArray();
            foreach (var target in targets)
            {
                failed = target;
                if (!target.Ready) throw new IOException(Text("Disconnected"));
                using var lifetime = CancellationTokenSource.CreateLinkedTokenSource(preflight.Token, target.Lifetime);
                var request = await prepare(target, lifetime.Token);
                if (request is not null) prepared.Add(target, request);
            }
            foreach (var target in targets)
            {
                failed = target;
                if (!target.Ready) throw new IOException(Text("Disconnected"));
            }
            if (skip?.Invoke() == true) return false;
            preflight.Token.ThrowIfCancellationRequested();
            if (commitPaste is not null)
            {
                var sending = Task.WhenAll(prepared.Select(async pair =>
                {
                    try
                    {
                        // Let every target reserve its ordered start before granting any sends.
                        Task<bool> send = pair.Value.SendAsync(admission.Token);
                        if (await pair.Value.PasteReady! && await commitPaste.Task) attempted.Add(pair.Key);
                        if (await send) submitted.Add(pair.Key);
                        else
                        {
                            stopped.Add(pair.Key);
                            attempted.Remove(pair.Key);
                        }
                        pair.Key.Tab.RefreshInputOutput();
                    }
                    catch (Exception exception) when (IsInputError(exception))
                    {
                        // Stop cancels admission, not the result of an outstanding write.
                        if (admission.IsCancellationRequested && pair.Value.Paste?.CloseFailure is null &&
                            IsUnissuedCancellation(exception) && !pair.Key.Lifetime.IsCancellationRequested) return;
                        (pasteFailures ??= []).Add(pair.Key, exception);
                        admission.Cancel();
                        throw;
                    }
                }));
                try
                {
                    foreach (var (target, request) in prepared)
                    {
                        failed = target;
                        if (await Task.WhenAny(request.PasteReady!, sending).WaitAsync(preflight.Token) == sending &&
                            !request.PasteReady!.IsCompleted)
                            await sending;
                        if (!await request.PasteReady!.WaitAsync(preflight.Token) || !target.Ready)
                            throw new IOException(Text("Disconnected"));
                    }
                    preflight.Token.ThrowIfCancellationRequested();
                    foreach (var (target, request) in prepared)
                    {
                        failed = target;
                        if (!target.Ready) throw new IOException(Text("Disconnected"));
                        if (!request.CanCommitPaste) throw new IOException(Text("PasteTargetChanged"));
                    }
                    mode.Paste!.Committed = true;
                    commitPaste.SetResult(true);
                }
                finally
                {
                    commitPaste.TrySetResult(false);
                    await sending;
                }
                // The source can also be a recipient. Its lifetime cancels
                // pacing for everyone, but its own interrupted send still failed.
                foreach (var target in stopped)
                {
                    if (!target.Lifetime.IsCancellationRequested) continue;
                    failed = target;
                    throw new IOException(Text("Disconnected"));
                }
            }
            else
            {
                foreach (var (target, request) in prepared)
                {
                    if (skip?.Invoke() == true) return false;
                    failed = target;
                    using var deadline = CancellationTokenSource.CreateLinkedTokenSource(target.Lifetime);
                    deadline.CancelAfter(TimeSpan.FromSeconds(30));
                    using var lifetime = CancellationTokenSource.CreateLinkedTokenSource(admission.Token, deadline.Token);
                    attempted.Add(target);
                    if (gesture is not null && mouse is { } action)
                    {
                        gesture.Sending = new(target, action.Button, action.Kind);
                        gesture.SendingNumber = action.Number;
                    }
                    bool sent;
                    try { sent = await request.SendAsync(lifetime.Token, deadline.Token); }
                    catch (Exception error) when (IsInputError(error) && gesture?.Sending is { } operation &&
                        request.MouseReport is not null)
                    {
                        var failure = MouseFailure.From(error, request, admission.Token);
                        gesture.Presses[target].CompleteBroadcast(request.MouseReport.Value, request.ReportMode, failure.Submission);
                        if (failure.Submission == TransportSubmission.NotIssued && failure.CancelledByStop) return false;
                        gesture.Failed(operation, failure);
                        // Cleanup reports all buttons together under the gesture's existing incident.
                        Stop(mode, reportGesture: false);
                        return false;
                    }
                    if (gesture is not null) gesture.Sending = null;
                    if (sent)
                    {
                        if (gesture is not null && request.MouseReport is { } report)
                            gesture.Presses[target].CompleteBroadcast(report, request.ReportMode, TransportSubmission.Submitted);
                        submitted.Add(target);
                        delivered?.Invoke(target, request.MouseReport);
                        target.Tab.RefreshInputOutput();
                    }
                    else attempted.Remove(target);
                }
            }
            return submitted.Count > 0 && !admission.IsCancellationRequested;
        }
        catch (Exception exception) when (IsInputError(exception))
        {
            if (mouse is { Kind: MouseAction.Release } && failed is { Ready: false } &&
                gesture is { Cancelled: false })
            {
                // Settle the original presses together. Cleanup releases surviving
                // recipients and records an unsent release for each lost session.
                Stop(mode, reportGesture: false);
                return false;
            }
            bool interrupted = pasteFailures is null && exception is OperationCanceledException &&
                (mode.Stop.IsCancellationRequested || softStop.IsCancellationRequested || origin.IsCancellationRequested);
            if (interrupted)
            {
                // Paste and captured gestures settle their own cleanup. Ordinary input may
                // have reached earlier targets or the wire before Stop was observed.
                if (commitPaste is not null || gesture is not null) return false;
                if (submitted.Count == 0 && !prepared.Values.Any(request =>
                    request.Submission is TransportSubmission.Partial or TransportSubmission.Uncertain)) return false;
                if (failed is not null && prepared.GetValueOrDefault(failed)?.Submission == TransportSubmission.NotIssued)
                    failed = null;
            }
            Exception reason = exception;
            if (pasteFailures is not null) (failed, reason) = pasteFailures.First();
            if (commitPaste is null && failed is not null && exception is TransportAdmissionRejectedException)
                attempted.Remove(failed);
            string details = string.Join("\n", targets.Select(target =>
            {
                var request = prepared.GetValueOrDefault(target);
                long confirmed = request?.DefinitePayloadBytes ?? 0;
                var paste = request?.Paste;
                string disposition = paste?.Range switch
                {
                    PasteRange.Body => string.Format(Text("BroadcastPasteBodySent"), confirmed),
                    PasteRange.FramingOnly => Text("BroadcastPasteFramingOnly"),
                    PasteRange.OpeningOnly => Text("BroadcastPasteOpeningOnly"),
                    _ when paste?.Range == PasteRange.Prefix || request?.KnownUnsentRemainder == true =>
                        string.Format(Text("ConfirmedInputPrefix"), confirmed) + "  " + Text("PasteRemainderNotSent"),
                    PasteRange.NotSent => Text("BroadcastNotSent"),
                    null when submitted.Contains(target) => Text("BroadcastSubmitted"),
                    null when request?.Submission is TransportSubmission.NotIssued or TransportSubmission.ZeroByteCompletion =>
                        Text("BroadcastNotSent"),
                    _ when attempted.Contains(target) || confirmed != 0 =>
                        Text(stopped.Contains(target) ? "PasteStopped" : "NoticeBroadcastUncertain") + "  " +
                        string.Format(Text("ConfirmedInputPrefix"), confirmed),
                    _ => Text("BroadcastNotSent"),
                };
                if (paste?.CloseFailure is { } close)
                    disposition += " · " + TerminalTab.FailureDetail(close);
                bool inputSent = paste is { InputComplete: true, CloseFailure: null };
                string failure = !inputSent && (target == failed || pasteFailures?.ContainsKey(target) == true)
                    ? Text("BroadcastFailedTarget") + " · " : "";
                return $"{TerminalTab.DialogTargetLabel(target.Session)} — {failure}{disposition}";
            }));
            ReportFailure(mode, interrupted ? null : FailureDetail(reason, failed), details);
            return false;
        }
        finally
        {
            foreach (var request in prepared.Values) request.Dispose();
            if (entered && gesture is not null) gesture.Sending = null;
            if (entered) mode.Queue.Release();
            mode.Waiting--;
            after?.Invoke();
        }
    }

    private static bool IsUnissuedCancellation(Exception error) => error is OperationCanceledException or
        PasteWriteException { Submission: TransportSubmission.NotIssued, InnerException: OperationCanceledException };

    private static string FailureDetail(Exception error, Target? target)
    {
        if (IsUnissuedCancellation(error))
            return Text(target?.Lifetime.IsCancellationRequested == true ? "Disconnected" : "BroadcastSendTimedOut");
        return TerminalTab.FailureDetail(error);
    }

    private void ReportQueueFull(Mode mode, IEnumerable<Target> targets) => ReportFailure(mode,
        Text("InputQueueFull"), string.Join("\n", targets.Select(target =>
            $"{TerminalTab.DialogTargetLabel(target.Session)} — {Text("BroadcastNotSent")}")));

    private void ReportFailure(Mode mode, string? reason, string details)
    {
        ReportResult(mode, reason is null ? "BroadcastInputInterrupted" : "BroadcastFailed", details, reason);
        Stop(mode, reportGesture: false);
        Refresh();
    }

    private void ReportResult(Mode mode, string key, string details, string? reason = null, object? reportKey = null)
    {
        string summary = $"{Text(key)} ({Text(mode.Window is null ? "BroadcastGlobal" : "BroadcastLocal")})";
        var fields = new List<ReportField>();
        if (!string.IsNullOrEmpty(reason)) fields.Add(new(Text("OperationReportReason"), reason));
        if (details.Length > 0) fields.Add(new(Text("BroadcastTargetOutcomes"), details, Framed: true));
        app.StatusReports.Report(reportKey ?? new object(), mode.Window, new(summary, fields.ToArray()));
    }

    private static bool IsInputError(Exception exception) => exception is IOException or SocketException or
        ArgumentException or InvalidOperationException or CryptographicException or OperationCanceledException;
}
