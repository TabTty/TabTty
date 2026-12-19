using System.Text;

namespace TabTty.Core;

internal enum TerminalEngineFailure { Unavailable, AbiMismatch }

internal sealed class TerminalEngineException : InvalidOperationException
{
    internal const string Unavailable = "The native terminal engine is missing or incompatible with this application.";
    internal const string AbiMismatch = "The native terminal engine does not match this application.";
    internal TerminalEngineFailure Kind { get; }
    internal TerminalEngineException() : base(AbiMismatch) => Kind = TerminalEngineFailure.AbiMismatch;
    internal TerminalEngineException(Exception cause) : base(Unavailable, cause) => Kind = TerminalEngineFailure.Unavailable;
}

internal enum TerminalReceiveEventKind { Character, AlternateScreen, Batch, Eof }
internal readonly record struct TerminalReceiveEvent(TerminalReceiveEventKind Kind,
    TerminalReceiveSource Source = default, Rune Character = default, bool Literal = false);

public sealed class TerminalOutput
{
    internal const int ReceiveBatchBytes = 1024;
    private readonly NativeTerminalCore native;
    private readonly int retainedRowLimit;
    private int columns, rows;
    internal TerminalReplyQueue Replies { get; } = new();
    private int PendingReplies => Replies.Count;
    private void QueueReply(byte[] reply) => Replies.Enqueue(reply);
    private uint intervalFlags;
    // Text and Raw are selected once at part activation.
    private uint DisplayFlags => intervalFlags & NativeTerminalCore.TerminalRecording;
    private RecordingSinks recordingSinks;
    private bool released;

    internal ResourceQuota StateQuota { get; }
    internal bool UsesNativeCore => !released;
    internal bool ApplicationKeypad => native.ApplicationKeypad;
    internal bool ApplicationCursorKeys => native.ApplicationCursorKeys;
    internal bool BracketedPaste => native.BracketedPaste;
    internal TerminalMouseMode MouseMode => native.MouseMode;
    internal long AiLayoutEpoch => native.LayoutEpoch;
    internal int AiColumns => columns;
    internal int AiRows => rows;
    public event Action? Bell;

    internal Action<TerminalReceiveEvent>? ReceiveObserver
    {
        get => native.ReceiveObserver;
        set => native.ReceiveObserver = value;
    }

    public TerminalOutput(int columns = 80, int retainedRowLimit = 5000, int screenRows = 24,
        string receiveEncoding = "utf-8", bool receiveSevenBitKana = false, int ambiguousWidth = 1)
        : this(columns, retainedRowLimit, screenRows, receiveEncoding, receiveSevenBitKana, ambiguousWidth, null) { }

