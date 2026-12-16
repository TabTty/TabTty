namespace TabTty.Core;

/// <summary>One attempt's active preparation time, including waits for shared file slots.</summary>
internal sealed class RecordingPreparation(CancellationToken activation, TimeProvider clock)
{
    internal const string TimedOut = "Recording preparation timed out.";
    private readonly long started = clock.GetTimestamp();
    private TimeSpan decisionTime;

    private TimeSpan Remaining()
    {
        activation.ThrowIfCancellationRequested();
        var remaining = TimeSpan.FromSeconds(30) + decisionTime - clock.GetElapsedTime(started);
        return remaining > TimeSpan.Zero ? remaining : throw new RecordingStartException(TimedOut);
    }

    internal CancellationToken Activation => activation;

    // Called by the presenter when the decision is visible. End the pause in
    // the answer handler itself, before closing the dialog or dispatching work.
    internal Action BeginDecision()
    {
        Remaining();
        long visible = clock.GetTimestamp();
        bool answered = false;
        return () =>
        {
            if (answered) return;
            decisionTime += clock.GetElapsedTime(visible);
            answered = true;
        };
    }

    internal Task<SessionRecording> OpenAsync(Func<CancellationToken, SessionRecording> open) =>
        RunAsync(open, static part => part.FinishAsync());

    internal async Task<T> RunAsync<T>(Func<CancellationToken, T> work, Func<T, Task>? release = null,
        SemaphoreSlim? serialization = null, Func<T, CancellationToken, Task>? initialize = null)
    {
        using var timeout = new CancellationTokenSource(Remaining(), clock);
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(activation, timeout.Token);
        var token = deadline.Token;
        var slots = ApplicationResources.FilePreparations;
        try
        {
            if (serialization is not null) await serialization.WaitAsync(token).ConfigureAwait(false);
            try { await slots.WaitAsync(token).ConfigureAwait(false); }
            catch { serialization?.Release(); throw; }
            var issued = Task.Run(() =>
            {
                token.ThrowIfCancellationRequested();
                Remaining();
                return work(token);
            });
            Task? initialization = null;
            try
            {
                var value = await issued.WaitAsync(token).ConfigureAwait(false);
                token.ThrowIfCancellationRequested();
                Remaining();
                // Deferred overwrite and BOM writes still own this preparation slot.
                if (initialize is not null)
                {
                    initialization = initialize(value, token);
                    await initialization.WaitAsync(token).ConfigureAwait(false);
                }
                ReleaseSlots();
                return value;
            }
            catch
            {
                // A rejected handoff owns an already opened group. Close it
                // before callers can inspect or reopen the previous files.
                // An abandoned open still releases its own slot when it returns.
                var cleanup = ReleaseAfterCompletionAsync(issued, initialization);
                if (initialization is { IsCompleted: true }) await cleanup.ConfigureAwait(false);
                throw;
            }
        }
        catch (OperationCanceledException) when (timeout.IsCancellationRequested && !activation.IsCancellationRequested)
        { throw new RecordingStartException(TimedOut); }

        async Task ReleaseAfterCompletionAsync(Task<T> issued, Task? initialization)
        {
            try
            {
                var value = await issued.ConfigureAwait(false);
                // A deadline ends the caller's wait. Keep admission charged until
                // the in-flight initializer and its file cleanup actually settle.
                if (initialization is not null)
                    await initialization.ConfigureAwait(ConfigureAwaitOptions.SuppressThrowing);
                if (release is not null) await release(value).ConfigureAwait(false);
            }
            catch (Exception) when (issued.IsFaulted || issued.IsCanceled) { }
            finally { ReleaseSlots(); }
        }

        void ReleaseSlots()
        {
            slots.Release();
            serialization?.Release();
        }
    }
}
