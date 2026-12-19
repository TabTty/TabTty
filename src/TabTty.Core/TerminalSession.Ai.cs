namespace TabTty.Core;

internal sealed class AiInputRejectedException(string code) : TransportAdmissionRejectedException(code)
{
    internal string Code { get; } = code;
}

internal sealed class AiInputLease : IDisposable
{
    private readonly object gate = new();
    private readonly CancellationTokenSource revoked = new();
    internal ReportedMouse Presses { get; } = new();
    internal CancellationToken Token { get; }
    private Task? cancellation;
    internal bool IsRevoked { get; private set; }
    internal long ConfirmedReleaseBytes { get; set; }

    internal AiInputLease() => Token = revoked.Token;

    internal void Revoke()
    {
        lock (gate)
        {
            if (IsRevoked) return;
            IsRevoked = true;
            cancellation = revoked.CancelAsync();
        }
    }

    internal ValueTask StartWrite(AiInputAttempt attempt, Func<ValueTask> write)
    {
        lock (gate)
        {
            if (IsRevoked) throw new AiInputRejectedException("control_required");
            attempt.MarkAdmitted();
            return write();
        }
    }

    internal void AdmitWrite(AiInputAttempt attempt)
    {
        lock (gate)
        {
            if (IsRevoked) throw new AiInputRejectedException("control_required");
            try { attempt.MarkAdmitted(); }
            catch (OperationCanceledException)
            {
                throw new AiInputRejectedException("control_required");
            }
        }
    }

    public void Dispose()
    {
        Revoke();
        if (cancellation!.IsCompleted) revoked.Dispose();
        else _ = cancellation.ContinueWith(_ => revoked.Dispose(), TaskScheduler.Default);
    }
}

internal sealed class AiInputAttempt(AiInputLease lease, long layoutEpoch, CancellationToken cancellation,
    Func<bool>? observationExpired = null)
{
    private int admitted;
    internal AiInputLease Lease { get; } = lease;
    internal long LayoutEpoch { get; } = layoutEpoch;
    internal CancellationToken Cancellation { get; } = cancellation;
    internal bool Admitted => Volatile.Read(ref admitted) != 0;
    internal InputStop StopSignals(CancellationToken linked) => new(linked, Lease.Token, Cancellation);
    internal int CompletedWrites { get; private set; }
    internal TransportSubmission? Submission { get; private set; }
    internal long DefinitePayloadBytes { get; private set; }
    internal PasteReplyException? ReplyFailure { get; set; }
    internal void MarkAdmitted()
    {
        Cancellation.ThrowIfCancellationRequested();
        if (!Admitted && observationExpired?.Invoke() == true)
            throw new AiInputRejectedException("stale_observation");
        Volatile.Write(ref admitted, 1);
    }
    internal void CompleteWrite(int payloadBytes = 0)
    {
        CompletedWrites++;
        DefinitePayloadBytes += payloadBytes;
    }
    internal void RecordOrdinarySubmission(TransportSendResult result)
    {
        Submission = result.Status;
        if (result.Error is null || result.DefiniteBytes != 0) CompleteWrite(result.DefiniteBytes);
    }
    internal void RecordPasteFailure(PasteWriteException failure)
    {
        if (CompletedWrites == 0) Submission = failure.Submission;
    }
    internal void RecordPasteStop()
    {
        // A successful opening marker also counts as a completed write.
        if (CompletedWrites == 0) Submission = TransportSubmission.NotIssued;
    }
}

internal readonly record struct AiTerminalState(long LayoutEpoch, int Revision, int Columns, int Rows,
    int CursorRow, int CursorColumn, bool CursorVisible, TerminalCursorShape CursorStyle, bool IsAlternate,
    bool ApplicationCursor, bool ApplicationKeypad, bool BracketedPaste, TerminalMouseMode Mouse);

internal readonly record struct AiMouseAction(string Action, int Button, int Row, int Column, TerminalModifiers Modifiers);

