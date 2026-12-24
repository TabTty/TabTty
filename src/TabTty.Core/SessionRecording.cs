using System.Globalization;
using System.Numerics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Channels;
using Microsoft.Win32.SafeHandles;

namespace TabTty.Core;

internal enum RecordingFormat { Raw, Text, Terminal }

internal sealed class SessionRecording
{
    private const int ByteLimit = 8 * 1024 * 1024;
    private const int ItemLimit = 4096;
    private const int Utf8WorkspaceBytes = 6 * 1024;
    private static readonly UTF8Encoding StrictUtf8 = new(false, true);
    private readonly bool convertToUtf8;
    private const int BatchBytes = 64 * 1024;
    private const int BatchItems = 512;
    private static readonly string[] FileExtensions = Enum.GetValues<RecordingFormat>().Select(FileExtension).ToArray();
    private static readonly EnumerationOptions RecordingFileSearch = new()
    {
        MatchCasing = MatchCasing.CaseInsensitive, AttributesToSkip = 0, IgnoreInaccessible = false,
    };
    private readonly Channel<Work> queue = Channel.CreateUnbounded<Work>(new UnboundedChannelOptions
    {
        SingleReader = true,
        AllowSynchronousContinuations = false,
    });
    private readonly object gate = new();
    private readonly Task writer;
    private int pendingBytes;
    private int pendingItems;
    private bool stopped, protectClose, flushRequestedForTail, settled;
    private readonly record struct Work(RecordingFormat Format, byte[]? Payload, bool Flush = false);
    private RecordingFailure? failure;
    private readonly TaskCompletionSource<string> startFailure = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly ResourceQuota payloadQuota;
    private readonly ResourceReservation payloadReservation;
    private readonly CancellationTokenSource abandon = new();
    private readonly TaskCompletionSource incomplete = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly TimeProvider clock;
    private readonly Func<SessionRecording, CancellationToken, Dictionary<RecordingFormat, IRecordingFile>> preparePart;
    private readonly PartActivation? pending;

    // Resume opens handles during preparation. Only the ordered handoff can
    // authorize the file writer to truncate or write preambles.
    private sealed class PartActivation(Action<RecordingFailure> onCloseFailure, Func<bool> closeProtected)
    {
        internal bool CloseProtected => closeProtected();
        internal Action<RecordingFailure>? CloseFailure = onCloseFailure;
        internal void ReportCloseFailure(RecordingFailure failure) =>
            Interlocked.Exchange(ref CloseFailure, null)?.Invoke(failure);
        internal readonly TaskCompletionSource<bool> Decision = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal readonly TaskCompletionSource Ready = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal Func<Action<CancellationToken>?, CancellationToken, Task>? Commit;
        internal Action<CancellationToken>? Initialize;
        internal RecordingOverwrite? Overwrite;
        internal Action? Rejected;
    }
    private readonly RecordingDestination? destination;

    internal SessionRecording(RecordingFormat[] formats, TimeProvider clock, Func<RecordingFormat, IRecordingFile> open,
        ResourceQuota? payloadQuota = null, LogFileEncoding encoding = LogFileEncoding.Utf16LE)
        : this(1, formats, clock, (_, format) => open(format), payloadQuota, encoding) { }

    internal SessionRecording(RecordingFormat[] formats, TimeProvider clock, Func<int, RecordingFormat, IRecordingFile> open)
        : this(1, formats, clock, open) { }

    private SessionRecording(int part, RecordingFormat[] formats, TimeProvider clock,
        Func<int, RecordingFormat, IRecordingFile> open, ResourceQuota? payloadQuota = null,
        LogFileEncoding encoding = LogFileEncoding.Utf16LE)
        : this(part, clock, (owner, token) => owner.AcquireFiles(formats, format =>
        {
            token.ThrowIfCancellationRequested();
            return open(owner.PartNumber, format);
        }), default, payloadQuota: payloadQuota, convertToUtf8: Converts(encoding, formats)) { }

    private static bool Converts(LogFileEncoding encoding, RecordingFormat[] formats) =>
        encoding == LogFileEncoding.Utf8 && formats.Any(format => format != RecordingFormat.Raw);

