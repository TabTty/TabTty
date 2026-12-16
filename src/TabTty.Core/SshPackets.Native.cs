using System.Runtime.InteropServices;
using System.Security.Cryptography;

namespace TabTty.Core;

internal sealed partial class SshPackets
{
    // Each direction has its own key lifetime and sequence. The callback never
    // crosses an await or retains pointers into a native or managed buffer.
    private sealed unsafe class NativeDirection
    {
        [StructLayout(LayoutKind.Sequential)]
        private struct Traffic
        {
            public ulong Bytes, Packets, Blocks;
            public uint Sequence, Due, TagSize;
        }

        private enum Primitive { Random, Ctr, Sign, Verify, Seal, Open }
        [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
        private delegate int Crypto(Primitive action, byte* header, byte* input, byte* output,
            nuint length, byte* tag);

        [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_packet_size")]
        private static extern int BodySize(uint length, int tagSize, int send, int credentials);

        [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_packet_install")]
        private static extern int InstallKeys(ref Traffic state, int strict, byte* cipher, nuint cipherSize,
            byte* mac, nuint macSize, int keySize, int ivSize, int macKeySize);

        [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_packet")]
        private static extern int Process(ref Traffic state, byte* header, byte* body, int size,
            byte* wire, int wireSize, int payloadLength, byte* nonce, Crypto crypto);

        private Traffic traffic;
        private Direction? keys;
        private readonly Crypto crypto;
        public NativeDirection() => crypto = Apply;
        public uint Sequence => traffic.Sequence;
        public bool Due => traffic.Due != 0;
        private int TagSize => keys?.TagSize ?? 0;

        public Direction Install(byte[] key, byte[] nonce, bool sending, bool strict, string cipher, string? mac, byte[] macKey)
        {
            // A failed provider setup must leave this direction on its old keys and sequence.
            Traffic next = traffic;
            byte[] cipherName = System.Text.Encoding.ASCII.GetBytes(cipher);
            byte[] macName = System.Text.Encoding.ASCII.GetBytes(mac ?? "");
            int tagSize;
            fixed (byte* c = cipherName, m = macName)
                tagSize = InstallKeys(ref next, strict ? 1 : 0, c, (nuint)cipherName.Length, m, (nuint)macName.Length,
                    key.Length, nonce.Length, macKey.Length);
            if (tagSize < 0) throw SessionProtocolErrors.ProtectionFailure();
            var direction = new Direction(key, nonce, sending, tagSize, macKey);
            keys = direction;
            traffic = next;
            return direction;
        }

        public int WireSize(uint size)
        {
            int body = BodySize(size, TagSize, 0, 0);
            if (body < 0) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshPacketFraming);
            return body + TagSize;
        }

        public byte[] Seal(ReadOnlySpan<byte> payload, bool credentials, CancellationToken admission, Action? commit)
        {
            int n = BodySize((uint)payload.Length, TagSize, 1, credentials ? 1 : 0);
            if (n == -3) throw new InvalidOperationException("SSH credentials require encrypted transport.");
            if (n < 0) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshPacketFraming);
            byte[] packet = new byte[4 + n + TagSize];
            byte[] body = new byte[n];
            try
            {
                payload.CopyTo(body.AsSpan(1));
                admission.ThrowIfCancellationRequested();
                commit?.Invoke();
                Transform(packet.AsSpan(0, 4), body, packet.AsSpan(4), payload.Length);
                return packet;
            }
            finally { CryptographicOperations.ZeroMemory(body); }
        }

        public byte[] Open(byte[] header, byte[] packet)
        {
            // The wire buffer is private to this read. Authenticate and decrypt
            // in place, then copy only the validated payload for the caller.
            var body = packet.AsSpan(0, packet.Length - TagSize);
            try
            {
                int n = Transform(header, body, packet, 0);
                return body.Slice(1, n).ToArray();
            }
            finally { CryptographicOperations.ZeroMemory(body); }
        }

        private int Transform(Span<byte> header, Span<byte> body, Span<byte> wire, int payload)
        {
            fixed (byte* h = header, b = body, w = wire, nonce = keys?.Nonce)
            {
                int n = Process(ref traffic, h, b, body.Length, w, wire.Length, payload, nonce, crypto);
                if (n == -2) throw SessionProtocolErrors.ProtectionFailure();
                if (n <= 0) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshPacketFraming);
                return n;
            }
        }

        private int Apply(Primitive action, byte* header, byte* input, byte* output, nuint length, byte* tag)
        {
            try
            {
                int size = checked((int)length);
                if (action == Primitive.Random) { OpenSsl.Fill(new Span<byte>(output, size)); return 1; }
                if (keys is null) return 0;
                var aad = new ReadOnlySpan<byte>(header, 4);
                var data = new ReadOnlySpan<byte>(input, size);
                var proof = new Span<byte>(tag, keys.TagSize);
                switch (action)
                {
                    case Primitive.Ctr:
                        keys.Ctr!.Transform(data, new Span<byte>(output, size));
                        break;
                    case Primitive.Sign:
                    case Primitive.Verify:
                        var mac = OpenSsl.Hmac(keys.MacHash!, keys.MacKey, data);
                        if (action == Primitive.Verify) return CryptographicOperations.FixedTimeEquals(mac, proof) ? 1 : 0;
                        mac.CopyTo(proof);
                        break;
                    case Primitive.Seal:
                    case Primitive.Open:
                        OpenSsl.Gcm(action == Primitive.Seal, keys.Key, keys.Nonce, aad, data, new Span<byte>(output, size), proof);
                        break;
                    default: return 0;
                }
                return 1;
            }
            catch (Exception) { return 0; } // Exceptions cannot unwind across the C ABI.
        }
    }
}
