using System.Runtime.InteropServices;
using System.Text;

namespace TabTty.Core;

// Channel closure is independent of release of payloads, parsers and packet keys.
internal sealed class SshChannelClosure
{
    private readonly TaskCompletionSource protocolEnded = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private readonly TaskCompletionSource released = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private const int Eof = 1, Close = 2, SendClose = 4, Release = 8, PeerClose = 16;
    private int state;

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_channel_lifetime")]
    private static extern int Transition(ref int state, int operation);

    // Both exit calls run under the terminal's receive lock. Rust copies the
    // bounded signal during the call so neither side retains the peer packet.
    [StructLayout(LayoutKind.Sequential)]
    private unsafe struct ExitFacts
    {
        internal ulong StatusAt, SignalAt;
        internal uint Status, HasStatus, SignalLength;
        internal fixed byte Signal[64];
    }

    private ExitFacts exit;

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_exit_record")]
    private static extern unsafe int Record(ref ExitFacts facts, in SshChannelFrame frame, byte* packet, nuint size, long admitted);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_exit_read")]
    private static extern unsafe int Read(in ExitFacts facts, long delivered, out long status, byte* signal);

    internal unsafe void RecordExit(in SshChannelFrame frame, byte[] packet, long admitted)
    {
        fixed (byte* data = packet) _ = Record(ref exit, in frame, data, (nuint)packet.Length, admitted);
    }

    internal unsafe SshRemoteExit ExitAt(long delivered)
    {
        byte* signal = stackalloc byte[64];
        int length = Read(in exit, delivered, out long status, signal);
        return new(status < 0 ? null : (uint)status, length == 0 ? null : Encoding.ASCII.GetString(signal, length));
    }

    private bool Apply(int operation)
    {
        while (true)
        {
            int before = Volatile.Read(ref state);
            int after = before;
            if (Transition(ref after, operation) == 0) return false;
            if (Interlocked.CompareExchange(ref state, after, before) == before) return true;
        }
    }
    private Exception? failure;

    internal int State => Volatile.Read(ref state);
    internal bool PeerClosed => (State & PeerClose) != 0;
    internal bool ReceiveEnded => (State & Eof) != 0;
    internal bool CloseRequested => (State & Close) != 0;
    internal Task ProtocolEnded => protocolEnded.Task;
    internal Task ActualRelease => released.Task;
    internal Exception? Failure => Volatile.Read(ref failure);

    internal void ReceiveClose() => Apply(PeerClose);
    internal void ReceiveEof() => Apply(Eof);
    internal void RecordFailure(Exception cause) => Interlocked.CompareExchange(ref failure, cause, null);
    internal void EndProtocol() => protocolEnded.TrySetResult();
    internal bool RequestClose() => Apply(Close);
    internal bool ScheduleClosePacket() => Apply(SendClose);
    internal bool BeginRelease() => Apply(Release);
    internal void EndRelease() => released.TrySetResult();
}
