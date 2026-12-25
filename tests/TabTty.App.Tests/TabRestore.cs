using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Windows;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task CheckTabRestoreAsync(string directory)
    {
        await Run("PendingResize", test => test.RestoreDuringResizeAsync(), resize: true);
        await Run("LateResize", test => test.PublishLateResizeAsync(), resize: true);
        await Run("ResizeQuota", test => test.RestoreAfterFailedResizeAsync(), resize: true);
        await Run("ResizeRoundTrip", test => test.RestoreAlternateScreenAsync(), resize: true);
        await Run("RejectedResize", test => test.RetryRejectedResizeAsync(), resize: true);
        await Run("LiveQuota", test => test.FailRefreshAsync());
        await Run("FinalQuota", test => test.FailFinalCaptureWithQueuedOutputAsync());
        await Run("FinalCapture", test => test.RestoreDuringFinalCaptureAsync());
        await Run("CaptureFailure", test => test.RestoreDuringFinalCaptureAsync(new IOException("Final snapshot unavailable.")));
        await Run("CaptureQuota", test => test.RestoreDuringFinalCaptureAsync(new ResourceLimitException()));
        await Run("StaleRefused", test => test.ReconnectWithStaleOutputAsync(failValidation: false));
        await Run("StaleStartupFailure", test => test.ReconnectWithStaleOutputAsync(failValidation: true));
        await Run("InterruptedRetry", test => test.ReconnectDuringRetryAsync());
        await Run("HiddenReconnect", test => test.FailReconnectAsync());
        await Run("EarlyReconnect", test => test.FailReconnectAsync(restoreEarly: true));
        await Run("StartupFailure", test => test.FailReconnectAsync(failValidation: true));
        await Run("NewSession", test => test.ReconnectWhileHiddenAsync());
        await Run("SilentReconnect", test => test.RestoreSilentReconnectAsync());
        await Run("LocalEcho", test => test.RestoreLocalEchoAsync());

        async Task Run(string name, Func<RestoreFixture, Task> check, bool resize = false)
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var token = deadline.Token;
            using var listener = new TcpListener(IPAddress.Loopback, 0);
            listener.Start();
            string path = Path.Combine(directory, $"restore-{name}.ttty");
            await ConnectionProfile.CreateTelnet("Restore", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port)
                .SaveNewAsync(path, token);
            var tab = new TerminalTab(path, null, resize ? null : (80, 24));
            await using var host = new TerminalTabHost(tab, token);
            host.Show();
            var fixture = new RestoreFixture(tab, host, listener, token);
            await fixture.RunAsync(check);
        }
    }

    private sealed class RestoreFixture(TerminalTab tab, TerminalTabHost host, TcpListener listener, CancellationToken token)
    {
        private readonly Window window = host.Window;
        private readonly TaskCompletionSource capturing = new(TaskCreationOptions.RunContinuationsAsynchronously);
        private readonly TaskCompletionSource release = new(TaskCreationOptions.RunContinuationsAsynchronously);
        private readonly TerminalSurface pane = host.Pane;
        private NetworkStream wire = null!;

        internal async Task RunAsync(Func<RestoreFixture, Task> check)
        {
            try
            {
                tab.Start();
                using var peer = await listener.AcceptTcpClientAsync(token);
                wire = await ReadTelnetNegotiationAsync(peer);
                await wire.WriteAsync("ready\r\n"u8.ToArray(), token);
                await WaitForDrawingAsync(view => view.Contains("ready"));
                await check(this);
            }
            finally { release.TrySetResult(); }
        }

        private async Task<NetworkStream> ReadTelnetNegotiationAsync(TcpClient peer)
        {
            var stream = peer.GetStream();
            await stream.ReadExactlyAsync(new byte[15], token);
            return stream;
        }

        private async Task<TerminalSnapshot> WaitForDrawingAsync(Func<TerminalSnapshot, bool> matches, bool requireIdle = true)
        {
            while (true)
            {
                if ((!requireIdle || !tab.HasPendingFrame) && pane.IsCurrentSnapshotRendered &&
                    pane.Snapshot is { } view && matches(view)) return view;
                await Task.Delay(10, token);
            }
        }

        private void Hide() => host.Hide();

        private Task<TerminalSnapshot?> RestoreAsync() => host.RestoreAsync();

        private async Task HoldAsync()
        {
            capturing.TrySetResult();
            await release.Task.WaitAsync(token);
        }

        private async Task<TerminalSnapshot> BeginResizeAsync()
        {
            string line = new('A', pane.Snapshot!.Columns - 1);
            await wire.WriteAsync(Encoding.ASCII.GetBytes(line), token);
            var wide = await WaitForDrawingAsync(view => view.Contains(line));
            tab.BeforeResizePublication = HoldAsync;
            window.Width = 486;
            window.UpdateLayout();
            await capturing.Task.WaitAsync(token);
            var committed = (TerminalSnapshot)await tab.InputSession!.GetOutputAsync(token);
            if (committed.Columns >= wide.Columns || committed.Count <= wide.Count)
                throw new InvalidOperationException("Expected a committed reflow before hiding the tab.");
            return committed;
        }

        private void CheckReflow(TerminalSnapshot? shown, TerminalSnapshot committed, long received)
        {
            if (tab.InputSession!.ReceivedPayloadBytes != received || shown?.Columns != committed.Columns ||
                shown.ScreenRows != committed.ScreenRows || !shown.SequenceEqual(committed))
                throw new InvalidOperationException($"Restored output differs from committed content or dimensions " +
                    $"(columns {shown?.Columns}/{committed.Columns}, layout {shown?.LayoutEpoch}/{committed.LayoutEpoch}).");
        }

        internal async Task RestoreDuringResizeAsync()
        {
            var committed = await BeginResizeAsync();
            long received = tab.InputSession!.ReceivedPayloadBytes;
            Hide();
            var restored = RestoreAsync();
            await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
            release.SetResult();
            CheckReflow(await restored, committed, received);
        }

        internal async Task RestoreAfterFailedResizeAsync()
        {
            var committed = await BeginResizeAsync();
            long received = tab.InputSession!.ReceivedPayloadBytes;
            Hide();
            string status = tab.ConnectionStatus;
            release.SetException(new ResourceLimitException());
            while (tab.ConnectionStatus == status) await Task.Delay(10, token);
            CheckDisplayWarning("TerminalCaptureLimit");
            CheckReflow(await RestoreAsync(), committed, received);
            Equal(tab.ConnectionStatus, status);
            if (tab.HasPendingFrame) throw new InvalidOperationException("Restored resize remained pending.");
            Hide();
            CheckReflow(await RestoreAsync(), committed, received);
        }

        internal async Task RestoreAlternateScreenAsync()
        {
            var session = tab.InputSession!;
            double wide = window.Width;
            string line = new string('A', pane.Snapshot!.Columns - 5) + "-end";
            await wire.WriteAsync(Encoding.ASCII.GetBytes("\u001b[?1049h" + line), token);
            var initial = await WaitForDrawingAsync(view => view.IsAlternateScreen && view.Contains(line));
            long received = session.ReceivedPayloadBytes;

            async Task RejectPublication(double width)
            {
                var attempted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                tab.BeforeResizePublication = () =>
                {
                    attempted.TrySetResult();
                    throw new ResourceLimitException();
                };
                window.Width = width;
                window.UpdateLayout();
                await attempted.Task.WaitAsync(token);
                await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
                tab.BeforeResizePublication = null;
            }

            await RejectPublication(486);
            if ((await session.GetCommittedLayoutAsync()).Grid.Columns >= initial.Columns)
                throw new InvalidOperationException("Alternate screen did not shrink.");
            await RejectPublication(wide);
            var committed = (TerminalSnapshot)await session.GetOutputAsync(token);
            if (committed.Columns != initial.Columns || committed.Any(row => row.Contains("-end")))
                throw new InvalidOperationException("Expected clipped alternate screen content at the original width.");
            Hide();
            CheckReflow(await RestoreAsync(), committed, received);
            if (tab.HasPendingFrame) throw new InvalidOperationException("Round-trip resize remained pending.");
        }

        private static ResourceReservation ReserveRemainingState(ResourceQuota quota)
        {
            GC.Collect();
            GC.WaitForPendingFinalizers();
            return quota.Reserve(2L * 1024 * 1024 * 1024 - quota.Used);
        }

        internal async Task RetryRejectedResizeAsync()
        {
            var session = tab.InputSession!;
            int initial = pane.Snapshot!.Columns;
            long received = session.ReceivedPayloadBytes;
            var quota = await session.ObserveAiAsync((model, _) => model.StateQuota, token);
            string status = tab.ConnectionStatus;
            using (ReserveRemainingState(quota))
            {
                window.Width = 486;
                window.UpdateLayout();
                while (tab.ConnectionStatus == status) await Task.Delay(10, token);
                CheckDisplayWarning("TerminalResizeLimit");
            }
            if (((TerminalSnapshot)await session.GetOutputAsync(token)).Columns != initial)
                throw new InvalidOperationException("The resize was not rejected before commit.");
            Hide();
            var first = await RestoreAsync();
            var settled = await WaitForDrawingAsync(_ => true);
            var committed = (TerminalSnapshot)await session.GetOutputAsync(token);
            if (committed.Columns >= initial)
                throw new InvalidOperationException("The rejected resize was not retried on restoration.");
            CheckReflow(first, committed, received);
            CheckReflow(settled, committed, received);
            Equal(tab.ConnectionStatus, status);
        }

        internal async Task PublishLateResizeAsync()
        {
            var committed = await BeginResizeAsync();
            await wire.WriteAsync("\r\nnewest\r\n"u8.ToArray(), token);
            await WaitForDrawingAsync(view => view.Contains("newest"), requireIdle: false);
            release.SetResult();
            var settled = await WaitForDrawingAsync(_ => true);
            if (settled.Columns != committed.Columns || !settled.Contains("newest"))
                throw new InvalidOperationException("Late resize publication rolled back newer output.");
        }

        private async Task HideWithQueuedOutputAsync()
        {
            var hidden = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            void HideAfterAcquisition()
            {
                Hide();
                hidden.TrySetResult();
            }
            tab.SnapshotAcquired += HideAfterAcquisition;
            try
            {
                await wire.WriteAsync("last-line\r\n"u8.ToArray(), token);
                await hidden.Task.WaitAsync(token);
            }
            finally { tab.SnapshotAcquired -= HideAfterAcquisition; }
            if (!tab.HasPendingFrame || pane.Snapshot?.Contains("last-line") != false)
                throw new InvalidOperationException("The last line must still be awaiting presentation.");
        }

        internal async Task FailRefreshAsync()
        {
            string status = tab.ConnectionStatus;
            await HideWithQueuedOutputAsync();
            bool failed = false;
            void RejectReplacement()
            {
                failed = true;
                throw new ResourceLimitException();
            }
            tab.SnapshotAcquired += RejectReplacement;
            try { CheckLastLine(await RestoreAsync()); }
            finally { tab.SnapshotAcquired -= RejectReplacement; }
            if (!failed) throw new InvalidOperationException("The replacement capture was never attempted.");
            CheckDisplayWarning("TerminalCaptureLimit");
            Hide();
            CheckLastLine(await RestoreAsync());
            Equal(tab.ConnectionStatus, status);
        }

        private void CheckDisplayWarning(string key)
        {
            if (tab.ConnectionStatus.Contains(App.Text("RecordingResourceLimit")) ||
                !tab.ConnectionStatus.Contains(App.Text(key)))
                throw new InvalidOperationException($"Expected only a display warning: {tab.ConnectionStatus}");
        }

        private async Task BeginFinalCaptureAsync()
        {
            tab.BeforeFinalSnapshot = HoldAsync;
            wire.Socket.Shutdown(SocketShutdown.Send);
            await capturing.Task.WaitAsync(token);
        }

        private async Task BeginHiddenDisconnectAsync()
        {
            Hide();
            await wire.WriteAsync("last-line\r\n"u8.ToArray(), token);
            await BeginFinalCaptureAsync();
        }

        private async Task FinishFinalCaptureAsync(Task<TerminalSnapshot?>? first = null, Exception? failure = null)
        {
            if (first is not null)
            {
                await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
                if (pane.IsCurrentSnapshotRendered || first.IsCompleted)
                    throw new InvalidOperationException("A pending final capture reported a current drawing.");
            }
            if (failure is null) release.SetResult();
            else release.SetException(failure);
            await tab.Completion.WaitAsync(token);
            tab.BeforeFinalSnapshot = null;
        }

        private void CheckLastLine(TerminalSnapshot? shown)
        {
            if (!pane.IsCurrentSnapshotRendered || tab.HasPendingFrame || shown?.Contains("last-line") != true)
                throw new InvalidOperationException("The first drawing lost the queued output.");
        }

        internal async Task FailFinalCaptureWithQueuedOutputAsync()
        {
            await HideWithQueuedOutputAsync();
            await BeginFinalCaptureAsync();
            var first = RestoreAsync();
            tab.ShowConnectionFailure(new IOException("Transport failed."), established: true);
            string failed = tab.ConnectionStatus;
            await FinishFinalCaptureAsync(first, new ResourceLimitException());
            if (!tab.ConnectionStatus.Contains("Transport failed."))
                throw new InvalidOperationException("The failed final snapshot replaced the transport error.");
            CheckLastLine(await first);
            CheckDisplayWarning("TerminalCaptureLimit");
            Hide();
            CheckLastLine(await RestoreAsync());
            Equal(tab.ConnectionStatus, failed);
        }

        internal async Task RestoreDuringFinalCaptureAsync(Exception? failure = null)
        {
            var previous = pane.Snapshot;
            await BeginHiddenDisconnectAsync();
            var first = RestoreAsync();
            await FinishFinalCaptureAsync(first, failure);
            if (failure is null) CheckLastLine(await first);
            else if (!ReferenceEquals(await first, previous) || !pane.IsCurrentSnapshotRendered || tab.HasPendingFrame)
                throw new InvalidOperationException("A failed final capture lost the last displayed frame.");
            if (failure is not null)
            {
                CheckDisplayWarning(failure is ResourceLimitException ? "TerminalCaptureLimit" : "TerminalCaptureFailed");
                if (!tab.ConnectionStatus.StartsWith(App.Text("Disconnected")))
                    throw new InvalidOperationException($"Lost disconnection status: {tab.ConnectionStatus}");
                Hide();
                CheckLastLine(await RestoreAsync());
            }
            Equal(tab.ConnectionStatus, App.Text("Disconnected"));
        }

        private async Task RunFailedReconnectAsync(bool failValidation)
        {
            if (failValidation)
                tab.BeforeStartupValidation = () => throw new IOException("Channel closed during startup.");
            else listener.Stop();
            try
            {
                tab.Start();
                await tab.Completion.WaitAsync(token);
            }
            finally { tab.BeforeStartupValidation = null; }
        }

        internal async Task ReconnectWithStaleOutputAsync(bool failValidation)
        {
            var previous = pane.Snapshot;
            var quota = await tab.InputSession!.ObserveAiAsync((model, _) => model.StateQuota, token);
            await BeginHiddenDisconnectAsync();
            using (ReserveRemainingState(quota)) await FinishFinalCaptureAsync();
            CheckDisplayWarning("TerminalCaptureLimit");
            if (!(await tab.AiSession!.GetOutputAsync(token)).Contains("last-line") || previous?.Contains("last-line") != false)
                throw new InvalidOperationException("The retained session must be newer than the displayed frame.");

            await RunFailedReconnectAsync(failValidation);
            CheckDisplayWarning("TerminalCaptureLimit");
            if (tab.ConnectionWarning != "ConnectionAttemptFailed" || !ReferenceEquals(await RestoreAsync(), previous) ||
                tab.HasPendingFrame || !pane.IsCurrentSnapshotRendered)
                throw new InvalidOperationException("The failed reconnect lost the previous view or connection warning.");
            CheckDisplayWarning("TerminalCaptureLimit");
            if (!failValidation) return;

            using var refused = await listener.AcceptTcpClientAsync(token);
            Hide();
            await ConnectHiddenAndRestoreAsync();
            if (tab.ConnectionStatus.Contains(App.Text("TerminalCaptureLimit")))
                throw new InvalidOperationException("A fresh frame still reports the previous capture failure.");
        }

        internal async Task ReconnectDuringRetryAsync()
        {
            var previous = pane.Snapshot;
            await BeginHiddenDisconnectAsync();
            await FinishFinalCaptureAsync(failure: new ResourceLimitException());
            listener.Stop();
            var started = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            void Reconnect()
            {
                tab.Start();
                started.TrySetResult();
            }
            tab.SnapshotAcquired += Reconnect;
            Task<TerminalSnapshot?> first;
            try
            {
                first = RestoreAsync();
                await started.Task.WaitAsync(token);
            }
            finally { tab.SnapshotAcquired -= Reconnect; }
            await tab.Completion.WaitAsync(token);
            if (tab.ConnectionWarning != "ConnectionAttemptFailed" ||
                !ReferenceEquals(await first.WaitAsync(TimeSpan.FromSeconds(2), token), previous) ||
                !pane.IsCurrentSnapshotRendered || tab.HasPendingFrame)
                throw new InvalidOperationException("Interrupted recovery lost the last drawing or the connection warning.");
            CheckDisplayWarning("TerminalCaptureLimit");
            Hide();
            await RestoreAsync();
            CheckDisplayWarning("TerminalCaptureLimit");
        }

        internal async Task FailReconnectAsync(bool restoreEarly = false, bool failValidation = false)
        {
            var selection = SelectReadyText();
            await BeginHiddenDisconnectAsync();
            var first = restoreEarly ? RestoreAsync() : null;
            await FinishFinalCaptureAsync(first);
            if (!tab.CanReconnect || !tab.HasPendingFrame || first?.IsCompleted == true)
                throw new InvalidOperationException("Reconnect missed the queued final frame.");
            bool connected = false;
            tab.Connected += _ => connected = true;
            await RunFailedReconnectAsync(failValidation);
            if (connected || tab.ConnectionWarning != "ConnectionAttemptFailed" || string.IsNullOrEmpty(tab.ConnectionStatus) ||
                failValidation && !tab.ConnectionStatus.Contains("Channel closed during startup."))
                throw new InvalidOperationException("The failed reconnect lost its warning.");
            CheckLastLine(await (first ?? RestoreAsync()));
            selection.CheckMatch("ady");
            if (tab.AiSession is not null || ((App)Application.Current).Ai.ShareUnavailable(tab) is null)
                throw new InvalidOperationException("The failed reconnect exposed a different session from the retained screen.");
        }

        private async Task FailNextCaptureAsync(Action trigger)
        {
            var rejected = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            int attempts = 0;
            void Reject()
            {
                attempts++;
                rejected.TrySetResult();
                throw new ResourceLimitException();
            }
            tab.SnapshotAcquired += Reject;
            try
            {
                trigger();
                await rejected.Task.WaitAsync(token);
                await Task.Delay(100, token);
                if (attempts != 1) throw new InvalidOperationException("Capture retried continuously under pressure.");
            }
            finally { tab.SnapshotAcquired -= Reject; }
        }

        internal async Task RestoreLocalEchoAsync()
        {
            long received = tab.InputSession!.ReceivedPayloadBytes;
            await FailNextCaptureAsync(() => SendText(pane, "echo-test"));
            Hide();
            var shown = await RestoreAsync();
            if (tab.InputSession.ReceivedPayloadBytes != received || shown?.Contains("echo-test") != true)
                throw new InvalidOperationException("The first restore missed local echo after a failed capture.");
        }

        internal async Task RestoreSilentReconnectAsync()
        {
            wire.Socket.Shutdown(SocketShutdown.Send);
            await tab.Completion.WaitAsync(token);
            await WaitForDrawingAsync(view => view.Contains("ready"));
            var accept = listener.AcceptTcpClientAsync(token);
            await FailNextCaptureAsync(() => tab.Start());
            using var next = await accept;
            await ReadTelnetNegotiationAsync(next);
            if (tab.AiSession is not null) throw new InvalidOperationException("Old screen exposed the new session.");
            Hide();
            var shown = await RestoreAsync();
            if (shown?.Count != 0 || tab.InputSession?.ReceivedPayloadBytes != 0 || tab.AiSession != tab.InputSession)
                throw new InvalidOperationException("Silent reconnect did not replace the old screen on restoration.");
        }

        internal async Task ReconnectWhileHiddenAsync()
        {
            var selection = SelectReadyText();
            await BeginHiddenDisconnectAsync();
            await FinishFinalCaptureAsync();
            await ConnectHiddenAndRestoreAsync();
            selection.CheckRetired(survivingPrefix: "");
        }

        private SelectionCheck SelectReadyText()
        {
            pane.AutomationSelect(new(0, 2, 0, 5));
            var selection = new SelectionCheck(pane);
            selection.CheckMatch("ady");
            return selection;
        }

        private async Task ConnectHiddenAndRestoreAsync()
        {
            var connected = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            tab.Connected += _ => connected.TrySetResult();
            tab.Start();
            using var next = await listener.AcceptTcpClientAsync(token);
            var stream = await ReadTelnetNegotiationAsync(next);
            await connected.Task.WaitAsync(token);
            if (tab.AiSession is not null)
                throw new InvalidOperationException("The new session was offered while the old screen was visible.");
            var bytes = "second-session\r\n"u8.ToArray();
            await stream.WriteAsync(bytes, token);
            while (tab.InputSession!.ReceivedPayloadBytes < bytes.Length) await Task.Delay(10, token);
            var shown = await RestoreAsync();
            if (shown?.Contains("second-session") != true || tab.AiSession != tab.InputSession)
                throw new InvalidOperationException("The restored screen and sharing target must belong to the new session.");
        }
    }
}
