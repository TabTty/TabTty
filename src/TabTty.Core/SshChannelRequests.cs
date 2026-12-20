namespace TabTty.Core;

internal readonly struct SshChannelReply(TaskCompletionSource<bool> target, bool accepted)
{
    internal bool Notify()
    {
        target.SetResult(accepted);
        return accepted;
    }
}

internal readonly struct SshChannelDispatch
{
    internal SshChannelFrame.Route Route { get; }
    internal SshChannelReply? Reply { get; }

    internal SshChannelDispatch(SshChannelFrame.Route route, ref TaskCompletionSource<bool>? pending)
    {
        Route = route;
        bool accepted;
        switch (route)
        {
            case SshChannelFrame.Route.Success: accepted = true; break;
            case SshChannelFrame.Route.Failure: accepted = false; break;
            default: return;
        }
        if (pending is null) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
        Reply = new SshChannelReply(pending, accepted);
        pending = null;
    }
}

internal interface ISshChannelRouter
{
    void Commit(uint channel);
    SshChannelFrame.Route Route(SshChannelFrame frame, SshChannelClosure closure);
}

// A committed want-reply request retains its correlation slot even when the
// initiating caller leaves. Notifications do not enter this ledger.
internal sealed class SshChannelRequests(ISshChannelRouter mux, uint channel = 0)
{
    private readonly object gate = new();
    private TaskCompletionSource<bool>? pending;
    private Exception? closed;

    internal async Task<bool> RequestAsync(Func<Action, Task> submit, CancellationToken observation)
    {
        var reply = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        await submit(() =>
        {
            lock (gate)
            {
                if (closed is { } failure) throw failure;
                mux.Commit(channel);
                pending = reply;
            }
        }).ConfigureAwait(false);
        return await reply.Task.WaitAsync(observation).ConfigureAwait(false);
    }

    internal SshChannelDispatch Dispatch(SshChannelFrame frame, SshChannelClosure closure)
    {
        // Dispatch consumes the protocol slot. Capture its observer before a writer
        // can register the next request, even if notification runs later.
        lock (gate) return new(mux.Route(frame, closure), ref pending);
    }

    internal void End(Exception failure)
    {
        lock (gate)
        {
            closed ??= failure;
            if (pending is not { } request) return;
            pending = null;
            request.TrySetException(failure);
            _ = request.Task.Exception;
        }
    }
}
