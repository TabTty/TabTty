using System.Net;
using System.Net.Sockets;
using System.Runtime.Versioning;
using System.Text;
using System.Text.Json.Nodes;
using TabTty.Core;

internal static partial class RecordingCollisionContracts
{
    private static readonly string[] Suffixes = [".log", ".raw.tttylog", ".term.tttylog"];
    private readonly record struct Formats(bool Text, bool Raw, bool Terminal);

    private static IEnumerable<Formats> Selections()
    {
        bool[] choices = [false, true];
        foreach (bool text in choices)
        foreach (bool raw in choices)
        foreach (bool terminal in choices)
            yield return new(text, raw, terminal);
    }

    internal static async Task RunAsync()
    {
        await RecordingMatrixAsync();
        await SplitUtf8AcrossRecordingPartsAsync();
        await LogEncodingAsync();
        await CancelledUtf8WriteAsync();
        await FullUtf8QueueAsync();
        await AppendBoundariesAsync();
        await SharedEncodingAsync();
        await PartialAppendRetryAsync();
        await CanceledPreparationReleasesFilesAsync();
        await TextExamplesFlushAsync();
        await TerminalExamplesFlushAsync();
        foreach (var selection in Selections())
            if (selection != default) await WriterFlushesKeepSplitColorAsync(selection);
        await TerminalPreambleAsync();
        await TerminalStopPayloadAsync();
        await ReflowRetirementAsync();
        await ProfileThresholdAsync();
        await PendingFirstWriteAsync();
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        await FormatSelectionsAsync(folder.Path, deadline.Token);
        await FilePoliciesAsync(folder.Path, deadline.Token);
        await ConnectAndResumeAsync(folder.Path, changeEncoding: false, deadline.Token);
        await ConnectAndResumeAsync(folder.Path, changeEncoding: true, deadline.Token);
        if (OperatingSystem.IsWindows())
        {
            await AppendAccessRequirementsAsync(folder.Path, deadline.Token);
            await AppendReadDeniedAsync(folder.Path, deadline.Token);
            await LockedPreambleAsync(folder.Path, ".log", deadline.Token);
            await LockedPreambleAsync(folder.Path, ".term.tttylog", deadline.Token);
            await LockedWriteFailuresAsync(folder.Path, deadline.Token);
            await PerFormatPayloadFailuresAsync(folder.Path, deadline.Token);
        }
        Console.WriteLine("PASS RecordingCollisionPoliciesAndPartLifecycle");
    }

    private static async Task LogEncodingAsync()
    {
        using var folder = new TemporaryDirectory();
        var original = ConnectionProfile.CreateTelnet("Encoding", "localhost", 23);
        var json = JsonNode.Parse(original.ToEditorJson())!;
        var logging = json["logging"]!.AsObject();
        JsonNode?[] invalidEncodings =
        [
            null, true, 1, new JsonObject(), new JsonArray(),
            "UTF-8", "utf-16", "shift_jis", " utf-8", "", " "
        ];
        foreach (var invalid in invalidEncodings)
        {
            logging["encoding"] = invalid;
            try { _ = original.Edit(json.ToJsonString()); }
            catch (InvalidDataException) { continue; }
            throw new InvalidOperationException($"Accepted invalid logging.encoding '{invalid}' while recording was off.");
        }

        foreach (string? value in new string?[] { null, "utf-16le", "utf-8" })
        {
            if (value is null) logging.Remove("encoding");
            else logging["encoding"] = value;
            logging["directory"] = "other";
            string path = Path.Combine(folder.Path, (value ?? "omitted") + ".ttty");
            await original.Edit(json.ToJsonString()).SaveNewAsync(path);
            var reopened = await ConnectionProfile.LoadAsync(path);
            var fields = JsonNode.Parse(reopened.ToEditorJson())!["logging"]!.AsObject();
            if (reopened.LogEncoding != (value == "utf-8" ? LogFileEncoding.Utf8 : LogFileEncoding.Utf16LE) ||
                fields.ContainsKey("encoding") != (value is not null) || fields["encoding"]?.GetValue<string>() != value)
                throw new InvalidOperationException("An unrelated save changed the log file encoding.");
        }
    }

