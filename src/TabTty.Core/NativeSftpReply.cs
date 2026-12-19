using System.Runtime.InteropServices;

namespace TabTty.Core;

// The request ledger validates the entire frame before completing the caller.
// Retain the original frame while copying the Rust-selected byte ranges.
internal static unsafe class NativeSftpReply
{
    [StructLayout(LayoutKind.Sequential)]
    internal struct View
    {
        internal int Offset, Length;
        internal long Size, Accessed, Modified;
        internal TransferKind Kind;
        internal int Next;

        internal readonly TransferAttributes Attributes => new(Kind, Size < 0 ? null : Size,
            Modified < 0 ? null : DateTimeOffset.FromUnixTimeSeconds(Modified),
            Accessed < 0 ? null : DateTimeOffset.FromUnixTimeSeconds(Accessed));
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_sftp_reply_view")]
    private static extern int Project(byte* frame, nuint size, int cursor, out View view);

    private static View Read(byte[] frame, int cursor, out int count)
    {
        fixed (byte* data = frame)
        {
            count = Project(data, (nuint)frame.Length, cursor, out var view);
            if (count <= 0) throw new SftpException(SftpFailure.InvalidReply);
            return view;
        }
    }

    internal static byte[] Bytes(byte[] frame)
    {
        var view = Read(frame, 0, out _);
        return frame.AsSpan(view.Offset, view.Length).ToArray();
    }

    internal static TransferAttributes Attributes(byte[] frame) => Read(frame, 0, out _).Attributes;

    internal static SftpEntry[] Names(byte[] frame)
    {
        var row = Read(frame, 0, out int count);
        var entries = new SftpEntry[count];
        for (int index = 0; index < count; index++)
        {
            if (index != 0) row = Read(frame, row.Next, out _);
            entries[index] = new(frame.AsSpan(row.Offset, row.Length).ToArray(), row.Attributes);
        }
        return entries;
    }
}
