using System.Text;
using TabTty.Core;

internal static partial class RecordingCollisionContracts
{
    private enum LogOperation { Data, StandardError, Echo, Stop, Resume, Eof, Display }
    private sealed record LogStep(LogOperation Operation, byte[] Input, string Output,
        params (int Offset, string Ready)[] Prefixes)
    {
        public Action<TerminalOutput>? Display { get; init; }

        // Only listed byte boundaries make new output available before the final byte.
        public string ReadyAt(int offset)
        {
            if (offset == Input.Length) return Output;
            string ready = "";
            foreach (var prefix in Prefixes)
                if (offset >= prefix.Offset) ready = prefix.Ready;
            return ready;
        }
    }

    private static LogStep Data(string input, string output = "", params (int, string)[] prefixes) =>
        new(LogOperation.Data, Encoding.UTF8.GetBytes(input), output, prefixes);

    private static LogStep RawBytes(byte[] input, string output = "", params (int, string)[] prefixes) =>
        new(LogOperation.Data, input, output, prefixes);
    private static LogStep Error(string input, string output = "", params (int, string)[] prefixes) =>
        new(LogOperation.StandardError, Encoding.UTF8.GetBytes(input), output, prefixes);
    private static LogStep Echo(string input, string output = "") => new(LogOperation.Echo, Encoding.UTF8.GetBytes(input), output);
    private static LogStep Stop(string tail = "") => new(LogOperation.Stop, [], tail);

    private static LogStep Resize(int width, int height, string output = "") =>
        new(LogOperation.Display, [], output) { Display = terminal => terminal.Resize(width, height) };

    private static LogStep ReadRow(bool latest, int row, string expected) =>
        new(LogOperation.Display, [], "")
        {
            Display = terminal =>
            {
                var snapshot = terminal.GetRows();
                string actual = snapshot[(latest ? snapshot.ScreenStartRow : 0) + row];
                if (actual != expected) throw new InvalidOperationException($"Expected row '{expected}', got '{actual}'.");
            }
        };

    private sealed record WriterExample(string Id, LogStep[] Steps, int Columns = 80,
        int Rows = 24, int Retained = 5_000, int Threshold = 0);

    private static async Task CheckExampleAsync(ConnectionProfile profile, string path,
        WriterExample example, (int Step, int Offset)? split, CancellationToken token)
    {
        foreach (string name in new[] { "utf-16le", "utf-8" })
        {
            bool utf8 = name == "utf-8";
            await CheckEncodedExampleAsync(WithLogEncoding(profile, utf8), $"{path}-{name}", example,
                split, token, utf8 ? Encoding.UTF8 : Encoding.Unicode);
        }
    }

    private static async Task CheckEncodedExampleAsync(ConnectionProfile profile, string path,
        WriterExample example, (int Step, int Offset)? split, CancellationToken token, Encoding encoding)
    {
        var format = profile.RecordTerminal ? RecordingFormat.Terminal : RecordingFormat.Text;
        var terminal = new TerminalOutput(columns: example.Columns, screenRows: example.Rows,
            retainedRowLimit: example.Retained);
        var recording = new TerminalRecordings(terminal, profile,
            () => throw new InvalidOperationException($"{format} recording refused."));
        WriterProbe? active = null;
        int interval = 0;
        var expected = new List<byte>();
        int operation = 0;
        try
        {
            Start();
            for (int i = 0; i < example.Steps.Length; i++)
            {
                operation = i + 1;
                var step = example.Steps[i];
                string output = step.Output;
                switch (step.Operation)
                {
                    case LogOperation.Stop: await StopAsync(step.Output); continue;
                    case LogOperation.Resume: Start(); break;
                    case LogOperation.Display: step.Display!(terminal); break;
                    case LogOperation.Eof: recording.CompleteReceive(); break;
                    default:
                        if (split is { } cut && i == cut.Step)
                        {
                            Deliver(step.Operation, step.Input[..cut.Offset]);
                            var ready = step.ReadyAt(cut.Offset);
                            if (active != null) await FlushTwiceAsync(ready);
                            output = output[ready.Length..];
                            Deliver(step.Operation, step.Input[cut.Offset..]);
                        }
                        else Deliver(step.Operation, step.Input);
                        break;
                }
                if (active != null) await FlushTwiceAsync(output);
            }
            if (active != null) await StopAsync("");
        }
        catch (Exception error)
        {
            throw new InvalidOperationException($"{format} {encoding.WebName} step {operation}. {error.Message}", error);
        }
        finally
        {
            terminal.ReleaseNativeState();
            if (active != null) await active.Part.FinishAsync();
        }

        void Deliver(LogOperation operation, byte[] input)
        {
            if (operation == LogOperation.Echo) recording.Echo(input, null);
            else recording.Receive(operation == LogOperation.StandardError
                ? TerminalReceiveSource.StandardError : TerminalReceiveSource.Data, input, token);
        }

        void Start()
        {
            string file = $"{path}-{++interval}.log";
            expected.Clear();
            if (encoding == Encoding.Unicode) expected.AddRange([0xff, 0xfe]);
            active = new WriterProbe([format], _ => file, token, profile.LogEncoding);
            recording.Start(active.Part, interval);
        }

        async Task FlushTwiceAsync(string additional)
        {
            expected.AddRange(encoding.GetBytes(additional));
            var writer = active ?? throw new InvalidOperationException("No active recording file.");
            await writer.FlushTwiceAsync(new() { [format] = expected.ToArray() }, token);
        }

        async Task StopAsync(string tail)
        {
            var writer = active ?? throw new InvalidOperationException("No recording file to close.");
            recording.End(++interval, abort: false);
            await FlushTwiceAsync(tail);
            // Drain all queued work so a delayed second write cannot escape the assertion.
            await writer.Part.FinishAsync().WaitAsync(token);
            if (writer.Part.Failure is { } failure) throw new InvalidOperationException(failure);
            writer.Check(new() { [format] = expected.ToArray() });
            active = null;
        }
    }

