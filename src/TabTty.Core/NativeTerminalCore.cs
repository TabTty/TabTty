using System.Buffers.Binary;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace TabTty.Core;

internal class NativeTerminalExecutionException(Exception? cause,
    string message = NativeTerminalExecutionException.ExecutionFailed) : IOException(message, cause)
{
    internal const string ExecutionFailed = "The admitted terminal operation failed during execution.";
}

internal sealed class ReceiveConverterInitializationException()
    : NativeTerminalExecutionException(null, Description)
{
    internal const string Description = "The Windows ICU receive converter could not be initialized. Capture is incomplete.";
}

internal static class NativeTerminalCoreDiagnostics
{
    public static long FedBytes, EchoBytes, FeedBatches, SnapshotExports, UnsupportedErrors, MacroObservations;
    public static long CreatedModels, ClosedModels;
    public static long NativePreflightElapsedTicks;
    public static long CompactSnapshotRows, MaterializedCellRows, MaterializedCells;
    public static long NativeFeedElapsedTicks, NativeSnapshotElapsedTicks, SnapshotMaterializationElapsedTicks, SnapshotMaterializationCount;
    public static long LiveBytes => checked((long)NativeTerminalCore.Native.LiveBytes());
    public static long PeakBytes => checked((long)NativeTerminalCore.Native.PeakBytes());
    public static long LiveModels => checked((long)NativeTerminalCore.Native.LiveModels());
}

// Positive native statuses are rejections and retain their exception detail.
internal enum RecordingEnd { Inactive = -1, Applied = 0 }

internal delegate void RawReceiver(int owner, ReadOnlySpan<byte> bytes);

internal readonly struct RecordingSinks
{
    public Action<byte[]>? Text { get; init; }
    public Action<byte[]>? Terminal { get; init; }
}

internal sealed unsafe partial class NativeTerminalCore : IDisposable
{
    private const uint NormalReflowed = 1, AlternateClipped = 2, AlternateActive = 128;
    internal Action<TerminalReceiveEvent>? ReceiveObserver { get; set; }
    internal Action<RecordingFailure>? RecordingRefused { get; set; }
    private readonly CoreHandle handle;
    private readonly ResourceQuota quota;
    private readonly ResourceReservation memory;
    // Element IDs are local to this terminal. A snapshot can outlive the core.
    private readonly object terminalIdentity = new();
    private readonly WeakReference<TerminalSnapshot?> cachedSnapshot = new(null);
    private readonly WeakReference<TerminalSnapshot.DisplayLayout?> layout = new(null);
    private readonly WeakReference<TerminalSnapshot.ReflowPath?> path = new(null);
    private int currentWidth;
    private bool pendingAlternateClip;
    private TerminalSnapshot.AlternateClip? alternateClip;
    private PendingReflow? pendingReflow;
    private bool disposed, completed;
    // One source preview, its fixed parameter buffer and bounded parser stack.
    private const int PreviewWorkspaceBytes = 16 * 1024;
    private volatile bool bracketedPaste;
    internal bool BracketedPaste => bracketedPaste;
    internal bool ApplicationCursorKeys { get; private set; }
    internal bool ApplicationKeypad { get; private set; }
    internal TerminalMouseMode MouseMode { get; private set; }
    internal long LayoutEpoch { get; private set; }

    internal static (int Length, int Graphemes, int LineBreaks) AnalyzePastePage(ReadOnlySpan<char> text, ref uint context)
    {
        uint* output = stackalloc uint[4];
        fixed (char* input = text)
        {
            int result = Native.AnalyzePastePage(input, (uint)text.Length, context, output);
            if (result == 1)
                throw new ArgumentException("Paste contains invalid Unicode or a disallowed control character.", nameof(text));
            Check(result, "paste analysis");
        }
        if (output[0] == 0 || output[0] > text.Length)
            throw new InvalidDataException("The native paste analysis returned invalid page bounds.");
        context = output[3];
        return (checked((int)output[0]), checked((int)output[1]), checked((int)output[2]));
    }

    internal static (int Length, int Completed, int Delay) NextPasteChunk(ReadOnlySpan<char> text,
        int characterDelay, int lineDelay, ref uint context)
    {
        uint* output = stackalloc uint[4];
        fixed (char* input = text)
        {
            Check(Native.PasteChunk(input, (uint)text.Length, context, checked((uint)characterDelay),
                checked((uint)lineDelay), output), "paste chunk");
        }
        if (output[0] == 0 || output[0] > text.Length)
            throw new InvalidDataException("The native input plan returned invalid chunk bounds.");
        context = output[3];
        return (checked((int)output[0]), checked((int)output[1]), checked((int)output[2]));
    }

    internal static bool HasDrawingMark(Rune scalar) => Native.DrawingMark((uint)scalar.Value) != 0;

    internal static int NextGraphemeLength(ReadOnlySpan<char> text)
    {
        fixed (char* input = text)
        {
            int result = Native.NextGrapheme(input, (uint)text.Length, out uint length);
            if (result == 1) throw new ArgumentException("Invalid Unicode text.", nameof(text));
            Check(result, "grapheme boundary");
            return checked((int)length);
        }
    }

    private static int CheckInputSize(int status, uint bytes, string operation)
    {
        if (status == 1) throw SessionProtocolErrors.EncodingFailure(SessionProtocolError.TerminalInputEncoding);
        if (status == 2) throw new TerminalInputSizeException("text");
        Check(status, operation);
        return checked((int)bytes);
    }

    internal static int CheckUtf8Input(ReadOnlySpan<char> text)
    {
        fixed (char* input = text)
        {
            int result = Native.EncodeUtf8(input, checked((uint)text.Length), null, 0, out uint bytes);
            return CheckInputSize(result, bytes, "UTF-8 input preflight");
        }
    }

    internal static byte[] PrepareUtf8Input(ReadOnlySpan<char> text, int size)
    {
        if (size == 0) return [];
        var result = new byte[size];
        fixed (char* input = text)
        fixed (byte* output = result)
        {
            Check(Native.EncodeUtf8(input, checked((uint)text.Length), output, checked((uint)size), out uint written), "UTF-8 input");
            if (written != size) throw new InvalidDataException("Terminal input did not match its prepared length.");
        }
        return result;
    }

    internal static int CheckLegacyInput(uint page, ReadOnlySpan<char> text, bool shiftKana)
    {
        fixed (char* input = text)
        {
            int result = Native.EncodeLegacy(page, input, checked((uint)text.Length), KanaFlags(shiftKana),
                null, 0, out uint size);
            return CheckInputSize(result, size, "legacy input preflight");
        }
    }

    internal static byte[] PrepareLegacyInput(uint page, ReadOnlySpan<char> text, bool shiftKana, int length)
    {
        if (length == 0) return [];
        var result = new byte[length];
        fixed (char* input = text)
        fixed (byte* output = result)
        {
            Check(Native.EncodeLegacy(page, input, checked((uint)text.Length), KanaFlags(shiftKana),
                output, checked((uint)length), out uint size), "legacy input");
            if (size != length)
                throw new InvalidDataException("Terminal input did not match its prepared length.");
        }
        return result;
    }

    internal static (byte[] Payload, byte[] Echo) InputText(string text, byte[] encoded, bool alt, bool utf8)
    {
        if (encoded.Length == 0 || (utf8 && !alt)) return (encoded, encoded);
        var payload = alt ? new byte[encoded.Length + 1] : encoded;
        var echo = utf8 ? encoded : new byte[Encoding.UTF8.GetByteCount(text)];
        fixed (char* input = text)
        fixed (byte* bytes = encoded)
        fixed (byte* wire = payload)
        fixed (byte* local = echo)
            CheckTransmit(Native.InputText(input, (uint)text.Length, bytes, (uint)encoded.Length, alt ? 1U : 0U,
                wire, local, (uint)echo.Length), "terminal text and echo");
        return (payload, echo);
    }

