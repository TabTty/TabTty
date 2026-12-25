using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Threading;
using TabTty.Core;
using TabTty.App;

internal static partial class Program
{
    // One fresh process per selection so GC and lifetime high-water marks are comparable.
    private static async Task RecordingComparison(string directory, string mode, string cyclePath, string report)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(45));
        var token = deadline.Token;
        byte[] cycle = await File.ReadAllBytesAsync(cyclePath, token);
        if (Digest(cycle) != "60DE481A2DEC1F4446B0773E64A5C18E43311DEFD4D86CD48702779A50581EC9")
            throw new InvalidDataException("Expected the 4,096-line performance cycle.");
        const int repeats = 4;
        const int edits = 4096;
        const int columns = 120, rows = 40, retainedRows = 5000;
        var (payload, text, terminal) = ComparisonBodies(cycle, repeats, edits);
        bool enabled = mode != "off";
        string path = Path.Combine(directory, "comparison.ttty");
        var profile = ConnectionProfile.CreateSerial("comparison", new("COM1"),
            recordRaw: enabled, recordText: enabled, recordTerminal: enabled);
        var json = JsonNode.Parse(profile.ToEditorJson())!;
        json["logging"]!["encoding"] = mode == "utf-8" ? "utf-8" : "utf-16le";
        profile = profile.Edit(json.ToJsonString());
        await profile.SaveNewAsync(path, token);
        var part = enabled ? SessionRecording.Open(path, profile) : null;
        var wire = new ComparisonWire(payload);
        await using var session = new TerminalSession(wire, profile, part, retainedRows, (columns, rows));
        var surface = new TerminalSurface();
        var window = new Window { Width = 1250, Height = 830, Content = surface.Scroller, ShowInTaskbar = false };
        var uiMs = new List<double>();
        using var process = Process.GetCurrentProcess();
        long peakPrivate = 0, peakWorking = 0;
        try
        {
            window.Show();
            surface.SetSnapshot((TerminalSnapshot)await session.GetViewportOutputAsync());
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            process.Refresh();
            var cpuBefore = process.TotalProcessorTime;
            int[] gcBefore = Collections();
            long allocatedBefore = GC.GetTotalAllocatedBytes(true);
            var startedUtc = DateTimeOffset.UtcNow;
            var watch = Stopwatch.StartNew();
            await Task.Run(async () =>
            {
                long next = 64 * 1024;
                while (await session.ProcessOutputAsync(token))
                {
                    if (session.ReceivedPayloadBytes < next) continue;
                    next += 64 * 1024;
                    var snapshot = (TerminalSnapshot)await session.GetViewportOutputAsync();
                    await window.Dispatcher.InvokeAsync(() => surface.SetSnapshot(snapshot), DispatcherPriority.Render, token);
                    Task? sent = null;
                    uiMs.Add(await MeasureAcceptanceAsync(window.Dispatcher, () =>
                        sent = session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), token), token));
                    await sent!;
                    process.Refresh();
                    peakPrivate = Math.Max(peakPrivate, process.PrivateMemorySize64);
                    peakWorking = Math.Max(peakWorking, process.WorkingSet64);
                }
            }, token);
            await session.RecordingActualRelease.WaitAsync(token);
            watch.Stop();
            long allocated = GC.GetTotalAllocatedBytes(true) - allocatedBefore;
            int[] gc = Collections().Zip(gcBefore, (end, start) => end - start).ToArray();
            process.Refresh();
            var cpu = process.TotalProcessorTime - cpuBefore;
            if (session.ReceivedPayloadBytes != payload.Length || session.RecordingError != null ||
                ApplicationResources.LogPayload.Used != 0 || uiMs.Count == 0 || uiMs.Count != wire.Inputs)
                throw new InvalidDataException(session.RecordingError ?? "Incomplete receive, input or recording drain.");

            var logs = new DirectoryInfo(Path.Combine(directory, "Logs"));
            var actual = logs.Exists ? logs.GetFiles() : [];
            if (actual.Length != (enabled ? 3 : 0)) throw new InvalidDataException("Unexpected recording file count.");
            var files = new List<object>();
            if (enabled)
            {
                var encoding = mode == "utf-8" ? Encoding.UTF8 : Encoding.Unicode;
                byte[] bom = mode == "utf-8" ? [] : [0xff, 0xfe];
                CheckFile(".raw.tttylog", [], payload);
                CheckFile(".log", bom, encoding.GetBytes(text));
                CheckFile(".term.tttylog", bom, encoding.GetBytes(terminal));
            }
            var build = new[] { "TabTty.App.Tests.dll", "TabTty.dll", "TabTty.Core.dll", "tabtty_terminal.dll" }
                .ToDictionary(name => name, name => Digest(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, name))));
            await File.WriteAllTextAsync(report, JsonSerializer.Serialize(new
            {
                startedUtc, build, mode, os = RuntimeInformation.OSDescription, runtime = RuntimeInformation.FrameworkDescription,
                processors = Environment.ProcessorCount, columns, rows, retainedRows,
                cycleSha256 = Digest(cycle), repeats, edits, splits = ComparisonWire.Splits,
                payloadSha256 = Digest(payload), session.ReceivedPayloadBytes, files,
                seconds = watch.Elapsed.TotalSeconds, bytesPerSecond = payload.Length / watch.Elapsed.TotalSeconds,
                cpuSeconds = cpu.TotalSeconds, managedAllocatedBytes = allocated, gc, peakPrivate, peakWorking,
                peakLogBytes = ApplicationResources.LogPayload.Peak, peakLogItems = part?.PeakPendingItems ?? 0,
                uiMs, p95Ms = uiMs.Order().ElementAt((int)Math.Ceiling(uiMs.Count * 0.95) - 1), maxMs = uiMs.Max()
            }, new JsonSerializerOptions { WriteIndented = true }), token);

            void CheckFile(string suffix, byte[] preamble, byte[] body)
            {
                byte[] bytes = File.ReadAllBytes(actual.Single(file => file.Name.EndsWith(suffix, StringComparison.Ordinal)).FullName);
                if (!bytes.AsSpan().StartsWith(preamble) || !bytes.AsSpan(preamble.Length).SequenceEqual(body))
                    throw new InvalidDataException($"{suffix}: expected {preamble.Length} + {body.Length} bytes, got {bytes.Length}.");
                files.Add(new { suffix, setupBytes = preamble.Length, bodyBytes = body.Length, totalBytes = bytes.Length,
                    sha256 = Digest(bytes) });
            }
        }
        finally { window.Close(); }

        static string Digest(byte[] bytes) => Convert.ToHexString(SHA256.HashData(bytes));
        static int[] Collections() => [GC.CollectionCount(0), GC.CollectionCount(1), GC.CollectionCount(2)];
    }

    // The generator supplies the original bytes. Spell out both edited lines independently:
    // SGR contributes markers only to Text, and CR replaces 10% with the final progress row.
    private static (byte[], string, string) ComparisonBodies(byte[] cycle, int repeats, int edits)
    {
        var raw = new StringBuilder();
        var text = new StringBuilder();
        var terminal = new StringBuilder();
        var source = Encoding.UTF8.GetString(cycle);
        for (int pass = 0; pass < repeats; pass++)
        {
            raw.Append(source);
            text.Append(source.Replace("\x1b[31m", "!![[SGR:31]]!!").Replace("\x1b[0m", "!![[SGR:0]]!!"));
            foreach (var line in source.Split('\n', 4097).Take(4096))
            {
                string result = line.StartsWith("progress ", StringComparison.Ordinal) ? line[(line.IndexOf('\r') + 1)..] : line;
                terminal.Append(result.Replace("\x1b[31m", "").Replace("\x1b[0m", "")).Append('\n');
            }
            for (int i = 0; i < edits; i++)
            {
                string label = FormattableString.Invariant($"{pass}-{i:D4} 接続😀e\u0301");
                raw.Append($"\x1b[1G{label}\x1b[31mab\x1b[1DZ\x1b[0m\r\n");
                text.Append($"!![[CHA:1]]!!{label}!![[SGR:31]]!!ab!![[CUB:1]]!!Z!![[SGR:0]]!!\r\n");
                terminal.Append($"{label}aZ\r\n");
            }
        }
        return (Encoding.UTF8.GetBytes(raw.ToString()), text.ToString(), terminal.ToString());
    }

    private sealed class ComparisonWire(byte[] input) : ISessionWire
    {
        internal static readonly int[] Splits = [1, 7, 64, 4096];
        private int offset, part;
        internal int Inputs { get; private set; }

        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken)
        {
            int length = Math.Min(input.Length - offset, Math.Min(buffer.Length, Splits[part++ % Splits.Length]));
            input.AsMemory(offset, length).CopyTo(buffer);
            offset += length;
            return ValueTask.FromResult(length);
        }

        public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken)
        {
            if (!buffer.Span.SequenceEqual("x"u8)) throw new InvalidDataException("Unexpected terminal input.");
            Inputs++;
            return ValueTask.CompletedTask;
        }

        public void Dispose() { }
    }
}