    internal TerminalOutput(int columns, int retainedRowLimit, int screenRows, string receiveEncoding,
        bool receiveSevenBitKana, int ambiguousWidth, ResourceQuota? stateQuota)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(columns, 2);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(columns, 1024);
        ArgumentOutOfRangeException.ThrowIfLessThan(retainedRowLimit, 100);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(retainedRowLimit, 100_000);
        ArgumentOutOfRangeException.ThrowIfLessThan(screenRows, 1);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(screenRows, Math.Min(512, retainedRowLimit));
        ArgumentOutOfRangeException.ThrowIfLessThan(ambiguousWidth, 1);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(ambiguousWidth, 2);
        this.columns = columns;
        rows = screenRows;
        this.retainedRowLimit = retainedRowLimit;
        StateQuota = stateQuota ?? new ResourceQuota(2L * 1024 * 1024 * 1024, ApplicationResources.TerminalState);
        var codec = new TerminalEncoding(receiveEncoding);
        try
        {
            native = new NativeTerminalCore(columns, rows, retainedRowLimit, ambiguousWidth, StateQuota,
                codec.NativePage, receiveSevenBitKana);
        }
        catch (Exception error) when (error is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException)
        {
            throw new TerminalEngineException(error);
        }
    }

    public void Receive(TerminalReceiveSource source, ReadOnlySpan<byte> payload) => Receive(source, payload, default);

    internal void SetRecordingThreshold(ulong cells) => native.SetRecordingThreshold(cells);

    internal void Receive(TerminalReceiveSource source, ReadOnlySpan<byte> payload, CancellationToken token)
    {
        if (!TryReceive(source, payload, token)) throw new ResourceLimitException();
    }

    internal bool TryReceive(TerminalReceiveSource source, ReadOnlySpan<byte> payload, CancellationToken token = default)
    {
        if (source is not (TerminalReceiveSource.Data or TerminalReceiveSource.StandardError))
            throw new ArgumentOutOfRangeException(nameof(source));
        token.ThrowIfCancellationRequested();
        return native.TryFeed((uint)source, payload, DisplayFlags, recordingSinks,
            token, QueueReply, PendingReplies, Bell);
    }

    internal void EchoUtf8(ReadOnlySpan<byte> payload, ResourceReservation? prepaid = null)
    {
        if (!TryEcho(payload, prepaid)) throw new ResourceLimitException();
    }

    internal bool TryEcho(ReadOnlySpan<byte> payload, ResourceReservation? prepaid = null) =>
        native.TryFeed(2, payload, DisplayFlags, recordingSinks, replySink: QueueReply,
            pendingReplies: PendingReplies, bell: Bell, prepaid: prepaid);

    internal ResourceReservation ReserveEcho(ReadOnlySpan<byte> payload) => native.ReserveEcho(payload, DisplayFlags, PendingReplies);

    public void CompleteReceive()
    {
        if (!TryCompleteReceive()) throw new ResourceLimitException();
    }

    internal bool TryCompleteReceive() => native.TryComplete(DisplayFlags, recordingSinks);

    public TerminalSnapshot GetRows() =>
        native.TrySnapshot(out var snapshot) ? snapshot! : throw new ResourceLimitException();

    internal AiTerminalState ReadAiScreenState() => native.ReadScreenState();
    internal (long Id, long Revision) ReadAiScreenRow(int row, int first, int last, Action<TerminalCell> visit) =>
        native.ReadScreenRow(row, first, last, visit);
    internal int PrepareHistory(bool allowBuild = true) => native.PrepareHistory(allowBuild);

    internal TerminalHistory.HistoryPage ReadHistoryPage(AiTerminalState state, TerminalHistory.Span? requested,
        TerminalHistory.Point? position, int rows, int bytes, int outputBudget, CancellationToken token) =>
        native.ReadHistoryPage(state, requested, position, rows, bytes, outputBudget, token);

    internal void VerifyHistoryRanges(NativeTerminalCore.HistoryVerification verification) =>
        native.VerifyHistoryRanges(verification);

    internal NativeTerminalCore.HistorySearch CaptureHistorySearch(TerminalHistory.SearchCursor? cursor,
        string query, int context, long started, CancellationToken token) =>
        native.CaptureHistorySearch(cursor, query, context, started, token);

    internal TerminalHistory.SearchPage CompleteHistorySearch(AiTerminalState state, NativeTerminalCore.HistorySearch window,
        string query, bool caseSensitive, int limit, int context, long started, CancellationToken token) =>
        native.CompleteHistorySearch(state, window, query, caseSensitive, limit, context, started, token);

    public void Resize(int width, int height)
    {
        using var plan = PrepareNativeResize(width, height);
        Resize(width, height, plan);
    }

    internal NativeTerminalCore.PreparedResize? PrepareNativeResize(int width, int height)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(width, 2);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(width, 1024);
        ArgumentOutOfRangeException.ThrowIfLessThan(height, 1);
        int bounded = Math.Min(height, Math.Min(512, retainedRowLimit));
        return columns == width && rows == bounded ? null : native.PrepareResize(width, bounded);
    }

    internal void Resize(int width, int height, NativeTerminalCore.PreparedResize? plan)
    {
        if (plan is null) return;
        plan.Apply(recordingSinks.Terminal);
        columns = width;
        rows = Math.Min(height, Math.Min(512, retainedRowLimit));
    }

    internal TerminalMouseReport PlanMouse(TerminalMouseInput input, TerminalMouseInput? previous = null) =>
        NativeTerminalCore.EncodeMouse(input, MouseMode, columns, rows, previous);

    internal byte[][] TakeReplies() => Replies.Drain();

    internal void BeginPart(int interval, RawReceiver? publishRaw,
        RecordingSinks sinks, Action rejected)
    {
        uint flags = (publishRaw is null ? 0 : NativeTerminalCore.RawRecording) |
            (sinks.Text is null ? 0 : NativeTerminalCore.TextRecording) |
            (sinks.Terminal is null ? 0 : NativeTerminalCore.TerminalRecording);
        native.BeginPart(flags, interval);
        intervalFlags = flags;
        native.RawSink = publishRaw;
        recordingSinks = sinks;
        native.RecordingRefused = rejected;
    }

    internal RecordingEnd EndPart(int owner, int interval, bool abort)
    {
        if (intervalFlags == 0) return RecordingEnd.Inactive;
        var result = native.EndPart(intervalFlags, owner, interval, abort, recordingSinks);
        DetachPart();
        return result;
    }

    private void DetachPart()
    {
        intervalFlags = 0;
        native.RawSink = null;
        native.RecordingRefused = null;
        recordingSinks = default;
    }

    internal void FlushText()
    {
        if (recordingSinks.Text is not null && !native.TryFlushText(DisplayFlags, recordingSinks))
            throw new ResourceLimitException();
    }

    internal void ReleaseNativeState()
    {
        released = true;
        native.Dispose();
        Replies.Clear();
        native.ReceiveObserver = null;
        DetachPart();
    }
}

public enum TerminalReceiveSource
{
    Data,
    StandardError,
}
