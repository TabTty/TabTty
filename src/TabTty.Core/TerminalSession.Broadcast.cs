namespace TabTty.Core;

internal enum TerminalInputKind { Text, Enter, Backspace, Tab, Control, Key, Mouse }

internal readonly record struct TerminalInput(TerminalInputKind Kind, string Text = "", bool Alt = false,
    TerminalKey Key = default, TerminalModifiers Modifiers = default, TerminalMouseInput Mouse = default);

public sealed partial class TerminalSession
{
    internal bool AcceptsInput => SendDirectionAvailable && !IsMacroOwned && !HasAiInputOwner;

    private sealed class PasteAdmission(Task<bool> commit)
    {
        internal TaskCompletionSource<bool> Ready { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal Task<bool> Commit { get; } = commit;
        internal Func<bool>? CheckCommit { get; set; }
    }

    internal enum PasteRange { Body, FramingOnly, OpeningOnly, Prefix, NotSent, Uncertain }

    internal sealed class PasteDelivery
    {
        internal long DefinitePayloadBytes { get; private set; }
        internal TransportSubmission Submission { get; private set; } = TransportSubmission.NotIssued;
        internal bool Opened { get; private set; }
        internal bool Closed { get; private set; }
        private bool BodyComplete { get; set; }
        internal bool InputComplete => BodyComplete && (!Opened || Closed);
        private bool RemainderNotIssued { get; set; }
        internal PasteRange Range => this switch
        {
            { InputComplete: true } or { BodyComplete: true, CloseFailure: not null } => PasteRange.Body,
            { Closed: true, DefinitePayloadBytes: 0 } => PasteRange.FramingOnly,
            { OpeningOnly: true } => PasteRange.OpeningOnly,
            { RemainderNotIssued: true } => PasteRange.Prefix,
            { Submission: TransportSubmission.NotIssued or TransportSubmission.ZeroByteCompletion } => PasteRange.NotSent,
            _ => PasteRange.Uncertain
        };
        internal PasteCompletionException? CloseFailure { get; private set; }
        private bool OpeningOnly => Opened && !Closed && DefinitePayloadBytes == 0 &&
            (Submission == TransportSubmission.ZeroByteCompletion ||
                SessionTransport.RejectedBeforeWrite(CloseFailure?.InnerException) ||
                CloseFailure?.InnerException is SerialWriteException { CompletedBytes: 0 });

        internal void MarkWriteStarted()
        {
            RemainderNotIssued = false;
            Submission = TransportSubmission.Uncertain;
        }
        internal void MarkOpened() => Opened = true;
        internal void MarkClosed() => Closed = true;
        internal void AddPayload(int bytes) => DefinitePayloadBytes += bytes;
        internal void FinishBody(bool complete)
        {
            BodyComplete = complete;
            RemainderNotIssued = !complete && DefinitePayloadBytes > 0;
        }
        internal void RecordCloseFailure(PasteCompletionException error) => CloseFailure = error;
        internal void RecordWriteFailure(PasteWriteException failure)
        {
            RemainderNotIssued = DefinitePayloadBytes > 0 &&
                !failure.IncompleteFrame && failure.Submission != TransportSubmission.Uncertain &&
                failure.LastWrite is TransportSubmission.NotIssued or TransportSubmission.ZeroByteCompletion or TransportSubmission.Partial;
            if (DefinitePayloadBytes == 0 && (!Opened || failure.Submission == TransportSubmission.ZeroByteCompletion))
                Submission = failure.Submission;
        }
    }