    private static async Task SharedEncodingAsync()
    {
        using var directory = new TemporaryDirectory();
        foreach (bool utf8 in new[] { false, true })
        foreach (var policy in Enum.GetValues<LogCollisionPolicy>())
        {
            string stem = $"saved-{utf8}-{policy}";
            string path = Path.Combine(directory.Path, stem);
            var initial = Profile(stem, policy);
            var profile = utf8 ? WithLogEncoding(initial, utf8: true) : initial;
            string[] files = [path + ".log", path + ".term.tttylog"];
            if (policy == LogCollisionPolicy.Overwrite)
                foreach (string file in files) File.WriteAllBytes(file, [42]);

            var part = SessionRecording.Open(path + ".ttty", profile);
            byte[] preamble = utf8 ? [] : [0xff, 0xfe];
            const string content = "ABCあいう\ufeff\te\u0301\r\n😀";
            try
            {
                foreach (string file in files) CheckFile(file, preamble);
                foreach (var format in new[] { RecordingFormat.Text, RecordingFormat.Terminal })
                {
                    part.Enqueue(format, Encoding.Unicode.GetBytes("ABC"));
                    part.Enqueue(format, Encoding.Unicode.GetBytes("あいう"));
                    part.Enqueue(format, Encoding.Unicode.GetBytes(content[6..]));
                }
                part.Enqueue(RecordingFormat.Raw, [255, 0, 2]);
            }
            finally { await part.FinishAsync(); }
            byte[] body = (utf8 ? Encoding.UTF8 : Encoding.Unicode).GetBytes(content);
            foreach (string file in files) CheckFile(file, [.. preamble, .. body]);
            CheckFile(path + ".raw.tttylog", [255, 0, 2]);
        }
    }

    private static async Task AppendBoundariesAsync()
    {
        using var directory = new TemporaryDirectory();
        foreach (bool utf8 in new[] { false, true })
        foreach (bool terminal in new[] { false, true })
        {
            string stem = Path.Combine(directory.Path, "bounds");
            string file = stem + (terminal ? ".term.tttylog" : ".log");
            string sibling = stem + (terminal ? ".log" : ".term.tttylog");
            string raw = stem + ".raw.tttylog";
            var profile = WithLogEncoding(Profile("bounds", LogCollisionPolicy.Append), utf8);
            byte[][] invalid = [[0xff, 0xfe, 0, 0], [0, 0, 0xfe, 0xff], [0xfe, 0xff],
                .. utf8 ? new byte[][] { [0xff, 0xfe], [0x80, 65], [65, 0xe3, 0x81], [0xc0, 0x80], [0xed, 0xa0, 0x80], [0xf4, 0x90, 0x80, 0x80] }
                        : new byte[][] { [65, 0], [0xef, 0xbb, 0xbf], [0xff, 0xfe, 65], [0xff, 0xfe, 0, 0xd8], [0xff, 0xfe, 0, 0xdc] }];
            foreach (var prefix in invalid)
            {
                File.WriteAllBytes(file, prefix);
                File.WriteAllBytes(raw, [0xff, 0xfe, 0, 0]);
                if (prefix.Length % 2 == 0) File.Delete(sibling);
                else File.WriteAllBytes(sibling, []);
                try
                {
                    await SessionRecording.Open(stem + ".ttty", profile).FinishAsync();
                    throw new InvalidOperationException($"Append accepted {Convert.ToHexString(prefix)} in {file}.");
                }
                catch (IOException error) when (error.Message.Contains(file) &&
                    error.Message.Contains(utf8 ? "UTF-8" : "UTF-16 LE")) { }
                CheckReleasedFile(file, prefix.Length);
                CheckReleasedFile(raw, 4);
                if (File.Exists(sibling)) CheckReleasedFile(sibling);
                CheckFile(file, prefix);
                CheckFile(raw, [0xff, 0xfe, 0, 0]);
            }
            byte[][] valid = utf8 ? ["A"u8.ToArray(), "\ufeff"u8.ToArray(), "A😀B"u8.ToArray(), "😀"u8.ToArray(),
                [65, 0xff, 66]] : [[0xff, 0xfe], [0xff, 0xfe, 0x3d, 0xd8, 0, 0xde], [0xff, 0xfe, 65, 0]];
            foreach (var prefix in valid)
            {
                File.WriteAllBytes(file, prefix);
                var part = SessionRecording.Open(stem + ".ttty", profile);
                part.Enqueue(terminal ? RecordingFormat.Terminal : RecordingFormat.Text, [90, 0]);
                await part.FinishAsync();
                CheckFile(file, [.. prefix, .. utf8 ? new byte[] { 90 } : new byte[] { 90, 0 }]);
            }
        }
    }