public sealed partial class TerminalSession
{
    private AiInputLease? aiInputOwner;
    private readonly object aiActivityGate = new();
    private TaskCompletionSource? aiActivity;
    internal bool HasAiInputOwner => Volatile.Read(ref aiInputOwner) is not null;
    internal bool AiConnectionEnded => disconnected || ended;
    internal string AiReceiveEncoding => profile.ReceiveEncoding;
    internal string AiTransmitEncoding => profile.TransmitEncoding;

    internal AiInputLease? TryGrantAiInput()
    {
        if (!AcceptsInput || AiConnectionEnded || pasteActive || inputUnits.Used != 0) return null;
        var lease = new AiInputLease();
        if (Interlocked.CompareExchange(ref aiInputOwner, lease, null) is null)
        {
            if (inputUnits.Used == 0 && !AiConnectionEnded && !IsMacroOwned) return lease;
            Interlocked.CompareExchange(ref aiInputOwner, null, lease);
        }
        lease.Dispose();
        return null;
    }

    private void EnsureManualInput()
    {
        if (IsMacroOwned) throw new InvalidOperationException("A macro owns terminal input.");
        if (HasAiInputOwner) throw new InvalidOperationException("AI owns terminal input.");
    }

    private void CheckAiInput(AiInputAttempt attempt)
    {
        attempt.Cancellation.ThrowIfCancellationRequested();
        if (!ReferenceEquals(aiInputOwner, attempt.Lease) || attempt.Lease.Token.IsCancellationRequested ||
            IsMacroOwned || disconnected || ended)
            throw new AiInputRejectedException("control_required");
        if (!attempt.Admitted && attempt.LayoutEpoch != terminal.AiLayoutEpoch)
            throw new AiInputRejectedException("stale_observation");
    }

    private void AdmitAiWrite(AiInputAttempt attempt, int? mouseGeneration = null)
    {
        CheckAiInput(attempt);
        if (mouseGeneration is { } expected && terminal.MouseMode.Generation != expected)
            throw new AiInputRejectedException("stale_observation");
        attempt.Lease.AdmitWrite(attempt);
    }

    internal async Task<bool> SendAiPasteAsync(TerminalPaste paste, int characterDelay, int lineDelay,
        bool framePaste, AiInputAttempt attempt, CancellationToken lifetime)
    {
        using var unit = inputUnits.Reserve(1);
        using var memory = ReservePasteWork(paste);
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(attempt.Lease.Token, attempt.Cancellation);
        var delivery = new PasteDelivery();
        try
        {
            bool complete = await SendReservedPasteAsync(paste, characterDelay, lineDelay, stop.Token, lifetime, null,
                ai: attempt, framePaste: framePaste, delivery: delivery).ConfigureAwait(false);
            if (!complete) attempt.RecordPasteStop();
            return complete;
        }
        catch (PasteReplyException error) when (delivery.InputComplete)
        {
            // The reply belongs to the terminal. Replaying this input would duplicate it.
            attempt.ReplyFailure = error;
            return true;
        }
        catch (IOException) when (delivery.InputComplete && !SendDirectionAvailable)
        {
            // Disconnect can win the handoff to queued replies after the
            // final write was confirmed. The input itself is already complete.
            return true;
        }
        catch (PasteWriteException failure)
        {
            attempt.RecordPasteFailure(failure);
            throw;
        }
    }

    internal async Task<(int Row, int Column)?> SendAiInputAsync(TerminalInput input, AiMouseAction? mouse,
        AiInputAttempt attempt, CancellationToken lifetime)
    {
        using var unit = inputUnits.Reserve(1);
        using var memory = inputBytes.Reserve(0);
        using var pending = CancellationTokenSource.CreateLinkedTokenSource(attempt.Lease.Token, attempt.Cancellation, lifetime);
        if (!await EnterOrderedInputAsync(pending.Token, DuringPaste.Ignore).ConfigureAwait(false))
            throw new AiInputRejectedException("busy");
        try { return await SendOrderedAiInputAsync(input, mouse, attempt, pending.Token, lifetime, memory).ConfigureAwait(false); }
        finally { manualInputOrder.Release(); }
    }

