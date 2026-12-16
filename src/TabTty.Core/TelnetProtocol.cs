namespace TabTty.Core;

public sealed class TelnetProtocol : IDisposable
{
    internal const int ControlLimit = 64 * 1024;
    private readonly NativeTelnetNegotiation native;
    internal NativeTelnetNegotiation Negotiation => native;

    public void Dispose() => native.Dispose();

    public TelnetProtocol(string terminalType, ushort columns, ushort rows, bool initiateBinary = false)
    {
        if (terminalType.Length is 0 or > 64 || terminalType.Any(character => character is < '!' or > '~'))
            throw new ArgumentException("Invalid Telnet terminal type.", nameof(terminalType));
        native = new(terminalType, columns, rows, initiateBinary);
    }

    public bool RemoteEcho => native.RemoteEcho;

    public byte[] Start() => native.Start();

    public (byte[] Payload, byte[] Reply) Receive(ReadOnlySpan<byte> bytes)
    {
        if (bytes.IsEmpty) return ([], []);
        if (bytes.Length > NativeTelnetNegotiation.MaxRead)
        {
            using var body = new MemoryStream(bytes.Length);
            using var replies = new MemoryStream();
            while (!bytes.IsEmpty)
            {
                int count = Math.Min(bytes.Length, NativeTelnetNegotiation.MaxRead);
                var part = ReceiveBlock(bytes[..count]);
                if (replies.Length + part.Reply.Length > ControlLimit)
                    throw SessionProtocolErrors.Limit(SessionProtocolError.TelnetControlLimit);
                body.Write(part.Payload);
                replies.Write(part.Reply);
                bytes = bytes[count..];
            }
            return (body.ToArray(), replies.ToArray());
        }
        return ReceiveBlock(bytes);
    }

    private (byte[] Payload, byte[] Reply) ReceiveBlock(ReadOnlySpan<byte> bytes)
    {
        var result = native.Decode(bytes, false, out var failure);
        if (failure is not null) throw failure;
        return (result.Body, result.Reply);
    }

    public byte[] CompleteReceive()
    {
        byte[] tail = CompleteReceive(out var failure);
        if (failure is not null) throw failure;
        return tail;
    }

    internal byte[] CompleteReceive(out InvalidDataException? failure)
    {
        return native.Finish(out failure);
    }

    public byte[] EncodeInput(ReadOnlySpan<byte> input) => CaptureInputFraming().Encode(input);

    internal InputFraming CaptureInputFraming() => new(native.LocalBinary);

    internal readonly record struct InputFraming(bool Binary)
    {
        internal int PayloadPrefix(ReadOnlySpan<byte> input, int confirmedWireBytes)
        {
            NativeTelnetNegotiation.Frame(input, Binary, input.Length, confirmedWireBytes, [], [], out int consumed);
            return consumed;
        }

        internal bool CanInterrupt(ReadOnlySpan<byte> input, int confirmed, int pending) =>
            NativeTelnetNegotiation.Boundary(input, Binary, confirmed, pending, out _);

        internal int CompleteThrough(ReadOnlySpan<byte> input, int confirmed)
        {
            NativeTelnetNegotiation.Boundary(input, Binary, confirmed, 0, out int completeThrough);
            return completeThrough;
        }

        internal int WirePrefix(ReadOnlySpan<byte> input, int payloadBytes)
        {
            return NativeTelnetNegotiation.Frame(input, Binary, payloadBytes, int.MaxValue, [], [], out _);
        }

        internal byte[] Encode(ReadOnlySpan<byte> input, Span<int> boundaries = default, byte[]? reusable = null)
        {
            int length = WirePrefix(input, input.Length);
            if (reusable is not null && length == input.Length && boundaries.IsEmpty) return reusable;
            byte[] output = new byte[length];
            NativeTelnetNegotiation.Frame(input, Binary, input.Length, int.MaxValue, output, boundaries, out _);
            return output;
        }
    }

    public byte[] SetWindowSize(ushort width, ushort height)
    {
        return native.Resize(width, height);
    }

    public byte[] AreYouThere() => NativeTelnetNegotiation.Command(NativeTelnetNegotiation.Control.AreYouThere);
    public byte[] Break() => NativeTelnetNegotiation.Command(NativeTelnetNegotiation.Control.Break);
}