    internal readonly record struct InputProgress(int EchoBytes, int NextBoundary, bool Reusable, byte[] Reset);

    [Flags]
    internal enum InputFlags : uint
    {
        None = 0, Alt = 1, Key = 2, ShiftKana = 8, JoinCrLf = 16, Failed = 32, BreakRefused = 64
    }

    private static InputFlags KanaFlags(bool shiftKana) => shiftKana ? InputFlags.ShiftKana : InputFlags.None;

    internal static InputProgress ResolveInput(uint page, ReadOnlySpan<char> source, byte[] payload,
        bool shiftKana, bool alt, int confirmed, int pending = 0, int echoBytes = 0, bool key = false,
        Exception? failure = null)
    {
        if (payload.Length == 0) return new(0, 0, true, []);
        var flags = InputFlags.JoinCrLf | (alt ? InputFlags.Alt : 0) | (key ? InputFlags.Key : 0)
            | KanaFlags(shiftKana);
        flags |= failure switch { null => InputFlags.None, SerialBreakInProgressException => InputFlags.BreakRefused, _ => InputFlags.Failed };
        int* result = stackalloc int[4];
        byte* reset = stackalloc byte[MaxTransmitClosureBytes];
        fixed (char* input = source)
        fixed (byte* bytes = payload)
            CheckTransmit(Native.InputProgress(page, input, source.Length, flags, bytes, payload.Length,
                confirmed, pending, echoBytes, result, reset), "confirmed input");
        return new(result[0], result[1], result[2] != 0, new ReadOnlySpan<byte>(reset, result[3]).ToArray());
    }

    internal static (byte[] Payload, byte[] Echo) InputKey(TerminalInput input, string enter, string backspace,
        bool applicationCursor, bool applicationKeypad)
    {
        uint code = input.Kind == TerminalInputKind.Control
            ? input.Text is [var letter] ? letter : throw new ArgumentOutOfRangeException(nameof(input))
            : (uint)input.Key;
        uint modes = (applicationCursor ? 1U : 0) | (applicationKeypad ? 2U : 0);
        byte* payload = stackalloc byte[32];
        byte* echo = stackalloc byte[32];
        uint* lengths = stackalloc uint[2];
        if (Native.InputKey((uint)input.Kind, code, (uint)input.Modifiers, modes,
            enter switch { "cr" => 0U, "lf" => 1U, _ => 2U }, backspace == "bs" ? 0U : 1U,
            payload, echo, lengths) != 0) throw new ArgumentOutOfRangeException(nameof(input));
        return (new ReadOnlySpan<byte>(payload, (int)lengths[0]).ToArray(),
            new ReadOnlySpan<byte>(echo, (int)lengths[1]).ToArray());
    }

    internal static int TransmitBoundaries(uint page, ReadOnlySpan<char> text, ReadOnlySpan<byte> encoded,
        bool shiftKana, Span<int> bytes, Span<int> source)
    {
        if (text.IsEmpty) return 0;
        if (source.Length != bytes.Length) throw new ArgumentException("Mismatched boundary buffers.");
        fixed (char* input = text)
        fixed (byte* prepared = encoded)
        fixed (int* byteEnds = bytes, sourceEnds = source)
        {
            var flags = InputFlags.JoinCrLf | KanaFlags(shiftKana);
            CheckTransmit(Native.TransmitBoundaries(page, input, (uint)text.Length, flags, prepared, (uint)encoded.Length,
                byteEnds, sourceEnds, (uint)bytes.Length, out uint count), "transmit boundaries");
            return checked((int)count);
        }
    }

    internal const int MaxTransmitClosureBytes = 16;

    internal static byte[] TransmitClosure(uint page, ReadOnlySpan<char> text, ReadOnlySpan<byte> submitted, bool shiftKana)
    {
        Span<byte> suffix = stackalloc byte[MaxTransmitClosureBytes];
        int count = TransmitClosure(page, text, submitted, shiftKana, suffix);
        return suffix[..count].ToArray();
    }

    internal static int TransmitClosure(uint page, ReadOnlySpan<char> text, ReadOnlySpan<byte> submitted,
        bool shiftKana, Span<byte> suffix)
    {
        fixed (char* input = text)
        fixed (byte* prefix = submitted, output = suffix)
        {
            // The ABI requires a non-null output pointer even at zero capacity.
            byte unused = 0;
            CheckTransmit(Native.TransmitClosure(page, input, (uint)text.Length, KanaFlags(shiftKana),
                prefix, (uint)submitted.Length, suffix.IsEmpty ? &unused : output, (uint)suffix.Length,
                out uint count), "transmit closure");
            return checked((int)count);
        }
    }

    internal static TerminalMouseMode DecodeMouseMode(uint tracking, int generation) =>
        new((int)(tracking & 0x7FFF_FFFF), (tracking & 0x8000_0000) != 0, generation);

    internal static TerminalMouseReport EncodeMouse(TerminalMouseInput input, TerminalMouseMode mode, int columns, int rows,
        TerminalMouseInput? previous)
    {
        byte* output = stackalloc byte[32];
        int* result = stackalloc int[3];
        var request = new MouseInput
        {
            Button = input.Button, Column = input.Column, Row = input.Row, Generation = input.Generation,
            Flags = (uint)input.Modifiers | (input.Release ? 8U : 0U) | (input.Motion ? 16U : 0U),
            FallbackColumn = previous?.Column ?? -1, FallbackRow = previous?.Row ?? -1,
        };
        uint tracking = (uint)mode.Tracking | (mode.SgrCoordinates ? 0x8000_0000U : 0U);
        Check(Native.EncodeMouse(&request, tracking, mode.Generation, columns, rows, output, result), "mouse encoding");
        return new(new ReadOnlySpan<byte>(output, result[0]).ToArray(), input with { Column = result[1], Row = result[2] });
    }

    internal static string DecodeLegacyComponent(uint page, ReadOnlySpan<byte> bytes)
    {
        // The supported legacy codecs produce at most one UTF-16 unit per byte.
        Span<char> name = bytes.Length <= 256 ? stackalloc char[bytes.Length] : new char[bytes.Length];
        fixed (byte* input = bytes)
        fixed (char* output = name)
        {
            int status = Native.DecodeLegacyComponent(page, input, (uint)bytes.Length, output, (uint)name.Length,
                out uint written);
            if (status == 1) throw new DecoderFallbackException();
            Check(status, "SFTP filename decoding");
            return new string(name[..checked((int)written)]);
        }
    }

    internal static void VerifyLayout()
    {
        if (sizeof(EffectsView) != 72 || sizeof(ReceivePlan) != 16 || sizeof(CellView) != 40 || sizeof(RowView) != 96 ||
            sizeof(FormatView) != 24 || sizeof(TerminalSnapshot.GlyphRun) != 16 ||
            sizeof(SnapshotView) != 80 || sizeof(TerminalSnapshot.ReflowOrigin) != 40 ||
            sizeof(TerminalSnapshot.ReflowChange) != 64 || sizeof(TerminalTextPosition) != 12 || sizeof(RangeView) != 88 ||
            sizeof(MouseInput) != 28 || sizeof(ScreenStateView) != 48 || sizeof(ScreenRowView) != 56 ||
            sizeof(NativeSftp.Session) != 208 || sizeof(NativeSftp.Step) != 20 || sizeof(NativeSftpReply.View) != 40 ||
            sizeof(NativeSftpRequest.Parameters) != 40 || sizeof(NativeSftpRequest.Plan) != 12 ||
            sizeof(NativeSshMux.Channels) != 36 || sizeof(SshAuthProgress.State) != 36 ||
            sizeof(SshSendProgress.Counts) != 20 || sizeof(SshSendProgress.Cursor) != 40 ||
            Marshal.OffsetOf<SshSendProgress.Cursor>(nameof(SshSendProgress.Cursor.Generation)) != 24 ||
            sizeof(SshSessionWire.AuthDriver) != 76)
            throw new TerminalEngineException();
    }