    private async Task<(int Row, int Column)?> SendOrderedAiInputAsync(TerminalInput input, AiMouseAction? mouse,
        AiInputAttempt attempt, CancellationToken pending, CancellationToken lifetime, ResourceReservation memory)
    {
        TerminalMouseInput report = default;
        TerminalMouseMode mode = default;
        byte[] echo, payload;
        InputCutoff? cutoff = null;
        ValueTask<TransportSendResult> submission;
        await state.WaitAsync(pending).ConfigureAwait(false);
        using var deadline = PasteWriteDeadline(lifetime);
        try
        {
            CheckAiInput(attempt);
            if (mouse is { } mouseAction)
            {
                mode = terminal.MouseMode;
                if (mouseAction.Row < 1 || mouseAction.Row > terminal.AiRows ||
                    mouseAction.Column < 1 || mouseAction.Column > terminal.AiColumns)
                    throw new AiInputRejectedException("unsupported_action");
                report = attempt.Lease.Presses.Select(mouseAction, mode);
                var plan = terminal.PlanMouse(report, attempt.Lease.Presses.Find(report.Button));
                if (plan.Payload.Length == 0) throw new AiInputRejectedException("unsupported_action");
                report = plan.Effective;
                payload = plan.Payload;
                echo = [];
            }
            else if (input.Kind == TerminalInputKind.Text)
            {
                int length = transmitter.GetByteCount(input.Text, profile.TransmitSevenBitKana);
                int alt = input.Alt ? 1 : 0;
                int closure = transmitter.CanClosePrefix ? NativeTerminalCore.MaxTransmitClosureBytes : 0;
                memory.Resize(StrictUtf8.GetByteCount(input.Text) + (length + alt + closure) * (IsTelnet ? 3L : 1L) + alt * length);
                (payload, echo) = EncodeOperation(input, length);
                cutoff = CreateTextCutoff(input.Text, payload, alt, attempt.StopSignals(pending));
            }
            else (payload, echo) = EncodeOperation(input);
            if (cutoff is null)
            {
                memory.Resize(echo.LongLength + payload.LongLength * (IsTelnet ? 3L : 1L));
                if (IsTelnet || IsSerial)
                    cutoff = new(attempt.StopSignals(pending), offset => offset == 0 ? 0 : payload.Length, null);
            }
            submission = SubmitOrderedPayloadAsync(payload, echo, input.Kind == TerminalInputKind.Text ? input.Text : null,
                input.Alt, deadline.Token, () => AdmitAiWrite(attempt, mouse is null ? null : mode.Generation),
                cutoff, null, attempt.RecordOrdinarySubmission);
        }
        finally { state.Release(); }
        var result = await submission.ConfigureAwait(false);
        await state.WaitAsync().ConfigureAwait(false);
        try
        {
            if (mouse.HasValue) attempt.Lease.Presses.Complete(report, mode, result.Status);
            if (result.Error is { } error) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(error);
            return mouse.HasValue ? (report.Row + 1, report.Column + 1) : null;
        }
        finally { state.Release(); }
    }

