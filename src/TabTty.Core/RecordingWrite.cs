namespace TabTty.Core;

internal enum RecordingWriteState { Unissued, Pending, Completed }

internal sealed class RecordingWrite(CancellationToken admission)
{
    private readonly object gate = new();
    private Func<RecordingWriteState>? status;
    private Action? withdraw;

    internal RecordingWriteState State => Snapshot(out _);

    internal RecordingWriteState Snapshot(out Action? withdrawUnissued)
    {
        lock (gate)
        {
            var state = status?.Invoke() ?? RecordingWriteState.Unissued;
            withdrawUnissued = state == RecordingWriteState.Unissued ? withdraw : null;
            return state;
        }
    }

    internal void Observe(Func<RecordingWriteState> fileStatus, Action? withdrawUnissued = null)
    {
        lock (gate)
        {
            admission.ThrowIfCancellationRequested();
            status = fileStatus;
            withdraw = withdrawUnissued;
        }
    }

    // Managed asynchronous providers return a completion handle at submission.
    internal ValueTask Submit(Func<ValueTask> issue)
    {
        lock (gate)
        {
            admission.ThrowIfCancellationRequested();
            try
            {
                var operation = issue();
                status = () => operation.IsCompleted ? RecordingWriteState.Completed : RecordingWriteState.Pending;
                var completion = operation.AsTask();
                status = () => completion.IsCompleted ? RecordingWriteState.Completed : RecordingWriteState.Pending;
                return new(completion);
            }
            catch
            {
                status = static () => RecordingWriteState.Completed;
                throw;
            }
        }
    }
}
