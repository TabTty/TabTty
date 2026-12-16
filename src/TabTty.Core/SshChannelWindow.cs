using System.Runtime.InteropServices;

namespace TabTty.Core;

internal sealed class SshChannelWindow(int capacity, int maximumPacket)
{
    [StructLayout(LayoutKind.Sequential)]
    private struct Window
    {
        public uint Capacity, MaximumPacket, PeerReceive, Consumed, Pending, RemainingSend, ReservedSend, PeerMaximum;
        public ulong Generation;
        public uint GrantIssued;
    }
    private Window window = new() { Capacity = (uint)capacity, MaximumPacket = (uint)maximumPacket, PeerReceive = (uint)capacity };
    private enum Operation { Open, Reserve, CommitSend, CancelSend, AddSend, Receive, Consume, CommitGrant, CompleteGrant }
    [Flags]
    private enum SendFlags { Rekey = 1, Closed = 2 }

    internal void Open(uint window, uint packet) => Apply(Operation.Open, window, packet);
    internal int ReserveSend(int requested) => Apply(Operation.Reserve, checked((uint)requested));
    internal int Send(ref SshSendProgress.Cursor cursor, int total, SshSendProgress.PacketEvent action,
        int value, bool closed, bool rekey = false) =>
        ChangeSend(ref window, ref cursor, total, action, value,
            (closed ? SendFlags.Closed : 0) | (rekey ? SendFlags.Rekey : 0));
    internal void AddSend(uint amount) => Apply(Operation.AddSend, amount);
    internal void AcceptReceive(int bytes) => Apply(Operation.Receive, checked((uint)bytes));
    internal int Consume(int bytes) => Apply(Operation.Consume, checked((uint)bytes));
    internal void CommitGrant(int bytes) => Apply(Operation.CommitGrant, checked((uint)bytes));
    internal int CompleteGrant() => Apply(Operation.CompleteGrant, 0);

    private int Apply(Operation operation, uint amount, uint packet = 0)
    {
        int result = Change(ref window, operation, amount, packet);
        if (result >= 0) return result;
        throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelWindow);
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_channel_window")]
    private static extern int Change(ref Window window, Operation operation, uint amount, uint packet);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_channel_send")]
    private static extern int ChangeSend(ref Window window, ref SshSendProgress.Cursor cursor,
        int total, SshSendProgress.PacketEvent action, int value, SendFlags flags);
}
