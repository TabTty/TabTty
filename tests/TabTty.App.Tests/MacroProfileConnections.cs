using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task CheckMacroProfileConnectionsAsync(App app, string directory)
    {
        var owner = app.CreateWindow(restorePlacement: false);
        owner.Show();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        var token = deadline.Token;
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        using var replacement = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        replacement.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        string profiles = Directory.CreateDirectory(Path.Combine(directory, "profiles")).FullName;
        string path = Path.Combine(profiles, "reviewed.ttty");
        string logs = Path.Combine(profiles, "received");
        var original = ConnectionProfile.CreateTelnet("Reviewed", "127.0.0.1", port,
            recordRaw: true, recordText: true, recordTerminal: true);
        var draft = JsonNode.Parse(original.ToEditorJson())!;
        draft["logging"]!["directory"] = logs;
        draft["logging"]!["encoding"] = "utf-8";
        await original.Edit(draft.ToJsonString()).SaveNewAsync(path, token);
        byte[] reviewed = await File.ReadAllBytesAsync(path, token);
        var changed = ConnectionProfile.CreateTelnet("Changed", "127.0.0.1", ((IPEndPoint)replacement.LocalEndpoint).Port);
        string first = Path.Combine(Directory.CreateDirectory(Path.Combine(directory, "first")).FullName, "connect.tttym");
        string second = Path.Combine(Directory.CreateDirectory(Path.Combine(directory, "second")).FullName, "connect.tttym");
        const string source = """
            #tttym 1
            SetBaseDirectory("../profiles");
            Connect("reviewed.ttty", logFilenameTemplate: "daily", logCollision: "append");
            WaitLine(Literal("reviewed-payload"), 5000);
            """;
        await File.WriteAllTextAsync(first, source, token);
        await File.WriteAllTextAsync(second, source + "\n// independent macro", token);
        try
        {
            await SetLanguage("en");
            var tab = await Launch(first, approveLaunch: true);
            var review = await Review(first);
            bool englishEncoding = FindControls<DialogText>(review).Any(field => field.Text == "UTF-8 (without BOM)");
            Select(review, "Cancel");
            await tab.Macro!.Completion.WaitAsync(token);
            CheckMacroLaunch(englishEncoding, "English macro review omitted the shared log file encoding or BOM policy.");
            CheckMacroLaunch(tab.Macro.Status.Result == "UserCancelled" && !listener.Pending() && !Directory.Exists(logs),
                "Cancelling profile review started a connection or recording, or lost the cancellation result.");
            await CheckInvalidEncodingAsync("logging.encoding is invalid.");

            Directory.CreateDirectory(logs);
            string dailyLog = Path.Combine(logs, "daily.raw.tttylog");
            byte[] existing = [0xff, 0x00, 0x41];
            await File.WriteAllBytesAsync(dailyLog, existing, token);
            tab = await Launch(first);
            review = await Review(first);
            await File.WriteAllTextAsync(path, changed.ToEditorJson(), token);
            Select(review, "Connect once");
            await FinishConnection(tab);
            CheckMacroLaunch(!replacement.Pending() && Directory.EnumerateFiles(logs, "*.raw.tttylog").Any(),
                "The connection or recording used the profile written after review.");
            await File.WriteAllBytesAsync(path, reviewed, token);

            await SetLanguage("ja");
            await CheckInvalidEncodingAsync("logging.encoding が不正です。");
            tab = await Launch(first);
            review = await Review(first);
            CheckMacroLaunch(FindControls<Button>(review).Any(button => Equals(button.Content, "今回だけ接続")),
                "Japanese macro profile review was missing Connect once.");
            bool japaneseEncoding = FindControls<DialogText>(review).Any(field => field.Text == "UTF-8（BOM なし）");
            Select(review, "この版を信頼して接続");
            await FinishConnection(tab);
            CheckMacroLaunch(japaneseEncoding, "Japanese macro review omitted the shared log file encoding or BOM policy.");
            tab = await Launch(second, approveLaunch: true);
            await FinishConnection(tab);
            byte[] payload = "reviewed-payload\r\n"u8.ToArray();
            byte[] expected = [.. existing, .. payload, .. payload, .. payload];
            CheckMacroLaunch((await File.ReadAllBytesAsync(dailyLog, token)).SequenceEqual(expected),
                "The append policy failed to retain all three macro connections in the reviewed Raw log.");
            byte[] utf8 = [.. payload, .. payload, .. payload];
            foreach (string name in new[] { "daily.log", "daily.term.tttylog" })
                CheckMacroLaunch((await File.ReadAllBytesAsync(Path.Combine(logs, name), token)).SequenceEqual(utf8),
                    $"The macro did not use the approved UTF-8 selection for {name}.");
            CheckMacroLaunch(app.Profiles.ReadRegistrations().Count == 0,
                "A macro connection registered the reviewed profile.");

            await CheckEmbeddedHandoffAsync();
            await CheckManualRecordingAsync();

            var ssh = ConnectionProfile.CreateSsh("Saved password", "127.0.0.1", "operator",
                password: new("Macro default", "password"), methods: ["publicKey"], privateKey: new("Login key", "privateKey"));
            await File.WriteAllTextAsync(path, ssh.ToEditorJson(), token);
            tab = await Launch(second);
            var sshReview = await FindReview("ProfileTrustReview");
            var values = FindControls<DialogText>(sshReview).Select(field => field.Text).ToArray();
            CheckMacroLaunch(values.Contains(second) && values.Contains("Macro default") && values.Contains("Login key"),
                "The SSH review omitted the configured macro password or authentication key reference.");
            Select(sshReview, App.Text("Cancel"));
            await tab.Macro!.Completion.WaitAsync(token);

            var remotePath = @"\\localhost\TabTty-profile-review-test\profile.ttty";
            var read = app.Profiles.AdmitAsync(owner, remotePath, first, token);
            var readReview = await FindReview("ProfileReadSource");
            values = FindControls<DialogText>(readReview).Select(field => field.Text).ToArray();
            CheckMacroLaunch(values.Contains(first) && values.Contains(remotePath),
                "Read consent omitted the requesting macro or the source path.");
            Select(readReview, App.Text("Cancel"));
            try { await read; throw new InvalidOperationException("Declining remote read consent admitted a profile."); }
            catch (SshInteractionCancelledException) { }
            Console.WriteLine("PASS MacroConnectReviewsResolvedSnapshotAcrossLanguagesAndCallers");
        }
        finally { owner.Close(); }

        async Task<TerminalTab> Launch(string macroPath, bool approveLaunch = false)
        {
            var prior = owner.TerminalTabs.ToHashSet();
            var request = owner.OpenExternalMacroAsync(new InstanceLaunch(macroPath, []));
            if (approveLaunch)
                await DecideMacroRequest(app, owner, macroPath, App.Text("MacroNoArguments"), "MacroAlwaysAllow");
            await request.WaitAsync(token);
            return owner.TerminalTabs.Single(tab => !prior.Contains(tab));
        }

        async Task CheckInvalidEncodingAsync(string expected)
        {
            var invalid = JsonNode.Parse(original.ToEditorJson())!;
            invalid["logging"]!["raw"] = false;
            invalid["logging"]!["text"] = false;
            invalid["logging"]!["terminal"] = false;
            invalid["logging"]!["encoding"] = "private-invalid-value";
            await File.WriteAllTextAsync(path, invalid.ToJsonString(), token);
            string generic = App.Text("MacroErrorConnectionFailed");
            string caller = Path.Combine(directory, "invalid-encoding.tttym");
            await File.WriteAllTextAsync(caller, $$"""
                #tttym 1
                try {
                    Connect("profiles/reviewed.ttty");
                } catch (MacroError error) {
                    if (error.Code == ErrorCode.ConnectionFailed && error.Message == "{{generic}}") { throw; }
                }
                """, token);
            var failed = await Launch(caller, approveLaunch: true);
            await failed.Completion.WaitAsync(token);
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            CheckMacroLaunch(failed.Macro!.Status is { State: MacroRunState.Failed, Result: "ConnectionFailed",
                    Position: { Line: 3, Column: 5 } } && !listener.Pending(),
                "Invalid logging.encoding changed the caught or rethrown Connect error or started transport.");
            string label = App.Text("MacroStateFailed") + " " + string.Format(App.Text("MacroLocation"), 3, 5, expected);
            CheckMacroLaunch(failed.ConnectionStatus.Contains(generic) &&
                !failed.ConnectionStatus.Contains("logging.encoding") &&
                FindControls<TextBlock>(TerminalStatusBar(failed)).Any(block => block.IsVisible && block.Text == label),
                "The macro status must identify only the invalid profile field and the failing call.");
            await File.WriteAllBytesAsync(path, reviewed, token);
        }

        async Task CheckManualRecordingAsync()
        {
            string manual = Path.Combine(profiles, "manual.ttty");
            var settings = JsonNode.Parse(original.ToEditorJson())!;
            var logging = settings["logging"]!;
            logging["directory"] = logs;
            logging["filenameTemplate"] = "manual";
            logging["text"] = false;
            await original.Edit(settings.ToJsonString()).SaveNewAsync(manual, token);
            var admission = app.Profiles.AdmitAsync(owner, manual, null, token, reconnect: false, previousOnce: null);
            var review = await FindReview("ProfileTrustReview");
            bool defaultEncoding = FindControls<DialogText>(review).Any(field => field.Text == "UTF-16 LE (with BOM)");
            logging["encoding"] = "utf-8";
            await File.WriteAllTextAsync(manual, settings.ToJsonString(), token);
            Select(review, App.Text("ProfileConnectOnce"));
            using var approved = await admission;
            CheckMacroLaunch(defaultEncoding, "A Terminal recording review omitted the default encoding.");
            await using (var session = await TerminalSession.ConnectReviewedAsync(manual, approved.Profile, null, token))
            using (var peer = await listener.AcceptTcpClientAsync(token))
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "A"u8.ToArray(), token);
            CheckMacroLaunch((await File.ReadAllBytesAsync(Path.Combine(logs, "manual.term.tttylog"), token))
                .SequenceEqual(new byte[] { 0xff, 0xfe, 0x41, 0x00 }), "Manual recording reopened the edited profile.");

            logging["terminal"] = false;
            await File.WriteAllTextAsync(manual, settings.ToJsonString(), token);
            var reconnect = app.Profiles.AdmitAsync(owner, manual, null, token, reconnect: true, approved.Once);
            review = await FindReview("ProfileTrustReview");
            bool rawEncoding = FindControls<DialogText>(review).Any(field => field.Text is "UTF-8 (without BOM)" or "UTF-16 LE (with BOM)");
            Select(review, App.Text("ProfileConnectOnce"));
            using var current = await reconnect;
            CheckMacroLaunch(!rawEncoding, "Raw-only review displayed an inapplicable encoding.");
            CheckMacroLaunch(current.Profile.LogEncoding == LogFileEncoding.Utf8 && !current.Profile.RecordTerminal,
                "Reconnect did not read the edited profile.");
        }

        async Task CheckEmbeddedHandoffAsync()
        {
            await SetLanguage("en");
            string caller = Path.Combine(Path.GetDirectoryName(first)!, "handoff.tttym");
            await File.WriteAllTextAsync(caller, """
                #tttym 1
                var message = "external";
                try { Connect("../profiles/reviewed.ttty", logFilenameTemplate: "handoff", logCollision: "append"); }
                catch (MacroError failure) { WriteLine("unexpected recovery"); return; }
                try { WaitPrompt(Literal("ready"), 0); return; }
                catch (MacroError failure) { }
                WaitPrompt(Regex(@"(?<=ready):suffix"), 5000);
                WaitPrompt(Literal("following"), 5000);
                WriteLine(message);
                """, token);
            const string embedded = """
                var message = "embedded";
                WaitPrompt(Literal("boot"), 5000);
                WriteLine(message, markReceiveBoundary: true);
                WaitPrompt(Literal("ready"), 5000);
                return;
                WriteLine("unexpected embedded continuation");
                """;
            await WriteBody(embedded);
            long compilations = MacroProgram.PostConnectionCompilations;
            long beforeLaunch = MacroLimits.ApplicationMemory.Used;
            var tab = await Launch(caller, approveLaunch: true);
            var review = await Review(caller);
            CheckMacroLaunch(FindControls<DialogText>(review).Any(field => field.Text.Contains("unexpected embedded continuation", StringComparison.Ordinal)),
                "The profile trust review omitted the embedded source.");
            Select(review, App.Text("ProfileConnectOnce"));
            using (var peer = await listener.AcceptTcpClientAsync(token))
            {
                var wire = peer.GetStream();
                await wire.WriteAsync("boot"u8.ToArray(), token);
                await ConsumeNegotiation(wire);
                using var lines = new StreamReader(wire, leaveOpen: true);
                CheckMacroLaunch(await lines.ReadLineAsync(token) == "embedded" && tab.InputSession is null,
                    "External Connect sent out of order or relinquished ownership during the embedded phase.");
                tab.Macro!.Pause();
                await wire.WriteAsync("\r\nready:suffix\r\nfollowing"u8.ToArray(), token);
                peer.Client.Shutdown(SocketShutdown.Send);
                while (tab.AiSession?.AiConnectionEnded != true) await Task.Delay(10, token);
                tab.Macro.Resume();
                CheckMacroLaunch(await lines.ReadLineAsync(token) == "external",
                    "External Connect lost the shared cursor, unread suffix, or caller locals.");
                await tab.Macro!.Completion.WaitAsync(token);
                CheckMacroLaunch(tab.Macro.Status is { State: MacroRunState.Completed, PostConnection: false },
                    "The external macro did not finish after the embedded phase.");
                tab.Disconnect();
            }
            await tab.Completion.WaitAsync(token);
            CheckMacroLaunch(MacroProgram.PostConnectionCompilations == compilations + 1 &&
                MacroLimits.ApplicationMemory.Used == beforeLaunch,
                "External Connect compiled the embedded body more than once or retained its launch reservation.");
            CheckMacroLaunch(Directory.EnumerateFiles(logs, "handoff*.raw.tttylog").Count() == 1,
                "The two phases did not share one recording.");

            foreach (string result in new[] { "WaitTimeout", "Stopped", "Disconnected" })
            {
                long wait = result == "WaitTimeout" ? 100 : 5000;
                await WriteBody($"WaitPrompt(Literal(\"absent\"), {wait});");
                tab = await Launch(caller);
                Select(await Review(caller), App.Text("ProfileConnectOnce"));
                using (var peer = await listener.AcceptTcpClientAsync(token))
                {
                    var wire = peer.GetStream();
                    await ConsumeNegotiation(wire);
                    if (result != "WaitTimeout")
                    {
                        while (!tab.Macro!.Status.PostConnection) await Task.Delay(10, token);
                        if (result == "Stopped") tab.Macro.Stop();
                        else tab.Disconnect();
                    }
                    await tab.Macro!.Completion.WaitAsync(token);
                    CheckMacroLaunch(tab.Macro.Status.PostConnection &&
                        tab.Macro.Status.Result == result &&
                        (tab.InputSession is not null) == (result != "Disconnected") && !wire.DataAvailable,
                        "The embedded failure leaked to the caller or failed to restore manual input.");
                    tab.Disconnect();
                }
                await tab.Completion.WaitAsync(token);
            }
            await WriteBody("\nif (false) { Connect(\"other.ttty\"); }");
            tab = await Launch(first);
            await tab.Macro!.Completion.WaitAsync(token);
            string sourceError = TerminalTab.PostConnectionSourceError(new MacroSourceException("PostConnectionSubset", new(2, 14)));
            CheckMacroLaunch(tab.Macro.Status.DisplayDetail == sourceError && !listener.Pending(),
                "External Connect hid the embedded source error or opened a transport.");
            await File.WriteAllBytesAsync(path, reviewed, token);
            Console.WriteLine("PASS ExternalMacroHandoffSharesCursorRecordingAndInput");

            Task WriteBody(string source)
            {
                draft["postConnectionMacro"] = new JsonObject { ["version"] = 1, ["source"] = source };
                return File.WriteAllTextAsync(path, draft.ToJsonString(), token);
            }

            Task ConsumeNegotiation(NetworkStream wire)
            {
                byte[] negotiation = new byte[new TelnetProtocol("xterm", 80, 24).Start().Length];
                return wire.ReadExactlyAsync(negotiation, token).AsTask();
            }
        }

        async Task<Window> FindReview(string title)
        {
            Window? review;
            while ((review = app.Windows.OfType<Window>().FirstOrDefault(window =>
                window.IsLoaded && window.Title == App.Text(title))) is null)
                await Task.Delay(10, token);
            return review;
        }

        async Task<Window> Review(string caller)
        {
            var review = await FindReview("ProfileTrustReview");
            var values = FindControls<DialogText>(review).Select(field => field.Text).ToArray();
            CheckMacroLaunch(values.Contains(caller) && values.Contains(path, StringComparer.OrdinalIgnoreCase) &&
                values.Contains($"127.0.0.1 [{port}]") && values.Any(value => value.Contains(App.Text("RecordRaw"))),
                "The macro review omitted the calling source, resolved path, destination or recording format.");
            var buttons = FindControls<Button>(review).ToList();
            CheckMacroLaunch(Equals(buttons.Single(button => button.IsDefault).Content, App.Text("Cancel")) &&
                buttons.Any(button => Equals(button.Content, App.Text("ProfileTrustAndConnect"))) &&
                !buttons.Any(button => Equals(button.Content, App.Text("ProfileImportAndConnect"))),
                "The macro review offered the wrong trust choices.");
            return review;
        }

        async Task FinishConnection(TerminalTab tab)
        {
            using (var peer = await listener.AcceptTcpClientAsync(token))
            {
                await peer.GetStream().WriteAsync("reviewed-payload\r\n"u8.ToArray(), token);
                await tab.Macro!.Completion.WaitAsync(token);
                CheckMacroLaunch(tab.Macro.Status.State == MacroRunState.Completed, $"Profile connection failed: {tab.Macro.Status}");
            }
            await tab.Completion.WaitAsync(token);
        }

        Task SetLanguage(string choice) => app.SaveSettingsAsync(app.SettingsRevision, new(Language: choice));

        static void Select(Window review, string label) => FindControls<Button>(review)
            .Single(button => Equals(button.Content, label)).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
    }
}
