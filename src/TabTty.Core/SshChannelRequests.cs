namespace TabTty.Core;

internal readonly struct SshChannelDispatch(SshChannelFrame.Route route, TaskCompletionSource<bool>? target)
{
    internal SshChannelFrame.Route Route => route;

    internal bool Notify()
    {
        bool accepted = route == SshChannelFrame.Route.Success;
        target!.SetResult(accepted);
        return accepted;
    }
}

// A committed want-reply request retains its correlation slot even when the
// initiating caller leaves. Notifications do not enter this ledger.
internal sealed class SshChannelRequests(NativeSshMux mux, uint channel = 0)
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
        if (frame.Recipient != channel) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
        // Dispatch consumes the protocol slot. Capture its observer before a writer
        // can register the next request, even if notification runs later.
        lock (gate)
        {
            var route = mux.Route(frame, closure);
            if (route is not (SshChannelFrame.Route.Success or SshChannelFrame.Route.Failure))
                return new(route, null);
            if (pending is not { } request) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshChannelFrame);
            pending = null;
            return new(route, request);
        }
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
