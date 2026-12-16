using System.Runtime.InteropServices;
using System.Text;

namespace TabTty.Core;

// The dialog and the packet reader can complete concurrently. Never keep
// this lock while calling the dialog, the receiver or the transport.
internal sealed unsafe class NativeSshTrust
{
    private enum Event { Register, Present, Approve, Reject, Allowed, Hold, Drain, Defer, Flush, Cancel }

    [StructLayout(LayoutKind.Sequential)]
    private struct State
    {
        internal long Current, Approved, Prompt, Held, Deferred, Flushed;
        internal nuint Size;
        internal fixed byte Fingerprint[64];
    }

    private State state;
    private readonly object gate = new();

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_trust")]
    private static extern long Advance(ref State state, Event action, long id, byte* fingerprint, nuint length);

    private long Step(Event action, long id = 0, ReadOnlySpan<byte> key = default)
    {
        lock (gate)
        fixed (byte* bytes = key)
        {
            long result = Advance(ref state, action, id, bytes, (nuint)key.Length);
            if (result < 0) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshControlMessage);
            return result;
        }
    }

    private static long Require(long result) => result > 0 ? result : throw new SshInteractionCancelledException();

    internal bool HasApproval { get { lock (gate) return state.Approved != 0; } }
    internal long Register(SshHostKey key) => Require(Step(Event.Register, key: Encoding.ASCII.GetBytes(key.Fingerprint)));
    internal bool Present(long id) => Step(Event.Present, id) == 1;
    internal bool Approve(long id) => Step(Event.Approve, id) == 1;
    internal void Reject(long id) => Step(Event.Reject, id);
    internal bool Allowed(long id) => Step(Event.Allowed, id) == 1;
    internal long Hold() => Require(Step(Event.Hold));
    internal void Drain(long id) => Require(Step(Event.Drain, id));
    internal long Defer() => Require(Step(Event.Defer));
    internal void Flush(long ticket) => Require(Step(Event.Flush, ticket));
    internal void Cancel() => Step(Event.Cancel);
}
