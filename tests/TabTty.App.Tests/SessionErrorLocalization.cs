using System.IO;
using System.Text;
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
        const int firstOverEchoBudget = 2 * limit / 3 + 1; // Each あ takes three UTF-8 echo bytes.
        string control = language == "ja" ? "端末に送信する文字列に制御文字が含まれています。" :
            "Terminal input contains a control character.";
        string size = language == "ja" ? "端末に送信する文字列がサイズの上限を超えています。" :
            "Terminal input exceeds the size limit.";
        string budget = language == "ja" ? "端末入力用のメモリが上限に達しました。" :
            "The terminal input memory limit was reached.";
        string unencodable = language == "ja" ? "選択した文字コードでは入力した文字列を送信できません。" :
            "The input text cannot be sent using the selected encoding.";
        string queue = language == "ja" ? "端末入力の待ち行列が上限に達しました。" :
            "The terminal input queue reached its limit.";
        foreach (var (encoding, text, expected, broadcast) in new[]
        {
            ("utf-8", "x\u001b", control, control),
            ("utf-8", new string('a', limit + 1), size, queue),
            ("utf-8", new string('あ', limit / 3 + 1), size, size),
            ("utf-8", new string('あ', firstOverEchoBudget), size, budget),
            ("cp932", new string('あ', limit / 2 + 1), size, size),
            ("cp932", new string('あ', firstOverEchoBudget), budget, budget),
            ("cp932", "😀", unencodable, unencodable),
            ("cp932", "\ud800", unencodable, unencodable),
            ("utf-8", "\ud800", unencodable, unencodable),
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

            app.Broadcast.Start(fixture.Host);
            var input = new TerminalInput(TerminalInputKind.Text, text);
            if (await app.Broadcast.Send(fixture.Host, input, deadline.Token)! || wire.Started.Task.IsCompleted ||
                !app.StatusReports.Pending(fixture.Host).Single().Content.Fields.Contains(
                    new(App.Text("OperationReportReason"), broadcast)))
                throw new IOException($"Incorrect {language} broadcast rejection for {encoding}, {text.Length} units.");
        }
    }

    private static async Task CheckSshAnswerEncodingAsync(App app, TerminalTab tab, string language)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var challenge = new SshChallenge(SshDestination.Parse("test.example", 22), "", "", [new("Code", false)]);
        var response = tab.RequestSshChallengeAsync(challenge, deadline.Token);
        MainWindow.FormWindow? dialog;
        while ((dialog = app.Windows.OfType<MainWindow.FormWindow>().SingleOrDefault(window =>
            window.IsVisible && window.Title == App.Text("KeyboardInteractive"))) is null)
            await Task.Delay(10, deadline.Token);
        var answer = FindControls<PasswordBox>(dialog).Single();
        answer.Password = "fixture\ud800";
        FindControls<Button>(dialog).Single(button => Equals(button.Content, App.Text("SendSshAnswers")))
            .RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        try
        {
            foreach (var secret in await response ?? []) secret.Dispose();
        }
        catch (EncoderFallbackException error)
        {
            const string diagnostic = "The SSH authentication input contains invalid characters.";
            if (error.Message != diagnostic || error.InnerException is not null || error.ParamName is not null ||
                error.CharUnknown != '\0' || error.CharUnknownHigh != '\0' || error.CharUnknownLow != '\0' ||
                error.Index != 0 || error.IsUnknownSurrogate() || error.Data.Count != 1 ||
                SessionProtocolErrors.Code(error) != SessionProtocolError.SshAuthenticationInputEncoding)
                throw new IOException("Unexpected SSH input encoding diagnostic or character details.");

            tab.ShowConnectionFailure(error, false);
            string expected = language == "ja" ? "SSH 認証の入力に無効な文字が含まれています。" : diagnostic;
            ExpectSessionFailure(tab, language, expected);
            using var cleared = answer.SecurePassword;
            if (cleared.Length != 0 || TerminalTab.FailureDetail(error) != expected)
                throw new IOException("Invalid SSH input was retained or exposed.");
            return;
        }
        catch (Exception)
        {
            throw new IOException("Unexpected exception type for invalid SSH input.");
        }
        throw new IOException("The SSH prompt accepted invalid Unicode.");
    }

    private static Task CheckSessionErrorLocalizationAsync(App app, string directory) =>
        WithLocalizedTabAsync(app, Path.Combine(directory, "diagnostic.ttty"), async (tab, language) =>
        {
            string textLabel = language == "ja" ? "受信文字と制御記号（Text）" : "Received text and control markers (Text)";
            string terminalLabel = language == "ja" ? "端末の表示結果（Terminal）" : "Displayed output (Terminal)";
            if (App.Text("RecordText") != textLabel || App.Text("RecordTerminal") != terminalLabel)
                throw new IOException($"Incorrect {language} labels for the recording formats.");
            string invalid = language == "ja"
                ? "端末からの記録データに不正な UTF-16 が含まれているか、データがサイズの上限を超えています。"
                : "The terminal returned invalid UTF-16 recording data or exceeded the output limit.";
            if (TerminalTab.RecordingFailureDetail(RecordingFailure.InvalidOutput) != invalid ||
                TerminalTab.FailureDetail(new RecordingOperationException(RecordingFailure.InvalidOutput with { Message = "changed" })) != invalid)
                throw new IOException("Invalid native recording data lost its localized cause.");
            string diagnostic = RecordingFailure.InvalidOutput.Message;
            if (TerminalTab.FailureDetail(new IOException(diagnostic)) != diagnostic ||
                TerminalTab.RecordingFailureDetail(new(diagnostic)) != diagnostic)
                throw new IOException("A diagnostic without a recording failure kind was classified as invalid output.");
            foreach (var (encoding, label) in new[]
            {
                (LogFileEncoding.Utf8, "UTF-8"),
                (LogFileEncoding.Utf16LE, "UTF-16 LE")
            })
            {
                if (App.Text("LogAppend" + encoding) != label)
                    throw new IOException($"Incorrect {language} append label for {encoding}.");
                foreach (var (failure, english, japanese) in new[]
                {
                    (LogAppendFailure.Access, "read and write access", "読み書きの権限"),
                    (LogAppendFailure.Encoding, "matching encoding", "ファイルに合う文字コード"),
                    (LogAppendFailure.Character, "invalid or incomplete", "不正または不完全")
                })
                {
                    var problem = new LogAppendProblem("report.log", encoding, failure);
                    tab.ShowConnectionFailure(new RecordingStartException(TerminalTab.DescribeAppend(problem)), false);
                    Expect("report.log");
                    Expect(label);
                    Expect(language == "ja" ? japanese : english);
                }
            }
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
            await CheckSshAnswerEncodingAsync(app, tab, language);
            var unrelated = new EncoderFallbackException("Unrelated conversion failure.");
            if (TerminalTab.FailureDetail(unrelated) != unrelated.Message)
                throw new IOException("An unrelated encoding failure was classified as terminal input.");
            await CheckRejectedTerminalInputAsync(app, directory, language);

            void Expect(string reason) => ExpectSessionFailure(tab, language, reason);
        });
}
