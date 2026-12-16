using System.Runtime.InteropServices;
using System.Security.Cryptography;

namespace TabTty.Core;

// Keep OpenSSL handles and their private library context in the caller. Rust
// binds the negotiated algorithms to the proof and derives both sets of keys.
internal static unsafe class NativeSshExchange
{
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate int Transform(OpenSsl.HashPart* input, nuint count, byte* output, nuint capacity);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate int Derive(int operation, byte* input, nuint length, byte* output, nuint capacity);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate int Check(byte* key, nuint keySize, byte* proof, nuint proofSize, byte* digest, nuint digestSize);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_exchange_parts")]
    private static extern int Exchange(byte* request, nuint length, byte* proposal, nuint proposalLength,
        byte* reply, nuint replyLength, byte* output, nuint capacity,
        Derive agree, Transform hash, Check verify);

    internal static (byte[] Host, byte[] Hash)
        Complete(SshAgreement agreement, string algorithm, ReadOnlySpan<byte> version, ReadOnlySpan<byte> clientInit,
            ReadOnlySpan<byte> serverInit, ReadOnlySpan<byte> sessionId, ReadOnlySpan<byte> reply,
            SshTrafficKeys transmit, SshTrafficKeys receive)
    {
        byte[]? verified = null;
        Exception? failure = null;

        int Agree(int operation, byte* peer, nuint length, byte* output, nuint capacity)
        {
            try
            {
                agreement.Derive(operation == 1, new(peer, checked((int)length)), new(output, checked((int)capacity)));
                return 1;
            }
            catch (Exception error) { failure = error; return 0; }
        }

        int Hash(OpenSsl.HashPart* parts, nuint count, byte* output, nuint capacity)
        {
            if (capacity != (nuint)agreement.HashSize || count is not (1 or 15)) return 0;
            try
            {
                OpenSsl.HashParts(agreement.Hash, new(parts, (int)count), new(output, agreement.HashSize));
                return 1;
            }
            catch (Exception error) { failure = error; return 0; }
        }

        int Verify(byte* key, nuint keySize, byte* proof, nuint proofSize, byte* digest, nuint digestSize)
        {
            try
            {
                var blob = new ReadOnlySpan<byte>(key, checked((int)keySize));
                SshPublicKey.VerifyProof(algorithm, blob, new(proof, checked((int)proofSize)),
                    new(digest, checked((int)digestSize)));
                verified = blob.ToArray();
                return 1;
            }
            catch (Exception error) { failure = error; return 0; }
        }

        using var request = new SshWriter();
        request.String(version);
        request.String(clientInit);
        request.String(agreement.PublicKey);
        request.String(sessionId);
        Span<byte> material = stackalloc byte[320];
        try
        {
            int length;
            fixed (byte* input = request.Span, proposal = serverInit, response = reply, output = material)
                length = Exchange(input, (nuint)request.Span.Length, proposal, (nuint)serverInit.Length,
                    response, (nuint)reply.Length, output, (nuint)material.Length, Agree, Hash, Verify);
            if (length <= 0 || length > material.Length || verified is null)
                throw SessionProtocolErrors.Invalid(SessionProtocolError.SshExchangeProof, failure);

            var keys = new SshReader(material[..length]);
            var exchangeHash = keys.String();
            transmit.Iv = keys.String().ToArray();
            receive.Iv = keys.String().ToArray();
            transmit.Key = keys.String().ToArray();
            receive.Key = keys.String().ToArray();
            transmit.MacKey = keys.String().ToArray();
            receive.MacKey = keys.String().ToArray();
            keys.End();
            return (verified, exchangeHash.ToArray());
        }
        finally { CryptographicOperations.ZeroMemory(material); }
    }
}
