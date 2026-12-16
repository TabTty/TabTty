using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task CheckSshProfileDialogs(App app, string directory, int port, string rotationFile)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(60));
        var token = deadline.Token;
        string path = Path.Combine(directory, "ssh-dialogs.ttty");
        await app.SaveSettingsAsync(app.SettingsRevision, new(AutoClose: false, LogDirectory: Path.Combine(directory, "Logs")));
        await ConnectionProfile.CreateSsh("Dialog fixture", "127.0.0.1", "tabtty-interop", port,
            recordRaw: true, recordText: true, recordTerminal: true, receiveEncoding: "cp932").SaveNewAsync(path, token);
        string interactive = Path.Combine(directory, "interactive.ttty");
        await ConnectionProfile.CreateSsh("Challenge fixture", "127.0.0.1", "tabtty-interactive", port,
            recordRaw: true, recordText: true, recordTerminal: true, receiveEncoding: "cp932").SaveNewAsync(interactive, token);
        var window = new MainWindow(app) { ShowActivated = false, ShowInTaskbar = false };
        window.OpenForm("Settings", _ => { });
        string? originalFingerprint = null, rotatedFingerprint = null;
        window.Show();
        try
        {
            await ConnectWithPassword(false, "NewHostKey", "Cancel");
            await ConnectWithPassword(false, "NewHostKey", "TrustHostKey", retryPassword: true);
            await ConnectWithPassword(false);
            await ConnectWithPassword(true, "ChangedHostKey", "Cancel");
            await ConnectWithPassword(false);
            await ConnectWithPassword(true, "ChangedHostKey", "ReplaceHostKey");
            await ConnectWithPassword(true);
            await ConnectWithPassword(false, "ChangedHostKey", "ReplaceHostKey");
            foreach (bool cancelSecondRound in new[] { true, false })
            {
                var tab = new TerminalTab(interactive);
                window.AddTerminalTab(tab);
                tab.Start();
                try
                {
                    var first = await NextForm("KeyboardInteractive", tab);
                    FindControls<TextBox>(first).Single(t => !t.IsReadOnly).Text = "local-user";
                    if (FindControls<PasswordBox>(first).Count() != 1)
                        throw new InvalidOperationException("The first round lost the concealed optional answer.");
                    Press(first, "SendSshAnswers");
                    var second = await NextForm("KeyboardInteractive", tab);
                    var answer = FindControls<PasswordBox>(second).Single();
                    if (cancelSecondRound)
                    {
                        Press(second, "Cancel");
                        await tab.Completion.WaitAsync(token);
                        if (tab.InputSession is not null) throw new InvalidOperationException("Cancelled challenge opened the shell.");
                    }
                    else
                    {
                        answer.Password = "local-response";
                        Press(second, "SendSshAnswers");
                        await ShellRoundTrip(tab);
                    }
                }
                finally { tab.Disconnect(); await tab.Completion.WaitAsync(token); }
            }
            await CheckPublicKeyThenChallenge();
            await CheckExitDetails("tabtty-status", "37");
            await CheckExitDetails("tabtty-signal", "TERM");
            var raw = Directory.EnumerateFiles(directory, "*.raw.tttylog", SearchOption.AllDirectories)
                .Select(File.ReadAllBytes).Where(bytes => bytes.Length != 0).ToArray();
            if (raw.Length != 9 || raw.Any(bytes => !bytes.AsSpan().SequenceEqual(new byte[] { 0x82, 0xa0, 0x21 })))
                throw new InvalidOperationException("The profiles did not log the nine accepted shell round trips exactly.");
            foreach (var pattern in new[] { "*.log", "*.term.tttylog" })
            foreach (string log in Directory.EnumerateFiles(directory, pattern, SearchOption.AllDirectories))
            {
                string content = await File.ReadAllTextAsync(log, token);
                CheckPublicText(content);
            }
        }
        finally { if (!window.IsClosing) window.Close(); }

        async Task ConnectWithPassword(bool useRotatedKey, string? review = null, string? action = null, bool retryPassword = false)
        {
            using var rotated = useRotatedKey ? new FileStream(rotationFile, FileMode.CreateNew,
                FileAccess.Write, FileShare.ReadWrite | FileShare.Delete, 1, FileOptions.DeleteOnClose) : null;
            var tab = new TerminalTab(path);
            window.AddTerminalTab(tab);
            tab.Start();
            try
            {
                if (review is not null)
                {
                    var trust = await NextForm(review, tab);
                    var fields = FindControls<DialogText>(trust).Select(t => t.Text).ToArray();
                    var fingerprints = fields.Where(t => t.StartsWith("SHA256:", StringComparison.Ordinal)).ToArray();
                    bool changed = review == "ChangedHostKey";
                    if (!fields.Contains($"127.0.0.1:{port}") || fingerprints.Length != (changed ? 2 : 1))
                        throw new InvalidOperationException("The host-key dialog lost the destination or fingerprints.");
                    if (useRotatedKey) rotatedFingerprint ??= fingerprints[^1];
                    else originalFingerprint ??= fingerprints[^1];
                    string? presented = useRotatedKey ? rotatedFingerprint : originalFingerprint;
                    string? previous = useRotatedKey ? originalFingerprint : rotatedFingerprint;
                    if (fingerprints[^1] != presented || changed && (fingerprints[0] != previous || presented == previous))
                        throw new InvalidOperationException("The host-key dialog displayed the wrong current or previous key.");
                    Press(trust, action!);
                    if (action == "Cancel")
                    {
                        await tab.Completion.WaitAsync(token);
                        if (tab.InputSession is not null) throw new InvalidOperationException("Declined host key opened a shell.");
                        return;
                    }
                }
                if (retryPassword) await AnswerPassword("wrong fixture answer", tab);
                await AnswerPassword("local-test-password", tab);
                await ShellRoundTrip(tab);
            }
            finally { tab.Disconnect(); await tab.Completion.WaitAsync(token); }
        }

        async Task CheckPublicKeyThenChallenge()
        {
            // RFC 8032 test vector 1, also used by the loopback peer.
            var der = Convert.FromHexString("302E020100300506032B6570042204209D61B19DEFFD5A60BA844AF492EC2CC44449C5697B326919703BAC031CAE7F60");
            string keyPath = Path.Combine(directory, "fixture.pem");
            string vaultPath = Path.Combine(directory, "fixture.tttykey");
            string profile = Path.Combine(directory, "two-factors.ttty");
            await File.WriteAllTextAsync(keyPath, System.Security.Cryptography.PemEncoding.WriteString("PRIVATE KEY", der), token);
            const string master = "fixture master password";
            using (var vault = await CredentialVault.CreateAsync(vaultPath, master.AsMemory(), token))
                await vault.ImportPrivateKeyAsync("Fixture signer", keyPath, token);
            await app.SaveSettingsAsync(app.SettingsRevision, new(VaultPath: vaultPath));
            await ConnectionProfile.CreateSsh("Two factors", "127.0.0.1", "tabtty-mfa", port, methods: ["publicKey"],
                privateKey: new("Fixture signer", "privateKey"), recordRaw: true, recordText: true, recordTerminal: true,
                receiveEncoding: "cp932").SaveNewAsync(profile, token);
            foreach (bool cancel in new[] { true, false })
            {
                var tab = new TerminalTab(profile);
                window.AddTerminalTab(tab);
                tab.Start();
                try
                {
                    if (cancel)
                    {
                        var unlock = await NextForm("UnlockVault", tab);
                        FindControls<PasswordBox>(unlock).Single().Password = master;
                        Press(unlock, "UnlockVault");
                        while (unlock.IsVisible) await Task.Delay(10, token);
                    }
                    var factor = await NextForm("KeyboardInteractive", tab);
                    if (tab.InputSession is not null) throw new InvalidOperationException("The shell opened before the second factor.");
                    if (cancel) { Press(factor, "Cancel"); await tab.Completion.WaitAsync(token); }
                    else
                    {
                        FindControls<PasswordBox>(factor).Single().Password = "local-second-factor";
                        Press(factor, "SendSshAnswers");
                        await ShellRoundTrip(tab);
                    }
                }
                finally { tab.Disconnect(); await tab.Completion.WaitAsync(token); }
            }
            var fallback = Path.Combine(directory, "refused-key.ttty");
            await ConnectionProfile.CreateSsh("Refused key", "127.0.0.1", "tabtty-denied-signature", port,
                methods: ["publicKey", "password"], privateKey: new("Fixture signer", "privateKey"),
                allowKeyboardInteractive: false, recordRaw: true, recordText: true, recordTerminal: true,
                receiveEncoding: "cp932").SaveNewAsync(fallback, token);
            var last = new TerminalTab(fallback);
            window.AddTerminalTab(last);
            last.Start();
            try
            {
                await AnswerPassword("local-test-password", last);
                await ShellRoundTrip(last);
            }
            finally { last.Disconnect(); await last.Completion.WaitAsync(token); }
        }

        async Task CheckExitDetails(string user, string expected)
        {
            string profile = Path.Combine(directory, user + ".ttty");
            await ConnectionProfile.CreateSsh(user, "127.0.0.1", user, port, methods: ["password"]).SaveNewAsync(profile, token);
            var tab = new TerminalTab(profile);
            window.AddTerminalTab(tab);
            tab.Start();
            try
            {
                await AnswerPassword("local-test-password", tab);
                while (tab.InputSession is null && !tab.Completion.IsCompleted) await Task.Delay(10, token);
                var session = tab.InputSession ?? throw new IOException("Exit fixture failed to open.");
                await session.DeliverInputAsync(new(TerminalInputKind.Text, "finish"), token);
                await tab.Completion.WaitAsync(token);
                tab.ShowConnectionCommands();
                // Popup roots belong to separate presentation sources and
                // are outside the terminal window's logical tree.
                static ContextMenu? FindMenu(DependencyObject root)
                {
                    if (root is ContextMenu { IsOpen: true } menu &&
                        menu.Items.OfType<MenuItem>().Any(item => Equals(item.Header, App.Text("ConnectionDetails"))))
                        return menu;
                    for (int i = 0; i < VisualTreeHelper.GetChildrenCount(root); i++)
                        if (FindMenu(VisualTreeHelper.GetChild(root, i)) is { } child) return child;
                    return null;
                }
                ContextMenu? menu;
                while ((menu = PresentationSource.CurrentSources.OfType<PresentationSource>()
                    .Where(source => source.RootVisual is not null)
                    .Select(source => FindMenu(source.RootVisual)).FirstOrDefault(found => found is not null)) is null)
                    await Task.Delay(10, token);
                var command = menu.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("ConnectionDetails")));
                menu.IsOpen = false;
                var opened = window.Dispatcher.InvokeAsync(() => command.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent)));
                MainWindow.FormWindow? details;
                while ((details = app.Windows.OfType<MainWindow.FormWindow>()
                    .FirstOrDefault(f => f.IsVisible && f.Title == App.Text("ConnectionDetails"))) is null)
                    await Task.Delay(10, token);
                try
                {
                    if (!FindControls<DialogText>(details).Any(field => field.Text == expected))
                        throw new IOException($"Missing SSH exit information for {user}.");
                }
                finally { details.Close(); }
                await opened.Task;
            }
            finally { tab.Disconnect(); await tab.Completion.WaitAsync(token); }
        }

        async Task ShellRoundTrip(TerminalTab tab)
        {
            while (tab.InputSession is null) await Task.Delay(10, token);
            await tab.InputSession.DeliverInputAsync(new(TerminalInputKind.Text, "go"), token);
            await tab.Completion.WaitAsync(token);
            var surface = FindControls<TerminalSurface>(tab).Single();
            while (surface.Snapshot?.Contains("あ!") != true) await Task.Delay(10, token);
            var command = surface.ContextMenu!.Items.OfType<MenuItem>().Single(item => Equals(item.Header, App.Text("SshMessages")));
            var opened = window.Dispatcher.InvokeAsync(() => command.RaiseEvent(new RoutedEventArgs(MenuItem.ClickEvent)));
            MainWindow.FormWindow? messages;
            while ((messages = app.Windows.OfType<MainWindow.FormWindow>()
                .FirstOrDefault(f => f.IsVisible && f.Title == App.Text("SshMessages"))) is null)
                await Task.Delay(10, token);
            try
            {
                string text = FindControls<DialogText>(messages).Single().Text;
                if (!text.Contains("TabTty integration peer banner"))
                    throw new InvalidOperationException("The SSH messages window did not show the fixture's banner.");
                CheckPublicText(text);
            }
            finally { messages.Close(); }
            await opened.Task;
        }

        static void CheckPublicText(string text)
        {
            string[] secrets = ["local-test-password", "wrong fixture answer", "local-response", "local-user",
                "local-second-factor", "fixture master password", "BEGIN PRIVATE KEY"];
            if (secrets.Any(text.Contains)) throw new InvalidOperationException("A fixture credential appeared in a recording or SSH messages.");
        }

        async Task AnswerPassword(string password, TerminalTab tab)
        {
            var form = await NextForm("SshPasswordSource", tab);
            FindControls<PasswordBox>(form).Single().Password = password;
            Press(form, "Authenticate");
        }

        async Task<MainWindow.FormWindow> NextForm(string expected, TerminalTab tab)
        {
            while (true)
            {
                var form = app.Windows.OfType<MainWindow.FormWindow>()
                    .FirstOrDefault(f => f.IsVisible && f.Title != App.Text("ProfileTrustReview"));
                if (form is not null)
                {
                    if (form.Title != App.Text(expected))
                        throw new InvalidOperationException($"Expected {App.Text(expected)}, found {form.Title}.");
                    return form;
                }
                if (tab.Completion.IsCompleted) throw new InvalidOperationException($"SSH ended before {expected}.");
                await Task.Delay(10, token);
            }
        }
        static void Press(Window window, string key) => FindControls<Button>(window)
            .Single(b => Equals(b.Content, App.Text(key))).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
    }
}
