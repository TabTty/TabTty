using System.Runtime.InteropServices;

namespace TabTty.Core;

internal sealed class SessionOrderGate
{
    private readonly Dictionary<ulong, TaskCompletionSource> notifications = [];
    private Admission state;
    private ulong[] tickets = [];
    internal ulong CurrentOrdinal => state.Current;

    internal unsafe void BeginReceive()
    {
        lock (notifications)
        {
            fixed (ulong* queue = tickets)
                if (Native.Receive(ref state, queue, (uint)tickets.Length) != -1) return;
            GrowQueue();
            fixed (ulong* queue = tickets)
                Native.Receive(ref state, queue, (uint)tickets.Length);
        }
    }

    internal unsafe void EndReceive()
    {
        lock (notifications)
        {
            fixed (ulong* queue = tickets)
                Notify(Native.Received(ref state, queue));
        }
    }

    private void GrowQueue() => Array.Resize(ref tickets, checked(Math.Max(4, tickets.Length * 2)));

    private unsafe ulong ClaimReply(bool deferred)
    {
        if (!deferred) return Native.Reply(ref state);
        fixed (ulong* queue = tickets)
        {
            ulong id = Native.DeferredReply(ref state, queue, (uint)tickets.Length);
            if (id != ulong.MaxValue) return id;
        }
        GrowQueue();
        fixed (ulong* queue = tickets)
            return Native.DeferredReply(ref state, queue, (uint)tickets.Length);
    }

    internal Task WaitAsync(CancellationToken token = default, bool reply = false, bool deferred = false)
    {
        if (token.IsCancellationRequested) return Task.FromCanceled(token);
        lock (notifications)
        {
            ulong id = reply ? ClaimReply(deferred) : 0;
            bool reserved = id != 0;
            if (reserved)
            {
                if (id == state.Current) return Task.CompletedTask;
            }
            else
            {
                int result = Enter(0);
                if (result == -2) return Task.FromException(new TransportClosedException());
                if (result > 0) return Task.CompletedTask;
                id = checked(state.Last + 1);
            }
            return RegisterWaiter(id, token, enter: !reserved);
        }
    }

    // Call while holding notifications. A reserved turn is already in the native queue.
    private Task RegisterWaiter(ulong id, CancellationToken token, bool enter)
    {
        var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        notifications.Add(id, ready);
        try
        {
            if (enter && Enter(id) < 0)
            {
                GrowQueue();
                Enter(id);
            }
        }
        catch { notifications.Remove(id); throw; }
        return token.CanBeCanceled ? AwaitGrant(ready.Task, id, token) : ready.Task;
    }

    internal unsafe Task TelnetTurn(TelnetProtocol protocol, bool reply, CancellationToken token,
        out TelnetProtocol.InputFraming? framing)
    {
        framing = null;
        if (token.IsCancellationRequested) return Task.FromCanceled(token);
        lock (notifications)
        {
            int result, binary;
            while (true)
            {
                fixed (ulong* queue = tickets)
                    result = Native.TelnetWriter(protocol.Negotiation, ref state, queue, (uint)tickets.Length,
                        reply ? 1 : 0, out binary);
                if (result != -1) break;
                GrowQueue();
            }
            if (result < 0) return Task.FromException(new TransportClosedException());
            framing = new(binary != 0);
            if (result > 0) return Task.CompletedTask;
            return RegisterWaiter(state.Last, token, enter: false);
        }
    }

    internal bool TryWait(CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        lock (notifications) return Enter(0) > 0;
    }

    private async Task AwaitGrant(Task ready, ulong id, CancellationToken token)
    {
        try { await ready.WaitAsync(token).ConfigureAwait(false); }
        catch (OperationCanceledException)
        {
            lock (notifications)
            {
                if (Remove(id)) notifications.Remove(id);
                else if (state.Current == id) GrantNext(); // Cancellation raced a grant, not closure.
            }
            throw;
        }
    }

    internal void Close()
    {
        lock (notifications)
        {
            Native.Close(ref state);
            foreach (var waiter in notifications.Values)
                waiter.SetException(new TransportClosedException());
            notifications.Clear();
        }
    }

    internal void Release()
    {
        lock (notifications) GrantNext();
    }

    private unsafe int Enter(ulong id)
    {
        fixed (ulong* queue = tickets)
            return Native.Enter(ref state, queue, (uint)tickets.Length, id);
    }

    private unsafe bool Remove(ulong id)
    {
        fixed (ulong* queue = tickets) return Native.Cancel(ref state, queue, id) != 0;
    }

    private unsafe void GrantNext()
    {
        ulong granted;
        fixed (ulong* queue = tickets) granted = Native.Release(ref state, queue);
        Notify(granted);
    }

    private void Notify(ulong granted)
    {
        if (granted == 0) return;
        var ready = notifications[granted];
        notifications.Remove(granted);
        ready.SetResult();
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Admission { public ulong Current, Last; public uint Waiting, Closed; public ulong Receive; }

    private static unsafe class Native
    {
        [DllImport("tabtty_terminal", EntryPoint = "tc_order_receive")]
        internal static extern int Receive(ref Admission state, ulong* queue, uint capacity);
        [DllImport("tabtty_terminal", EntryPoint = "tc_order_deferred_reply")]
        internal static extern ulong DeferredReply(ref Admission state, ulong* queue, uint capacity);
        [DllImport("tabtty_terminal", EntryPoint = "tc_order_reply")]
        internal static extern ulong Reply(ref Admission state);
        [DllImport("tabtty_terminal", EntryPoint = "tc_order_received")]
        internal static extern ulong Received(ref Admission state, ulong* queue);
        [DllImport("tabtty_terminal", EntryPoint = "tc_order_close")]
        internal static extern void Close(ref Admission state);
        [DllImport("tabtty_terminal", EntryPoint = "tc_telnet_writer")]
        internal static extern int TelnetWriter(NativeTelnetNegotiation protocol, ref Admission state,
            ulong* queue, uint capacity, int reply, out int binary);
        [DllImport("tabtty_terminal", EntryPoint = "tc_order_enter")]
        internal static extern int Enter(ref Admission state, ulong* queue, uint capacity, ulong id);
        [DllImport("tabtty_terminal", EntryPoint = "tc_order_cancel")]
        internal static extern int Cancel(ref Admission state, ulong* queue, ulong id);
        [DllImport("tabtty_terminal", EntryPoint = "tc_order_release")]
        internal static extern ulong Release(ref Admission state, ulong* queue);
    }
}