    private static async Task FullUtf8QueueAsync()
    {
        const int limit = 8 * 1024 * 1024;
        var application = new ResourceQuota(limit, collectOnPressure: false);
        var sink = new ControlledWrite();
        var part = new SessionRecording([RecordingFormat.Text], TimeProvider.System,
            _ => sink, application, LogFileEncoding.Utf8);
        try
        {
            if (application.Used != 6144) throw new InvalidOperationException("Missing UTF-8 workspace.");
            part.Enqueue(RecordingFormat.Text, Encoding.Unicode.GetBytes("ABC"));
            part.FlushReceived();
            await sink.Started.Task.WaitAsync(TimeSpan.FromSeconds(5));
            if (application.Used != 6150) throw new InvalidOperationException("Lost the in-flight UTF-16 charge.");
            part.Enqueue(RecordingFormat.Text, Encoding.Unicode.GetBytes("あいう"));
            for (int remaining = limit - 6144 - 12; remaining > 0; remaining -= 4096)
                part.Enqueue(RecordingFormat.Text, Encoding.Unicode.GetBytes(new string('界', Math.Min(4096, remaining) / 2)));
            if (application.Used != limit || part.Failure is not null)
                throw new InvalidOperationException("The full queue did not retain the exact input and workspace charges.");
        }
        finally
        {
            sink.Result.TrySetResult();
            await part.FinishAsync().WaitAsync(TimeSpan.FromSeconds(10));
        }
        if (part.Failure is not null || application.Used != 0 ||
            !sink.Writes.Take(3).SequenceEqual([(0L, 3), (3L, 9), (12L, 6144)]) ||
            sink.Writes.Sum(write => write.Length) != 12 + (limit - 6144 - 12) / 2 * 3)
            throw new InvalidOperationException("The full UTF-8 queue lost output or leaked memory.");
        string output = Encoding.UTF8.GetString(sink.Bytes.GetBuffer(), 0, (int)sink.Bytes.Length);
        if (!output.StartsWith("ABCあいう", StringComparison.Ordinal) ||
            output.Length != (limit - 6144) / 2 || output.AsSpan(6).ContainsAnyExcept('界'))
            throw new InvalidOperationException("Delayed UTF-8 output did not match the accepted characters.");
    }

    private static async Task PartialAppendRetryAsync()
    {
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var profile = Profile("retry", LogCollisionPolicy.Append);
        var first = SessionRecording.Open(Path.Combine(folder.Path, "retry.ttty"), profile);
        await using var session = new TerminalSession(new RecordingFailureWire(), profile, first, 100);
        first.MarkIncomplete("Partial write");
        await first.ActualRelease.WaitAsync(deadline.Token);
        string file = Path.Combine(folder.Path, "retry.log");
        byte[] partial = [0xff, 0xfe, 0x3d, 0xd8];
        File.WriteAllBytes(file, partial);
        try
        {
            await session.RetryRecordingAsync(deadline.Token);
            throw new InvalidOperationException("Retry appended to an incomplete final character.");
        }
        catch (IOException error) when (error.Message.Contains(file)) { }
        if (session.AcceptsInput || session.RecordingStartFailure is null)
            throw new InvalidOperationException("An incompatible fixed-name retry kept the session open.");
        CheckReleasedFile(file, partial.Length);
        CheckFile(file, partial);
    }

