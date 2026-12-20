using System.Buffers.Binary;
using TabTty.Core;

internal static class SftpReplyTests
{
    public static void Run()
    {
        FinalPacketFailureRetainsAnAcceptedReply();
        byte[] data = [103, 0, 0, 0, 2, 0, 0, 0, 4, 1, 2, 3, 4];
        foreach (int width in new[] { 1, 2, 4, 7, 32 })
        {
            Check("exact DATA", data, width, NativeSftp.Result.Payload);
            Check("oversized DATA", [103, 0, 0, 0, 2, 0, 0, 0, 5, 1, 2, 3, 4, 5], width);
            Check("empty DATA", [103, 0, 0, 0, 2, 0, 0, 0, 0], width);
            Check("unknown ID", [103, 0, 0, 0, 3, 0, 0, 0, 4, 1, 2, 3, 4], width);
            Check("premature ID", data, width, committedAt: 1);
            Check("duplicate ID", data, width, duplicate: true);
            Check("trailing field", [103, 0, 0, 0, 2, 0, 0, 0, 3, 1, 2, 3, 4], width);
            Check("STATUS OK", [101, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], width);
            Check("STATUS EOF", [101, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0], width, NativeSftp.Result.Eof);
        }
    }

    private static void FinalPacketFailureRetainsAnAcceptedReply()
    {
        foreach (bool withWindow in new[] { false, true })
        {
            var progress = new SshSendProgress(4);
            if (withWindow)
            {
                var window = new SshChannelWindow(4, 4);
                window.Open(4, 4);
                if (progress.Reserve(window, window, 4, () => true, rekey: false, isTransfer: true) != 4)
                    throw new InvalidOperationException("The final packet could not reserve its credit.");
            }
            progress.Commit(4, () => { });
            progress.Failed();
            progress.Settle();
            if (progress.State != new SshSendState(4, 0, null, new(0, 4), true) ||
                NativeSftp.Decide(progress, mutation: true, failed: false, replied: true, drained: false) != NativeSftp.Decision.Drain ||
                NativeSftp.Decide(progress, mutation: true, failed: false, replied: true, drained: true) != NativeSftp.Decision.Resolved)
                throw new InvalidOperationException("An uncertain final packet discarded an accepted reply.");
        }
    }

    private static void Check(string name, byte[] body, int width, NativeSftp.Result? expected = null,
        long committedAt = 0, bool duplicate = false)
    {
        var session = new NativeSftp();
        session.Committed(0, 0);
        if (session.Complete([2, 0, 0, 0, 3]) != NativeSftp.Result.Version ||
            session.Register(SftpCommand.ReadDirectory, 0) != 1 || session.Register(SftpCommand.Read, 4) != 2)
            throw new InvalidOperationException("SFTP did not open independent READDIR and READ requests.");
        session.Committed(1, 0);
        session.Committed(2, committedAt);
        if (duplicate && Receive(session, body, width) != NativeSftp.Result.Payload)
            throw new InvalidOperationException("The original READ failed.");

        NativeSftp.Result? result;
        try { result = Receive(session, body, width); }
        catch (SftpException error) when (error.Failure == SftpFailure.InvalidReply) { result = null; }
        if (result != expected)
            throw new InvalidOperationException($"Unexpected READ result for {name} at fragment width {width}.");

        // Check the independent request directly. An invalid stream cannot be resumed.
        byte[] directory = [104, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, (byte)'z', 0, 0, 0, 0, 0, 0, 0, 0];
        if (session.Complete(directory) != NativeSftp.Result.Payload)
            throw new InvalidOperationException($"{name} disturbed READDIR at fragment width {width}.");
    }

    private static NativeSftp.Result Receive(NativeSftp session, byte[] body, int width)
    {
        byte[] frame = new byte[4 + body.Length];
        BinaryPrimitives.WriteInt32BigEndian(frame, body.Length);
        body.CopyTo(frame, 4);
        byte[]? received = null;
        int written = 0;
        for (int offset = 0; offset < frame.Length; offset += width)
        {
            var fragment = frame.AsSpan(offset, Math.Min(width, frame.Length - offset));
            while (!fragment.IsEmpty)
            {
                var step = session.Consume(fragment);
                if (step.Consumed <= 0) throw new InvalidOperationException("SFTP input stalled.");
                if (step.Size != 0)
                {
                    if (step.Size != body.Length || step.Offset != written || step.Consumed > step.Size - written)
                        throw new InvalidOperationException("SFTP returned inconsistent fragment bounds.");
                    received ??= new byte[step.Size];
                    fragment[..step.Consumed].CopyTo(received.AsSpan(step.Offset));
                    written += step.Consumed;
                }
                fragment = fragment[step.Consumed..];
                if (step.Complete == 0) continue;
                if (!fragment.IsEmpty || offset + width < frame.Length || step.Id != 2)
                    throw new InvalidOperationException("SFTP completed the wrong frame.");
                if (received is null || written != received.Length || !received.AsSpan().SequenceEqual(body))
                    throw new InvalidOperationException("SFTP fragments did not reproduce the response body.");
                return session.Complete(received);
            }
        }
        throw new InvalidOperationException("Incomplete SFTP response.");
    }
}
