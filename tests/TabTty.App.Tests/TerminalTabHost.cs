using System.Windows;
using System.Windows.Controls;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private sealed class TerminalTabHost(TerminalTab tab, CancellationToken token) : IAsyncDisposable
    {
        private readonly TabItem item = new() { Content = tab };
        private readonly TabItem other = new() { Content = new TextBlock() };
        private readonly TabControl tabs = new();
        internal Window Window { get; } = new() { Width = 700, Height = 480, ShowInTaskbar = false, ShowActivated = false };
        internal TerminalSurface Pane { get; private set; } = null!;

        internal void Show()
        {
            tabs.Items.Add(item);
            tabs.Items.Add(other);
            Window.Content = tabs;
            Window.Show();
            Pane = FindControls<TerminalSurface>(tab).Single();
        }

        internal void Hide()
        {
            tabs.SelectedItem = other;
            Window.UpdateLayout();
            if (Pane.IsPresentationActive) throw new InvalidOperationException("The terminal was not hidden.");
        }

        internal Task<TerminalSnapshot?> RestoreAsync() => FirstRestoredFrameAsync(Pane, tabs, item, token);

        public async ValueTask DisposeAsync()
        {
            tab.Disconnect();
            Window.Close();
            await tab.ReleaseRemovedOutputAsync();
        }
    }
}
