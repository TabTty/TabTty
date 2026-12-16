using System.Runtime.InteropServices;
using System.Text;

namespace TabTty.Core;

internal sealed class SshAgreement : IDisposable
{
    private readonly OpenSsl.Key key;
    private readonly OpenSsl.Key? kem;
    private readonly string? curve;
    private readonly bool finiteField;
    public string Hash { get; }
    public int HashSize { get; }
    public byte[] PublicKey { get; }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_kex_digest")]
    private static extern int DigestSize(byte[] method, nuint length);

    public SshAgreement(string method)
    {
        var name = Encoding.ASCII.GetBytes(method);
        HashSize = DigestSize(name, (nuint)name.Length);
        Hash = HashSize switch
        {
            32 => "SHA256", 48 => "SHA384", 64 => "SHA512",
            _ => throw new InvalidDataException("Unsupported SSH key exchange.")
        };
        curve = method switch
        {
            "curve25519-sha256" or "curve25519-sha256@libssh.org" or "mlkem768x25519-sha256" => null,
            "ecdh-sha2-nistp256" => "prime256v1",
            "ecdh-sha2-nistp384" => "secp384r1",
            "ecdh-sha2-nistp521" => "secp521r1",
            "diffie-hellman-group14-sha256" => "modp_2048",
            "diffie-hellman-group16-sha512" => "modp_4096",
            _ => throw new InvalidDataException("Unsupported SSH key exchange.")
        };
        finiteField = method.StartsWith("diffie-hellman-", StringComparison.Ordinal);
        key = curve is null ? OpenSsl.GenerateX25519() : OpenSsl.GenerateGroup(finiteField ? "DH" : "EC", curve);
        try
        {
            if (method == "mlkem768x25519-sha256") kem = OpenSsl.GenerateMlKem768();
            PublicKey = EncodePublic(method, finiteField ? OpenSsl.DhPublic(key) :
                curve is null ? OpenSsl.PublicX25519(key) : OpenSsl.GroupPublic(key),
                kem is null ? [] : OpenSsl.EncodedPublic(kem, 1184));
        }
        catch
        {
            kem?.Dispose();
            key.Dispose();
            throw;
        }
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_kex_public")]
    private static unsafe extern int KexPublic(byte* method, nuint length, byte* key, nuint size,
        byte* kem, nuint kemSize, byte* output, nuint capacity);

    private static unsafe byte[] EncodePublic(string method, byte[] key, byte[] kem)
    {
        byte[] name = Encoding.ASCII.GetBytes(method);
        Span<byte> buffer = stackalloc byte[1216];
        fixed (byte* m = name, k = key, extra = kem, output = buffer)
        {
            int size = KexPublic(m, (nuint)name.Length, k, (nuint)key.Length, extra, (nuint)kem.Length, output, (nuint)buffer.Length);
            if (size <= 0) throw new InvalidDataException("Invalid SSH exchange value.");
            return buffer[..size].ToArray();
        }
    }

    public void Derive(bool decapsulate, ReadOnlySpan<byte> peer, Span<byte> secret)
    {
        if (decapsulate) OpenSsl.DecapsulateMlKem768(kem ?? throw new InvalidDataException(), peer, secret);
        else if (finiteField) OpenSsl.AgreeDh(key, curve!, peer, secret);
        else if (curve is null) OpenSsl.AgreeX25519(key, peer, secret);
        else OpenSsl.AgreeEc(key, curve, peer, secret);
    }

    public void Dispose()
    {
        key.Dispose();
        kem?.Dispose();
    }
}
