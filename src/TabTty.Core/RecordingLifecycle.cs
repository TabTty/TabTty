namespace TabTty.Core;

internal enum RecordingDisposition { Inactive, Active, Saving, Saved, Incomplete }

internal enum RecordingFailureKind
{
    Other, WriteTimeout, FlushTimeout, CloseTimeout, PreparationTimeout, DestinationChanged,
    OperationPending, FilesInUse, InputQueueLimit, EngineFailure, QueueLimit, ApplicationLimit, ResourceLimit
}

internal sealed class RecordingOperationException(RecordingFailure failure) : IOException(failure.Message)
{
    internal RecordingFailure Failure { get; } = failure;
}

internal sealed record RecordingFailure(string Message, SerialReceiveFault? SerialFault = null,
    SessionProtocolError? ProtocolError = null, RecordingFailureKind Kind = RecordingFailureKind.Other)
{
    internal static readonly RecordingFailure WriteTimeout = new(SessionRecording.WriteTimedOut, Kind: RecordingFailureKind.WriteTimeout);
    internal static readonly RecordingFailure ResourceLimit = new(ResourceLimitException.Description, Kind: RecordingFailureKind.ResourceLimit);
    private const string FlushTimedOut = "Recording flush timed out.";
    internal static readonly RecordingFailure OperationPending = new("A recording operation is still pending.", Kind: RecordingFailureKind.OperationPending);
    internal static readonly RecordingFailure FilesInUse = new("The previous recording part still owns its files.", Kind: RecordingFailureKind.FilesInUse);
    internal static readonly RecordingFailure QueueLimit = new("The recording queue reached its limit.", Kind: RecordingFailureKind.QueueLimit);
    internal static readonly RecordingFailure ApplicationLimit = new("The application recording budget reached its limit.", Kind: RecordingFailureKind.ApplicationLimit);
    internal static readonly RecordingFailure FlushTimeout = new(FlushTimedOut, Kind: RecordingFailureKind.FlushTimeout);
    internal static readonly RecordingFailure CloseTimeout = new(SessionRecording.CloseTimedOut, Kind: RecordingFailureKind.CloseTimeout);

    internal static RecordingFailureKind Classify(string? diagnostic) => diagnostic switch
    {
        SessionRecording.WriteTimedOut => RecordingFailureKind.WriteTimeout,
        NativeTerminalExecutionException.ExecutionFailed => RecordingFailureKind.EngineFailure,
        InputQueueFullException.QueueDescription => RecordingFailureKind.InputQueueLimit,
        ResourceLimitException.Description => RecordingFailureKind.ResourceLimit,
        FlushTimedOut => RecordingFailureKind.FlushTimeout,
        SessionRecording.CloseTimedOut => RecordingFailureKind.CloseTimeout,
        RecordingPreparation.TimedOut => RecordingFailureKind.PreparationTimeout,
        RecordingDestinationChangedException.Description => RecordingFailureKind.DestinationChanged,
        _ when diagnostic == OperationPending.Message => OperationPending.Kind,
        _ when diagnostic == FilesInUse.Message => FilesInUse.Kind,
        _ when diagnostic == QueueLimit.Message => QueueLimit.Kind,
        _ when diagnostic == ApplicationLimit.Message => ApplicationLimit.Kind,
        _ => RecordingFailureKind.Other,
    };

    internal static RecordingFailure FromReceive(Exception error) => error switch
    {
        NativeTerminalExecutionException and not ReceiveConverterInitializationException => new(error.Message, Kind: RecordingFailureKind.EngineFailure),
        InputQueueFullException => new(error.Message, Kind: RecordingFailureKind.InputQueueLimit),
        ResourceLimitException when SessionProtocolErrors.Code(error) is null => ResourceLimit,
        _ => new(error.Message, (error as SerialLineException)?.Fault, SessionProtocolErrors.Code(error))
    };
}

internal readonly record struct RecordingStatus(int Part, RecordingDisposition Disposition, RecordingFailure? Failure, bool ReleasePending);
internal readonly record struct RecordingOperationResult(RecordingStatus Status, bool Changed);
internal readonly record struct RecordingPartNotice(int FailedPart, RecordingFailure Failure, int? ResumedPart);

