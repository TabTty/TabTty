namespace TabTty.Core;

// Replies still waiting for the ordered writer count against the terminal's
// allowance, including replies detached from an earlier receive batch.
internal sealed class TerminalReplyQueue
{
    private readonly Lock gate = new();
    private readonly Queue<byte[]> pending = new();
    private int waiting;
    private ResourceReservation? units, memory;
    private int expansion;

    internal void Bind(ResourceQuota inputUnits, ResourceQuota inputBytes, bool telnet)
    {
        units = inputUnits.Reserve(0);
        memory = inputBytes.Reserve(0);
        expansion = telnet ? 3 : 1;
    }

    internal int Count { get { lock (gate) return pending.Count + waiting; } }
    internal bool HasPending { get { lock (gate) return pending.Count != 0; } }

    internal void Enqueue(byte[] reply)
    {
        lock (gate)
        {
            units?.Add(1);
            try { memory?.Add(reply.LongLength * expansion); }
            catch { units?.Add(-1); throw; }
            pending.Enqueue(reply);
        }
    }

    internal void Clear()
    {
        lock (gate)
        {
            pending.Clear();
            units?.Resize(0);
            memory?.Resize(0);
        }
    }

    internal byte[][] Drain()
    {
        lock (gate) return DrainLocked();
    }

    private byte[][] DrainLocked()
    {
        byte[][] result = pending.ToArray();
        pending.Clear();
        units?.Resize(0);
        memory?.Resize(0);
        return result;
    }

    internal Batch? Claim(Func<bool> admit)
    {
        lock (gate) return pending.Count != 0 && admit() ? ClaimLocked() : null;
    }

    private Batch ClaimLocked()
    {
        // Transfer the charges without opening a gap for newly arriving input.
        var slots = units!.Separate(pending.Count);
        var storage = memory!.Separate(memory.Size);
        var batch = new Batch(this, DrainLocked(), slots, storage);
        waiting += batch.Replies.Length;
        return batch;
    }

    // Queue the deferred replies before exposing the end of the paste to
    // either a new input operation or a concurrent receive.
    internal Batch? FinishPaste(SessionOrderGate order, CancellationToken token, Action check, Action release)
    {
        lock (gate)
        {
            check();
            var batch = pending.Count == 0 ? null : ClaimLocked();
            _ = batch?.EnterAsync(order, token, deferred: true);
            release();
            return batch;
        }
    }

    internal sealed class Batch(TerminalReplyQueue owner, byte[][] replies,
        ResourceReservation slots, ResourceReservation storage) : IDisposable
    {
        internal void BeginWrite() => slots.Resize(1);
        public void Dispose() { storage.Dispose(); slots.Dispose(); }
        private Task? grant;
        internal byte[][] Replies { get; } = replies;

        internal Task EnterAsync(SessionOrderGate order, CancellationToken token, bool deferred = false) =>
            grant ??= WaitAsync(order, token, deferred);

        private async Task WaitAsync(SessionOrderGate order, CancellationToken token, bool deferred)
        {
            try { await order.WaitAsync(token, reply: true, deferred: deferred).ConfigureAwait(false); }
            finally { lock (owner.gate) owner.waiting -= Replies.Length; }
        }
    }
}
