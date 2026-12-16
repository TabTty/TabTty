using System.Runtime.InteropServices;

namespace TabTty.Core;

internal sealed class ReportedMouse
{
    [StructLayout(LayoutKind.Sequential)]
    private struct Press
    {
        public int Button, Column, Row, Generation;
        public TerminalModifiers Modifiers;
        public readonly TerminalMouseInput Input => new(Button, Column, Row, false, false, Modifiers, Generation);
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct State
    {
        public int Count;
        public Press First, Second, Third;
    }

    private readonly Lock gate = new();
    private State state;

    [DllImport("tabtty_terminal", EntryPoint = "tc_mouse_event")]
    private static extern int Apply(ref State state, int operation, int tracking, int generation, ref Press input,
        int flags, TransportSubmission submission);

    internal TerminalMouseInput[] Held()
    {
        lock (gate) return state.Count switch
        {
            0 => [],
            1 => [state.First.Input],
            2 => [state.First.Input, state.Second.Input],
            _ => [state.First.Input, state.Second.Input, state.Third.Input],
        };
    }

    internal TerminalMouseInput Select(AiMouseAction action, TerminalMouseMode mode)
    {
        var press = new Press { Button = action.Button, Generation = mode.Generation };
        int flags = action.Action switch { "release" => 1, "move" => 2, _ => 0 };
        lock (gate)
            if (Apply(ref state, 3, mode.Tracking, mode.Generation, ref press, flags, default) != 1)
                throw new AiInputRejectedException("unsupported_action");
        return new(press.Button, action.Column - 1, action.Row - 1, flags == 1, flags == 2, action.Modifiers, mode.Generation);
    }

    internal TerminalMouseInput? Find(int button)
    {
        var press = new Press { Button = button };
        lock (gate) return Apply(ref state, 0, 0, 0, ref press, 0, default) == 1 ? press.Input : null;
    }

    internal bool Allows(TerminalMouseInput input, TerminalMouseMode mode) => Step(1, input, mode, default);
    internal void Complete(TerminalMouseInput input, TerminalMouseMode mode, TransportSubmission status) =>
        Step(2, input, mode, status);
    internal void CompleteBroadcast(TerminalMouseInput input, TerminalMouseMode mode, TransportSubmission status) =>
        Step(4, input, mode, status);

    private bool Step(int operation, TerminalMouseInput input, TerminalMouseMode mode, TransportSubmission submission)
    {
        var press = new Press { Button = input.Button, Column = input.Column, Row = input.Row,
            Modifiers = input.Modifiers, Generation = input.Generation };
        lock (gate) return Apply(ref state, operation, mode.Tracking, mode.Generation, ref press,
            (input.Release ? 1 : 0) | (input.Motion ? 2 : 0), submission) == 1;
    }
}
