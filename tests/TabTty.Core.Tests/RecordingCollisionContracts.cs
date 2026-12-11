using System.Net;
using System.Net.Sockets;
using System.Runtime.Versioning;
using System.Text.Json.Nodes;
using TabTty.Core;

internal static class RecordingCollisionContracts
{
    private static readonly string[] Suffixes = [".log", ".raw.tttylog", ".term.tttylog"];

    internal static async Task RunAsync()
    {
        await TerminalPreambleAsync();
        await TerminalStopPayloadAsync();
        await ReflowRetirementAsync();
        await ProfileThresholdAsync();
        await PendingFirstWriteAsync();
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        await FormatSelectionsAsync(folder.Path, deadline.Token);
        await FilePoliciesAsync(folder.Path, deadline.Token);
        await ConnectAndResumeAsync(folder.Path, deadline.Token);
        if (OperatingSystem.IsWindows())
        {
            await LockedTerminalPreambleAsync(folder.Path, deadline.Token);
            await LockedWriteFailuresAsync(folder.Path, deadline.Token);
            await PerFormatPayloadFailuresAsync(folder.Path, deadline.Token);
        }
        Console.WriteLine("PASS RecordingCollisionPoliciesAndPartLifecycle");
    }

    internal static async Task TerminalPreambleAsync()
    {
        using var folder = new TemporaryDirectory();
        string path = Path.Combine(folder.Path, "profile.ttty");
        string file = Path.Combine(folder.Path, "empty.term.tttylog");
        var profile = Profile("empty", LogCollisionPolicy.Append);
        foreach (byte[]? existing in new byte[]?[] { null, [], [0x41, 0x00] })
        {
            if (existing is not null) await File.WriteAllBytesAsync(file, existing);
            var part = SessionRecording.Open(path, profile);
            try
            {
                using var reader = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
                using var content = new MemoryStream();
                await reader.CopyToAsync(content);
                Bytes(content.ToArray(), existing is { Length: > 0 } ? existing : [0xff, 0xfe]);
            }
            finally { await part.FinishAsync(); }
        }
    }

    internal static async Task TerminalStopPayloadAsync()
    {
        using var folder = new TemporaryDirectory();
        var profile = Profile("stop", LogCollisionPolicy.Append);
        var part = SessionRecording.Open(Path.Combine(folder.Path, "profile.ttty"), profile);
        var wire = new RecordingFailureWire { Next = "色"u8.ToArray() };
        await using var session = new TerminalSession(wire, profile, part, 100);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        await session.ReadOutputAsync(deadline.Token);
        await session.PauseRecordingAsync(deadline.Token);
        Bytes(await File.ReadAllBytesAsync(Path.Combine(folder.Path, "stop.term.tttylog")), [0xff, 0xfe, 0x72, 0x82]);
    }

    internal static async Task ProfileThresholdAsync()
    {
        using var folder = new TemporaryDirectory();
        var original = Profile("threshold", LogCollisionPolicy.Append);
        var json = JsonNode.Parse(original.ToEditorJson())!;
        if (original.TerminalUnwrittenCellThreshold != 10_240)
            throw new InvalidOperationException("The omitted threshold did not use the profile default.");
        foreach (string invalid in new[] { "-1", "1.5", "\"0\"", "null" })
        {
            json["logging"]!["terminalUnwrittenCellThreshold"] = JsonNode.Parse(invalid);
            try
            {
                _ = original.Edit(json.ToJsonString());
                throw new InvalidOperationException($"The profile accepted the invalid threshold {invalid}.");
            }
            catch (InvalidDataException) { }
        }
        json["logging"]!["terminalUnwrittenCellThreshold"] = 3;
        var profile = original.Edit(json.ToJsonString());
        string path = Path.Combine(folder.Path, "profile.ttty");
        await profile.SaveNewAsync(path);
        profile = await ConnectionProfile.LoadAsync(path);
        var part = SessionRecording.Open(path, profile);
        var wire = new RecordingFailureWire { Next = "ABCD\rX"u8.ToArray() };
        await using var session = new TerminalSession(wire, profile, part, 100);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        json["logging"]!["terminalUnwrittenCellThreshold"] = 0;
        await File.WriteAllTextAsync(path, json.ToJsonString(), deadline.Token);
        await session.ReadOutputAsync(deadline.Token);
        await session.PauseRecordingAsync(deadline.Token);
        Bytes(await File.ReadAllBytesAsync(Path.Combine(folder.Path, "threshold.term.tttylog")),
            [0xff, 0xfe, 65, 0, 66, 0, 67, 0, 68, 0, 88, 0]);
        var nextProfile = await ConnectionProfile.LoadAsync(path, deadline.Token);
        var nextPart = SessionRecording.Open(path, nextProfile);
        var nextWire = new RecordingFailureWire { Next = "ABCD\rX"u8.ToArray() };
        await using var next = new TerminalSession(nextWire, nextProfile, nextPart, 100);
        await next.ReadOutputAsync(deadline.Token);
        await next.PauseRecordingAsync(deadline.Token);
        Bytes(await File.ReadAllBytesAsync(Path.Combine(folder.Path, "threshold.term.tttylog")),
            [0xff, 0xfe, 65, 0, 66, 0, 67, 0, 68, 0, 88, 0, 88, 0, 66, 0, 67, 0, 68, 0]);
    }

