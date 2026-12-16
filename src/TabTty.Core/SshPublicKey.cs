using System.Formats.Asn1;

namespace TabTty.Core;

public static class SshPublicKey
{
    internal static readonly string[] Signatures =
    [
        "ssh-ed25519", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "ecdsa-sha2-nistp521", "rsa-sha2-512", "rsa-sha2-256",
    ];

    public static void Validate(string format, ReadOnlySpan<byte> blob) =>
        _ = NativeSshKey.PublicParts(format, blob);

    internal static string VerifyProof(string negotiated, ReadOnlySpan<byte> blob, ReadOnlySpan<byte> bytes,
        ReadOnlySpan<byte> exchangeHash)
    {
        string format = negotiated is "rsa-sha2-256" or "rsa-sha2-512" ? "ssh-rsa" : negotiated;
        var parts = NativeSshKey.PublicParts(format, blob);
        var first = blob.Slice(parts.Offset, parts.Length);
        Span<byte> buffer = stackalloc byte[1024];
        int length = NativeSshKey.Proof(negotiated, bytes, parts.ModulusLength, buffer, out int split);
        var signature = buffer[..length];
        if (format == "ssh-ed25519")
        {
            OpenSsl.VerifyEd25519(first, signature, exchangeHash);
        }
        else if (format == "ssh-rsa")
        {
            var modulus = blob.Slice(parts.ModulusOffset, parts.ModulusLength);
            OpenSsl.VerifyRsa(modulus, first, negotiated == "rsa-sha2-512" ? "SHA512" : "SHA256",
                exchangeHash, signature);
        }
        else
        {
            var (group, digest) = format switch
            {
                "ecdsa-sha2-nistp256" => ("prime256v1", "SHA256"),
                "ecdsa-sha2-nistp384" => ("secp384r1", "SHA384"),
                "ecdsa-sha2-nistp521" => ("secp521r1", "SHA512"),
                _ => throw new InvalidDataException("Unsupported SSH public key."),
            };
            var der = new AsnWriter(AsnEncodingRules.DER);
            der.PushSequence();
            der.WriteIntegerUnsigned(signature[..split]);
            der.WriteIntegerUnsigned(signature[split..]);
            der.PopSequence();
            OpenSsl.VerifyEc(group, first, digest, exchangeHash, der.Encode());
        }
        return format;
    }
}
