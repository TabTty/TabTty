using System.IO;
using System.Security.Cryptography;
using System.Windows.Threading;
using TabTty.Core;

internal static partial class Program
{
    private static string Digest(byte[] bytes) => Convert.ToHexString(SHA256.HashData(bytes));

    private static string CheckComparisonCycle(byte[] cycle)
    {
        string digest = Digest(cycle);
        if (digest != "60DE481A2DEC1F4446B0773E64A5C18E43311DEFD4D86CD48702779A50581EC9")
            throw new InvalidDataException("Expected the 4,096-line performance cycle.");
        return digest;
    }

    private static Dictionary<string, string> ComparisonBuild() =>
        new[] { "TabTty.App.Tests.dll", "TabTty.dll", "TabTty.Core.dll", "tabtty_terminal.dll" }
            .ToDictionary(name => name, name => Digest(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, name))));

    private static async Task<double> MeasureComparisonInputAsync(
        Dispatcher dispatcher, TerminalSession session, CancellationToken token)
    {
        Task? sent = null;
        double acceptedMs = await MeasureAcceptanceAsync(dispatcher, () =>
            sent = session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), token), token);
        // Finish the send before the next update, outside the input acceptance interval.
        await sent!;
        return acceptedMs;
    }

    private sealed class ComparisonWire(byte[] input) : ISessionWire
    {
        internal static readonly int[] Splits = [1, 7, 64, 4096];
        private int offset, part;
        internal int Inputs { get; private set; }

        internal async Task<TerminalSnapshot> Receive(TerminalSession session, byte[] next, CancellationToken token)
        {
            if (offset != input.Length) throw new InvalidOperationException("Previous payload not fully consumed.");
            input = next;
            offset = part = 0;
            long target = session.ReceivedPayloadBytes + next.Length;
            while (session.ReceivedPayloadBytes < target)
                if (!await session.ProcessOutputAsync(token).ConfigureAwait(false)) throw new EndOfStreamException();
            return (TerminalSnapshot)await session.GetViewportOutputAsync().ConfigureAwait(false);
        }

        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken)
        {
            int length = Math.Min(input.Length - offset, Math.Min(buffer.Length, Splits[part++ % Splits.Length]));
            input.AsMemory(offset, length).CopyTo(buffer);
            offset += length;
            return ValueTask.FromResult(length);
        }

        public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken)
        {
            if (!buffer.Span.SequenceEqual("x"u8)) throw new InvalidDataException("Unexpected terminal input.");
            Inputs++;
            return ValueTask.CompletedTask;
        }

        public void Dispose() { }
    }
}