    private SessionRecording(int part, TimeProvider clock,
        Func<SessionRecording, CancellationToken, Dictionary<RecordingFormat, IRecordingFile>> preparePart,
        CancellationToken activation, RecordingDestination? destination = null, PartActivation? pending = null,
        ResourceQuota? payloadQuota = null, bool convertToUtf8 = false)
    {
        this.payloadQuota = payloadQuota ?? ApplicationResources.LogPayload;
        this.convertToUtf8 = convertToUtf8;
        pendingBytes = convertToUtf8 ? Utf8WorkspaceBytes : 0;
        payloadReservation = this.payloadQuota.Reserve(pendingBytes);
        this.clock = clock;
        this.preparePart = preparePart;
        this.destination = destination;
        PartNumber = part;
        Dictionary<RecordingFormat, IRecordingFile> streams;
        this.pending = pending;
        try { streams = preparePart(this, activation); }
        catch
        {
            payloadReservation.Dispose();
            abandon.Dispose();
            throw;
        }
        writer = Task.Run(() => WriteAsync(streams));
    }

    private Dictionary<RecordingFormat, IRecordingFile> AcquireFiles(
        RecordingFormat[] formats, Func<RecordingFormat, IRecordingFile> open, Action? finishPreparation = null)
    {
        var streams = new Dictionary<RecordingFormat, IRecordingFile>();
        try
        {
            foreach (RecordingFormat format in formats) streams.Add(format, open(format));
            finishPreparation?.Invoke();
            return streams;
        }
        catch
        {
            // The preparation worker owns the handles until every close finishes.
            CloseFilesAsync(streams.Values).GetAwaiter().GetResult();
            throw;
        }
    }

    private static string FileExtension(RecordingFormat format) => format switch
    {
        RecordingFormat.Raw => ".raw.tttylog",
        RecordingFormat.Text => ".log",
        _ => ".term.tttylog",
    };

    public int PartNumber { get; }
    internal int PeakPendingItems { get; private set; }
    public Task Incomplete => incomplete.Task;
    public Task ActualRelease => writer;

    public void ProtectClose()
    {
        lock (gate) protectClose = true;
    }