    internal NativeTerminalCore(int columns, int rows, int retainedRows, int ambiguousWidth, ResourceQuota quota,
        uint receivePage = 0, bool receiveSevenBitKana = false)
    {
        this.quota = quota;
        currentWidth = columns;
        // Admission precedes native allocation; unused temporary allowance is released
        // after each operation while the native engine keeps its own hard byte limit.
        Check(Native.CreateRequired(columns, rows, retainedRows, ambiguousWidth, receivePage, out ulong required), "creation preflight");
        memory = quota.Reserve(checked((long)required));
        CoreHandle? owned = null;
        try
        {
            Check(Native.Create(columns, rows, retainedRows, ambiguousWidth, receivePage, receiveSevenBitKana ? 1U : 0U,
                required, out nint created), "create");
            if (created == 0) throw new InvalidOperationException("Native terminal returned an empty handle.");
            handle = owned = new CoreHandle(created);
            Interlocked.Increment(ref NativeTerminalCoreDiagnostics.CreatedModels);
            ReconcileMemoryCharge();
        }
        catch
        {
            owned?.Dispose();
            memory.Dispose();
            throw;
        }
    }

    internal void SetRecordingThreshold(ulong cells) => Check(Native.SetTerminalThreshold(handle, cells), "set recording threshold");

    internal bool TryFeed(uint source, ReadOnlySpan<byte> payload, uint flags,
        RecordingSinks sinks, CancellationToken token = default,
        Action<byte[]>? replySink = null, int pendingReplies = 0, Action? bell = null, ResourceReservation? prepaid = null)
    {
        ObjectDisposedException.ThrowIf(disposed, this);
        if (completed && source != 2) throw new InvalidOperationException("Terminal reception has ended.");
        if (payload.IsEmpty) return true;
        if (!TryRunEffects(0, source, payload, flags | (checked((uint)pendingReplies) << 8),
            sinks, token, replySink, bell, prepaid)) return false;
        Interlocked.Increment(ref NativeTerminalCoreDiagnostics.FeedBatches);
        if (source == 2) Interlocked.Add(ref NativeTerminalCoreDiagnostics.EchoBytes, payload.Length);
        else Interlocked.Add(ref NativeTerminalCoreDiagnostics.FedBytes, payload.Length);
        return true;
    }

    internal ResourceReservation ReserveEcho(ReadOnlySpan<byte> payload, uint flags, int pendingReplies)
    {
        ObjectDisposedException.ThrowIf(disposed, this);
        var reservation = quota.Reserve(PreviewWorkspaceBytes + payload.Length);
        try
        {
            if (ReceiveObserver is not null) flags |= 4;
            if (!TryPrepare(0, 2, payload, flags | (checked((uint)pendingReplies) << 8)))
                throw new ResourceLimitException();
            long used = checked((long)Native.QuotaBytes(handle));
            using var growth = memory.Separate(checked(memory.Size - used));
            Check(Native.SetLimit(handle, checked((ulong)used)), "echo preflight release");
            reservation.Absorb(growth);
            return reservation;
        }
        catch { reservation.Dispose(); throw; }
    }

    internal const uint TerminalRecording = 1, TextRecording = 2, RawRecording = 8;

    internal void BeginPart(uint formats, int interval)
    {
        Check(Native.BeginPart(handle, formats, checked((uint)interval)), "begin recording part");
        ReconcileMemoryCharge();
    }

    internal RawReceiver? RawSink { get; set; }

    [StructLayout(LayoutKind.Sequential)]
    internal struct ReceivePlan { public ulong DisplayBytes; public uint RawInterval; }

    private bool PrepareReceive(uint source, ReadOnlySpan<byte> input, uint flags, bool workspace)
    {
        var sink = RawSink;
        long started = Stopwatch.GetTimestamp();
        int status;
        ReceivePlan plan;
        // In-place Raw delivery borrows the input for this synchronous call.
        // The writer admits its own copy even when display workspace is unavailable.
        fixed (byte* data = input)
            status = Native.ReceivePlan(handle, source, data,
                (uint)input.Length, flags, sink is null ? null : data, workspace ? 1U : 0U, out plan);
        Interlocked.Add(ref NativeTerminalCoreDiagnostics.NativePreflightElapsedTicks, Stopwatch.GetTimestamp() - started);
        if (plan.RawInterval != 0) sink!(checked((int)plan.RawInterval), input);
        return AdmitMemory(status, plan.DisplayBytes);
    }

    internal RecordingEnd EndPart(uint formats, int owner, int epoch, bool abort, RecordingSinks sinks)
    {
        uint part = checked((uint)owner);
        uint cutoff = checked((uint)epoch);
        try
        {
            if (!abort && (formats & (TerminalRecording | TextRecording)) != 0)
            {
                long started = Stopwatch.GetTimestamp();
                int status = Native.PartEndRequired(handle, formats, part, out ulong required);
                Interlocked.Add(ref NativeTerminalCoreDiagnostics.NativePreflightElapsedTicks, Stopwatch.GetTimestamp() - started);
                if (status == (int)RecordingEnd.Inactive) return RecordingEnd.Inactive;
                if (!AdmitMemory(status, required)) throw new ResourceLimitException();
            }
            int result = Native.EndPart(handle, formats, part, cutoff, abort ? 1U : 0U, out var effects);
            if (result == (int)RecordingEnd.Inactive) return RecordingEnd.Inactive;
            Check(result, "end recording");
            PublishEffects(effects, abort ? default : sinks, null, null);
            return RecordingEnd.Applied;
        }
        finally { ReconcileMemoryCharge(); }
    }

    internal bool TryComplete(uint flags, RecordingSinks sinks)
    {
        ObjectDisposedException.ThrowIf(disposed, this);
        if (completed) return true;
        if (!TryRunEffects(1, 0, [], flags, sinks)) return false;
        completed = true;
        return true;
    }

    private bool TryRunEffects(uint operation, uint source, ReadOnlySpan<byte> payload, uint flags,
        RecordingSinks sinks, CancellationToken token = default,
        Action<byte[]>? replySink = null, Action? bell = null, ResourceReservation? prepaid = null)
    {
        if (ReceiveObserver is not null) flags |= 4;
        if (payload.Length > 1024 * 1024) return false;
        ResourceReservation workspace;
        int workspaceBytes = PreviewWorkspaceBytes + payload.Length;
        bool receiving = operation == 0 && source != 2;
        try
        {
            workspace = prepaid is not null && prepaid.Size >= workspaceBytes
                ? prepaid.Separate(workspaceBytes) : quota.Reserve(workspaceBytes);
        }
        catch (ResourceLimitException)
        {
            if (receiving && RawSink is not null) PrepareReceive(source, payload, flags, false);
            return false;
        }
        using (workspace)
        {
            Span<byte> input = payload.Length <= 1024 ? stackalloc byte[payload.Length] : new byte[payload.Length];
            payload.CopyTo(input);
            if (prepaid is { Size: > 0 }) memory.Absorb(prepaid);
            try
            {
                try
                {
                    if (receiving)
                    {
                        if (!PrepareReceive(source, input, flags, true)) return false;
                    }
                    else if (!TryPrepare(operation, source, input, flags)) return false;
                    token.ThrowIfCancellationRequested();
                    EffectsView effects;
                    if (operation == 0)
                    {
                        long started = Stopwatch.GetTimestamp();
                        fixed (byte* bytes = input)
                            Check(Native.Feed(handle, source, bytes, checked((uint)input.Length), flags, out effects), "receive");
                        Interlocked.Add(ref NativeTerminalCoreDiagnostics.NativeFeedElapsedTicks, Stopwatch.GetTimestamp() - started);
                    }
                    else Check(Native.Complete(handle, flags, out effects), "complete receive");
                    PublishEffects(effects, sinks, replySink, bell);
                    return true;
                }
                finally { ReconcileMemoryCharge(); }
            }
            catch (Exception exception) when (exception is InvalidDataException or InvalidOperationException or OverflowException)
            {
                throw new NativeTerminalExecutionException(exception);
            }
        }
    }

