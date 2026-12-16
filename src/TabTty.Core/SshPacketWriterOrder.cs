namespace TabTty.Core;

// Selection happens only between packets. Each class is FIFO and both
// share the same bounded budget, including reserved control capacity.
internal sealed class SshPacketWriterOrder
{
    private const int MaximumWaiters = 64;
    private const int MaximumPayloadWaiters = 32;
    private readonly object gate = new();
    private readonly LinkedList<Waiter> queue = new();
    private readonly LinkedList<Waiter> transfers = new();
    private uint burst;

    [System.Runtime.InteropServices.DllImport("tabtty_terminal", EntryPoint = "tc_ssh_choose_bulk")]
    private static extern uint ChooseBulk(ref uint burst, uint interactive, uint bulk);

    private bool TransferTurn()
    {
        return ChooseBulk(ref burst, (uint)queue.Count, (uint)transfers.Count) != 0;
    }
    private bool held;
    private int payloadWaiters;

    private sealed class Waiter(bool payload)
    {
        internal bool Payload { get; } = payload;
        internal TaskCompletionSource Ready { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
    }

    internal ValueTask WaitAsync(CancellationToken token = default, bool payload = false) =>
        Enter(queue, token, payload);

    internal ValueTask WaitForTransferAsync(CancellationToken token) => Enter(transfers, token, true);

    private ValueTask Enter(LinkedList<Waiter> target, CancellationToken token, bool payload)
    {
        lock (gate)
        {
            token.ThrowIfCancellationRequested();
            if (!held)
            {
                held = true;
                return ValueTask.CompletedTask;
            }
            if (queue.Count + transfers.Count == MaximumWaiters || payload && payloadWaiters == MaximumPayloadWaiters)
                throw new ResourceLimitException("The SSH packet writer queue is full.");
            var node = target.AddLast(new Waiter(payload));
            if (payload) payloadWaiters++;
            return WaitForTurnAsync(node, token);
        }
    }

    private async ValueTask WaitForTurnAsync(LinkedListNode<Waiter> node, CancellationToken token)
    {
        using var registration = token.Register(() =>
        {
            lock (gate)
            {
                if (node.List is null) return;
                Remove(node);
                node.Value.Ready.TrySetCanceled(token);
            }
        });
        await node.Value.Ready.Task.ConfigureAwait(false);
    }

    internal void Release()
    {
        lock (gate)
        {
            if ((TransferTurn() ? transfers : queue).First is { } next)
            {
                Remove(next);
                next.Value.Ready.SetResult();
            }
            else held = false;
        }
    }

    private void Remove(LinkedListNode<Waiter> node)
    {
        if (node.Value.Payload) payloadWaiters--;
        node.List!.Remove(node);
        if (transfers.Count == 0) burst = 0;
    }
}
