using System.Text;

namespace TabTty.Core;

internal enum TerminalReceiveEventKind { Character, AlternateScreen, Batch, Eof }
internal readonly record struct TerminalReceiveEvent(TerminalReceiveEventKind Kind,
    TerminalReceiveSource Source = default, Rune Character = default, bool Literal = false);

public sealed class TerminalOutput
{
    internal const int ReceiveBatchBytes = 1024;
    private readonly NativeTerminalCore native;
    private readonly int retainedRowLimit;
    private int columns, rows;
    private readonly Queue<byte[]> replies = new();
    private uint recordingFlags;
    private Action<byte[]>? textRecord, terminalRecord;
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
            throw new InvalidOperationException("The native terminal engine is missing or incompatible with this application.", error);
        }
    }

    public void Receive(TerminalReceiveSource source, ReadOnlySpan<byte> payload) => Receive(source, payload, default);

    internal void ConfigureReceiveOnly() => native.ConfigureReceiveOnly();
    internal void SetRecordingThreshold(ulong cells) => native.SetRecordingThreshold(cells);

    private NativeTerminalCore.ReceiveProjection RecordingProjection => new(native, recordingFlags, textRecord);

    internal void Receive(TerminalReceiveSource source, ReadOnlySpan<byte> payload, CancellationToken token,
        TerminalOutput? receiveOnly = null)
    {
        if (!TryReceive(source, payload, token, receiveOnly)) throw new ResourceLimitException();
    }

    internal bool TryReceive(TerminalReceiveSource source, ReadOnlySpan<byte> payload, CancellationToken token = default,
        TerminalOutput? receiveOnly = null)
    {
        if (source is not (TerminalReceiveSource.Data or TerminalReceiveSource.StandardError))
            throw new ArgumentOutOfRangeException(nameof(source));
        token.ThrowIfCancellationRequested();
        return native.TryFeed((uint)source, payload, recordingFlags, textRecord, terminalRecord,
            token, replies.Enqueue, replies.Count, Bell, projection: receiveOnly?.RecordingProjection ?? default);
    }

    internal void EchoUtf8(ReadOnlySpan<byte> payload, ResourceReservation? prepaid = null)
    {
        if (!TryEcho(payload, prepaid)) throw new ResourceLimitException();
    }

    internal bool TryEcho(ReadOnlySpan<byte> payload, ResourceReservation? prepaid = null) =>
        native.TryFeed(2, payload, recordingFlags, textRecord, terminalRecord, replySink: replies.Enqueue,
            pendingReplies: replies.Count, bell: Bell, prepaid: prepaid);

    internal ResourceReservation ReserveEcho(ReadOnlySpan<byte> payload) => native.ReserveEcho(payload, recordingFlags, replies.Count);

    public void CompleteReceive()
    {
        if (!TryCompleteReceive()) throw new ResourceLimitException();
    }

    internal bool TryCompleteReceive(TerminalOutput? receiveOnly = null, bool flushText = false) =>
        native.TryComplete(recordingFlags, textRecord, terminalRecord, receiveOnly?.RecordingProjection ?? default, flushText);

    public TerminalSnapshot GetRows() =>
        native.TrySnapshot(out var snapshot) ? snapshot! : throw new ResourceLimitException();

    internal AiTerminalState ReadAiScreenState() => native.ReadScreenState();
    internal (long Id, long Revision) ReadAiScreenRow(int row, int first, int last, Action<TerminalCell> visit) =>
        native.ReadScreenRow(row, first, last, visit);
    internal int PrepareHistory() => native.PrepareHistory();

    internal TerminalHistory.HistoryPage ReadHistoryPage(AiTerminalState state, TerminalHistory.Span? requested,
        TerminalHistory.Point? position, int rows, int bytes, int outputBudget, CancellationToken token) =>
        native.ReadHistoryPage(state, requested, position, rows, bytes, outputBudget, token);

    internal void VerifyHistoryRanges(TerminalHistory.Span[] ranges, CancellationToken token) => native.VerifyHistoryRanges(ranges, token);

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

    internal NativeTerminalCore.PreparedResize? PrepareNativeResize(int width, int height, TerminalOutput? receiveOnly = null)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(width, 2);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(width, 1024);
        ArgumentOutOfRangeException.ThrowIfLessThan(height, 1);
        int bounded = Math.Min(height, Math.Min(512, retainedRowLimit));
        return columns == width && rows == bounded ? null : native.PrepareResize(width, bounded, receiveOnly?.RecordingProjection ?? default);
    }

    internal void Resize(int width, int height, NativeTerminalCore.PreparedResize? plan)
    {
        if (plan is null) return;
        plan.Apply(textRecord, terminalRecord);
        columns = width;
        rows = Math.Min(height, Math.Min(512, retainedRowLimit));
    }

    internal TerminalMouseReport PlanMouse(TerminalMouseInput input, TerminalMouseInput? previous = null) =>
        NativeTerminalCore.EncodeMouse(input, MouseMode, columns, rows, previous);

    internal byte[][] TakeReplies()
    {
        byte[][] result = replies.ToArray();
        replies.Clear();
        return result;
    }

    internal void BeginRecording(bool text, int interval, Action<byte[]> publish, Action? rejected = null)
    {
        uint flags = text ? 2U : 1U;
        native.BeginRecording(flags, interval);
        recordingFlags = flags;
        native.RecordingRefused = rejected;
        if (text) textRecord = publish;
        else terminalRecord = publish;
    }

    internal void EndRecording(int interval, bool abort)
    {
        if (recordingFlags == 0) return;
        native.EndRecording(recordingFlags, interval, abort, abort ? null : textRecord, abort ? null : terminalRecord);
        recordingFlags = 0;
        native.RecordingRefused = null;
        textRecord = terminalRecord = null;
    }

    internal void FlushText()
    {
        if (textRecord is not null && !native.TryFlushText(recordingFlags, textRecord, terminalRecord))
            throw new ResourceLimitException();
    }

    internal void ReleaseNativeState()
    {
        released = true;
        native.Dispose();
        replies.Clear();
        native.ReceiveObserver = null;
        native.RecordingRefused = null;
        textRecord = terminalRecord = null;
    }
}

public enum TerminalReceiveSource
{
    Data,
    StandardError,
}
