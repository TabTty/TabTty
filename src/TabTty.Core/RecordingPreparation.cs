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
        SemaphoreSlim? serialization = null)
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
            try
            {
                var value = await issued.WaitAsync(token).ConfigureAwait(false);
                token.ThrowIfCancellationRequested();
                Remaining();
                ReleaseSlots();
                return value;
            }
            catch
            {
                _ = ReleaseAfterCompletionAsync(issued);
                throw;
            }
        }
        catch (OperationCanceledException) when (timeout.IsCancellationRequested && !activation.IsCancellationRequested)
        { throw new RecordingStartException(TimedOut); }

        async Task ReleaseAfterCompletionAsync(Task<T> issued)
        {
            try
            {
                var value = await issued.ConfigureAwait(false);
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
