using System.Runtime.InteropServices;
using System.Text;

namespace TabTty.Core;

// Only public components and signatures cross this boundary. The key handle
// stays in the private OpenSSL context.
internal static unsafe class NativeSshKey
{
    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_public_blob")]
    private static extern int EncodePublic(byte* algorithm, nuint length, byte* first, nuint one,
        byte* second, nuint two, byte* output, nuint capacity);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_public_parts")]
    private static extern int DecodePublic(byte* algorithm, nuint length, byte* blob, nuint size, int* parts);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_proof_parts")]
    private static extern int DecodeProof(byte* algorithm, nuint length, byte* encoded, nuint size,
        nuint modulusWidth, byte* output, nuint capacity, int* split);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_ecdsa_signature")]
    private static extern int EncodeEcSignature(byte* algorithm, nuint length, byte* r, nuint one,
        byte* s, nuint two, byte* output, nuint capacity);

    internal static byte[] EcSignature(string algorithm, ReadOnlySpan<byte> r, ReadOnlySpan<byte> s)
    {
        byte[] name = Encoding.ASCII.GetBytes(algorithm);
        Span<byte> output = stackalloc byte[2 * (4 + 67)];
        fixed (byte* type = name, a = r, b = s, signature = output)
        {
            int count = EncodeEcSignature(type, (nuint)name.Length, a, (nuint)r.Length,
                b, (nuint)s.Length, signature, (nuint)output.Length);
            if (count <= 0 || count > output.Length) throw new InvalidDataException("Invalid SSH signature.");
            return output[..count].ToArray();
        }
    }

    internal static int Proof(string algorithm, ReadOnlySpan<byte> encoded, int modulusWidth,
        Span<byte> destination, out int split)
    {
        byte[] name = Encoding.ASCII.GetBytes(algorithm);
        int position;
        fixed (byte* type = name, proof = encoded, output = destination)
        {
            int count = DecodeProof(type, (nuint)name.Length, proof, (nuint)encoded.Length,
                (nuint)modulusWidth, output, (nuint)destination.Length, &position);
            if (count <= 0 || count > destination.Length) throw new InvalidDataException("Invalid SSH signature.");
            split = position;
            return count;
        }
    }

    internal static (int Offset, int Length, int ModulusOffset, int ModulusLength) PublicParts(
        string format, ReadOnlySpan<byte> blob)
    {
        if (format.Length > 64) throw new InvalidDataException("Invalid SSH public key format.");
        byte[] name = Encoding.ASCII.GetBytes(format);
        int* parts = stackalloc int[4];
        fixed (byte* type = name, data = blob)
        {
            if (DecodePublic(type, (nuint)name.Length, data, (nuint)blob.Length, parts) != 1)
                throw new InvalidDataException("Invalid SSH public key.");
        }
        return (parts[0], parts[1], parts[2], parts[3]);
    }

    internal static byte[] PublicBlob(string algorithm, ReadOnlySpan<byte> first, ReadOnlySpan<byte> second = default)
    {
        byte[] name = Encoding.ASCII.GetBytes(algorithm);
        Span<byte> output = stackalloc byte[2100];
        fixed (byte* type = name, a = first, b = second, blob = output)
        {
            int count = EncodePublic(type, (nuint)name.Length, a, (nuint)first.Length,
                b, (nuint)second.Length, blob, (nuint)output.Length);
            if (count <= 0 || count > output.Length) throw new InvalidDataException("Invalid SSH public key.");
            return output[..count].ToArray();
        }
    }
}