    private unsafe delegate int ReadBoundaries<T>(CoreHandle handle, T* buffer, uint capacity, out uint count)
        where T : unmanaged;

    private TResult? CaptureBoundaries<T, TResult>(ReadBoundaries<T> read,
        Func<T[], ResourceReservation, TResult> create)
        where T : unmanaged where TResult : class
    {
        Check(read(handle, null, 0, out uint count), "reflow boundary count");
        if (count == 0) return null;
        var charge = quota.Reserve(192L + (long)count * sizeof(T));
        try
        {
            var entries = new T[count];
            fixed (T* buffer = entries)
                Check(read(handle, buffer, count, out _), "reflow boundaries");
            return create(entries, charge);
        }
        catch
        {
            charge.Dispose();
            throw;
        }
    }

    private TerminalSnapshot.ReflowOrigins? CaptureOrigins(bool joinsOnly = false) =>
        CaptureBoundaries<TerminalSnapshot.ReflowOrigin, TerminalSnapshot.ReflowOrigins>(
            joinsOnly ? Native.ReflowJoins : Native.ReflowOrigins, static (entries, charge) =>
            {
                Array.Sort(entries);
                return new(entries, charge);
            });

    private TerminalSnapshot.BoundaryChanges? CaptureChanges()
    {
        var edits = CaptureBoundaries<TerminalSnapshot.ReflowChange, TerminalSnapshot.BoundaryChanges>(
            Native.ReflowChanges, static (entries, charge) => new(entries, charge));
        try
        {
            var joins = CaptureOrigins(joinsOnly: true);
            if (joins == null) return edits;
            if (edits == null) edits = new([], joins.Memory);
            else edits.Memory.Absorb(joins.Memory);
            edits.Joins = joins;
            return edits;
        }
        catch
        {
            edits?.Memory.Dispose();
            throw;
        }
    }

    // Alternate resizes leave the normal page untouched until it is restored.
    // Keep one reservation for that page, even across several alternate widths.
    internal sealed class PendingReflow : IDisposable
    {
        private readonly int sourceWidth;
        private readonly TerminalSnapshot.DisplayLayout? prior;
        private readonly TerminalSnapshot.ReflowPath tail;
        private TerminalSnapshot.ReflowOrigins? origins;
        private TerminalSnapshot.BoundaryChanges? changes;

        private PendingReflow(int width, TerminalSnapshot.DisplayLayout? prior,
            TerminalSnapshot.ReflowPath? tail)
        {
            sourceWidth = width;
            this.prior = prior;
            this.tail = tail ?? new();
        }

        internal static PendingReflow? Prepare(NativeTerminalCore owner, int columns)
        {
            if (owner.currentWidth == columns || owner.pendingReflow != null) return null;
            owner.layout.TryGetTarget(out var prior);
            owner.path.TryGetTarget(out var tail);
            if (prior == null && tail == null) return null;

            var pending = new PendingReflow(owner.currentWidth, prior, tail);
            try
            {
                if (prior != null) pending.origins = owner.CaptureOrigins();
                if (tail != null) pending.changes = owner.CaptureChanges();
                return pending;
            }
            catch
            {
                pending.Dispose();
                throw;
            }
        }

        internal bool Complete(NativeTerminalCore owner, EffectsView effects)
        {
            if ((effects.ModeFlags & NormalReflowed) == 0)
                return (effects.ModeFlags & AlternateActive) == 0 || owner.currentWidth == sourceWidth;

            var next = tail;
            if (changes != null)
            {
                changes.Epoch = effects.LayoutEpoch;
                next = changes.Next;
                tail.Changes = changes;
                changes = null;
            }
            if (prior != null)
            {
                prior.Following = next;
                prior.Origins = origins;
                origins = null;
            }
            owner.path.SetTarget(next);
            owner.layout.SetTarget(null);
            return true;
        }

        public void Dispose()
        {
            changes?.Memory.Dispose();
            changes = null;
            origins?.Memory.Dispose();
            origins = null;
        }
    }

    internal PreparedResize PrepareResize(int columns, int rows)
    {
        ObjectDisposedException.ThrowIf(disposed, this);
        Check(Native.ResizeRequired(handle, columns, rows, out ulong required), "resize estimate");
        // An intervening edit reconciles the live model independently of the staged page.
        var staging = quota.Reserve(checked((long)required - memory.Size));
        PendingReflow? reflow = null;
        try
        {
            reflow = PendingReflow.Prepare(this, columns);
            Check(Native.SetLimit(handle, required), "resize admission");
            int status = Native.ResizePrepare(handle, columns, rows, out nint plan);
            if (status == 5) throw new ResourceLimitException();
            Check(status, "resize preparation");
            return new PreparedResize(this, plan, staging, columns, reflow);
        }
        catch
        {
            reflow?.Dispose();
            staging.Dispose();
            throw;
        }
    }

    internal sealed class PreparedResize : SafeHandleZeroOrMinusOneIsInvalid
    {
        private readonly NativeTerminalCore owner;
        private readonly ResourceReservation staging;

        private readonly int columns;
        private PendingReflow? reflow;

        internal PreparedResize(NativeTerminalCore owner, nint plan, ResourceReservation staging,
            int columns, PendingReflow? reflow) : base(true)
        {
            this.columns = columns;
            this.reflow = reflow;
            this.owner = owner;
            this.staging = staging;
            SetHandle(plan);
        }

        internal void Apply(Action<byte[]>? terminalSink)
        {
            ObjectDisposedException.ThrowIf(IsClosed, this);
            EffectsView effects;
            try
            {
                // A later preparation may have set a different limit on the same display.
                ulong allowance = checked((ulong)(owner.memory.Size + staging.Size));
                Check(Native.SetLimit(owner.handle, allowance), "resize admission");
                int status = Native.ResizeApply(owner.handle, this, out effects);
                if (status == 5) throw new ResourceLimitException();
                Check(status, "resize");
                owner.currentWidth = columns;
                if (reflow != null)
                {
                    owner.pendingReflow = reflow;
                    reflow = null;
                }
                owner.memory.Absorb(staging);
            }
            // Applying consumes the staged page. Release the plan allocation
            // while its charge is still held, even on rejection.
            finally { Dispose(); }

            // Effects belong to the display. Keep the peak through writer admission.
            try { owner.PublishEffects(effects, new() { Terminal = terminalSink }, null, null); }
            finally { owner.ReconcileMemoryCharge(); }
        }

        protected override bool ReleaseHandle()
        {
            Native.ResizeDrop(handle);
            reflow?.Dispose();
            staging.Dispose();
            return true;
        }
    }

    internal AiTerminalState ReadScreenState()
    {
        Check(Native.ScreenState(handle, out var state), "screen state");
        return new AiTerminalState(state.LayoutEpoch, state.Revision, state.Columns, state.Rows,
            state.CursorRow, state.CursorColumn, (state.Flags & 1) != 0, (TerminalCursorShape)state.CursorShape,
            (state.Flags & 2) != 0, (state.Flags & 4) != 0, (state.Flags & 8) != 0,
            (state.Flags & 16) != 0, DecodeMouseMode(state.MouseTracking, state.MouseGeneration));
    }

