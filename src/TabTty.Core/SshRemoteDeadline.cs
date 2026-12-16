using System.Diagnostics;

namespace TabTty.Core;

internal sealed class SshRemoteDeadline : IDisposable
{
    private readonly CancellationTokenSource cancellation;
    private TimeSpan remaining;
    private long started;
    // Local output delivery and a host approval can overlap.
    private int pauses = 1;
    public CancellationToken Parent { get; }
    public CancellationToken Token => cancellation.Token;

    private readonly Group? group;

    // A host approval pauses every operation on the shared connection,
    // including transfers started while the confirmation is on screen.
    internal sealed class Group
    {
        private readonly HashSet<SshRemoteDeadline> operations = [];
        private bool approval, delivery;
        private bool Paused => approval || delivery;

        internal void Register(SshRemoteDeadline operation)
        {
            lock (this)
            {
                if (!Paused) operation.Resume();
                operations.Add(operation);
            }
        }

        internal void Remove(SshRemoteDeadline operation)
        {
            lock (this) operations.Remove(operation);
        }

        internal void SetPaused(bool value) => Update(ref approval, value);

        // Accepted channel bytes are local parser work. Preserve the unused
        // budget of each request until the parser can identify its owner.
        internal void SetDelivering(bool value) => Update(ref delivery, value);

        private void Update(ref bool reason, bool value)
        {
            lock (this)
            {
                bool wasPaused = Paused;
                reason = value;
                if (wasPaused == Paused) return;
                foreach (var operation in operations)
                {
                    try
                    {
                        if (Paused) operation.Pause();
                        else operation.Resume();
                    }
                    catch (OperationCanceledException) { } // An expired request cannot stop its siblings.
                }
            }
        }
    }

    public SshRemoteDeadline(CancellationToken parent, TimeSpan duration, Group? group = null)
    {
        Parent = parent;
        remaining = duration;
        cancellation = CancellationTokenSource.CreateLinkedTokenSource(parent);
        this.group = group;
        if (group is null) Resume();
        else group.Register(this);
    }

    public bool IsCancellationRequested => cancellation.IsCancellationRequested;

    internal void Restart(TimeSpan duration)
    {
        lock (group ?? throw new InvalidOperationException("Only transfer deadlines can restart."))
        {
            remaining = duration;
            if (pauses != 0) return;
            started = Stopwatch.GetTimestamp();
            cancellation.CancelAfter(duration);
        }
    }

    public void Pause()
    {
        Token.ThrowIfCancellationRequested();
        if (++pauses != 1) return;
        cancellation.CancelAfter(Timeout.InfiniteTimeSpan);
        remaining -= Stopwatch.GetElapsedTime(started);
        if (remaining <= TimeSpan.Zero) { cancellation.Cancel(); Token.ThrowIfCancellationRequested(); }
    }

    public void Resume()
    {
        Token.ThrowIfCancellationRequested();
        if (--pauses != 0) return;
        started = Stopwatch.GetTimestamp();
        cancellation.CancelAfter(remaining);
    }

    public void Dispose()
    {
        group?.Remove(this);
        cancellation.Dispose();
    }
}
