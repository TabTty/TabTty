using System.Runtime.InteropServices;

namespace TabTty.Core;

// The channel writer commits offsets concurrently with ordered input delivery.
// Only protocol transitions run under this lock. No I/O or task callbacks.
internal sealed unsafe class NativeSftp
{
    [StructLayout(LayoutKind.Sequential)]
    internal struct Session
    {
        internal fixed ulong Slots[10 * 2];
        internal ulong VersionFloor, Position, Start;
        internal uint Next, Phase, Used, Size, Kind, Id;
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct Step
    {
        internal int Consumed, Size, Offset;
        internal uint Id;
        internal int Complete;
    }

    internal enum Result { Version = 1, Replace, Ok, Eof, Handle, Payload, Missing, Denied, Unsupported, Error }
    internal enum Decision { Unissued, Wait, Drain, Resolved, Close, Unknown }

    [Flags]
    private enum OutcomeFlags : uint { Mutation = 1, Failed = 2, Replied = 4, Drained = 8 }

    [DllImport("tabtty_terminal", EntryPoint = "tc_sftp_outcome")]
    private static extern Decision Outcome(SshSendProgress.Outcome send, OutcomeFlags flags);

    internal static Decision Decide(SshSendProgress progress, bool mutation, bool failed, bool replied, bool drained) =>
        Outcome(progress.Result, (mutation ? OutcomeFlags.Mutation : 0) | (failed ? OutcomeFlags.Failed : 0) |
            (replied ? OutcomeFlags.Replied : 0) | (drained ? OutcomeFlags.Drained : 0));

    private Session state;
    private readonly object gate = new();

    internal uint Register(SftpCommand command, int readLimit)
    {
        lock (gate)
        {
            uint id = Begin(ref state, command, checked((ushort)readLimit));
            if (id == 0) throw new SftpException(SftpFailure.InvalidReply);
            return id;
        }
    }

    internal void Committed(uint id, long position)
    {
        lock (gate)
            if (Commit(ref state, id, position) == 0) throw new SftpException(SftpFailure.InvalidReply);
    }

    internal void Remove(uint id)
    {
        lock (gate) Retire(ref state, id);
    }

    internal Step Consume(ReadOnlySpan<byte> bytes)
    {
        lock (gate)
        fixed (byte* input = bytes)
        {
            if (Feed(ref state, input, (nuint)bytes.Length, out Step step) == 0)
                throw new SftpException(SftpFailure.InvalidReply);
            return step;
        }
    }

    internal Result Complete(byte[] frame)
    {
        lock (gate)
        fixed (byte* input = frame)
            return Finish(ref state, input, (nuint)frame.Length) switch
            {
                -2 => throw new SftpException(SftpFailure.Version),
                <= 0 => throw new SftpException(SftpFailure.InvalidReply),
                var result => (Result)result
            };
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_sftp_begin")]
    private static extern uint Begin(ref Session session, SftpCommand command, ushort readLimit);
    [DllImport("tabtty_terminal", EntryPoint = "tc_sftp_commit")]
    private static extern int Commit(ref Session session, uint id, long position);
    [DllImport("tabtty_terminal", EntryPoint = "tc_sftp_retire")]
    private static extern void Retire(ref Session session, uint id);
    [DllImport("tabtty_terminal", EntryPoint = "tc_sftp_feed")]
    private static extern int Feed(ref Session session, byte* bytes, nuint length, out Step step);
    [DllImport("tabtty_terminal", EntryPoint = "tc_sftp_finish")]
    private static extern int Finish(ref Session session, byte* bytes, nuint length);
}