    internal (long Id, long Revision) ReadScreenRow(int row, int first, int last, Action<TerminalCell> visit)
    {
        Check(Native.ScreenRow(handle, (uint)row, (uint)(first - 1), (uint)last, out var view), "screen row");
        if (view.Id == 0) return default;
        var cells = new ReadOnlySpan<CellView>(view.Cells, checked((int)view.CellCount));
        var formats = new ReadOnlySpan<FormatView>(view.Formats, checked((int)view.FormatCount));
        long workspaceSize = 64 + formats.Length * 4L + (view.End - view.First) * 56L;
        foreach (var cell in cells)
            if (cell.Length != ushort.MaxValue) workspaceSize += cell.Length * 4L;
        using var workspace = quota.Reserve(workspaceSize);
        for (uint column = view.First; column < view.End; column++)
        {
            int index = checked((int)(column - view.First));
            var cell = index < cells.Length ? cells[index] : new CellView { Length = ushort.MaxValue };
            int formatLength = 0;
            while (formatLength < formats.Length &&
                (formats[formatLength].Column == column || column + 1 == view.End && formats[formatLength].Column == view.End))
                formatLength++;
            if (cell.Width >= 0)
            {
                var text = cell.Length == ushort.MaxValue ? " ".AsSpan() : new ReadOnlySpan<char>(view.Arena + cell.Offset, cell.Length);
                string content;
                if (formatLength == 0) content = cell.Length == ushort.MaxValue ? " " : new string(text);
                else
                {
                    int prefixLength = 0;
                    while (prefixLength < formatLength && formats[prefixLength].Column == column)
                        prefixLength++;
                    Span<char> combined = new char[text.Length + formatLength];
                    for (int mark = 0; mark < prefixLength; mark++) combined[mark] = checked((char)formats[mark].Scalar);
                    text.CopyTo(combined[prefixLength..]);
                    for (int mark = prefixLength; mark < formatLength; mark++)
                        combined[mark + text.Length] = checked((char)formats[mark].Scalar);
                    content = new string(combined);
                }
                visit(new TerminalCell((int)column, Math.Max(1, (int)cell.Width), 0, content,
                    new TerminalStyle(Color(cell.Foreground), Color(cell.Background), (TerminalStyleFlags)cell.Flags),
                    cell.Width == 0));
            }
            formats = formats[formatLength..];
        }
        GC.KeepAlive(handle);
        return (view.Id, view.Revision);
    }

    internal bool TrySnapshot(out TerminalSnapshot? resultSnapshot)
    {
        resultSnapshot = null;
        ObjectDisposedException.ThrowIf(disposed, this);
        Check(Native.SnapshotCopyRequired(handle, out ulong copyRequired), "snapshot ownership estimate");
        ResourceReservation copies;
        try { copies = quota.Reserve(checked((long)copyRequired)); }
        catch (ResourceLimitException) { return false; }
        using var unownedCopies = copies;
        // The native snapshot consumes the pending cut. Copy the plan
        // before exporting so its row list and charge match preflight.
        Span<ushort> clipRows = pendingAlternateClip ? stackalloc ushort[512] : [];
        ushort clipWidth = 0;
        ulong clipLastId = 0, clipBytes = 0;
        if (pendingAlternateClip)
        {
            uint count;
            fixed (ushort* target = clipRows)
                Check(Native.SnapshotClipPlan(handle, target, (uint)clipRows.Length, out count,
                    out clipWidth, out clipLastId, out clipBytes), "snapshot clip plan");
            clipRows = clipRows[..checked((int)count)];
        }
        TerminalSnapshot.BoundaryChanges? edits = null;
        if (path.TryGetTarget(out var tail) && tail != null && !ReadScreenState().IsAlternate)
        {
            try { edits = CaptureChanges(); }
            catch (ResourceLimitException) { return false; }
        }
        if (!TryPrepare(3, 0, [], 0))
        {
            edits?.Memory.Dispose();
            return false;
        }
        long nativeStarted = Stopwatch.GetTimestamp();
        SnapshotView snapshot;
        try { Check(Native.Snapshot(handle, out snapshot), "snapshot"); }
        finally { ReconcileMemoryCharge(); }
        Interlocked.Add(ref NativeTerminalCoreDiagnostics.NativeSnapshotElapsedTicks, Stopwatch.GetTimestamp() - nativeStarted);
        Interlocked.Increment(ref NativeTerminalCoreDiagnostics.SnapshotExports);
        long started = Stopwatch.GetTimestamp();
        try
        {
            bool alternate = (snapshot.Flags & 4) != 0;
            int count = checked((int)snapshot.RowCount);
            int textRows = 0;
            var result = new TerminalSnapshot.Row[count];
            // Let admission reclaim an unowned snapshot before borrowing its rows.
            cachedSnapshot.TryGetTarget(out var previousSnapshot);
            for (int index = 0; index < count; index++)
            {
                RowView row = snapshot.Rows[index];
                // A line break can make an unchanged painted row part of the document.
                if (row.DisplayOnly == 0) textRows = index + 1;
                if (previousSnapshot is null || !previousSnapshot.TryGetRow(row.Id, out var cached) ||
                    cached.DisplayRevision != row.DisplayRevision || cached.LogicalId != row.LogicalId ||
                    cached.LogicalOffset != row.LogicalOffset || cached.SoftWrapToNext != (row.SoftWrap != 0) ||
                    cached.DisplayWrapColumns != row.DisplayWrapColumns)
                    cached = MaterializeRow(index, row, copies);
                // A replaced break need not change the following row's cells.
                result[index] = cached with { EntryRevision = row.EntryRevision };
            }
            TerminalSnapshot.DisplayLayout? current = null;
            if (alternate)
            {
                if (clipWidth != 0) RecordAlternateClip(snapshot, clipWidth, clipLastId, clipRows,
                    copies.Separate(checked((long)clipBytes)));
                pendingAlternateClip = false;
            }
            if (!alternate && (!layout.TryGetTarget(out current) || current == null))
            {
                current = new();
                layout.SetTarget(current);
            }
            var rows = new TerminalSnapshot(result, alternate, snapshot.CursorRow,
                snapshot.CursorColumn, snapshot.Columns, snapshot.ScreenRows, snapshot.ScreenStart,
                (snapshot.Flags & 1) != 0, (TerminalCursorShape)snapshot.CursorShape,
                (snapshot.Flags & 2) != 0, DecodeMouseMode(snapshot.MouseTracking, snapshot.MouseGeneration),
                admittedCopies: copies, previous: previousSnapshot, terminalIdentity: terminalIdentity)
            {
                LayoutEpoch = LayoutEpoch,
                Layout = current,
                Clip = alternate ? alternateClip : null,
                CurrentChanges = edits,
                CaretAfterMargin = (snapshot.Flags & 8) != 0,
                RetiredDisplayUnits = snapshot.RetiredDisplayUnits,
                RetiredDisplayColumns = snapshot.RetiredDisplayColumns,
                RetiredTrailingMarks = snapshot.RetiredTrailingMarks,
                RetiredCellMarks = snapshot.RetiredCellMarks,
                TextRowCount = textRows
            };
            GC.KeepAlive(handle);
            cachedSnapshot.SetTarget(rows);
            resultSnapshot = rows;
            return true;
        }
        finally
        {
            GC.KeepAlive(handle);
            Interlocked.Add(ref NativeTerminalCoreDiagnostics.SnapshotMaterializationElapsedTicks,
                Stopwatch.GetTimestamp() - started);
            Interlocked.Increment(ref NativeTerminalCoreDiagnostics.SnapshotMaterializationCount);
        }
    }

