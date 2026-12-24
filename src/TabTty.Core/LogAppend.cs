using System.Buffers;
using System.Buffers.Binary;
using System.Text;

namespace TabTty.Core;

internal enum LogAppendFailure { Access, Encoding, Character }

internal readonly record struct LogAppendProblem(string Path, LogFileEncoding Encoding, LogAppendFailure Failure)
{
    internal IOException Error(Func<LogAppendProblem, string>? describe, Exception? cause = null) =>
        new(describe?.Invoke(this) ?? Diagnostic(), cause);

    private string Diagnostic()
    {
        string expected = Encoding == LogFileEncoding.Utf8 ? "UTF-8" : "UTF-16 LE";
        string reason = Failure switch
        {
            LogAppendFailure.Access => "Cannot inspect the log. Check read and write access.",
            LogAppendFailure.Encoding => "The signature is incompatible. Select the matching encoding or another filename.",
            _ => "Invalid or incomplete character at the file boundary. Use another filename."
        };
        return $"{Path} ({expected}): {reason}";
    }
}

internal static class LogAppend
{
    internal static long Inspect(FileStream file, LogFileEncoding encoding, CancellationToken token,
        Func<LogAppendProblem, string>? describe)
    {
        LogAppendFailure? failure;
        long length;
        try
        {
            token.ThrowIfCancellationRequested();
            length = file.Length;
            if (length == 0) return 0;
            int count = (int)Math.Min(length, 4);
            Span<byte> first = stackalloc byte[count];
            Span<byte> last = stackalloc byte[count];
            file.ReadExactly(first);
            token.ThrowIfCancellationRequested();
            file.Position = length - count;
            file.ReadExactly(last);
            token.ThrowIfCancellationRequested();
            failure = Check(encoding, first, last, length);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or NotSupportedException)
        {
            throw new LogAppendProblem(file.Name, encoding, LogAppendFailure.Access).Error(describe, error);
        }
        if (failure is { } reason) throw new LogAppendProblem(file.Name, encoding, reason).Error(describe);
        return length;
    }

    private static LogAppendFailure? Check(LogFileEncoding encoding, ReadOnlySpan<byte> first,
        ReadOnlySpan<byte> last, long length)
    {
        if (first is [0xff, 0xfe, 0, 0] or [0, 0, 0xfe, 0xff] or [0xfe, 0xff, ..])
            return LogAppendFailure.Encoding;
        if ((first is [0xff, 0xfe, ..]) != (encoding == LogFileEncoding.Utf16LE))
            return LogAppendFailure.Encoding;
        if (encoding == LogFileEncoding.Utf8)
            return Rune.DecodeFromUtf8(first, out _, out _) == OperationStatus.Done &&
                Rune.DecodeLastFromUtf8(last, out _, out _) == OperationStatus.Done ? null : LogAppendFailure.Character;

        if ((length & 1) != 0) return LogAppendFailure.Character;
        char end = (char)BinaryPrimitives.ReadUInt16LittleEndian(last[^2..]);
        if (!char.IsSurrogate(end)) return null;
        return last.Length == 4 && char.IsSurrogatePair((char)BinaryPrimitives.ReadUInt16LittleEndian(last), end)
            ? null : LogAppendFailure.Character;
    }
}
