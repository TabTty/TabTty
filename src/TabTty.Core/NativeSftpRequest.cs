using System.Runtime.InteropServices;

namespace TabTty.Core;

// Adapter commands, independent of the SFTP v3 wire message numbers.
internal enum SftpCommand
{
    Init, Resolve, Stat, OpenDirectory, ReadDirectory, OpenRead, CreateFile, GetAttributes,
    Read, Write, SetTime, Close, CreateDirectory, RemoveFile, RemoveDirectory, Rename, Replace
}

internal readonly record struct NativeSftpRequest(
    SftpCommand Command, ReadOnlyMemory<byte> Target = default, ReadOnlyMemory<byte> Data = default,
    long Offset = 0, int Count = 0, long Modified = 0, long? Accessed = null, bool CanReplace = false)
{
    [StructLayout(LayoutKind.Sequential)]
    private struct Parameters
    {
        public SftpCommand Command;
        public int Count;
        public long Offset, Modified, Accessed;
        public int HasAccessed, CanReplace;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Plan
    {
        public int Operation, ReadLimit, FileData, Mutation;
    }

    internal readonly record struct Prepared(byte Type, int ReadLimit, bool FileData, bool Mutation, int Length);

    internal Prepared Prepare()
    {
        int length = Build(0, default, out var plan);
        return new(checked((byte)plan.Operation), plan.ReadLimit, plan.FileData != 0, plan.Mutation != 0, length);
    }

    internal void EncodeFrame(uint id, Span<byte> frame)
    {
        var body = frame[4..];
        if (Build(id, body, out _) != body.Length) throw new SftpException(SftpFailure.InvalidReply);
        System.Buffers.Binary.BinaryPrimitives.WriteInt32BigEndian(frame, body.Length);
    }

    private unsafe int Build(uint id, Span<byte> output, out Plan plan)
    {
        var parameters = new Parameters
        {
            Command = Command, Count = Count, Offset = Offset, Modified = Modified,
            Accessed = Accessed.GetValueOrDefault(), HasAccessed = Accessed.HasValue ? 1 : 0,
            CanReplace = CanReplace ? 1 : 0
        };
        fixed (byte* target = Target.Span, data = Data.Span, destination = output)
            return Request(in parameters, id, target, (nuint)Target.Length, data, (nuint)Data.Length,
                destination, (nuint)output.Length, out plan) switch
            {
                -2 => throw new SftpException(SftpFailure.InvalidName),
                -3 => throw new SftpException(SftpFailure.CannotReplace),
                -4 => throw new ArgumentOutOfRangeException("offset"),
                -5 => throw new ArgumentOutOfRangeException(Command == SftpCommand.Read ? "count" : "data"),
                -6 => throw new OverflowException(),
                <= 0 => throw new SftpException(SftpFailure.InvalidReply),
                int count => count
            };
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_sftp_request")]
    private static extern unsafe int Request(in Parameters args, uint id, byte* target, nuint targetLength,
        byte* data, nuint dataLength, byte* output, nuint capacity, out Plan plan);
}