    private void RecordAlternateClip(SnapshotView snapshot, ushort width, ulong lastId,
        ReadOnlySpan<ushort> clipRows, ResourceReservation memory)
    {
        // A narrower cut supersedes wider ones. At equal widths the
        // most recent visible end applies.
        var prior = alternateClip;
        while (prior != null && prior.Columns >= width) prior = prior.Previous;
        Dictionary<long, TerminalSnapshot.ClipEdge>? edges = clipRows.IsEmpty ? null : new(clipRows.Length);
        if (edges != null)
        {
            var rows = new ReadOnlySpan<RowView>(snapshot.Rows, checked((int)snapshot.RowCount));
            Span<ulong> glyphs = stackalloc ulong[rows.Length];
            fixed (ulong* target = glyphs)
                Check(Native.SnapshotClipGlyphs(handle, target, snapshot.RowCount), "snapshot clip glyphs");
            // At most one run per column. Keep a single run inline.
            var runs = stackalloc TerminalSnapshot.GlyphRun[width];
            foreach (ushort i in clipRows)
            {
                var row = rows[i];
                uint length = 0;
                if (glyphs[i] != 0)
                    Check(Native.SnapshotClipRuns(handle, i, runs, width, out length),
                        "snapshot clip runs");
                var earlier = length <= 1 ? null :
                    new ReadOnlySpan<TerminalSnapshot.GlyphRun>(runs + 1, checked((int)length - 1)).ToArray();
                edges.Add(row.Id, new(row.SplitCut == width, row.ClipTextEnd,
                    length == 0 ? default : runs[0], earlier));
            }
        }
        alternateClip = new(LayoutEpoch, width, lastId, edges, prior, memory);
    }

    private TerminalSnapshot.Row MaterializeRow(int index, RowView row, ResourceReservation admittedCopies)
    {
        int textLength = checked((int)row.TextLength);
        var nativeCells = new ReadOnlySpan<CellView>(row.Cells, checked((int)row.CellCount));
        var nativePositions = new ReadOnlySpan<TerminalTextPosition>(row.Positions, checked((int)row.PositionCount));
        long textBytes = textLength == 0 ? 0 : 24L + textLength * 2L;
        long positionBytes = nativePositions.IsEmpty ? 0 : 24L + nativePositions.Length * sizeof(TerminalTextPosition);
        // Dense text usually comes from one consecutive run of glyphs.
        // Other rows use one ID per stored display span.
        ulong firstGlyph = nativeCells.IsEmpty ? 0 : nativeCells[0].GlyphId;
        int ids = nativePositions.Length;
        for (int i = 0; ids == 0 && i < textLength; i++)
        {
            if (firstGlyph != 0 && i < nativeCells.Length && nativeCells[i].GlyphId == firstGlyph + (uint)i) continue;
            ids = textLength;
            break;
        }
        ResourceReservation textMemory = admittedCopies.Separate(textBytes + positionBytes +
            (ids == 0 ? 0 : 24L + sizeof(ulong) * ids));
        try
        {
            ulong[]? elementIds = null;
            if (ids != 0)
            {
                elementIds = new ulong[ids];
                fixed (ulong* target = elementIds)
                    Check(Native.SnapshotElementIds(handle, (uint)index, target, (uint)ids), "snapshot element IDs");
            }
            string displayText = new(row.Text, 0, textLength);
            TerminalTextPosition[]? positions = nativePositions.IsEmpty ? null : nativePositions.ToArray();
            CompactTerminalCells? cells = null;
            if (!nativeCells.IsEmpty)
            {
                var cellText = new ReadOnlySpan<char>(row.CellText, checked((int)row.CellTextLength));
                if (positions is null)
                    cells = CompactTerminalCells.TryCreatePlainAscii(nativeCells, cellText, displayText, admittedCopies);
                cells ??= new CompactTerminalCells(nativeCells, cellText, textLength, positions, admittedCopies);
            }
            return new TerminalSnapshot.Row(row.Id, row.LogicalId, row.LogicalOffset, displayText,
                row.SoftWrap != 0, default, textMemory, null, row.DisplayRevision, cells, positions, row.DisplayWrapColumns,
                firstGlyph, elementIds);
        }
        catch { textMemory.Dispose(); throw; }
    }

    internal static uint? Color(uint encoded) => (encoded & 0x01000000U) == 0 ? null : encoded & 0xFFFFFFU;
    private bool TryPrepare(uint operation, uint source, ReadOnlySpan<byte> payload, uint flags)
    {
        long started = Stopwatch.GetTimestamp();
        int status;
        ulong required;
        fixed (byte* bytes = payload)
            status = Native.Preflight(handle, operation, source, bytes, checked((uint)payload.Length), flags, out required);
        Interlocked.Add(ref NativeTerminalCoreDiagnostics.NativePreflightElapsedTicks, Stopwatch.GetTimestamp() - started);
        return AdmitMemory(status, required);
    }

    private bool AdmitMemory(int status, ulong required)
    {
        if (status == 2) return false;
        if (status == 4) throw SessionProtocolErrors.Limit(SessionProtocolError.TerminalReplyLimit);
        Check(status, "operation preflight");
        long prior = memory.Size;
        try { memory.Resize(Math.Max(prior, checked((long)required))); }
        catch (ResourceLimitException) { return false; }
        try { Check(Native.SetLimit(handle, checked((ulong)memory.Size)), "memory admission"); }
        catch { memory.Resize(prior); throw; }
        return true;
    }

    private void ReconcileMemoryCharge()
    {
        handle.ReleaseDiscardedHistoryCache();
        long charged = checked((long)Native.QuotaBytes(handle));
        if (charged > memory.Size)
            throw new InvalidDataException("The native terminal exceeded its admitted memory allowance.");
        memory.Resize(charged);
    }

    // The caller keeps the effect buffers valid until delivery copies them, before any callback runs.
    internal void PublishEffects(EffectsView effects, RecordingSinks sinks,
        Action<byte[]>? replySink, Action? bell)
    {
        bracketedPaste = (effects.ModeFlags & 16) != 0;
        ApplicationCursorKeys = (effects.ModeFlags & 32) != 0;
        ApplicationKeypad = (effects.ModeFlags & 64) != 0;
        MouseMode = DecodeMouseMode(effects.MouseTracking, effects.MouseGeneration);
        pendingAlternateClip |= (effects.ModeFlags & AlternateClipped) != 0;
        LayoutEpoch = effects.LayoutEpoch;
        if (pendingReflow?.Complete(this, effects) == true)
        {
            pendingReflow.Dispose();
            pendingReflow = null;
        }
        List<byte[]>? text = null, terminal = null;
        RecordingFailure? refusal = effects.RecordingRefused == 0 ? null : RecordingFailure.ResourceLimit;
        List<byte[]>? replies = null;
        ReceiveObservation[] observations;
        try
        {
            if (refusal is null)
            {
                try
                {
                    if (sinks.Text is not null)
                        text = CopyEffect(effects.Text, effects.TextLength, RecordingFormat.Text);
                    if (sinks.Terminal is not null)
                        terminal = CopyEffect(effects.Terminal, effects.TerminalLength, RecordingFormat.Terminal);
                }
                catch (InvalidDataException)
                {
                    // Reject the recording group without losing replies, bells or observations.
                    refusal = RecordingFailure.InvalidOutput;
                    text = terminal = null;
                }
            }
            observations = effects.ObservationCount == 0 ? [] :
                new ReadOnlySpan<ReceiveObservation>(effects.Observations, checked((int)effects.ObservationCount)).ToArray();
            if (replySink is not null && effects.ReplyLength != 0)
            {
                replies = new List<byte[]>();
                var bytes = new ReadOnlySpan<byte>(effects.Replies, checked((int)effects.ReplyLength));
                while (!bytes.IsEmpty)
                {
                    int length = bytes[0];
                    if (length == 0 || length >= bytes.Length)
                        throw new InvalidDataException("The native terminal returned an invalid response.");
                    replies.Add(bytes.Slice(1, length).ToArray());
                    bytes = bytes[(length + 1)..];
                }
            }
        }
        finally { GC.KeepAlive(handle); }
        if (refusal is not null) RecordingRefused?.Invoke(refusal);
        if (text is not null) foreach (byte[] chunk in text) sinks.Text!(chunk);
        if (terminal is not null) foreach (byte[] chunk in terminal) sinks.Terminal!(chunk);
        if (replies is not null) foreach (byte[] reply in replies) replySink!(reply);
        if (bell is not null)
            for (uint bells = effects.ModeFlags >> 8; bells != 0; bells--) bell();
        if (observations.Length != 0) Interlocked.Add(ref NativeTerminalCoreDiagnostics.MacroObservations, observations.Length);
        foreach (var observation in observations)
        {
            ReceiveObserver?.Invoke((observation.Flags & 4) != 0 ? new(TerminalReceiveEventKind.AlternateScreen) : new(
                TerminalReceiveEventKind.Character,
                (observation.Flags & 1) == 0 ? TerminalReceiveSource.Data : TerminalReceiveSource.StandardError,
                new Rune(checked((int)observation.Scalar)), (observation.Flags & 2) != 0));
        }
    }

