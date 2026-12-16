using System.ComponentModel;
using System.IO;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Automation.Provider;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static Window? interruptTransferReportFor;

    private static async Task CheckTransferWindowClose(string directory, int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(45));
        string profilePath = Path.Combine(directory, "transfer-close.ttty");
        await ConnectionProfile.CreateSsh("Transfer close", "127.0.0.1", "tabtty-sftp", port).SaveNewAsync(profilePath, deadline.Token);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        await using var session = await TerminalSession.ConnectAsync(profilePath, deadline.Token, interaction);
        using var client = await session.OpenFileTransferAsync(deadline.Token);
        var files = new TransferFiles(client, session.FileTransferWait);
        TransferPath remote = await files.ResolveAsync(true, ".", null, deadline.Token);
        if (remote.Remote is null)
            throw new InvalidOperationException("The transfer fixture did not open a real SFTP directory.");

        var idle = new FileOperationOwnership();
        var quietWindow = OpenDisconnected(idle);
        bool veto = true;
        void CheckDismissal(object? _, CancelEventArgs args) => args.Cancel = veto;
        quietWindow.Closing += CheckDismissal;
        try
        {
            var first = quietWindow.CloseWithTerminalAsync();
            if (!ReferenceEquals(first, quietWindow.CloseWithTerminalAsync()))
                throw new InvalidOperationException("Repeated terminal closes did not join the active transfer close.");
            if ((await first.WaitAsync(deadline.Token)).Status != TransferWindowCloseStatus.DismissalRejected || !quietWindow.IsVisible)
                throw new InvalidOperationException("A cancelled WPF dismissal was reported as a closed transfer window.");
            veto = false;
            if (!(await quietWindow.CloseWithTerminalAsync().WaitAsync(deadline.Token)).Dismissed || quietWindow.IsVisible)
                throw new InvalidOperationException("An idle transfer window did not close after the veto was removed.");
        }
        finally
        {
            quietWindow.Closing -= CheckDismissal;
            if (quietWindow.IsVisible) quietWindow.Close();
        }

        var owner = new FileOperationOwnership();
        var provider = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        owner.Track(provider.Task);
        var pendingWindow = OpenDisconnected(owner);
        bool sawReport = false;
        var acknowledge = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(50) };
        acknowledge.Tick += (_, _) =>
        {
            Window? report = pendingWindow.OwnedWindows.Cast<Window>().FirstOrDefault(window => window.IsVisible);
            if (report is null) return;
            sawReport = FindControls<TextBlock>(report).Any(text => text.Text.StartsWith(App.Text("SftpUnknownOutcome"), StringComparison.Ordinal));
            report.Close();
        };
        acknowledge.Start();
        try
        {
            var close = pendingWindow.CloseWithTerminalAsync();
            if (close.IsCompleted || !ReferenceEquals(close, pendingWindow.CloseWithTerminalAsync()))
                throw new InvalidOperationException("Pending transfer cleanup did not have one shared close operation.");
            // A second click on the title bar must not bypass the report.
            pendingWindow.Close();
            if (!pendingWindow.IsVisible)
                throw new InvalidOperationException("A title-bar close bypassed pending transfer cleanup.");
            TransferWindowCloseResult result = await close.WaitAsync(deadline.Token);
            if (!sawReport || !result.Dismissed || !result.ProviderPending || !owner.IsBusy || pendingWindow.IsVisible)
                throw new InvalidOperationException("Dismissal failed to report uncertainty or released the provider too early.");
            provider.SetResult();
            while (owner.IsBusy) await Task.Delay(10, deadline.Token);
        }
        finally
        {
            acknowledge.Stop();
            provider.TrySetResult();
            if (pendingWindow.IsVisible) pendingWindow.Close();
        }

        EventManager.RegisterClassHandler(typeof(Window), FrameworkElement.LoadedEvent,
            new RoutedEventHandler((sender, _) =>
            {
                if (sender is Window report && interruptTransferReportFor is { } ownerWindow && report.Owner == ownerWindow)
                    report.Close();
            }));
        var unresolvedOwner = new FileOperationOwnership();
        unresolvedOwner.RequireRefresh();
        var unresolvedWindow = OpenDisconnected(unresolvedOwner);
        var lateWork = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
        typeof(FileTransferWindow).GetMethod("Observe", System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic)!
            .Invoke(unresolvedWindow, [lateWork.Task]);
        interruptTransferReportFor = unresolvedWindow;
        try
        {
            unresolvedWindow.Close();
            TransferWindowCloseResult result = await unresolvedWindow.CloseWithTerminalAsync().WaitAsync(deadline.Token);
            if (result.Status != TransferWindowCloseStatus.ReportFailed || !unresolvedWindow.IsVisible)
                throw new InvalidOperationException("A report closed before rendering must leave the transfer results visible.");
            if (!FindControls<TextBlock>(unresolvedWindow).Any(label => label.Text == App.Text("SftpCloseReportFailed")))
                throw new InvalidOperationException("A report presentation failure did not explain why closing stopped.");
            lateWork.TrySetResult("SftpDisconnected");
            await unresolvedWindow.Dispatcher.InvokeAsync(() => { }, DispatcherPriority.ContextIdle);
            if (!FindControls<TextBlock>(unresolvedWindow).Any(label => label.Text == App.Text("SftpCloseReportFailed")))
                throw new InvalidOperationException("Late operation cleanup hid the reason the transfer window stayed open.");
            interruptTransferReportFor = null;
            DisplayFreshListings(unresolvedOwner);
            if (!(await unresolvedWindow.CloseWithTerminalAsync().WaitAsync(deadline.Token)).Dismissed)
                throw new InvalidOperationException("The transfer window could not be closed after late cleanup.");
        }
        finally
        {
            lateWork.TrySetResult("SftpDisconnected");
            interruptTransferReportFor = null;
            DisplayFreshListings(unresolvedOwner);
            if (unresolvedWindow.IsVisible) unresolvedWindow.Close();
        }

        var app = (App)Application.Current;
        bool previousAutoClose = app.AutoCloseDisconnectedTabs;
        try
        {
            await CheckDisconnectedTransferAsync(autoClose: false);
            await CheckDisconnectedTransferAsync(autoClose: true);
        }
        finally { await SetAutoClose(previousAutoClose); }

        async Task CheckDisconnectedTransferAsync(bool autoClose)
        {
            await SetAutoClose(autoClose);
            var host = new MainWindow(app) { ShowActivated = false, ShowInTaskbar = false };
            host.OpenForm("Settings", _ => { });
            var tab = new TerminalTab(profilePath, interaction);
            host.AddTerminalTab(tab);
            host.Show();
            var tabs = (TabControl)host.FindName("tabs");
            var item = (TabItem)tabs.SelectedItem;
            tab.Start();
            try
            {
                while (!tab.CanTransfer) await Task.Delay(10, deadline.Token);
                tab.OpenFileTransfer();
                var transfer = tab.TransferWindow ?? throw new InvalidOperationException("The SSH tab did not create a transfer window.");
                if (!transfer.IsVisible) throw new InvalidOperationException("The transfer window is not visible.");
                transfer.WindowState = WindowState.Minimized;
                tab.OpenFileTransfer();
                if (!ReferenceEquals(tab.TransferWindow, transfer) || transfer.WindowState == WindowState.Minimized ||
                    Application.Current.Windows.OfType<FileTransferWindow>().Count(window => window.IsVisible) != 1)
                    throw new InvalidOperationException("Reopening the transfer created another window or left the existing one minimized.");
                if (!autoClose) await CheckListedPathsAsync(transfer);
                tab.Disconnect();
                await tab.Completion.WaitAsync(deadline.Token);
                if (!autoClose)
                {
                    if (!tabs.Items.Contains(item) || !transfer.IsVisible)
                        throw new InvalidOperationException("A retained disconnected tab lost its transfer results.");
                    host.UpdateLayout();
                    var strip = (Border)tabs.Template.FindName("tabStripRow", tabs);
                    var bulk = (MenuItem)strip.ContextMenu.Items[0];
                    bool dismissalAttempted = false;
                    void RejectDismissal(object? _, CancelEventArgs args)
                    {
                        dismissalAttempted = true;
                        args.Cancel = true;
                    }
                    transfer.Closing += RejectDismissal;
                    try
                    {
                        bulk.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent));
                        while (!dismissalAttempted || tab.ClosePending) await Task.Delay(10, deadline.Token);
                        if (!tabs.Items.Contains(item) || !transfer.IsVisible || tab.AiSession is not { } retained)
                            throw new InvalidOperationException("Failed transfer dismissal removed its terminal or retained results.");
                        _ = await retained.GetOutputAsync(deadline.Token);
                    }
                    finally { transfer.Closing -= RejectDismissal; }
                    bulk.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent));
                }
                while (tabs.Items.Contains(item) || transfer.IsVisible) await Task.Delay(10, deadline.Token);
                if (!host.IsVisible || tabs.Items.Count != 1)
                    throw new InvalidOperationException("Closing a disconnected tab affected its settings tab.");
            }
            finally
            {
                tab.Disconnect();
                await tab.Completion.WaitAsync(TimeSpan.FromSeconds(5));
                if (host.IsVisible) host.Close();
            }
        }

        async Task CheckListedPathsAsync(FileTransferWindow transfer)
        {
            transfer.UpdateLayout();
            var editors = TransferPathEditors(transfer).ToArray();
            var filters = FindControls<TextBox>(transfer).Where(field => AutomationProperties.GetLabeledBy(field) is Label label &&
                Equals(label.Content, App.Text("TransferNameFilter"))).ToArray();
            var lists = FindControls<ListView>(transfer).ToArray();
            if (filters.Length != 2 || lists.Length != 2)
                throw new InvalidOperationException("Each transfer pane needs one name filter and one list.");
            foreach (var (filter, list) in filters.Zip(lists))
            {
                if (filter.Parent is not DockPanel filterBar || DockPanel.GetDock(filterBar) != Dock.Top ||
                    list.Parent is not Grid { Parent: DockPanel { Parent: Border frame } listing } ||
                    filterBar.Parent != listing || frame.BorderBrush is null || frame.BorderThickness != new Thickness(1) ||
                    frame.CornerRadius != new CornerRadius(0) || list.BorderThickness != new Thickness(0))
                    throw new InvalidOperationException("The name filter and list did not share one rectangular frame.");
            }
            var localList = lists[0];
            var remoteList = lists[1];
            var buttons = FindControls<Button>(transfer).ToArray();
            var upload = buttons.Single(button => AutomationProperties.GetName(button) == App.Text("TransferUpload"));
            var download = buttons.Single(button => AutomationProperties.GetName(button) == App.Text("TransferDownload"));
            var create = buttons.Where(button => Equals(button.Content, App.Text("TransferNewFolder"))).ToArray();
            var retry = buttons.Single(button => Equals(button.Content, App.Text("TransferRetry")));
            var cancel = buttons.Single(button => Equals(button.Content, App.Text("Cancel")));
            var layout = (FrameworkElement)transfer.Content;
            if (!Equals(upload.Content, "＞") || !Equals(download.Content, "＜") ||
                upload.TranslatePoint(new Point(), layout).X < localList.TranslatePoint(new Point(localList.ActualWidth, 0), layout).X ||
                download.TranslatePoint(new Point(download.ActualWidth, 0), layout).X > remoteList.TranslatePoint(new Point(), layout).X ||
                !ReferenceEquals(retry.Parent, cancel.Parent) || Math.Abs(cancel.TranslatePoint(new Point(cancel.ActualWidth, 0), layout).X - (layout.ActualWidth - 12)) > 1 ||
                buttons.Any(button => Equals(button.Content, App.Text("TransferRename")) || Equals(button.Content, App.Text("TransferDelete"))))
                throw new InvalidOperationException("The transfer controls did not use the center arrows, right-aligned footer, and row menus.");
            if (Math.Abs(upload.ActualWidth - upload.ActualHeight) > 1 ||
                Math.Abs(download.ActualWidth - download.ActualHeight) > 1)
                throw new InvalidOperationException("The transfer direction buttons were not square.");
            while (!create[1].IsEnabled) await Task.Delay(10, deadline.Token);
            editors[0].Text = directory;
            Press(editors[0], Key.Enter);
            while (!localList.IsEnabled || localList.Items.Count == 0) await Task.Delay(10, deadline.Token);
            localList.SelectedIndex = 0;
            if (!upload.IsEnabled || !await CanDeleteSelectedAsync(localList))
                throw new InvalidOperationException("The listed directory and its selection did not enable file actions.");
            string listedRemote = editors[1].Text;
            editors[1].Text = listedRemote + "/another-folder";
            if (upload.IsEnabled || create[1].IsEnabled || !await CanDeleteSelectedAsync(localList))
                throw new InvalidOperationException("A pending destination still allowed an upload or remote folder creation.");
            Press(editors[1], Key.Escape);
            if (editors[1].Text != listedRemote || !upload.IsEnabled)
                throw new InvalidOperationException("Restoring the listed destination did not restore the transfer action.");
            string missing = Path.Combine(directory, "missing-folder");
            editors[0].Text = missing;
            Press(editors[0], Key.Enter);
            while (!FindControls<TextBlock>(transfer).Any(text => text.Text == App.Text("SftpMissing")))
                await Task.Delay(10, deadline.Token);
            if (editors[0].Text != missing || localList.IsEnabled || upload.IsEnabled || await CanDeleteSelectedAsync(localList))
                throw new InvalidOperationException("Failed navigation still exposed operations on the previous directory.");
            Press(editors[0], Key.Escape);
            if (editors[0].Text != directory || !upload.IsEnabled || !await CanDeleteSelectedAsync(localList))
                throw new InvalidOperationException("The former listing did not resume after cancelling failed navigation.");
            Console.WriteLine("PASS SftpOperationsRequireListedPaths");

            string dropSource = Directory.CreateDirectory(Path.Combine(directory, "drop-source")).FullName;
            Directory.CreateDirectory(Path.Combine(dropSource, "inbox"));
            await File.WriteAllTextAsync(Path.Combine(dropSource, "note.txt"), "SFTP drop fixture", deadline.Token);
            await File.WriteAllTextAsync(Path.Combine(dropSource, "other.txt"), "SFTP drop onto a file", deadline.Token);
            editors[0].Text = dropSource;
            Press(editors[0], Key.Enter);
            while (!localList.IsEnabled || localList.Items.Count != 3) await Task.Delay(10, deadline.Token);
            localList.SelectedIndex = 0; // Folders precede files in both panes.
            upload.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            while (!remoteList.IsEnabled || remoteList.Items.Count != 1 || !create[1].IsEnabled)
                await Task.Delay(10, deadline.Token);
            transfer.UpdateLayout();
            var folderRow = (ListViewItem)remoteList.ItemContainerGenerator.ContainerFromIndex(0);
            double folderHeight = folderRow.ActualHeight;
            if (folderRow.MinHeight != 24)
                throw new InvalidOperationException("File transfer did not use the compact management row height.");
            localList.SelectedIndex = 1;
            var drag = StartFileDrag();
            long revision = transfer.OperationRevision;
            if (RouteDrag(remoteList, DragDrop.DragEnterEvent, drag) != DragDropEffects.Copy ||
                RouteDrag(folderRow, DragDrop.DropEvent, drag) != DragDropEffects.None || transfer.OperationRevision != revision)
                throw new InvalidOperationException("A drop on a folder absent from the last preview was accepted.");
            const DragDropKeyStates shift = DragDropKeyStates.ShiftKey;
            const DragDropKeyStates ctrl = DragDropKeyStates.ControlKey;
            const DragDropKeyStates alt = DragDropKeyStates.AltKey;
            foreach (var modifiers in new[] { alt, ctrl | shift })
            {
                drag = StartFileDrag();
                if (RouteDrag(folderRow, DragDrop.DragOverEvent, drag) != DragDropEffects.Copy ||
                    RouteDrag(folderRow, DragDrop.DropEvent, drag, modifiers) != DragDropEffects.None ||
                    folderRow.ReadLocalValue(Control.BorderBrushProperty) != DependencyProperty.UnsetValue || transfer.OperationRevision != revision)
                    throw new InvalidOperationException($"A drop with {modifiers} was accepted or retained its folder outline.");
            }
#pragma warning disable WPF0001 // Confirm the drop outline in both Fluent themes.
            var app = (App)Application.Current;
            var previousTheme = app.ThemeMode;
            try
            {
                foreach (var theme in new[] { ThemeMode.Dark, ThemeMode.Light })
                {
                    app.ThemeMode = theme;
                    transfer.UpdateLayout();
                    CheckAddressEditors();
                    folderRow = (ListViewItem)remoteList.ItemContainerGenerator.ContainerFromIndex(0);
                    var localFolder = RowIcon(localList, 0);
                    var localFile = RowIcon(localList, 1);
                    var remoteFolder = RowIcon(remoteList, 0);
                    if (localFolder.Data is null || localFile.Data is null ||
                        Equals(localFolder.Data, localFile.Data) || !Equals(localFolder.Data, remoteFolder.Data) ||
                        !Equals(remoteFolder.Stroke, folderRow.Foreground))
                        throw new InvalidOperationException($"Transfer rows did not show distinct themed file and folder icons in {theme} mode.");
                    drag = StartFileDrag();
                    var background = folderRow.Background;
                    var foreground = folderRow.Foreground;
                    var effect = RouteDrag(folderRow, DragDrop.DragOverEvent, drag);
                    object outline = folderRow.TryFindResource("ListViewItemPillFillBrush");
                    if (effect != DragDropEffects.Copy ||
                        !Equals(folderRow.Background, background) || !Equals(folderRow.Foreground, foreground) ||
                        outline is not System.Windows.Media.Brush ||
                        !Equals(folderRow.BorderBrush, outline))
                        throw new InvalidOperationException($"Drop preview in {theme} mode: effect {effect}, outline {folderRow.BorderBrush} (expected {outline}), " +
                            $"background {background} → {folderRow.Background}, foreground {foreground} → {folderRow.Foreground}.");
                    if (RouteDrag(folderRow, DragDrop.DragOverEvent, drag, ctrl | shift) != DragDropEffects.None ||
                        folderRow.ReadLocalValue(Control.BorderBrushProperty) != DependencyProperty.UnsetValue ||
                        FindControls<TextBlock>(transfer).Any(text => text.Text.Contains("/home/inbox", StringComparison.Ordinal)))
                        throw new InvalidOperationException("Holding Ctrl and Shift did not clear the folder drop preview.");
                    RouteDrag(folderRow, DragDrop.DragOverEvent, drag);
                    RouteDrag(folderRow, DragDrop.DragLeaveEvent, drag);
                    if (folderRow.ReadLocalValue(Control.BorderBrushProperty) != DependencyProperty.UnsetValue)
                        throw new InvalidOperationException("Leaving the folder did not clear its drop outline.");
                }
            }
            finally { app.ThemeMode = previousTheme; }
#pragma warning restore WPF0001
            transfer.UpdateLayout();
            folderRow = (ListViewItem)remoteList.ItemContainerGenerator.ContainerFromIndex(0);
            drag = StartFileDrag();
            if (RouteDrag(folderRow, DragDrop.DragOverEvent, drag) != DragDropEffects.Copy ||
                folderRow.ReadLocalValue(Control.BorderBrushProperty) == DependencyProperty.UnsetValue ||
                !FindControls<TextBlock>(transfer).Any(text => text.Text.Contains("/home/inbox", StringComparison.Ordinal)) ||
                RouteDrag(folderRow, DragDrop.DropEvent, drag) != DragDropEffects.Copy || transfer.OperationRevision == revision)
                throw new InvalidOperationException("The folder shown by the drop preview did not accept the source file.");
            while (!remoteList.IsEnabled || !create[1].IsEnabled) await Task.Delay(10, deadline.Token);
            remoteList.SelectedIndex = 0;
            Press(remoteList, Key.Enter);
            while (!remoteList.IsEnabled || editors[1].Text != "/home/inbox") await Task.Delay(10, deadline.Token);
            remoteList.SelectedValuePath = "Name";
            remoteList.SelectedIndex = 0;
            if (remoteList.Items.Count != 1 || !Equals(remoteList.SelectedValue, "note.txt"))
                throw new InvalidOperationException("The SFTP server did not list note.txt in the previewed folder.");
            Console.WriteLine("PASS SftpDropRequiresPreviewedFolder");

            _ = transfer.Dispatcher.BeginInvoke(() => create[1].RaiseEvent(new RoutedEventArgs(Button.ClickEvent)));
            var nameDialog = await WaitForTransferDialogAsync("TransferNewFolder");
            try
            {
                var nameField = FindControls<TextBox>(nameDialog).Single(field => !field.IsReadOnly);
                if (AutomationProperties.GetLabeledBy(nameField) is not Label { Content: TextBlock nameLabel } ||
                    nameLabel.Text != App.Text("TransferName") ||
                    !FindControls<Button>(nameDialog).Any(button => Equals(button.Content, App.Text("CreateTransferFolder")) && !button.IsEnabled))
                    throw new InvalidOperationException("The name dialog did not expose its field and keep Create unavailable for an empty name.");
                if (!FindControls<Button>(nameDialog).Any(button => Equals(button.Content, App.Text("Cancel")) && button.IsCancel))
                    throw new InvalidOperationException("The name dialog had no cancellation action.");
            }
            finally { nameDialog.Close(); }

            await WaitForListsAsync(() => true);
            localList.SelectedValuePath = "Name";
            localList.SelectedValue = "note.txt";
            if (!upload.IsEnabled || !Equals(localList.SelectedValue, "note.txt"))
                throw new InvalidOperationException("The duplicate upload fixture did not select note.txt.");
            _ = transfer.Dispatcher.BeginInvoke(() => upload.RaiseEvent(new RoutedEventArgs(Button.ClickEvent)));
            var irreversible = await WaitForTransferDialogAsync("TransferContinue");
            if (!FindControls<TextBlock>(irreversible).Any(text => text.Text == App.Text("TransferIrreversible")) ||
                !FindControls<Button>(irreversible).Single(button => button.IsDefault).IsCancel)
                throw new InvalidOperationException("The irreversible transfer warning did not offer Cancel as the default.");
            FindControls<Button>(irreversible).Single(button => Equals(button.Content, App.Text("TransferContinue")))
                .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            var overwrite = await WaitForTransferDialogAsync("TransferOverwrite");
            try
            {
                overwrite.UpdateLayout();
                var values = FindControls<DialogText>(overwrite).ToArray();
                CheckDialogFieldLayout(overwrite, null, values);
                overwrite.Width = 300;
                overwrite.MaxHeight = 250;
                CheckDialogFieldLayout(overwrite, false, values);
                var skip = FindControls<Button>(overwrite).Single(button => Equals(button.Content, App.Text("TransferSkip")));
                if (values.Length != 6 || !values[0].Text.EndsWith("note.txt", StringComparison.Ordinal) ||
                    values[3].Text != "/home/inbox/note.txt" || !FindControls<Button>(overwrite).Single(button => button.IsDefault).IsCancel ||
                    ((FormView)overwrite.Content).Body.IsAncestorOf(skip))
                    throw new InvalidOperationException("The overwrite dialog did not keep the comparison and safe action accessible.");
                skip.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            }
            finally { if (overwrite.IsVisible) overwrite.Close(); }
            await WaitForListsAsync(() => remoteList.Items.Count == 1);
            Console.WriteLine("PASS SftpNameAndOverwriteUseSharedDialogs");

            transfer.UpdateLayout();
            var fileRow = (ListViewItem)remoteList.ItemContainerGenerator.ContainerFromIndex(0);
            if (fileRow.ActualHeight != folderHeight || !Equals(RowIcon(remoteList, 0).Data, RowIcon(localList, 1).Data))
                throw new InvalidOperationException("Transfer rows did not use the same height and file icon in both panes.");
            localList.SelectedIndex = 2;
            drag = StartFileDrag();
            if (RouteDrag(fileRow, DragDrop.DragOverEvent, drag, ctrl) != DragDropEffects.Copy ||
                fileRow.ReadLocalValue(Control.BorderBrushProperty) != DependencyProperty.UnsetValue ||
                RouteDrag(fileRow, DragDrop.DropEvent, drag, ctrl) != DragDropEffects.Copy)
                throw new InvalidOperationException("Dropping on a file must target the displayed folder without highlighting the file.");
            while (!remoteList.IsEnabled || remoteList.Items.Count != 2 || !create[1].IsEnabled)
                await Task.Delay(10, deadline.Token);
            remoteList.SelectedIndex = 1;
            if (!Equals(remoteList.SelectedValue, "other.txt") || !File.Exists(Path.Combine(dropSource, "other.txt")))
                throw new InvalidOperationException("Dropping on the file did not copy into its displayed folder.");

            string copySource = Path.Combine(dropSource, "clipboard.txt");
            string moveSource = Directory.CreateDirectory(Path.Combine(dropSource, "clipboard-folder")).FullName;
            await File.WriteAllTextAsync(copySource, "clipboard copy", deadline.Token);
            await File.WriteAllTextAsync(Path.Combine(moveSource, "move.txt"), "clipboard move", deadline.Token);
            Press(editors[0], Key.Enter);
            await WaitForListsAsync(() => localList.Items.Count == 5);
            localList.SelectedValuePath = "Name";
            localList.SelectedValue = "note.txt";
            localList.SelectedItems.Add(localList.Items.Cast<object>().Single(row => RowName(row) == "other.txt"));
            filters[0].Text = "NOTE.TXT";
            if (localList.Items.Count != 1 || !Equals(localList.SelectedValue, "note.txt") || localList.SelectedItems.Count != 1 ||
                remoteList.Items.Count != 2 || filters[1].Text.Length != 0)
                throw new InvalidOperationException("Local filtering did not preserve the visible selection and isolate the panes.");
            filters[1].Text = "OTHER.TXT";
            if (remoteList.Items.Count != 0 || localList.Items.Count != 1 ||
                !FindControls<Label>(transfer).Any(label => label.IsVisible && Equals(label.Content, App.Text("TransferNoNameMatches"))))
                throw new InvalidOperationException("Remote filtering did not distinguish filename case or display the empty result.");
            Press(editors[0], Key.Enter);
            await WaitForListsAsync(() => localList.Items.Count == 1);
            if (filters[0].Text != "NOTE.TXT" || filters[1].Text != "OTHER.TXT")
                throw new InvalidOperationException("Refreshing the local listing lost one of the filters.");
            var clearFilters = buttons.Where(button => Equals(button.Content, App.Text("TransferClearNameFilter"))).ToArray();
            clearFilters[0].RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            clearFilters[1].RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            if (localList.Items.Count != 5 || remoteList.Items.Count != 2 || localList.SelectedItems.Count > 1)
                throw new InvalidOperationException("Clearing a filter did not restore the listing or restored a hidden selection.");
            Console.WriteLine("PASS SftpIndependentNameFilters");
            localList.SelectedValue = "note.txt";
            localList.SelectedItems.Add(localList.Items.Cast<object>().Single(row => RowName(row) == "other.txt"));
            transfer.UpdateLayout();
            var selectedRow = (ListViewItem)localList.ItemContainerGenerator.ContainerFromItem(localList.SelectedItem);
            if (!await OpenFileMenuAsync(localList, selectedRow))
                throw new InvalidOperationException("The selected row's menu did not open or closed before inspection.");
            if (localList.SelectedItems.Count != 2)
                throw new InvalidOperationException($"Expected two selected rows, found {localList.SelectedItems.Count}.");
            if (MenuCommand(localList, "TransferRename").IsEnabled || !MenuCommand(localList, "TransferDelete").IsEnabled)
                throw new InvalidOperationException("A multi-selection must disable Rename and allow Delete.");
            _ = transfer.Dispatcher.BeginInvoke(() => InvokeMenu(localList, "TransferDelete"));
            var delete = await WaitForTransferDialogAsync("TransferDelete");
            try
            {
                var values = FindControls<DialogText>(delete).ToDictionary(
                    value => ((TextBlock)AutomationProperties.GetLabeledBy(value)).Text, value => value.Text);
                if (values[App.Text("TransferPath") + ":"] != PermissionDisplay.Literal(dropSource) ||
                    !values[App.Text("TransferSelectedItems") + ":"].ReplaceLineEndings("\n").Split('\n')
                        .ToHashSet().SetEquals(["note.txt", "other.txt"]))
                    throw new InvalidOperationException("The delete confirmation did not separate the folder and selected names.");
            }
            finally { delete.Close(); }
            await WaitForListsAsync(() => localList.Items.Count == 5);
            transfer.UpdateLayout();
            var copyRow = (ListViewItem)localList.ItemContainerGenerator.ContainerFromItem(
                localList.Items.Cast<object>().Single(row => RowName(row) == "clipboard.txt"));
            if (!await OpenFileMenuAsync(localList, copyRow) || localList.SelectedItems.Count != 1 ||
                !Equals(localList.SelectedValue, "clipboard.txt") || !MenuCommand(localList, "TransferRename").IsEnabled)
                throw new InvalidOperationException("The row menu did not select the item under the pointer.");
            InvokeMenu(localList, "Copy");
            if (!ApplicationCommands.Paste.CanExecute(null, localList) || !ApplicationCommands.Paste.CanExecute(null, remoteList))
                throw new InvalidOperationException("Paste was not available on both sides.");
            ApplicationCommands.Paste.Execute(null, remoteList);
            await WaitForListsAsync(() => remoteList.Items.Count == 3);
            if (!File.Exists(copySource) || !HasRow(remoteList, "clipboard.txt"))
                throw new InvalidOperationException("Copy and Paste did not leave the original after transferring.");

            localList.SelectedValue = "clipboard-folder/";
            if (!ApplicationCommands.Cut.CanExecute(null, localList))
                throw new InvalidOperationException("The selected folder did not offer the cut shortcut.");
            ApplicationCommands.Cut.Execute(null, localList);
            if (!Directory.Exists(moveSource))
                throw new InvalidOperationException("Cut removed the source folder before Paste.");
            if (!await OpenFileMenuAsync(remoteList, remoteList))
                throw new InvalidOperationException("The remote background menu did not open after Cut.");
            if (!MenuCommand(remoteList, "Paste").IsEnabled)
                throw new InvalidOperationException("The remote background menu disabled Paste after Cut.");
            if (MenuCommand(remoteList, "TransferDelete").Visibility != Visibility.Collapsed)
                throw new InvalidOperationException("The remote background menu exposed Delete after Cut.");
            InvokeMenu(remoteList, "Paste");
            await WaitForListsAsync(() => remoteList.Items.Count == 4);
            if (Directory.Exists(moveSource) || !HasRow(remoteList, "clipboard-folder/"))
                throw new InvalidOperationException("Cross-pane cut did not remove the transferred source folder.");
            if (!await OpenFileMenuAsync(remoteList, remoteList) || !MenuCommand(remoteList, "TransferUndo").IsEnabled ||
                MenuCommand(remoteList, "TransferRedo").IsEnabled)
                throw new InvalidOperationException("The remote list background did not expose the undoable move.");
            string previousLanguage = app.LanguageChoice;
            try
            {
                foreach (var (language, undoLabel, redoLabel, filterLabel) in new[]
                {
                    ("ja", "元に戻す", "やり直す", "名前でフィルター: "), ("en", "Undo", "Redo", "Filter by name: "),
                })
                {
                    remoteList.ContextMenu.IsOpen = false;
                    await app.SaveSettingsAsync(app.SettingsRevision, new(Language: language));
                    if (filters.Any(filter => AutomationProperties.GetLabeledBy(filter) is not Label { Content: string label } ||
                        label != filterLabel))
                        throw new InvalidOperationException($"The name filter did not use the {language} label.");
                    while (!await OpenFileMenuAsync(remoteList, remoteList)) await Task.Delay(10, deadline.Token);
                    if (MenuCommand(remoteList, "TransferUndo") is not { Header: string undoHeader, InputGestureText: "Ctrl+Z" } ||
                        MenuCommand(remoteList, "TransferRedo") is not { Header: string redoHeader, InputGestureText: "Ctrl+Y" } ||
                        undoHeader != undoLabel || redoHeader != redoLabel)
                        throw new InvalidOperationException($"The history menu did not use the {language} shortcuts under de-DE.");
                }
            }
            finally
            {
                remoteList.ContextMenu.IsOpen = false;
                await app.SaveSettingsAsync(app.SettingsRevision, new(Language: previousLanguage));
            }
            while (!await OpenFileMenuAsync(remoteList, remoteList)) await Task.Delay(10, deadline.Token);
            InvokeHistoryMenu(remoteList, "TransferUndo");
            await WaitForListsAsync(() => Directory.Exists(moveSource) && !HasRow(remoteList, "clipboard-folder/"));
            if (!await OpenFileMenuAsync(localList, localList) || MenuCommand(localList, "TransferUndo").IsEnabled ||
                !MenuCommand(localList, "TransferRedo").IsEnabled)
                throw new InvalidOperationException("The local list background did not expose the redoable move.");
            InvokeHistoryMenu(localList, "TransferRedo");
            await WaitForListsAsync(() => !Directory.Exists(moveSource) && HasRow(remoteList, "clipboard-folder/"));

            remoteList.SelectedValue = "clipboard.txt";
            ApplicationCommands.Copy.Execute(null, remoteList);
            if (!ApplicationCommands.Paste.CanExecute(null, localList))
                throw new InvalidOperationException("The copy shortcut did not capture a remote item.");
            ApplicationCommands.Cut.Execute(null, remoteList);
            string downloadTarget = Directory.CreateDirectory(Path.Combine(directory, "clipboard-download")).FullName;
            filters[0].Text = "*.txt";
            editors[0].Text = downloadTarget;
            Press(editors[0], Key.Enter);
            await WaitForListsAsync(() => editors[0].Text == downloadTarget && localList.Items.Count == 0);
            if (filters[0].Text.Length != 0)
                throw new InvalidOperationException("Moving to another folder did not clear the local filter.");
            ApplicationCommands.Paste.Execute(null, localList);
            await WaitForListsAsync(() => localList.Items.Count == 1);
            if (HasRow(remoteList, "clipboard.txt") ||
                await File.ReadAllTextAsync(Path.Combine(downloadTarget, "clipboard.txt"), deadline.Token) != "clipboard copy")
                throw new InvalidOperationException("Cut and Paste did not move the remote file to the newly listed local folder.");
            ApplicationCommands.Undo.Execute(null, localList);
            await WaitForListsAsync(() => !HasRow(localList, "clipboard.txt") && HasRow(remoteList, "clipboard.txt"));
            ApplicationCommands.Redo.Execute(null, remoteList);
            await WaitForListsAsync(() => HasRow(localList, "clipboard.txt") && !HasRow(remoteList, "clipboard.txt"));
            Console.WriteLine("PASS SftpClipboardCopiesAndMovesAcrossPanes");

            remoteList.SelectedValue = "other.txt";
            drag = transfer.CreateDragData(remoteList, remoteList.SelectedItem)
                ?? throw new InvalidOperationException("The selected remote file could not start a drag.");
            string movePreview = string.Format(App.Text("TransferMoveDropTarget"), PermissionDisplay.Literal(downloadTarget));
            foreach (var modifiers in new[] { shift, shift | alt, ctrl | alt, ctrl | shift | alt })
            {
                if (RouteDrag(localList, DragDrop.DragOverEvent, drag, modifiers) != DragDropEffects.Move ||
                    !FindControls<TextBlock>(transfer).Any(text => text.Text == movePreview))
                    throw new InvalidOperationException($"A drag with {modifiers} did not preview a move.");
            }
            if (RouteDrag(localList, DragDrop.DropEvent, drag, ctrl | shift | alt) != DragDropEffects.Move)
                throw new InvalidOperationException("A drop with all three modifiers did not accept a move.");
            await WaitForListsAsync(() => localList.Items.Count == 2);
            if (HasRow(remoteList, "other.txt") ||
                await File.ReadAllTextAsync(Path.Combine(downloadTarget, "other.txt"), deadline.Token) != "SFTP drop onto a file")
                throw new InvalidOperationException("The drop did not move the file from the remote pane to the local pane.");
            Console.WriteLine("PASS SftpDropModifiersAndEntryIcons");

            localList.SelectedValue = "clipboard.txt";
            long menuRevision = transfer.OperationRevision;
            var dropChoices = await OpenDropMenuAsync(localList, remoteList);
            dropChoices[2].RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent));
            if (transfer.OperationRevision != menuRevision || HasRow(remoteList, "clipboard.txt"))
                throw new InvalidOperationException("Cancelling the right-button drop started a transfer.");

            dropChoices = await OpenDropMenuAsync(localList, remoteList);
            dropChoices[0].RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent));
            await WaitForListsAsync(() => HasRow(remoteList, "clipboard.txt"));
            if (!File.Exists(Path.Combine(downloadTarget, "clipboard.txt")))
                throw new InvalidOperationException("Copy here removed the original file.");

            remoteList.SelectedValue = "note.txt";
            dropChoices = await OpenDropMenuAsync(remoteList, localList);
            dropChoices[1].RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent));
            await WaitForListsAsync(() => localList.Items.Count == 3);
            if (HasRow(remoteList, "note.txt") ||
                await File.ReadAllTextAsync(Path.Combine(downloadTarget, "note.txt"), deadline.Token) != "SFTP drop fixture")
                throw new InvalidOperationException("Move here did not transfer and remove the original file.");
            Console.WriteLine("PASS SftpRightDropMenuCopiesMovesAndCancels");

            string localDropFolder = Directory.CreateDirectory(Path.Combine(downloadTarget, "local-destination")).FullName;
            string localFolderSource = Directory.CreateDirectory(Path.Combine(downloadTarget, "local-source")).FullName;
            Press(editors[0], Key.Enter);
            await WaitForListsAsync(() => HasRow(localList, "local-source/"));
            localList.SelectedValue = "other.txt";
            localList.SelectedItems.Add(localList.Items.Cast<object>().Single(row => RowName(row) == "local-source/"));
            DropInsidePane(localList, "local-destination/");
            await WaitForListsAsync(() => !HasRow(localList, "other.txt"));
            if (Directory.Exists(localFolderSource) || !Directory.Exists(Path.Combine(localDropFolder, "local-source")) ||
                !File.Exists(Path.Combine(localDropFolder, "other.txt")))
                throw new InvalidOperationException("A local same-pane drop did not move the selected file and folder.");

            remoteList.SelectedValue = "clipboard.txt";
            DropInsidePane(remoteList, "clipboard-folder/");
            await WaitForListsAsync(() => !HasRow(remoteList, "clipboard.txt"));
            remoteList.SelectedValue = "clipboard-folder/";
            Press(remoteList, Key.Enter);
            await WaitForListsAsync(() => HasRow(remoteList, "clipboard.txt"));
            Console.WriteLine("PASS SftpSamePaneDropsMoveFilesAndFolders");

            var parents = buttons.Where(button => Equals(button.Content, App.Text("TransferParent"))).ToArray();
            string duplicate = "clipboard" + App.Text("TransferCopySuffix") + ".txt";
            string duplicatePath = Path.Combine(downloadTarget, duplicate);
            localList.SelectedValue = "clipboard.txt";
            ApplicationCommands.Copy.Execute(null, localList);
            ApplicationCommands.Paste.Execute(null, localList);
            await WaitForListsAsync(() => HasRow(localList, duplicate));
            if (!File.Exists(Path.Combine(downloadTarget, "clipboard.txt")) ||
                await File.ReadAllTextAsync(duplicatePath + ":Zone.Identifier", deadline.Token) != "[ZoneTransfer]\r\nZoneId=3\r\n" ||
                ApplicationCommands.Redo.CanExecute(null, remoteList))
                throw new InvalidOperationException("Same-folder copy did not duplicate the file and preserve its origin mark.");
            DateTime originalWrite = File.GetLastWriteTimeUtc(duplicatePath);
            await File.WriteAllTextAsync(duplicatePath, "clipboard edit", deadline.Token);
            File.SetLastWriteTimeUtc(duplicatePath, originalWrite);
            ApplicationCommands.Undo.Execute(null, localList);
            await WaitForListsAsync(() => FindControls<TextBlock>(transfer).Any(text => text.Text == App.Text("SftpSourceChanged")));
            if (await File.ReadAllTextAsync(duplicatePath, deadline.Token) != "clipboard edit" ||
                !ApplicationCommands.Undo.CanExecute(null, localList))
                throw new InvalidOperationException("An Undo preflight changed a modified copy or discarded the history.");
            await File.WriteAllTextAsync(duplicatePath, "clipboard copy", deadline.Token);
            File.SetLastWriteTimeUtc(duplicatePath, originalWrite);
            ApplicationCommands.Undo.Execute(null, localList);
            await WaitForListsAsync(() => !HasRow(localList, duplicate));
            ApplicationCommands.Redo.Execute(null, remoteList);
            await WaitForListsAsync(() => HasRow(localList, duplicate) && ApplicationCommands.Undo.CanExecute(null, localList));

            localList.SelectedValue = duplicate;
            ApplicationCommands.Cut.Execute(null, localList);
            ApplicationCommands.Paste.Execute(null, localList);
            await WaitForListsAsync(() => ApplicationCommands.Paste.CanExecute(null, localList));
            editors[0].Text = localDropFolder;
            Press(editors[0], Key.Enter);
            await WaitForListsAsync(() => editors[0].Text == localDropFolder);
            ApplicationCommands.Paste.Execute(null, localList);
            await WaitForListsAsync(() => HasRow(localList, duplicate));
            if (File.Exists(duplicatePath) || ApplicationCommands.Paste.CanExecute(null, localList))
                throw new InvalidOperationException("The cut was not consumed after pasting into a different local folder.");
            ApplicationCommands.Undo.Execute(null, localList);
            await WaitForListsAsync(() => !HasRow(localList, duplicate) && File.Exists(duplicatePath));

            remoteList.SelectedValue = "clipboard.txt";
            ApplicationCommands.Copy.Execute(null, remoteList);
            ApplicationCommands.Paste.Execute(null, remoteList);
            await WaitForListsAsync(() => HasRow(remoteList, duplicate));
            _ = transfer.Dispatcher.BeginInvoke(() => ApplicationCommands.Undo.Execute(null, remoteList));
            var permanent = await WaitForTransferDialogAsync("TransferPermanentlyDelete");
            if (!FindControls<TextBlock>(permanent).Any(text => text.Text == App.Text("TransferDeletePermanentFile")) ||
                !FindControls<Button>(permanent).Single(button => button.IsDefault).IsCancel)
                throw new InvalidOperationException("Undoing a remote copy did not request safe permanent-delete confirmation.");
            FindControls<Button>(permanent).Single(button => Equals(button.Content, App.Text("TransferPermanentlyDelete")))
                .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            await WaitForListsAsync(() => !HasRow(remoteList, duplicate));
            ApplicationCommands.Redo.Execute(null, remoteList);
            await WaitForListsAsync(() => HasRow(remoteList, duplicate));
            remoteList.SelectedValue = duplicate;
            _ = transfer.Dispatcher.BeginInvoke(() => Press(remoteList, Key.Delete));
            permanent = await WaitForTransferDialogAsync("TransferPermanentlyDelete");
            FindControls<Button>(permanent).Single(button => Equals(button.Content, App.Text("TransferPermanentlyDelete")))
                .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            await WaitForListsAsync(() => !HasRow(remoteList, duplicate) && !ApplicationCommands.Undo.CanExecute(null, remoteList));
            Console.WriteLine("PASS SftpTransferHistorySameSidePasteAndPermanentDelete");

            string driveRoot = Path.GetPathRoot(downloadTarget)!;
            editors[0].Text = driveRoot;
            Press(editors[0], Key.Enter);
            await WaitForListsAsync(() => editors[0].Text == driveRoot && parents[0].IsEnabled);
            parents[0].RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            while (!localList.IsEnabled || editors[0].Text.Length != 0) await Task.Delay(10, deadline.Token);
            localList.SelectedValue = driveRoot;
            long driveRevision = transfer.OperationRevision;
            transfer.UpdateLayout();
            var driveRow = (ListViewItem)localList.ItemContainerGenerator.ContainerFromItem(localList.SelectedItem);
            if (RowIcon(localList, localList.SelectedIndex).Data is null || parents[0].IsEnabled || create[0].IsEnabled || upload.IsEnabled || download.IsEnabled ||
                ApplicationCommands.Cut.CanExecute(null, localList) || ApplicationCommands.Copy.CanExecute(null, localList) ||
                ApplicationCommands.Paste.CanExecute(null, localList) || filters[0].IsEnabled ||
                transfer.CreateDragData(localList, localList.SelectedItem) is not null || await OpenFileMenuAsync(localList, driveRow))
                throw new InvalidOperationException("The local drive list accepted a file action or still offered a parent.");
            Press(localList, Key.Delete);
            Press(localList, Key.F2);
            remoteList.SelectedValue = "clipboard.txt";
            var remoteDrag = transfer.CreateDragData(remoteList, remoteList.SelectedItem)
                ?? throw new InvalidOperationException("The remote file could not start a drag.");
            if (RouteDrag(driveRow, DragDrop.DragOverEvent, remoteDrag) != DragDropEffects.None ||
                RouteDrag(driveRow, DragDrop.DropEvent, remoteDrag) != DragDropEffects.None || transfer.OperationRevision != driveRevision)
                throw new InvalidOperationException("The local drive list accepted a drop or a mutation.");
            Press(localList, Key.Enter);
            await WaitForListsAsync(() => editors[0].Text == driveRoot);

            while (editors[1].Text != "/")
            {
                string previous = editors[1].Text;
                if (!parents[1].IsEnabled) throw new InvalidOperationException("A non-root remote folder had no parent action.");
                parents[1].RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                await WaitForListsAsync(() => editors[1].Text != previous);
            }
            if (parents[1].IsEnabled) throw new InvalidOperationException("The remote root still offered a parent.");
            var outside = new DataObject(DataFormats.FileDrop, new[] { Path.Combine(localDropFolder, "other.txt") });
            if (editors.Any(editor => editor.AllowDrop) || RouteDrag(remoteList, DragDrop.DragEnterEvent, outside) != DragDropEffects.None ||
                RouteDrag(remoteList, DragDrop.DropEvent, outside) != DragDropEffects.None)
                throw new InvalidOperationException("The transfer window accepted an external drag.");
            Console.WriteLine("PASS SftpDriveListAndRootNavigation");

            void CheckAddressEditors()
            {
                if (editors[0].Parent is not Panel { Parent: Grid panes } ||
                    panes.Children.OfType<Border>().SingleOrDefault() is not { Background: SolidColorBrush bandFill } band ||
                    transfer.Background is not SolidColorBrush window || bandFill.Color.R >= window.Color.R ||
                    bandFill.Color.G >= window.Color.G || bandFill.Color.B >= window.Color.B)
                    throw new InvalidOperationException("The transfer address fields did not have a darker background.");
                Point origin = band.TranslatePoint(new Point(), layout);
                if (Math.Abs(origin.X) > 1 || Math.Abs(origin.Y) > 1 || Math.Abs(band.ActualWidth - layout.ActualWidth) > 1)
                    throw new InvalidOperationException("The transfer address background did not meet the top and sides of the window.");
                foreach (var editor in editors)
                {
                    if (editor.Parent is not Panel fields || fields.Parent != panes || Grid.GetRow(fields) != Grid.GetRow(band) ||
                        !fields.Children.OfType<TextBlock>().Any())
                        throw new InvalidOperationException("Both endpoint headings and address fields must share the top band.");
                }
                var previousFocus = FocusManager.GetFocusedElement(transfer);
                try
                {
                    FocusManager.SetFocusedElement(transfer, editors[0]);
                    CheckBorder(editors[0], focused: true);
                    CheckBorder(editors[1], focused: false);
                    FocusManager.SetFocusedElement(transfer, editors[1]);
                    CheckBorder(editors[0], focused: false);
                    CheckBorder(editors[1], focused: true);
                }
                finally { FocusManager.SetFocusedElement(transfer, previousFocus); }

                static void CheckBorder(TextBox editor, bool focused)
                {
                    var border = (Border)editor.Template.FindName("ContentBorder", editor);
                    var neutral = (SolidColorBrush)editor.FindResource("ControlStrokeColorDefaultBrush");
                    if (editor.IsFocused != focused ||
                        editor.FindResource("TextControlBorderBrushPointerOver") is not SolidColorBrush hover || hover.Color != neutral.Color)
                        throw new InvalidOperationException("The address field did not use the neutral hover border.");
                    if (focused ? !Equals(border.BorderBrush, editor.FindResource("TextControlBorderBrushFocused")) :
                        border.BorderBrush is not SolidColorBrush idle || idle.Color != neutral.Color)
                        throw new InvalidOperationException("The address field did not use the expected focused or inactive border.");
                }
            }

            void DropInsidePane(ListView list, string folderName)
            {
                transfer.UpdateLayout();
                var folderItem = list.Items.Cast<object>().Single(row => RowName(row) == folderName);
                var targetRow = (ListViewItem)list.ItemContainerGenerator.ContainerFromItem(folderItem);
                IDataObject data = transfer.CreateDragData(list, list.SelectedItem)
                    ?? throw new InvalidOperationException("The selected item could not start a same-pane drag.");
                if (RouteDrag(list, DragDrop.DragOverEvent, data) != DragDropEffects.None ||
                    RouteDrag(targetRow, DragDrop.DragOverEvent, data, ctrl) != DragDropEffects.None ||
                    RouteDrag(targetRow, DragDrop.DragOverEvent, data) != DragDropEffects.Move ||
                    RouteDrag(targetRow, DragDrop.DropEvent, data) != DragDropEffects.Move)
                    throw new InvalidOperationException("A same-pane drop did not restrict moving to a folder row.");
            }

            async Task<MenuItem[]> OpenDropMenuAsync(ListView source, ListView destination)
            {
                long beforeDrop = transfer.OperationRevision;
                var rightDrag = transfer.CreateDragData(source, source.SelectedItem, showMenu: true)
                    ?? throw new InvalidOperationException("The selected file could not start a right-button drag.");
                if (RouteDrag(destination, DragDrop.DragEnterEvent, rightDrag, alt, DragDropKeyStates.RightMouseButton) != DragDropEffects.Copy ||
                    RouteDrag(destination, DragDrop.DropEvent, rightDrag, alt, button: 0) != DragDropEffects.Copy)
                    throw new InvalidOperationException("The opposite pane did not accept the right-button drop.");
                await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
                var menu = typeof(FileTransferWindow).GetField("dropMenu",
                    System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic)?.GetValue(transfer) as ContextMenu;
                if (menu is not { IsOpen: true } || menu.PlacementTarget != destination || transfer.OperationRevision != beforeDrop)
                    throw new InvalidOperationException("The right-button drop did not wait for a choice in the destination pane.");
                var choices = menu.Items.OfType<MenuItem>().ToArray();
                if (!choices.Select(item => item.Header).SequenceEqual(
                    [App.Text("TransferCopyHere"), App.Text("TransferMoveHere"), App.Text("Cancel")]))
                    throw new InvalidOperationException("The right-button drop menu did not offer Copy here, Move here, and Cancel in order.");
                return choices;
            }

            async Task WaitForListsAsync(Func<bool> condition)
            {
                while (!localList.IsEnabled || !remoteList.IsEnabled || !create.All(button => button.IsEnabled) || !condition())
                    await Task.Delay(10, deadline.Token);
            }

            async Task<Window> WaitForTransferDialogAsync(string title)
            {
                for (;;)
                {
                    if (transfer.OwnedWindows.Cast<Window>().FirstOrDefault(window =>
                        window.IsVisible && window.Title == App.Text(title)) is { } dialog) return dialog;
                    await Task.Delay(10, deadline.Token);
                }
            }

            static bool HasRow(ListView list, string name) => list.Items.Cast<object>().Any(row => RowName(row) == name);
            static string? RowName(object row) => System.ComponentModel.TypeDescriptor.GetProperties(row)["Name"]?.GetValue(row) as string;
            static System.Windows.Shapes.Path RowIcon(ListView list, int index) =>
                FindIcon((ListViewItem)list.ItemContainerGenerator.ContainerFromIndex(index))
                    ?? throw new InvalidOperationException("The transfer row did not render an icon.");

            static System.Windows.Shapes.Path? FindIcon(DependencyObject visual)
            {
                if (visual is System.Windows.Shapes.Path { Width: 14 } icon) return icon;
                for (int index = 0; index < System.Windows.Media.VisualTreeHelper.GetChildrenCount(visual); index++)
                    if (FindIcon(System.Windows.Media.VisualTreeHelper.GetChild(visual, index)) is { } child) return child;
                return null;
            }

            static void InvokeMenu(ListView list, string key)
            {
                try { MenuCommand(list, key).RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent)); }
                finally { list.ContextMenu.IsOpen = false; }
            }

            static void InvokeHistoryMenu(ListView list, string key)
            {
                var peer = new MenuItemAutomationPeer(MenuCommand(list, key));
                ((IInvokeProvider)peer.GetPattern(PatternInterface.Invoke)!).Invoke();
            }

            async Task<bool> CanDeleteSelectedAsync(ListView list)
            {
                var menu = list.ContextMenu;
                list.UpdateLayout();
                if (list.ItemContainerGenerator.ContainerFromItem(list.SelectedItem) is not ListViewItem row ||
                    !await OpenFileMenuAsync(list, row)) return false;
                try { return MenuCommand(list, "TransferDelete").IsEnabled; }
                finally { menu.IsOpen = false; }
            }

            async Task<bool> OpenFileMenuAsync(ListView list, UIElement origin)
            {
                var opening = CreateContextMenuEvent(origin, true, 1, 1);
                origin.RaiseEvent(opening);
                if (opening.Handled) return false;
                // The pane sets command targets in Opened. Inspect that opening before
                // unrelated desktop input can dismiss the popup during an idle wait.
                var menu = list.ContextMenu;
                var ready = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
                void Opened(object sender, RoutedEventArgs args) => ready.TrySetResult(true);
                void Closed(object sender, RoutedEventArgs args) => ready.TrySetResult(false);
                menu.PlacementTarget = list;
                menu.Opened += Opened;
                menu.Closed += Closed;
                try
                {
                    menu.IsOpen = true;
                    if (!await ready.Task.WaitAsync(deadline.Token)) return false;
                    if (origin == list)
                    {
                        // Background menus also exercise routed Undo/Redo. Their
                        // CanExecute updates run after the Opened handlers.
                        CommandManager.InvalidateRequerySuggested();
                        await Dispatcher.Yield(DispatcherPriority.ContextIdle);
                    }
                    return menu.IsOpen;
                }
                finally
                {
                    menu.Opened -= Opened;
                    menu.Closed -= Closed;
                }
            }

            static MenuItem MenuCommand(ListView list, string key) => list.ContextMenu.Items.OfType<MenuItem>()
                .Single(item => Equals(item.Header, App.Text(key)));

            IDataObject StartFileDrag() => transfer.CreateDragData(localList, localList.SelectedItem)
                ?? throw new InvalidOperationException("The selected local file could not start a drag.");

            static DragDropEffects RouteDrag(UIElement origin, RoutedEvent routedEvent, IDataObject data,
                DragDropKeyStates modifiers = 0, DragDropKeyStates button = DragDropKeyStates.LeftMouseButton)
            {
                var args = CreateDragEvent(data, button | modifiers,
                    DragDropEffects.Copy | DragDropEffects.Move, origin, new Point());
                args.RoutedEvent = routedEvent;
                origin.RaiseEvent(args);
                return args.Effects;
            }

            void Press(UIElement editor, Key key) => editor.RaiseEvent(new KeyEventArgs(Keyboard.PrimaryDevice,
                PresentationSource.FromVisual(transfer), Environment.TickCount, key) { RoutedEvent = Keyboard.KeyDownEvent });
        }

        Task SetAutoClose(bool autoClose) => app.SaveSettingsAsync(app.SettingsRevision, new(AutoClose: autoClose));

        FileTransferWindow OpenDisconnected(FileOperationOwnership ownership)
        {
            var window = new FileTransferWindow(session, ownership);
            window.ConnectionEnded();
            window.Show();
            return window;
        }
    }

    // WPF constructs these routed event arguments inside its native OLE drag loop.
    [UnsafeAccessor(UnsafeAccessorKind.Constructor)]
    private static extern DragEventArgs CreateDragEvent(IDataObject data, DragDropKeyStates keys,
        DragDropEffects allowedEffects, DependencyObject target, Point position);

    [UnsafeAccessor(UnsafeAccessorKind.Constructor)]
    private static extern ContextMenuEventArgs CreateContextMenuEvent(object source, bool opening, double left, double top);
}
