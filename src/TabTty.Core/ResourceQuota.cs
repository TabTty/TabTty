namespace TabTty.Core;

internal class ResourceLimitException(string message = ResourceLimitException.Description) : IOException(message)
{
    internal const string Description = "The session reached its resource limit. Capture may be incomplete.";
}

internal sealed class InputQueueFullException() : ResourceLimitException(QueueDescription)
{
    internal const string QueueDescription = "The terminal input queue reached its limit.";
}

internal sealed class ResourceQuota(long limit, ResourceQuota? parent = null,
    string message = ResourceLimitException.Description, bool collectOnPressure = true,
    Func<ResourceLimitException>? failure = null, bool trackPeak = false)
{
    private long used;
    private long peak;
    private TaskCompletionSource? spaceAvailable;

    internal async ValueTask<ResourceReservation> ReserveUnitWhenAvailableAsync(CancellationToken token)
    {
        while (true)
        {
            token.ThrowIfCancellationRequested();
            try { return Reserve(1); }
            catch (InputQueueFullException)
            {
                var signal = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                var changed = Interlocked.CompareExchange(ref spaceAvailable, signal, null) ?? signal;
                if (Used >= limit) await changed.Task.WaitAsync(token).ConfigureAwait(false);
            }
        }
    }
    public long Used => Interlocked.Read(ref used);
    internal long Peak => Interlocked.Read(ref peak);

    public ResourceReservation Reserve(long size)
    {
        var reservation = new ResourceReservation(this);
        reservation.Resize(size);
        return reservation;
    }

    internal void Change(long delta)
    {
        if (delta == 0) return;
        if (delta < 0)
        {
            Interlocked.Add(ref used, delta);
            parent?.Change(delta);
            if (Volatile.Read(ref spaceAvailable) is not null)
                Interlocked.Exchange(ref spaceAvailable, null)?.TrySetResult();
            return;
        }
        if (TryAcquire(delta)) return;
        if (collectOnPressure && limit >= 1024 * 1024)
        {
            GC.Collect(2, GCCollectionMode.Optimized, blocking: true);
            GC.WaitForPendingFinalizers();
            if (TryAcquire(delta)) return;
        }
        throw failure?.Invoke() ?? new ResourceLimitException(message);
    }

    private bool TryAcquire(long delta)
    {
        while (true)
        {
            long current = Used;
            if (delta > limit - current) return false;
            if (Interlocked.CompareExchange(ref used, current + delta, current) != current) continue;
            if (parent is null || parent.TryAcquire(delta))
            {
                if (trackPeak)
                {
                    long next = current + delta;
                    long observed;
                    while ((observed = Peak) < next && Interlocked.CompareExchange(ref peak, next, observed) != observed) { }
                }
                return true;
            }
            Interlocked.Add(ref used, -delta);
            return false;
        }
    }
}

internal sealed class ResourceReservation(ResourceQuota quota) : IDisposable
{
    private long size;
    private bool disposed;
    public long Size => size;

    public void Resize(long value)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(value);
        lock (this)
        {
            ObjectDisposedException.ThrowIf(disposed, this);
            quota.Change(value - size);
            size = value;
        }
    }

    public void Add(long delta)
    {
        if (delta != 0) Resize(checked(size + delta));
    }

    internal ResourceReservation Separate(long chargedBytes)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(chargedBytes);
        lock (this)
        {
            ObjectDisposedException.ThrowIf(disposed, this);
            if (chargedBytes > size) throw new InvalidDataException("The operation exceeded its reserved output bound.");
            var ownership = new ResourceReservation(quota) { size = chargedBytes };
            size -= chargedBytes;
            return ownership;
        }
    }

    internal void Absorb(ResourceReservation source)
    {
        ArgumentNullException.ThrowIfNull(source);
        if (ReferenceEquals(source, this)) return;
        if (!ReferenceEquals(quota, source.Quota))
            throw new InvalidOperationException("The reservations use different quotas.");
        // The owning session orders both reservations.
        lock (this)
        lock (source)
        {
            ObjectDisposedException.ThrowIf(disposed || source.disposed, this);
            size = checked(size + source.size);
            source.size = 0;
        }
    }

    private ResourceQuota Quota => quota;

    public void Dispose()
    {
        Release();
        GC.SuppressFinalize(this);
    }

    private void Release()
    {
        lock (this)
        {
            if (disposed) return;
            quota.Change(-size);
            size = 0;
            disposed = true;
        }
    }

    ~ResourceReservation() => Release();
}

internal static class ApplicationResources
{
    public static ResourceQuota TerminalState { get; } = new(4L * 1024 * 1024 * 1024, trackPeak: true);
    public static ResourceQuota Receive { get; } = new(128L * 1024 * 1024, trackPeak: true);
    public static ResourceQuota LogPayload { get; } = new(256L * 1024 * 1024, trackPeak: true);
    public static SemaphoreSlim LogIo { get; } = new(128);
    public static ResourceQuota SearchCache { get; } = new(64L * 1024 * 1024);
    // WPF finalizers can need the dispatcher that is requesting this cache
    // entry. Fall back to uncached drawing instead of waiting during layout.
    public static ResourceQuota LayoutCache { get; } = new(128L * 1024 * 1024, collectOnPressure: false
#if RENDER_DIAGNOSTICS
        , trackPeak: true
#endif
    );
    public static SemaphoreSlim FilePreparations { get; } = new(4);
}
