using System.Runtime.InteropServices;

namespace TabTty.Core;

internal sealed unsafe class PasteFrame
{
    private uint state;
    private readonly Lock gate = new();
    private enum Event { Prepare = 1, Current, Opened, Finish, Release, Failed }

    [DllImport("tabtty_terminal", EntryPoint = "tc_paste_event")]
    private static extern int Apply(ref uint state, Event step, int value, byte* marker);

    private int Step(Event step, int value, out byte[] marker)
    {
        byte* buffer = stackalloc byte[6];
        int result;
        lock (gate) result = Apply(ref state, step, value, buffer);
        if (result < 0 && step != Event.Opened) throw new InvalidDataException("Invalid paste frame progress.");
        marker = result == 6 ? new ReadOnlySpan<byte>(buffer, result).ToArray() : [];
        return result;
    }

    private static int Mode(bool frame, bool bracketed) => (frame ? 1 : 0) | (bracketed ? 2 : 0);
    internal byte[] Prepare(bool frame, bool bracketed)
    {
        Step(Event.Prepare, Mode(frame, bracketed), out var marker);
        return marker;
    }

    internal bool Current(bool frame, bool bracketed) => Step(Event.Current, Mode(frame, bracketed), out _) == 1;
    internal bool Opened(int confirmed) => Step(Event.Opened, confirmed, out _) == 1;
    internal byte[] Finish()
    {
        Step(Event.Finish, 0, out var marker);
        return marker;
    }

    internal void Release(int confirmed) => Step(Event.Release, confirmed, out _);
    private const int BreakRefusal = 8;
    private const int CompleteUnit = 16;
    internal bool CanFinish(PasteWriteException failure, bool boundary) =>
        Step(Event.Failed, (int)failure.Submission | (failure.InnerException is SerialBreakInProgressException ? BreakRefusal : 0)
            | (boundary ? CompleteUnit : 0), out _) == 1;
}
