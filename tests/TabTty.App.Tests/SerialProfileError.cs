using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Win32.SafeHandles;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    [DllImport("kernel32.dll", EntryPoint = "CreateFileW", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern SafeFileHandle OpenSerialTestPipe(string path, uint access, uint share, nint security,
        uint disposition, uint flags, nint template);

    private static async Task CheckSerialProfileErrorAsync(App app, string directory)
    {
        const string port = "COM4294967295";
        string path = Path.Combine(directory, "missing-port.ttty");
        await ConnectionProfile.CreateSerial("Missing port", new(port)).SaveNewAsync(path);
        await WithLocalizedTabAsync(app, path, async (tab, language) =>
        {
            tab.Start();
            await tab.Completion.WaitAsync(TimeSpan.FromSeconds(10));
            Expect(language == "ja" ? $"ポート {port} が見つかりません。" : $"Port {port} was not found.");
            var denied = new System.ComponentModel.Win32Exception(5);
            tab.ShowConnectionCommandFailure(new PasteEncodingResetException(new SerialBreakInProgressException(), 1024));
            Expect(language == "ja" ? "貼り付け後に ASCII に戻せませんでした。" : "Could not return to ASCII after paste.");
            var cause = new IOException(denied.Message, denied);
            tab.ShowConnectionFailure(new SerialOpenException(port, cause), false);
            Expect(language == "ja" ? $"ポート {port} は使用中か、アクセスが拒否されました。" :
                $"Port {port} is in use or access was denied.");
            tab.ShowConnectionFailure(new SerialOpenException(port, cause, configuring: true), false);
            Expect(language == "ja" ? $"{port} に指定した設定をドライバーに適用または確認できませんでした。" :
                $"The driver could not apply or verify the requested settings for {port}.");
            tab.ShowConnectionFailure(new SerialLineException(SerialReceiveFault.Overrun), true);
            Expect(language == "ja" ? "COM ポートで受信オーバーランが発生し、一部のデータが失われました。" :
                "COM receive overrun. Some input was lost.");
            CheckConcurrentRecordingFailure(tab, language);
            tab.ShowConnectionFailure(new SerialLineException(SerialReceiveFault.ParityOrFraming), true);
            Expect(language == "ja" ? "COM ポートでパリティエラーまたはフレーミングエラーが発生しました。" :
                "The COM driver reported a parity or framing error.");
            tab.ShowConnectionFailure(new SerialLineException(SerialReceiveFault.OverrunAndParityOrFraming), true);
            Expect(App.Text("SerialReceiveOverrun"));
            Expect(App.Text("SerialReceiveParityOrFraming"));
            var broken = new System.ComponentModel.Win32Exception(109);
            tab.ShowConnectionFailure(new SerialLineException(broken, SerialReceiveFault.Read), true);
            Expect((language == "ja" ? "COM ポートの読み取りに失敗しました。" :
                "Could not read from the COM port.") + " " + broken.Message);
            var driver = new System.ComponentModel.Win32Exception(1);
            tab.ShowConnectionFailure(new AggregateException(new SerialLineException(SerialReceiveFault.OverrunAndParityOrFraming),
                new SerialSignalException(SerialSignal.ClearBreak, driver)), true);
            Expect(App.Text("SerialReceiveOverrun"));
            Expect(App.Text("SerialReceiveParityOrFraming"));
            Expect(string.Format(App.Text("SerialBreakClearFailed"), driver.Message));
            if (tab.CanAutoCloseOnDisconnect) throw new IOException("A failed serial session could close automatically.");
            foreach (var (signal, english, japanese) in new[]
            {
                (SerialSignal.ClearDtr, "Could not change DTR.", "DTR を変更できませんでした。"),
                (SerialSignal.SetRts, "Could not change RTS.", "RTS を変更できませんでした。"),
                (SerialSignal.StartBreak, "Could not start BREAK.", "BREAK を開始できませんでした。"),
                (SerialSignal.ClearBreak, "Could not clear BREAK.", "BREAK を解除できませんでした。"),
            })
            {
                tab.ShowConnectionCommandFailure(new SerialSignalException(signal, driver));
                Expect((language == "ja" ? japanese : english) + " " + driver.Message);
            }
            void Expect(string reason) => ExpectSessionFailure(tab, language, reason);
        }, async language =>
        {
            await CheckSerialKeyStatusAsync(directory, language);
            await CheckSerialKeyStatusAsync(directory, language, failPaste: true);
            await CheckMouseDuringSerialBreakAsync(directory, language);
            await CheckMouseDeliveryNoticeAsync(directory);
        });

        string macroPath = Path.Combine(directory, "receive-loss.tttym");
        await WithLocalizedTabAsync(app, macroPath, (tab, language) =>
        {
            using var program = MacroProgram.Parse(macroPath, "#tttym 1\nSleep(0);");
            tab.PrepareMacro(program, []);
            try
            {
                CheckConcurrentRecordingFailure(tab, language);
                var driver = new System.ComponentModel.Win32Exception(31, "private driver detail");
                var loss = new SerialLineException(SerialReceiveFault.OverrunAndParityOrFraming);
                foreach (var failure in new Exception[] { loss,
                    new AggregateException(loss, new SerialSignalException(SerialSignal.ClearBreak, driver)) })
                {
                    tab.ShowConnectionFailure(failure, true);
                    ExpectSessionFailure(tab, language, App.Text("SerialReceiveOverrun"));
                    ExpectSessionFailure(tab, language, App.Text("SerialReceiveParityOrFraming"));
                    if (tab.ConnectionStatus.Contains(driver.Message) || tab.CanAutoCloseOnDisconnect)
                        throw new IOException("External macro exposed a driver detail or hid data loss.");
                }
                foreach (var (fault, key) in new[]
                {
                    (SerialReceiveFault.Read, "SerialReadFailed"),
                    (SerialReceiveFault.StatusQuery, "SerialReceiveStatusFailed"),
                })
                {
                    var failure = RecordingFailure.FromReceive(new SerialLineException(driver, fault));
                    if (tab.RecordingNoticeDetail(failure) != string.Format(App.Text(key), "").TrimEnd() ||
                        !TerminalTab.RecordingFailureDetail(failure).Contains(driver.Message))
                        throw new IOException($"Recording notification exposed or lost a driver detail for {language}.");
                }
                tab.ShowConnectionFailure(new SerialLineException(driver), true);
                ExpectSessionFailure(tab, language, App.Text("MacroErrorConnectionFailed"));
                if (tab.ConnectionStatus.Contains(driver.Message)) throw new IOException("Driver detail escaped.");
                return Task.CompletedTask;
            }
            finally { tab.DisposeMacro(); }
        });
    }

    private static void CheckConcurrentRecordingFailure(TerminalTab tab, string language)
    {
        var receive = new SerialLineException(SerialReceiveFault.OverrunAndParityOrFraming);
        var driver = new System.ComponentModel.Win32Exception(31, "private release detail");
        tab.ShowRecordingStartFailure("disk full", new AggregateException(receive,
            new SerialSignalException(SerialSignal.ClearBreak, driver)));
        tab.ShowRecordingStartFailure("disk full", receive);
        if (tab.IsExternalMacro)
        {
            if (tab.ConnectionStatus.Contains(driver.Message))
                throw new IOException("External macro exposed a release diagnostic.");
        }
        else ExpectSessionFailure(tab, language, string.Format(App.Text("SerialBreakClearFailed"), driver.Message));
        foreach (string notice in new[] { App.Text("SerialReceiveOverrun"), App.Text("SerialReceiveParityOrFraming"),
            string.Format(App.Text("RecordingStartFailed"), "disk full") })
            ExpectSessionFailure(tab, language, notice);
    }

    private static async Task<byte[]> RunSerialMousePeerAsync(string directory, SerialControl control,
        Func<TerminalSession, TerminalTab, TerminalMouseInput, CancellationToken, Task> exercise)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = timeout.Token;
        string pipeName = $"TabTty-mouse-{Guid.NewGuid():N}";
        using var peer = new NamedPipeServerStream(pipeName, PipeDirection.In, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous);
        var connect = peer.WaitForConnectionAsync(token);
        // The adapters own overlapped I/O. Leave the handle unbound to the CLR completion port.
        using var handle = OpenSerialTestPipe(@"\\.\pipe\" + pipeName, 0x40000000, 0, 0, 3, 0x40000000, 0);
        if (handle.IsInvalid) throw new System.ComponentModel.Win32Exception(Marshal.GetLastPInvokeError());
        await connect;
        using var received = new MemoryStream();
        var reading = peer.CopyToAsync(received, token);
        using ISerialSessionWire wire = new NativeSerialSessionWire(handle, new("COM1"), control);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateSerial("Mouse", new("COM1")), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1000h\u001b[?1006h"u8.ToArray(), token);
        var screen = (TerminalSnapshot)await session.GetOutputAsync(token);
        var press = new TerminalMouseInput(0, 1, 1, false, false, TerminalModifiers.None, screen.Mouse.Generation);
        var tab = new TerminalTab(Path.Combine(directory, "mouse.ttty"));
        const System.Reflection.BindingFlags fixture = System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance;
        typeof(TerminalTab).GetField("session", fixture)!.SetValue(tab, session);
        try { await exercise(session, tab, press, token); }
        finally
        {
            await session.DisposeAsync();
            await session.ReleaseRetainedOutputAsync();
        }
        await reading;
        return received.ToArray();
    }

    private static (Action<TerminalMouseInput> Click, System.Threading.Channels.ChannelWriter<TerminalMouseInput?> Writer, Task Pump)
        StartMouseFixture(TerminalTab tab, TerminalSession session)
    {
        const System.Reflection.BindingFlags fixture = System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance;
        var reports = (System.Threading.Channels.Channel<TerminalMouseInput?>)typeof(TerminalTab).GetField("mouseInput", fixture)!.GetValue(tab)!;
        var pane = (TerminalSurface)typeof(TerminalTab).GetField("output", fixture)!.GetValue(tab)!;
        var click = (Action<TerminalMouseInput>)typeof(TerminalSurface).GetField("MouseInput", fixture)!.GetValue(pane)!;
        var pump = (Task)typeof(TerminalTab).GetMethod("SendMouseAsync", fixture)!.Invoke(tab, [session])!;
        return (click, reports.Writer, pump);
    }

    private static async Task CheckMouseDeliveryNoticeAsync(string directory)
    {
        foreach (var fault in new[] { ReleaseFault.Partial, ReleaseFault.Uncertain, ReleaseFault.Zero })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
            var token = timeout.Token;
            var peer = new MouseReleasePeer(fault);
            await using var session = new TerminalSession(peer, ConnectionProfile.CreateSerial("Mouse", new("COM1")), null, 100);
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1000h\u001b[?1006h"u8.ToArray(), token);
            var screen = (TerminalSnapshot)await session.GetOutputAsync(token);
            var press = new TerminalMouseInput(0, 1, 1, false, false, TerminalModifiers.None, screen.Mouse.Generation);
            var tab = new TerminalTab(Path.Combine(directory, "mouse-notice.ttty"));
            typeof(TerminalTab).GetField("session", System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance)!
                .SetValue(tab, session);
            var window = new Window { Content = tab, ShowActivated = false, ShowInTaskbar = false };
            window.Show();
            try
            {
                var (click, writer, pump) = StartMouseFixture(tab, session);
                click(press);
                click(press with { Release = true });
                writer.Complete();
                await pump.WaitAsync(token);
                await peer.Written.Task.WaitAsync(token);
                tab.UpdateLabels();
                if (fault != ReleaseFault.Zero)
                {
                    string prefix = string.Format(App.Text("ConfirmedInputPrefix"), fault == ReleaseFault.Partial ? 3 : 0);
                    if (!FindControls<TextBlock>(tab.Notices).Any(label =>
                        label.Text.Contains(App.Text("InputDeliveryUncertain")) && label.Text.Contains(prefix)))
                        throw new IOException($"Missing retained mouse warning for {fault}.");
                    FindControls<Button>(tab.Notices).Single(button => Equals(button.Content, App.Text("OK")))
                        .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                }
                if (tab.Reports.HasReports) throw new IOException($"Unexpected pending mouse notice for {fault}.");
            }
            finally
            {
                window.Close();
                await session.DisposeAsync();
                await session.ReleaseRetainedOutputAsync();
            }
        }
    }

    private static async Task CheckMouseDuringSerialBreakAsync(string directory, string language)
    {
        byte[] received = await RunSerialMousePeerAsync(directory, new SerialControl(_ => 0), async (session, tab, press, token) =>
        {
            var (click, writer, pump) = StartMouseFixture(tab, session);
            try
            {
                var breaking = session.SendBreakAsync(token);
                string before = tab.ConnectionStatus;
                click(press);
                while (tab.ConnectionStatus == before) await Task.Delay(5, token);
                await breaking;
                string expected = language == "ja" ? "COM ポートの BREAK が有効です。" : "A COM break is in progress.";
                if (tab.InputSession != session || !tab.ConnectionStatus.Contains(expected))
                    throw new IOException($"Click during BREAK did not retain the connection: {tab.ConnectionStatus}");
                click(press with { Release = true });
                click(press);
                writer.Complete();
                await pump.WaitAsync(token);
                await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
            }
            finally
            {
                writer.TryComplete();
            }
        });
        if (!received.AsSpan().SequenceEqual("\u001b[<0;2;2MK"u8))
            throw new IOException("The peer did not receive exactly the subsequent mouse press and key.");
    }

    private static async Task CheckBroadcastStopDuringBreakAsync(App app, string directory, bool rejectClear)
    {
        int clearCount = 0;
        var control = new SerialControl(signal => rejectClear && signal == SerialSignal.ClearBreak && ++clearCount == 1 ? 31 : 0);
        byte[] received = await RunSerialMousePeerAsync(directory, control, async (session, tab, press, token) =>
        {
            var host = new MainWindow(app, () => true);
            host.AddTerminalTab(tab);
            host.Show();
            try
            {
                host.SelectNotificationTab(tab);
                host.UpdateLayout();
                var pane = FindControls<TerminalSurface>(tab).Single();
                app.Broadcast.Start(host);
                app.Broadcast.StartMouse(host, tab, pane, 1);
                await app.Broadcast.RouteMouseAsync(host, pane, 1, press);
                var breaking = session.SendBreakAsync(token);
                var release = app.Broadcast.RouteMouseAsync(host, pane, 1, press with { Release = true, Column = 3, Row = 4 });
                if (release.IsCompleted) throw new IOException("The release did not wait for BREAK.");
                app.Broadcast.Stop(host);
                await release.WaitAsync(token);
                try { await breaking; }
                catch (SerialSignalException error) when (rejectClear && error.Signal == SerialSignal.ClearBreak) { }
                while (!app.Broadcast.CanStart(host)) await Task.Delay(5, token);
                app.Broadcast.StopMouse(pane, 1);
                if (rejectClear)
                {
                    var report = app.StatusReports.Pending(host).Single(item =>
                        item.Content.Summary.Contains(App.Text("BroadcastGestureCancelled"), StringComparison.Ordinal));
                    if (!report.Content.Details.Contains(App.Text("SerialBreakInProgress"), StringComparison.Ordinal) ||
                        !report.Content.Details.Contains(TerminalTab.DialogTargetLabel(session), StringComparison.Ordinal))
                        throw new IOException($"Missing mouse release failure: {report.Content.Details}");
                    await AcknowledgeWindowReportAsync(host, report.Content.Details);
                }
                else await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
            }
            finally
            {
                app.Broadcast.Stop(host);
                typeof(TerminalTab).GetProperty(nameof(TerminalTab.IsRunning))!.SetValue(tab, false);
                host.Close();
            }
        });
        if (!received.AsSpan().SequenceEqual(rejectClear ? "\u001b[<0;2;2M"u8 : "\u001b[<0;2;2M\u001b[<0;4;5mK"u8))
            throw new IOException($"Unexpected mouse reports after Stop during BREAK: {Convert.ToHexString(received)}");
        Console.WriteLine(rejectClear ? "PASS BroadcastStopReportsReleaseFailure" : "PASS BroadcastStopReleasesPressedButtonAfterBreak");
    }

    private static async Task CheckSerialKeyStatusAsync(string directory, string language, bool failPaste = false)
    {
        string path = Path.Combine(directory, $"readonly-{language}.bin");
        File.WriteAllBytes(path, []);
        using var handle = File.OpenHandle(path, FileMode.Open, FileAccess.Read, FileShare.Read, FileOptions.Asynchronous);
        int releases = 0;
        var control = new SerialControl(signal => signal == SerialSignal.ClearBreak && ++releases == 1 ? 31 : 0);
        using ISerialSessionWire wire = new NativeSerialSessionWire(handle, new("COM1"), control);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateSerial("Keys", new("COM1")), null, 100);
        bool captured = false;
        var tab = new TerminalTab(Path.Combine(directory, "keys.ttty"), null, captureClipboard: (_, _, _) =>
        {
            captured = true;
            return Task.FromResult<TerminalPaste?>(TerminalPaste.Create("P"));
        });
        typeof(TerminalTab).GetField("session", System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance)!
            .SetValue(tab, session);
        var window = new Window { Content = tab, ShowActivated = false, ShowInTaskbar = false };
        window.Show();
        try
        {
            var pane = FindControls<TerminalSurface>(tab).Single();
            if (failPaste)
            {
                await tab.PasteAsync();
                string warning = language == "ja" ? "貼り付けた内容の一部が接続先に届いた可能性があります。" :
                    "The terminal may have received part of the attempted paste unit.";
                if (!captured || session.AcceptsInput || !tab.ConnectionStatus.Contains(warning, StringComparison.Ordinal))
                    throw new IOException($"Unexpected {language} partial-paste warning: {tab.ConnectionStatus}");
                tab.UpdateLabels();
                if (!tab.Reports.HasReports || !FindControls<TextBlock>(tab.Notices).Any(label => label.Text.Contains(warning)))
                    throw new IOException($"The {language} paste warning did not remain available for acknowledgement.");
                FindControls<Button>(tab.Notices).Single(button => Equals(button.Content, App.Text("OK")))
                    .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                if (tab.Reports.HasReports) throw new IOException("The paste warning remained after acknowledgement.");
                return;
            }
            string denied = new System.ComponentModel.Win32Exception(5).Message;
            await PressKeyAsync((language == "ja" ? "COM ポートへの書き込みに失敗しました。" : "Could not write to the COM port.") + " " + denied);
            if (!tab.Reports.HasReports)
                throw new IOException("An unconfirmed key write did not leave an acknowledgement notice.");
            try { await session.SendBreakAsync(); throw new IOException("Expected BREAK release failure."); }
            catch (SerialSignalException failure) when (failure.Signal == SerialSignal.ClearBreak) { }
            string breakDetail = language == "ja" ? "COM ポートの BREAK が有効です。" : "A COM break is in progress.";
            await PressKeyAsync(breakDetail);
            if (!FindControls<TextBlock>(tab.Notices).Any(label => label.Text.Contains(App.Text("InputDeliveryUncertain"))))
                throw new IOException("A later status change cleared the unconfirmed key warning.");
            FindControls<Button>(tab.Notices).Single(button => Equals(button.Content, App.Text("OK")))
                .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            await tab.PasteAsync();
            if (!captured || tab.InputSession != session || !tab.ConnectionStatus.Contains(breakDetail) || tab.Reports.HasReports)
                throw new IOException($"Unexpected {language} paste status: {tab.ConnectionStatus}");

            async Task PressKeyAsync(string expected)
            {
                string previous = tab.ConnectionStatus;
                SendText(pane, "X");
                using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
                while (tab.ConnectionStatus == previous) await Task.Delay(10, timeout.Token);
                if (!tab.ConnectionStatus.Contains(expected, StringComparison.Ordinal))
                    throw new IOException($"Unexpected {language} key status: {tab.ConnectionStatus}");
            }
        }
        finally
        {
            window.Close();
            await session.DisposeAsync();
            await session.ReleaseRetainedOutputAsync();
        }
    }
}