    internal sealed class PreparedInput(ResourceReservation unit, IDisposable memory,
        Func<CancellationToken, CancellationToken?, Task<bool>> send, Task<bool>? pasteReady = null,
        Func<bool>? canCommit = null, PasteDelivery? paste = null) : IDisposable
    {
        private readonly object gate = new();
        private bool sending, disposeRequested;
        internal TerminalMouseInput? MouseReport { get; private set; }
        internal TerminalMouseMode ReportMode { get; set; }
        internal void SetMouseReport(TerminalMouseInput report) => MouseReport = report;
        private TransportSubmission ordinarySubmission = TransportSubmission.NotIssued;
        private int ordinaryBytes;
        internal bool KnownUnsentRemainder { get; private set; }
        internal PasteDelivery? Paste => paste;
        internal long DefinitePayloadBytes => paste?.DefinitePayloadBytes ?? ordinaryBytes;
        internal TransportSubmission? Submission => paste?.Submission ?? ordinarySubmission;
        internal void MarkWriteStarted() => ordinarySubmission = TransportSubmission.Uncertain;
        internal void RecordOrdinarySubmission(TransportSendResult result)
        {
            ordinarySubmission = result.Status;
            ordinaryBytes = result.DefiniteBytes;
            // The transport distinguishes a known prefix from a pending write
            // whose completion was lost, independently of the failure reason.
            KnownUnsentRemainder = ordinaryBytes > 0 && !result.IncompleteFrame &&
                result.Status == TransportSubmission.Partial;
        }
        internal bool PasteFrameSubmitted => paste?.Opened == true;
        public bool Started { get; private set; }
        internal Task<bool>? PasteReady => pasteReady;
        internal bool CanCommitPaste => canCommit?.Invoke() == true;

        public Task<bool> SendAsync(CancellationToken token) => SendAsync(token, null);

        internal Task<bool> SendAsync(CancellationToken token, CancellationToken? completion)
        {
            token.ThrowIfCancellationRequested();
            lock (gate)
            {
                ObjectDisposedException.ThrowIf(disposeRequested, this);
                if (Started) throw new InvalidOperationException("This terminal input has already been submitted.");
                Started = sending = true;
            }
            return SendOwnedAsync(token, completion);
        }

        private async Task<bool> SendOwnedAsync(CancellationToken token, CancellationToken? completion)
        {
            try { return await send(token, completion).ConfigureAwait(false); }
            finally
            {
                lock (gate)
                {
                    sending = false;
                    if (disposeRequested) Release();
                }
            }
        }

        public void Dispose()
        {
            lock (gate)
            {
                if (disposeRequested) return;
                disposeRequested = true;
                if (!sending) Release();
            }
        }

        private void Release()
        {
            memory.Dispose();
            unit.Dispose();
        }
    }