    [SupportedOSPlatform("windows")]
    private static async Task AppendAccessRequirementsAsync(string directory, CancellationToken token)
    {
        foreach (bool utf8 in new[] { false, true })
        foreach (string suffix in new[] { ".log", ".term.tttylog" })
        foreach (bool serial in new[] { false, true })
        {
            string prefix = $"write-only-{utf8}{suffix}";
            string stem = serial ? prefix + "_0007" : prefix;
            string file = Path.Combine(directory, stem + suffix);
            string path = Path.Combine(directory, stem + ".ttty");
            var initial = Profile(serial ? prefix + "_<serial:7,4>" : prefix, LogCollisionPolicy.Append);
            var profile = WithLogEncoding(initial, utf8);
            // A reader sharing only writes conflicts precisely with an existing read request.
            // Probe the retained handles while all three files are still newly created.
            var created = SessionRecording.Open(path, profile, token: token);
            try
            {
                using (File.Open(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite)) { }
                using var rawProbe = File.Open(Path.Combine(directory, stem + ".raw.tttylog"),
                    FileMode.Open, FileAccess.Read, FileShare.Write);
                try
                {
                    using var denied = File.Open(file, FileMode.Open, FileAccess.Read, FileShare.Write);
                    throw new InvalidOperationException($"New textual log {file} opened without requesting read access.");
                }
                catch (IOException error) when ((error.HResult & 0xffff) == 32) { }
            }
            finally { await created.FinishAsync(); }
            if (serial)
            {
                // A competing file appears after the last directory scan. The serial is still create-only.
                string competing = Path.Combine(directory, prefix + "_0008" + suffix);
                byte[] prior = utf8 ? [0x41] : [0xff, 0xfe, 0x41, 0x00];
                File.WriteAllBytes(competing, prior);
                try
                {
                    await SessionRecording.Open(path, profile, token: token,
                        enumerate: (_, _) => [file]).FinishAsync();
                    throw new InvalidOperationException("Append opened a competing serial file.");
                }
                catch (IOException error) when (error.Message.Contains(competing)) { }
                CheckFile(competing, prior);
                continue;
            }
            File.WriteAllBytes(file, []);
            string raw = Path.Combine(directory, stem + ".raw.tttylog");
            File.WriteAllBytes(raw, [0xff, 0xfe, 0, 0]);
            // This reader permits new writers, but denies any new read access.
            using (File.Open(file, FileMode.Open, FileAccess.Read, FileShare.Write))
            {
                try
                {
                    await SessionRecording.Open(path, profile, token: token).FinishAsync();
                    throw new InvalidOperationException("An empty textual log opened without read access.");
                }
                catch (IOException error) when (error.Message.Contains(file) && error.Message.Contains("access")) { }
            }
            CheckReleasedFile(file);
            CheckFile(raw, [0xff, 0xfe, 0, 0]);
            using (File.Open(raw, FileMode.Open, FileAccess.Read, FileShare.Write))
            {
                var part = SessionRecording.Open(path, profile, token: token);
                part.Enqueue(RecordingFormat.Raw, [1]);
                part.Enqueue(RecordingFormat.Text, [65, 0]);
                part.Enqueue(RecordingFormat.Terminal, [65, 0]);
                await part.FinishAsync();
            }
            CheckFile(raw, [0xff, 0xfe, 0, 0, 1]);
            foreach (string name in new[] { ".log", ".term.tttylog" })
                CheckFile(Path.Combine(directory, stem + name), utf8 ? [65] : [0xff, 0xfe, 65, 0]);
        }
    }

