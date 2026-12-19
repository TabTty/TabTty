namespace TabTty.Core;

// The session orders recording parts and owns their files. All selected
// formats share the interval of the session's terminal.
internal sealed class TerminalRecordings
{
    private readonly TerminalOutput terminal;
    private readonly bool raw, text, recordTerminal;
    private readonly Action refuse;
    private int fileInterval;

    public TerminalRecordings(TerminalOutput terminal, ConnectionProfile profile, Action refuse)
    {
        this.terminal = terminal;
        this.refuse = refuse;
        raw = profile.RecordRaw;
        text = profile.RecordText;
        recordTerminal = profile.RecordTerminal;
        if (recordTerminal) terminal.SetRecordingThreshold(profile.TerminalUnwrittenCellThreshold);
    }

    public void Start(SessionRecording recording, int interval)
    {
        if (fileInterval != 0) throw new InvalidDataException("A recording interval is already active.");
        var sinks = new RecordingSinks
        {
            Text = text ? value => recording.Enqueue(RecordingFormat.Text, value) : null,
            Terminal = recordTerminal ? value => recording.Enqueue(RecordingFormat.Terminal, value) : null
        };
        terminal.BeginPart(interval, raw ? PublishRaw : null, sinks,
            () => recording.MarkIncomplete(RecordingFailure.ResourceLimit));
        fileInterval = interval;

        void PublishRaw(int owner, ReadOnlySpan<byte> bytes)
        {
            if (owner != fileInterval) throw new InvalidOperationException("The Raw recording part is unavailable.");
            recording.EnqueueRaw(bytes);
        }
    }

    public void Receive(TerminalReceiveSource source, byte[] payload, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        for (int offset = 0; offset < payload.Length; offset += TerminalOutput.ReceiveBatchBytes)
        {
            var batch = payload.AsSpan(offset, Math.Min(TerminalOutput.ReceiveBatchBytes, payload.Length - offset));
            if (!terminal.TryReceive(source, batch, token))
            {
                refuse();
                terminal.Receive(source, batch, token);
            }
        }
    }

    public void Echo(ReadOnlySpan<byte> payload, ResourceReservation? prepaid)
    {
        if (terminal.TryEcho(payload, prepaid)) return;
        refuse();
        terminal.EchoUtf8(payload);
    }

    public void CompleteReceive()
    {
        if (terminal.TryCompleteReceive()) return;
        refuse();
        if (!terminal.TryCompleteReceive()) throw new ResourceLimitException();
    }

    public void End(int interval, bool abort)
    {
        if (fileInterval == 0) return;
        terminal.EndPart(fileInterval, interval, abort);
        fileInterval = 0;
    }
}