    private static async Task ReflowRetirementAsync()
    {
        using var folder = new TemporaryDirectory();
        var profile = Profile("resize", LogCollisionPolicy.Append);
        var part = SessionRecording.Open(Path.Combine(folder.Path, "profile.ttty"), profile);
        var wire = new RecordingFailureWire { Next = "ABCDEFGH\u001b[2;1HH\u001b[100;1HQ"u8.ToArray() };
        await using var session = new TerminalSession(wire, profile, part, 100);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        await session.ResizeAsync(8, 100, deadline.Token);
        await session.ReadOutputAsync(deadline.Token);
        await session.ResizeAsync(4, 2, deadline.Token);
        await session.PauseRecordingAsync(deadline.Token);
        Bytes(await File.ReadAllBytesAsync(Path.Combine(folder.Path, "resize.term.tttylog")),
            [0xff, 0xfe, .. System.Text.Encoding.Unicode.GetBytes("ABCDEFGH\r\nH\r\nQ")]);
    }

    private static ConnectionProfile Profile(string stem, LogCollisionPolicy collision, int port = 23)
    {
        var initial = ConnectionProfile.CreateTelnet("Console", "127.0.0.1", port,
            recordText: true, recordRaw: true, recordTerminal: true);
        var json = JsonNode.Parse(initial.ToEditorJson())!;
        json["logging"]!["directory"] = ".";
        json["logging"]!["filenameTemplate"] = stem;
        json["logging"]!["collision"] = LogCollisionPolicies.Format(collision);
        return initial.Edit(json.ToJsonString());
    }