    internal RecordingFailure? FailureDetail => Volatile.Read(ref failure);
    public string? Failure => FailureDetail?.Message;
    internal bool StartFailure => startFailure.Task.IsCompletedSuccessfully;
    internal Task<string> StartFailureReported => startFailure.Task;
    public static SessionRecording Open(string profilePath, ConnectionProfile profile, string? macroName = null,
        int part = 1, RecordingDestination? destination = null, TimeProvider? timeProvider = null,
        RecordingSettings? settings = null, CancellationToken token = default,
        Func<string, string, IEnumerable<string>>? enumerate = null,
        Func<LogAppendProblem, string>? describeAppend = null)
    {
        var encoding = profile.LogEncoding;
        var recording = settings ?? RecordingSettings.Resolve(profilePath, profile, macroName, reviewed: destination);
        destination = recording.Destination;
        string path = destination.Verify();

        var formats = new List<RecordingFormat>(3);
        if (profile.RecordRaw) formats.Add(RecordingFormat.Raw);
        if (profile.RecordText) formats.Add(RecordingFormat.Text);
        if (profile.RecordTerminal) formats.Add(RecordingFormat.Terminal);
        RecordingFormat[] selected = formats.ToArray();
        TimeProvider clock = timeProvider ?? TimeProvider.System;
        return new SessionRecording(part, clock, PreparePartAtDestination, token, destination, convertToUtf8: Converts(encoding, selected));

        Dictionary<RecordingFormat, IRecordingFile> PreparePartAtDestination(SessionRecording owner, CancellationToken activation)
        {
            activation.ThrowIfCancellationRequested();
            destination?.Verify();
            if (selected.Length == 0)
                return [];

            DateTime localTime = DateTime.SpecifyKind(clock.GetLocalNow().DateTime, DateTimeKind.Local);
            var expanded = recording.Template.Expand(profile.DisplayName, macroName, localTime);
            activation.ThrowIfCancellationRequested();
            Directory.CreateDirectory(path);
            if (expanded.Width == 0)
                return OpenFiles(Path.Combine(path, expanded.FileBase(0)), recording.Collision, activation, owner);

            BigInteger sequence = BigInteger.Max(expanded.Start,
                ExistingSequences(path, expanded, "*", activation, enumerate).DefaultIfEmpty(expanded.Start - 1).Max() + 1);
            for (;; sequence++)
            {
                activation.ThrowIfCancellationRequested();
                destination?.Verify();
                string digits = expanded.Digits(sequence);
                string stem = Path.Combine(path, expanded.FileBase(sequence));
                activation.ThrowIfCancellationRequested();
                using FileStream? reservation = TryReserveStem(stem);
                // A competing opener may have finished after the directory scan.
                if (reservation is null || ExistingSequences(path, expanded, digits, activation, enumerate, exact: true).Contains(sequence)) continue;
                activation.ThrowIfCancellationRequested();
                return OpenFiles(stem, LogCollisionPolicy.Error, activation, owner);
            }
        }

        Dictionary<RecordingFormat, IRecordingFile> OpenFiles(
            string stem, LogCollisionPolicy collision, CancellationToken activation, SessionRecording owner)
        {
            var pending = owner.pending;
            var mode = collision switch
            {
                LogCollisionPolicy.Error => FileMode.CreateNew,
                LogCollisionPolicy.Overwrite => FileMode.OpenOrCreate,
                LogCollisionPolicy.Append => FileMode.Append,
                _ => throw new InvalidDataException("Invalid log collision policy.")
            };
            List<FileStream>? toTruncate = collision == LogCollisionPolicy.Overwrite ? [] : null;
            List<RecordingFile> textual = [];
            return owner.AcquireFiles(selected, format =>
            {
                activation.ThrowIfCancellationRequested();
                destination?.Verify();
                activation.ThrowIfCancellationRequested();
                // A fresh serial must still use CreateNew, even when Append requires read access.
                bool appendText = recording.Collision == LogCollisionPolicy.Append && format != RecordingFormat.Raw;
                var openMode = appendText && mode == FileMode.Append ? FileMode.OpenOrCreate : mode;
                var access = appendText || pending is not null && toTruncate is not null ? FileAccess.ReadWrite : FileAccess.Write;
                string filePath = stem + FileExtension(format);
                FileStream stream;
                try
                {
                    stream = new FileStream(filePath, openMode, access, FileShare.Read,
                        bufferSize: 1, FileOptions.Asynchronous);
                }
                catch (Exception error) when (appendText && error is IOException or UnauthorizedAccessException)
                {
                    throw new LogAppendProblem(filePath, encoding, LogAppendFailure.Access).Error(describeAppend, error);
                }
                toTruncate?.Add(stream);
                RecordingFile file;
                try { file = new RecordingFile(stream); }
                catch { stream.Dispose(); throw; }
                if (format != RecordingFormat.Raw) textual.Add(file);
                return file;
            }, FinishPreparation);

            void FinishPreparation()
            {
                // Acquire all selected files before replacing any recorded content.
                destination?.Verify();
                activation.ThrowIfCancellationRequested();
                if (collision == LogCollisionPolicy.Append)
                    foreach (var file in textual) file.InspectAppend(encoding, activation, describeAppend);
                if (pending is null) Initialize(activation);
                else
                {
                    if (toTruncate is not null) pending.Overwrite = new(toTruncate.ToArray());
                    pending.Initialize = Initialize;
                }
            }

            void Initialize(CancellationToken stop)
            {
                if (toTruncate is not null)
                    for (int i = 0; i < toTruncate.Count; i++)
                    {
                        pending?.Overwrite?.Preserve(i, stop);
                        stop.ThrowIfCancellationRequested();
                        toTruncate[i].SetLength(0);
                    }
                stop.ThrowIfCancellationRequested();
                if (encoding == LogFileEncoding.Utf16LE)
                    foreach (var file in textual) file.PreparePreamble(stop);
            }
        }
    }

