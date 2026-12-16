using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace TabTty.Core;

// One instance per native session. SessionTransport holds protocolGate during calls.
internal sealed unsafe class NativeTelnetNegotiation : SafeHandleZeroOrMinusOneIsInvalid
{
    private const string Library = "tabtty_terminal";
    private enum ParseStatus
    {
        Success = 0,
        MalformedCommand = -1,
        MetadataLimit = -2,
        MalformedSubnegotiation = -3,
        SubnegotiationLimit = -4,
        ReplyLimit = -5,
        Incomplete = -6
    }
    private readonly int[] events = new int[513];
    internal const int MaxRead = 8192;
    private readonly byte[] output = new byte[MaxRead + 1];

    internal NativeTelnetNegotiation(string terminalType, ushort columns, ushort rows, bool binary)
        : base(ownsHandle: true)
    {
        var bytes = Encoding.ASCII.GetBytes(terminalType);
        fixed (byte* name = bytes) SetHandle(Create(name, bytes.Length, columns, rows, binary ? 1 : 0));
        if (IsInvalid) throw new InvalidDataException("Invalid native Telnet settings.");
    }

    protected override bool ReleaseHandle() { Drop(handle); return true; }
    internal bool LocalBinary => Binary(this) != 0;
    internal bool RemoteEcho => Echo(this) != 0;

    internal enum Control : uint { AreYouThere = 1, Break }

    [DllImport(Library, EntryPoint = "tc_telnet_command")]
    private static extern int CommandNative(Control command, byte* output);

    internal static byte[] Command(Control command)
    {
        var output = new byte[2];
        fixed (byte* bytes = output)
            if (CommandNative(command, bytes) != output.Length)
                throw new InvalidDataException("Invalid Telnet control command.");
        return output;
    }

    [DllImport(Library, EntryPoint = "tc_telnet_boundary")]
    private static extern int BoundaryNative(byte* input, int length, int binary, int confirmed, int pending,
        out int completeThrough);

    internal static bool Boundary(ReadOnlySpan<byte> input, bool binary, int confirmed, int pending,
        out int completeThrough)
    {
        fixed (byte* source = input)
        {
            int result = BoundaryNative(source, input.Length, binary ? 1 : 0, confirmed, pending, out completeThrough);
            if (result < 0) throw new InvalidDataException("Invalid Telnet frame bounds.");
            return result != 0;
        }
    }

    internal static int Frame(ReadOnlySpan<byte> input, bool binary, int payloadLimit, int wireLimit,
        Span<byte> output, Span<int> boundaries, out int consumed)
    {
        fixed (byte* source = input, destination = output)
        fixed (int* ends = boundaries)
        {
            int size = FrameNative(source, input.Length, binary ? 1 : 0, payloadLimit, wireLimit,
                destination, output.Length, ends, boundaries.Length, out consumed);
            if (size < 0) throw new InvalidDataException("Invalid Telnet frame bounds.");
            return size;
        }
    }
    internal byte[] Start()
    {
        byte* packet = stackalloc byte[21];
        int length = StartNative(this, packet, 21);
        return new ReadOnlySpan<byte>(packet, length).ToArray();
    }
    internal byte[] Finish(out InvalidDataException? failure)
    {
        var tail = Decode([], false, out var error);
        failure = error as InvalidDataException;
        return tail.Body;
    }

    internal byte[] Resize(ushort columns, ushort rows, bool retry = false)
    {
        byte* packet = stackalloc byte[13];
        int length = ResizeNative(this, columns, rows, retry ? 1 : 0, packet);
        return new ReadOnlySpan<byte>(packet, length).ToArray();
    }

    internal readonly record struct Event(byte[] Bytes, bool? Echo);
    internal (byte[] Body, byte[] Reply, Event[] Events) Decode(ReadOnlySpan<byte> input, bool ordered, out Exception? failure)
    {
        if (input.Length >= output.Length) throw new InvalidDataException("Invalid Telnet read length.");
        fixed (byte* source = input, body = output)
        fixed (int* stream = events)
        {
            ParseStatus status = Parse(this, source, input.Length, body, ordered ? stream : null, out var result);
            failure = status switch
            {
                ParseStatus.Success => null,
                ParseStatus.Incomplete => SessionProtocolErrors.Invalid(SessionProtocolError.TelnetIncomplete),
                ParseStatus.MalformedCommand => SessionProtocolErrors.Invalid(SessionProtocolError.TelnetCommand),
                ParseStatus.MetadataLimit => SessionProtocolErrors.Limit(SessionProtocolError.TelnetMetadataLimit),
                ParseStatus.ReplyLimit => SessionProtocolErrors.Limit(SessionProtocolError.TelnetControlLimit),
                ParseStatus.MalformedSubnegotiation => SessionProtocolErrors.Invalid(SessionProtocolError.TelnetSubnegotiation),
                ParseStatus.SubnegotiationLimit => SessionProtocolErrors.Invalid(SessionProtocolError.TelnetTooLong),
                _ => throw new InvalidDataException("Invalid native Telnet result."),
            };
            byte[] reply = result.ReplyLength == 0 ? [] : new ReadOnlySpan<byte>(result.Reply, result.ReplyLength).ToArray();
            GC.KeepAlive(this);
            int start = 0;
            var prefix = ordered && result.EventCount > 1 ? new Event[result.EventCount - 1] : [];
            for (int i = 0; i < prefix.Length; i++)
            {
                int item = events[i];
                if (item < 0) prefix[i] = new([], item == -1);
                else
                {
                    prefix[i] = new(output.AsSpan(start, item).ToArray(), null);
                    start += item;
                }
            }
            return (output.AsSpan(start, result.BodyLength - start).ToArray(), reply, prefix);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ParseResult { public int BodyLength, EventCount, ReplyLength; public byte* Reply; }

    [DllImport(Library, EntryPoint = "tc_negotiation_new")]
    private static extern nint Create(byte* name, int length, ushort columns, ushort rows, int binary);
    [DllImport(Library, EntryPoint = "tc_telnet_start")]
    private static extern int StartNative(NativeTelnetNegotiation handle, byte* output, int capacity);
    [DllImport(Library, EntryPoint = "tc_negotiation_drop")]
    private static extern void Drop(nint handle);
    [DllImport(Library, EntryPoint = "tc_negotiation_local_binary")]
    private static extern int Binary(NativeTelnetNegotiation handle);
    [DllImport(Library, EntryPoint = "tc_telnet_remote_echo")]
    private static extern int Echo(NativeTelnetNegotiation handle);
    [DllImport(Library, EntryPoint = "tc_telnet_frame")]
    private static extern int FrameNative(byte* input, int length, int binary, int payloadLimit, int wireLimit,
        byte* output, int capacity, int* ends, int endCount, out int consumed);
    [DllImport(Library, EntryPoint = "tc_negotiation_resize")]
    private static extern int ResizeNative(NativeTelnetNegotiation handle, ushort cols, ushort rows, int retry, byte* packet);
    [DllImport(Library, EntryPoint = "tc_telnet_receive")]
    private static extern ParseStatus Parse(NativeTelnetNegotiation handle, byte* input, int length, byte* body,
        int* events, out ParseResult result);
}