    private sealed class WriterProbe
    {
        private readonly ResourceQuota payloadQuota = new(long.MaxValue, ApplicationResources.LogPayload);
        private readonly int workspace;
        private readonly Dictionary<RecordingFormat, ObservedFile> files = [];
        public SessionRecording Part { get; }

        public WriterProbe(RecordingFormat[] formats, Func<RecordingFormat, string> pathFor, CancellationToken token,
            LogFileEncoding encoding = LogFileEncoding.Utf16LE)
        {
            workspace = encoding == LogFileEncoding.Utf8 ? 6144 : 0;
            Part = new SessionRecording(formats, TimeProvider.System, format =>
            {
                var file = ObservedFile.Open(pathFor(format), format, encoding, token);
                files.Add(format, file);
                return file;
            }, payloadQuota, encoding);
        }

        public async Task FlushTwiceAsync(Dictionary<RecordingFormat, byte[]> expected, CancellationToken token)
        {
            Part.FlushReceived();
            foreach (var (format, file) in files)
            {
                // A clean file can reuse its last flush. Each updated format needs its own completion.
                if (!await file.WaitForFlushAsync(expected[format].Length, token))
                {
                    CheckBytes(file, expected[format]);
                    throw new TimeoutException($"Missing {format} flush for {file.Path}.");
                }
            }
            Check(expected);
            Part.FlushReceived();
            Check(expected);
        }

        public void Check(Dictionary<RecordingFormat, byte[]> expected)
        {
            foreach (var (format, file) in files)
            {
                var bytes = expected[format];
                CheckBytes(file, bytes);
                if (file.FlushedLength != bytes.Length)
                    throw new InvalidOperationException(
                        $"{format} flushed through {file.FlushedLength} bytes, expected {bytes.Length}.");
            }
        }

        private void CheckBytes(ObservedFile file, byte[] expected)
        {
            // An early write is either still charged or already visible in the file.
            long pending = payloadQuota.Used;
            if (pending != (Part.ActualRelease.IsCompleted ? 0 : workspace))
                throw new InvalidOperationException($"Unexpected {pending} pending payload bytes before checking {file.Path}.");
            CheckFile(file.Path, expected);
        }

        private sealed class ObservedFile(string path, SessionRecording.RecordingFile file, long preamble) : IRecordingFile
        {
            private readonly SemaphoreSlim flushed = new(0);
            private long written = preamble;
            private long flushedLength = -1;
            public string Path => path;
            public long FlushedLength => Interlocked.Read(ref flushedLength);

            public static ObservedFile Open(string path, RecordingFormat format, LogFileEncoding encoding, CancellationToken token)
            {
                var stream = new FileStream(path, FileMode.CreateNew,
                    FileAccess.Write, FileShare.Read, 1, FileOptions.Asynchronous);
                SessionRecording.RecordingFile? file = null;
                try
                {
                    file = new SessionRecording.RecordingFile(stream);
                    if (format != RecordingFormat.Raw && encoding == LogFileEncoding.Utf16LE) file.PreparePreamble(token);
                    return new ObservedFile(path, file, stream.Position);
                }
                catch
                {
                    // The recording owns only the files that its synchronous factory returned.
                    if (file is null) stream.Dispose();
                    else file.DisposeAsync().AsTask().GetAwaiter().GetResult();
                    throw;
                }
            }

            public async ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token)
            {
                await file.WriteAsync(write, payload, offset, token);
                written += payload.Length;
            }

            public async ValueTask FlushAsync(CancellationToken token)
            {
                await file.FlushAsync(token);
                Interlocked.Exchange(ref flushedLength, written);
                flushed.Release();
            }

            public async Task<bool> WaitForFlushAsync(long length, CancellationToken token)
            {
                while (FlushedLength < length)
                    if (!await flushed.WaitAsync(TimeSpan.FromSeconds(5), token)) return false;
                return true;
            }

            public async ValueTask DisposeAsync()
            {
                try { await file.DisposeAsync(); }
                finally { flushed.Dispose(); }
            }
        }
    }
}
