using System.Runtime.InteropServices;
using System.Text;

namespace TabTty.Core;

// A terminal attempt stays bound to its original channel through the last
// consumer callback. The packet pump and delivery task serialize on creditGate.
internal sealed class NativeSshChannelStartup
{
    [StructLayout(LayoutKind.Sequential)]
    private struct State
    {
        internal uint Phase, Peer;
        internal ulong Generation, Fence;
    }
    private State state;
    private readonly byte[] packet = new byte[128];

    internal enum Decision { Wait, RequestShell, Ready, Refused, Drained, Stopped, FlushEof }
    private enum Event : uint { Accepted = 1, Refused, Delivered, Drain, EofDelivered }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_shell_begin")]
    private static extern ulong Begin(ref State state);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_shell_event")]
    private static extern Decision ShellEvent(ref State state, ulong attempt, Event operation, long position, int lifetime);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_shell_limit")]
    private static extern int DeliveryLimit(in State state, long delivered, int available);

    internal ulong BindTerminal()
    {
        ulong attempt = Begin(ref state);
        return attempt != 0 ? attempt : throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
    }

    internal int Limit(long delivered, int available) => DeliveryLimit(in state, delivered, available);

    internal void Reply(ulong attempt, bool accepted, long admitted, int lifetime)
    {
        var result = ShellEvent(ref state, attempt, accepted ? Event.Accepted : Event.Refused, admitted, lifetime);
        if (result == Decision.Refused) throw SessionProtocolErrors.Connection(SessionProtocolError.SshStartupRefused);
        if (result != Decision.Wait) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
    }

    internal void Drain(ulong attempt, long admitted)
    {
        if (ShellEvent(ref state, attempt, Event.Drain, admitted, 0) != Decision.Wait)
            throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
    }

    internal Decision Delivered(ulong attempt, long bytes, int lifetime, bool stopped, bool eof = false)
    {
        const int requestClose = 2;
        return ShellEvent(ref state, attempt, eof ? Event.EofDelivered : Event.Delivered,
            bytes, lifetime | (stopped ? requestClose : 0));
    }

    internal ReadOnlyMemory<byte> Open(uint id, uint window, uint maximum, bool sftp) =>
        Next(sftp ? 1u : 0u, id, window, maximum);

    internal ReadOnlyMemory<byte> Confirm(uint peer, string terminal = "", int columns = 0, int rows = 0, bool utf8 = false) =>
        Next(2, peer, terminal: Encoding.ASCII.GetBytes(terminal), columns: (uint)columns, rows: (uint)rows, utf8: utf8);

    internal ReadOnlyMemory<byte> RequestShell() => Next(3);

    internal static unsafe ReadOnlyMemory<byte> Resize(uint peer, int columns, int rows)
    {
        byte[] packet = new byte[39];
        fixed (byte* output = packet)
            if (BuildResize(peer, checked((uint)columns), checked((uint)rows), output) != 1)
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
        return packet;
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_resize")]
    private static extern unsafe int BuildResize(uint peer, uint columns, uint rows, byte* output);

    private unsafe ReadOnlyMemory<byte> Next(uint response, uint channel = 0, uint window = 0, uint maximum = 0,
        ReadOnlySpan<byte> terminal = default, uint columns = 0, uint rows = 0, bool utf8 = false)
    {
        fixed (byte* name = terminal, output = packet)
        {
            int length = Advance(ref state, response, channel, window, maximum, name, (uint)terminal.Length,
                columns, rows, utf8 ? 1u : 0u, output, (uint)packet.Length);
            if (length <= 0) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
            return packet.AsMemory(0, length);
        }
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_channel_startup")]
    private static extern unsafe int Advance(ref State state, uint response, uint channel, uint window, uint maximum,
        byte* name, uint nameLength, uint columns, uint rows, uint utf8, byte* output, uint capacity);
}
