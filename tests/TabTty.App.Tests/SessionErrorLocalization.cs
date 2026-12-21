using System.IO;
using System.Windows;
using System.Windows.Controls;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static bool ShowsSessionFailure(TerminalTab tab, string reason) =>
        FindControls<TextBlock>(TerminalStatusBar(tab)).Any(text => text.Text.Contains(reason));

    private static void ExpectSessionFailure(TerminalTab tab, string language, string reason)
    {
        if (!ShowsSessionFailure(tab, reason))
            throw new InvalidOperationException($"Missing {language} localized failure in the terminal status: {reason}");
    }

    private static async Task WithLocalizedTabAsync(App app, string path,
        Func<TerminalTab, string, Task> check, Func<string, Task>? afterClose = null)
    {
        string original = app.LanguageChoice;
        try
        {
            foreach (string language in new[] { "en", "ja" })
            {
                await app.SaveSettingsAsync(app.SettingsRevision, new(Language: language));
                var tab = new TerminalTab(path, null, (80, 24));
                var window = new Window { Content = tab, ShowActivated = false, ShowInTaskbar = false };
                try
                {
                    window.Show();
                    await check(tab, language);
                }
                finally
                {
                    try { await tab.ReleaseRemovedOutputAsync(); }
                    finally { window.Close(); }
                }
                if (afterClose is not null) await afterClose(language);
            }
        }
        finally { await app.SaveSettingsAsync(app.SettingsRevision, new(Language: original)); }
    }

    private static async Task CheckRejectedTerminalInputAsync(App app, string directory, string language)
    {
        const int limit = 1_048_576;
        string control = language == "ja" ? "端末に送信する文字列に制御文字が含まれています。" :
            "Terminal input contains a control character.";
        string size = language == "ja" ? "端末に送信する文字列がサイズの上限を超えています。" :
            "Terminal input exceeds the size limit.";
        string budget = language == "ja" ? "端末入力用のメモリが上限に達しました。" :
            "The terminal input memory limit was reached.";
        foreach (var (encoding, text, expected) in new[]
        {
            ("utf-8", "x\u001b", control),
            ("utf-8", new string('a', limit + 1), size),
            ("utf-8", new string('あ', limit / 3 + 1), size),
            ("cp932", new string('あ', limit / 2 + 1), size),
            ("cp932", new string('あ', 2 * limit / 3 + 1), budget),
        })
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            await using var fixture = new BroadcastFixture(app, directory);
            var wire = new HeldBroadcastWrite();
            wire.Finish.SetResult();
            var profile = ConnectionProfile.CreateSerial("Input", new("COM254"), transmitEncoding: encoding);
            var (tab, _) = fixture.Add(wire, profile);
            fixture.Show();
            SendText(FindControls<TerminalSurface>(tab).Single(), text);
            // Legacy input encoding runs off the UI thread.
            while (!ShowsSessionFailure(tab, expected))
            {
                if (deadline.IsCancellationRequested || wire.Started.Task.IsCompleted)
                    throw new IOException($"Missing {language} rejection for {encoding}, {text.Length} units: {expected}");
                await Task.Delay(10);
            }

            // Broadcast reserves its pending UTF-16 text before preparing any target.
            app.Broadcast.Start(fixture.Host);
            var input = new TerminalInput(TerminalInputKind.Text, text);
            string reason = text.Length > limit ? App.Text("InputQueueFull") : expected;
            if (await app.Broadcast.Send(fixture.Host, input, deadline.Token)! || wire.Started.Task.IsCompleted ||
                !app.StatusReports.Pending(fixture.Host).Single().Content.Fields.Contains(
                    new(App.Text("OperationReportReason"), reason)))
                throw new IOException($"Incorrect {language} broadcast rejection for {encoding}, {text.Length} units.");
        }
    }

    private static Task CheckSessionErrorLocalizationAsync(App app, string directory) =>
        WithLocalizedTabAsync(app, Path.Combine(directory, "diagnostic.ttty"), async (tab, language) =>
        {
            string textLabel = language == "ja" ? "受信文字と制御記号（Text）" : "Received text and control markers (Text)";
            string terminalLabel = language == "ja" ? "端末の表示結果（Terminal）" : "Displayed output (Terminal)";
            if (App.Text("RecordText") != textLabel || App.Text("RecordTerminal") != terminalLabel)
                throw new IOException($"Incorrect {language} labels for the recording formats.");
            var engineFailure = RecordingFailure.FromReceive(new NativeTerminalExecutionException(null));
            if (TerminalTab.RecordingFailureDetail(engineFailure) != App.Text("TerminalExecutionFailed"))
                throw new IOException("Recording lost the terminal operation failure.");
            var inputFailure = RecordingFailure.FromReceive(new InputQueueFullException());
            if (inputFailure.Kind != RecordingFailureKind.InputQueueLimit ||
                TerminalTab.RecordingFailureDetail(inputFailure) != App.Text("InputQueueFull") ||
                TerminalTab.RecordingFailureDetail(new(inputFailure.Message)) != App.Text("InputQueueFull"))
                throw new IOException("Recording lost the input queue failure.");
            var replyFailure = RecordingFailure.FromReceive(SessionProtocolErrors.Limit(SessionProtocolError.TerminalReplyLimit));
            if (TerminalTab.RecordingFailureDetail(replyFailure) != App.Text("TerminalReplyLimit"))
                throw new IOException("Recording lost the terminal reply limit.");
            foreach (var (fault, english, japanese) in new[]
            {
                (SessionProtocolError.SshAuthenticationReply, "Invalid SSH authentication reply.", "SSH の認証応答が正しくありません。"),
                (SessionProtocolError.SshPartialProgression, "Invalid SSH partial authentication progression.", "SSH の多段認証の進行が正しくありません。"),
                (SessionProtocolError.SshPasswordLimit, "The SSH password exceeds the 16,384-byte UTF-8 limit.", "SSH パスワードが UTF-8 で 16,384 バイトの上限を超えました。"),
                (SessionProtocolError.SshInteractiveAnswerLimit, "SSH keyboard-interactive answers exceed the UTF-8 limit of 8,192 bytes per answer or 65,536 bytes in total.", "SSH 対話認証の回答が UTF-8 で 1 件あたり 8,192 バイトまたは合計 65,536 バイトの上限を超えました。"),
                (SessionProtocolError.SshInteractiveRoundLimit, "SSH keyboard-interactive exceeded its round limit.", "SSH の対話認証の応答回数が上限を超えました。"),
                (SessionProtocolError.SshRemoteDisconnect, "The SSH server disconnected.", "SSH サーバーが接続を切断しました。"),
                (SessionProtocolError.SshChannelFrame, "Invalid SSH channel frame.", "SSH チャネルの受信データが正しくありません。"),
                (SessionProtocolError.SshNoOutgoingCipher, "No compatible SSH outgoing cipher algorithm.", "SSH の送信暗号方式が接続先と一致しません。"),
                (SessionProtocolError.SshControlLimit, "The SSH control message limit was reached.", "SSH 制御メッセージが上限に達しました。"),
                (SessionProtocolError.SshApprovalLimit, "Too many SSH host keys are awaiting approval.", "承認待ちの SSH ホスト鍵が上限を超えました。"),
                (SessionProtocolError.SshExchangeProof, "Invalid SSH key exchange reply or host signature.", "SSH の鍵交換応答またはホスト鍵の署名が正しくありません。"),
                (SessionProtocolError.SshPacketFraming, "Invalid SSH packet framing.", "SSH パケットの形式が正しくありません。"),
                (SessionProtocolError.SshChannelWindow, "Invalid SSH channel window or packet limit.", "SSH チャネルのウィンドウサイズまたはパケットの上限が正しくありません。"),
                (SessionProtocolError.TelnetCommand, "Malformed Telnet command.", "Telnet コマンドの形式が正しくありません。"),
            })
            {
                Exception error = fault is SessionProtocolError.SshApprovalLimit or SessionProtocolError.SshControlLimit ? SessionProtocolErrors.Limit(fault)
                    : fault is SessionProtocolError.SshInteractiveRoundLimit or SessionProtocolError.SshRemoteDisconnect
                    ? SessionProtocolErrors.Connection(fault) : SessionProtocolErrors.Invalid(fault);
                tab.ShowConnectionFailure(error, false);
                Expect(language == "ja" ? japanese : english);
            }
            tab.ShowConnectionFailure(SessionProtocolErrors.Limit(SessionProtocolError.TelnetMetadataLimit), false);
            Expect(language == "ja" ? "Telnet の受信情報が上限を超えました。" : "The Telnet receive metadata budget was exhausted.");
            tab.ShowConnectionFailure(SessionProtocolErrors.Limit(SessionProtocolError.TelnetControlLimit), false);
            Expect(language == "ja" ? "Telnet の制御応答が上限を超えました。" : "The Telnet control reply budget was exhausted.");
            foreach (string message in new[] { "Unexpected SSH channel message.", "Invalid SSH authentication reply." })
            {
                if (TerminalTab.FailureDetail(new IOException(message)) != message ||
                    TerminalTab.RecordingFailureDetail(new(message)) != message)
                    throw new IOException("A diagnostic without a protocol code was classified by its wording.");
            }
            tab.ShowConnectionCommandFailure(new TransportClosedException());
            Expect(language == "ja" ? "端末セッションは終了しました。" : "The terminal session has ended.");
            await CheckRejectedTerminalInputAsync(app, directory, language);

            void Expect(string reason) => ExpectSessionFailure(tab, language, reason);
        });
}
