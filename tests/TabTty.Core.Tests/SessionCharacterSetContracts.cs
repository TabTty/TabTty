using System.Text;
using TabTty.Core;

internal static partial class MacroContracts
{
    internal static async Task SessionCharacterSetsAsync()
    {
        foreach (var profile in new[]
        {
            ConnectionProfile.CreateTelnet("Telnet", "localhost", recordRaw: true, recordText: true, recordTerminal: true),
            ConnectionProfile.CreateSerial("Serial", new("COM254"), localEcho: true, recordRaw: true, recordText: true, recordTerminal: true)
        })
        {
            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.ReceiveAsync("\u001b(0");
                await turn.TypeAsync("q");
                await turn.ReceiveAsync("q");
            }, screen: "──", sent: "q", raw: "\u001b(0q", text: "!![[ESC:\"(0\"]]!!─");

            // Physical Escape is not echoed. A macro can send explicit control characters.
            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.WriteAsync();
                await turn.ReceiveAsync("q");
            }, screen: "─", sent: "\u001b(0", raw: "q", text: "─", script: """Write("\x1B(0");""");

            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.ReceiveAsync("\u001b(0");
                await turn.WriteAsync();
                await turn.ReceiveAsync("q");
            }, screen: "q", sent: "\u001b(B", raw: "\u001b(0q", text: "!![[ESC:\"(0\"]]!!q",
                script: """Write("\x1B(B");""");

            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.ReceiveAsync("\u001b(");
                await turn.TypeAsync("X");
                await turn.ReceiveAsync("0q");
            }, screen: "X─", sent: "X", raw: "\u001b(0q", text: "!![[ESC:\"(0\"]]!!─");

            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.ReceiveBytesAsync([0xe3]);
                await turn.TypeAsync("X");
                await turn.ReceiveBytesAsync([0x81, 0x82]);
            }, screen: "Xあ", sent: "X", raw: "あ", text: "あ");

            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.ReceiveAsync("a");
                await turn.TypeAsync("X");
                await turn.ReceiveAsync("\u001b[2b");
            }, screen: "aXaa", sent: "X", raw: "a\u001b[2b", text: "a!![[REP:2]]!!");

            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.ReceiveAsync("\u001b)0");
                await turn.WriteAsync(receiveBeforeConfirmation: "q");
                await turn.ReceiveAsync("q");
            }, screen: "q─", sent: "\u000e", raw: "\u001b)0qq", text: "!![[ESC:\")0\"]]!!q─",
                script: """Write("\x0E");""");

            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.ReceiveWhilePausedAsync("\u001b)0\u000e");
                await turn.TypeAsync("q");
                await turn.ReceiveAsync("q");
            }, screen: "──", sent: "q", raw: "q", text: "─");

            await CheckCharacterSetAsync(profile, async turn =>
            {
                await turn.ReceiveAsync("\u001b(0");
                await turn.RejectPasteAsync();
                await turn.ReceiveAsync("q");
            }, screen: "─", sent: "", raw: "\u001b(0q", text: "!![[ESC:\"(0\"]]!!─");
        }

        var ssh = ConnectionProfile.CreateSsh("SSH", "localhost", "user", recordRaw: true, recordText: true, recordTerminal: true);
        await CheckCharacterSetAsync(ssh, async turn =>
        {
            await turn.ReceiveAsync("\u001b(0");
            await turn.ReceiveAsync("q", TerminalReceiveSource.StandardError);
            await turn.ReceiveAsync("q");
        }, screen: "q─", sent: "", raw: "\u001b(0qq", text: "!![[ESC:\"(0\"]]!!q─");
        Console.WriteLine("PASS confirmed local echo, recording and SSH character sets");
    }

    private const int EchoBudget = 64 * 1024 * 1024;

    private sealed class CharacterSetSession(TerminalSession session, Host host, MacroRun? run, ResourceQuota quota,
        CancellationToken token)
    {
        internal bool Resumed { get; private set; }

        internal Task ReceiveAsync(string data, TerminalReceiveSource source = TerminalReceiveSource.Data) =>
            ReceiveBytesAsync(Encoding.UTF8.GetBytes(data), source);

        internal async Task ReceiveBytesAsync(byte[] data, TerminalReceiveSource source = TerminalReceiveSource.Data)
        {
            host.Wire.Source = source;
            host.Wire.Incoming = data;
            Check(await session.ProcessOutputAsync(token), "Reception ended before the character set test completed.");
        }

        internal async Task ReceiveWhilePausedAsync(string data)
        {
            await session.PauseRecordingAsync(token);
            await ReceiveAsync(data);
            await session.ResumeRecordingAsync(token);
            Resumed = true;
        }

        internal Task TypeAsync(string text) => session.DeliverInputAsync(new(TerminalInputKind.Text, text), token);

        internal async Task WriteAsync(string? receiveBeforeConfirmation = null)
        {
            if (receiveBeforeConfirmation is not null)
                host.Wire.OnWrite = () => new ValueTask(ReceiveAsync(receiveBeforeConfirmation));
            host.FinishConnect.SetResult();
            await run!.Completion.WaitAsync(token);
            Check(run.Status.State == MacroRunState.Completed, "Echo command failed: " + run.Status);
        }

        internal async Task RejectPasteAsync()
        {
            using var paste = TerminalPaste.Create("X");
            using var prepared = await session.PreparePasteAsync(paste, 0, 0, token, token, null, Task.FromResult(true));
            using (quota.Reserve(EchoBudget - quota.Used))
            {
                try
                {
                    await prepared.SendAsync(token);
                    throw new InvalidOperationException("The paste used unavailable echo capacity.");
                }
                catch (ResourceLimitException) { }
            }
        }
    }

    private static async Task CheckCharacterSetAsync(ConnectionProfile profile, Func<CharacterSetSession, Task> exercise,
        string screen, string sent, string raw, string text, string? script = null)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        using var folder = new TemporaryDirectory();
        string path = Path.Combine(folder.Path, "echo.ttty");
        var quota = new ResourceQuota(EchoBudget, collectOnPressure: false);
        TerminalSession Open(Wire wire, MacroRun? owner) =>
            new(wire, profile, SessionRecording.Open(path, profile), 100, macro: owner, terminalState: quota);
        var host = new Host { WaitAtConnect = true, CreateSession = Open };
        // Standalone Write sends exactly the designation. Embedded WriteLine would append Enter.
        using var program = script is null ? null : Parse("Connect(\"echo.ttty\");\n" + script);
        using var run = program is null ? null : new MacroRun(program, [], host);
        if (run is not null)
        {
            run.Start();
            await host.ConnectionEntered.Task.WaitAsync(deadline.Token);
        }
        var session = host.Session ?? Open(host.Wire, null);
        try
        {
            var turn = new CharacterSetSession(session, host, run, quota, deadline.Token);
            await exercise(turn);
            if (!host.Wire.Bytes.SequenceEqual(Encoding.UTF8.GetBytes(sent)))
                throw new InvalidOperationException($"{profile.DisplayName} changed the submitted bytes for '{screen}'.");
            string actual = string.Concat(await session.GetOutputAsync(deadline.Token));
            if (actual != screen)
                throw new InvalidOperationException($"{profile.DisplayName} expected screen '{screen}', got '{actual}'.");
            await session.PauseRecordingAsync(deadline.Token);
            string logs = Path.Combine(folder.Path, "Logs");
            string stem = turn.Resumed ? "*_0001" : "*";
            CheckFile(stem + ".raw.tttylog", Encoding.UTF8.GetBytes(raw));
            CheckFile(stem + ".log", [0xff, 0xfe, .. Encoding.Unicode.GetBytes(text)]);
            CheckFile(stem + ".term.tttylog", [0xff, 0xfe, .. Encoding.Unicode.GetBytes(screen)]);

            void CheckFile(string pattern, byte[] expected)
            {
                var file = Directory.GetFiles(logs, pattern).Single();
                if (!File.ReadAllBytes(file).AsSpan().SequenceEqual(expected))
                    throw new InvalidOperationException($"{profile.DisplayName} wrote unexpected bytes to {pattern} for '{screen}'.");
            }
        }
        finally
        {
            await session.DisposeAsync();
            await session.ReleaseRetainedOutputAsync();
        }
    }
}
