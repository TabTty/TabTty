namespace TabTty.Core;

// The session orders recording parts and owns their files. The two terminal
// models stay active across intervals so neither has to reconstruct prior output.
internal sealed class TerminalRecordings
{
    private readonly TerminalOutput terminal;
    private TerminalOutput? receiveOnly;
    private readonly bool raw, recordTerminal;
    private readonly Action refuse;
    private int fileInterval;

    public TerminalRecordings(TerminalOutput terminal, ConnectionProfile profile, int retainedRows,
        (int Columns, int Rows) grid, Action refuse)
    {
        this.terminal = terminal;
        this.refuse = refuse;
        raw = profile.RecordRaw;
        recordTerminal = profile.RecordTerminal;
        if (recordTerminal) terminal.SetRecordingThreshold(profile.TerminalUnwrittenCellThreshold);
        if (profile.RecordText)
        {
            receiveOnly = new TerminalOutput(grid.Columns, retainedRows, grid.Rows,
                profile.ReceiveEncoding, profile.ReceiveSevenBitKana, profile.AmbiguousWidth, terminal.StateQuota);
            receiveOnly.ConfigureReceiveOnly();
        }
    }

    public void Start(SessionRecording recording, int interval)
    {
        if (fileInterval != 0) throw new InvalidDataException("A recording interval is already active.");
        try
        {
            terminal.BeginPart(receiveOnly, interval, raw,
                recordTerminal ? value => recording.Enqueue(RecordingFormat.Terminal, value) : null,
                value => recording.Enqueue(RecordingFormat.Text, value), MarkRefused);
            fileInterval = interval;
            if (raw) terminal.RawSink = (owner, bytes) =>
            {
                if (owner != fileInterval) throw new InvalidOperationException("The Raw recording part is unavailable.");
                recording.Enqueue(RecordingFormat.Raw, bytes);
            };
        }
        catch
        {
            End(interval, abort: true);
            throw;
        }

        void MarkRefused() => recording.MarkIncomplete(RecordingFailure.ResourceLimit);
    }

    public void Receive(TerminalReceiveSource source, byte[] payload, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        for (int offset = 0; offset < payload.Length; offset += TerminalOutput.ReceiveBatchBytes)
        {
            var batch = payload.AsSpan(offset, Math.Min(TerminalOutput.ReceiveBatchBytes, payload.Length - offset));
            if (!terminal.TryReceive(source, batch, token, receiveOnly))
            {
                refuse();
                terminal.Receive(source, batch, token, receiveOnly);
            }
        }
    }

    public void Echo(ReadOnlySpan<byte> payload, ResourceReservation? prepaid)
    {
        if (terminal.TryEcho(payload, prepaid)) return;
        refuse();
        terminal.EchoUtf8(payload);
    }

    public void Resize(int columns, int rows)
    {
        using var displayResize = terminal.PrepareNativeResize(columns, rows, receiveOnly);
        terminal.Resize(columns, rows, displayResize);
    }

    public void CompleteReceive(bool flushText)
    {
        if (terminal.TryCompleteReceive(receiveOnly, flushText)) return;
        refuse();
        if (!terminal.TryCompleteReceive(receiveOnly)) throw new ResourceLimitException();
    }

    public void End(int interval, bool abort)
    {
        if (fileInterval == 0) return;
        terminal.EndPart(receiveOnly, fileInterval, interval, abort);
        fileInterval = 0;
        terminal.RawSink = null;
    }

    public void ReleaseReceiveOnlyState()
    {
        receiveOnly?.ReleaseNativeState();
        receiveOnly = null;
    }

}
