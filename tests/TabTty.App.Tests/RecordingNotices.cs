using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Reflection;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task CheckRecordingNoticesAsync(App app, string directory)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(directory, "recording-notices.ttty");
        await ConnectionProfile.CreateTelnet("Recording", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
            recordRaw: true).SaveNewAsync(path, timeout.Token);
        var tab = new TerminalTab(path);
        var host = new MainWindow(app);
        host.Show();
        host.AddTerminalTab(tab);
        var connected = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        tab.Connected += _ => connected.TrySetResult();
        try
        {
            tab.Start();
            using var peer = await listener.AcceptTcpClientAsync(timeout.Token);
            await peer.GetStream().ReadExactlyAsync(new byte[15], timeout.Token);
            await connected.Task.WaitAsync(timeout.Token);
            var pane = FindControls<TerminalSurface>(tab).Single();
            await peer.GetStream().WriteAsync("\u001b[?1000h"u8.ToArray(), timeout.Token);
            while (!pane.MouseTrackingRequested) await Task.Delay(15, timeout.Token);
            await tab.ChangeRecordingAsync(false);
            SendText(pane, "x");
            await peer.GetStream().ReadExactlyAsync(new byte[1], timeout.Token);
            await Idle();
            CheckStatus("NoticeRecordingPaused", 1);
            await tab.ChangeRecordingAsync(true);

            // Inject a writer failure on the real session while the local terminal and peer are idle.
            var lifecycle = (RecordingLifecycle)typeof(TerminalSession).GetField("recordings",
                BindingFlags.NonPublic | BindingFlags.Instance)!.GetValue(tab.InputSession)!;
            var active = tab.InputSession!;
            var firstMessages = new List<string>();
            void OnReportAdded()
            {
                var current = Messages();
                if (current.Length > firstMessages.Count) firstMessages.Add(current[^1]);
            }
            tab.Reports.Changed += OnReportAdded;
            // Hold the dispatcher until both recoveries have happened on the session.
            Task.Run(async () =>
            {
                lifecycle.MarkIncomplete("Part two failed.");
                await active.ResumeRecordingAsync(timeout.Token);
                lifecycle.MarkIncomplete("Part three failed.");
                await active.ResumeRecordingAsync(timeout.Token);
            }).WaitAsync(timeout.Token).GetAwaiter().GetResult();
            await Idle();
            tab.Reports.Changed -= OnReportAdded;
            string Recovered(int failed, int resumed) => string.Format(App.Text("NoticeRecordingRecovered"), failed, resumed);
            string[] Messages() => FindControls<Button>(tab.Notices).Where(b => Equals(b.Content, App.Text("OK")))
                .Select(AutomationProperties.GetHelpText).ToArray();
            if (!firstMessages.SequenceEqual([Recovered(2, 3), Recovered(3, 4)]) || !Messages().SequenceEqual(firstMessages))
                throw new InvalidOperationException("Delayed failures lost their order or actual recovery parts.");
            CheckStatus("NoticeRecordingActive", 4);
            Acknowledge(Recovered(2, 3));
            if (!Messages().SequenceEqual([Recovered(3, 4)]))
                throw new InvalidOperationException("Acknowledgement cleared the wrong recording report.");
            Acknowledge();
            lifecycle.MarkIncomplete("Writer failed.");
            while (!tab.Reports.HasReports) await Idle();
            CheckStatus("NoticeRecordingStopped", 4);
            await tab.ChangeRecordingAsync(true);
            host.UpdateLayout();
            if (!Messages().SequenceEqual([Recovered(4, 5)]))
                throw new InvalidOperationException("Recovery did not update the original report.");
            Acknowledge();
            CheckStatus("NoticeRecordingActive", 5);
            lifecycle.MarkIncomplete("Second writer failed.");
            while (!tab.Reports.HasReports) await Idle();
            Acknowledge();
            Task.Run(async () =>
            {
                await active.ResumeRecordingAsync(timeout.Token);
                lifecycle.MarkIncomplete("Another failure.");
                await active.ResumeRecordingAsync(timeout.Token);
            }).WaitAsync(timeout.Token).GetAwaiter().GetResult();
            SendText(pane, "y");
            await peer.GetStream().ReadExactlyAsync(new byte[1], timeout.Token);
            await Idle();
            CheckStatus("NoticeRecordingActive", 7);
            if (!Messages().SequenceEqual([Recovered(6, 7)]))
                throw new InvalidOperationException("A recovery reopened an acknowledged failure.");
            Acknowledge();
            if (tab.Reports.HasReports) throw new InvalidOperationException("A failed part was announced twice.");
            var originalLanguage = app.LanguageChoice;
            try
            {
                foreach (var (language, detail) in new[] { ("ja", "ログの書き込みがタイムアウトしました。"),
                    ("en", "Recording write timed out.") })
                {
                    await app.SaveSettingsAsync(app.SettingsRevision, new(Language: language));
                    foreach (var (diagnostic, key) in new[]
                    {
                        (RecordingFailure.FlushTimeout.Message, "RecordingFlushTimedOut"),
                        (RecordingFailure.CloseTimeout.Message, "RecordingCloseTimedOut"),
                        (RecordingFailure.OperationPending.Message, "RecordingOperationPending"),
                        (RecordingFailure.FilesInUse.Message, "RecordingFilesInUse"),
                        (RecordingFailure.QueueLimit.Message, "RecordingQueueLimit"),
                        (RecordingFailure.ResourceLimit.Message, "RecordingResourceLimit"),
                        (RecordingFailure.ApplicationLimit.Message, "RecordingApplicationLimit"),
                        (TerminalEngineException.Unavailable, "TerminalEngineUnavailable"),
                        (TerminalEngineException.AbiMismatch, "TerminalEngineAbiMismatch"),
                    })
                        if (TerminalTab.FailureDetail(new IOException(diagnostic)) != App.Text(key))
                            throw new InvalidOperationException($"Untranslated {key} in {language}.");
                    if (TerminalTab.FailureDetail(new TerminalEngineException()) != App.Text("TerminalEngineAbiMismatch") ||
                        TerminalTab.FailureDetail(new TerminalEngineException(new DllNotFoundException())) != App.Text("TerminalEngineUnavailable"))
                        throw new InvalidOperationException($"Untranslated engine failure in {language}.");
                    foreach (var failure in new[] { RecordingFailure.OperationPending, RecordingFailure.FilesInUse, RecordingFailure.ResourceLimit,
                        RecordingFailure.QueueLimit, RecordingFailure.ApplicationLimit })
                        if (TerminalTab.FailureDetail(new RecordingOperationException(failure with { Message = "changed" }))
                            != App.Text("Recording" + failure.Kind))
                            throw new InvalidOperationException($"Untranslated typed failure {failure.Kind} in {language}.");
                    int failed = active.RecordingStatus.Part;
                    lifecycle.MarkIncomplete(SessionRecording.WriteTimedOut);
                    while (!tab.Reports.HasReports) await Idle();
                    if (!Messages().SequenceEqual([string.Format(App.Text("NoticeRecordingFailed"), failed, detail)]))
                        throw new InvalidOperationException("The write-timeout notice used the wrong language.");
                    Acknowledge();
                    await tab.ChangeRecordingAsync(true);
                }
            }
            finally { await app.SaveSettingsAsync(app.SettingsRevision, new(Language: originalLanguage)); }
        }
        finally
        {
            tab.Disconnect();
            await tab.Completion;
            host.Close();
        }

        Task Idle() => host.Dispatcher.InvokeAsync(() => host.UpdateLayout(), DispatcherPriority.ApplicationIdle, timeout.Token).Task;
        void CheckStatus(string key, int part)
        {
            host.UpdateLayout();
            string label = string.Format(App.Text(key), part);
            var row = TerminalStatusBar(tab);
            var current = row.Children.OfType<TextBlock>().Single(text => text.Text == tab.ConnectionStatus);
            var recording = row.Children.OfType<TextBlock>().Single(text => text.Text == label);
            var mouse = row.Children.OfType<TextBlock>().Single(text => text.Text == App.Text("MouseDestinationHost"));
            double expectedLeft = 0;
            foreach (var field in new[] { current, recording, mouse })
            {
                if (!field.IsVisible || Math.Abs(field.TranslatePoint(new Point(), row).X - expectedLeft) > 1 ||
                    field.ActualWidth <= 0 || !field.Focusable || !Equals(field.ToolTip, AutomationProperties.GetName(field)))
                    throw new InvalidOperationException($"The tab's left status fields did not reflect {key}, part {part}.");
                expectedLeft += field.ActualWidth;
            }
        }
        void Acknowledge(string? message = null) => FindControls<Button>(tab.Notices).Single(b => Equals(b.Content, App.Text("OK"))
                && (message is null || AutomationProperties.GetHelpText(b) == message))
            .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
    }
}