    internal async Task ReleaseAiInputAsync(AiInputLease lease)
    {
        bool ordered = false;
        try
        {
            var held = lease.Presses.Held();
            if (held.Length == 0) return;
            using var deadline = PasteWriteDeadline(CancellationToken.None);
            await manualInputOrder.WaitAsync(deadline.Token).ConfigureAwait(false);
            ordered = true;
            using var control = IsSerial ? await transport.EnterSerialControlAsync(deadline.Token).ConfigureAwait(false) : default;
            Exception? unissued = null;
            foreach (TerminalMouseInput press in held)
            {
                ValueTask<TransportSendResult> submission;
                await state.WaitAsync(deadline.Token).ConfigureAwait(false);
                try
                {
                    if (!SendDirectionAvailable) return;
                    var report = terminal.PlanMouse(press with { Release = true, Motion = false }, press);
                    if (report.Payload.Length == 0) continue;
                    submission = SubmitMouseReportAsync(report, deadline.Token);
                }
                finally { state.Release(); }
                var result = await submission.ConfigureAwait(false);
                lease.ConfirmedReleaseBytes += result.DefiniteBytes;
                if (result.Error is not { } error) continue;
                if (!result.DefinitelyUnsent) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(error);
                // A rejected release did not corrupt the stream. Still try
                // other held buttons before returning control to the user.
                unissued ??= error;
            }
            if (unissued is not null) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(unissued);
        }
        catch (TransportAdmissionRejectedException)
        {
            // The peer retired this tracking generation while release was queued.
        }
        finally
        {
            if (ordered) manualInputOrder.Release();
            Interlocked.CompareExchange(ref aiInputOwner, null, lease);
            lease.Dispose();
        }
    }

    internal async Task<T> ObserveAiAsync<T>(Func<TerminalOutput, AiTerminalState, T> observe, CancellationToken token)
    {
        await state.WaitAsync(token).ConfigureAwait(false);
        try
        {
            ObjectDisposedException.ThrowIf(terminalReleased, this);
            T result = default!;
            await ProcessBatchAsync(() => result = observe(terminal, terminal.ReadAiScreenState()), token).ConfigureAwait(false);
            return result;
        }
        finally { state.Release(); }
    }

    internal Task<(AiTerminalState State, Task Change)> ObserveAiChangeAsync(CancellationToken token) =>
        ObserveAiAsync((_, value) =>
        {
            lock (aiActivityGate)
                return (value, (Task)(aiActivity ??= new(TaskCreationOptions.RunContinuationsAsynchronously)).Task);
        }, token);

    internal Task<TerminalHistory.HistoryPage> ReadRetainedHistoryAsync(TerminalHistory.Span? range,
        TerminalHistory.Point? position, int rows, int bytes, int outputBudget, CancellationToken token) =>
        ObserveAiAsync((model, info) => TerminalHistory.Read(model, info, range, position, rows, bytes, outputBudget, token), token);

    internal async Task<TerminalHistory.SearchPage> SearchRetainedHistoryAsync(TerminalHistory.SearchCursor? cursor,
        string query, bool caseSensitive, int limit, int context, long started, int outputBudget, CancellationToken token)
    {
        using var window = await ObserveAiAsync((model, _) => model.CaptureHistorySearch(cursor, query, context, started, token), token)
            .ConfigureAwait(false);
        await Task.Run(() => window.Scan(query, caseSensitive, limit, started, outputBudget, token), token)
            .ConfigureAwait(false);
        return await ObserveAiAsync((model, info) => model.CompleteHistorySearch(info, window,
            query, caseSensitive, limit, context, started, token), token).ConfigureAwait(false);
    }

    internal bool TryPublishHistory(TerminalHistory.Span[] dependencies, Action publish,
        CancellationToken token, out string? error)
    {
        using var verification = new NativeTerminalCore.HistoryVerification(dependencies, token);
        error = null;
        // Refresh the index in a separate turn. Final verification checks
        // that the prepared generation still belongs to this terminal.
        if (!state.TryWait(token)) return false;
        try
        {
            error = terminalReleased ? "session_changed" : TerminalHistory.PrepareValidation(terminal, verification);
            if (error is not null) return true;
        }
        finally { state.Release(); }

        if (!state.TryWait(token)) return false;
        try
        {
            if (terminalReleased)
            {
                error = "session_changed";
                return true;
            }
            error = TerminalHistory.ValidatePrepared(terminal, verification);
            if (error is null) publish();
            return true;
        }
        finally { state.Release(); }
    }

    private void SignalAiActivity()
    {
        TaskCompletionSource? activity;
        lock (aiActivityGate)
        {
            activity = aiActivity;
            aiActivity = null;
        }
        activity?.TrySetResult();
    }

}
