using System.Runtime.InteropServices;

namespace TabTty.Core;

internal enum ChannelCommand : uint { None, Data, Adjust, Close, Accept, Reject, KeepAlive }
internal enum SshExitKind : uint { None, Status, Signal }

internal sealed record SshRemoteExit(uint? Status = null, string? Signal = null)
{
    public override string ToString() =>
        (Status is { } code ? $"\nexit-status: {code}" : "") +
        (Signal is { } name ? $"\nexit-signal: {name}" : "");
}

// Payload offsets borrow the current packet. Never retain them across reads.
[StructLayout(LayoutKind.Sequential)]
internal struct SshChannelFrame
{
    internal enum Target { Invalid = -1, Terminal, Transfer }
    internal enum Route { Invalid = -1, Confirm = 1, Refuse, Credit, Payload, Discard, Eof, Close, Request, Success, Failure, StandardError, Ignore, CloseLateOpen }

    internal uint Recipient, Value, Window, Maximum;
    private int offset, length;
    internal ChannelCommand Response;
    internal SshExitKind Exit;
    internal uint Kind;

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_channel_message")]
    private static extern unsafe int Encode(ChannelCommand command, uint peer, uint grant, byte* input,
        nuint length, byte* output, nuint capacity);

    internal static unsafe SshWriter Message(ChannelCommand command, uint peer, ReadOnlySpan<byte> payload = default,
        uint grant = 0)
    {
        int capacity = checked(payload.Length + 32);
        var packet = new SshWriter(capacity);
        fixed (byte* input = payload)
        fixed (byte* output = packet.GetOutput(capacity))
        {
            int length = Encode(command, peer, grant, input, (nuint)payload.Length, output, (nuint)capacity);
            return packet.CommitMessage(length, capacity, SessionProtocolError.SshChannelFrame);
        }
    }

    internal ReadOnlySpan<byte> Payload(byte[] packet) => packet.AsSpan(offset, length);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_channel_decode")]
    private static extern unsafe Target Decode(byte* packet, nuint length, out SshChannelFrame frame);

    internal static unsafe SshChannelFrame Read(byte[] packet, out Target target)
    {
        fixed (byte* data = packet)
        {
            target = Decode(data, (nuint)packet.Length, out var frame);
            if (target == Target.Invalid)
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
            return frame;
        }
    }
}