    internal static async Task PendingFirstWriteAsync()
    {
        foreach (bool fails in new[] { true, false })
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
            var pendingText = new ControlledWrite();
            var raw = new ControlledWrite();
            raw.Result.SetResult();
            var part = new SessionRecording([RecordingFormat.Raw, RecordingFormat.Text], TimeProvider.System,
                format => format == RecordingFormat.Raw ? raw : pendingText);
            var profile = ConnectionProfile.CreateTelnet("Pending", "localhost", 23, recordRaw: true, recordText: true);
            var wire = new RecordingFailureWire { Next = "A"u8.ToArray() };
            await using var session = new TerminalSession(wire, profile, part, 100);
            try
            {
                await session.ReadOutputAsync(deadline.Token);
                part.FlushReceived();
                await pendingText.Started.Task.WaitAsync(deadline.Token);
                part.Enqueue(RecordingFormat.Raw, new byte[8 * 1024 * 1024]);
                await part.Incomplete.WaitAsync(deadline.Token);
                if (!session.AcceptsInput) throw new InvalidOperationException("Queue admission ended the connection.");
                if (fails) pendingText.Result.SetException(new IOException("First Text payload failed."));
                else pendingText.Result.SetResult();
                await part.ActualRelease.WaitAsync(deadline.Token);
                if (fails)
                    while (session.AcceptsInput) await Task.Delay(5, deadline.Token);
                if (session.AcceptsInput == fails || session.RecordingStatus.Disposition != RecordingDisposition.Incomplete)
                    throw new InvalidOperationException("The pending first payload settled the wrong session outcome.");
                if (session.RecordingStartFailure != (fails ? "First Text payload failed." : null))
                    throw new InvalidOperationException("The connection lost the result of the issued first Text write.");
            }
            finally { pendingText.Result.TrySetResult(); }
        }
    }

    private sealed class ControlledWrite : IRecordingFile
    {
        internal TaskCompletionSource Started { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Result { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token) =>
            write.Submit(async () =>
            {
                Started.TrySetResult();
                await Result.Task.WaitAsync(token);
            });
        public ValueTask FlushAsync(CancellationToken token) => ValueTask.CompletedTask;
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
    }

    private static async Task FilePoliciesAsync(string directory, CancellationToken token)
    {
        string path = Path.Combine(directory, "profile.ttty");
        byte[] payload = "\u001b[31mdef\u001b[0m"u8.ToArray();
        byte[][] expected = ["!![[SGR:31]]!!def!![[SGR:0]]!!"u8.ToArray(), payload, [0xff, 0xfe, 100, 0, 101, 0, 102, 0]];
        byte[][] prefixes = ["abc"u8.ToArray(), [255, 0, 128], [27, 93, 255]];
        foreach (var policy in Enum.GetValues<LogCollisionPolicy>())
        {
            string stem = policy.ToString();
            await Capture(stem, policy);
            for (int i = 0; i < Suffixes.Length; i++)
                Bytes(File.ReadAllBytes(Path.Combine(directory, stem + Suffixes[i])), expected[i]);

            // Run both an all-existing group and a mix with a missing Terminal file.
            foreach (bool mixed in new[] { false, true })
            {
                for (int i = 0; i < Suffixes.Length; i++)
                {
                    string file = Path.Combine(directory, stem + Suffixes[i]);
                    if (mixed && i == 2) File.Delete(file);
                    else File.WriteAllBytes(file, prefixes[i]);
                }
                if (policy == LogCollisionPolicy.Error)
                {
                    await RefusesOpen(stem, policy);
                    Bytes(File.ReadAllBytes(Path.Combine(directory, stem + Suffixes[0])), prefixes[0]);
                    Bytes(File.ReadAllBytes(Path.Combine(directory, stem + Suffixes[1])), prefixes[1]);
                    continue;
                }
                await Capture(stem, policy);
                for (int i = 0; i < Suffixes.Length; i++)
                {
                    byte[] prefix = policy == LogCollisionPolicy.Append && (!mixed || i != 2) ? prefixes[i] : [];
                    int skipBom = i == 2 && prefix.Length > 0 ? 2 : 0;
                    Bytes(File.ReadAllBytes(Path.Combine(directory, stem + Suffixes[i])), [.. prefix, .. expected[i][skipBom..]]);
                }
            }
            if (OperatingSystem.IsWindows())
            {
                string locked = "lock-" + stem;
                string first = Path.Combine(directory, locked + Suffixes[1]);
                if (policy != LogCollisionPolicy.Error) File.WriteAllBytes(first, prefixes[1]);
                using (File.Open(Path.Combine(directory, locked + Suffixes[2]), FileMode.CreateNew, FileAccess.Write, FileShare.Read))
                    await RefusesOpen(locked, policy);
                if (policy != LogCollisionPolicy.Error) Bytes(File.ReadAllBytes(first), prefixes[1]);
                using var reopened = File.Open(first, FileMode.OpenOrCreate, FileAccess.Write, FileShare.None);
            }
        }

        string serial = "append_<serial:0,4>";
        var serialPart = SessionRecording.Open(path, Profile(serial, LogCollisionPolicy.Append));
        await serialPart.FinishAsync();
        await serialPart.OpenPart(2).FinishAsync();
        foreach (string suffix in Suffixes)
            if (!File.Exists(Path.Combine(directory, "append_0000" + suffix)) ||
                !File.Exists(Path.Combine(directory, "append_0001" + suffix)))
                throw new InvalidOperationException("Append reused a serial part.");

        async Task Capture(string stem, LogCollisionPolicy policy)
        {
            var profile = Profile(stem, policy);
            var wire = new RecordingFailureWire { Next = payload };
            var part = SessionRecording.Open(path, profile);
            await using var session = new TerminalSession(wire, profile, part, 100);
            await session.ReadOutputAsync(token);
            await session.PauseRecordingAsync(token);
            if (part.Failure is { } failure) throw new InvalidOperationException(failure);
        }

        async Task RefusesOpen(string stem, LogCollisionPolicy policy)
        {
            try { await SessionRecording.Open(path, Profile(stem, policy)).FinishAsync(); }
            catch (IOException) { return; }
            throw new InvalidOperationException("Recording opened an unavailable group: " + stem);
        }
    }

    private static async Task FormatSelectionsAsync(string directory, CancellationToken token)
    {
        for (int selection = 0; selection < 8; selection++)
        {
            string stem = "selected-" + selection;
            var original = ConnectionProfile.CreateSerial("Recording", new("COM1"), localEcho: true);
            var json = JsonNode.Parse(original.ToEditorJson())!;
            var logging = json["logging"]!;
            logging["directory"] = ".";
            logging["filenameTemplate"] = stem;
            logging["text"] = (selection & 1) != 0;
            logging["raw"] = (selection & 2) != 0;
            logging["terminal"] = (selection & 4) != 0;
            var profile = original.Edit(json.ToJsonString());
            var part = selection == 0 ? null : SessionRecording.Open(Path.Combine(directory, "profile.ttty"), profile);
            var wire = new RecordingFailureWire { Next = "R\u001b[31m"u8.ToArray() };
            await using var session = new TerminalSession(wire, profile, part, 100);
            await session.ReadOutputAsync(token);
            await session.DeliverInputAsync(new TerminalInput(TerminalInputKind.Text, "L"), token);
            if (part is not null) await session.PauseRecordingAsync(token);
            byte[][] expected = ["R!![[SGR:31]]!!"u8.ToArray(), "R\u001b[31m"u8.ToArray(), [255, 254, 82, 0, 76, 0]];
            for (int i = 0; i < expected.Length; i++)
            {
                string file = Path.Combine(directory, stem + Suffixes[i]);
                if ((selection & (1 << i)) != 0) Bytes(await File.ReadAllBytesAsync(file, token), expected[i]);
                else if (File.Exists(file)) throw new InvalidOperationException("Unselected recording file: " + file);
            }
        }
    }

    private static async Task ConnectAndResumeAsync(string directory, CancellationToken token)
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        string path = Path.Combine(directory, "daily.ttty");
        var append = Profile("daily", LogCollisionPolicy.Append, port);
        await append.SaveNewAsync(path, token);
        await using (var session = await TerminalSession.ConnectAsync(path, token))
        using (var server = await listener.AcceptTcpClientAsync(token))
        {
            await Receive("one\r\n"u8.ToArray());
            await session.PauseRecordingAsync(token);
            await Receive("paused\r\n"u8.ToArray());
            await File.WriteAllTextAsync(path, Profile("daily", LogCollisionPolicy.Error, port).ToEditorJson(), token);
            await session.ResumeRecordingAsync(token);
            await Receive("two\r\n"u8.ToArray());

            async Task Receive(byte[] payload)
            {
                await server.GetStream().WriteAsync(payload, token);
                await session.ReadOutputAsync(token);
            }
        }
        string output = Path.Combine(directory, "daily.raw.tttylog");
        Bytes(File.ReadAllBytes(output), "one\r\ntwo\r\n"u8.ToArray());
        try
        {
            await using var unexpected = await TerminalSession.ConnectAsync(path, token);
            throw new InvalidOperationException("Reconnection ignored the saved Error policy.");
        }
        catch (RecordingStartException) { }
        if (listener.Pending()) throw new InvalidOperationException("Transport started before recording preparation succeeded.");
        await File.WriteAllTextAsync(path, append.ToEditorJson(), token);
        await using (var session = await TerminalSession.ConnectAsync(path, token))
        using (var server = await listener.AcceptTcpClientAsync(token))
        {
            await server.GetStream().WriteAsync("next"u8.ToArray(), token);
            await session.ReadOutputAsync(token);
        }
        Bytes(File.ReadAllBytes(output), "one\r\ntwo\r\nnext"u8.ToArray());
    }

    [SupportedOSPlatform("windows")]
    private static async Task LockedTerminalPreambleAsync(string directory, CancellationToken token)
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        var profile = Profile("locked-bom", LogCollisionPolicy.Append, port);
        string path = Path.Combine(directory, "locked-bom.ttty");
        await profile.SaveNewAsync(path, token);
        string terminal = Path.Combine(directory, "locked-bom.term.tttylog");
        await File.WriteAllBytesAsync(terminal, [], token);
        using var reader = new FileStream(terminal, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        reader.Lock(0, 2);
        try
        {
            await using var session = await TerminalSession.ConnectAsync(path, token);
            throw new InvalidOperationException("An unwritable Terminal BOM allowed the connection to start.");
        }
        catch (RecordingStartException) { }
        if (reader.Length != 0 || listener.Pending())
            throw new InvalidOperationException("Failed BOM preparation wrote payload or opened the transport.");
    }

    [SupportedOSPlatform("windows")]
    private static async Task PerFormatPayloadFailuresAsync(string directory, CancellationToken token)
    {
        foreach (var (format, suffix) in new[] {
            (RecordingFormat.Raw, ".raw.tttylog"), (RecordingFormat.Text, ".log"), (RecordingFormat.Terminal, ".term.tttylog") })
        foreach (bool first in new[] { true, false })
        {
            string stem = $"fault-{format}-{first}";
            var profile = Profile(stem, LogCollisionPolicy.Error);
            var part = SessionRecording.Open(Path.Combine(directory, "profile.ttty"), profile);
            await using var session = new TerminalSession(new RecordingFailureWire(), profile, part, 100);
            string file = Path.Combine(directory, stem + suffix);
            using var reader = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            long start = format == RecordingFormat.Terminal ? 2 : 0;
            byte[] body = format == RecordingFormat.Terminal ? [65, 0] : [65];
            reader.Lock(start + (first ? 0 : body.Length), body.Length);
            if (!first)
            {
                part.Enqueue(format, body);
                part.FlushReceived();
                while (reader.Length != start + body.Length) await Task.Delay(5, token);
            }
            part.Enqueue(format, body);
            part.FlushReceived();
            await part.ActualRelease.WaitAsync(token);
            if (first)
                while (session.AcceptsInput) await Task.Delay(5, token);
            if (session.AcceptsInput == first || session.RecordingStatus.Disposition != RecordingDisposition.Incomplete)
                throw new InvalidOperationException($"Incorrect session outcome after {format} write failure.");
            if (reader.Length != start + (first ? 0 : body.Length))
                throw new InvalidOperationException($"Unexpected {format} bytes after write failure.");
        }
    }

    [SupportedOSPlatform("windows")]
    private static async Task LockedWriteFailuresAsync(string directory, CancellationToken token)
    {
        string path = Path.Combine(directory, "fault.ttty");
        foreach (bool first in new[] { true, false })
        {
            string stem = first ? "first" : "subsequent";
            string text = Path.Combine(directory, stem + ".log");
            File.WriteAllBytes(text, "abc"u8.ToArray());
            var profile = Profile(stem, LogCollisionPolicy.Append);
            var wire = new RecordingFailureWire();
            var part = SessionRecording.Open(path, profile);
            await using var session = new TerminalSession(wire, profile, part, 100);
            // A reader permits writer acquisition but its range lock fails an actual Windows disk write.
            using (var reader = new FileStream(text, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
            {
                reader.Lock(first ? 3 : 4, 1);
                part.Enqueue(RecordingFormat.Raw, [65]);
                if (!first)
                {
                    part.Enqueue(RecordingFormat.Text, [66]);
                    part.FlushReceived();
                    while (reader.Length != 4) await Task.Delay(5, token);
                }
                part.Enqueue(RecordingFormat.Text, [67]);
                part.FlushReceived();
                await part.Incomplete.WaitAsync(token);
                await part.ActualRelease.WaitAsync(token);
            }
            if (first)
            {
                while (session.AcceptsInput || session.RecordingStartFailure is null) await Task.Delay(5, token);
                Bytes(File.ReadAllBytes(text), "abc"u8.ToArray());
            }
            else
            {
                if (!session.AcceptsInput || session.RecordingStartFailure is not null)
                    throw new InvalidOperationException("A subsequent append failure disconnected the session.");
                wire.Next = "gap\r\n"u8.ToArray();
                await session.ReadOutputAsync(token);
                await session.RetryRecordingAsync(token);
                wire.Next = "new\r\n"u8.ToArray();
                await session.ReadOutputAsync(token);
                await session.PauseRecordingAsync(token);
                Bytes(File.ReadAllBytes(text), "abcBnew\r\n"u8.ToArray());
            }
            Bytes(File.ReadAllBytes(Path.Combine(directory, stem + ".raw.tttylog")),
                first ? [65] : "Anew\r\n"u8.ToArray());
        }
    }

    private static void Bytes(byte[] actual, byte[] expected)
    {
        if (!actual.AsSpan().SequenceEqual(expected))
            throw new InvalidOperationException($"Expected {Convert.ToHexString(expected)}, got {Convert.ToHexString(actual)}.");
    }
}