    [SupportedOSPlatform("windows")]
    private static async Task AppendReadDeniedAsync(string directory, CancellationToken token)
    {
        foreach (string suffix in new[] { ".log", ".term.tttylog" })
        {
            string stem = "read" + suffix;
            string file = Path.Combine(directory, stem + suffix);
            byte[] prefix = [0xff, 0xfe, 65, 0, 66, 0, 67, 0, 68, 0, 69, 0];
            File.WriteAllBytes(file, prefix);
            using (var reader = File.Open(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
            {
                reader.Lock(10, 2);
                try
                {
                    await SessionRecording.Open(Path.Combine(directory, "read.ttty"),
                        Profile(stem, LogCollisionPolicy.Append), token: token).FinishAsync();
                    throw new InvalidOperationException("Append ignored a failed boundary read.");
                }
                catch (IOException error) when (error.Message.Contains(file) && error.Message.Contains("access")) { }
            }
            CheckReleasedFile(file, prefix.Length);
            CheckFile(file, prefix);
            string sibling = Path.Combine(directory, stem + (suffix == ".log" ? ".term.tttylog" : ".log"));
            CheckReleasedFile(sibling);
            using var middle = File.Open(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            middle.Lock(4, 4);
            await SessionRecording.Open(Path.Combine(directory, "read.ttty"),
                Profile(stem, LogCollisionPolicy.Append), token: token).FinishAsync();
            middle.Unlock(4, 4);
            CheckFile(file, prefix);
        }
    }

    private static async Task CancelledUtf8WriteAsync()
    {
        var application = new ResourceQuota(6150);
        var sink = new ControlledWrite(holdAfterCancellation: true);
        var part = new SessionRecording([RecordingFormat.Terminal], TimeProvider.System,
            _ => sink, application, LogFileEncoding.Utf8);
        try
        {
            part.Enqueue(RecordingFormat.Terminal, Encoding.Unicode.GetBytes("あいう"));
            part.FlushReceived();
            await sink.Started.Task.WaitAsync(TimeSpan.FromSeconds(5));
            part.Abandon();
            await sink.Cancelled.Task.WaitAsync(TimeSpan.FromSeconds(5));
            if (application.Used != 6150 || part.ActualRelease.IsCompleted || part.Failure is null)
                throw new InvalidOperationException("Cancellation released the issued UTF-8 write too early.");
        }
        finally
        {
            sink.Result.TrySetResult();
            await part.FinishAsync().WaitAsync(TimeSpan.FromSeconds(5));
        }
        if (application.Used != 0) throw new InvalidOperationException("Cancelled UTF-8 write leaked memory.");
        Bytes(sink.Bytes.ToArray(), "あいう"u8.ToArray());
    }

    private static async Task CanceledPreparationReleasesFilesAsync()
    {
        using var folder = new TemporaryDirectory();
        string PathFor(RecordingFormat format) => Path.Combine(folder.Path, format.ToString());
        RecordingFormat[] formats = [RecordingFormat.Raw, RecordingFormat.Text, RecordingFormat.Terminal];
        using var cancellation = new CancellationTokenSource();
        try
        {
            var writer = new WriterProbe(formats, format =>
            {
                // Wait until the writer owns Raw and the prepared Text file before cancelling Terminal's BOM.
                if (format == RecordingFormat.Terminal) cancellation.Cancel();
                return PathFor(format);
            }, cancellation.Token);
            await writer.Part.FinishAsync();
            throw new InvalidOperationException("Canceled Terminal preparation succeeded.");
        }
        catch (OperationCanceledException error) when (error.CancellationToken == cancellation.Token) { }

        CheckReleasedFile(PathFor(RecordingFormat.Raw));
        CheckReleasedFile(PathFor(RecordingFormat.Text), 2);
        CheckReleasedFile(PathFor(RecordingFormat.Terminal));
        CheckFile(PathFor(RecordingFormat.Text), [0xff, 0xfe]);
    }

    private static void CheckReleasedFile(string path, long expectedLength = 0)
    {
        using var reopened = File.Open(path, FileMode.Open, FileAccess.ReadWrite, FileShare.None);
        if (reopened.Length != expectedLength)
            throw new InvalidOperationException($"Expected {expectedLength} bytes in {path} after failed preparation, got {reopened.Length}.");
    }

    private static async Task WriterFlushesKeepSplitColorAsync(Formats selection)
    {
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        string PathFor(RecordingFormat format) => Path.Combine(folder.Path, format.ToString());
        var profile = ConnectionProfile.CreateTelnet("split", "127.0.0.1", 23,
            recordText: selection.Text, recordRaw: selection.Raw, recordTerminal: selection.Terminal);
        List<RecordingFormat> formats = [];
        if (profile.RecordRaw) formats.Add(RecordingFormat.Raw);
        if (profile.RecordText) formats.Add(RecordingFormat.Text);
        if (profile.RecordTerminal) formats.Add(RecordingFormat.Terminal);
        var writer = new WriterProbe(formats.ToArray(), PathFor, deadline.Token);
        await using var session = new TerminalSession(new RecordingFailureWire(), profile, writer.Part, 100);
        var expected = new Dictionary<RecordingFormat, byte[]>
        {
            [RecordingFormat.Raw] = "A\u001b["u8.ToArray(),
            [RecordingFormat.Text] = [0xff, 0xfe, 65, 0],
            [RecordingFormat.Terminal] = [0xff, 0xfe]
        };
        await ReceiveAsync("A\u001b[");
        expected[RecordingFormat.Raw] = "A\u001b[31"u8.ToArray();
        await ReceiveAsync("31");
        expected[RecordingFormat.Raw] = "A\u001b[31mB"u8.ToArray();
        expected[RecordingFormat.Text] = [0xff, 0xfe, .. Encoding.Unicode.GetBytes("A!![[SGR:31]]!!B")];
        await ReceiveAsync("mB");

        // LF dirties Terminal as well. Leave C pending for the part cutoff.
        expected[RecordingFormat.Raw] = "A\u001b[31mB\nC"u8.ToArray();
        expected[RecordingFormat.Text] = [0xff, 0xfe, .. Encoding.Unicode.GetBytes("A!![[SGR:31]]!!B\nC")];
        expected[RecordingFormat.Terminal] = [0xff, 0xfe, 65, 0, 66, 0, 10, 0];
        await ReceiveAsync("\nC");
        await session.PauseRecordingAsync(deadline.Token);
        if (writer.Part.Failure is { } failure) throw new InvalidOperationException(failure);
        expected[RecordingFormat.Terminal] = [0xff, 0xfe, 65, 0, 66, 0, 10, 0, 67, 0];
        writer.Check(expected);

        async Task ReceiveAsync(string text)
        {
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, System.Text.Encoding.UTF8.GetBytes(text), deadline.Token);
            await writer.FlushTwiceAsync(expected, deadline.Token);
        }
    }

    private static void CheckFile(string path, byte[] expected)
    {
        using var reader = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
        byte[] actual = new byte[reader.Length];
        reader.ReadExactly(actual);
        Bytes(actual, expected);
    }

    internal static async Task TerminalPreambleAsync()
    {
        using var folder = new TemporaryDirectory();
        string path = Path.Combine(folder.Path, "profile.ttty");
        string file = Path.Combine(folder.Path, "empty.term.tttylog");
        var profile = Profile("empty", LogCollisionPolicy.Append);
        foreach (byte[]? existing in new byte[]?[] { null, [], [0xff, 0xfe, 0x41, 0x00] })
        {
            if (existing is not null) await File.WriteAllBytesAsync(file, existing);
            var part = SessionRecording.Open(path, profile);
            try
            {
                CheckFile(file, existing is { Length: > 0 } ? existing : [0xff, 0xfe]);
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

    private static ConnectionProfile WithLogEncoding(ConnectionProfile profile, bool utf8) =>
        profile.Edit(ProfileJsonWithLogEncoding(profile, utf8));

    private static string ProfileJsonWithLogEncoding(ConnectionProfile profile, bool utf8)
    {
        var json = JsonNode.Parse(profile.ToEditorJson())!;
        json["logging"]!["encoding"] = utf8 ? "utf-8" : "utf-16le";
        return json.ToJsonString();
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

    private sealed class ControlledWrite(bool holdAfterCancellation = false) : IRecordingFile
    {
        internal TaskCompletionSource Cancelled { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal MemoryStream Bytes { get; } = new();
        internal List<(long Offset, int Length)> Writes { get; } = [];
        internal TaskCompletionSource Started { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Result { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token) =>
            write.Submit(async () =>
            {
                Writes.Add((offset, payload.Length));
                Started.TrySetResult();
                using var registration = token.Register(() => Cancelled.TrySetResult());
                await Result.Task.WaitAsync(holdAfterCancellation ? CancellationToken.None : token);
                Bytes.Position = offset;
                Bytes.Write(payload.Span);
            });
        public ValueTask FlushAsync(CancellationToken token) => ValueTask.CompletedTask;
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
    }

    private static async Task FilePoliciesAsync(string directory, CancellationToken token)
    {
        string path = Path.Combine(directory, "profile.ttty");
        byte[] payload = "\u001b[31mdef\u001b[0m"u8.ToArray();
        byte[] bom = [0xff, 0xfe];
        byte[] textBody = Encoding.Unicode.GetBytes("!![[SGR:31]]!!def!![[SGR:0]]!!");
        byte[] terminalBody = Encoding.Unicode.GetBytes("def");
        byte[] textPrefix = [.. bom, 65, 0];
        byte[] rawPrefix = [255, 0, 128];
        byte[] terminalPrefix = [.. bom, 66, 0];
        foreach (var policy in Enum.GetValues<LogCollisionPolicy>())
        {
            string stem = policy.ToString();
            string text = Path.Combine(directory, stem + ".log");
            string raw = Path.Combine(directory, stem + ".raw.tttylog");
            string terminal = Path.Combine(directory, stem + ".term.tttylog");
            await Capture(stem, policy);
            CheckCapture(append: false, terminalMissing: true);

            foreach (bool terminalMissing in new[] { false, true })
            {
                File.WriteAllBytes(text, textPrefix);
                File.WriteAllBytes(raw, rawPrefix);
                if (terminalMissing) File.Delete(terminal);
                else File.WriteAllBytes(terminal, terminalPrefix);
                if (policy == LogCollisionPolicy.Error)
                {
                    await RefusesOpen(stem, policy);
                    Bytes(File.ReadAllBytes(text), textPrefix);
                    Bytes(File.ReadAllBytes(raw), rawPrefix);
                    if (!terminalMissing) Bytes(File.ReadAllBytes(terminal), terminalPrefix);
                    else if (File.Exists(terminal)) CheckReleasedFile(terminal);
                    continue;
                }
                await Capture(stem, policy);
                CheckCapture(policy == LogCollisionPolicy.Append, terminalMissing);
            }
            if (OperatingSystem.IsWindows())
            {
                string locked = "lock-" + stem;
                string firstRaw = Path.Combine(directory, locked + ".raw.tttylog");
                if (policy != LogCollisionPolicy.Error) File.WriteAllBytes(firstRaw, rawPrefix);
                using (File.Open(Path.Combine(directory, locked + ".term.tttylog"), FileMode.CreateNew, FileAccess.Write, FileShare.Read))
                    await RefusesOpen(locked, policy);
                if (policy != LogCollisionPolicy.Error) Bytes(File.ReadAllBytes(firstRaw), rawPrefix);
                CheckReleasedFile(firstRaw, policy == LogCollisionPolicy.Error ? 0 : rawPrefix.Length);
                CheckReleasedFile(Path.Combine(directory, locked + ".log"));
            }

            void CheckCapture(bool append, bool terminalMissing)
            {
                Bytes(File.ReadAllBytes(text), [.. append ? textPrefix : bom, .. textBody]);
                Bytes(File.ReadAllBytes(raw), append ? [.. rawPrefix, .. payload] : payload);
                Bytes(File.ReadAllBytes(terminal), [.. append && !terminalMissing ? terminalPrefix : bom, .. terminalBody]);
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
        int index = 0;
        foreach (var selection in Selections())
        {
            string stem = "selected-" + index++;
            var original = ConnectionProfile.CreateSerial("Recording", new("COM1"), localEcho: true);
            var json = JsonNode.Parse(original.ToEditorJson())!;
            var logging = json["logging"]!;
            logging["directory"] = ".";
            logging["filenameTemplate"] = stem;
            logging["text"] = selection.Text;
            logging["raw"] = selection.Raw;
            logging["terminal"] = selection.Terminal;
            var profile = original.Edit(json.ToJsonString());
            var part = selection == default ? null : SessionRecording.Open(Path.Combine(directory, "profile.ttty"), profile);
            var wire = new RecordingFailureWire { Next = "R\u001b[31m"u8.ToArray() };
            await using var session = new TerminalSession(wire, profile, part, 100);
            await session.ReadOutputAsync(token);
            await session.DeliverInputAsync(new TerminalInput(TerminalInputKind.Text, "L"), token);
            if (part is not null) await session.PauseRecordingAsync(token);
            await Check(selection.Text, ".log", [0xff, 0xfe, .. Encoding.Unicode.GetBytes("R!![[SGR:31]]!!")]);
            await Check(selection.Raw, ".raw.tttylog", "R\u001b[31m"u8.ToArray());
            await Check(selection.Terminal, ".term.tttylog", [255, 254, 82, 0, 76, 0]);

            async Task Check(bool enabled, string suffix, byte[] expected)
            {
                string file = Path.Combine(directory, stem + suffix);
                if (enabled) Bytes(await File.ReadAllBytesAsync(file, token), expected);
                else if (File.Exists(file)) throw new InvalidOperationException("Unselected recording file: " + file);
            }
        }
    }

    private static async Task ConnectAndResumeAsync(string directory, bool changeEncoding, CancellationToken token)
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        string name = changeEncoding ? "daily-encoding" : "daily-collision";
        string stem = Path.Combine(directory, name);
        string path = stem + ".ttty";
        var append = Profile(name, LogCollisionPolicy.Append, port);
        await append.SaveNewAsync(path, token);
        await using (var session = await TerminalSession.ConnectAsync(path, token))
        using (var server = await listener.AcceptTcpClientAsync(token))
        {
            await Receive("one\r\n"u8.ToArray());
            await session.PauseRecordingAsync(token);
            await Receive("paused\r\n"u8.ToArray());
            string edited = changeEncoding
                ? ProfileJsonWithLogEncoding(append, utf8: true)
                : Profile(name, LogCollisionPolicy.Error, port).ToEditorJson();
            await File.WriteAllTextAsync(path, edited, token);
            await session.ResumeRecordingAsync(token);
            await Receive("two\r\n"u8.ToArray());

            async Task Receive(byte[] payload)
            {
                await server.GetStream().WriteAsync(payload, token);
                await session.ReadOutputAsync(token);
            }
        }
        const string recorded = "one\r\ntwo\r\n";
        CheckLogs(recorded);
        try
        {
            await using var unexpected = await TerminalSession.ConnectAsync(path, token);
            throw new InvalidOperationException(changeEncoding
                ? "Reconnection ignored the changed log file encoding."
                : "Reconnection ignored the saved Error policy.");
        }
        catch (RecordingStartException error) when (error.Message.Contains(stem) &&
            (!changeEncoding || error.Message.Contains("UTF-8"))) { }
        if (listener.Pending()) throw new InvalidOperationException("Transport started before recording preparation succeeded.");
        CheckLogs(recorded);
        await File.WriteAllTextAsync(path, append.ToEditorJson(), token);
        await using (var session = await TerminalSession.ConnectAsync(path, token))
        using (var server = await listener.AcceptTcpClientAsync(token))
        {
            await server.GetStream().WriteAsync("next"u8.ToArray(), token);
            await session.ReadOutputAsync(token);
        }
        CheckLogs(recorded + "next");

        void CheckLogs(string expected)
        {
            CheckFile(stem + ".raw.tttylog", Encoding.UTF8.GetBytes(expected));
            byte[] utf16 = [0xff, 0xfe, .. Encoding.Unicode.GetBytes(expected)];
            CheckFile(stem + ".log", utf16);
            CheckFile(stem + ".term.tttylog", utf16);
        }
    }

    [SupportedOSPlatform("windows")]
    private static async Task LockedPreambleAsync(string directory, string target, CancellationToken token)
    {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        string stem = "locked-bom" + target;
        var profile = Profile(stem, LogCollisionPolicy.Append, port);
        string path = Path.Combine(directory, stem + ".ttty");
        await profile.SaveNewAsync(path, token);
        string locked = Path.Combine(directory, stem + target);
        await File.WriteAllBytesAsync(locked, [], token);
        // Allow the writer to open all three files, then fail only the BOM write.
        using (var blocker = File.Open(locked, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
        {
            blocker.Lock(0, 2);
            try
            {
                await using var session = await TerminalSession.ConnectAsync(path, token);
                throw new InvalidOperationException($"An unwritable {target} BOM allowed the connection to start.");
            }
            catch (RecordingStartException) { }
        }
        foreach (string suffix in Suffixes) CheckReleasedFile(Path.Combine(directory, stem + suffix), target == ".term.tttylog" && suffix == ".log" ? 2 : 0);
        if (listener.Pending()) throw new InvalidOperationException("Failed BOM preparation opened the transport.");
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
            long start = format != RecordingFormat.Raw ? 2 : 0;
            byte[] body = format != RecordingFormat.Raw ? [65, 0] : [65];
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
            var initial = Profile(stem, LogCollisionPolicy.Append);
            await File.WriteAllTextAsync(path, ProfileJsonWithLogEncoding(initial, utf8: true), token);
            var profile = await ConnectionProfile.LoadAsync(path, token);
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
                    part.Enqueue(RecordingFormat.Text, [66, 0]);
                    part.FlushReceived();
                    while (reader.Length != 4) await Task.Delay(5, token);
                }
                part.Enqueue(RecordingFormat.Text, [67, 0]);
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
                // Retry must append in the captured UTF-8 even after the profile switches to UTF-16 LE.
                await File.WriteAllTextAsync(path, initial.ToEditorJson(), token);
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
