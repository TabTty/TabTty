using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;
using ShapePath = System.Windows.Shapes.Path;

internal static partial class Program
{
    private static void SendText(TerminalSurface pane, string input) => pane.RaiseEvent(new TextCompositionEventArgs(
        Keyboard.PrimaryDevice, new TextComposition(InputManager.Current, pane, input))
        { RoutedEvent = TextCompositionManager.PreviewTextInputEvent });

    private static async Task CheckClipboardErrorAfterDisconnectAsync(App app, string directory)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(directory, "late-clipboard.ttty");
        await ConnectionProfile.CreateTelnet("Clipboard", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port)
            .SaveNewAsync(path, deadline.Token);
        var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var capture = new TaskCompletionSource<TerminalPaste?>(TaskCreationOptions.RunContinuationsAsynchronously);
        var tab = new TerminalTab(path, null, captureClipboard: (_, _, _) => capture.Task);
        var host = new MainWindow(app, () => true);
        host.Show();
        host.AddTerminalTab(tab);
        tab.Connected += _ => ready.TrySetResult();
        try
        {
            tab.Start();
            using var peer = await listener.AcceptTcpClientAsync(deadline.Token);
            await ready.Task.WaitAsync(deadline.Token);
            Task paste = tab.PasteAsync();
            if (paste.IsCompleted) throw new IOException("The paste did not wait for clipboard capture.");
            peer.Close();
            await tab.Completion.WaitAsync(deadline.Token);
            string status = tab.ConnectionStatus;
            capture.SetException(new IOException(App.Text("PasteClipboardUnavailable")));
            await paste.WaitAsync(deadline.Token);
            if (!tab.IsDisconnected || tab.ConnectionStatus != status || tab.Reports.HasReports)
                throw new IOException("A late clipboard error changed the disconnected tab.");
        }
        finally
        {
            capture.TrySetCanceled();
            tab.Disconnect();
            await tab.Completion.WaitAsync(deadline.Token);
            host.Close();
        }
    }

    private static async Task CheckBroadcastReconnectAsync(App app, string directory)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        using var first = new TcpListener(IPAddress.Loopback, 0);
        using var second = new TcpListener(IPAddress.Loopback, 0);
        first.Start();
        second.Start();
        string path = Path.Combine(directory, "broadcast-reconnect.ttty");
        await ConnectionProfile.CreateTelnet("Same name", "127.0.0.1", ((IPEndPoint)first.LocalEndpoint).Port)
            .SaveNewAsync(path, deadline.Token);
        var tab = new TerminalTab(path);
        bool autoClose = app.AutoCloseDisconnectedTabs;
        await SetAutoClose(false);
        bool originalHasForeground = true;
        var window = new MainWindow(app, () => originalHasForeground);
        window.Show();
        window.AddTerminalTab(tab);
        try
        {
            await CheckConnection(first, selected: true);
            await CheckConnection(first, selected: true);
            var profile = await ConnectionProfile.LoadAsync(path, deadline.Token);
            var edit = System.Text.Json.Nodes.JsonNode.Parse(profile.ToEditorJson())!;
            edit["connection"]!["port"] = ((IPEndPoint)second.LocalEndpoint).Port;
            await profile.Edit(edit.ToJsonString()).SaveEditAsync(deadline.Token);
            await CheckConnection(second, selected: true, previous: first);
            var reverse = System.Text.Json.Nodes.JsonNode.Parse((await ConnectionProfile.LoadAsync(path, deadline.Token)).ToEditorJson())!;
            reverse["connection"]!["port"] = ((IPEndPoint)first.LocalEndpoint).Port;
            var saved = await ConnectionProfile.LoadAsync(path, deadline.Token);
            await saved.Edit(reverse.ToJsonString()).SaveEditAsync(deadline.Token);
            await CheckConnection(first, selected: true, previous: second, background: true);
            tab.BroadcastChecked = false;
            await CheckConnection(first, selected: false);
        }
        finally
        {
            tab.Disconnect();
            await tab.Completion;
            window.Close();
            await SetAutoClose(autoClose);
        }

        Task SetAutoClose(bool enabled) => app.SaveSettingsAsync(app.SettingsRevision, new(AutoClose: enabled));

        async Task CheckConnection(TcpListener endpoint, bool selected, TcpListener? previous = null, bool background = false)
        {
            var ready = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
            void Connected(string _) => ready.TrySetResult(tab.BroadcastChecked);
            tab.Connected += Connected;
            MainWindow? destination = null;
            if (background)
            {
                originalHasForeground = false;
                destination = new MainWindow(app, () => !originalHasForeground);
                destination.Show();
                destination.Activate();
            }
            else window.Activate();
            try
            {
                tab.Start();
                using var peer = await endpoint.AcceptTcpClientAsync(deadline.Token);
                await peer.GetStream().ReadExactlyAsync(new byte[15], deadline.Token);
                if (await ready.Task.WaitAsync(deadline.Token) != selected)
                    throw new InvalidOperationException("Reconnecting changed the user's broadcast selection.");
                await window.Dispatcher.InvokeAsync(async () =>
                {
                    var notice = window.OwnedWindows.OfType<Window>().SingleOrDefault(dialog => dialog.IsVisible);
                    if (previous is null)
                    {
                        if (notice is not null || tab.Reports.HasReports)
                            throw new InvalidOperationException("An unchanged destination raised a report.");
                        return;
                    }
                    string body = string.Format(App.Text("ReconnectDestinationDetails"), Path.GetFileNameWithoutExtension(path),
                        string.Format(App.Text("AiTelnetTarget"), previous.LocalEndpoint),
                        string.Format(App.Text("AiTelnetTarget"), endpoint.LocalEndpoint));
                    bool shown = FindControls<TextBlock>(tab.Notices).Any(label => label.Text == body);
                    if (!shown || tab.Reports.HasUnread != background || (notice is not null) != background)
                        throw new InvalidOperationException("Changed destination was not routed to its active or background surfaces.");
                    if (notice is not null && (notice.ShowActivated || notice.IsActive || !window.IsEnabled ||
                            !FindControls<DialogText>(notice).Any(value => value.Text == previous.LocalEndpoint.ToString() &&
                                System.Windows.Automation.AutomationProperties.GetLabeledBy(value) is TextBlock label &&
                                label.Text == string.Format(App.Text("ReconnectPreviousDestination"), App.Text("AiTelnetTargetLabel")) + ":") ||
                            !FindControls<DialogText>(notice).Any(value => value.Text == endpoint.LocalEndpoint.ToString() &&
                                System.Windows.Automation.AutomationProperties.GetLabeledBy(value) is TextBlock label &&
                                label.Text == string.Format(App.Text("ReconnectCurrentDestination"), App.Text("AiTelnetTargetLabel")) + ":")))
                        throw new InvalidOperationException("A background report lost its target or disturbed the active window.");
                    var pane = FindControls<TerminalSurface>(tab).Single();
                    SendText(pane, "a");
                    var input = new byte[2];
                    await peer.GetStream().ReadExactlyAsync(input.AsMemory(0, 1), deadline.Token);
                    app.Broadcast.Start(window);
                    SendText(pane, "b");
                    await peer.GetStream().ReadExactlyAsync(input.AsMemory(1), deadline.Token);
                    app.Broadcast.Stop(window);
                    if (!input.AsSpan().SequenceEqual("ab"u8) || !tab.Reports.HasReports)
                        throw new InvalidOperationException("The report interrupted normal or broadcast input.");
                    if (notice is not null)
                    {
                        var move = FindMenu(window, "WindowMenu", "MoveTab");
                        OpenSubmenu(move);
                        Click(move.Items.OfType<MenuItem>().Last());
                        if (!window.IsClosing || !destination!.TerminalTabs.Contains(tab) || notice.Owner != destination || !notice.IsVisible)
                            throw new InvalidOperationException("The unread report did not follow its tab.");
                        window = destination;
                        FindControls<Button>(notice).Single(button => Equals(button.Content, App.Text("NoticeShowTab")))
                            .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                        if (!tab.Reports.HasUnread) throw new InvalidOperationException("Navigation acknowledged an incident.");
                    }
                    FindControls<Button>(tab.Notices).Single(button => Equals(button.Content, App.Text("OK")))
                        .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                    if (notice?.IsVisible == true || tab.Reports.HasReports || !tab.BroadcastChecked)
                        throw new InvalidOperationException("Acknowledgement did not resolve both surfaces consistently.");
                }, DispatcherPriority.ApplicationIdle, deadline.Token).Task.Unwrap();
                tab.Disconnect();
                await tab.Completion.WaitAsync(deadline.Token);
            }
            finally { tab.Connected -= Connected; }
        }
    }

    private static async Task BroadcastAndSplitViews(App app, string directory)
    {
        await CheckSinglePasteCloserPrefixAsync(app, directory);
        foreach (var stage in Enum.GetValues<PasteTimeoutStage>())
            await CheckPacedPasteTimeoutAsync(app, directory, stage);
        await CheckQueuedKeypadEnterAsync(app, directory);
        await CheckQueuedSecondPressAsync(app, directory);
        await CheckQueuedRepressAsync(app, directory);
        await CheckRepressOnNarrowTargetAsync(app, directory);
        await CheckInterruptedThirdPressAsync(app, directory);
        await CheckAcknowledgedReleaseAsync(app, directory);
        await CheckQueuedMouseStopAsync(app, directory, captureLost: false);
        await CheckQueuedMouseStopAsync(app, directory, captureLost: true);
        await CheckSecondPressFailureAsync(app, directory);
        await CheckShortPasteCloserAsync(app, directory);
        await CheckStoppedBroadcastUnitsAsync(app, directory);
        await CheckStoppedPressAsync(app, directory);
        await CheckRefusedReleaseAsync(app, directory);
        await CheckDisconnectedReleaseAsync(app, directory);
        await CheckDisconnectedSourceAsync(app, directory);
        await CheckCancelledDragAsync(app, directory);
        await CheckCancelledButtonChangesAsync(app, directory);
        await CheckRecipientButtonPositionsAsync(app, directory);
        await CheckPendingButtonReleasesAsync(app, directory);
        await CheckNextCaptureAsync(app, directory);
        await CheckReleaseTimeoutAsync(app, directory);
        await CheckPacedPastePrefixAsync(app, directory);
        await CheckBroadcastZeroCompletionAsync(app, directory);
        await CheckStoppedBroadcastInputAsync(app, directory);
        await CheckCaptureCleanupStopsFailedModeAsync(app, directory);
        await CheckReleaseIncidentAsync(app, directory);
        await CheckClipboardErrorAfterDisconnectAsync(app, directory);
        await CheckWindowReportScopeAsync(app);
        await CheckBroadcastPasteCleanupAsync(app, directory);
        await CheckBroadcastPasteTimeoutAsync(app, directory);
        await CheckBroadcastReplyFailureAsync(app, directory);
        await CheckBroadcastPasteFailurePrefixAsync(app, directory);
        await CheckBroadcastPasteFailurePrefixAsync(app, directory, bracketed: true);
        await CheckBroadcastDeliveryFailureAsync(app, directory);
        await CheckBroadcastStopDuringBreakAsync(app, directory, rejectClear: false);
        await CheckBroadcastStopDuringBreakAsync(app, directory, rejectClear: true);
        await CheckMouseReleaseIsNotReplayedAsync(app, directory);
        await CheckMouseRoutingAsync(app, directory);
        await CheckBroadcastReconnectAsync(app, directory);
        await CheckRecordingNoticesAsync(app, directory);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        var host = new MainWindow(app);
        var other = new MainWindow(app);
        var terminals = new List<TerminalTab>();
        bool originalScope = app.BroadcastAcrossWindows;
        var captureStarted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var clipboard = new TaskCompletionSource<TerminalPaste?>(TaskCreationOptions.RunContinuationsAsynchronously);
        try
        {
            host.Show();
            other.Show();
            var (source, firstPeer) = await Connect(host, "UTF-8", "utf-8", (_, _, _) =>
            {
                captureStarted.SetResult();
                return clipboard.Task;
            });
            using var first = firstPeer;
            if (!FindControls<TextBlock>(source).Any(label => label.IsVisible &&
                label.Text.Contains(App.Text("TelnetUnencrypted"), StringComparison.Ordinal)))
                throw new InvalidOperationException("The connected Telnet tab omitted its clear-text transport status.");
            var (target, secondPeer) = await Connect(host, "CP932", "cp932");
            using var second = secondPeer;
            var (outside, thirdPeer) = await Connect(other, "Outside", "utf-8");
            using var third = thirdPeer;

            var initial = (TabControl)host.FindName("tabs");
            host.UpdateLayout();
            var side = SplitButton(initial, "splitGroupsSideButton", "SplitGroupsSide");
            var stack = SplitButton(initial, "splitGroupsStackButton", "SplitGroupsStack");
            var unsplit = SplitButton(initial, "removeTabGroupButton", "RemoveTabGroup");
            if (unsplit.IsEnabled || stack.TranslatePoint(new Point(), initial).X >= side.TranslatePoint(new Point(), initial).X ||
                side.TranslatePoint(new Point(), initial).X >= unsplit.TranslatePoint(new Point(), initial).X)
                throw new InvalidOperationException("The initial tab bar did not show the split controls in order.");
            ClickButton(side);
            host.UpdateLayout();
            var right = FindControls<TabControl>(host).Single(group => group != initial);
            if (right.TranslatePoint(new Point(), host).X <= initial.TranslatePoint(new Point(), host).X || !unsplit.IsEnabled)
                throw new InvalidOperationException("The side-by-side button did not create a group to the right.");
            ClickButton(SplitButton(right, "splitGroupsStackButton", "SplitGroupsStack"));
            host.UpdateLayout();
            var bottom = FindControls<TabControl>(host).Single(group => group != initial && group != right);
            if (bottom.TranslatePoint(new Point(), host).Y <= right.TranslatePoint(new Point(), host).Y)
                throw new InvalidOperationException("The top-and-bottom button did not split the group that owns it.");
            var emptyRemove = SplitButton(bottom, "removeTabGroupButton", "RemoveTabGroup");
            ClickButton(emptyRemove);
            host.UpdateLayout();
            if (emptyRemove.ContextMenu is not null || FindControls<TabControl>(host).Count() != 2)
                throw new InvalidOperationException("The remove button did not close an empty group directly.");

            ClickButton(SplitButton(right, "splitGroupsStackButton", "SplitGroupsStack"));
            host.UpdateLayout();
            bottom = FindControls<TabControl>(host).Single(group => group != initial && group != right);
            var groups = FindMenu(host, "WindowMenu", "TabGroups");
            OpenSubmenu(groups);
            Click(Child(groups, "FocusTabGroup").Items.OfType<MenuItem>().First());
            var tabToMerge = (TabItem)initial.SelectedItem;
            var moveToSplitGroup = FindMenu(host, "WindowMenu", "MoveTab");
            OpenSubmenu(moveToSplitGroup);
            string bottomName = System.Windows.Automation.AutomationProperties.GetName(bottom);
            Click(moveToSplitGroup.Items.OfType<MenuItem>().Single(item =>
                System.Windows.Automation.AutomationProperties.GetName(item) == bottomName));
            var removeButton = SplitButton(bottom, "removeTabGroupButton", "RemoveTabGroup");
            ClickButton(removeButton);
            var destinations = removeButton.ContextMenu;
            if (destinations is not { IsOpen: true } || destinations.Items.Count != 2)
                throw new InvalidOperationException("Removing a group with tabs did not offer both destinations.");
            try { Click(destinations.Items.OfType<MenuItem>().Last()); }
            finally { destinations.IsOpen = false; }
            host.UpdateLayout();
            if (!right.Items.Contains(tabToMerge))
                throw new InvalidOperationException("Group removal did not move the tab to the chosen destination.");
            var singleDestination = SplitButton(right, "removeTabGroupButton", "RemoveTabGroup");
            ClickButton(singleDestination);
            host.UpdateLayout();
            if (singleDestination.ContextMenu is not null || FindControls<TabControl>(host).Count() != 1 ||
                !ReferenceEquals(initial.Items[^1], tabToMerge))
                throw new InvalidOperationException("The remove button did not move the tab directly to the sole remaining group.");

            ClickButton(side);
            host.UpdateLayout();
            right = FindControls<TabControl>(host).Single(group => group != initial);
            ClickButton(SplitButton(right, "splitGroupsStackButton", "SplitGroupsStack"));
            host.UpdateLayout();
            OpenSubmenu(groups);
            var remove = Child(groups, "RemoveTabGroup");
            if (remove.HasItems)
                throw new InvalidOperationException("The group menu offered destinations for an empty group.");
            Click(remove);
            host.UpdateLayout();
            if (FindControls<TabControl>(host).Count() != 2)
                throw new InvalidOperationException("The group menu did not close an empty group directly.");
            OpenSubmenu(groups);
            Click(Child(groups, "FocusTabGroup").Items.OfType<MenuItem>().Last());
            OpenSubmenu(groups);
            remove = Child(groups, "RemoveTabGroup");
            Click(remove);
            host.UpdateLayout();
            if (FindControls<TabControl>(host).Count() != 1 || host.TerminalTabs.Count() != 2 || unsplit.IsEnabled)
                throw new InvalidOperationException("Group removal changed the window's sessions.");

            var panes = FindMenu(host, "WindowMenu", "TerminalPanes");
            OpenSubmenu(panes);
            Click(Child(panes, "SplitPanesSide"));
            host.UpdateLayout();
            var views = FindControls<TerminalSurface>(target).ToArray();
            if (views.Length != 2 || target.InputSession is null)
                throw new InvalidOperationException("The terminal split did not keep two views on one connection.");
            var composition = new DeferredComposition(views[1]);
            views[1].RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, composition)
                { RoutedEvent = TextCompositionManager.PreviewTextInputStartEvent });
            OpenSubmenu(panes);
            Click(Child(panes, "FocusPane").Items.OfType<MenuItem>().First());
            views[1].RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, composition)
                { RoutedEvent = TextCompositionManager.PreviewTextInputEvent });
            var lateResult = new DeferredComposition(views[0], TextCompositionAutoComplete.On);
            views[0].RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, lateResult)
                { RoutedEvent = TextCompositionManager.PreviewTextInputStartEvent });
            views[0].RaiseEvent(new TextCompositionEventArgs(Keyboard.PrimaryDevice, lateResult)
                { RoutedEvent = TextCompositionManager.PreviewTextInputEvent });
            await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle, deadline.Token);
            if (second.Available != 0) throw new InvalidOperationException("A discarded composition was sent after pane focus moved.");

            var broadcast = FindMenu(host, "ConnectionMenu", "BroadcastInput");
            host.UpdateLayout();
            Size paneSize = target.TerminalArea.RenderSize;
            Click(Child(broadcast, "BroadcastStart"));
            host.UpdateLayout();
            var broadcastStatus = (TextBlock)host.FindName("broadcastStatus");
            if (target.TerminalArea.RenderSize != paneSize || !broadcastStatus.IsVisible ||
                broadcastStatus.Text != app.Broadcast.Status(host) || FindControls<TextBlock>(target).Contains(broadcastStatus))
                throw new InvalidOperationException("Broadcast status did not stay in the window's fixed row.");
            var otherBroadcast = FindMenu(other, "ConnectionMenu", "BroadcastInput");
            if (!source.BroadcastChecked || !target.BroadcastChecked || !outside.BroadcastChecked || app.Broadcast.IsActive(other))
                throw new InvalidOperationException("New tabs must be checked by default and respect the active window scope.");
            var tabBar = (TabControl)host.FindName("tabs");
            var headers = tabBar.Items.OfType<TabItem>().ToArray();
            var sourceCheck = ((DockPanel)headers[0].Header).Children.OfType<CheckBox>().Single();
            string destination = string.Format(App.Text("AiTelnetTarget"), $"127.0.0.1:{port}");
            if (sourceCheck.ToolTip as string != $"{destination} — UTF-8" ||
                !System.Windows.Automation.AutomationProperties.GetName(sourceCheck).Contains(destination))
                throw new InvalidOperationException("The broadcast checkbox did not identify its connection.");
            sourceCheck.IsChecked = false;
            sourceCheck.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent, sourceCheck));
            tabBar.SelectedItem = headers[0];
            host.UpdateLayout();
            var sourceView = FindControls<TerminalSurface>(source).Single();
            await VerifyClipboardRoutingAsync(source, first, second, third);
            SendText(sourceView, "あ");
            var actual = new byte[2];
            await second.GetStream().ReadExactlyAsync(actual, deadline.Token);
            if (!actual.SequenceEqual(new byte[] { 0x82, 0xa0 }) || first.Available != 0 || third.Available != 0)
                throw new InvalidOperationException("Broadcast did not use the checked session's codec and scope.");

            Click(Child(broadcast, "BroadcastStop"));
            await WaitForStart(host);
            Click(Child(broadcast, "BroadcastStart"));
            if (source.BroadcastChecked) throw new InvalidOperationException("Stop/Start lost the remembered selection.");
            Click(Child(otherBroadcast, "BroadcastStart"));
            var keyboardTarget = Keyboard.FocusedElement;
            var selected = tabBar.SelectedItem;
            app.Broadcast.CaptureFailed(host);
            WindowReportContent cancellation = app.StatusReports.Pending(host).Single().Content;
            if (!cancellation.Summary.Contains(App.Text("BroadcastGestureCancelled"), StringComparison.Ordinal) ||
                !cancellation.Details.Contains(App.Text("BroadcastNotSent"), StringComparison.Ordinal) ||
                app.StatusReports.Pending(other).Count != 0 || Keyboard.FocusedElement != keyboardTarget ||
                tabBar.SelectedItem != selected || source.Reports.HasReports)
                throw new InvalidOperationException("Local capture failure was misrouted or moved the user's input.");
            await AcknowledgeWindowReportAsync(host, cancellation.Details);
            await VerifyCompetingPastesAsync(source, first, target, second, outside, third);
            await SaveScope(true);
            if (source.BroadcastChecked || !app.Broadcast.IsLocal(host))
                throw new InvalidOperationException("Saving scope changed an active local broadcast.");
            broadcast = FindMenu(host, "ConnectionMenu", "BroadcastInput");
            Click(Child(broadcast, "BroadcastStop"));
            if (app.Broadcast.IsActive(host) || app.Broadcast.IsActive(other))
                throw new InvalidOperationException("Ordinary Stop did not stop the old local modes.");
            await WaitForStart(host);
            Click(Child(broadcast, "BroadcastStart"));
            if (!source.BroadcastChecked || !target.BroadcastChecked || !outside.BroadcastChecked)
                throw new InvalidOperationException("The first global Start did not reset all selections.");

            // The mode budget rejects this operation before any target can receive bytes.
            var earlierReports = app.StatusReports.Pending(host);
            keyboardTarget = Keyboard.FocusedElement;
            selected = tabBar.SelectedItem;
            bool queued = await app.Broadcast.Send(host, new(TerminalInputKind.Text, new string('x', 1_048_577)), deadline.Token)!;
            WindowStatusReport full = app.StatusReports.Pending(other).Single();
            if (queued || app.Broadcast.IsActive(host) || !app.StatusReports.Pending(host).Contains(full) ||
                Keyboard.FocusedElement != keyboardTarget || tabBar.SelectedItem != selected ||
                !full.Content.Fields.Contains(new(App.Text("OperationReportReason"), App.Text("InputQueueFull"))) ||
                !new[] { source, target, outside }.All(tab => full.Content.Details.Contains(
                    $"{TerminalTab.DialogTargetLabel(tab.InputSession!)} — {App.Text("BroadcastNotSent")}", StringComparison.Ordinal)) ||
                FindControls<TextBlock>(source.Notices).Any(label => label.Text.Contains(App.Text("InputQueueFull"), StringComparison.Ordinal)))
                throw new InvalidOperationException("Queue rejection did not leave one shared report with each unsent target.");
            await AcknowledgeWindowReportAsync(other, full.Content.Details);
            if (!app.StatusReports.Pending(host).SequenceEqual(earlierReports) || app.StatusReports.Pending(other).Count != 0)
                throw new InvalidOperationException("Acknowledging a global report left a copy or cleared a different local report.");
            await WaitForStart(host);
            Click(Child(broadcast, "BroadcastStart"));

            var waitingAnswer = new TaskCompletionSource<BroadcastInput.PasteDecision?>();
            var previewEntered = new TaskCompletionSource<BroadcastInput.PastePreview>(TaskCreationOptions.RunContinuationsAsynchronously);
            var defaults = app.PasteDefaults;
            using var origin = new CancellationTokenSource();
            using var previewSource = TerminalPaste.Create("cancelled\n");
            Task<BroadcastInput.PasteOutcome> cancelledPreview = app.Broadcast.PasteAsync(host, source,
                previewSource, (preview, _) =>
                {
                    previewEntered.SetResult(preview);
                    return waitingAnswer.Task;
                }, origin: origin.Token);
            var shown = await previewEntered.Task.WaitAsync(deadline.Token);
            origin.Cancel();
            var expectedRecipients = new[] { "UTF-8", "CP932", "Outside" }
                .Select(name => string.Format(App.Text("AiTelnetTargetValue"), $"127.0.0.1:{port}", name));
            if (!shown.Targets.Order().SequenceEqual(expectedRecipients.Order()))
                throw new InvalidOperationException("Unexpected paste recipients: " + string.Join(", ", shown.Targets));
            if (await cancelledPreview.WaitAsync(deadline.Token) != BroadcastInput.PasteOutcome.Stopped)
                throw new InvalidOperationException("The obsolete preview did not release its operation.");
            previewSource.Dispose();
            using (previewSource.HoldSource()) { }
            if (await app.Broadcast.PasteAsync(host, source, TerminalPaste.Create("shared"),
                (_, _) => throw new InvalidOperationException("Single-line paste must not prompt."), new(0, 0, false))
                != BroadcastInput.PasteOutcome.Submitted)
                throw new InvalidOperationException("The replacement paste did not complete.");
            waitingAnswer.SetResult(new(9000, 9000, true));
            if (app.PasteDefaults != defaults) throw new InvalidOperationException("An obsolete answer changed paste defaults.");
            foreach (TcpClient peer in new[] { first, second, third })
            {
                byte[] payload = new byte[6];
                await peer.GetStream().ReadExactlyAsync(payload, deadline.Token);
                Equal(Encoding.ASCII.GetString(payload), "shared");
            }

            var outsideCheck = ((DockPanel)((TabItem)((TabControl)other.FindName("tabs")).SelectedItem).Header)
                .Children.OfType<CheckBox>().Single();
            outsideCheck.IsChecked = false;
            outsideCheck.RaiseEvent(new RoutedEventArgs(CheckBox.ClickEvent, outsideCheck));
            var sending = app.Broadcast.PasteAsync(host, source, TerminalPaste.Create("XY"),
                (_, _) => throw new InvalidOperationException("Single-line paste must not prompt."), new(10_000, 0, false));
            foreach (TcpClient peer in new[] { first, second })
            {
                byte[] payload = new byte[1];
                await peer.GetStream().ReadExactlyAsync(payload, deadline.Token);
                if (payload[0] != 'X') throw new InvalidOperationException("The paced paste began with unexpected bytes.");
            }
            var move = FindMenu(other, "WindowMenu", "MoveTab");
            OpenSubmenu(move);
            Click(move.Items.OfType<MenuItem>().Last());
            if (!other.IsClosing || !host.TerminalTabs.Contains(outside) || !outside.BroadcastChecked || third.Available != 0)
                throw new InvalidOperationException("The global move did not preserve the paste targets and reset the moved check.");
            var destinationTabs = (TabControl)host.FindName("tabs");
            destinationTabs.SelectedItem = destinationTabs.Items.OfType<TabItem>().Single(item => item.Content == outside);
            while (!ShowsPasteProgress(source)) await Task.Delay(20, deadline.Token);
            if (ShowsPasteProgress(outside))
                throw new InvalidOperationException("Paste progress followed the selection to a tab outside the captured recipients.");
            Click(Child(FindMenu(host, "ConnectionMenu", "BroadcastInput"), "StopPaste"));
            if (await sending.WaitAsync(deadline.Token) != BroadcastInput.PasteOutcome.Stopped || new[] { first, second, third }.Any(peer => peer.Available != 0))
                throw new InvalidOperationException("Stop Paste did not cancel the unsent tail in every window.");
            if (ShowsPasteProgress(source)) throw new InvalidOperationException("The initiating tab retained stopped paste progress.");

            static bool ShowsPasteProgress(TerminalTab terminal) => FindControls<TextBlock>(terminal)
                .Any(label => label.Text.Contains("1/2", StringComparison.Ordinal));

            foreach (var peer in new[] { first, second, third })
                await peer.GetStream().WriteAsync("\u001b[?1002h\u001b[?1006h"u8.ToArray(), deadline.Token);
            foreach (TerminalTab terminal in terminals)
            {
                while (!(await terminal.InputSession!.ObserveAiAsync((_, state) => state.Mouse.SgrCoordinates, deadline.Token)))
                    await Task.Delay(10, deadline.Token);
            }
            app.Broadcast.CaptureFailed(host);
            if (!app.StatusReports.Pending(host).Any(report =>
                report.Content.Summary.Contains(App.Text("BroadcastGestureCancelled"), StringComparison.Ordinal)))
                throw new InvalidOperationException("The failed capture did not report cancellation.");
            app.Broadcast.StartMouse(host, source, sourceView, 10);
            await Mouse(10, 0);
            await Mouse(10, 2);
            await Mouse(10, 0, release: true);
            if (app.Broadcast.CanSelect(host)) throw new InvalidOperationException("The first button-up released the entire gesture.");
            await Mouse(10, 2, release: true);
            app.Broadcast.StopMouse(sourceView, 10);
            app.Broadcast.StartMouse(host, source, sourceView, 11);
            await Mouse(11, 0);
            app.Broadcast.CaptureLost(sourceView, 10);
            app.Broadcast.StopMouse(sourceView, 10);
            await Mouse(10, 0, release: true);
            if (app.Broadcast.CanSelect(host)) throw new InvalidOperationException("A stale capture ended the replacement gesture.");
            app.Broadcast.CaptureLost(sourceView, 11);
            app.Broadcast.StopMouse(sourceView, 11);
            while (!app.Broadcast.CanSelect(host)) await Task.Delay(10, deadline.Token);
            if (!app.Broadcast.CanSelect(host)) throw new InvalidOperationException("The last button-up did not release admission.");
            foreach (var peer in new[] { first, second, third })
            {
                const string expectedMouse = "\u001b[<0;2;2M\u001b[<2;2;2M\u001b[<0;2;2m\u001b[<2;2;2m\u001b[<0;2;2M\u001b[<0;2;2m";
                var payload = new byte[expectedMouse.Length];
                await peer.GetStream().ReadExactlyAsync(payload, deadline.Token);
                Equal(Encoding.ASCII.GetString(payload), expectedMouse);
            }

            var movedHost = new MainWindow(app);
            try
            {
                movedHost.Show();
                app.Broadcast.StartMouse(host, source, sourceView, 12);
                await Mouse(12, 0);
                if (app.Broadcast.MoveTerminalTab(host, movedHost, source, () => false).Placed ||
                    app.Broadcast.CanSelect(host))
                    throw new InvalidOperationException("A placement failure ended an intact gesture.");
                tabBar.SelectedItem = headers[0];
                host.UpdateLayout();
                var moveSource = FindMenu(host, "WindowMenu", "MoveTab");
                OpenSubmenu(moveSource);
                Click(moveSource.Items.OfType<MenuItem>().Last());
                if (!movedHost.TerminalTabs.Contains(source) || host.TerminalTabs.Contains(source))
                    throw new InvalidOperationException("The gesture source did not move to the other window.");
                await Mouse(12, 0, release: true);
                await app.Broadcast.RouteMouseAsync(movedHost, sourceView, 12, new(0, 1, 1, true, false, TerminalModifiers.None, 0));
                app.Broadcast.StopMouse(sourceView, 12);
                foreach (var peer in new[] { first, second, third })
                {
                    const string expected = "\u001b[<0;2;2M\u001b[<0;2;2m";
                    byte[] seen = new byte[expected.Length];
                    await peer.GetStream().ReadExactlyAsync(seen, deadline.Token);
                    Equal(Encoding.ASCII.GetString(seen), expected);
                    if (peer.Available != 0) throw new InvalidOperationException("Duplicate button-up produced more input.");
                }
                var lastTabMove = FindMenu(movedHost, "WindowMenu", "MoveTab");
                OpenSubmenu(lastTabMove);
                Click(lastTabMove.Items.OfType<MenuItem>().Last());
                if (!movedHost.IsClosing || !host.TerminalTabs.Contains(source))
                    throw new InvalidOperationException("The last source tab did not retire its old host.");
                SendText(sourceView, "😀");
                while (app.Broadcast.IsActive(host))
                    await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle, deadline.Token);
            }
            finally
            {
                TerminalTab[] movedTabs = movedHost.TerminalTabs.ToArray();
                foreach (var movedTab in movedTabs) movedTab.Disconnect();
                await Task.WhenAll(movedTabs.Select(tab => tab.Completion)).WaitAsync(TimeSpan.FromSeconds(5));
                if (!movedHost.IsClosing) movedHost.Close();
            }
            while (app.Broadcast.IsActive(host))
                await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle, deadline.Token);
            if (app.Broadcast.IsActive(host) || first.Available != 0 || second.Available != 0 || third.Available != 0)
                throw new InvalidOperationException("A conversion failure did not stop broadcast before sending.");
            // A later single-target gesture uses the same surface after broadcast has stopped.
            var manual = source.InputSession!;
            int generation = await manual.ObserveAiAsync((_, state) => state.Mouse.Generation, deadline.Token);
            app.Broadcast.StartMouse(host, source, sourceView, 13);
            await manual.SendMouseAsync(new(0, 1, 1, false, false, TerminalModifiers.None, generation), deadline.Token);
            app.Broadcast.CaptureLost(sourceView, 13);
            app.Broadcast.StopMouse(sourceView, 13);
            using (var limit = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token))
            {
                limit.CancelAfter(TimeSpan.FromSeconds(3));
                const string pair = "\u001b[<0;2;2M\u001b[<0;2;2m";
                var seen = new byte[pair.Length];
                await first.GetStream().ReadExactlyAsync(seen, limit.Token);
                Equal(Encoding.ASCII.GetString(seen), pair);
                if (first.Available != 0 || second.Available != 0 || third.Available != 0)
                    throw new IOException("Manual capture cleanup duplicated or broadcast a release.");
            }
            Task<bool> Mouse(long capture, int button, bool release = false) => app.Broadcast.RouteMouseAsync(
                host, sourceView, capture, new(button, 1, 1, release, false, TerminalModifiers.None, 0));

            if (!app.StatusReports.Pending(host).Any(report => report.Content.Summary.Contains(App.Text("BroadcastFailed"), StringComparison.Ordinal)) ||
                !((Button)host.FindName("windowReportButton")).IsVisible)
                throw new InvalidOperationException("The broadcast failure was not visible.");
        }
        finally
        {
            foreach (var terminal in terminals) terminal.Disconnect();
            await Task.WhenAll(terminals.Select(terminal => terminal.Completion));
            if (!host.IsClosing) host.Close();
            if (!other.IsClosing) other.Close();
            await SaveScope(originalScope);
        }

        async Task<(TerminalTab Tab, TcpClient Peer)> Connect(MainWindow window, string name, string codec,
            Func<Window, long, CancellationToken, Task<TerminalPaste?>>? capture = null)
        {
            string path = Path.Combine(directory, name + ".ttty");
            await ConnectionProfile.CreateTelnet(name, "127.0.0.1", port, receiveEncoding: codec).SaveNewAsync(path, deadline.Token);
            var terminal = new TerminalTab(path, null, captureClipboard: capture);
            terminals.Add(terminal);
            window.AddTerminalTab(terminal);
            var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            terminal.Connected += _ => ready.TrySetResult();
            terminal.Start();
            var peer = await listener.AcceptTcpClientAsync(deadline.Token);
            await peer.GetStream().ReadExactlyAsync(new byte[15], deadline.Token);
            await ready.Task.WaitAsync(deadline.Token);
            window.UpdateLayout();
            return (terminal, peer);
        }

        async Task VerifyClipboardRoutingAsync(TerminalTab source, TcpClient first, TcpClient second, TcpClient third)
        {
            Task paste = source.PasteAsync();
            await captureStarted.Task.WaitAsync(deadline.Token);
            app.Broadcast.Select(host, source, true);
            if (source.BroadcastChecked)
                throw new InvalidOperationException("The broadcast recipients changed during clipboard capture.");
            clipboard.SetResult(TerminalPaste.Create("A"));
            await paste.WaitAsync(deadline.Token);
            var received = new byte[1];
            await second.GetStream().ReadExactlyAsync(received, deadline.Token);
            if (received[0] != 'A' || first.Available != 0 || third.Available != 0)
                throw new InvalidOperationException("The clipboard text was sent beyond the original recipients.");

            foreach (bool stopBroadcast in new[] { true, false })
            {
                captureStarted = new(TaskCreationOptions.RunContinuationsAsynchronously);
                clipboard = new(TaskCreationOptions.RunContinuationsAsynchronously);
                paste = source.PasteAsync();
                await captureStarted.Task.WaitAsync(deadline.Token);
                if (stopBroadcast) app.Broadcast.Stop(host);
                else app.Broadcast.Start(host);
                clipboard.SetResult(TerminalPaste.Create("B"));
                await paste.WaitAsync(deadline.Token);
                if (first.Available != 0 || second.Available != 0 || third.Available != 0)
                    throw new InvalidOperationException("Changing broadcast mode redirected a pending paste.");
                if (stopBroadcast) await WaitForStart(host);
            }
        }

        async Task VerifyCompetingPastesAsync(TerminalTab source, TcpClient first, TerminalTab target, TcpClient second,
            TerminalTab outside, TcpClient third)
        {
            using var shared = TerminalPaste.Create("XY");
            app.Broadcast.SetAll(host, true);
            using (var pressure = await target.InputSession!.PrepareInputAsync(
                new TerminalInput(TerminalInputKind.Text, new string('p', 512 * 1024)), null, deadline.Token))
            {
                var outsidePaste = app.Broadcast.PasteAsync(other, outside, shared, NoPreview,
                    new BroadcastInput.PasteDecision(10_000, 0, false), deadline.Token);
                try
                {
                    var prefix = new byte[1];
                    await third.GetStream().ReadExactlyAsync(prefix, deadline.Token);
                    var refused = await app.Broadcast.PasteAsync(host, source, shared, NoPreview,
                        new BroadcastInput.PasteDecision(0, 0, false), deadline.Token);
                    if (prefix[0] != 'X' || refused != BroadcastInput.PasteOutcome.Stopped ||
                        first.Available != 0 || second.Available != 0 || outsidePaste.IsCompleted)
                        throw new InvalidOperationException("One exhausted target did not refuse the whole local broadcast.");
                }
                finally { app.Broadcast.StopPaste(other); }
                if (await outsidePaste != BroadcastInput.PasteOutcome.Stopped || third.Available != 0)
                    throw new InvalidOperationException("Stopping the independent paste sent its uncommitted suffix.");
            }
            if (!app.Broadcast.IsActive(host))
            {
                await WaitForStart(host);
                app.Broadcast.Start(host);
                app.Broadcast.SetAll(host, true);
            }
            var sent = await app.Broadcast.PasteAsync(host, source, shared, NoPreview,
                new BroadcastInput.PasteDecision(0, 0, false), deadline.Token);
            var received = new byte[2];
            await first.GetStream().ReadExactlyAsync(received, deadline.Token);
            bool firstExact = received.AsSpan().SequenceEqual("XY"u8);
            await second.GetStream().ReadExactlyAsync(received, deadline.Token);
            if (sent != BroadcastInput.PasteOutcome.Submitted || !firstExact ||
                !received.AsSpan().SequenceEqual("XY"u8) || third.Available != 0)
                throw new InvalidOperationException("Released capacity did not restore exact paste to the local targets.");
            app.Broadcast.Select(host, source, false);

            static Task<BroadcastInput.PasteDecision?> NoPreview(BroadcastInput.PastePreview _, CancellationToken token) =>
                throw new InvalidOperationException("A two-character paste unexpectedly opened a preview.");
        }

        Task SaveScope(bool acrossWindows) => app.SaveSettingsAsync(app.SettingsRevision, new(Broadcast: acrossWindows));

        async Task WaitForStart(MainWindow window)
        {
            var commands = FindMenu(window, "ConnectionMenu", "BroadcastInput");
            do { await window.Dispatcher.InvokeAsync(() => OpenSubmenu(commands), DispatcherPriority.ApplicationIdle, deadline.Token); }
            while (!Child(commands, "BroadcastStart").IsEnabled);
        }

        static void ClickButton(Button button) => button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent, button));
        static Button SplitButton(TabControl group, string name, string labelKey)
        {
            var button = (Button)group.Template.FindName(name, group);
            string label = App.Text(labelKey);
            bool hasIcon = name == "removeTabGroupButton"
                ? button.Content is Grid { Children: [ShapePath, ShapePath { StrokeDashArray.Count: > 0 }] }
                : button.Content is ShapePath;
            if (!hasIcon || !Equals(button.ToolTip, label) ||
                System.Windows.Automation.AutomationProperties.GetName(button) != label)
                throw new InvalidOperationException("A tab-group button omitted its icon or localized label.");
            return button;
        }
    }

    private static async Task CheckWindowReportScopeAsync(App app)
    {
        var window = new MainWindow(app) { Width = WindowPlacement.MinimumWidth, ShowActivated = false };
        try
        {
            window.Show();
            app.Broadcast.Start(window);
            var first = app.StatusReports.CaptureFields(window, "First file operation");
            var second = app.StatusReports.CaptureFields(window, "Second file operation");
            var verified = new ReportField(App.Text("DialogDetails"), "First operation verified");
            first("result", [new(App.Text("DialogDetails"), "Awaiting verification")]);
            second("result", [new(App.Text("DialogDetails"), "Later operation")]);
            first("result", [verified]);
            var reports = app.StatusReports.Pending(window);
            if (reports.Count != 2 || reports[0].Content.Fields.Single().Value != "First operation verified" ||
                reports[1].Content.Fields.Single().Value != "Later operation")
                throw new InvalidOperationException("Two operations sharing a result key were merged or reordered.");

            window.UpdateLayout();
            var mode = (TextBlock)window.FindName("broadcastStatus");
            var summary = (Button)window.FindName("windowReportButton");
            var vault = (TextBlock)window.FindName("vaultStatus");
            if (!mode.IsVisible || mode.ActualWidth <= 0 || !summary.IsVisible || summary.ActualWidth <= 0 ||
                !vault.IsVisible || vault.ActualWidth <= 0 ||
                mode.TranslatePoint(new Point(mode.ActualWidth, 0), window).X > summary.TranslatePoint(new Point(), window).X ||
                summary.TranslatePoint(new Point(summary.ActualWidth, 0), window).X > vault.TranslatePoint(new Point(), window).X ||
                vault.TranslatePoint(new Point(vault.ActualWidth, 0), window).X > window.ActualWidth)
                throw new InvalidOperationException("Reports, broadcast or vault status were clipped or overlapped at minimum window width.");
            summary.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            var viewer = window.OwnedWindows.Cast<Window>().Single(candidate => candidate.IsVisible &&
                candidate.Title == App.Text("WindowReportsTitle"));
            viewer.MaxHeight = 240;
            viewer.UpdateLayout();
            var viewerLayout = (DialogLayout)viewer.Content;
            var close = viewerLayout.Actions.Children.OfType<Button>().Single(button => Equals(button.Content, App.Text("CloseDialog")));
            var count = FindControls<TextBlock>(viewer).Single(text => text.Text == string.Format(App.Text("OperationReportCount"), 2));
            var details = FindControls<DialogText>(viewer).Single(text => text.Text == reports[0].Content.Fields.Single().Value);
            if (System.Windows.Automation.AutomationProperties.GetLabeledBy(count) is not TextBlock countLabel ||
                countLabel.Text != App.Text("PendingOperationReports") + ":" ||
                System.Windows.Automation.AutomationProperties.GetLabeledBy(details) is not TextBlock detailsLabel ||
                detailsLabel.Text != App.Text("DialogDetails") + ":" ||
                !FindControls<DialogText>(viewer).Any(text => text.Text == reports[0].Content.Summary))
                throw new InvalidOperationException("The result viewer did not separate the count, outcome and copyable details from their labels.");
            void CheckRows(bool inline) =>
                CheckDialogFieldLayout(viewer, inline, [count, .. FindControls<DialogText>(viewer)]);
            CheckRows(true);
            string caption = string.Format(App.Text("DialogFieldCaption"), verified.Caption);
            if (reports[0].Content.Details != $"{caption} {verified.Value}")
                throw new InvalidOperationException("The short report used a different caption format in plain text.");
            var backup = new ReportField(App.Text("BackupFilePath"), "copy.tttykey", Framed: true);
            first("result", [verified, backup]);
            CheckRows(false);
            string backupCaption = string.Format(App.Text("DialogFieldCaption"), backup.Caption);
            if (reports[0].Content.Details != $"{caption}\n{verified.Value}\n\n{backupCaption}\n{backup.Value}")
                throw new InvalidOperationException("The framed report mixed caption formats in plain text.");
            first("result", [verified]);
            CheckRows(true);
            close.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            if (viewer.IsVisible || app.StatusReports.Pending(window).Count != 2)
                throw new InvalidOperationException("Closing the result viewer acknowledged a report.");
            await AcknowledgeWindowReportAsync(window, reports[0].Content.Details);
            if (app.StatusReports.Pending(window).Single() != reports[1])
                throw new InvalidOperationException("Acknowledging the older report cleared another operation's report.");
        }
        finally
        {
            app.Broadcast.Stop(window);
            window.Close();
        }
        if (app.StatusReports.Pending(window).Count != 0)
            throw new InvalidOperationException("Closing the window retained its local results.");
    }

    private static async Task CheckBroadcastPasteCleanupAsync(App app, string directory)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        await using var fixture = new BroadcastFixture(app, directory);
        var host = fixture.Host;
        var peer = new MainWindow(app) { ShowActivated = false };
        var wire = new HeldBroadcastWrite();
        var (source, _) = fixture.Add(wire, ConnectionProfile.CreateTelnet("Cleanup", "localhost"));
        try
        {
            fixture.Show();
            peer.Show();
            app.Broadcast.Start(host);
            using var paste = TerminalPaste.Create("AB");
            Task<BroadcastInput.PasteOutcome> sending = app.Broadcast.PasteAsync(host, source, paste, (_, _) =>
                throw new InvalidOperationException("A single-line paste requested confirmation."), new(0, 0, false), deadline.Token);
            await wire.Started.Task.WaitAsync(deadline.Token);
            app.Broadcast.StopPaste(host);
            await host.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle, deadline.Token);
            string cleanup = App.Text("BroadcastCleanupPending");
            var state = (TextBlock)host.FindName("broadcastStatus");
            if (sending.IsCompleted || !state.Text.Contains(cleanup, StringComparison.Ordinal) ||
                app.Broadcast.Status(peer).Contains(cleanup, StringComparison.Ordinal) ||
                FindControls<TextBlock>(source).Any(label => label.Text.Contains(cleanup, StringComparison.Ordinal)))
                throw new InvalidOperationException("Cleanup for an admitted paste escaped its window or ended before the write.");
            wire.Finish.TrySetResult();
            await sending.WaitAsync(deadline.Token);
            if (!app.Broadcast.IsActive(host) || state.Text.Contains(cleanup, StringComparison.Ordinal))
                throw new InvalidOperationException("Stop Paste ended the mode or retained completed cleanup.");
        }
        finally
        {
            wire.Finish.TrySetResult();
            peer.Close();
        }
    }

    private static async Task CheckBroadcastPasteTimeoutAsync(App app, string directory)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        await using var fixture = new BroadcastFixture(app, directory);
        var host = fixture.Host;
        var wire = new HeldBroadcastWrite();
        var profile = ConnectionProfile.CreateTelnet("Blocked", "localhost");
        var edit = System.Text.Json.Nodes.JsonNode.Parse(profile.ToEditorJson())!;
        edit["connection"]!["waitSeconds"] = 1;
        profile = profile.Edit(edit.ToJsonString());
        var (source, session) = fixture.Add(wire, profile);
        fixture.Show();
        var prior = session.DeliverInputAsync(new(TerminalInputKind.Text, "A"), deadline.Token);
        try
        {
            await wire.Started.Task.WaitAsync(deadline.Token);
            app.Broadcast.Start(host);
            using var paste = TerminalPaste.Create("B");
            await app.Broadcast.PasteAsync(host, source, paste, (_, _) =>
                throw new IOException("Unexpected paste preview."), new(0, 0, false), deadline.Token);
            string details = fixture.OnlyReport();
            if (!details.Contains(App.Text("BroadcastNotSent")) || !details.Contains(App.Text("BroadcastSendTimedOut")))
                throw new IOException($"Unexpected send timeout report: {details}");
        }
        finally
        {
            wire.Finish.TrySetResult();
            await prior;
        }
    }

    private sealed class HeldBroadcastWrite : ISessionWire
    {
        internal TaskCompletionSource Started { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Finish { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token) => ValueTask.FromResult(0);
        public async ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
        {
            Started.TrySetResult();
            await Finish.Task;
        }
        public void Dispose() { }
    }

    private static async Task CheckBroadcastReplyFailureAsync(App app, string directory)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var peer = new ReplyFailurePeer();
        var (source, session) = fixture.Add(peer, ConnectionProfile.CreateSerial("Reply", new("COM1")));
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        fixture.Start();
        using var paste = TerminalPaste.Create("XYZ");
        var sending = app.Broadcast.PasteAsync(fixture.Host, source, paste, (_, _) =>
            throw new InvalidOperationException("Unexpected preview."), new(0, 0, false), token);
        await peer.Body.Task.WaitAsync(token);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[5n"u8.ToArray(), token);
        peer.Continue.TrySetResult();
        await sending;
        var report = fixture.OnlyReport();
        if (!peer.Bytes.ToArray().AsSpan().SequenceEqual("\u001b[200~XYZ\u001b[201~"u8) ||
            !report.Contains(string.Format(App.Text("BroadcastPasteBodySent"), 3)) ||
            !report.Contains(App.Text("PasteReplyTimedOut")) || report.Contains(App.Text("NoticeBroadcastUncertain")))
            throw new IOException(report);
        Console.WriteLine("PASS A failed terminal reply preserves the completed paste result");
    }

    private sealed class ReplyFailurePeer : ISessionWire
    {
        internal TaskCompletionSource Body { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Continue { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal List<byte> Bytes { get; } = [];

        public async ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (data.Span.SequenceEqual("\u001b[0n"u8)) throw new OperationCanceledException();
            Bytes.AddRange(data.ToArray());
            if (!data.Span.SequenceEqual("XYZ"u8)) return;
            Body.TrySetResult();
            await Continue.Task.WaitAsync(token);
        }
        public void Dispose() => Continue.TrySetResult();
    }

    private static async Task CheckBroadcastPasteFailurePrefixAsync(App app, string directory, bool bracketed = false)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var written = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var failing = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        await using var fixture = new BroadcastFixture(app, directory);
        var host = fixture.Host;
        var goodWire = new PacedPasteWire(written, failing, fail: false);
        var badWire = new PacedPasteWire(written, failing, fail: true);
        var (source, good) = fixture.Add(goodWire, ConnectionProfile.CreateTelnet("Healthy", "127.0.0.1"));
        fixture.Add(badWire, ConnectionProfile.CreateTelnet("Failing", "127.0.0.1"));
        if (bracketed)
            await good.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), deadline.Token);
        fixture.Start();
        using var paste = TerminalPaste.Create("AB");
        var result = await app.Broadcast.PasteAsync(host, source, paste, (_, _) =>
            throw new InvalidOperationException("The fixture unexpectedly requested a paste preview."),
            new(5000, 0, false), deadline.Token);
        string expected = bracketed ? "\u001b[200~\u001b[201~" : "A";
        if (result != BroadcastInput.PasteOutcome.Stopped || Encoding.ASCII.GetString(goodWire.Bytes.ToArray()) != expected)
            throw new InvalidOperationException("The fixture did not stop the healthy recipient at the intended boundary.");

        host.UpdateLayout();
        string confirmed = bracketed ? App.Text("BroadcastPasteFramingOnly") : string.Format(App.Text("ConfirmedInputPrefix"), 1);
        string label = TerminalTab.DialogTargetLabel(good);
        var report = app.StatusReports.Pending(host).Select(item => item.Content).Single(item =>
            item.Details.Contains(label, StringComparison.Ordinal) && item.Details.Contains(confirmed, StringComparison.Ordinal));
        // The localized remainder explanation can contain the entire "not sent" label.
        string disposition = bracketed ? confirmed : confirmed + "  " + App.Text("PasteRemainderNotSent");
        if (!report.Details.Split('\n').Any(line => line.TrimEnd().Equals($"{label} — {disposition}", StringComparison.Ordinal)))
            throw new InvalidOperationException($"Unexpected paste result for {label}: {report.Details}");
        await AcknowledgeWindowReportAsync(host, report.Details);
        if (goodWire.Bytes.Count != expected.Length || badWire.Bytes.Count != 0)
            throw new InvalidOperationException("Acknowledging a broadcast incident resent input.");
        Console.WriteLine(bracketed ? "PASS BroadcastPasteFailureReportsFramingOnly" : "PASS BroadcastPasteFailurePreservesRecipientProgress");
    }

    private sealed class PacedPasteWire(TaskCompletionSource written, TaskCompletionSource failing, bool fail) : ISessionWire
    {
        internal List<byte> Bytes { get; } = [];

        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token) => ValueTask.FromResult(0);

        public async ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
        {
            if (fail)
            {
                await written.Task.WaitAsync(token);
                await Task.Delay(100, token);
                failing.TrySetResult();
                throw new IOException("Synthetic paste failure.");
            }
            Bytes.AddRange(buffer.ToArray());
            written.TrySetResult();
            if (buffer.Span.SequenceEqual("\u001b[200~"u8))
            {
                await failing.Task.WaitAsync(token);
                await Task.Delay(350, token);
            }
        }

        public void Dispose() { }
    }

    private sealed class BroadcastFixture(App app, string directory) : IAsyncDisposable
    {
        private readonly List<(TerminalTab Tab, TerminalSession Session)> targets = [];
        internal MainWindow Host { get; } = new(app, () => true);

        internal async Task WaitForStopAsync(CancellationToken token)
        {
            while (!app.Broadcast.CanStart(Host)) await Task.Delay(5, token);
        }

        internal async Task WaitForGestureAsync(CancellationToken token)
        {
            while (!app.Broadcast.CanSelect(Host) && !app.Broadcast.CanStart(Host)) await Task.Delay(5, token);
        }

        internal async Task CancelMouseAsync(TerminalSurface pane, CancellationToken token, TerminalTab? disconnect = null)
        {
            if (disconnect is null) app.Broadcast.CaptureLost(pane, 1);
            else disconnect.Disconnect();
            app.Broadcast.StopMouse(pane, 1);
            await WaitForGestureAsync(token);
        }

        internal string OnlyReport()
        {
            var reports = app.StatusReports.Pending(Host);
            if (reports.Count != 1) throw new IOException($"Expected one broadcast incident, got {reports.Count}.");
            return reports[0].Content.Details;
        }

        internal (TerminalTab Tab, TerminalSession Session) Add(ISessionWire wire, ConnectionProfile profile,
            string? clipboard = null)
        {
            var tab = new TerminalTab(Path.Combine(directory, profile.DisplayName + ".ttty"), null,
                captureClipboard: clipboard is null ? null : (_, _, _) => Task.FromResult<TerminalPaste?>(TerminalPaste.Create(clipboard)));
            var session = new TerminalSession(wire, profile, null, 100);
            targets.Add((tab, session));
            typeof(TerminalTab).GetField("session", System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance)!
                .SetValue(tab, session);
            Host.AddTerminalTab(tab);
            return (tab, session);
        }

        internal void Show()
        {
            Host.Show();
            Host.SelectNotificationTab(targets[0].Tab);
            Host.UpdateLayout();
        }

        internal void Start()
        {
            Show();
            app.Broadcast.Start(Host);
        }

        internal async Task<(MouseReleasePeer Source, MouseReleasePeer Survivor, TerminalTab Tab,
            TerminalSurface Pane, int Generation)> StartMousePairAsync(int tracking, CancellationToken token,
                int? survivorColumns = null, Task? firstRelease = null)
        {
            var source = firstRelease is null ? new MouseReleasePeer()
                : new MouseReleasePeer((ReleaseFault?)null) { Completion = firstRelease };
            var survivor = new MouseReleasePeer();
            var (tab, session) = Add(source, ConnectionProfile.CreateSerial("Source", new("COM1")));
            var (_, other) = Add(survivor, ConnectionProfile.CreateSerial("Survivor", new("COM2")));
            var modes = Encoding.ASCII.GetBytes($"\u001b[?{tracking}h\u001b[?1006h");
            foreach (var target in new[] { session, other })
                await target.ProcessPayloadAsync(TerminalReceiveSource.Data, modes, token);
            var screen = (TerminalSnapshot)await session.GetOutputAsync(token);
            Start();
            if (survivorColumns is int columns) await other.ResizeAsync(columns, 24, token);
            var pane = FindControls<TerminalSurface>(tab).Single();
            app.Broadcast.StartMouse(Host, tab, pane, 1);
            return (source, survivor, tab, pane, screen.Mouse.Generation);
        }

        internal async Task<(TerminalSurface Pane, TerminalMouseInput Press, TerminalSession Session)> PressMouseAsync(
            ISessionWire wire, CancellationToken token, ConnectionProfile? profile = null)
        {
            var (pane, press, session) = await StartMouseAsync(wire, token, profile);
            await app.Broadcast.RouteMouseAsync(Host, pane, 1, press);
            return (pane, press, session);
        }

        internal async Task<(TerminalSurface Pane, TerminalMouseInput Press, TerminalSession Session)> StartMouseAsync(
            ISessionWire wire, CancellationToken token, ConnectionProfile? profile = null)
        {
            var (tab, session) = Add(wire, profile ?? ConnectionProfile.CreateSerial("Mouse", new("COM1")));
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1000h\u001b[?1006h"u8.ToArray(), token);
            var screen = (TerminalSnapshot)await session.GetOutputAsync(token);
            Start();
            var pane = FindControls<TerminalSurface>(tab).Single();
            var press = new TerminalMouseInput(TerminalMouseButtons.Left, 1, 1, false, false, TerminalModifiers.None, screen.Mouse.Generation);
            app.Broadcast.StartMouse(Host, tab, pane, 1);
            return (pane, press, session);
        }

        public async ValueTask DisposeAsync()
        {
            app.Broadcast.Stop(Host);
            foreach (var (tab, _) in targets)
                typeof(TerminalTab).GetProperty(nameof(TerminalTab.IsRunning))!.SetValue(tab, false);
            var closed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            Host.Closed += (_, _) => closed.TrySetResult();
            Host.Close();
            await closed.Task.WaitAsync(TimeSpan.FromSeconds(5));
            foreach (var (_, session) in targets)
            {
                await session.DisposeAsync();
                await session.ReleaseRetainedOutputAsync();
            }
        }
    }

    private sealed class ShortCloser(int confirmed) : ISessionWire
    {
        internal TaskCompletionSource Opening { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Finish { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal List<byte> Bytes { get; } = [];
        public ValueTask<int> ReadAsync(Memory<byte> data, CancellationToken token) => ValueTask.FromResult(0);
        public async ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (data.Span.SequenceEqual("\u001b[200~"u8))
            {
                Bytes.AddRange(data.ToArray());
                Opening.SetResult();
                await Finish.Task.WaitAsync(token);
                return;
            }
            if (!data.Span.SequenceEqual("\u001b[201~"u8))
            {
                Bytes.AddRange(data.ToArray());
                return;
            }
            Bytes.AddRange(data[..confirmed].ToArray());
            SerialWrite.RequireFullWrite(confirmed, data.Length);
        }
        public void Dispose() => Finish.TrySetResult();
    }

    private enum PasteTimeoutStage { Opening, Body, BroadcastBody }

    private static async Task CheckPacedPasteTimeoutAsync(App app, string directory, PasteTimeoutStage stage)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var wire = new HeldCompletionPeer(3, holdWrite: 2);
        var profile = ConnectionProfile.CreateTelnet("Timed paste", "localhost");
        var settings = System.Text.Json.Nodes.JsonNode.Parse(profile.ToEditorJson())!;
        settings["connection"]!["waitSeconds"] = 1;
        var (tab, session) = fixture.Add(wire, profile.Edit(settings.ToJsonString()), "日Z");
        bool broadcast = stage == PasteTimeoutStage.BroadcastBody;
        var control = new HeldCompletionPeer(0, holdWrite: -1);
        if (broadcast)
        {
            var (_, other) = fixture.Add(control, ConnectionProfile.CreateTelnet("Control", "localhost"));
            await other.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        }
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        await session.SetLocalEchoAsync("off", token);
        fixture.Show();
        var prior = app.PasteDefaults;
        try
        {
            app.PasteDefaults = (1, 0, true);
            bool opening = stage == PasteTimeoutStage.Opening;
            if (broadcast) app.Broadcast.Start(fixture.Host);
            Task? paste = opening ? null : tab.PasteAsync();
            if (!opening) await wire.Pending.Task.WaitAsync(token);
            using var resume = new ManualResetEventSlim();
            var held = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var observation = session.ObserveAiAsync((_, _) =>
            {
                held.SetResult();
                resume.Wait(token);
                return true;
            }, token);
            try
            {
                await held.Task.WaitAsync(token);
                paste ??= tab.PasteAsync();
                wire.Finish.SetResult();
                await paste.WaitAsync(token);
            }
            finally { resume.Set(); await observation; }
            await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
            Equal(Convert.ToHexString(wire.Bytes.ToArray()), opening ? "4B" : "1B5B3230307EE697A51B5B3230317E4B");
            string confirmed = string.Format(App.Text("ConfirmedInputPrefix"), opening ? 0 : 3);
            if (broadcast)
            {
                await fixture.WaitForStopAsync(token);
                Equal(Convert.ToHexString(control.Bytes.ToArray()), "1B5B3230307EE697A55A1B5B3230317E");
                string result = fixture.OnlyReport();
                if (!result.Contains(confirmed) || !result.Contains(App.Text("PasteRemainderNotSent")) ||
                    result.Contains(App.Text("NoticeBroadcastUncertain"))) throw new IOException(result);
                Console.WriteLine("PASS BroadcastPasteTimeoutReportsUnsentRemainder");
                return;
            }
            if (!FindControls<TextBlock>(tab.Notices).Any(label =>
                label.Text.Contains(confirmed) && label.Text.Contains(App.Text(opening ? "PasteOpeningTimedOut" : "PasteBodyTimedOut"))))
                throw new IOException("Paced paste timeout omitted its reason or confirmed UTF-8 prefix.");
        }
        finally { app.PasteDefaults = prior; }
        Console.WriteLine(stage == PasteTimeoutStage.Opening ? "PASS PasteOpeningTimeoutReportsNoSubmission" :
            "PASS PacedPasteTimeoutReportsConfirmedPrefix");
    }

    private static async Task CheckSinglePasteCloserPrefixAsync(App app, string directory)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var wire = new ShortCloser(3);
        wire.Finish.SetResult();
        var (tab, session) = fixture.Add(wire, ConnectionProfile.CreateSerial("Paste", new("COM1")), "X日");
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        fixture.Show();
        await tab.PasteAsync().WaitAsync(token);
        Equal(Convert.ToHexString(wire.Bytes.ToArray()), "1B5B3230307E58E697A51B5B32");
        var prefix = string.Format(App.Text("ConfirmedInputPrefix"), 4);
        if (!FindControls<TextBlock>(tab.Notices).Any(label => label.Text.Contains(prefix)))
            throw new IOException("Closing failure omitted the four confirmed body bytes.");
        Console.WriteLine("PASS SinglePasteCloserReportsBodyBytes");
    }

    private static async Task CheckShortPasteCloserAsync(App app, string directory)
    {
        foreach (int confirmed in new[] { 0, 3 })
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = deadline.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var wire = new ShortCloser(confirmed);
            var (tab, session) = fixture.Add(wire, ConnectionProfile.CreateSerial("Short close", new("COM1")));
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
            fixture.Start();
            using var paste = TerminalPaste.Create("X");
            var sending = app.Broadcast.PasteAsync(fixture.Host, tab, paste, (_, _) =>
                throw new IOException("Unexpected preview."), new(0, 0, false), token);
            await wire.Opening.Task.WaitAsync(token);
            app.Broadcast.StopPaste(fixture.Host);
            wire.Finish.SetResult();
            await sending.WaitAsync(token);
            string report = fixture.OnlyReport();
            Equal(Convert.ToHexString(wire.Bytes.ToArray()), confirmed == 0 ? "1B5B3230307E" : "1B5B3230307E1B5B32");
            if (session.AcceptsInput || report.Contains(App.Text("BroadcastPasteOpeningOnly")) != (confirmed == 0) ||
                report.Contains(App.Text("NoticeBroadcastUncertain")) != (confirmed != 0))
                throw new IOException($"Incorrect closing marker result for {confirmed} bytes: {report}");
        }
        Console.WriteLine("PASS ShortPasteCloserPreservesOpeningMarker");
    }

    private enum PasteCompletion { Short, Zero, Lost }

    private sealed class PacedBodyPeer(PasteCompletion completion, string failAt = "日") : ISessionWire
    {
        public ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (data.Span.SequenceEqual(Encoding.UTF8.GetBytes(failAt)))
                return ValueTask.FromResult(completion switch
                {
                    PasteCompletion.Short => 1, PasteCompletion.Zero => 0, _ => throw new IOException("Completion lost.")
                });
            return ValueTask.FromResult(data.Length);
        }
        public ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token) => throw new NotSupportedException();
        public void Dispose() { }
    }

    private static async Task CheckBroadcastZeroCompletionAsync(App app, string directory)
    {
        var prior = app.PasteDefaults;
        try
        {
            foreach (var completion in new[] { PasteCompletion.Zero, PasteCompletion.Lost })
            {
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
                await using var fixture = new BroadcastFixture(app, directory);
                fixture.Add(new PacedBodyPeer(completion, "Z"), ConnectionProfile.CreateSerial("Serial", new("COM1")));
                fixture.Start();
                string input = new string('X', 1024) + "Z";
                await app.Broadcast.Send(fixture.Host, new(TerminalInputKind.Text, input), timeout.Token)!;
                string report = fixture.OnlyReport();
                if (!report.Contains(string.Format(App.Text("ConfirmedInputPrefix"), 1024)) ||
                    report.Contains(App.Text("PasteRemainderNotSent")) != (completion == PasteCompletion.Zero) ||
                    report.Contains(App.Text("NoticeBroadcastUncertain")) != (completion == PasteCompletion.Lost))
                    throw new IOException(report);
            }
            foreach (var (delay, body, prefix) in new[] { (1, "日Z", 3), (0, "A" + new string('日', 341) + "Z", 1024) })
            foreach (var completion in new[] { PasteCompletion.Zero, PasteCompletion.Lost })
            {
                app.PasteDefaults = (delay, 0, true);
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
                await using var fixture = new BroadcastFixture(app, directory);
                var (tab, session) = fixture.Add(new PacedBodyPeer(completion, "Z"),
                    ConnectionProfile.CreateSerial("Serial", new("COM1")), body);
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), timeout.Token);
                fixture.Start();
                await tab.PasteAsync().WaitAsync(timeout.Token);
                await fixture.WaitForStopAsync(timeout.Token);
                string result = fixture.OnlyReport();
                if (!result.Contains(string.Format(App.Text("ConfirmedInputPrefix"), prefix)) ||
                    result.Contains(App.Text("PasteRemainderNotSent")) != (completion == PasteCompletion.Zero) ||
                    result.Contains(App.Text("NoticeBroadcastUncertain")) != (completion == PasteCompletion.Lost))
                    throw new IOException(result);
            }
        }
        finally { app.PasteDefaults = prior; }
        Console.WriteLine("PASS BroadcastDistinguishesZeroFromUnknownAfterPrefix");
    }

    private static async Task CheckPacedPastePrefixAsync(App app, string directory)
    {
        var prior = app.PasteDefaults;
        try
        {
            app.PasteDefaults = (1, 0, true);
            foreach (var completion in Enum.GetValues<PasteCompletion>())
            {
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
                await using var fixture = new BroadcastFixture(app, directory);
                var (tab, session) = fixture.Add(new PacedBodyPeer(completion),
                    ConnectionProfile.CreateSerial("Paced", new("COM1"), localEcho: true), "X日Z");
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), timeout.Token);
                fixture.Show();
                await tab.PasteAsync().WaitAsync(timeout.Token);
                Equal(string.Concat(await session.GetOutputAsync(timeout.Token)).Trim(), "X");
                string prefix = string.Format(App.Text("ConfirmedInputPrefix"), completion == PasteCompletion.Short ? 2 : 1);
                if (!FindControls<TextBlock>(tab.Notices).Any(label => label.Text.Contains(prefix)))
                    throw new IOException($"Missing cumulative paste prefix for {completion}: {prefix}");
            }
        }
        finally { app.PasteDefaults = prior; }
        Console.WriteLine("PASS PacedPasteReportsPayloadWithoutFraming");
    }

    private sealed class HeldCompletionPeer(int confirmed, int holdWrite = 1) : ISessionWire
    {
        private int writes;
        internal TaskCompletionSource Written { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Pending { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Finish { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal List<byte> Bytes { get; } = [];
        public async ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            bool hold = ++writes == holdWrite;
            int count = hold ? confirmed : data.Length;
            Bytes.AddRange(data[..count].ToArray());
            if (!hold) Written.TrySetResult();
            if (hold)
            {
                Pending.SetResult();
                await Finish.Task.WaitAsync(TimeSpan.FromSeconds(5));
            }
            return count;
        }
        public async ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token) =>
            await WriteSomeAsync(data, token);
        public void Dispose() => Finish.TrySetResult();
    }

    private static async Task CheckStoppedBroadcastUnitsAsync(App app, string directory)
    {
        var telnet = ConnectionProfile.CreateTelnet("Telnet", "localhost");
        foreach (var (profile, input, first, expected) in new[]
        {
            (telnet, new TerminalInput(TerminalInputKind.Text, "日Z"), 1, "E697A543"),
            (telnet, new TerminalInput(TerminalInputKind.Enter), 1, "0D0A43"),
            (ConnectionProfile.CreateTelnet("IAC", "localhost", transmitEncoding: "iso-8859-1"),
                new TerminalInput(TerminalInputKind.Text, "ÿZ"), 1, "FFFF43"),
            (ConnectionProfile.CreateSerial("Serial", new("COM1")),
                new TerminalInput(TerminalInputKind.Text, new string('X', 1023) + "日Z"), 1024,
                Convert.ToHexString(Encoding.ASCII.GetBytes(new string('X', 1023))) + "E697A543")
        })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var peer = new HeldCompletionPeer(first);
            var (_, session) = fixture.Add(peer, profile);
            fixture.Start();
            var send = app.Broadcast.Send(fixture.Host, input, token)!;
            await peer.Pending.Task.WaitAsync(token);
            app.Broadcast.Stop(fixture.Host);
            peer.Finish.SetResult();
            await send.WaitAsync(token);
            await session.DeliverInputAsync(new(TerminalInputKind.Text, "C"), token);
            Equal(Convert.ToHexString(peer.Bytes.ToArray()), expected);
        }
        Console.WriteLine("PASS StoppedBroadcastFinishesStartedUnits");
    }

    private enum PressCompletion { Cancel, Lost, Success }

    private static async Task CheckQueuedMouseStopAsync(App app, string directory, bool captureLost)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var wire = new HeldCompletionPeer(1);
        var (pane, press, session) = await fixture.StartMouseAsync(wire, token);
        var key = session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        await wire.Pending.Task.WaitAsync(token);
        var queued = app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, press);
        if (captureLost) app.Broadcast.CaptureLost(pane, 1);
        else app.Broadcast.Stop(fixture.Host);
        wire.Finish.SetResult();
        await Task.WhenAll(key, queued).WaitAsync(token);
        await fixture.WaitForGestureAsync(token);
        if (app.Broadcast.IsActive(fixture.Host) != captureLost) throw new IOException("Wrong mode after cancelling a press.");
        app.Broadcast.StopMouse(pane, 1);
        Equal(Encoding.ASCII.GetString(wire.Bytes.ToArray()), "K");
        string outcome = fixture.OnlyReport();
        if (!outcome.Contains(App.Text("BroadcastNotSent")) || outcome.Contains(App.Text("NoticeBroadcastUncertain")))
            throw new IOException(outcome);
        Console.WriteLine(captureLost ? "PASS CaptureLossCancelsQueuedPress" : "PASS QueuedMouseStopReportsNotSent");
    }

    private enum KeyRoute { Session, Broadcast }

    private static async Task CheckQueuedKeypadEnterAsync(App app, string directory)
    {
        foreach (bool broadcast in new[] { false, true })
        foreach (bool application in new[] { true, false })
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = deadline.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var peer = new HeldCompletionPeer(1);
            var (tab, session) = fixture.Add(peer, ConnectionProfile.CreateSerial("Keypad", new("COM1")));
            var other = new HeldCompletionPeer(1, holdWrite: 0);
            if (broadcast)
            {
                var (_, target) = fixture.Add(other, ConnectionProfile.CreateSerial("Other keypad", new("COM2")));
                await target.ProcessPayloadAsync(TerminalReceiveSource.Data,
                    (application ? "\u001b>"u8 : "\u001b="u8).ToArray(), token);
                fixture.Start();
            }
            else fixture.Show();
            var pane = FindControls<TerminalSurface>(tab).Single();
            pane.Focus();
            Task Switch(bool enable) => session.ProcessPayloadAsync(TerminalReceiveSource.Data,
                (enable ? "\u001b="u8 : "\u001b>"u8).ToArray(), token);
            await Switch(!application);
            var first = session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), token);
            await peer.Pending.Task.WaitAsync(token);
            var window = new System.Windows.Interop.WindowInteropHelper(fixture.Host).Handle;
            int flags = 0x011C0001; // Extended VK_RETURN, keypad scan code.
            if (!PostMessage(window, 0x0100, 13, flags) ||
                !PostMessage(window, 0x0101, 13, flags | unchecked((int)0xC0000000)))
                throw new IOException("Cannot deliver the keypad key to the test window.");
            await tab.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ApplicationIdle, token);
            await Switch(application);
            peer.Finish.SetResult();
            await first.WaitAsync(token);
            await peer.Written.Task.WaitAsync(token);
            Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), application ? "x\u001bOM" : "x\r");
            if (broadcast)
            {
                await other.Written.Task.WaitAsync(token);
                await fixture.WaitForGestureAsync(token);
                Equal(Encoding.ASCII.GetString(other.Bytes.ToArray()), application ? "\r" : "\u001bOM");
            }
        }
        Console.WriteLine("PASS QueuedKeypadEnterUsesModeAtDelivery");
    }

    private static async Task CheckQueuedSecondPressAsync(App app, string directory)
    {
        foreach (var route in Enum.GetValues<KeyRoute>())
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = deadline.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var peer = new HeldCompletionPeer(1, holdWrite: 2);
            var (pane, press, session) = await fixture.PressMouseAsync(peer, token);
            var input = new TerminalInput(TerminalInputKind.Text, "K");
            Task key = route == KeyRoute.Session ? session.DeliverInputAsync(input, token) :
                app.Broadcast.Send(fixture.Host, input, token)!;
            await peer.Pending.Task.WaitAsync(token);
            var second = app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, press with { Button = TerminalMouseButtons.Right });
            app.Broadcast.Stop(fixture.Host);
            peer.Finish.SetResult();
            await Task.WhenAll(key, second).WaitAsync(token);
            await fixture.WaitForStopAsync(token);
            app.Broadcast.StopMouse(pane, 1);
            Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), "\u001b[<0;2;2MK\u001b[<0;2;2m");
            var report = fixture.OnlyReport();
            if (!report.Contains(App.Text("MouseButtonLeft") + " — " + App.Text("BroadcastSubmitted")) ||
                !report.Contains(App.Text("MouseButtonRight") + " — " + App.Text("BroadcastNotSent")))
                throw new IOException($"Incomplete button results after waiting in {route}: {report}");
        }
        Console.WriteLine("PASS StoppedQueuedSecondPressIsUnsent");
    }

    private static async Task CheckRepressOnNarrowTargetAsync(App app, string directory)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var (tab, source) = fixture.Add(new HeldCompletionPeer(0, -1), ConnectionProfile.CreateSerial("Source", new("COM1")));
        var peer = new HeldCompletionPeer(0, -1);
        var (_, target) = fixture.Add(peer, ConnectionProfile.CreateSerial("Narrow", new("COM2")));
        fixture.Start();
        await target.ResizeAsync(10, 24, token);
        foreach (var session in new[] { source, target })
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1002h\u001b[?1006h"u8.ToArray(), token);
        var pane = FindControls<TerminalSurface>(tab).Single();
        var generation = ((TerminalSnapshot)await source.GetOutputAsync(token)).Mouse.Generation;
        app.Broadcast.StartMouse(fixture.Host, tab, pane, 1);
        Task Route(TerminalMouseInput input) => app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, input);
        var press = new TerminalMouseInput(TerminalMouseButtons.Left, 1, 1, false, false, TerminalModifiers.None, generation);
        var right = press with { Button = TerminalMouseButtons.Right };
        await Route(press);
        await Route(right with { Column = 20 });
        await Route(right with { Release = true });
        await Route(right with { Column = 6, Row = 7 });
        app.Broadcast.Stop(fixture.Host);
        await fixture.WaitForStopAsync(token);
        app.Broadcast.StopMouse(pane, 1);
        // Only the second right press reached this target. It moved the pointer for both releases.
        Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), "\u001b[<0;2;2M\u001b[<2;7;8M\u001b[<0;7;8m\u001b[<2;7;8m");
        string report = fixture.OnlyReport();
        string button = App.Text("MouseButtonRight");
        string again = string.Format(App.Text("BroadcastRepeatedPress"), button);
        if (!report.Contains(button + " — " + App.Text("BroadcastNotSent")) ||
            !report.Contains(again + " — " + App.Text("BroadcastSubmitted"))) throw new IOException(report);
        Console.WriteLine("PASS NarrowTargetKeepsActualPressOrdinal");
    }

    private static async Task CheckQueuedRepressAsync(App app, string directory)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var peer = new HeldCompletionPeer(1, holdWrite: 3);
        var (pane, press, _) = await fixture.PressMouseAsync(peer, token);
        var right = press with { Button = TerminalMouseButtons.Right };
        Task Route(TerminalMouseInput input) => app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, input);
        await Route(right);
        var key = app.Broadcast.Send(fixture.Host, new(TerminalInputKind.Text, "K"), token)!;
        await peer.Pending.Task.WaitAsync(token);
        var release = Route(right with { Release = true, Column = 4, Row = 5 });
        var again = Route(right with { Column = 6, Row = 7 });
        app.Broadcast.Stop(fixture.Host);
        peer.Finish.SetResult();
        await Task.WhenAll(key, release, again).WaitAsync(token);
        await fixture.WaitForStopAsync(token);
        app.Broadcast.StopMouse(pane, 1);
        // The physical right release precedes the synthetic left release.
        // The unissued second press cannot move either one.
        Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), "\u001b[<0;2;2M\u001b[<2;2;2MK\u001b[<2;5;6m\u001b[<0;5;6m");
        string report = fixture.OnlyReport();
        string button = App.Text("MouseButtonRight");
        if (!report.Contains(button + " — " + App.Text("BroadcastSubmitted")) ||
            !report.Contains(string.Format(App.Text("BroadcastRepeatedPress"), button) + " — " + App.Text("BroadcastNotSent")))
            throw new IOException($"Missing earlier or cancelled press: {report}");
        Console.WriteLine("PASS QueuedRepressPreservesFirstSubmission");
    }

    private static async Task CheckInterruptedThirdPressAsync(App app, string directory)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var peer = new HeldCompletionPeer(3, holdWrite: 4);
        var (pane, press, _) = await fixture.PressMouseAsync(peer, token);
        var right = press with { Button = TerminalMouseButtons.Right };
        Task Route(TerminalMouseInput input) => app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, input);
        await Route(right);
        await Route(right with { Release = true, Column = 4, Row = 5 });
        var second = Route(right with { Column = 6, Row = 7 });
        await peer.Pending.Task.WaitAsync(token);
        var release = Route(right with { Release = true, Column = 7, Row = 8 });
        var third = Route(right with { Column = 8, Row = 9 });
        app.Broadcast.Stop(fixture.Host);
        peer.Finish.SetResult();
        await Task.WhenAll(second, release, third).WaitAsync(token);
        await fixture.WaitForStopAsync(token);
        app.Broadcast.StopMouse(pane, 1);
        // Another button's cleanup must not complete a broken report.
        Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), "\u001b[<0;2;2M\u001b[<2;2;2M\u001b[<2;5;6m\u001b[<");
        string report = fixture.OnlyReport();
        string button = App.Text("MouseButtonRight");
        if (!report.Contains(button + " — " + App.Text("BroadcastSubmitted")) ||
            !report.Contains(string.Format(App.Text("ConfirmedInputPrefix"), 3)) ||
            !report.Contains(App.Text("BroadcastNotSent")))
            throw new IOException($"Expected submitted, partial and unsent presses: {report}");
        Console.WriteLine("PASS ThirdPressKeepsSubmittedAndPartialResults");
    }

    private sealed class SecondPressRejected : ISessionWire
    {
        public List<byte> Bytes { get; } = [];
        public ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (data.Span.SequenceEqual("\u001b[<2;2;2M"u8)) return ValueTask.FromResult(0);
            Bytes.AddRange(data.ToArray());
            return ValueTask.FromResult(data.Length);
        }
        public ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token) => throw new NotSupportedException();
        public void Dispose() { }
    }

    private static async Task CheckSecondPressFailureAsync(App app, string directory)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var peer = new SecondPressRejected();
        var (pane, press, _) = await fixture.PressMouseAsync(peer, token);
        await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, press with { Button = TerminalMouseButtons.Right });
        await fixture.WaitForStopAsync(token);
        app.Broadcast.StopMouse(pane, 1);
        Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), "\u001b[<0;2;2M\u001b[<0;2;2m");
        var report = fixture.OnlyReport();
        if (!report.Contains(App.Text("MouseButtonLeft") + " — " + App.Text("BroadcastSubmitted")) ||
            !report.Contains(App.Text("MouseButtonRight") + " — " + App.Text("BroadcastFailedTarget") + " · " +
                App.Text("BroadcastNotSent"))) throw new IOException(report);
        Console.WriteLine("PASS SecondPressFailureRetainsFirstButton");
    }

    private sealed class PendingPressPeer(PressCompletion completion) : ISessionWire
    {
        internal TaskCompletionSource Pending { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Finish { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal List<byte> Bytes { get; } = [];
        public async ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (Bytes.Count == 0)
            {
                Bytes.AddRange(data[..3].ToArray());
                return 3;
            }
            if (Bytes.Count == 3)
            {
                Pending.SetResult();
                if (completion == PressCompletion.Cancel) await Task.Delay(Timeout.Infinite, token);
                await Finish.Task.WaitAsync(TimeSpan.FromSeconds(5));
                if (completion == PressCompletion.Lost) throw new IOException("Press completion lost.");
            }
            Bytes.AddRange(data.ToArray());
            return data.Length;
        }
        public ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token) => throw new NotSupportedException();
        public void Dispose() => Finish.TrySetResult();
    }

    private static async Task CheckStoppedPressAsync(App app, string directory)
    {
        foreach (var completion in Enum.GetValues<PressCompletion>())
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var peer = new PendingPressPeer(completion);
            var pressing = fixture.PressMouseAsync(peer, token, ConnectionProfile.CreateTelnet("Press", "localhost"));
            await peer.Pending.Task.WaitAsync(token);
            app.Broadcast.Stop(fixture.Host);
            peer.Finish.SetResult();
            var (pane, _, _) = await pressing.WaitAsync(token);
            await fixture.WaitForStopAsync(token);
            app.Broadcast.StopMouse(pane, 1);
            bool success = completion == PressCompletion.Success;
            Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), success ? "\u001b[<0;2;2M\u001b[<0;2;2m" : "\u001b[<");
            string details = fixture.OnlyReport();
            string expected = success ? App.Text("BroadcastSubmitted") : string.Format(App.Text("ConfirmedInputPrefix"), 3);
            if (!details.Contains(expected) || details.Contains(App.Text("NoticeBroadcastUncertain")) == success)
                throw new IOException($"Stale {completion} press report: {details}");
        }
        Console.WriteLine("PASS StoppedMousePressSettlesOnce");
    }

    private sealed class InterruptedKeyPeer : ISessionWire
    {
        internal TaskCompletionSource Pending { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal List<byte> Bytes { get; } = [];
        public async ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (data.Span.SequenceEqual("B"u8))
            {
                Pending.TrySetResult();
                await Task.Delay(Timeout.Infinite, token);
            }
            Bytes.Add(data.Span[0]);
            return 1;
        }
        public ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token) => throw new NotSupportedException();
        public void Dispose() { }
    }

    private static async Task CheckStoppedBroadcastInputAsync(App app, string directory)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var host = fixture.Host;
        var first = new MouseReleasePeer();
        var middle = new InterruptedKeyPeer();
        var last = new MouseReleasePeer();
        fixture.Add(first, ConnectionProfile.CreateTelnet("First", "localhost"));
        var (_, session) = fixture.Add(middle, ConnectionProfile.CreateTelnet("Middle", "localhost"));
        fixture.Add(last, ConnectionProfile.CreateTelnet("Last", "localhost"));
        await session.SetLocalEchoAsync("followRemote", token);
        fixture.Start();
        var input = new TerminalInput(TerminalInputKind.Text, "AB");
        await app.Broadcast.Send(host, input, new CancellationToken(canceled: true))!;
        if (app.StatusReports.Pending(host).Count != 0 || first.Bytes.Count != 0)
            throw new IOException("Cancellation before admission produced a report or sent input.");
        var sending = app.Broadcast.Send(host, input, token)!;
        await middle.Pending.Task.WaitAsync(token);
        app.Broadcast.Stop(host);
        await sending.WaitAsync(token);
        Equal(Encoding.ASCII.GetString(first.Bytes.ToArray()), "AB");
        Equal(Encoding.ASCII.GetString(middle.Bytes.ToArray()), "A");
        Equal(string.Concat(await session.GetOutputAsync(token)).Trim(), "A");
        if (last.Bytes.Count != 0) throw new IOException("Input reached the final target after Stop.");
        var details = fixture.OnlyReport();
        if (!details.Contains("First — " + App.Text("BroadcastSubmitted")) ||
            !details.Contains("Middle — " + App.Text("BroadcastFailedTarget") + " · " + App.Text("NoticeBroadcastUncertain")) ||
            !details.Contains(string.Format(App.Text("ConfirmedInputPrefix"), 1)) ||
            !details.Contains("Last — " + App.Text("BroadcastNotSent")) || details.Contains(App.Text("BroadcastSendTimedOut")))
            throw new IOException($"Incorrect outcomes after Stop: {details}");
        await AcknowledgeWindowReportAsync(host, details);
        Console.WriteLine("PASS StoppedBroadcastRetainsConfirmedPrefix");
    }

    private enum ReleaseFault { Zero, Partial, Uncertain, CancelAfterWrite, Refused }

    private static async Task CheckDisconnectedReleaseAsync(App app, string directory)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = timeout.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var lost = new MouseReleasePeer();
        var live = new MouseReleasePeer();
        var (tab, session) = fixture.Add(lost, ConnectionProfile.CreateSerial("Lost", new("COM2")));
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1000h\u001b[?1006h"u8.ToArray(), token);
        var (pane, press, _) = await fixture.PressMouseAsync(live, token);
        tab.Disconnect();
        await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, press with { Release = true });
        app.Broadcast.StopMouse(pane, 1);
        await fixture.WaitForGestureAsync(token);
        Equal(Encoding.ASCII.GetString(lost.Bytes.ToArray()), "\u001b[<0;2;2M");
        Equal(Encoding.ASCII.GetString(live.Bytes.ToArray()), "\u001b[<0;2;2M\u001b[<0;2;2m");
        string details = fixture.OnlyReport();
        string lostLine = details.Split('\n').Single(line => line.Contains("Lost — "));
        if (!lostLine.Contains(string.Format(App.Text("BroadcastReleaseFailed"), App.Text("BroadcastNotSent"))) ||
            !details.Contains("Mouse — " + App.Text("BroadcastSubmitted")))
            throw new IOException(details);
        Console.WriteLine("PASS DisconnectedMouseRecipientReportsUnsentRelease");
    }

    private static async Task CheckDisconnectedSourceAsync(App app, string directory)
    {
        foreach (bool deliverUp in new[] { true, false })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var (source, survivor, tab, pane, generation) = await fixture.StartMousePairAsync(1000, token);
            var press = new TerminalMouseInput(TerminalMouseButtons.Left, 1, 1, false, false,
                TerminalModifiers.None, generation);
            await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, press);
            tab.Disconnect();
            if (deliverUp)
                await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, press with { Release = true });
            app.Broadcast.StopMouse(pane, 1);
            pane.SetConnected(false);
            await fixture.WaitForGestureAsync(token);
            app.Broadcast.CaptureLost(pane, 1);
            await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, press with { Release = true });
            Equal(Encoding.ASCII.GetString(source.Bytes.ToArray()), "\u001b[<0;2;2M");
            Equal(Encoding.ASCII.GetString(survivor.Bytes.ToArray()), "\u001b[<0;2;2M\u001b[<0;2;2m");
            string details = fixture.OnlyReport();
            if (!details.Split('\n').Single(line => line.Contains("Source — ")).Contains(
                string.Format(App.Text("BroadcastReleaseFailed"), App.Text("BroadcastNotSent"))))
                throw new IOException(details);
        }
        Console.WriteLine("PASS DisconnectedMouseSourceSettlesOnce");
    }

    private static async Task CheckCancelledDragAsync(App app, string directory)
    {
        foreach (bool disconnect in new[] { false, true })
        foreach (bool reverse in new[] { false, true })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var (source, survivor, tab, pane, generation) = await fixture.StartMousePairAsync(1002, token);
            var left = new TerminalMouseInput(TerminalMouseButtons.Left, 2, 2, false, false,
                TerminalModifiers.None, generation);
            var right = left with { Button = TerminalMouseButtons.Right };
            var last = reverse ? left : right;
            await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, reverse ? right : left);
            await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, last);
            await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, last with { Motion = true, Column = 7, Row = 5 });
            await fixture.CancelMouseAsync(pane, token, disconnect ? tab : null);

            string drag = reverse ? "\u001b[<2;3;3M\u001b[<0;3;3M\u001b[<32;8;6M" : "\u001b[<0;3;3M\u001b[<2;3;3M\u001b[<34;8;6M";
            string releases = reverse ? "\u001b[<2;8;6m\u001b[<0;8;6m" : "\u001b[<0;8;6m\u001b[<2;8;6m";
            Equal(Encoding.ASCII.GetString(survivor.Bytes.ToArray()), drag + releases);
            Equal(Encoding.ASCII.GetString(source.Bytes.ToArray()), disconnect ? drag : drag + releases);
            fixture.OnlyReport();
        }
        Console.WriteLine("PASS CancelledDragReleasesBothButtonsAtLastConfirmedPosition");
    }

    private static async Task CheckCancelledButtonChangesAsync(App app, string directory)
    {
        foreach (var (tracking, release, disconnect) in new[] {
            (1000, false, false), (1000, true, false), (1000, true, true), (1002, true, false) })
        foreach (bool reverse in new[] { false, true })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var (source, survivor, tab, pane, generation) = await fixture.StartMousePairAsync(tracking, token);
            Task Send(TerminalMouseInput input) => app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, input);
            var first = new TerminalMouseInput(reverse ? TerminalMouseButtons.Right : TerminalMouseButtons.Left,
                2, 2, false, false, TerminalModifiers.None, generation);
            var second = first with { Button = reverse ? TerminalMouseButtons.Left : TerminalMouseButtons.Right };
            await Send(first);
            if (!release) second = second with { Column = 7, Row = 5 };
            await Send(second);
            if (tracking == 1002) await Send(second with { Motion = true, Column = 7, Row = 5 });
            if (release) await Send(second with { Release = true, Column = 11, Row = 9 });
            await fixture.CancelMouseAsync(pane, token, disconnect ? tab : null);

            string prefix = $"\u001b[<{first.Button};3;3M\u001b[<{second.Button};" + (release ? "3;3M" : "8;6M");
            if (tracking == 1002) prefix += reverse ? "\u001b[<32;8;6M" : "\u001b[<34;8;6M";
            if (release) prefix += $"\u001b[<{second.Button};12;10m";
            string cleanup = release ? $"\u001b[<{first.Button};12;10m"
                : $"\u001b[<{first.Button};8;6m\u001b[<{second.Button};8;6m";
            Equal(Encoding.ASCII.GetString(survivor.Bytes.ToArray()), prefix + cleanup);
            Equal(Encoding.ASCII.GetString(source.Bytes.ToArray()), disconnect ? prefix : prefix + cleanup);
            fixture.OnlyReport();
        }
        Console.WriteLine("PASS CancellationUsesLastConfirmedButtonPosition");
    }

    private static async Task CheckRecipientButtonPositionsAsync(App app, string directory)
    {
        foreach (bool release in new[] { false, true })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var (source, narrow, _, pane, generation) = await fixture.StartMousePairAsync(1000, token, survivorColumns: 10);
            Task Send(TerminalMouseInput input) => app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, input);
            var left = new TerminalMouseInput(TerminalMouseButtons.Left, 2, 2, false, false,
                TerminalModifiers.None, generation);
            var right = left with { Button = TerminalMouseButtons.Right, Column = 11, Row = 9 };
            await Send(left);
            if (release) await Send(left with { Button = TerminalMouseButtons.Right });
            await Send(right with { Release = release });
            await fixture.CancelMouseAsync(pane, token);

            // The narrow target skips a press at column 12 but clamps a matching release to 10.
            Equal(Encoding.ASCII.GetString(narrow.Bytes.ToArray()), release
                ? "\u001b[<0;3;3M\u001b[<2;3;3M\u001b[<2;10;10m\u001b[<0;10;10m"
                : "\u001b[<0;3;3M\u001b[<0;3;3m");
            Equal(Encoding.ASCII.GetString(source.Bytes.ToArray()), release
                ? "\u001b[<0;3;3M\u001b[<2;3;3M\u001b[<2;12;10m\u001b[<0;12;10m"
                : "\u001b[<0;3;3M\u001b[<2;12;10M\u001b[<0;12;10m\u001b[<2;12;10m");
            fixture.OnlyReport();
        }
        Console.WriteLine("PASS CancellationUsesEachRecipientsReportedPosition");
    }

    private static async Task CheckPendingButtonReleasesAsync(App app, string directory)
    {
        foreach (bool disconnect in new[] { false, true })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var finish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var (source, narrow, tab, pane, generation) = await fixture.StartMousePairAsync(
                1000, token, survivorColumns: 10, firstRelease: disconnect ? null : finish.Task);
            Task Send(TerminalMouseInput input) => app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, input);
            var left = new TerminalMouseInput(TerminalMouseButtons.Left, 1, 1, false, false,
                TerminalModifiers.None, generation);
            var middle = left with { Button = TerminalMouseButtons.Middle };
            var right = left with { Button = TerminalMouseButtons.Right };
            await Send(left);
            await Send(middle);
            await Send(right);
            if (disconnect) fixture.Host.TerminalTabs.Single(t => t != tab).Disconnect();
            var up = Send(right with { Release = true, Column = 11, Row = 9 });
            const string presses = "\u001b[<0;2;2M\u001b[<1;2;2M\u001b[<2;2;2M";
            if (disconnect)
            {
                await up.WaitAsync(token);
                app.Broadcast.StopMouse(pane, 1);
                await fixture.WaitForStopAsync(token);
                Equal(Encoding.ASCII.GetString(source.Bytes.ToArray()),
                    presses + "\u001b[<2;12;10m\u001b[<0;12;10m\u001b[<1;12;10m");
                Equal(Encoding.ASCII.GetString(narrow.Bytes.ToArray()), presses);
            }
            else
            {
                // Queue two physical releases in reverse press order. Only left needs synthesis.
                Task second;
                Task cancelled;
                try
                {
                    await source.Written.Task.WaitAsync(token);
                    second = Send(middle with { Release = true, Column = 13, Row = 5 });
                    cancelled = fixture.CancelMouseAsync(pane, token);
                }
                finally { finish.TrySetResult(); }
                await Task.WhenAll(up, second, cancelled).WaitAsync(token);
                Equal(Encoding.ASCII.GetString(source.Bytes.ToArray()),
                    presses + "\u001b[<2;12;10m\u001b[<1;14;6m\u001b[<0;14;6m");
                Equal(Encoding.ASCII.GetString(narrow.Bytes.ToArray()),
                    presses + "\u001b[<2;10;10m\u001b[<1;10;6m\u001b[<0;10;6m");
            }
            fixture.OnlyReport();
        }
        Console.WriteLine("PASS PendingPhysicalReleasesPrecedeSyntheticCleanup");
    }

    private static async Task CheckNextCaptureAsync(App app, string directory)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var finish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var peer = new MouseReleasePeer((ReleaseFault?)null) { Completion = finish.Task };
        var (pane, press, _) = await fixture.PressMouseAsync(peer, token);
        var host = fixture.Host;
        var tab = host.TerminalTabs.Single();
        var firstUp = app.Broadcast.RouteMouseAsync(host, pane, 1, press with { Release = true });
        app.Broadcast.StopMouse(pane, 1);
        await peer.Written.Task.WaitAsync(token);
        var next = press with { Column = 3 };
        app.Broadcast.StartMouse(host, tab, pane, 2);
        var secondDown = app.Broadcast.RouteMouseAsync(host, pane, 2, next);
        app.Broadcast.CaptureLost(pane, 1);
        var secondUp = app.Broadcast.RouteMouseAsync(host, pane, 2, next with { Release = true });
        app.Broadcast.StopMouse(pane, 2);
        finish.SetResult();
        await Task.WhenAll(firstUp, secondDown, secondUp).WaitAsync(token);
        await fixture.WaitForGestureAsync(token);
        Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), "\u001b[<0;2;2M\u001b[<0;2;2m\u001b[<0;4;2M\u001b[<0;4;2m");
        Console.WriteLine("PASS NextClickWaitsForPendingMouseRelease");
    }

    private static async Task CheckReleaseTimeoutAsync(App app, string directory)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        await using var fixture = new BroadcastFixture(app, directory);
        var peer = new MouseReleasePeer(ReleaseFault.CancelAfterWrite);
        var (pane, _, _) = await fixture.PressMouseAsync(peer, token);
        app.Broadcast.CaptureLost(pane, 1);
        await fixture.WaitForStopAsync(token);
        app.Broadcast.StopMouse(pane, 1);
        string details = fixture.OnlyReport();
        if (!details.Contains(App.Text("BroadcastSendTimedOut")) ||
            !details.Contains(string.Format(App.Text("ConfirmedInputPrefix"), 0))) throw new IOException(details);
        Console.WriteLine("PASS MouseReleaseCleanupReportsTimeout");
    }

    private static async Task CheckRefusedReleaseAsync(App app, string directory)
    {
        foreach (ReleaseFault? retry in new ReleaseFault?[] { ReleaseFault.Refused, ReleaseFault.Partial, null })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var peer = new MouseReleasePeer(ReleaseFault.Refused, retry);
            var (pane, press, _) = await fixture.PressMouseAsync(peer, token);
            await app.Broadcast.RouteMouseAsync(fixture.Host, pane, 1, press with { Release = true, Column = 3, Row = 4 });
            await fixture.WaitForStopAsync(token);
            app.Broadcast.StopMouse(pane, 1);
            string suffix = retry switch { null => "\u001b[<0;4;5m", ReleaseFault.Partial => "\u001b[<", _ => "" };
            Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), "\u001b[<0;2;2M" + suffix);
            string details = fixture.OnlyReport();
            if (!details.Contains(App.Text("SerialBreakInProgress")) || !details.Contains(App.Text("MouseButtonLeft")) ||
                (retry is null && (details.Contains(App.Text("BroadcastNotSent")) || !details.Contains(App.Text("BroadcastReleaseRecovered")))) ||
                (retry == ReleaseFault.Partial && !details.Contains(string.Format(App.Text("ConfirmedInputPrefix"), 3))))
                throw new IOException($"Incorrect release cleanup result: {details}");
            await AcknowledgeWindowReportAsync(fixture.Host, details);
        }
        Console.WriteLine("PASS RefusedReleaseRetainsFinalOutcome");
    }

    private static async Task CheckCaptureCleanupStopsFailedModeAsync(App app, string directory)
    {
        foreach (ReleaseFault? fault in new ReleaseFault?[] { ReleaseFault.Partial, ReleaseFault.Zero, ReleaseFault.Uncertain, null })
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = deadline.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var host = fixture.Host;
            var peer = new MouseReleasePeer(fault);
            var (pane, _, _) = await fixture.PressMouseAsync(peer, token);
            app.Broadcast.CaptureLost(pane, 1);
            await peer.Written.Task.WaitAsync(token);
            await fixture.WaitForGestureAsync(token);
            app.Broadcast.StopMouse(pane, 1);
            var send = app.Broadcast.Send(host, new(TerminalInputKind.Text, "K"), token);
            bool delivered = send is not null && await send.WaitAsync(token);
            if (app.Broadcast.IsActive(host) != (fault is null) || delivered != (fault is null) ||
                peer.Bytes.Contains((byte)'K') != (fault is null))
                throw new IOException($"Incorrect broadcast state after capture cleanup: {fault}, sent={delivered}.");
            var details = fixture.OnlyReport();
            if ((fault is not null) != details.Contains(App.Text("MouseButtonLeft")))
                throw new IOException(details);
        }
        Console.WriteLine("PASS CaptureCleanupStopsOnlyFailedBroadcast");
    }

    private enum ReleaseInterruption { Stop, CaptureLost, SecondButtonHeld }

    private static async Task InterruptReleaseAsync(App app, BroadcastFixture fixture, ReleaseInterruption interruption,
        ReleaseFault? fault, CancellationToken token, Action? beforeCompletion = null)
    {
        var finish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var peer = new MouseReleasePeer(fault, ReleaseFault.Zero) { Completion = finish.Task };
        var (pane, press, _) = await fixture.PressMouseAsync(peer, token);
        var host = fixture.Host;
        if (interruption == ReleaseInterruption.SecondButtonHeld)
            await app.Broadcast.RouteMouseAsync(host, pane, 1, press with { Button = TerminalMouseButtons.Right });
        var releasing = app.Broadcast.RouteMouseAsync(host, pane, 1, press with { Release = true });
        try
        {
            await peer.Written.Task.WaitAsync(token);
            if (interruption == ReleaseInterruption.Stop) app.Broadcast.Stop(host);
            if (interruption == ReleaseInterruption.CaptureLost) app.Broadcast.CaptureLost(pane, 1);
            beforeCompletion?.Invoke();
        }
        finally { finish.TrySetResult(); }
        await releasing.WaitAsync(token);
        if (fault is null) await fixture.WaitForGestureAsync(token);
        else await fixture.WaitForStopAsync(token);
        app.Broadcast.StopMouse(pane, 1);
    }

    private static async Task CheckAcknowledgedReleaseAsync(App app, string directory)
    {
        foreach (var interruption in new[] { ReleaseInterruption.Stop, ReleaseInterruption.CaptureLost })
        foreach (ReleaseFault? fault in new ReleaseFault?[] { null, ReleaseFault.Partial })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = timeout.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var host = fixture.Host;
            await InterruptReleaseAsync(app, fixture, interruption, fault, token,
                () => app.StatusReports.Acknowledge(app.StatusReports.Pending(host).Single()));
            if (fault is null)
            {
                if (app.StatusReports.Pending(host).Count != 0)
                    throw new IOException("Successful release restored an acknowledged incident.");
            }
            else if (!fixture.OnlyReport().Contains(string.Format(App.Text("ConfirmedInputPrefix"), 3)))
                throw new IOException("A new release failure was hidden by an earlier acknowledgement.");
        }
        Console.WriteLine("PASS AcknowledgedReleaseOnlyReportsNewFailures");
    }

    private static async Task CheckReleaseIncidentAsync(App app, string directory)
    {
        foreach (var interruption in Enum.GetValues<ReleaseInterruption>())
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = deadline.Token;
            await using var fixture = new BroadcastFixture(app, directory);
            var host = fixture.Host;
            await InterruptReleaseAsync(app, fixture, interruption, ReleaseFault.Partial, token);
            var details = fixture.OnlyReport();
            if (!details.Contains(App.Text("MouseButtonLeft")) || !details.Contains(string.Format(App.Text("ConfirmedInputPrefix"), 3)) ||
                (interruption == ReleaseInterruption.SecondButtonHeld && !details.Contains(App.Text("MouseButtonRight"))))
                throw new IOException(details);
            await AcknowledgeWindowReportAsync(host, details);
            if (app.StatusReports.Pending(host).Count != 0) throw new IOException("A duplicate release report survived acknowledgement.");
        }
        Console.WriteLine("PASS MouseReleaseFailureUsesOneIncident");
    }

    private sealed class MouseReleasePeer(params ReleaseFault?[] faults) : ISessionWire
    {
        private int releases;
        internal Task Completion { get; init; } = Task.CompletedTask;
        internal List<byte> Bytes { get; } = [];
        internal TaskCompletionSource Written { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public async ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (data.Span[^1] != 'm' || releases >= faults.Length)
            {
                Bytes.AddRange(data.ToArray());
                return data.Length;
            }
            var fault = faults[releases++];
            if (fault == ReleaseFault.Refused) throw new SerialBreakInProgressException();
            int count = fault switch { ReleaseFault.Zero => 0, ReleaseFault.Partial => 3, _ => data.Length };
            Bytes.AddRange(data[..count].ToArray());
            Written.TrySetResult();
            await Completion.WaitAsync(TimeSpan.FromSeconds(5));
            if (fault == ReleaseFault.Uncertain) throw new IOException("Release completion lost.");
            if (fault == ReleaseFault.CancelAfterWrite) await Task.Delay(Timeout.Infinite, token);
            return count;
        }

        public async ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token) =>
            await WriteSomeAsync(data, token);
        public void Dispose() { }
    }

    private static async Task CheckMouseReleaseIsNotReplayedAsync(App app, string directory)
    {
        foreach (var faults in new ReleaseFault?[][]
        {
            [ReleaseFault.Zero], [ReleaseFault.Partial], [ReleaseFault.Uncertain], [ReleaseFault.CancelAfterWrite],
            [ReleaseFault.Partial, ReleaseFault.Zero]
        })
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var token = deadline.Token;
            var peer = new MouseReleasePeer(faults);
            await using var fixture = new BroadcastFixture(app, directory);
            var host = fixture.Host;
            var (pane, press, session) = await fixture.PressMouseAsync(peer, token);
            if (faults.Length == 2)
            {
                await app.Broadcast.RouteMouseAsync(host, pane, 1, press with { Button = TerminalMouseButtons.Right });
                app.Broadcast.Stop(host);
                await fixture.WaitForStopAsync(token);
                app.Broadcast.StopMouse(pane, 1);
                string details = fixture.OnlyReport();
                Equal(Encoding.ASCII.GetString(peer.Bytes.ToArray()), "\u001b[<0;2;2M\u001b[<2;2;2M\u001b[<");
                string[] outcomes = details.Split(" · ");
                if (!outcomes.Any(item => item.Contains(App.Text("MouseButtonLeft")) &&
                    item.Contains(string.Format(App.Text("ConfirmedInputPrefix"), 3))) ||
                    !outcomes.Any(item => item.Contains(App.Text("MouseButtonRight")) && item.Contains(App.Text("BroadcastNotSent"))))
                    throw new IOException($"Lost an overlapping button result: {details}");
                continue;
            }
            var fault = faults[0];
            var release = app.Broadcast.RouteMouseAsync(host, pane, 1, press with { Release = true, Column = 3, Row = 4 });
            await peer.Written.Task.WaitAsync(token);
            if (fault == ReleaseFault.CancelAfterWrite) app.Broadcast.Stop(host);
            await release.WaitAsync(token);
            await fixture.WaitForStopAsync(token);
            app.Broadcast.StopMouse(pane, 1);
            bool canContinue = fault == ReleaseFault.Zero;
            try
            {
                await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
                if (!canContinue) throw new IOException($"Input followed an unsafe mouse release: {fault}.");
            }
            catch (TransportClosedException) when (!canContinue) { }
            string suffix = fault switch { ReleaseFault.Zero => "K", ReleaseFault.Partial => "\u001b[<", _ => "\u001b[<0;4;5m" };
            string expected = "\u001b[<0;2;2M" + suffix;
            string report = fixture.OnlyReport();
            string outcome = fault == ReleaseFault.Zero ? App.Text("BroadcastNotSent") :
                string.Format(App.Text("ConfirmedInputPrefix"), fault == ReleaseFault.Partial ? 3 : 0);
            if (Encoding.ASCII.GetString(peer.Bytes.ToArray()) != expected || !report.Contains(outcome) ||
                fault == ReleaseFault.CancelAfterWrite && report.Contains(App.Text("BroadcastSendTimedOut")))
                throw new IOException($"Incorrect release delivery for {fault}: {Convert.ToHexString(peer.Bytes.ToArray())}, {report}");
        }
    }

    private enum WriteFailure
    {
        ZeroSerial, HalfIac, ZeroAfterOpening, BreakAfterOpening, BreakThroughClose,
        StopWithZeroWrite, StopWithShortWrite, StopWithLostCompletion, StopWithFullWrite
    }

    private enum BroadcastOperation { Text, Paste }

    private static async Task CheckBroadcastDeliveryFailureAsync(App app, string directory)
    {
        foreach (var (failure, kind, expected) in new[]
        {
            (WriteFailure.ZeroSerial, BroadcastOperation.Text, "BroadcastNotSent"),
            (WriteFailure.ZeroSerial, BroadcastOperation.Paste, "BroadcastNotSent"),
            (WriteFailure.HalfIac, BroadcastOperation.Text, "NoticeBroadcastUncertain"),
            (WriteFailure.HalfIac, BroadcastOperation.Paste, "NoticeBroadcastUncertain"),
            (WriteFailure.ZeroAfterOpening, BroadcastOperation.Paste, "BroadcastPasteOpeningOnly"),
            (WriteFailure.BreakAfterOpening, BroadcastOperation.Paste, "BroadcastPasteFramingOnly"),
            (WriteFailure.BreakThroughClose, BroadcastOperation.Paste, "BroadcastPasteOpeningOnly"),
            (WriteFailure.StopWithZeroWrite, BroadcastOperation.Paste, "BroadcastPasteOpeningOnly"),
            (WriteFailure.StopWithShortWrite, BroadcastOperation.Paste, "PasteRemainderNotSent"),
            (WriteFailure.StopWithLostCompletion, BroadcastOperation.Paste, "NoticeBroadcastUncertain"),
            (WriteFailure.StopWithFullWrite, BroadcastOperation.Paste, "")
        })
        {
            bool serial = failure != WriteFailure.HalfIac;
            bool bracketed = failure is not (WriteFailure.ZeroSerial or WriteFailure.HalfIac);
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
            await using var fixture = new BroadcastFixture(app, directory);
            var host = fixture.Host;
            string name = failure.ToString();
            var wire = new IncompleteBroadcastWire(failure);
            var profile = serial ? ConnectionProfile.CreateSerial(name, new("COM254")) :
                ConnectionProfile.CreateTelnet(name, "127.0.0.1", transmitEncoding: "iso-8859-1");
            var (tab, session) = fixture.Add(wire, profile);
            fixture.Start();
            if (bracketed)
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), deadline.Token);
            string text = bracketed ? new string('B', 128) : serial ? "A" : "ÿ";
            bool sent;
            if (kind == BroadcastOperation.Paste)
            {
                using var paste = TerminalPaste.Create(text);
                var sending = app.Broadcast.PasteAsync(host, tab, paste, (_, _) =>
                    throw new InvalidOperationException("Unexpected paste preview."), new(0, 0, false), deadline.Token);
                if (wire.HoldBody)
                {
                    await wire.BodyStarted.Task.WaitAsync(deadline.Token);
                    app.Broadcast.StopPaste(host);
                    if (failure == WriteFailure.StopWithLostCompletion)
                        wire.Completion.SetException(new IOException("Completion lost."));
                    else wire.Completion.SetResult(failure switch
                    {
                        WriteFailure.StopWithZeroWrite => 0, WriteFailure.StopWithShortWrite => 3, _ => 128
                    });
                }
                sent = await sending != BroadcastInput.PasteOutcome.Stopped;
                if (wire.HoldBody)
                {
                    bool healthy = failure == WriteFailure.StopWithFullWrite;
                    if (sent || wire.ClosedFrame != healthy || app.Broadcast.CanStop(host) != healthy ||
                        app.StatusReports.Pending(host).Count != (healthy ? 0 : 1))
                        throw new IOException($"Stop Paste lost the in-flight outcome for {failure}.");
                    if (healthy) continue;
                }
            }
            else sent = await app.Broadcast.Send(host, new(TerminalInputKind.Text, text), deadline.Token)!;
            string label = TerminalTab.DialogTargetLabel(session);
            string details = fixture.OnlyReport();
            if (!details.Contains(label, StringComparison.Ordinal)) throw new IOException(details);
            string outcome = App.Text(expected);
            string other = expected != "NoticeBroadcastUncertain" ? App.Text("NoticeBroadcastUncertain") : App.Text("BroadcastNotSent");
            if (failure == WriteFailure.StopWithShortWrite && !details.Contains(string.Format(App.Text("ConfirmedInputPrefix"), 3)))
                throw new IOException(details);
            if (sent || !details.Contains(outcome, StringComparison.Ordinal) || details.Contains(other, StringComparison.Ordinal) ||
                wire.Accepted != (serial ? null : (byte)0xFF) || wire.ClosedFrame != (failure == WriteFailure.BreakAfterOpening))
                throw new InvalidOperationException($"Unexpected result for {failure}: {details}");
            if (failure == WriteFailure.BreakThroughClose &&
                !details.Contains(string.Format(App.Text("PasteCloseFailed"), App.Text("SerialBreakInProgress"))))
                throw new IOException($"Missing failed closing marker: {details}");
            await AcknowledgeWindowReportAsync(host, details);
            if (wire.Calls != (failure == WriteFailure.ZeroSerial ? 1 : 2)) throw new InvalidOperationException("Unexpected broadcast write count.");
        }
        Console.WriteLine("PASS BroadcastDistinguishesNoSubmissionFromAnUncertainWrite");
    }

    private sealed class IncompleteBroadcastWire(WriteFailure failure, bool refuseRemainder = false) : ISessionWire
    {
        internal bool HoldBody => failure is WriteFailure.StopWithZeroWrite or WriteFailure.StopWithShortWrite
            or WriteFailure.StopWithLostCompletion or WriteFailure.StopWithFullWrite;
        internal TaskCompletionSource BodyStarted { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource<int> Completion { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal int Calls { get; private set; }
        internal byte? Accepted { get; private set; }
        internal bool ClosedFrame { get; private set; }
        public ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
        {
            if (++Calls != 1)
            {
                if (HoldBody && buffer.Length == 128)
                {
                    BodyStarted.SetResult();
                    return new(Completion.Task.WaitAsync(token));
                }
                if (failure is WriteFailure.BreakAfterOpening or WriteFailure.BreakThroughClose && buffer.Length == 128)
                    throw new SerialBreakInProgressException();
                if (refuseRemainder || (failure == WriteFailure.ZeroAfterOpening && buffer.Length == 128)) return ValueTask.FromResult(0);
                throw new IOException("Synthetic write failure.");
            }
            if (buffer.Span.SequenceEqual("\u001b[200~"u8))
                return ValueTask.FromResult(buffer.Length);
            if (failure == WriteFailure.ZeroSerial) return ValueTask.FromResult(0);
            Accepted = buffer.Span[0];
            return ValueTask.FromResult(1);
        }
        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token) => ValueTask.FromResult(0);
        public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
        {
            if (ClosedFrame || !buffer.Span.SequenceEqual("\u001b[201~"u8)) throw new IOException("Unexpected paste frame.");
            if (failure == WriteFailure.BreakThroughClose) throw new SerialBreakInProgressException();
            ClosedFrame = true;
            return ValueTask.CompletedTask;
        }
        public void Dispose() { }
    }

    private static MenuItem Child(ItemsControl menu, string key) => menu.Items.OfType<MenuItem>()
        .Single(item => Equals(item.Header, App.Text(key)));
    private static MenuItem FindMenu(MainWindow window, string top, string child) =>
        Child(Child((Menu)window.FindName("mainMenu"), top), child);
    private static void Click(MenuItem menu) => menu.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent, menu));
    private static void OpenSubmenu(MenuItem menu) => menu.RaiseEvent(new RoutedEventArgs(MenuItem.SubmenuOpenedEvent, menu));

    private sealed class DeferredComposition(TerminalSurface source,
        TextCompositionAutoComplete completion = TextCompositionAutoComplete.Off) :
        TextComposition(InputManager.Current, source, "discarded", completion)
    {
        // The integration test explicitly delivers the late completion event after focus moves.
        public override void Complete() { }
    }
}
