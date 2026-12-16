using System.Runtime.InteropServices;
using System.Text;

namespace TabTty.Core;

internal static unsafe class NativeSshNegotiation
{
    [StructLayout(LayoutKind.Sequential)]
    internal struct Greeting
    {
        private uint total, lines, used;
        private fixed byte line[256];

        internal byte[] Take(int length)
        {
            fixed (byte* p = line) return new ReadOnlySpan<byte>(p, length).ToArray();
        }
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_greeting")]
    internal static extern int Identify(ref Greeting state, int input);

    [StructLayout(LayoutKind.Sequential)]
    private struct Name { public int Offset, Length; }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_negotiate")]
    private static extern int Negotiate(byte* client, int clientLength, byte* peer, int peerLength, Name* names, out int flags);

    internal static SshKeyExchange.Negotiation Choose(ReadOnlySpan<byte> client, ReadOnlySpan<byte> peer)
    {
        Name* names = stackalloc Name[6];
        int flags;
        fixed (byte* c = client, p = peer)
        {
            int result = Negotiate(c, client.Length, p, peer.Length, names, out flags);
            if (result != 0) throw SessionProtocolErrors.Invalid(result switch
            {
                1 => SessionProtocolError.SshNoKeyExchange,
                2 => SessionProtocolError.SshNoHostSignature,
                3 => SessionProtocolError.SshNoOutgoingCipher,
                4 => SessionProtocolError.SshNoIncomingCipher,
                5 => SessionProtocolError.SshNoOutgoingMac,
                6 => SessionProtocolError.SshNoIncomingMac,
                7 => SessionProtocolError.SshNoOutgoingCompression,
                8 => SessionProtocolError.SshNoIncomingCompression,
                _ => SessionProtocolError.SshNegotiation
            });
        }
        return new(Read(client, names[0]), Read(client, names[1]), Read(client, names[2]), Read(client, names[3]),
            names[4].Length == 0 ? null : Read(client, names[4]), names[5].Length == 0 ? null : Read(client, names[5]),
            (flags & 1) != 0, (flags & 2) != 0);
    }

    private static string Read(ReadOnlySpan<byte> proposal, Name name) =>
        Encoding.ASCII.GetString(proposal.Slice(name.Offset, name.Length));
}
