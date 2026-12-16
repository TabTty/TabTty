using System.Buffers.Binary;
using System.Security.Cryptography;

namespace TabTty.Core;

internal sealed partial class SshPackets(Stream stream) : IDisposable
{
    private Direction? receive;
    private Direction? transmit;
    private readonly NativeDirection nativeReceive = new();
    private readonly NativeDirection nativeTransmit = new();
    public uint ReceivedSequence => nativeReceive.Sequence;
    public bool RekeyDue => nativeReceive.Due || nativeTransmit.Due;

    public void SetKeys(bool sending, byte[] key, byte[] nonce, bool strict, string cipher, string? mac, byte[] macKey)
    {
        var next = (sending ? nativeTransmit : nativeReceive).Install(key, nonce, sending, strict, cipher, mac, macKey);
        if (sending)
        {
            transmit?.Dispose();
            transmit = next;
        }
        else
        {
            receive?.Dispose();
            receive = next;
        }
    }

    public async ValueTask SendAsync(ReadOnlyMemory<byte> payload, CancellationToken token,
        CancellationToken admission = default, Action? committed = null, bool padCredentials = false)
    {
        byte[] protectedPacket = nativeTransmit.Seal(payload.Span, padCredentials, admission, committed);
        await stream.WriteAsync(protectedPacket, token).ConfigureAwait(false);
    }

    internal async ValueTask SendChannelAsync(ReadOnlyMemory<byte> payload, CancellationToken lifetime,
        CancellationToken admission, Action commitCredit, SshSendProgress progress, int count)
    {
        try
        {
            await SendAsync(payload, lifetime, admission, () => progress.Commit(count, commitCredit)).ConfigureAwait(false);
            progress.Submitted();
        }
        catch
        {
            progress.Failed();
            throw;
        }
    }

    public async ValueTask<byte[]> ReadAsync(CancellationToken token)
    {
        byte[] length = new byte[4];
        await stream.ReadExactlyAsync(length, token).ConfigureAwait(false);
        uint size = BinaryPrimitives.ReadUInt32BigEndian(length);
        var wire = new byte[nativeReceive.WireSize(size)];
        await stream.ReadExactlyAsync(wire, token).ConfigureAwait(false);
        return nativeReceive.Open(length, wire);
    }

    public void Dispose()
    {
        receive?.Dispose();
        transmit?.Dispose();
    }

    private sealed class Direction : IDisposable
    {
        public byte[] Key { get; }
        public byte[] Nonce { get; }
        public byte[] MacKey { get; }
        public OpenSsl.Ctr? Ctr { get; }
        public string? MacHash { get; }
        public int TagSize { get; }
        public Direction(byte[] key, byte[] nonce, bool sending, int tagSize, byte[] macKey)
        {
            Key = key;
            Nonce = nonce;
            MacKey = macKey;
            TagSize = tagSize;
            if (tagSize != 16)
            {
                MacHash = tagSize switch
                {
                    32 => "SHA256",
                    64 => "SHA512",
                    _ => throw SessionProtocolErrors.ProtectionFailure()
                };
                Ctr = new OpenSsl.Ctr(key, nonce, sending);
            }
        }
        public void Dispose()
        {
            CryptographicOperations.ZeroMemory(Key);
            CryptographicOperations.ZeroMemory(Nonce);
            CryptographicOperations.ZeroMemory(MacKey);
            Ctr?.Dispose();
        }
    }
}
