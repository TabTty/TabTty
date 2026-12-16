using System.Security.Cryptography;

namespace TabTty.Core;

public sealed record SshHostKey(SshDestination Destination, string Format, ReadOnlyMemory<byte> PublicBlob,
    string Fingerprint);

internal sealed record SshNegotiatedAlgorithms(string KeyExchange, string HostKey, string TransmitCipher, string? TransmitMac,
    string ReceiveCipher, string? ReceiveMac, bool StrictKeyExchange)
{
    public override string ToString() =>
        $"{KeyExchange}\n{HostKey}\nTX {TransmitCipher} {TransmitMac}\nRX {ReceiveCipher} {ReceiveMac}\nStrict KEX {StrictKeyExchange}";
}

// One direction owns its material until SshPackets takes it at NEWKEYS.
internal sealed class SshTrafficKeys : IDisposable
{
    internal byte[] Iv { get; set; } = [];
    internal byte[] Key { get; set; } = [];
    internal byte[] MacKey { get; set; } = [];

    internal void Install(SshPackets packets, bool sending, bool strict, string cipher, string? mac)
    {
        packets.SetKeys(sending, Key, Iv, strict, cipher, mac, MacKey);
        Iv = Key = MacKey = [];
    }

    public void Dispose()
    {
        CryptographicOperations.ZeroMemory(Iv);
        CryptographicOperations.ZeroMemory(Key);
        CryptographicOperations.ZeroMemory(MacKey);
    }
}

internal sealed partial class SshKeyExchange(SshPackets packets, SshDestination destination, IReadOnlyList<string> approvedFormats)
{
    private byte[]? serverVersion;
    private byte[]? sessionId;
    private bool strict;
    private long lastExchange;
    private readonly string[] hostSignatures = SshPublicKey.Signatures
        .OrderByDescending(name => approvedFormats.Contains(name.StartsWith("rsa-sha2-", StringComparison.Ordinal) ?
            "ssh-rsa" : name)).ToArray();
    public ReadOnlyMemory<byte> SessionId => sessionId ?? throw new InvalidOperationException("SSH keys are not established.");
    public SshNegotiatedAlgorithms? Algorithms { get; private set; }

    [System.Runtime.InteropServices.DllImport("tabtty_terminal", EntryPoint = "tc_ssh_rekey_due")]
    private static extern int RekeyDue(long elapsed, int packetLimit);
    public bool IsDue => RekeyDue(Environment.TickCount64 - lastExchange, packets.RekeyDue ? 1 : 0) != 0;


    public async Task IdentifyAsync(Stream stream, CancellationToken token)
    {
        NativeSshNegotiation.Greeting state = default;
        int count = NativeSshNegotiation.Identify(ref state, -2);
        await stream.WriteAsync(state.Take(count), token).ConfigureAwait(false);
        byte[] one = new byte[1];
        do
        {
            int read = await stream.ReadAsync(one, token).ConfigureAwait(false);
            count = NativeSshNegotiation.Identify(ref state, read == 0 ? -1 : one[0]);
            if (read == 0) throw new EndOfStreamException();
            if (count < 0) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshInvalidIdentification);
        } while (count == 0);
        serverVersion = state.Take(count);
    }

    private SshHostKey FinishExchange(Negotiation choice, byte[] hostBlob)
    {
        var (exchange, host, outgoing, incoming, outgoingMac, incomingMac, _, _) = choice;
        lastExchange = Environment.TickCount64;
        Algorithms = new(exchange, host, outgoing, outgoingMac, incoming, incomingMac, strict);
        Span<byte> hash = stackalloc byte[32];
        OpenSsl.Sha256(hostBlob, hash);
        string format = host.StartsWith("rsa-sha2-", StringComparison.Ordinal) ? "ssh-rsa" : host;
        return new SshHostKey(destination, format, hostBlob, "SHA256:" + Convert.ToBase64String(hash).TrimEnd('='));
    }

    internal sealed record Negotiation(string Exchange, string Host, string Outgoing, string Incoming,
        string? OutgoingMac, string? IncomingMac, bool Strict, bool DiscardGuess);
}
