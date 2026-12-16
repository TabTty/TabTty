using System.Runtime.InteropServices;

namespace TabTty.Core;

// One generation, including startup traffic and directional EOF. Only
// scalar transitions run under the gate. No adapter callback or I/O does.
internal sealed class SessionProgress
{
    private readonly object gate = new();
    private State state;

    internal SessionProgress(bool directional) => Step(Event.Bind, directional ? 1 : 0);

    [StructLayout(LayoutKind.Sequential)]
    private struct State
    {
        public long Revision;
        public uint Phase, ReceiveEnded, RemoteEcho, Directional, TailTaken, Released;
        public int Columns, Rows;
        public uint NoticeState;
    }

    private enum Event : uint
    {
        Opened = 1, Eof, Close, Ready, ReceiveEnded, Current = 7, Echo, LocalEcho, Admit,
        Bind, Drain, Reverse, ClaimTail, Release, NoticeSent, NoticeFailed, RetryNotice
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_session_event")]
    private static extern long Apply(ref State state, Event operation, long value);

    internal bool Opened(bool cancelled) => Step(Event.Opened, cancelled ? 1 : 0) == 1;
    internal bool DrainThroughClose => Step(Event.Drain) == 1;
    internal bool CanReverse(bool peerOpen) => Step(Event.Reverse, peerOpen ? 1 : 0) == 1;
    internal bool ClaimTail() => Step(Event.ClaimTail) == 1;
    internal bool Release() => Step(Event.Release) == 1;
    internal void Eof() => Step(Event.Eof);
    internal void Close() => Step(Event.Close);
    internal bool Ready(bool available) => Step(Event.Ready, available ? 1 : 0) != 0;
    internal bool ReceiveEnded => Step(Event.ReceiveEnded) != 0;
    internal bool CanSubmit => Step(Event.Admit) != 0;
    internal enum Notice { None, Naws, Ssh }

    [DllImport("tabtty_terminal", EntryPoint = "tc_session_geometry")]
    private static extern Notice Geometry(ref State state, int columns, int rows, bool naws, out long revision);

    internal Notice Resize(int columns, int rows, bool naws, out long revision)
    {
        lock (gate) return Geometry(ref state, columns, rows, naws, out revision);
    }
    internal bool Current(long revision) => Step(Event.Current, revision) != 0;
    internal bool RetryNotice => Step(Event.RetryNotice) != 0;
    internal void NoticeCompleted(long revision, bool sent) =>
        Step(sent ? Event.NoticeSent : Event.NoticeFailed, revision);
    internal void SetRemoteEcho(bool enabled) => Step(Event.Echo, enabled ? 1 : 0);
    internal bool LocalEcho(string policy, bool telnet) =>
        Step(Event.LocalEcho, policy == "on" ? 1 : policy == "followRemote" && telnet ? 2 : 0) != 0;

    private long Step(Event operation, long value = 0)
    {
        lock (gate) return Apply(ref state, operation, value);
    }
}