    private static List<byte[]>? CopyEffect(byte* data, uint length, RecordingFormat format)
    {
        if (length == 0) return null;
        if (data is null || length > (format == RecordingFormat.Text ? 512 : 256) * 1024 || (length & 1) != 0)
            throw new InvalidDataException(RecordingFailure.InvalidOutput.Message);
        var bytes = new ReadOnlySpan<byte>(data, (int)length);
        var units = MemoryMarshal.Cast<byte, char>(bytes);
        while (units.IndexOfAnyInRange('\ud800', '\udfff') is int index && index >= 0)
        {
            if (index + 1 == units.Length || !char.IsSurrogatePair(units[index], units[index + 1]))
                throw new InvalidDataException(RecordingFailure.InvalidOutput.Message);
            units = units[(index + 2)..];
        }
        var owned = new List<byte[]>((bytes.Length + 4093) / 4094);
        while (!bytes.IsEmpty)
        {
            int count = Math.Min(bytes.Length, 4096);
            if (count < bytes.Length && char.IsHighSurrogate((char)BinaryPrimitives.ReadUInt16LittleEndian(bytes[(count - 2)..])))
                count -= 2;
            owned.Add(bytes[..count].ToArray());
            bytes = bytes[count..];
        }
        return owned;
    }

    internal static List<byte[]>? CopyChunks(ReadOnlySpan<byte> bytes, RecordingFormat format)
    {
        fixed (byte* data = bytes) return CopyEffect(data, (uint)bytes.Length, format);
    }

    internal static InvalidDataException Unsupported(string operation)
    {
        Interlocked.Increment(ref NativeTerminalCoreDiagnostics.UnsupportedErrors);
        return new InvalidDataException("Native terminal does not support " + operation + ".");
    }

    private static void CheckTransmit(int status, string operation)
    {
        if (status == 2)
            throw new InvalidDataException($"Native terminal {operation} failed a size or capacity check.");
        Check(status, operation);
    }

    private static void Check(int status, string operation)
    {
        if (status == 0) return;
        if (status == 2) throw Unsupported(operation);
        if (status == 9) throw new ReceiveConverterInitializationException();
        throw new InvalidDataException($"Native terminal {operation} failed with status {status}.");
    }

    public void Dispose()
    {
        if (disposed) return;
        disposed = true;
        pendingReflow?.Dispose();
        pendingReflow = null;
        alternateClip = null;
        handle.Dispose();
        memory.Dispose();
        cachedSnapshot.SetTarget(null);
    }

    internal sealed class CoreHandle : SafeHandleZeroOrMinusOneIsInvalid
    {
        private ResourceReservation? historyCache;

        internal CoreHandle(nint value) : base(true) => SetHandle(value);

        // The endpoint cache follows the index. Observed placements survive
        // a reflow or clear so older ranges can still report their outcome.
        internal void ReserveHistoryCache()
        {
            long peak = checked((long)HistoryNative.CacheBudget());
            if (historyCache is null) historyCache = TerminalHistory.WorkQuota.Reserve(peak);
            else if (historyCache.Size < peak) historyCache.Resize(peak);
        }

        internal void ReleaseDiscardedHistoryCache()
        {
            if (historyCache is null) return;
            long retained = checked((long)HistoryNative.CacheBytes(this));
            if (retained > historyCache.Size) throw new InvalidDataException("History exceeded its AI reservation.");
            if (retained != historyCache.Size) historyCache.Resize(retained);
        }

