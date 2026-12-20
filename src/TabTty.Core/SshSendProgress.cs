using System.Runtime.InteropServices;

namespace TabTty.Core;

internal readonly record struct SshSendRange(int Offset, int Length);

internal readonly record struct SshSendState(int TotalBytes, int DefiniteBytes, SshSendRange? Pending,
    SshSendRange? Uncertain, bool Settled)
{
    internal SshSendRange Uncommitted
    {
        get
        {
            int offset = DefiniteBytes + ((Pending ?? Uncertain)?.Length ?? 0);
            return new(offset, TotalBytes - offset);
        }
    }
}

// One contiguous prefix and at most one committed packet belong to this send.
// Observers can stop waiting independently of the actual packet writer.
internal sealed class SshSendProgress(int length)
{
    private readonly object gate = new();
    private SshSendState state = new(length, 0, null, null, false);
    private TaskCompletionSource? changed;

    internal SshSendState State { get { lock (gate) return state; } }

    internal Task WaitForChangeAsync(SshSendState observed, CancellationToken token)
    {
        Task signal;
        lock (gate)
        {
            if (state != observed || state.Settled) return Task.CompletedTask;
            signal = (changed ??= new(TaskCreationOptions.RunContinuationsAsynchronously)).Task;
        }
        return signal.WaitAsync(token);
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct Counts
    {
        public int Confirmed, Pending, Uncertain, Settled;
        public Outcome Result;
    }
    internal enum PacketEvent { Reserve, Commit, Submitted, Failed, Settle }
    internal enum Outcome { Resume, Complete, Uncertain, FinalUncertain, Interrupted }
    [StructLayout(LayoutKind.Sequential)]
    internal struct Cursor
    {
        public Counts Counts;
        public ulong Generation;
        public int Reserved;
        public int FinalPacket;
    }
    private Cursor cursor;
    private SshChannelWindow? channel;
    private object? channelGate;
    private Func<bool>? accepts;
    private bool transfer;

    internal Outcome Result { get { lock (gate) return cursor.Counts.Result; } }
    internal bool FinalPacket { get { lock (gate) return cursor.FinalPacket != 0; } }
    internal const int AwaitRekey = -2;

    // The packet writer owns the cursor. Take the same channel lock used by
    // CLOSE, WINDOW_ADJUST and the final admission callback, then the observer lock.
    internal int Reserve(SshChannelWindow window, object sync, int end, Func<bool> canSend,
        bool rekey, bool isTransfer = false)
    {
        lock (sync)
        lock (gate)
        {
            int count = window.Send(ref cursor, state.TotalBytes, PacketEvent.Reserve, end, !canSend(), rekey);
            if (count == -3) throw Closed(isTransfer);
            if (count == AwaitRekey) return count;
            if (count < 0) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelWindow);
            channel = window;
            channelGate = sync;
            accepts = canSend;
            transfer = isTransfer;
            return count;
        }
    }

    private static Exception Closed(bool transfer) => transfer
        ? new SftpException(SftpFailure.Disconnected)
        : SessionProtocolErrors.Connection(SessionProtocolError.SshChannelClosed);

    [DllImport("tabtty_terminal", EntryPoint = "tc_packet_progress")]
    private static extern int Update(ref Counts counts, int total, PacketEvent action, int count);

    internal void Commit(int count, Action commitCredit) => Report(PacketEvent.Commit, count, commitCredit);
    internal void Submitted() => Report(PacketEvent.Submitted);
    internal void Failed() => Report(PacketEvent.Failed);
    internal void Settle() => Report(PacketEvent.Settle);

    private void Report(PacketEvent action, int count = 0, Action? commitCredit = null)
    {
        lock (channelGate ?? gate)
        lock (gate)
        {
            bool closed = action == PacketEvent.Commit && accepts?.Invoke() == false;
            if (!closed) commitCredit?.Invoke();
            int result = channel is null
                ? Update(ref cursor.Counts, state.TotalBytes, action, count)
                : channel.Send(ref cursor, state.TotalBytes, action, count, closed);
            if (result == -3) throw Closed(transfer);
            if (result != 0)
                throw new InvalidOperationException("Invalid SSH packet submission transition.");
            if (action == PacketEvent.Settle)
            {
                channel = null;
                channelGate = null;
                accepts = null;
            }
            Counts counts = cursor.Counts;
            var next = new SshSendState(state.TotalBytes, counts.Confirmed,
                counts.Pending == 0 ? null : new(counts.Confirmed, counts.Pending),
                counts.Uncertain == 0 ? null : new(counts.Confirmed, counts.Uncertain),
                counts.Settled != 0);
            if (state == next) return;
            state = next;
            changed?.TrySetResult();
            changed = null;
        }
    }
}
