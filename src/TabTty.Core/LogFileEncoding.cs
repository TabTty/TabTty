namespace TabTty.Core;

public enum LogFileEncoding { Utf16LE, Utf8 }

internal static class LogFileEncodings
{
    internal static IReadOnlyList<LogFileEncoding> All { get; } = Array.AsReadOnly(Enum.GetValues<LogFileEncoding>());

    internal static string Format(LogFileEncoding encoding) => encoding switch
    {
        LogFileEncoding.Utf16LE => "utf-16le",
        LogFileEncoding.Utf8 => "utf-8",
        _ => throw new ArgumentOutOfRangeException(nameof(encoding))
    };
}