/// <summary>Owns the recording intervals and outstanding file work for one terminal generation.</summary>
internal sealed class RecordingLifecycle(TerminalOutput terminal, SessionOrderGate terminalOrder,
    Func<bool> canActivate, Action finalizeReceive, Action<string> failConnection,
    MacroRun? macro, SessionRecording? initial, int initialPart)
{
    private readonly SemaphoreSlim changes = new(1);
    private readonly CancellationTokenSource receiveEnding = new();

    // EOF owns terminalOrder before it waits for a processing slot.
    internal void ReceiveEnding() => receiveEnding.Cancel();
    private readonly CancellationTokenSource closing = new();
    private readonly object gate = new();
    private SessionRecording? part = initial;
    // A rejected writer can still own files after the last saved part is visible.
    private SessionRecording? fileOwner = initial;
    private Task fileRelease = initial?.ActualRelease ?? Task.CompletedTask;
    private RecordingStart? opening;
    private int number = initialPart;
    private int interval;
    private volatile bool active = initial is not null;
    private volatile bool protectedClose;
    private TerminalRecordings? projections;
    private Task<RecordingOperationResult>? pause, close;

    internal string? Failure => Volatile.Read(ref part)?.Failure;
    private readonly List<RecordingPartNotice> notices = [];
    private int lastFailedPart;
    internal event Action? NoticesChanged;

    // The tab can drain more than one occurrence in one dispatcher turn.
    private void RecordNotice(SessionRecording owner, int? resumedPart = null)
    {
        if (owner.FailureDetail is not { } error || owner.StartFailure) return;
        if (owner.PartNumber == lastFailedPart && resumedPart is null) return;
        lastFailedPart = owner.PartNumber;
        var notice = new RecordingPartNotice(owner.PartNumber, error, resumedPart);
        if (notices.Count > 0 && notices[^1].FailedPart == owner.PartNumber) notices[^1] = notice;
        else notices.Add(notice);
    }

    internal RecordingPartNotice[] DrainNotices()
    {
        lock (gate)
        {
            if (part is { } current) RecordNotice(current);
            var batch = notices.ToArray();
            notices.Clear();
            return batch;
        }
    }

    internal RecordingStatus Status
    {
        get
        {
            var current = Volatile.Read(ref part);
            if (current is null) return new(0, RecordingDisposition.Inactive, null, false);
            var pending = !current.ActualRelease.IsCompleted;
            var failure = current.FailureDetail;
            return new(current.PartNumber, failure is not null ? RecordingDisposition.Incomplete :
                active ? RecordingDisposition.Active : pending ? RecordingDisposition.Saving :
                RecordingDisposition.Saved, failure, !ActualRelease.IsCompleted);
        }
    }

    internal Task ActualRelease => Volatile.Read(ref fileRelease);

    internal void Bind(ConnectionProfile profile, int retainedRows, (int Columns, int Rows) grid)
    {
        if (part is not { } current) return;
        projections = new TerminalRecordings(terminal, profile, retainedRows, grid, RefuseActiveRecording);
        try { projections.Start(current, checked(++interval)); }
        catch { projections.ReleaseReceiveOnlyState(); throw; }
        ObserveFailure(current);
    }

    internal void Receive(TerminalReceiveSource source, byte[] payload, CancellationToken token)
    {
        StopFailedPart();
        if (projections is null) terminal.Receive(source, payload, token);
        else projections.Receive(source, payload, token);
        StopFailedPart();
    }

    internal void Echo(ReadOnlySpan<byte> payload, ResourceReservation? prepaid)
    {
        StopFailedPart();
        if (projections is null) terminal.EchoUtf8(payload, prepaid);
        else projections.Echo(payload, prepaid);
        StopFailedPart();
    }

    internal void Resize(int columns, int rows)
    {
        StopFailedPart();
        if (projections is null) terminal.Resize(columns, rows);
        else projections.Resize(columns, rows);
        StopFailedPart();
    }

    // These ordered methods run within terminalOrder. File completion is independently owned.
    internal void CompleteReceive(bool keepInterval, Exception? failure = null)
    {
        try
        {
            if (projections is null) terminal.CompleteReceive();
            else projections.CompleteReceive(flushText: keepInterval && active);
        }
        catch (Exception exception) when (exception is ResourceLimitException or NativeTerminalExecutionException)
        {
            // Record the receive failure before cutoff sees the failed model.
            MarkIncomplete(RecordingFailure.FromReceive(exception));
            throw;
        }
        finally
        {
            if (keepInterval)
            {
                StopFailedPart();
                if (active) part?.FlushReceived();
            }
            else
            {
                try { Cutoff(failure); }
                finally { ReleaseReceiveOnlyState(); }
            }
        }
    }

    internal Task<RecordingOperationResult> CompleteDisconnectAsync()
    {
        lock (gate) return close ??= CompleteDisconnectOwnedAsync();
    }

    internal void Cutoff(Exception? failure = null)
    {
        var failedPart = active && failure is not null ? part : null;
        EndInterval();
        if (failedPart is not null) failedPart.MarkReceiveIncomplete(failure!);
        Volatile.Read(ref part)?.FinishAsync();
    }

    internal void MarkIncomplete(string message) => MarkIncomplete(new RecordingFailure(message));

    internal void MarkIncomplete(RecordingFailure failure)
    {
        // Receive work after cutoff belongs to the session, outside this part.
        if (!active) return;
        Volatile.Read(ref part)?.MarkIncomplete(failure);
        EndInterval();
    }

    internal void ReleaseReceiveOnlyState() => projections?.ReleaseReceiveOnlyState();

    internal Task<RecordingOperationResult> PauseAsync(CancellationToken observation)
    {
        observation.ThrowIfCancellationRequested();
        lock (gate)
        {
            if (pause is not { IsCompleted: false }) pause = PauseOwnedAsync();
            return pause.WaitAsync(observation);
        }
    }

    private async Task<RecordingOperationResult> PauseOwnedAsync()
    {
        await changes.WaitAsync().ConfigureAwait(false);
        SessionRecording? current;
        bool changed;
        try
        {
            await terminalOrder.WaitAsync().ConfigureAwait(false);
            try
            {
                StopFailedPart();
                changed = active;
                Cutoff();
                current = part;
            }
            finally { terminalOrder.Release(); }
            if (current is null) return new(Status, changed);
            await Task.WhenAny(current.ActualRelease, current.Incomplete).ConfigureAwait(false);
            if (current.Failure is null) await current.ActualRelease.ConfigureAwait(false);
            return new(Status, changed);
        }
        finally { changes.Release(); }
    }

    internal Task<RecordingOperationResult> ResumeAsync(CancellationToken activation) => StartPartAsync(retry: false, activation);
    internal Task<RecordingOperationResult> RetryAsync(CancellationToken activation) => StartPartAsync(retry: true, activation);

    private async Task<RecordingOperationResult> StartPartAsync(bool retry, CancellationToken activation)
    {
        if (!await changes.WaitAsync(0, activation).ConfigureAwait(false))
            throw new RecordingOperationException(RecordingFailure.OperationPending);
        RecordingStart? start = null;
        try
        {
            var current = Volatile.Read(ref part) ?? throw new InvalidOperationException("Recording is disabled in the profile.");
            if (current.Failure is null && (active || retry)) return new(Status, Changed: false);
            if (retry && !current.ActualRelease.IsCompleted)
                throw new RecordingOperationException(RecordingFailure.FilesInUse);
            await ActualRelease.WaitAsync(activation).ConfigureAwait(false);
            // A cancelled start can restore the last committed part during release.
            var previous = Volatile.Read(ref part)!;
            start = new RecordingStart(this, previous, activation);
            if (previous.StartFailure)
                throw new RecordingStartException(await previous.StartFailureReported.ConfigureAwait(false));
            // Reject an ended receive direction before handing any path to the writer.
            EnsureCanActivate(activation);
            await start.RunAsync(checked(++number)).ConfigureAwait(false);
            return new(Status, Changed: start.Committed);
        }
        catch (Exception error) when (start is { Committed: false } && error is not TransportClosedException &&
            !activation.IsCancellationRequested && canActivate() && error is
            (IOException or UnauthorizedAccessException or InvalidDataException or ArgumentException or
             NotSupportedException or OperationCanceledException or FormatException))
        {
            failConnection(error.Message);
            throw;
        }
        finally { changes.Release(); }
    }

    // One attempt owns the provisional writer even if its caller stops waiting.
    // The release task follows the handoff from directory scan to writer close.
    private sealed class RecordingStart(RecordingLifecycle owner, SessionRecording previous, CancellationToken caller)
    {
        private readonly TaskCompletionSource<Task> handoff = new(TaskCreationOptions.RunContinuationsAsynchronously);
        private CancellationTokenSource? openCancellation;
        private int next;
        private CancellationToken preparation;
        private volatile bool committed;

        internal bool Committed => committed;

        internal Task RunAsync(int number)
        {
            next = number;
            return new RecordingPreparation(caller, TimeProvider.System).RunAsync(Open, CleanupAsync, initialize: InitializeAsync);
        }

        // Only called while the lifecycle lock protects the published open.
        internal void Discard() => openCancellation!.Cancel();

        private SessionRecording Open(CancellationToken token)
        {
            using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
            lock (owner.gate)
            {
                owner.EnsureCanActivate(token);
                openCancellation = stop;
                // Disconnect must join the same promise already published to
                // observers, even after the writer takes ownership of the file.
                Volatile.Write(ref owner.fileRelease, handoff.Task.Unwrap());
                Volatile.Write(ref owner.opening, this);
            }
            SessionRecording? candidate = null;
            try
            {
                // The writer outlives this start operation and must not retain the previous part.
                return candidate = previous.PrepareNextPart(next, stop.Token, ReportRejectedClose,
                    owner.IsCloseProtected);
            }
            catch (OperationCanceledException) when (stop.IsCancellationRequested && !token.IsCancellationRequested)
            { throw new TransportClosedException(); }
            finally
            {
                lock (owner.gate)
                {
                    if (candidate is not null)
                    {
                        Volatile.Write(ref owner.fileOwner, candidate);
                        if (owner.protectedClose) candidate.ProtectClose();
                    }
                    handoff.SetResult(candidate?.ActualRelease ?? Task.CompletedTask);
                    Volatile.Write(ref owner.opening, null);
                    openCancellation = null;
                }
            }
        }

        private void ReportRejectedClose(RecordingFailure failure)
        {
            lock (owner.gate)
            {
                if (owner.part?.PartNumber == next) return;
                owner.notices.Add(new RecordingPartNotice(next, failure, null));
            }
            owner.NotifyChange();
        }

        private Task CleanupAsync(SessionRecording candidate) =>
            committed ? Task.CompletedTask : candidate.FinishAsync();

        private async Task InitializeAsync(SessionRecording candidate, CancellationToken token)
        {
            preparation = token;
            Task ready;
            await owner.Order.WaitAsync(token).ConfigureAwait(false);
            try { ready = HandOff(candidate); }
            finally { owner.Order.Release(); }
            await ready.ConfigureAwait(false);
            if (previous.Failure is not null) owner.NotifyChange();
        }

        private Task HandOff(SessionRecording candidate)
        {
            lock (owner.gate)
            {
                owner.EnsureCanActivate(preparation);
                owner.StopFailedPart();
                Volatile.Write(ref owner.part, candidate);
                owner.ObserveFailure(candidate);
                return candidate.InitializeAsync((initialize, discard) => CommitAsync(candidate, initialize, discard), () =>
                {
                    lock (owner.gate) Volatile.Write(ref owner.part, previous);
                });
            }
        }

        private async Task CommitAsync(SessionRecording candidate, Action<CancellationToken>? initialize, CancellationToken discard)
        {
            using var stop = CancellationTokenSource.CreateLinkedTokenSource(
                preparation, discard, owner.receiveEnding.Token, owner.closing.Token);
            try
            {
                owner.EnsureCanActivate(preparation);
                // File I/O never holds the terminal order gate.
                initialize?.Invoke(stop.Token);
                await owner.Order.WaitAsync(stop.Token).ConfigureAwait(false);
                try
                {
                    lock (owner.gate)
                    {
                        owner.EnsureCanActivate(stop.Token);
                        if (candidate.Failure is not null) throw new TransportClosedException();
                        owner.projections!.Start(candidate, checked(++owner.interval));
                        owner.active = true;
                        owner.RecordNotice(previous, next);
                        committed = true;
                    }
                    owner.RecordingRecovered();
                }
                finally { owner.Order.Release(); }
            }
            catch (OperationCanceledException) when (!discard.IsCancellationRequested &&
                (caller.IsCancellationRequested || owner.receiveEnding.IsCancellationRequested ||
                 owner.closing.IsCancellationRequested || !owner.CanActivate))
            {
                if (owner.receiveEnding.IsCancellationRequested) throw new RecordingReceiveEndedException();
                throw new TransportClosedException();
            }
            catch (OperationCanceledException) when (preparation.IsCancellationRequested &&
                !caller.IsCancellationRequested && !discard.IsCancellationRequested)
            { throw new RecordingStartException(RecordingPreparation.TimedOut); }
        }
    }

    private SessionOrderGate Order => terminalOrder;
    private bool CanActivate => canActivate();
    private void NotifyChange() => NoticesChanged?.Invoke();
    private void RecordingRecovered() => macro?.RecordingRecovered();

    private void EnsureCanActivate(CancellationToken activation)
    {
        activation.ThrowIfCancellationRequested();
        if (receiveEnding.IsCancellationRequested) throw new RecordingReceiveEndedException();
        if (protectedClose || !canActivate()) throw new TransportClosedException();
    }

    private bool IsCloseProtected() => protectedClose;

    internal void ProtectClose()
    {
        lock (gate)
        {
            protectedClose = true;
            fileOwner?.ProtectClose();
        }
        closing.Cancel();
    }

    internal bool RequestLoss()
    {
        lock (gate)
        {
            if (!protectedClose) return false;
            if (opening is null) return fileOwner?.Abandon() == true;
            opening.Discard();
            return true;
        }
    }

    private async Task<RecordingOperationResult> CompleteDisconnectOwnedAsync()
    {
        await changes.WaitAsync().ConfigureAwait(false);
        try
        {
            bool changed = active || !ActualRelease.IsCompleted;
            await terminalOrder.WaitAsync().ConfigureAwait(false);
            try { finalizeReceive(); }
            finally { terminalOrder.Release(); }
            if (Volatile.Read(ref fileOwner) is { } current) await current.FinishAsync().ConfigureAwait(false);
            await ActualRelease.ConfigureAwait(false);
            return new(Status, changed);
        }
        finally { changes.Release(); }
    }

    private void ObserveFailure(SessionRecording owner) => _ = PublishFailureAsync(owner);

    private async Task PublishFailureAsync(SessionRecording owner)
    {
        await Task.WhenAny(owner.Incomplete, owner.ActualRelease).ConfigureAwait(false);
        if (owner.Failure is null) return;
        string? fatal = null;
        await terminalOrder.WaitAsync().ConfigureAwait(false);
        try
        {
            if (!ReferenceEquals(part, owner)) return;
            if (active) StopFailedPart();
            if (owner.StartFailure) fatal = await owner.StartFailureReported.ConfigureAwait(false);
            else
            {
                lock (gate) RecordNotice(owner);
                macro?.RecordingFailed();
            }
        }
        finally { terminalOrder.Release(); }
        if (fatal is null)
        {
            NoticesChanged?.Invoke();
            // A queue failure can precede the result of an issued first payload.
            // Retry waits for this part's release and checks its start outcome.
            await Task.WhenAny(owner.StartFailureReported, owner.ActualRelease).ConfigureAwait(false);
            if (!owner.StartFailure || !ReferenceEquals(Volatile.Read(ref part), owner)) return;
            fatal = await owner.StartFailureReported.ConfigureAwait(false);
        }
        failConnection(fatal);
    }

    private void StopFailedPart()
    {
        if (part?.Failure is not null) EndInterval();
    }

    private void RefuseActiveRecording()
    {
        if (!active) throw new ResourceLimitException();
        MarkIncomplete(RecordingFailure.ResourceLimit);
    }

    private void EndInterval()
    {
        if (!active || part is not { } current) return;
        active = false;
        int cutoff = checked(++interval);
        try { projections?.End(cutoff, abort: current.Failure is not null); }
        catch (ResourceLimitException)
        {
            current.MarkIncomplete(RecordingFailure.ResourceLimit);
            projections?.End(cutoff, abort: true);
        }
    }

    internal static Task<SessionRecording> PreparePartAsync(Func<CancellationToken, SessionRecording> open, CancellationToken activation) =>
        new RecordingPreparation(activation, TimeProvider.System).OpenAsync(open);
}
