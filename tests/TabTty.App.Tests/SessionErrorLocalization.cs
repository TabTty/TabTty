using System.IO;
using System.Windows;
using System.Windows.Controls;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static void ExpectSessionFailure(TerminalTab tab, string language, string reason)
    {
        if (!FindControls<TextBlock>(TerminalStatusBar(tab)).Any(text => text.Text.Contains(reason)))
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

    private static Task CheckSessionErrorLocalizationAsync(App app, string directory) =>
        WithLocalizedTabAsync(app, Path.Combine(directory, "diagnostic.ttty"), (tab, language) =>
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
            return Task.CompletedTask;

            void Expect(string reason) => ExpectSessionFailure(tab, language, reason);
        });
}
