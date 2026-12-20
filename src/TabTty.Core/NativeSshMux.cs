using System.Runtime.InteropServices;

namespace TabTty.Core;

// The packet reader owns the pump. Channel admission and reply correlation
// also run from writer callbacks and therefore share a separate short lock.
internal sealed class NativeSshMux
{
    internal enum Event
    {
        Timer = 0, Received = 2, Reply = 3, Defer = 4, Flush = 5,
        OpenControl = 6, Hold = 7, Drain = 8, Ready = 9
    }
    internal enum Decision { Wait = 0, Probe = 1, Rekey = 2, Backpressure = 4 }
    private enum Channel { Release = 1, Commit = 2, Complete = 3, Route = 4, Open = 5, LeaveWait = 6 }

    [StructLayout(LayoutKind.Sequential)]
    private struct Pump
    {
        internal long Last, Outstanding;
        internal uint Idle, Opening, DeferredCount, DeferredBytes, HeldCount, HeldBytes;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct Channels
    {
        internal uint Next, Active, TerminalPending, TransferPending;
        internal SshSessionWire.OpenState TerminalState;
        internal uint TerminalPeer;
        internal SshSessionWire.OpenState TransferState;
        internal uint TransferPeer, Waiting;
    }

    [Flags]
    private enum PollFlags { Starting = 1, Due = 2, Closed = 4 }

    private Pump pump;
    private Channels channels;
    private readonly object gate = new();

    internal Decision Advance(Event input, long value = 0, long interval = 0,
        bool starting = false, bool due = false, bool closed = false)
    {
        var flags = (starting ? PollFlags.Starting : 0) | (due ? PollFlags.Due : 0) | (closed ? PollFlags.Closed : 0);
        return Poll(ref pump, input, value, interval, flags) switch
        {
            -3 => throw SessionProtocolErrors.Limit(SessionProtocolError.SshControlLimit),
            -2 => throw SessionProtocolErrors.Connection(SessionProtocolError.SshLivenessFailed),
            < 0 => throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame),
            var decision => (Decision)decision
        };
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_reserve_transfer")]
    private static extern long ReserveTransfer(ref Channels channels, int closing, uint waiter);

    internal uint Reserve(bool closing, bool waiting)
    {
        lock (gate)
        {
            long result = ReserveTransfer(ref channels, closing ? 1 : 0, waiting ? 1u : 0);
            if (result == 0) throw new SftpException(SftpFailure.Capacity);
            return result < 0 ? 0 : checked((uint)result);
        }
    }

    internal void LeaveWait() => Apply(Channel.LeaveWait, 0);
    internal void Release(uint id) => Apply(Channel.Release, id);
    internal void Open(uint id) => Apply(Channel.Open, id);
    internal SshSessionWire.OpenState TerminalState { get { lock (gate) return channels.TerminalState; } }
    internal uint TerminalPeer { get { lock (gate) return channels.TerminalPeer; } }

    internal (SshSessionWire.OpenState State, uint Peer) Transfer(uint id)
    {
        lock (gate)
        {
            if (id == 0 || Step(ref channels, Channel.Route, id) == 0) return default;
            return (channels.TransferState, channels.TransferPeer);
        }
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_mux_route")]
    private static extern SshChannelFrame.Route Dispatch(ref Channels state, uint kind, uint id, uint value, int lifetime);

    internal SshChannelFrame.Route Route(SshChannelFrame frame, SshChannelClosure? closure)
    {
        lock (gate) return Dispatch(ref channels, frame.Kind, frame.Recipient, frame.Value, closure?.State ?? 0);
    }
    internal void Commit(uint id) => Apply(Channel.Commit, id);
    internal void Complete(uint id) => Apply(Channel.Complete, id);

    private void Apply(Channel input, uint id)
    {
        lock (gate)
            if (Step(ref channels, input, id) == 0)
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_poll")]
    private static extern int Poll(ref Pump state, Event input, long value, long interval, PollFlags flags);
    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_channels")]
    private static extern uint Step(ref Channels state, Channel input, uint id);
}
