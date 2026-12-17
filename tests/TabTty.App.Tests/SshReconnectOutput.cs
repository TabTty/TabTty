using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task CheckSshReconnectOutputAsync(string directory, int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var token = deadline.Token;
        string path = Path.Combine(directory, "startup.ttty");
        await ConnectionProfile.CreateSsh("SSH", "127.0.0.1", "tabtty-shell-refused", port).SaveNewAsync(path, token);
        var interaction = new SshInteraction((key, _) => Task.FromResult(key.Destination.Port == port),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        var tab = new TerminalTab(path, interaction, (80, 24));
        await using var host = new TerminalTabHost(tab, token);
        host.Show();
        host.Hide();
        for (int attempt = 0; attempt < 2; attempt++)
        {
            tab.Start();
            await tab.Completion.WaitAsync(token);
            if (tab.ConnectionWarning != "ConnectionAttemptFailed" ||
                !tab.ConnectionStatus.Contains(App.Text("SshStartupRefused")))
                throw new InvalidOperationException("Missing SSH startup refusal.");
        }
        var first = await host.RestoreAsync();
        const string expected = "early data early stderr";
        if (first?.Contains(expected) != true || tab.AiSession is not null)
            throw new InvalidOperationException("The prior attempt's queued output or sharing boundary changed.");
        var command = host.Pane.ContextMenu!.Items.OfType<MenuItem>()
            .Single(entry => Equals(entry.Header, App.Text("SshMessages")));
        _ = host.Window.Dispatcher.BeginInvoke(() => command.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent)));
        MainWindow.FormWindow? dialog;
        while ((dialog = host.Window.OwnedWindows.OfType<MainWindow.FormWindow>().SingleOrDefault(w => w.IsVisible)) is null)
            await Task.Delay(10, token);
        try
        {
            await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
            var output = FindControls<TerminalSurface>(dialog).SingleOrDefault();
            if (output?.IsCurrentSnapshotRendered != true || output.Snapshot?.Contains(expected) != true ||
                ReferenceEquals(first, output.Snapshot) || tab.AiSession is not null)
                throw new InvalidOperationException("SSH messages did not show the failed reconnect's separate terminal output.");
            if (VisualTreeHelper.GetParent(output.Scroller) is not Border frame ||
                frame.BorderThickness != new Thickness(1) || frame.CornerRadius != new CornerRadius(0) ||
                frame.Effect is not null || frame.BorderBrush is not SolidColorBrush { Color.A: > 0 } ||
                AutomationProperties.GetLabeledBy(output) is not TextBlock caption ||
                !caption.Text.Contains(App.Text("SshReconnectOutput")) ||
                output.Scroller.Background is not SolidColorBrush background || background.Color != Colors.Black)
                throw new InvalidOperationException("SSH output needs a flat rectangular frame around its black viewport.");
            var copy = ApplicationCommands.Copy;
            if (copy.CanExecute(null, output))
                throw new InvalidOperationException("Copy was enabled without a selection.");
            int row = Enumerable.Range(0, output.Snapshot.Count).Single(i => output.Snapshot[i] == expected);
            output.AutomationSelect(new(row, 6, row, 10));
            output.Focus();
            await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
            if (!output.IsKeyboardFocusWithin || !copy.CanExecute(null, Keyboard.FocusedElement) ||
                !copy.CanExecute(null, output) || output.ContextMenu?.Items.OfType<MenuItem>()
                    .Any(entry => entry.Command == copy && entry.CommandTarget == output) != true)
                throw new InvalidOperationException("SSH output has no local Copy command for the focused selection.");
#if RENDER_DIAGNOSTICS
            var copies = new List<string>();
            output.CopyTarget = copies.Add;
            copy.Execute(null, output);
            Equal(copies.Single(), "data");
            void CheckShortcut()
            {
                copies.Clear();
                PressOutputKey(output, Key.C, Key.LeftCtrl);
                if (!copies.SequenceEqual(["data"]))
                    throw new InvalidOperationException($"Ctrl+C did not copy the selection once on {Keyboard.FocusedElement?.GetType().Name}.");
            }
            CheckShortcut();
            PressOutputKey(output, Key.Tab, Key.LeftShift);
            await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
            if (!output.IsKeyboardFocused) throw new InvalidOperationException("Shift+Tab missed the output surface.");
            CheckShortcut();
            PressOutputKey(output, Key.Tab);
            await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
            if (Keyboard.FocusedElement is not TextBox) throw new InvalidOperationException("Tab missed the input control.");
            CheckShortcut();
#endif
            output.AutomationSelect(null);
            if (copy.CanExecute(null, output))
                throw new InvalidOperationException("Copy remained enabled after clearing the selection.");
#if RENDER_DIAGNOSTICS
            copies.Clear();
            PressOutputKey(output, Key.C, Key.LeftCtrl);
            PressOutputKey(output, Key.Tab, Key.LeftShift);
            await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
            PressOutputKey(output, Key.C, Key.LeftCtrl);
            if (copies.Count != 0) throw new InvalidOperationException("Ctrl+C copied without a selection.");
#endif
        }
        finally { dialog.Close(); }
    }

#if RENDER_DIAGNOSTICS
    [DllImport("user32.dll")]
    private static extern bool GetKeyboardState([Out] byte[] state);
    [DllImport("user32.dll")]
    private static extern bool SetKeyboardState(byte[] state);

    private static void PressOutputKey(TerminalSurface output, Key key, Key modifier = Key.None)
    {
        if (!output.IsKeyboardFocusWithin || Keyboard.FocusedElement is not UIElement target)
            throw new InvalidOperationException("Keyboard focus left the output view.");
        // Only change this test thread's keyboard state while WPF routes the key.
        var saved = new byte[256];
        if (!GetKeyboardState(saved)) throw new InvalidOperationException("Cannot read keyboard state.");
        var keys = new byte[256];
        if (modifier != Key.None)
        {
            keys[KeyInterop.VirtualKeyFromKey(modifier)] = 0x80;
            keys[modifier == Key.LeftCtrl ? 0x11 : 0x10] = 0x80;
        }
        try
        {
            if (!SetKeyboardState(keys)) throw new InvalidOperationException("Cannot set keyboard state.");
            InputManager.Current.ProcessInput(new KeyEventArgs(Keyboard.PrimaryDevice,
                PresentationSource.FromVisual(target), Environment.TickCount, key)
                { RoutedEvent = Keyboard.PreviewKeyDownEvent });
        }
        finally
        {
            if (!SetKeyboardState(saved)) throw new InvalidOperationException("Cannot restore keyboard state.");
        }
    }
#endif
}