    private static IEnumerable<BigInteger> ExistingSequences(string directory, ExpandedRecordingName expanded,
        string digitsPattern, CancellationToken activation, Func<string, string, IEnumerable<string>>? enumerate,
        bool exact = false)
    {
        string prefix = expanded.Prefix;
        string suffix = expanded.Suffix;
        activation.ThrowIfCancellationRequested();
        string pattern = prefix + digitsPattern + suffix + ".*";
        using var entries = (enumerate?.Invoke(directory, pattern) ??
            Directory.EnumerateFiles(directory, pattern, RecordingFileSearch)).GetEnumerator();
        while (true)
        {
            activation.ThrowIfCancellationRequested();
            bool found = entries.MoveNext();
            activation.ThrowIfCancellationRequested();
            if (!found) yield break;
            ReadOnlySpan<char> name = Path.GetFileName(entries.Current);
            if (!name.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)) continue;
            foreach (string extension in FileExtensions)
            {
                int ending = suffix.Length + extension.Length;
                if (name.Length < prefix.Length + ending || !name.EndsWith(extension, StringComparison.OrdinalIgnoreCase) ||
                    !name[^ending..^extension.Length].Equals(suffix, StringComparison.OrdinalIgnoreCase)) continue;
                ReadOnlySpan<char> digits = name[prefix.Length..^ending];
                if (digits.Length >= expanded.Width &&
                    (!exact || digits.SequenceEqual(digitsPattern)) &&
                    digits.IndexOfAnyExceptInRange('0', '9') < 0 &&
                    BigInteger.TryParse(digits, NumberStyles.None, CultureInfo.InvariantCulture, out var sequence) &&
                    digits.SequenceEqual(expanded.Digits(sequence)))
                    yield return sequence;
                break;
            }
        }
    }

    private static FileStream? TryReserveStem(string stem)
    {
        // Reserve the stem on the destination filesystem, including for disjoint formats
        // and when different machines or path aliases refer to the same directory.
        try
        {
            return new FileStream(stem + ".reserve", FileMode.CreateNew, FileAccess.Write, FileShare.None,
                bufferSize: 1, FileOptions.DeleteOnClose);
        }
        catch (IOException error) when ((error.HResult & 0xffff) is 32 or 80 or 183 ||
            !OperatingSystem.IsWindows() && (error.HResult & 0xffff) == 17)
        {
            return null;
        }
    }

    public SessionRecording OpenPart(int part, CancellationToken token = default) =>
        new(part, clock, preparePart, token, destination, payloadQuota: payloadQuota, convertToUtf8: convertToUtf8);

    internal SessionRecording PrepareNextPart(int part, CancellationToken token, Action<RecordingFailure> onCloseFailure,
        Func<bool> closeProtected) =>
        new(part, clock, preparePart, token, destination, new PartActivation(onCloseFailure, closeProtected), payloadQuota, convertToUtf8);

    internal Task InitializeAsync(Func<Action<CancellationToken>?, CancellationToken, Task> commit, Action rejected)
    {
        pending!.Commit = commit;
        pending.Rejected = rejected;
        pending.Decision.SetResult(true);
        return pending.Ready.Task;
    }

    public void Enqueue(RecordingFormat format, byte[] payload) => Enqueue(format, payload, payload);

    internal void EnqueueRaw(ReadOnlySpan<byte> bytes) => Enqueue(RecordingFormat.Raw, bytes, null);

    private void Enqueue(RecordingFormat format, ReadOnlySpan<byte> payload, byte[]? owned)
    {
        if (payload.Length == 0) return;
        lock (gate)
        {
            if (stopped) return;
            if (payload.Length > ByteLimit - pendingBytes || pendingItems == ItemLimit)
            {
                Fail(RecordingFailure.QueueLimit);
                return;
            }

            long admitted = pendingBytes + payload.Length;
            try { payloadReservation.Resize(admitted); }
            catch (ResourceLimitException)
            {
                Fail(RecordingFailure.ApplicationLimit);
                return;
            }
            try
            {
                if (!queue.Writer.TryWrite(new(format, owned ?? payload.ToArray()))) return;
                // A queued flush covers only work that preceded it.
                flushRequestedForTail = false;
                pendingBytes += payload.Length;
                pendingItems++;
                PeakPendingItems = Math.Max(PeakPendingItems, pendingItems);
            }
            finally
            {
                if (pendingBytes != admitted) payloadReservation.Resize(pendingBytes);
            }
        }
    }

    public void FlushReceived()
    {
        lock (gate)
        {
            if (stopped || flushRequestedForTail) return;
            flushRequestedForTail = true;
            queue.Writer.TryWrite(new(default, null, Flush: true));
        }
    }

    public Task FinishAsync()
    {
        pending?.Decision.TrySetResult(false);
        lock (gate)
        {
            stopped = true;
            queue.Writer.TryComplete();
        }

        return writer;
    }

    public void MarkIncomplete(string message) => Fail(message);
    internal void MarkIncomplete(RecordingFailure failure) => Fail(failure);
    internal void MarkReceiveIncomplete(Exception error) => Fail(RecordingFailure.FromReceive(error));

    public bool Abandon()
    {
        lock (gate)
        {
            if (settled) return false;
            Fail("Recording cleanup was cancelled. Capture may be incomplete.");
            _ = abandon.CancelAsync();
        }
        return true;
    }

    private void Fail(string message, bool duringStart = false) => Fail(new RecordingFailure(message), duringStart);

    private void Fail(RecordingFailure detail, bool duringStart = false)
    {
        lock (gate)
        {
            if (duringStart) startFailure.TrySetResult(detail.Message);
            if (failure is null) Volatile.Write(ref failure, detail);
            stopped = true;
            queue.Writer.TryComplete();
            incomplete.TrySetResult();
        }
    }

    private ITimer WatchProgress(RecordingFailure detail, CancellationTokenSource? deadline = null, PartActivation? closing = null) =>
        clock.CreateTimer(_ =>
        {
            lock (gate)
            {
                // A partial open can be unwinding before the lifecycle has a writer to protect.
                if (protectClose || closing?.CloseProtected == true) return;
                Fail(detail);
            }
            closing?.ReportCloseFailure(detail);
            try { deadline?.Cancel(); }
            catch (ObjectDisposedException) { }
        }, null, TimeSpan.FromSeconds(10), Timeout.InfiniteTimeSpan);

    private static bool IsFileFailure(Exception error) =>
        error is IOException or UnauthorizedAccessException or OperationCanceledException or NotSupportedException;

    private async Task WriteAsync(Dictionary<RecordingFormat, IRecordingFile> streams)
    {
        byte[]? workspace = convertToUtf8 ? new byte[Utf8WorkspaceBytes] : null;
        var batches = streams.Keys.ToDictionary(format => format, _ => new WriteBatch());
        long lastDestinationCheck = clock.GetTimestamp();
        bool duringStart = false;
        try
        {
            if (pending is not null)
            {
                if (!await pending.Decision.Task.ConfigureAwait(false)) return;
                duringStart = true;
                destination?.Verify();
                abandon.Token.ThrowIfCancellationRequested();
                try
                {
                    using var overwrite = pending.Overwrite;
                    await pending.Commit!(pending.Initialize, abandon.Token).ConfigureAwait(false);
                    pending.CloseFailure = null; // The active writer now owns failure reporting.
                    overwrite?.Commit();
                }
                catch (TransportClosedException closed)
                {
                    // Any provisional replacement has been rolled back before rejection.
                    pending.Rejected!();
                    pending.Ready.TrySetException(closed);
                    return;
                }
                finally
                {
                    pending.Overwrite = null;
                    pending.Commit = null;
                    pending.Rejected = null;
                    pending.Initialize = null;
                }
                pending.Ready.SetResult();
                duringStart = false;
            }
            while (await queue.Reader.WaitToReadAsync(abandon.Token).ConfigureAwait(false))
            {
                bool flush = await StageBatchAsync(batches).ConfigureAwait(false);
                if (destination is not null && clock.GetElapsedTime(lastDestinationCheck) >= TimeSpan.FromSeconds(1))
                {
                    duringStart = batches.Values.Any(batch => batch.WrittenBytes == 0 && batch.Buffers.Count != 0);
                    destination.Verify();
                    lastDestinationCheck = clock.GetTimestamp();
                    duringStart = false;
                }
                foreach (var (format, batch) in batches)
                {
                    if (batch.Buffers.Count == 0) continue;
                    foreach (var payload in batch.Buffers)
                    {
                        ReadOnlyMemory<byte> output = payload;
                        if (workspace is not null && format != RecordingFormat.Raw)
                        {
                            int written = StrictUtf8.GetBytes(MemoryMarshal.Cast<byte, char>(payload.Span), workspace);
                            output = workspace.AsMemory(0, written);
                        }
                        await WritePayloadAsync(streams[format], output, batch.WrittenBytes).ConfigureAwait(false);
                        batch.WrittenBytes += output.Length;
                    }
                    lock (gate)
                    {
                        pendingBytes -= batch.Bytes;
                        pendingItems -= batch.Buffers.Count;
                        batch.Dirty = true;
                        batch.Bytes = 0;
                        batch.Buffers.Clear();
                        payloadReservation.Resize(pendingBytes);
                    }
                }
                if (flush) await FlushAsync(streams, batches).ConfigureAwait(false);
            }

            await FlushAsync(streams, batches).ConfigureAwait(false);
        }
        catch (Exception exception) when (IsFileFailure(exception) || pending is { Ready.Task.IsCompleted: false })
        {
            Fail(exception.Message, duringStart && !abandon.IsCancellationRequested);
            pending?.Ready.TrySetException(exception);
            while (queue.Reader.TryRead(out _)) { }
        }
        finally
        {
            await CloseFilesAsync(streams.Values).ConfigureAwait(false);
            workspace = null;
            payloadReservation.Dispose();
            lock (gate) settled = true;
        }
    }

    private async Task CloseFilesAsync(IEnumerable<IRecordingFile> files)
    {
        foreach (var file in files)
        {
            await using var timeout = WatchProgress(RecordingFailure.CloseTimeout, closing: pending);
            try { await file.DisposeAsync().ConfigureAwait(false); }
            catch (Exception error) when (IsFileFailure(error))
            {
                var detail = new RecordingFailure(error.Message);
                Fail(detail);
                pending?.ReportCloseFailure(detail);
            }
        }
    }

    internal const string CloseTimedOut = "Recording file close timed out.";
    internal const string WriteTimedOut = "Recording write timed out.";

    private async Task WritePayloadAsync(IRecordingFile file, ReadOnlyMemory<byte> payload, long offset)
    {
        bool first = offset == 0;
        long start = clock.GetTimestamp();
        using var admission = CancellationTokenSource.CreateLinkedTokenSource(abandon.Token);
        using var writeStop = new CancellationTokenSource();
        var write = new RecordingWrite(admission.Token);
        bool stopping = false, stoppedBeforeIssue = false;
        void StopWrite(bool discard)
        {
            Action? withdraw;
            lock (gate)
            {
                if (stopping || (!discard && protectClose)) return;
                admission.Cancel();
                var state = write.Snapshot(out withdraw);
                if (!discard && state == RecordingWriteState.Completed) return;
                stopping = true;
                stoppedBeforeIssue = state == RecordingWriteState.Unissued;
                if (!discard) Fail(RecordingFailure.WriteTimeout, first && state == RecordingWriteState.Pending);
            }
            try { withdraw?.Invoke(); }
            finally { writeStop.Cancel(); }
        }

        var timer = clock.CreateTimer(_ => StopWrite(discard: false), null, TimeSpan.FromSeconds(10), Timeout.InfiniteTimeSpan);
        var discardRegistration = abandon.Token.Register(() => StopWrite(discard: true));
        bool ownsSlot = false;
        try
        {
            try { await ApplicationResources.LogIo.WaitAsync(admission.Token).ConfigureAwait(false); }
            catch (OperationCanceledException) when (!abandon.IsCancellationRequested) { throw new IOException(WriteTimedOut); }
            ownsSlot = true;
            lock (gate)
            {
                abandon.Token.ThrowIfCancellationRequested();
                if (!protectClose && clock.GetElapsedTime(start) >= TimeSpan.FromSeconds(10))
                {
                    Fail(RecordingFailure.WriteTimeout);
                    throw new IOException(WriteTimedOut);
                }
                admission.Token.ThrowIfCancellationRequested();
            }
            try
            {
                await file.WriteAsync(write, payload, offset, writeStop.Token).ConfigureAwait(false);
            }
            catch (Exception error) when (IsFileFailure(error))
            {
                lock (gate)
                {
                    if (!stoppedBeforeIssue && !abandon.IsCancellationRequested)
                        Fail(error.Message, first && write.State != RecordingWriteState.Unissued);
                }
                throw;
            }
            writeStop.Token.ThrowIfCancellationRequested();
            lock (gate)
            {
                abandon.Token.ThrowIfCancellationRequested();
                if (stoppedBeforeIssue) throw new IOException(WriteTimedOut);
            }
        }
        finally
        {
            try
            {
                await timer.DisposeAsync().ConfigureAwait(false);
                await discardRegistration.DisposeAsync().ConfigureAwait(false);
            }
            finally { if (ownsSlot) ApplicationResources.LogIo.Release(); }
        }
    }

    private async Task FlushAsync(Dictionary<RecordingFormat, IRecordingFile> streams,
        Dictionary<RecordingFormat, WriteBatch> batches)
    {
        foreach (var (format, stream) in streams)
        {
            var batch = batches[format];
            if (!batch.Dirty) continue;
            abandon.Token.ThrowIfCancellationRequested();
            using var flushDeadline = CancellationTokenSource.CreateLinkedTokenSource(abandon.Token);
            await using var flushTimeout = WatchProgress(RecordingFailure.FlushTimeout, flushDeadline);
            await ApplicationResources.LogIo.WaitAsync(flushDeadline.Token).ConfigureAwait(false);
            try
            {
                await stream.FlushAsync(flushDeadline.Token).ConfigureAwait(false);
                batch.Dirty = false;
            }
            finally { ApplicationResources.LogIo.Release(); }
        }
    }

    private async Task<bool> StageBatchAsync(Dictionary<RecordingFormat, WriteBatch> batches)
    {
        using var interval = new CancellationTokenSource(TimeSpan.FromSeconds(1), clock);
        using var window = CancellationTokenSource.CreateLinkedTokenSource(abandon.Token, interval.Token);
        int bytes = 0, items = 0;
        try
        {
            do
            {
                while (!window.IsCancellationRequested && queue.Reader.TryRead(out var next))
                {
                    if (next.Flush) return true;
                    byte[] payload = next.Payload!;
                    WriteBatch batch = batches[next.Format];
                    batch.Buffers.Add(payload);
                    batch.Bytes += payload.Length;
                    bytes += payload.Length;
                    if (++items >= BatchItems || bytes >= BatchBytes) return false;
                }
            } while (await queue.Reader.WaitToReadAsync(window.Token).ConfigureAwait(false));
        }
        catch (OperationCanceledException) when (!abandon.IsCancellationRequested) { }
        return false;
    }

    private sealed class WriteBatch
    {
        public List<ReadOnlyMemory<byte>> Buffers { get; } = [];
        public int Bytes { get; set; }
        public long WrittenBytes { get; set; }
        public bool Dirty { get; set; } = true;
    }

    internal sealed class RecordingFile(FileStream stream, WindowsRecordingIo? io = null) : IRecordingFile
    {
        // Append opens at EOF with exclusive write access. Each writer tracks progress from its own part's start.
        private long partStart = stream.Position;
        private readonly SafeFileHandle handle = stream.SafeFileHandle;
        private readonly WindowsRecordingIo? windows = io ?? (OperatingSystem.IsWindows() ? new() : null);

        public void InspectAppend(LogFileEncoding encoding, CancellationToken token, Func<LogAppendProblem, string>? describe) =>
            partStart = LogAppend.Inspect(stream, encoding, token, describe);

        public void PreparePreamble(CancellationToken stop)
        {
            if (stream.Length != 0) return;
            stop.ThrowIfCancellationRequested();
            stream.Write([0xff, 0xfe]);
            partStart = stream.Position;
        }
        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token) =>
            windows is not null ? windows.WriteAsync(handle, write, payload, partStart + offset, token) :
                write.Submit(() => RandomAccess.WriteAsync(handle, payload, partStart + offset, token));

        public ValueTask FlushAsync(CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            RandomAccess.FlushToDisk(handle);
            return ValueTask.CompletedTask;
        }

        public async ValueTask DisposeAsync()
        {
            try { windows?.Dispose(); }
            finally { await stream.DisposeAsync().ConfigureAwait(false); }
        }
    }
}

internal interface IRecordingFile : IAsyncDisposable
{
    ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token);
    ValueTask FlushAsync(CancellationToken token);
}