    internal async Task<PreparedInput?> PrepareInputAsync(TerminalInput input, int? gestureGeneration,
        CancellationToken token, TerminalMouseInput? previous = null)
    {
        var unit = inputUnits.Reserve(1);
        ResourceReservation? memory = null;
        try
        {
            memory = inputBytes.Reserve(0);
            await state.WaitAsync(token).ConfigureAwait(false);
            try
            {
                EnsureConnected();
                EnsureManualInput();
                if (pasteActive) throw new InvalidOperationException("A paste is in progress.");
                int? mouseGeneration = null;
                (byte[] payload, byte[] echo) prepared;
                if (input.Kind == TerminalInputKind.Mouse)
                {
                    mouseGeneration = gestureGeneration ?? terminal.MouseMode.Generation;
                    byte[] report = terminal.PlanMouse(input.Mouse with { Generation = mouseGeneration.Value }, previous).Payload;
                    if (report.Length == 0)
                    {
                        memory.Dispose();
                        unit.Dispose();
                        return null;
                    }
                    prepared = (report, []);
                }
                else
                {
                    if (input.Kind == TerminalInputKind.Text)
                    {
                        if (input.Text.Length > 1024 * 1024 || input.Text.Any(char.IsControl))
                            throw new ArgumentException("Terminal text contains a control character or exceeds its size limit.");
                        memory.Resize(StrictUtf8.GetByteCount(input.Text));
                    }
                    prepared = EncodeOperation(input);
                }
                long bound = input.Kind switch
                {
                    TerminalInputKind.Text => prepared.payload.LongLength,
                    TerminalInputKind.Key or TerminalInputKind.Mouse => 64,
                    _ => prepared.payload.LongLength,
                };
                memory.Resize(prepared.echo.LongLength + bound * (!IsTelnet ? 1 : 3));
                PreparedInput? request = null;
                request = new PreparedInput(unit, memory, async (cancellation, completion) =>
                {
                    var result = await SubmitOrderedManualInputAsync(() =>
                    {
                        var (payload, echo) = prepared;
                        if (mouseGeneration is { } generation)
                        {
                            var report = terminal.PlanMouse(input.Mouse with { Generation = generation }, previous);
                            payload = report.Payload;
                            if (payload.Length == 0)
                                return ValueTask.FromResult<(byte[], byte[])?>(null);
                            request!.SetMouseReport(report.Effective);
                            request.ReportMode = terminal.MouseMode;
                        }
                        else if (input.Kind == TerminalInputKind.Key)
                        {
                            (payload, echo) = EncodeOperation(input);
                        }
                        memory.Resize(echo.LongLength + payload.LongLength * (!IsTelnet ? 1 : 3));
                        return ValueTask.FromResult<(byte[], byte[])?>(new(payload, echo));
                    }, cancellation, text: input.Kind == TerminalInputKind.Text ? input.Text : null, altPrefix: input.Alt,
                        admit: () =>
                        {
                            if (!AcceptsInput)
                                throw new TransportAdmissionRejectedException("The terminal is no longer eligible for broadcast input.");
                            request!.MarkWriteStarted();
                        }, recordSubmission: request!.RecordOrdinarySubmission, completion: completion,
                        matchingMouseRelease: mouseGeneration.HasValue && input.Mouse.Release && previous.HasValue,
                        mouseRequest: mouseGeneration.HasValue ? request : null).ConfigureAwait(false);
                    return result;
                });
                return request;
            }
            finally { state.Release(); }
        }
        catch
        {
            memory?.Dispose();
            unit.Dispose();
            throw;
        }
    }

    private (byte[] Payload, byte[] Echo) EncodeOperation(TerminalInput input, int? encodedLength = null)
    {
        if (input.Kind == TerminalInputKind.Text)
        {
            byte[] payload = encodedLength is { } length ? transmitter.Encode(input.Text, profile.TransmitSevenBitKana, length) : EncodeText(input.Text);
            return NativeTerminalCore.InputText(input.Text, payload, input.Alt, transmitter.IsUtf8);
        }
        return NativeTerminalCore.InputKey(input, profile.Enter, profile.Backspace,
            terminal.ApplicationCursorKeys, terminal.ApplicationKeypad);
    }

    internal async Task<PreparedInput> PreparePasteAsync(TerminalPaste paste, int characterDelay, int lineDelay,
        CancellationToken token, CancellationToken lifetime, IProgress<int>? progress, Task<bool> commit)
    {
        var unit = inputUnits.Reserve(1);
        IDisposable? memory = null;
        try
        {
            memory = ReservePasteWork(paste);
            await state.WaitAsync(token).ConfigureAwait(false);
            try
            {
                EnsureConnected();
                EnsureManualInput();
                if (pasteActive) throw new InvalidOperationException("A paste is in progress.");
            }
            finally { state.Release(); }
            await Task.Run(() => PreflightPasteText(paste, characterDelay, lineDelay, token), token).ConfigureAwait(false);
            var admission = new PasteAdmission(commit);
            var delivery = new PasteDelivery();
            return new PreparedInput(unit, memory, async (stop, _) =>
            {
                try
                {
                    return await SendReservedPasteAsync(paste, characterDelay, lineDelay, stop, lifetime, progress,
                        preflightComplete: true, admission: admission, delivery: delivery).ConfigureAwait(false);
                }
                catch (PasteWriteException failure)
                {
                    delivery.RecordWriteFailure(failure);
                    throw;
                }
                finally { admission.Ready.TrySetResult(false); }
            }, pasteReady: admission.Ready.Task, canCommit: () => admission.CheckCommit?.Invoke() == true, paste: delivery);
        }
        catch
        {
            memory?.Dispose();
            unit.Dispose();
            throw;
        }
    }
}
