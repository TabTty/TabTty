using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Controls;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task ProfileLogCollisionAsync(App app, string directory)
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        var profile = ConnectionProfile.CreateTelnet("Collision test", "127.0.0.1", port, recordRaw: true);
        var json = JsonNode.Parse(profile.ToEditorJson())!.AsObject();
        var logging = json["logging"]!.AsObject();
        logging.Remove("collision");
        logging["allowOverwrite"] = true;
        if (profile.Edit(json.ToJsonString()).LogCollision != LogCollisionPolicy.Error)
            throw new InvalidOperationException("The former Boolean granted an overwrite.");
        foreach (JsonNode? invalid in new JsonNode?[] { null, true, 1, "Overwrite", " append", "", "unknown" })
        {
            logging["collision"] = invalid;
            try
            {
                profile.Edit(json.ToJsonString());
                throw new InvalidOperationException("An invalid recording collision policy was accepted.");
            }
            catch (InvalidDataException) { }
        }

        string originalLanguage = app.LanguageChoice;
        try
        {
            foreach (string language in new[] { "en", "ja" })
            {
                await SetLanguage(language);
                await CheckLogEncodingEditorAsync(app, directory, language, profile);
                await CheckInvalidLogEncodingAsync(app, directory, language, profile);
                var form = new FormView();
                var editor = new ProfileEditor(form, profile, app);
                var selector = (ComboBox)form.FindName("LogCollision");
                var container = (Panel)LogicalTreeHelper.GetParent(selector);
                var label = container.Children.OfType<Label>().Single(item => item.Target == selector);
                string heading = language == "en" ? "If a log file already exists" : "同名のログがある場合";
                string[] labels = language == "en" ? ["Error", "Overwrite", "Append"] : ["エラー", "上書き", "追記"];
                var displayed = selector.Items.Cast<object>().Select(item =>
                    item.GetType().GetProperty(selector.DisplayMemberPath)?.GetValue(item) as string);
                if (((TextBlock)label.Content).Text != heading ||
                    !displayed.SequenceEqual(labels))
                    throw new InvalidOperationException("The recording policy choices are incorrectly localized.");

                foreach (string value in new[] { "error", "overwrite", "append" })
                {
                    string stem = language + "-" + value;
                    string path = Path.Combine(directory, stem + ".ttty");
                    string rawLog = Path.Combine(directory, stem + ".raw.tttylog");
                    ((TextBox)form.FindName("LogDirectory")).Text = directory;
                    ((TextBox)form.FindName("LogFilenameTemplate")).Text = stem;
                    selector.SelectedValue = value;
                    await editor.GetDraft().SaveNewAsync(path);
                    var saved = await ConnectionProfile.LoadAsync(path);
                    if (JsonNode.Parse(await File.ReadAllTextAsync(path))!["logging"]!["collision"]!.GetValue<string>() != value)
                        throw new InvalidOperationException("Unexpected saved collision policy.");
                    var reopened = new FormView();
                    _ = new ProfileEditor(reopened, saved, app);
                    if ((string)((ComboBox)reopened.FindName("LogCollision")).SelectedValue != value)
                        throw new InvalidOperationException("The reopened editor lost the recording policy.");

                    if (value != "error") await File.WriteAllBytesAsync(rawLog, [0xff]);
                    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
                    await using (var session = await TerminalSession.ConnectAsync(path, deadline.Token))
                    using (var peer = await listener.AcceptTcpClientAsync(deadline.Token))
                        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, new byte[] { 0x41 }, deadline.Token);
                    byte[] expected = value == "append" ? [0xff, 0x41] : [0x41];
                    if (!(await File.ReadAllBytesAsync(rawLog)).SequenceEqual(expected))
                        throw new InvalidOperationException("The saved profile policy did not reach the recording.");
                }
            }
        }
        finally { await SetLanguage(originalLanguage); }
        Console.WriteLine("PASS ProfileLogCollisionSaveReopenConnectEnglishAndJapanese");

        Task SetLanguage(string language) => app.SaveSettingsAsync(app.SettingsRevision, new(Language: language));
    }

    private static async Task CheckLogEncodingEditorAsync(App app, string directory, string language, ConnectionProfile profile)
    {
        var form = new FormView();
        var editor = new ProfileEditor(form, profile, app);
        if (form.FindName("LogEncoding") is not ComboBox encoding)
            throw new InvalidOperationException("The profile editor has no log file encoding selector.");
        var container = (Panel)LogicalTreeHelper.GetParent(encoding);
        var label = container.Children.OfType<Label>().Single(item => item.Target == encoding);
        string heading = language == "en" ? "Log file encoding" : "ログの文字コード";
        string[] labels = language == "en" ? ["UTF-16 LE (with BOM)", "UTF-8 (without BOM)"] : ["UTF-16 LE（BOM あり）", "UTF-8（BOM なし）"];
        var displayed = encoding.Items.Cast<object>().Select(item =>
            item.GetType().GetProperty(encoding.DisplayMemberPath)?.GetValue(item) as string);
        if (((TextBlock)label.Content).Text != heading || !displayed.SequenceEqual(labels) ||
            (string)encoding.SelectedValue != "utf-16le" || encoding.IsEnabled)
            throw new InvalidOperationException("Unexpected localized log file encodings or Raw-only default.");
        ((TextBox)form.FindName("LogDirectory")).Text = directory;
        if (JsonNode.Parse(editor.GetDraft().ToEditorJson())!["logging"]!.AsObject().ContainsKey("encoding"))
            throw new InvalidOperationException("Editing the log directory materialized an omitted encoding.");

        var text = (CheckBox)form.FindName("RecordText");
        text.IsChecked = true;
        if (!encoding.IsEnabled) throw new InvalidOperationException("Text did not enable the log file encoding.");
        encoding.SelectedValue = "utf-8";
        text.IsChecked = false;
        ((CheckBox)form.FindName("RecordRaw")).IsChecked = false;
        if (encoding.IsEnabled || (string)encoding.SelectedValue != "utf-8")
            throw new InvalidOperationException("Disabling recording lost the log file encoding.");
        string path = Path.Combine(directory, language + "-encoding.ttty");
        await editor.GetDraft().SaveNewAsync(path);
        var reopened = new FormView();
        var restored = new ProfileEditor(reopened, await ConnectionProfile.LoadAsync(path), app);
        var selected = (ComboBox)reopened.FindName("LogEncoding");
        if (selected.IsEnabled || (string)selected.SelectedValue != "utf-8")
            throw new InvalidOperationException("The reopened editor did not preserve the disabled log file encoding.");
        ((CheckBox)reopened.FindName("RecordTerminal")).IsChecked = true;
        if (!selected.IsEnabled || restored.GetDraft().LogEncoding != LogFileEncoding.Utf8)
            throw new InvalidOperationException("Terminal did not reuse the saved UTF-8 selection.");
        selected.SelectedValue = "utf-16le";
        if (restored.GetDraft().LogEncoding != LogFileEncoding.Utf16LE)
            throw new InvalidOperationException("The editor could not switch back to UTF-16 LE.");
        Console.WriteLine($"PASS ProfileLogEncodingSaveReopen ({language})");
    }

    private static async Task CheckInvalidLogEncodingAsync(App app, string directory, string language, ConnectionProfile profile)
    {
        string path = Path.Combine(directory, language + "-invalid-encoding.ttty");
        var json = JsonNode.Parse(profile.ToEditorJson())!;
        json["logging"]!["raw"] = false;
        json["logging"]!["encoding"] = "UTF-8";
        await File.WriteAllTextAsync(path, json.ToJsonString());
        string expected = language == "ja" ? "logging.encoding が不正です。" : "logging.encoding is invalid.";
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var edit = app.Profiles.EditFromExplorerAsync(path);
        Window? error;
        while ((error = app.Windows.OfType<Window>().FirstOrDefault(window =>
            window.IsVisible && window.Title == App.Text("EditProfile"))) is null)
            await Task.Delay(10, deadline.Token);
        bool localized = FindControls<TextBlock>(error).Any(block => block.Text == expected);
        error.Close();
        await edit.WaitAsync(deadline.Token);
        if (!localized)
            throw new InvalidOperationException($"Explorer edit omitted the {language} diagnostic: {expected}");

        var tab = new TerminalTab(path);
        try
        {
            tab.Start();
            await tab.Completion.WaitAsync(deadline.Token);
            if (!tab.ConnectionStatus.Contains(expected, StringComparison.Ordinal))
                throw new InvalidOperationException($"Unexpected {language} connection diagnostic: {tab.ConnectionStatus}");
        }
        finally { await tab.ReleaseRemovedOutputAsync(); }
        Console.WriteLine($"PASS InvalidProfileLogEncodingEditAndConnect ({language})");
    }
}