        protected override bool ReleaseHandle()
        {
            Native.Destroy(handle);
            historyCache?.Dispose();
            Interlocked.Increment(ref NativeTerminalCoreDiagnostics.ClosedModels);
            return true;
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct EffectsView
    {
        public byte* Text;
        public uint TextLength, ModeFlags;
        public byte* Terminal;
        public uint TerminalLength, ReplyLength;
        public byte* Replies;
        public uint MouseTracking;
        public int MouseGeneration;
        public long LayoutEpoch;
        public ReceiveObservation* Observations;
        public uint ObservationCount, RecordingRefused;
    }
    [StructLayout(LayoutKind.Sequential)]
    internal struct ReceiveObservation
    {
        public uint Scalar, Flags;
    }
    [StructLayout(LayoutKind.Sequential)]
    internal struct CellView
    {
        public long Revision;
        public uint Offset;
        public ushort Length;
        public short Width;
        public uint Foreground, Background, Flags;
        private const byte WideWrapStart = 4; // CellOrigin::WideWrapStart
        private byte origin;
        public ulong GlyphId;
        public readonly bool StartsWideWrap => origin == WideWrapStart;
    }
    [StructLayout(LayoutKind.Sequential)]
    internal struct RowView
    {
        public long Id, LogicalId, LogicalOffset, DisplayRevision, EntryRevision;
        public CellView* Cells;
        public char* Text;
        public char* CellText;
        public TerminalTextPosition* Positions;
        public uint PositionCount, TextLength, CellTextLength;
        public ushort CellCount;
        public byte SoftWrap, DisplayOnly;
        public ushort SplitCut, DisplayWrapColumns, ClipColumns, ClipTextEnd;
    }
    [StructLayout(LayoutKind.Sequential)]
    internal struct SnapshotView
    {
        public RowView* Rows;
        public uint RowCount;
        public int CursorRow, CursorColumn, Columns, ScreenRows, ScreenStart;
        public uint Flags, CursorShape;
        public uint MouseTracking;
        public int MouseGeneration;
        public long RetiredDisplayUnits;
        public long RetiredDisplayColumns;
        public long RetiredTrailingMarks;
        public long RetiredCellMarks;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct ScreenStateView
    {
        public long LayoutEpoch;
        public int Revision, Columns, Rows, CursorRow, CursorColumn;
        public uint Flags, CursorShape, MouseTracking;
        public int MouseGeneration;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct ScreenRowView
    {
        public long Id, Revision;
        public CellView* Cells;
        public char* Arena;
        public FormatView* Formats;
        public uint CellCount, FormatCount, First, End;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct MouseInput
    {
        public int Button, Column, Row, Generation;
        public uint Flags;
        public int FallbackColumn, FallbackRow;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct FormatView
    {
        public long Revision;
        public uint Column, Scalar;
        public ulong ElementId;
    }

    private const string Library = "tabtty_terminal";

    internal static class Native
    {
        [DllImport(Library, EntryPoint = "tc_analyze_paste_page", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int AnalyzePastePage(char* input, uint count, uint context, uint* output);
        [DllImport(Library, EntryPoint = "tc_paste_chunk", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int PasteChunk(char* text, uint length, uint context,
            uint characterDelay, uint lineDelay, uint* output);
        [DllImport(Library, EntryPoint = "tc_drawing_mark", CallingConvention = CallingConvention.Cdecl)]
        internal static extern uint DrawingMark(uint scalar);
        [DllImport(Library, EntryPoint = "tc_next_grapheme", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int NextGrapheme(char* input, uint count, out uint consumed);
        [DllImport(Library, EntryPoint = "tc_input_text", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int InputText(char* text, uint length, byte* encoded, uint size, uint alt,
            byte* payload, byte* echo, uint echoSize);
        [DllImport(Library, EntryPoint = "tc_input_progress", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int InputProgress(uint page, char* text, int length, InputFlags flags, byte* payload,
            int size, int confirmed, int pending, int echoBytes, int* result, byte* reset);
        [DllImport(Library, EntryPoint = "tc_input_key", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int InputKey(uint kind, uint code, uint modifiers, uint modes, uint enter, uint erase,
            byte* payload, byte* echo, uint* lengths);
        [DllImport(Library, EntryPoint = "tc_encode_mouse", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int EncodeMouse(MouseInput* input, uint tracking, int generation, int columns, int rows,
            byte* output, int* result);
        [DllImport(Library, EntryPoint = "tc_preflight", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int Preflight(CoreHandle handle, uint operation, uint source, byte* data, uint length, uint flags, out ulong requiredPeak);
        [DllImport(Library, EntryPoint = "tc_create_required", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int CreateRequired(int columns, int rows, int retained, int ambiguous, uint page, out ulong required);
        [DllImport(Library, EntryPoint = "tc_set_limit", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int SetLimit(CoreHandle handle, ulong allowance);
        [DllImport(Library, EntryPoint = "tc_encode_utf8", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int EncodeUtf8(char* input, uint length, byte* output, uint capacity, out uint required);
        [DllImport(Library, EntryPoint = "tc_encode_legacy", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int EncodeLegacy(uint page, char* input, uint length, InputFlags flags,
            byte* output, uint capacity, out uint required);
        [DllImport(Library, EntryPoint = "tc_transmit_boundaries", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int TransmitBoundaries(uint page, char* input, uint length, InputFlags flags,
            byte* encoded, uint encodedLength, int* byteEnds, int* sourceEnds, uint capacity, out uint written);
        [DllImport(Library, EntryPoint = "tc_transmit_closure", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int TransmitClosure(uint page, char* input, uint length, InputFlags flags, byte* prefix,
            uint prefixLength, byte* output, uint capacity, out uint written);
        [DllImport(Library, EntryPoint = "tc_decode_legacy_component", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int DecodeLegacyComponent(uint page, byte* input, uint length, char* output,
            uint capacity, out uint written);
        [DllImport(Library, EntryPoint = "tc_owned_bytes", CallingConvention = CallingConvention.Cdecl)]
        internal static extern ulong OwnedBytes(CoreHandle handle);
        [DllImport(Library, EntryPoint = "tc_quota_bytes", CallingConvention = CallingConvention.Cdecl)]
        internal static extern ulong QuotaBytes(CoreHandle handle);
        [DllImport(Library, EntryPoint = "tc_create", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int Create(int columns, int rows, int retained, int ambiguous, uint page, uint shiftKana,
            ulong allowance, out nint handle);
        [DllImport(Library, EntryPoint = "tc_feed", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int Feed(CoreHandle handle, uint source, byte* data, uint length,
            uint flags, out EffectsView effects);
        [DllImport(Library, EntryPoint = "tc_complete", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int Complete(CoreHandle handle, uint flags, out EffectsView effects);
        [DllImport(Library, EntryPoint = "tc_set_terminal_threshold", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int SetTerminalThreshold(CoreHandle handle, ulong cells);
        [DllImport(Library, EntryPoint = "tc_part_end_required", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int PartEndRequired(CoreHandle handle, uint formats, uint owner, out ulong required);
        [DllImport(Library, EntryPoint = "tc_part_end", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int EndPart(CoreHandle handle, uint formats, uint owner, uint cutoff,
            uint abort, out EffectsView effects);
        [DllImport(Library, EntryPoint = "tc_part_begin", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int BeginPart(CoreHandle handle, uint formats, uint interval);
        [DllImport(Library, EntryPoint = "tc_receive_plan", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ReceivePlan(CoreHandle handle, uint source,
            byte* data, uint length, uint flags, byte* raw, uint workspace, out ReceivePlan plan);
        [DllImport(Library, EntryPoint = "tc_reflow_changes", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ReflowChanges(CoreHandle handle, TerminalSnapshot.ReflowChange* buffer,
            uint capacity, out uint count);
        [DllImport(Library, EntryPoint = "tc_reflow_joins", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ReflowJoins(CoreHandle handle, TerminalSnapshot.ReflowOrigin* buffer,
            uint capacity, out uint count);
        [DllImport(Library, EntryPoint = "tc_reflow_origins", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ReflowOrigins(CoreHandle handle, TerminalSnapshot.ReflowOrigin* buffer,
            uint capacity, out uint count);
        [DllImport(Library, EntryPoint = "tc_resize_prepare", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ResizePrepare(CoreHandle handle, int columns, int rows, out nint plan);
        [DllImport(Library, EntryPoint = "tc_resize_apply", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ResizeApply(CoreHandle handle, PreparedResize plan, out EffectsView effects);
        [DllImport(Library, EntryPoint = "tc_resize_drop", CallingConvention = CallingConvention.Cdecl)]
        internal static extern void ResizeDrop(nint plan);
        [DllImport(Library, EntryPoint = "tc_resize_required", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ResizeRequired(CoreHandle handle, int columns, int rows, out ulong required);
        [DllImport(Library, EntryPoint = "tc_snapshot", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int Snapshot(CoreHandle handle, out SnapshotView snapshot);
        [DllImport(Library, EntryPoint = "tc_snapshot_element_ids", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int SnapshotElementIds(CoreHandle handle, uint row, ulong* ids, uint count);
        [DllImport(Library, EntryPoint = "tc_snapshot_clip_plan", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int SnapshotClipPlan(CoreHandle handle, ushort* rows, uint capacity,
            out uint count, out ushort columns, out ulong lastElementId, out ulong bytes);
        [DllImport(Library, EntryPoint = "tc_snapshot_clip_glyphs", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int SnapshotClipGlyphs(CoreHandle handle, ulong* ids, uint count);
        [DllImport(Library, EntryPoint = "tc_snapshot_clip_runs", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int SnapshotClipRuns(CoreHandle handle, uint row, TerminalSnapshot.GlyphRun* runs,
            uint capacity, out uint count);
        [DllImport(Library, EntryPoint = "tc_screen_state", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ScreenState(CoreHandle handle, out ScreenStateView state);
        [DllImport(Library, EntryPoint = "tc_screen_row", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int ScreenRow(CoreHandle handle, uint row, uint first, uint end, out ScreenRowView view);
        [DllImport(Library, EntryPoint = "tc_snapshot_copy_required", CallingConvention = CallingConvention.Cdecl)]
        internal static extern int SnapshotCopyRequired(CoreHandle handle, out ulong required);
        [DllImport(Library, EntryPoint = "tc_destroy", CallingConvention = CallingConvention.Cdecl)]
        internal static extern void Destroy(nint handle);
        [DllImport(Library, EntryPoint = "tc_live_bytes", CallingConvention = CallingConvention.Cdecl)]
        internal static extern ulong LiveBytes();
        [DllImport(Library, EntryPoint = "tc_peak_bytes", CallingConvention = CallingConvention.Cdecl)]
        internal static extern ulong PeakBytes();
        [DllImport(Library, EntryPoint = "tc_live_models", CallingConvention = CallingConvention.Cdecl)]
        internal static extern ulong LiveModels();
    }
}
