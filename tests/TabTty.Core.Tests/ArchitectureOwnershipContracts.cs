using System.Text;
using System.Net.Sockets;
using TabTty.Core;

internal static partial class ArchitectureOwnershipContracts
{
    internal static async Task RunAsync()
    {
        SharedChannelCreditRequiresCommitment();
        await PacketWriterOrdersBothChannelsAndReservesControlAsync();
        await CancelledPacketLeavesTheCipherAndCreditUntouchedAsync();
        PublicationRetainedCapacityCanBeReconciled(count: 64, maxBytes: 1024);
        PublicationRetainedCapacityCanBeReconciled(count: 15, maxBytes: 16 * 1024 * 1024);
        VerifiedPublicationReconcilesTheOriginalOperation();
        ArchiveReinspectionDoesNotMoveTheReplacement();
        await PartialMasterChangeReconcilesWithoutRepublishingAsync();
        await PublicationObservationLeavesAnIssuedMutationOwnedAsync();
        await PublicationCapacityStaysOwnedUntilActualReleaseAsync();
        await PublicationRejectsPhysicalAliasesAndChangedCandidatesAsync();
        PublicationRecoveryRetainsEarlierEvidence();
        PublicationRecoveryHandsOffSurvivingStage();
        await VaultResultAndMetadataAdmissionPrecedeMutationAsync();
        await VaultMasterInputAndRootFailuresPreserveTheGenerationAsync();
        await UnissuedVaultCleanupRetiresWithoutAdoptingAsync();
        await VaultRestoreRetainsIssuedReplacementAsync(unlocked: false);
        await VaultRestoreRetainsIssuedReplacementAsync(unlocked: true);
        await VaultRestoreRefusesChangedSourcesAndRescuesOnlyAuthenticatedBytesAsync();
        await VaultInitializationPreservesObservedFileIdentitiesAsync();
        DisplayRetainsWidthAndAdvancesPastOmittedScalars();
        ExactEmojiWidthsSurviveEveryByteSplit();
        await OmittedGraphemeScalarsStayInEligibleLogsAsync();
        await RunTerminalInputAsync();
        await DisconnectBetweenPasteChunksAsync();
        await PasteAdmissionRejectsChangedTerminalModeAsync();
        await PreparedPasteRetainsSourceAndCapacityUntilSendReturnsAsync();
        await ReservedPasteEchoSurvivesPressureThenEnforcesLaterAdmissionAsync();
        await BoundedPasteAndReceiveHaveIndependentLifetimesAsync();
        await PartialPasteStopsAtACompleteUnitAsync("utf-8", "😀\r\nx", 2, "😀"u8.ToArray(), "😀");
        await PartialPasteStopsAtACompleteUnitAsync("utf-8", "\r\nx", 1, "\r\n"u8.ToArray(), "");
        await PartialPasteStopsAtACompleteUnitAsync("utf-8", "\rx", 1, [13, 0], "");
        await PartialPasteStopsAtACompleteUnitAsync("iso-8859-1", "ÿx", 1, [255, 255], "ÿ");
        await PartialPasteStopsAtACompleteUnitAsync("jis", "日本語", 4, [27, 36, 66, 0x46, 0x7c, 27, 40, 66], "日");
        await PartialPasteStopsAtACompleteUnitAsync("utf-8", "👩‍💻x", 2, "👩"u8.ToArray(), "👩", ai: true);
        await RecordingOwnershipSurvivesObserverAndWriteFailureAsync();
        await RecordingWriteDeadlineAsync(waitForSlot: true, subsequent: false);
        await RecordingWriteDeadlineAsync(waitForSlot: false, subsequent: false);
        await RecordingWriteDeadlineAsync(waitForSlot: false, subsequent: false, holdSubmission: true);
        await RecordingWriteDeadlineAsync(waitForSlot: false, subsequent: true);
        await RecordingWriteIssueBoundaryAsync(beforeIssue: true);
        await RecordingWriteIssueBoundaryAsync(beforeIssue: false);
        await PausedRecordingSubmissionAsync(beforeIssue: true);
        await PausedRecordingSubmissionAsync(beforeIssue: false);
        if (OperatingSystem.IsWindows())
        {
            await WindowsRecordingBoundaryAsync(beforeIssue: true);
            await WindowsRecordingBoundaryAsync(beforeIssue: false);
            await WindowsPendingRecordingIoAsync();
            await WindowsNativeIssueDeadlineAsync(usePipe: false);
            await WindowsNativeIssueDeadlineAsync(usePipe: false, append: true);
            await WindowsNativeIssueDeadlineAsync(usePipe: false, append: true, competingLock: true);
            await WindowsNativeIssueDeadlineAsync(usePipe: true);
            await WindowsNativeIssueDeadlineAsync(usePipe: false, discard: true);
            await WindowsNativeIssueDeadlineAsync(usePipe: false, append: true, rejectLock: true);
            await WindowsNativeIssueDeadlineAsync(usePipe: false, discard: true, rejectLock: true);
            await WindowsBorrowedSubmissionWithdrawalAsync();
            await WindowsWriteDuringWithdrawalAsync();
            await UnissuedRecordingErrorAfterDeadlineAsync();
        }
        await InitialRecordingBudgetAsync(expireInQueue: false);
        await InitialRecordingBudgetAsync(expireInQueue: true);
        await LateRecordingPreparationAsync(cancel: false);
        await LateRecordingPreparationAsync(cancel: true);
        await RecordingCloseFailureKeepsTheGroupOwnedAsync(timeOut: false);
        await RecordingCloseFailureKeepsTheGroupOwnedAsync(timeOut: true);
        await CancelledRecordingPreparationRetainsItsWholeGroupAsync(failSecondOpen: true);
        await CancelledRecordingPreparationRetainsItsWholeGroupAsync(failSecondOpen: false);
        await ProtectedCloseRetainsPendingRecordingAsync();
        await DiscardBeforeOverwritePreservesSavedPartAsync();
        await RejectedRecordingRemainsOwnedUntilClosedAsync(duringOpen: true);
        await RejectedRecordingRemainsOwnedUntilClosedAsync(duringOpen: false);
        await RetryDuringRejectedRecordingReleaseAsync();
        await PartialOpenCloseTimeoutAsync();
        await PartialOpenCloseTimeoutAsync(protectClose: true);
        await RejectDuplicateRecordingAsync();
        await OrdersSessionEventsAsync();
        await FailedRetryKeepsMacroOnHoldAsync();
        await InterruptedSerialKeyBlocksContinuationAsync();
        await CompletedRecordingDoesNotWaitForTransportReleaseAsync();
        await RepeatedEofAndPauseShareOneRecordingDrainAsync();
        await RepeatedEofAndPauseShareOneRecordingDrainAsync(failRawFlush: true);
        await RawAdmissionPrecedesDisplayRetryAsync();
        await TelnetGeometryReportsSupersessionAndFailureAsync();
        await TelnetConsumerFailureSettlesOnlyItsOriginalDeliveryAsync();
        await OrdinarySendsReportTheirDefinitePrefixAsync();
        await BrokenTelnetUnitsBlockNextKeyAsync();
        await TelnetPayloadProgressSurvivesIacEscapingAsync();
        await AiOrdinaryInputStopsAtACompleteUnitAsync("utf-8", "ABC", 1, "A"u8.ToArray(), "A", 1, takeover: true);
        await AiOrdinaryInputStopsAtACompleteUnitAsync("utf-8", "ABC", 1, "A"u8.ToArray(), "A", 1);
        await AiOrdinaryInputStopsAtACompleteUnitAsync("utf-8", "😀Z", 2, "😀"u8.ToArray(), "😀", 4);
        await AiOrdinaryInputStopsAtACompleteUnitAsync("utf-8", "😀Z", 1, "\u001b😀"u8.ToArray(), "😀", 5, alt: true);
        await AiOrdinaryInputStopsAtACompleteUnitAsync("iso-8859-1", "ÿZ", 1, [255, 255], "ÿ", 1);
        await AiOrdinaryInputStopsAtACompleteUnitAsync("jis", "日本語", 4, [27, 36, 66, 0x46, 0x7c, 27, 40, 66], "日", 5);
        await AiOrdinaryInputReservesBeforeEncodingAsync();
        await KeyboardSendCompletesBeforeAnyScreenReadAsync();
        await OrdinaryTextEchoKeepsOnlyDefiniteCompleteUnitsAsync();
        await QueuedKeysUseTheirTargetModeAsync(broadcast: false);
        await QueuedKeysUseTheirTargetModeAsync(broadcast: true);
        await PendingTerminalInputLeavesReceiveAvailableAsync(ai: false);
        await PendingTerminalInputLeavesReceiveAvailableAsync(ai: true);
        await CancelledSerialOpenRetainsTheDeviceUntilItClosesAsync();
        await SerialReceiveFailurePreservesAcceptedOutputAsync();
        await ReceiveConverterFailureOnlyEndsItsOwnSessionAsync();
        await ReceiveConverterFailureDoesNotRelabelPausedPartAsync();
        await ReceiveConverterFailureDuringSshDrainMarksCaptureIncompleteAsync();
    }

    private static async Task TelnetConsumerFailureSettlesOnlyItsOriginalDeliveryAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        using var observer = new CancellationTokenSource();
        using var wire = new HeldWriteWire([65, 255, 251, 1, 66], holdClose: true);
        var consumed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var returnFromConsumer = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var failure = new IOException("Controlled Telnet callback failure after applying a payload.");
        var terminal = new TerminalOutput();
        int calls = 0, transitions = 0, eof = 0;
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateTelnet("Held Telnet delivery", "127.0.0.1");
        var transport = new SessionTransport(wire, profile, (80, 24), async (source, bytes, _) =>
        {
            calls++;
            terminal.Receive(source, bytes);
            consumed.SetResult();
            await returnFromConsumer.Task;
            throw failure;
        }, (_, _) => { transitions++; return Task.CompletedTask; }, (_, _) => { eof++; return Task.CompletedTask; });
        var delivery = transport.ReceiveAsync(deadline.Token);
        try
        {
            await consumed.Task.WaitAsync(deadline.Token);
            var closing = transport.DisconnectAsync();
            await wire.CloseStarted.Task.WaitAsync(deadline.Token);
            var waiting = closing.WaitAsync(observer.Token);
            observer.Cancel();
            try
            {
                await waiting;
                throw new InvalidOperationException("The closed transport observer did not stop.");
            }
            catch (OperationCanceledException) when (observer.IsCancellationRequested) { }
            if (closing.IsCompleted || transport.DeliverySettled.IsCompleted || transport.ActualRelease.IsCompleted)
                throw new InvalidOperationException("Observer cancellation retired held transport work.");
            returnFromConsumer.SetResult();
            try
            {
                await delivery;
                throw new InvalidOperationException("The failed Telnet consumer looked successful.");
            }
            catch (IOException error) when (ReferenceEquals(error, failure)) { }
            await transport.DeliverySettled.WaitAsync(deadline.Token);
            if (transport.ActualRelease.IsCompleted || !ReferenceEquals(transport.Status.DeliveryFailure, failure) ||
                calls != 1 || transitions != 0 || eof != 0 || !terminal.GetRows().Contains("A"))
                throw new InvalidOperationException("The failure replayed payload, delivered later facts or retired the device.");
        }
        finally
        {
            returnFromConsumer.TrySetResult();
            wire.ReleaseClose.TrySetResult();
            await transport.DisconnectAsync().WaitAsync(deadline.Token);
            terminal.ReleaseNativeState();
        }
    }

    private static async Task OrdinarySendsReportTheirDefinitePrefixAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        byte[] payload = "draft"u8.ToArray();
        await VerifyAsync(ConnectionProfile.CreateTelnet("TCP short write", "127.0.0.1"), TransportSubmission.Uncertain, 2);
        await VerifyAsync(ConnectionProfile.CreateSerial("COM short write", new("COM1")), TransportSubmission.Partial, 1);

        async Task VerifyAsync(ConnectionProfile profile, TransportSubmission status, int calls)
        {
            var wire = new ShortWriteWire();
            var transport = new SessionTransport(wire, profile, (80, 24), (_, _, _) => Task.CompletedTask,
                (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
            try
            {
                var result = await transport.SubmitPreparedAsync(payload, deadline.Token);
                if (result.Status != status || result.DefiniteBytes != 2 || result.Error is not IOException ||
                    wire.Calls != calls || !wire.First.AsSpan().SequenceEqual("dr"u8))
                    throw new InvalidOperationException("An ordinary short write lost its definite prefix or retried a failed suffix.");
            }
            finally { await transport.DisconnectAsync().WaitAsync(deadline.Token); }
        }
    }

    internal static async Task OrdinaryTextEchoKeepsOnlyDefiniteCompleteUnitsAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        await VerifyAsync("utf-8", "A😀Z", [27, 65, 0xf0, 0x9f], "A",
            (session, input) => session.DeliverInputAsync(new(TerminalInputKind.Text, input.Text, Alt: true), deadline.Token), alt: true);
        await VerifyAsync("utf-8", "A😀Z", [27], "",
            (session, input) => session.DeliverInputAsync(input, deadline.Token), alt: true);
        await VerifyAsync("iso-8859-1", "AÿZ", [65, 255], "A", async (session, input) =>
        {
            using var prepared = await session.PrepareInputAsync(input, null, deadline.Token);
            try { await prepared!.SendAsync(deadline.Token); }
            finally
            {
                if (prepared!.DefinitePayloadBytes != 1)
                    throw new InvalidOperationException("A broadcast report lost its confirmed payload prefix.");
            }
        });
        await VerifyAsync("jis", "日本語", [27, 36, 66, 0x46, 0x7c, 0x4b], "日",
            (session, input) => session.DeliverInputAsync(new(TerminalInputKind.Text, input.Text), deadline.Token));
        await VerifyAsync("utf-8", "A😀Z", [65, 0xf0, 0x9f], "A", async (session, input) =>
        {
            var lease = session.TryGrantAiInput() ?? throw new InvalidOperationException("AI ownership was not admitted.");
            try
            {
                long layout = await session.ObserveAiAsync((_, state) => state.LayoutEpoch, deadline.Token);
                var attempt = new AiInputAttempt(lease, layout, deadline.Token);
                try { await session.SendAiInputAsync(input, null, attempt, deadline.Token); }
                catch (IOException) when (attempt.Admitted && attempt.CompletedWrites == 1 && attempt.DefinitePayloadBytes == 3) { throw; }
                catch (IOException error) { throw new InvalidOperationException("AI input lost its definite submitted prefix.", error); }
            }
            finally { await session.ReleaseAiInputAsync(lease); }
        });

        async Task VerifyAsync(string encoding, string text, byte[] first, string expectedEcho,
            Func<TerminalSession, TerminalInput, Task> send, bool alt = false)
        {
            var wire = new ShortWriteWire(first.Length);
            using var folder = new TemporaryDirectory();
            var profile = ConnectionProfile.CreateTelnet("Held written prefix", "127.0.0.1", transmitEncoding: encoding,
                recordTerminal: true, recordRaw: true, recordText: true);
            var recording = SessionRecording.Open(Path.Combine(folder.Path, "partial.ttty"), profile);
            await using var session = new TerminalSession(wire, profile, recording, 100);
            try
            {
                await send(session, new(TerminalInputKind.Text, text, Alt: alt));
                throw new InvalidOperationException("A failed ordinary send looked successful.");
            }
            catch (IOException error) when (error.Message == "Controlled failure after the first short write.") { }
            try
            {
                await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), deadline.Token);
                throw new InvalidOperationException("The next key could complete an interrupted unit.");
            }
            catch (TransportClosedException) { }
            string echoed = string.Concat(await session.GetOutputAsync(deadline.Token));
            if (!wire.First.AsSpan().SequenceEqual(first) || wire.Calls != 2 || echoed != expectedEcho)
                throw new InvalidOperationException($"The {encoding} ordinary send echoed a partial unit or retried its suffix.");
            await session.DisposeAsync();
            string FileFor(string pattern) => Directory.GetFiles(folder.Path, pattern, SearchOption.AllDirectories).Single();
            if (await File.ReadAllTextAsync(FileFor("*.term.tttylog")) != expectedEcho ||
                new FileInfo(FileFor("*.raw.tttylog")).Length != 0 || await File.ReadAllTextAsync(FileFor("*.log")) != "")
                throw new InvalidOperationException($"Local echo leaked into the wrong recording or retained an incomplete {encoding} unit.");
            await session.ReleaseRetainedOutputAsync();
        }
    }

    internal static async Task InterruptedSerialKeyBlocksContinuationAsync()
    {
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        using var wire = new ShortWriteWire(2);
        var profile = ConnectionProfile.CreateSerial("Interrupted arrow", new("COM1"));
        await using var session = new TerminalSession(wire, profile, null, 100);
        try
        {
            await session.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.Up), limit.Token);
            throw new InvalidOperationException("A two-byte prefix completed an arrow key.");
        }
        catch (SerialWriteException error) when (error.CompletedBytes == 2) { }
        try
        {
            await session.DeliverInputAsync(new(TerminalInputKind.Text, "C"), limit.Token);
            throw new InvalidOperationException("A later key could complete the interrupted arrow.");
        }
        catch (TransportClosedException) { }
        if (wire.Calls != 1 || !wire.First.AsSpan().SequenceEqual("\u001b["u8))
            throw new InvalidOperationException("The peer received bytes after an interrupted arrow.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task BrokenTelnetUnitsBlockNextKeyAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var profile = ConnectionProfile.CreateTelnet("Incomplete unit", "localhost", transmitEncoding: "cp932");
        await Verify([13], s => s.DeliverInputAsync(new(TerminalInputKind.Enter), deadline.Token));
        await Verify([27, 91], s => s.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.Up), deadline.Token));
        await Verify([27, 91], async s =>
        {
            await s.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1000h\u001b[?1006h"u8.ToArray(), deadline.Token);
            var frame = (TerminalSnapshot)await s.GetOutputAsync(deadline.Token);
            await s.SendMouseAsync(new(0, 1, 1, false, false, TerminalModifiers.None, frame.Mouse.Generation), deadline.Token);
        });
        await Verify([255], s => s.SendAreYouThereAsync(deadline.Token));
        await Verify([255], s => s.SendBreakAsync(deadline.Token));
        await Verify([65, 0x82], s => s.DeliverInputAsync(new(TerminalInputKind.Text, "AあZ"), deadline.Token));

        // Every possible prefix of the unconfirmed half-width kana is a
        // complete CP932 character, even if the driver accepted both bytes.
        using var kana = new ShortWriteWire(1);
        await using var stillUsable = new TerminalSession(kana, profile, null, 100);
        try
        {
            await stillUsable.DeliverInputAsync(new(TerminalInputKind.Text, "Aｱｲ"), deadline.Token);
            throw new InvalidOperationException("Expected an uncertain suffix.");
        }
        catch (IOException) { }
        if (!stillUsable.AcceptsInput || kana.Calls != 2)
            throw new InvalidOperationException("A single-byte kana suffix disabled the next key.");

        async Task Verify(byte[] expected, Func<TerminalSession, Task> send)
        {
            using var wire = new ShortWriteWire(expected.Length);
            await using var session = new TerminalSession(wire, profile, null, 100);
            try { await send(session); throw new InvalidOperationException("Expected an interrupted write."); }
            catch (IOException) { }
            try
            {
                await session.DeliverInputAsync(new(TerminalInputKind.Text, "a"), deadline.Token);
                throw new InvalidOperationException("A key followed a broken Telnet unit.");
            }
            catch (TransportClosedException) { }
            if (wire.Calls != 2 || !wire.First.SequenceEqual(expected))
                throw new InvalidOperationException("The peer received an unexpected prefix or retry.");
        }
    }

    private static async Task TelnetPayloadProgressSurvivesIacEscapingAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        byte[] framed = [0x41, 0xff, 0xff, 0x5a];
        var profile = ConnectionProfile.CreateTelnet("Telnet IAC", "127.0.0.1", transmitEncoding: "iso-8859-1");
        foreach (int wireCount in new[] { 2, 3 })
        foreach (bool pasteInput in new[] { false, true })
        {
            var pending = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var resume = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            using var wire = new ShortWriteWire(wireCount, () =>
            {
                pending.SetResult();
                return resume.Task.WaitAsync(deadline.Token);
            });
            await using var session = new TerminalSession(wire, profile, null, 100);
            using var paste = TerminalPaste.Create("AÿZ");
            var send = pasteInput
                ? session.SendPasteAsync(paste, 0, 0, cancellationToken: deadline.Token)
                : session.DeliverInputAsync(new(TerminalInputKind.Text, "AÿZ"), deadline.Token);
            try
            {
                await pending.Task.WaitAsync(deadline.Token);
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "PEER"u8.ToArray(), deadline.Token);
            }
            finally { resume.TrySetResult(); }
            try
            {
                await send;
                throw new InvalidOperationException("A short write was accepted as a full send.");
            }
            catch (IOException) { }
            string echoed = string.Concat(await session.GetOutputAsync(deadline.Token));
            if (!wire.First.SequenceEqual(framed.Take(wireCount)) || wire.Calls != 2 || echoed != (wireCount == 2 ? "APEER" : "AÿPEER"))
                throw new InvalidOperationException("IAC framing advanced the echo by an incomplete payload byte.");
            if (wireCount == 2)
            {
                try
                {
                    await session.DeliverInputAsync(new(TerminalInputKind.Text, "C"), deadline.Token);
                    throw new InvalidOperationException("A subsequent key completed a broken Telnet escape.");
                }
                catch (TransportClosedException) { }
                if (wire.Calls != 2 || session.AcceptsInput)
                    throw new InvalidOperationException("A half-escaped IAC did not block later writes.");
            }
            else if (!pasteInput && !session.AcceptsInput)
                throw new InvalidOperationException("The confirmed IAC was complete and the pending suffix was ASCII.");
        }

        using var halfIac = new ShortWriteWire(1);
        var transport = new SessionTransport(halfIac, profile, (80, 24), (_, _, _) => Task.CompletedTask,
            (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        try
        {
            var outcome = await transport.SubmitPayloadAsync([0xff, 0x5a], deadline.Token);
            if (outcome is not { DefiniteBytes: 0, Status: TransportSubmission.Uncertain, Error: IOException } ||
                !halfIac.First.SequenceEqual(new byte[] { 0xff }))
                throw new InvalidOperationException("A half-escaped IAC erased evidence of an attempted write.");
        }
        finally { await transport.DisconnectAsync(); }

        foreach (var (text, wireCount, definite) in new[] { ("AÿZ", 2, 1), ("ÿZ", 1, 0) })
        {
            using var wire = new ShortWriteWire(wireCount);
            await using var session = new TerminalSession(wire, profile, null, 100);
            var lease = session.TryGrantAiInput() ?? throw new InvalidOperationException("AI ownership was not admitted.");
            try
            {
                var layout = await session.ObserveAiAsync((_, state) => state.LayoutEpoch, deadline.Token);
                var attempt = new AiInputAttempt(lease, layout, deadline.Token);
                try
                {
                    await session.SendAiInputAsync(new(TerminalInputKind.Text, text), null, attempt, deadline.Token);
                    throw new InvalidOperationException("An uncertain AI write looked successful.");
                }
                catch (IOException) when (attempt.Admitted && attempt.DefinitePayloadBytes == definite) { }
            }
            finally { await session.ReleaseAiInputAsync(lease); }
        }
    }

    private static async Task KeyboardSendCompletesBeforeAnyScreenReadAsync()
    {
        const long capacity = 8 * 1024 * 1024;
        var quota = new ResourceQuota(capacity, collectOnPressure: false, trackPeak: true);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateSerial("Echo", new("COM254"), localEcho: true);
        await using var session = new TerminalSession(wire, profile, null, 100, terminalState: quota);
        long exports = Interlocked.Read(ref NativeTerminalCoreDiagnostics.SnapshotExports);
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), deadline.Token);
        if (Interlocked.Read(ref NativeTerminalCoreDiagnostics.SnapshotExports) != exports)
            throw new InvalidOperationException("Keyboard submission exported the terminal screen.");
        using (quota.Reserve(capacity - quota.Used))
        {
            try
            {
                _ = await session.GetOutputAsync(deadline.Token);
                throw new InvalidOperationException("The explicitly requested read exceeded its quota.");
            }
            catch (ResourceLimitException) { }
        }
        if (quota.Peak != capacity || quota.Used >= quota.Peak)
            throw new InvalidOperationException("A short-lived terminal reservation was not reflected in the peak.");
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "peer"u8.ToArray(), deadline.Token);
        if (string.Concat(await session.GetOutputAsync(deadline.Token)) != "xpeer" || !wire.Written.ToArray().AsSpan().SequenceEqual("x"u8))
            throw new InvalidOperationException("The explicit read omitted intervening output or the send replayed its input.");
    }

    private sealed class ShortWriteWire(int firstWrite = 2, Func<Task>? onSuffix = null) : ISessionWire
    {
        internal int Calls { get; private set; }
        internal byte[] First { get; private set; } = [];
        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token) => ValueTask.FromResult(0);
        public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token) =>
            throw new InvalidOperationException("The ordinary output path did not observe short writes.");
        public async ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
        {
            if (++Calls != 1)
            {
                if (onSuffix is not null) await onSuffix();
                throw new IOException("Controlled failure after the first short write.");
            }
            First = buffer[..firstWrite].ToArray();
            return First.Length;
        }
        public void Dispose() { }
    }

    private sealed class ControlledReply(bool interrupt = true) : ISessionWire
    {
        internal List<byte> Received { get; } = [];
        internal TaskCompletionSource Closing { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Closed { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Reply { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Fail { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public ValueTask<int> ReadAsync(Memory<byte> data, CancellationToken token)
        {
            "\u001b[5n"u8.CopyTo(data.Span);
            return ValueTask.FromResult(4);
        }
        public async ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (interrupt && data.Span.SequenceEqual("\u001b[0n"u8))
            {
                Received.AddRange(data[..2].ToArray());
                Reply.SetResult();
                await Fail.Task.WaitAsync(token);
                throw new OperationCanceledException(token);
            }
            Received.AddRange(data.ToArray());
            if (data.Span.SequenceEqual("\u001b[201~"u8))
            {
                Closing.SetResult();
                await Closed.Task.WaitAsync(token);
            }
        }
        public void Dispose() { }
    }

    internal static async Task DisconnectReleasesInputWaitingForPasteAsync()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        using var wire = new HeldWriteWire([], holdClose: true);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Closing paste", "localhost"), null, 100);
        using var text = TerminalPaste.Create("X");
        var paste = session.SendPasteAsync(text, 0, 0, cancellationToken: token);
        try
        {
            await wire.WriteStarted.Task.WaitAsync(token);
            var release = session.SendMouseAsync(new(0, 1, 1, true, false, TerminalModifiers.None, 0), token);
            if (release.IsCompleted) throw new InvalidOperationException("Release bypassed a pending paste.");
            session.Disconnect();
            try
            {
                await release.WaitAsync(TimeSpan.FromSeconds(2), token);
                throw new InvalidOperationException("Closed session admitted mouse input.");
            }
            catch (TransportClosedException) { }
        }
        finally
        {
            wire.ReleaseWrite.TrySetResult();
            try { await paste; }
            catch (IOException) { }
            finally { wire.ReleaseClose.TrySetResult(); }
        }
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task MouseReleaseFollowsPasteAndRepliesAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var peer = new ControlledReply(interrupt: false);
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateTelnet("Release", "localhost"), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1002h\u001b[?1006h\u001b[?2004h"u8.ToArray(), token);
        var snapshot = (TerminalSnapshot)await session.GetOutputAsync(token);
        var press = new TerminalMouseInput(0, 1, 1, false, false, TerminalModifiers.None, snapshot.Mouse.Generation);
        await session.SendMouseAsync(press, token);
        using var text = TerminalPaste.Create("X");
        var paste = session.SendPasteAsync(text, 0, 0, cancellationToken: token);
        await peer.Closing.Task.WaitAsync(token);
        await session.ProcessOutputAsync(token);
        var release = session.SendMouseAsync(press with { Column = 3, Row = 4, Release = true }, token);
        peer.Closed.SetResult();
        await Task.WhenAll(paste, release);
        await session.SendMouseAsync(press with { Release = true }, token);
        if (!peer.Received.SequenceEqual("\u001b[<0;2;2M\u001b[200~X\u001b[201~\u001b[0n\u001b[<0;4;5m"u8.ToArray()))
            throw new InvalidOperationException("The matching release must follow the paste and deferred replies exactly once.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task PasteReplyDuringObservationAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var peer = new ControlledReply(interrupt: false);
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateTelnet("Observe", "localhost"), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        using var text = TerminalPaste.Create("X");
        var paste = session.SendPasteAsync(text, 0, 0, cancellationToken: token);
        await peer.Closing.Task.WaitAsync(token);
        await session.ProcessOutputAsync(token);
        var observing = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        using var resume = new ManualResetEventSlim();
        var observation = session.ObserveAiAsync((_, _) =>
        {
            observing.SetResult();
            resume.Wait(token);
            return true;
        }, token);
        try
        {
            await observing.Task.WaitAsync(token);
            peer.Closed.SetResult();
            await paste.WaitAsync(token);
        }
        finally { resume.Set(); await observation; }
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        if (!peer.Received.SequenceEqual("\u001b[200~X\u001b[201~\u001b[0nK"u8.ToArray()))
            throw new IOException("An observation delayed the reply past the next key.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task InterruptedReplyBlocksQueuedPasteAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var peer = new ControlledReply();
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateSerial("Queued paste", new("COM1")), null, 100);
        var queued = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        session.InputSendQueued += () => queued.TrySetResult();
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        await session.ProcessOutputAsync(token);
        await peer.Reply.Task.WaitAsync(token);
        using var text = TerminalPaste.Create("X");
        var paste = session.SendPasteAsync(text, 0, 0, cancellationToken: token);
        await queued.Task.WaitAsync(token);
        peer.Closed.SetResult();
        peer.Fail.SetResult();
        try { await paste; throw new InvalidOperationException("Paste followed a failed terminal reply."); }
        catch (IOException) { }
        if (!peer.Received.SequenceEqual("\u001b["u8.ToArray()))
            throw new IOException("A queued paste sent a marker after the preceding reply failed.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task AiPastePrecedesFailedReplyAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var peer = new ControlledReply();
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateTelnet("AI reply", "localhost"), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        var lease = session.TryGrantAiInput() ?? throw new IOException("AI grant refused.");
        try
        {
            long layout = await session.ObserveAiAsync((_, state) => state.LayoutEpoch, token);
            var attempt = new AiInputAttempt(lease, layout, token);
            using var text = TerminalPaste.Create("X");
            var paste = session.SendAiPasteAsync(text, 0, 0, true, attempt, token);
            await peer.Closing.Task.WaitAsync(token);
            await session.ProcessOutputAsync(token);
            peer.Closed.SetResult();
            await peer.Reply.Task.WaitAsync(token);
            peer.Fail.SetResult();
            if (!await paste || session.AcceptsInput ||
                !peer.Received.SequenceEqual("\u001b[200~X\u001b[201~\u001b["u8.ToArray()))
                throw new IOException("A failed reply changed the completed AI paste result.");
        }
        finally { await session.ReleaseAiInputAsync(lease); }
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task InterruptedReplyBlocksQueuedKeyAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var peer = new ControlledReply();
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateTelnet("Reply", "localhost"), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        using var text = TerminalPaste.Create("X");
        var paste = session.SendPasteAsync(text, 0, 0, cancellationToken: token);
        await peer.Closing.Task.WaitAsync(token);
        await session.ProcessOutputAsync(token);
        peer.Closed.SetResult();
        await peer.Reply.Task.WaitAsync(token);
        var key = session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        if (key.IsCompleted) throw new IOException("The key did not wait for the reply.");
        peer.Fail.SetResult();
        try { await paste; throw new InvalidOperationException("Missing reply failure."); }
        catch (PasteReplyException error) when (error.InnerException is OperationCanceledException) { }
        try { await key; throw new InvalidOperationException("The queued key followed a partial terminal reply."); }
        catch (IOException) { }
        if (session.AcceptsInput || !peer.Received.SequenceEqual("\u001b[200~X\u001b[201~\u001b["u8.ToArray()))
            throw new IOException("The interrupted reply was replayed or left the session writable.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    private sealed class InterruptedCloser : ISessionWire
    {
        public List<byte> Received { get; } = [];
        public ValueTask<int> ReadAsync(Memory<byte> data, CancellationToken token) => ValueTask.FromResult(0);
        public ValueTask WriteAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            Received.AddRange(data.ToArray());
            return ValueTask.CompletedTask;
        }
        public async ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> data, CancellationToken token)
        {
            if (data.Span.SequenceEqual("01~"u8)) throw new OperationCanceledException(token);
            if (data.Span.SequenceEqual("\u001b[201~"u8)) data = data[..3];
            await WriteAsync(data, token);
            return data.Length;
        }
        public void Dispose() { }
    }

    internal static async Task IncompletePasteCloserStopsInputAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var peer = new InterruptedCloser();
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateTelnet("Closing", "localhost"), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        using var text = TerminalPaste.Create("X");
        try { await session.SendPasteAsync(text, 0, 0, cancellationToken: token); throw new IOException("Missing closing error."); }
        catch (PasteCloseException) { }
        try { await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token); }
        catch (IOException) { }
        if (session.AcceptsInput || !peer.Received.SequenceEqual("\u001b[200~X\u001b[2"u8.ToArray()))
            throw new IOException("Input continued after the incomplete closing paste marker.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task BroadcastPasteCancelledBeforeOpeningAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        using var wire = new HeldWriteWire([]);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Queued paste", "localhost"), null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        var preceding = session.DeliverInputAsync(new(TerminalInputKind.Text, "A"), token);
        await wire.WriteStarted.Task.WaitAsync(token);
        using var lifetime = CancellationTokenSource.CreateLinkedTokenSource(token);
        using var paste = TerminalPaste.Create("B");
        using var target = await session.PreparePasteAsync(paste, 0, 0, token, lifetime.Token, null, Task.FromResult(true));
        var sending = target.SendAsync(token);
        try
        {
            await target.PasteReady!.WaitAsync(token);
            lifetime.Cancel();
            try { await sending; throw new IOException("Queued paste succeeded after cancellation."); }
            catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        }
        finally { wire.ReleaseWrite.TrySetResult(); }
        await preceding;
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "C"), token);
        if (target.Submission != TransportSubmission.NotIssued || target.DefinitePayloadBytes != 0 ||
            target.PasteFrameSubmitted || !wire.Written.ToArray().AsSpan().SequenceEqual("AC"u8))
            throw new IOException("A paste cancelled before the opening marker was not reported as unsent.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task DisconnectReleasesUnissuedInputAsync()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        using var wire = new HeldWriteWire("\u001b[6n"u8.ToArray(), holdClose: true);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Closing", "localhost"), null, 100);
        var first = session.DeliverInputAsync(new(TerminalInputKind.Text, "A"), token);
        try
        {
            await wire.WriteStarted.Task.WaitAsync(token);
            await session.ProcessOutputAsync(token);
            using var key = await session.PrepareInputAsync(new(TerminalInputKind.Text, "B"), null, token)
                ?? throw new IOException("Cannot prepare the broadcast target.");
            var pending = key.SendAsync(token);
            if (pending.IsCompleted) throw new IOException("Input did not wait for the writer.");
            session.Disconnect();
            try
            {
                await pending.WaitAsync(TimeSpan.FromSeconds(2), token);
                throw new InvalidOperationException("Queued input succeeded after disconnect.");
            }
            catch (TransportClosedException) { }
            if (key.Submission != TransportSubmission.NotIssued || key.DefinitePayloadBytes != 0)
                throw new IOException("Closing reported a queued key as issued.");
        }
        finally
        {
            wire.ReleaseWrite.TrySetResult();
            try { await first; }
            finally { wire.ReleaseClose.TrySetResult(); }
        }
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
        if (!wire.Written.ToArray().AsSpan().SequenceEqual("A"u8))
            throw new IOException("A queued reply or key reached the peer after disconnect.");
    }

    internal static async Task CancelledBroadcastReportsTransportAdmissionAsync(bool queued)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = timeout.Token;
        using var wire = new HeldWriteWire([]);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Cancelled key", "localhost"), null, 100);
        var first = queued ? session.DeliverInputAsync(new(TerminalInputKind.Text, "A"), token) : Task.CompletedTask;
        if (queued) await wire.WriteStarted.Task.WaitAsync(token);
        using var key = await session.PrepareInputAsync(new(TerminalInputKind.Text, "B"), null, token)
            ?? throw new IOException("Cannot prepare the broadcast target.");
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
        var send = key.SendAsync(stop.Token);
        try
        {
            if (!queued) await wire.WriteStarted.Task.WaitAsync(token);
            stop.Cancel();
            try { await send; throw new IOException("The cancelled target reported success."); }
            catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        }
        finally { wire.ReleaseWrite.TrySetResult(); }
        await first;
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "C"), token);
        if (key.Submission != (queued ? TransportSubmission.NotIssued : TransportSubmission.Uncertain) ||
            key.DefinitePayloadBytes != 0 || !wire.Written.ToArray().AsSpan().SequenceEqual(queued ? "AC"u8 : "C"u8))
            throw new IOException($"Cancelled broadcast reported {key.Submission} with {key.DefinitePayloadBytes} confirmed bytes.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    private static async Task QueuedKeysUseTheirTargetModeAsync(bool broadcast)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(6));
        var token = deadline.Token;
        using var wire = new HeldWriteWire("\u001b[?1h"u8.ToArray());
        var profile = ConnectionProfile.CreateTelnet("Queued key", "127.0.0.1");
        await using var session = new TerminalSession(wire, profile, null, 100);
        var first = session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), token);
        await wire.WriteStarted.Task.WaitAsync(token);
        try
        {
            using var key = broadcast ? await session.PrepareInputAsync(
                new TerminalInput(TerminalInputKind.Key, Key: TerminalKey.Up), null, token) : null;
            Task second = broadcast ? key!.SendAsync(token) : session.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.Up), token);
            if (!await session.ProcessOutputAsync(token) || second.IsCompleted)
                throw new InvalidOperationException("A queued key ran before receive changed the target mode.");
            wire.ReleaseWrite.SetResult();
            await Task.WhenAll(first, second).WaitAsync(token);
            if (!wire.Written.ToArray().AsSpan().SequenceEqual("x\u001bOA"u8))
                throw new InvalidOperationException("A queued Up key used the target's old cursor-key mode.");
        }
        finally { wire.ReleaseWrite.TrySetResult(); }
    }

    private static async Task PendingTerminalInputLeavesReceiveAvailableAsync(bool ai)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        using var wire = new HeldWriteWire("marker"u8.ToArray());
        var profile = ConnectionProfile.CreateTelnet("Input held during receive", "127.0.0.1");
        await using var session = new TerminalSession(wire, profile, null, 100);
        var input = new TerminalInput(TerminalInputKind.Text, "input");
        if (ai)
        {
            var lease = session.TryGrantAiInput() ?? throw new InvalidOperationException("AI input was not admitted.");
            try
            {
                long layout = await session.ObserveAiAsync((_, observed) => observed.LayoutEpoch, token);
                var attempt = new AiInputAttempt(lease, layout, token);
                await VerifyAsync(session.SendAiInputAsync(input, null, attempt, token));
            }
            finally { await session.ReleaseAiInputAsync(lease); }
        }
        else
        {
            using var prepared = await session.PrepareInputAsync(input, null, token);
            await VerifyAsync(prepared!.SendAsync(token));
        }

        async Task VerifyAsync(Task sending)
        {
            try
            {
                await wire.WriteStarted.Task.WaitAsync(token);
                var output = await session.ReadOutputAsync(token);
                if (output is null || !output.Contains("marker") || sending.IsCompleted)
                    throw new InvalidOperationException("Receive handling waited for pending terminal input.");
            }
            finally
            {
                wire.ReleaseWrite.TrySetResult();
                await sending.WaitAsync(token);
            }
        }
    }

    private static async Task PacketWriterOrdersBothChannelsAndReservesControlAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        using var leave = new CancellationTokenSource();
        var order = new SshPacketWriterOrder();
        await order.WaitAsync(deadline.Token);
        var queue = new List<Task>();
        Task? abandoned = null;
        for (int i = 0; i < 32; i++)
        {
            if (i == 1) queue.Add(order.WaitAsync(deadline.Token).AsTask());
            Task next = order.WaitAsync(i == 15 ? leave.Token : deadline.Token, payload: true).AsTask();
            if (i == 15) abandoned = next;
            else queue.Add(next);
        }
        try
        {
            await order.WaitAsync(deadline.Token, payload: true);
            throw new InvalidOperationException("Payload took the SSH writer's reserved control admission.");
        }
        catch (ResourceLimitException) { }
        leave.Cancel();
        try { await abandoned!; throw new InvalidOperationException("A stopped packet remained admitted."); }
        catch (OperationCanceledException) { }
        queue.Add(order.WaitAsync(deadline.Token, payload: true).AsTask());
        queue.Add(order.WaitAsync(deadline.Token).AsTask());
        for (int i = 0; i < queue.Count; i++)
        {
            if (queue[i].IsCompleted) throw new InvalidOperationException("An SSH writer bypassed an earlier admission.");
            order.Release();
            await queue[i].WaitAsync(deadline.Token);
        }
        order.Release();
        await order.WaitAsync(deadline.Token);
        var bulk = order.WaitForTransferAsync(deadline.Token).AsTask();
        var interactive = Enumerable.Range(0, 9).Select(i =>
            order.WaitAsync(deadline.Token, payload: i % 2 == 0).AsTask()).ToArray();
        foreach (var turn in interactive.Take(8).Append(bulk).Append(interactive.Last()))
        {
            order.Release();
            await turn.WaitAsync(deadline.Token);
        }
        order.Release();
    }

    internal static async Task RunTerminalInputAsync()
    {
        await LegacyInputChecksEchoBudgetBeforeEncodingAsync();
        await BroadcastPasteReservesEveryStartBeforeSubmissionAsync();
        await PasteDeliveryPreservesPreviewBoundariesAsync();
        await FinalUnencodablePageRefusesEveryBroadcastTargetAsync();
    }

    private static async Task LegacyInputChecksEchoBudgetBeforeEncodingAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var wire = new HeldWriteWire([]);
        var profile = ConnectionProfile.CreateTelnet("CP932", "localhost", transmitEncoding: "cp932");
        await using var session = new TerminalSession(wire, profile, null, 100);
        Task Send(int count) => session.DeliverInputAsync(
            new(TerminalInputKind.Text, new string('あ', count)), deadline.Token);

        // Each character costs three UTF-8 echo bytes and two CP932 payload bytes.
        try
        {
            await Send(2 * 1024 * 1024 / 3 + 1);
            throw new InvalidOperationException("Input exceeded the session echo budget.");
        }
        catch (ResourceLimitException) { }
        try
        {
            await Send(1024 * 1024 / 2 + 1);
            throw new InvalidOperationException("Input exceeded the encoder payload limit.");
        }
        catch (ArgumentException e) when (e is not EncoderFallbackException) { }
        if (wire.WriteStarted.Task.IsCompleted)
            throw new InvalidOperationException("Rejected input reached the transport.");
    }

    private static async Task FinalUnencodablePageRefusesEveryBroadcastTargetAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        using var firstWire = new HeldWriteWire("\u001b[?2004h"u8.ToArray());
        using var secondWire = new HeldWriteWire("\u001b[?2004h"u8.ToArray());
        var utf = ConnectionProfile.CreateTelnet("UTF-8", "127.0.0.1");
        var latin = ConnectionProfile.CreateTelnet("Latin", "127.0.0.1", transmitEncoding: "iso-8859-1");
        await using var first = new TerminalSession(firstWire, utf, null, 100);
        await using var second = new TerminalSession(secondWire, latin, null, 100);
        await first.ReadOutputAsync(token);
        await second.ReadOutputAsync(token);
        var commit = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var shared = TerminalPaste.Create(new string('x', 64 * 1024) + "日");
        using var prepared = await first.PreparePasteAsync(shared, 0, 0, token, token, null, commit.Task);
        Task<bool> sending = prepared.SendAsync(token);
        try
        {
            if (!await prepared.PasteReady!.WaitAsync(token))
                throw new InvalidOperationException("The UTF-8 target refused valid text.");
            try
            {
                using var invalid = await second.PreparePasteAsync(shared, 0, 0, token, token, null, commit.Task);
                throw new InvalidOperationException("Preflight stopped before the invalid final page.");
            }
            catch (ArgumentException) { }
        }
        finally { commit.TrySetResult(false); }
        if (await sending.WaitAsync(token) || firstWire.WriteStarted.Task.IsCompleted || secondWire.WriteStarted.Task.IsCompleted)
            throw new InvalidOperationException("A target emitted payload or bracket framing before collective preflight.");
    }

    private static async Task OmittedGraphemeScalarsStayInEligibleLogsAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(25));
        string heart = "\u2764\uFE0F" + new string('\u0301', 254);
        string narrowHeart = "\u2764\uFE0F" + new string('\u0301', 253) + "\uFE0E";
        string indic = "\u0915" + new string('\u093C', 255);
        string woman = "\U0001F469" + new string('\u0301', 254) + "\u200D";
        foreach (bool alternate in new[] { false, true })
        foreach (int fragment in new[] { 1, 2, 3, 4, 7, 8192 })
        {
            await VerifyAsync(heart, "\uFE0E", 2, alternate, fragment);
            await VerifyAsync(narrowHeart, "", 1, alternate, fragment);
            // The omitted virama must still link the next consonant into the retained grapheme.
            await VerifyAsync(indic, "\u094D\u0915", 1, alternate, fragment);
            await VerifyAsync(woman, "\U0001F4BB", 2, alternate, fragment, "\U0001F600");
        }

        async Task VerifyAsync(string retained, string omitted, int width, bool alternate, int fragment, string nextEmoji = "")
        {
            string tail = nextEmoji + "X\r\n";
            string original = retained + omitted + tail;
            var files = Enum.GetValues<RecordingFormat>().ToDictionary(format => format, _ => new HeldRecordingFile(holdFlush: true));
            foreach (var file in files.Values) file.CompleteFlush.SetResult();
            var recording = new SessionRecording([.. files.Keys], TimeProvider.System, format => files[format]);
            var profile = ConnectionProfile.CreateSsh("Grapheme projections", "127.0.0.1", "fixture",
                recordRaw: true, recordText: true, recordTerminal: true);
            using var wire = new HeldWriteWire([]);
            await using var session = new TerminalSession(wire, profile, recording, 100);
            byte[] stream = Encoding.UTF8.GetBytes((alternate ? "\u001b[?1049h" : "") + original);
            for (int offset = 0; offset < stream.Length; offset += fragment)
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data,
                    stream.AsSpan(offset, Math.Min(fragment, stream.Length - offset)).ToArray(), deadline.Token);
            var view = (TerminalSnapshot)await session.GetOutputAsync(deadline.Token);
            var cells = view.GetCells(0).Span;
            int expectedCells = nextEmoji.Length == 0 ? 2 : 3;
            if (view.IsAlternateScreen != alternate || cells.Length != expectedCells || cells[0].Width != width ||
                cells[0].Text != retained || cells[1].Column != width || cells[^1].Text != "X" ||
                (nextEmoji.Length != 0 && (cells[1].Text != nextEmoji || cells[1].Width != 2 || cells[2].Column != width + 2)))
                throw new InvalidOperationException($"Stored spans changed with alternate={alternate}, fragment={fragment}.");
            await session.PauseRecordingAsync(deadline.Token);
            byte[] text = Encoding.Unicode.GetBytes((alternate ? "!![[SM:?1049]]!!" : "") + original);
            byte[] terminal = Encoding.Unicode.GetBytes(retained + nextEmoji + "X" + (alternate ? "" : "\r\n"));
            if (!files[RecordingFormat.Raw].Bytes.ToArray().AsSpan().SequenceEqual(stream) ||
                !files[RecordingFormat.Text].Bytes.ToArray().AsSpan().SequenceEqual(text) ||
                !files[RecordingFormat.Terminal].Bytes.ToArray().AsSpan().SequenceEqual(terminal))
                throw new InvalidOperationException($"Recording bytes changed with alternate={alternate}, fragment={fragment}.");
        }
    }

    private static async Task PartialMasterChangeReconcilesWithoutRepublishingAsync()
    {
        using var directory = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var token = deadline.Token;
        string path = Path.Combine(directory.Path, "master-change.tttykey");
        const string oldPassword = "original-master-fixture";
        const string newPassword = "replacement-master-fixture";
        using var vault = await CredentialVault.CreateAsync(path, oldPassword.AsMemory(), token);
        string entry = await vault.AddPasswordAsync("fixture", "verified secret payload"u8.ToArray(), token);
        byte[] original = await File.ReadAllBytesAsync(path, token);
        long revision = vault.Revision;
        var before = await vault.ReadMetadataAsync(token);
        int issues = 0;
        Guid operation;
        try
        {
            await vault.ChangeMasterPasswordAsync(newPassword.AsMemory(), (stage, target, preservation) =>
            {
                issues++;
                File.Replace(stage, target, preservation!);
                File.Delete(preservation!);
                throw new IOException("Fixture cannot verify preservation after replacement.");
            }, token);
            throw new InvalidOperationException("The new root was accepted with missing preservation.");
        }
        catch (FilePublicationException error) when (error.Result.Status == FilePublicationStatus.UnverifiedPreservation)
        {
            operation = error.Result.OperationId;
        }
        byte[] candidate = await File.ReadAllBytesAsync(path, token);
        if (!vault.HasUnverifiedPublication || vault.Revision != revision || original.AsSpan().SequenceEqual(candidate) ||
            VerifiedFilePublication.Reconcile(path)?.OperationId != operation)
            throw new InvalidOperationException("The partial operation did not retain its original root and evidence.");
        try
        {
            using VaultSecret secret = await vault.GetPasswordAsync(entry, token);
            throw new InvalidOperationException("A partial publication delivered a credential.");
        }
        catch (IOException) { }
        try
        {
            _ = await vault.ReadMetadataAsync(token);
            throw new InvalidOperationException("A partial publication exposed metadata as current.");
        }
        catch (IOException) { }
        if (await vault.ReconcilePublicationAsync())
            throw new InvalidOperationException("Reconciliation accepted a missing original.");
        await File.WriteAllBytesAsync(path + ".bak", original, token);
        if (!await vault.ReconcilePublicationAsync() || vault.Revision != revision + 1 || issues != 1 ||
            vault.HasUnverifiedPublication || !(await File.ReadAllBytesAsync(path, token)).AsSpan().SequenceEqual(candidate))
            throw new InvalidOperationException("Reconciliation rewrote the candidate or failed to adopt its exact generation.");
        using VaultSecret after = await vault.GetPasswordAsync(entry, token);
        var metadata = await vault.ReadMetadataAsync(token);
        if (!after.Bytes.Span.SequenceEqual("verified secret payload"u8))
            throw new InvalidOperationException("The newly adopted root did not retrieve the existing entry.");
        if (metadata.Revision != before.Revision + 1 || !metadata.Entries.SequenceEqual(before.Entries))
            throw new InvalidOperationException("The reconciled root, revision and metadata describe different generations.");
        using var reopened = await CredentialVault.UnlockAsync(path, newPassword.AsMemory(), token);
        using var oldCopy = await CredentialVault.UnlockAsync(path + ".bak", oldPassword.AsMemory(), token);
        if (reopened.Id != vault.Id || oldCopy.Id != vault.Id)
            throw new InvalidOperationException("The master change altered identity or the preserved encrypted generation.");
    }

    internal static async Task TelnetEofReleasesWireBeforeFileAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        var file = new HeldRecordingFile(holdFlush: true, holdClose: true);
        var part = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => file);
        var wire = new HeldWriteWire("bytes\r"u8.ToArray());
        var profile = ConnectionProfile.CreateTelnet("Natural EOF", "127.0.0.1", 23, recordRaw: true);
        var session = new TerminalSession(wire, profile, part, 100);
        async Task RunAsync()
        {
            try { await session.ReceiveUntilClosedAsync(() => { }, token); }
            finally { await session.DisposeAsync(); }
        }
        var running = RunAsync();
        try
        {
            await file.FlushStarted.Task.WaitAsync(token);
            file.CompleteFlush.TrySetResult();
            await file.CloseStarted.Task.WaitAsync(token);
            await session.TransportActualRelease.WaitAsync(TimeSpan.FromSeconds(3), token);
            if (wire.CloseCalls != 1 || session.RecordingActualRelease.IsCompleted ||
                !file.Bytes.ToArray().AsSpan().SequenceEqual("bytes\r"u8))
                throw new IOException("Natural EOF mixed recording and transport lifetimes.");
        }
        finally
        {
            file.CompleteFlush.TrySetResult();
            file.CompleteClose.TrySetResult();
            await running.WaitAsync(token);
        }
        if (!file.Closed || session.RecordingStatus.Disposition != RecordingDisposition.Saved || wire.CloseCalls != 1)
            throw new IOException("The held recording did not finish independently.");
    }

    internal static async Task TelnetGeometryReportsSupersessionAndFailureAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var wire = new HeldWriteWire([255, 253, 31]);
        var transport = new SessionTransport(wire, ConnectionProfile.CreateTelnet("Geometry", "127.0.0.1"), (80, 24),
            (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        try
        {
            wire.ReleaseWrite.SetResult();
            await transport.StartAsync(deadline.Token);
            await transport.ReceiveAsync(deadline.Token);
            var stale = transport.CommitGeometry(100, 25);
            var current = transport.CommitGeometry(255, 36);
            var sameSize = transport.CommitGeometry(255, 36);
            if ((await transport.ApplyGeometryAsync(sameSize, deadline.Token)).Status != GeometryNotification.NoNotification)
                throw new InvalidOperationException("A repeated measurement sent a duplicate window size.");
            if ((await transport.ApplyGeometryAsync(stale, deadline.Token)).Status != GeometryNotification.Superseded ||
                (await transport.ApplyGeometryAsync(current, deadline.Token)).Status != GeometryNotification.Submitted)
                throw new InvalidOperationException("Telnet did not submit only the newest geometry.");
            byte[] expected = [255, 250, 31, 0, 255, 255, 0, 36, 255, 240];
            if (!wire.Written.ToArray().AsSpan().EndsWith(expected))
                throw new InvalidOperationException("The peer's NAWS data did not represent the committed geometry.");

            var cancelled = transport.CommitGeometry(132, 50);
            long length = wire.Written.Length;
            var failure = await transport.ApplyGeometryAsync(cancelled, new CancellationToken(true));
            var retry = await transport.ApplyGeometryAsync(transport.CommitGeometry(132, 50), deadline.Token);
            var repeated = await transport.ApplyGeometryAsync(transport.CommitGeometry(132, 50), deadline.Token);
            if (failure.Error is not OperationCanceledException || retry.Status != GeometryNotification.Submitted ||
                repeated.Status != GeometryNotification.NoNotification ||
                !wire.Written.ToArray().AsSpan((int)length).SequenceEqual(new byte[] { 255, 250, 31, 0, 132, 0, 50, 255, 240 }))
                throw new IOException("A cancelled NAWS notification must be retried once at the same size.");

            wire.FailWrites = true;
            var failed = await transport.ApplyGeometryAsync(transport.CommitGeometry(90, 20), deadline.Token);
            if (failed is not { Status: GeometryNotification.Failed, Error: IOException })
                throw new InvalidOperationException("A failed geometry write was reported as submitted.");
        }
        finally { await transport.DisconnectAsync().WaitAsync(deadline.Token); }
    }

    private static async Task CancelledSerialOpenRetainsTheDeviceUntilItClosesAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var opening = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var permitOpen = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        using var wire = new HeldWriteWire([], holdClose: true);
        using var replacementDevice = new HeldWriteWire("replacement device"u8.ToArray());
        replacementDevice.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateSerial("Late serial", new("COM254"));
        var transport = new SessionTransport(null, profile, (80, 24), (_, _, _) => Task.CompletedTask,
            (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, settings =>
            {
                if (settings != profile.Serial) throw new InvalidOperationException("The serial settings changed during open.");
                opening.SetResult();
                permitOpen.Task.WaitAsync(deadline.Token).GetAwaiter().GetResult();
                return wire;
            });
        var starting = transport.StartAsync(deadline.Token);
        Task? closing = null;
        SessionTransport? replacement = null;
        try
        {
            await opening.Task.WaitAsync(deadline.Token);
            closing = transport.DisconnectAsync();
            if (!ReferenceEquals(closing, transport.DisconnectAsync()))
                throw new InvalidOperationException("Serial disconnect started more than one cleanup.");
            try
            {
                await starting.WaitAsync(deadline.Token);
                throw new InvalidOperationException("The cancelled serial attempt reported readiness.");
            }
            catch (OperationCanceledException) when (!deadline.IsCancellationRequested) { }
            permitOpen.SetResult();
            await wire.CloseStarted.Task.WaitAsync(deadline.Token);
            await transport.DeliverySettled.WaitAsync(deadline.Token);
            if (transport.Status is not { Ready: false, ReceiveEnded: true, ReleasePending: true } ||
                transport.ActualRelease.IsCompleted || closing.IsCompleted)
                throw new InvalidOperationException("Serial cleanup released a late device before its actual close.");

            byte[]? delivered = null;
            replacement = new SessionTransport(null, profile, (80, 24), (_, payload, _) =>
            {
                delivered = payload;
                return Task.CompletedTask;
            }, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, _ => replacementDevice);
            await replacement.StartAsync(deadline.Token);
            if (await replacement.ReceiveAsync(deadline.Token) != ReceiveOutcome.Delivered ||
                delivered is null || !delivered.AsSpan().SequenceEqual("replacement device"u8) ||
                transport.ActualRelease.IsCompleted)
                throw new InvalidOperationException("A replacement serial adapter did not deliver independently of the old close.");
            wire.ReleaseClose.SetResult();
            await closing.WaitAsync(deadline.Token);
            var output = await replacement.SubmitPreparedAsync("still ready"u8.ToArray(), deadline.Token);
            if (output.Status != TransportSubmission.Submitted || !replacement.Status.Ready ||
                !replacementDevice.Written.ToArray().AsSpan().SequenceEqual("still ready"u8))
                throw new InvalidOperationException("The old serial device's late close affected its replacement.");
        }
        finally
        {
            permitOpen.TrySetResult();
            wire.ReleaseClose.TrySetResult();
            await (closing ?? transport.DisconnectAsync()).WaitAsync(deadline.Token);
            if (replacement is not null) await replacement.DisconnectAsync().WaitAsync(deadline.Token);
        }
        if (!transport.ActualRelease.IsCompletedSuccessfully || wire.CloseCalls != 1)
            throw new InvalidOperationException("The original serial device did not retire once.");
    }

    private static void CheckSerialAbi()
    {
        // Read is a managed-only failure and has no native disposition.
        Check(SerialReceiveFault.Overrun, 0);
        Check(SerialReceiveFault.ParityOrFraming, 1);
        Check(SerialReceiveFault.StatusQuery, 2);
        Check(SerialReceiveFault.OverrunAndParityOrFraming, 4);
        Check(SerialSignal.SetRts, 3);
        Check(SerialSignal.ClearRts, 4);
        Check(SerialSignal.SetDtr, 5);
        Check(SerialSignal.ClearDtr, 6);
        Check(SerialSignal.StartBreak, 8);
        Check(SerialSignal.ClearBreak, 9);

        static void Check(Enum value, int expected)
        {
            int actual = Convert.ToInt32(value);
            if (actual != expected)
                throw new InvalidOperationException($"{value.GetType().Name}.{value} has ABI value {actual}, expected {expected}.");
        }
    }

    internal static async Task SerialReceiveFailurePreservesAcceptedOutputAsync()
    {
        CheckSerialAbi();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var wire = new HeldWriteWire("ready\r\n"u8.ToArray(), failReadAfterPayload: true);
        var file = new HeldRecordingFile(holdFlush: true);
        file.CompleteFlush.SetResult();
        var part = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => file);
        await using var session = new TerminalSession(wire,
            ConnectionProfile.CreateSerial("Serial recording", new("COM254"), recordRaw: true), part, 100);
        if (!(await session.ReadOutputAsync(deadline.Token))!.Contains("ready"))
            throw new InvalidOperationException("The serial receiver did not publish the accepted data.");
        var resized = await session.ResizeAsync(90, 30, deadline.Token);
        if (!resized.Contains("ready") || wire.Written.Length != 0)
            throw new InvalidOperationException("Serial geometry sent a notification or lost terminal output.");
        try
        {
            await session.ReadOutputAsync(deadline.Token);
            throw new InvalidOperationException("Serial overrun ended as ordinary EOF.");
        }
        catch (IOException error) when (error.Message == "COM receive overrun. Some input was lost.") { }
        await session.DisposeAsync().AsTask().WaitAsync(deadline.Token);
        if (session.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete,
            Failure.Message: "COM receive overrun. Some input was lost.", ReleasePending: false })
            throw new InvalidOperationException($"Serial overrun left the recording {session.RecordingStatus}.");
        if (session.TransportStatus.DeliveryFailure is not IOException || !file.Closed ||
            !file.Bytes.ToArray().AsSpan().SequenceEqual("ready\r\n"u8))
            throw new InvalidOperationException("A serial error discarded already accepted recording or hid the error.");
        await CheckDriverCompletionAsync(paused: false);
        await CheckDriverCompletionAsync(paused: true);
        await CheckDriverCompletionAsync(false, SerialReceiveFault.ParityOrFraming);
        await CheckDriverCompletionAsync(false, SerialReceiveFault.OverrunAndParityOrFraming);
        await CheckDriverCompletionAsync(false, SerialReceiveFault.OverrunAndParityOrFraming, failFlush: true);
    }

    internal static async Task MalformedTelnetTailPreservesCrAsync(bool peerEof)
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var wire = new HeldWriteWire([65, 13, 255]);
        var file = new HeldRecordingFile(holdFlush: true);
        file.CompleteFlush.SetResult();
        var recording = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => file);
        await using var session = new TerminalSession(wire,
            ConnectionProfile.CreateTelnet("Truncated command", "localhost", recordRaw: true), recording, 100);
        await session.ProcessOutputAsync(timeout.Token);
        if (peerEof)
        {
            try { await session.ProcessOutputAsync(timeout.Token); throw new InvalidOperationException("Expected a truncated IAC error."); }
            catch (InvalidDataException) { }
        }
        await Task.WhenAll(session.DisposeAsync().AsTask(), session.DisposeAsync().AsTask()).WaitAsync(timeout.Token);
        if (session.TransportStatus.DeliveryFailure is not InvalidDataException ||
            !file.Bytes.ToArray().AsSpan().SequenceEqual("A\r"u8) ||
            session.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete, Failure.Message: "Incomplete Telnet command." })
            throw new IOException("The Telnet cutoff lost confirmed data, duplicated the CR, or hid the malformed command.");
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task InvalidTelnetPreservesAcceptedPrefixAsync(bool split)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        byte[] prefix = [65, 255, 251, 1, 66];
        byte[] invalid = [255, 240, 88];
        using var wire = new HeldWriteWire(split ? prefix : [..prefix, ..invalid], nextInput: Task.FromResult(invalid));
        wire.ReleaseWrite.TrySetResult();
        var files = Enum.GetValues<RecordingFormat>().ToDictionary(kind => kind, _ => new HeldRecordingFile(holdFlush: true));
        foreach (var file in files.Values) file.CompleteFlush.SetResult();
        var group = new SessionRecording([..files.Keys], TimeProvider.System, kind => files[kind]);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Malformed command", "localhost",
            recordRaw: true, recordText: true, recordTerminal: true), group, 100);
        if (split) await session.ProcessOutputAsync(deadline.Token);
        try { await session.ProcessOutputAsync(deadline.Token); throw new IOException("Missing malformed Telnet command."); }
        catch (InvalidDataException error) when (error.Message == "Malformed Telnet command.") { }
        await session.DisposeAsync();
        if (session.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete, Failure.Message: "Malformed Telnet command." } ||
            !(await session.GetOutputAsync(deadline.Token)).Contains("AB") ||
            !files[RecordingFormat.Raw].Bytes.ToArray().AsSpan().SequenceEqual("AB"u8) ||
            !files[RecordingFormat.Text].Bytes.ToArray().AsSpan().SequenceEqual(Encoding.Unicode.GetBytes("AB")) ||
            !files[RecordingFormat.Terminal].Bytes.ToArray().AsSpan().SequenceEqual(Encoding.Unicode.GetBytes("AB")))
            throw new IOException("The read boundary changed the retained prefix or its failure.");
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task TruncatedTelnetFinalizesDecoderAsync(bool peerEof)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var wire = new HeldWriteWire([65, 0xe3, 255]);
        var files = Enum.GetValues<RecordingFormat>().ToDictionary(kind => kind, _ => new HeldRecordingFile(holdFlush: true));
        foreach (var file in files.Values) file.CompleteFlush.SetResult();
        var recording = new SessionRecording([.. files.Keys], TimeProvider.System, kind => files[kind]);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Decoder EOF", "localhost",
            recordRaw: true, recordText: true, recordTerminal: true), recording, 100);
        await session.ProcessOutputAsync(deadline.Token);
        if (peerEof)
        {
            try { await session.ProcessOutputAsync(deadline.Token); throw new IOException("Missing Telnet EOF error."); }
            catch (InvalidDataException) { }
        }
        await session.DisposeAsync();
        if (!(await session.GetOutputAsync(deadline.Token)).Contains("A\uFFFD") ||
            !files[RecordingFormat.Terminal].Bytes.ToArray().AsSpan().SequenceEqual(new byte[] { 65, 0, 0xfd, 0xff }) ||
            !files[RecordingFormat.Raw].Bytes.ToArray().AsSpan().SequenceEqual(new byte[] { 65, 0xe3 }) ||
            !files[RecordingFormat.Text].Bytes.ToArray().AsSpan().SequenceEqual(Encoding.Unicode.GetBytes("A!![[FRG:hex=E3]]!!")) ||
            session.RecordingStatus.Disposition != RecordingDisposition.Incomplete)
            throw new IOException("Receive failure did not finalize the screen and all recording formats together.");
        await session.ReleaseRetainedOutputAsync();
    }

    private static async Task CheckDriverCompletionAsync(bool paused,
        SerialReceiveFault fault = SerialReceiveFault.Overrun, bool failFlush = false)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var wire = new SerialCompletionWithLoss(fault);
        var files = Enum.GetValues<RecordingFormat>().ToDictionary(kind => kind, _ => new HeldRecordingFile(holdFlush: true));
        var file = files[RecordingFormat.Raw];
        foreach (var log in files.Values)
            if (!failFlush || log != file) log.CompleteFlush.SetResult();
        var recording = new SessionRecording([.. files.Keys], TimeProvider.System, kind => files[kind]);
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateSerial("Simultaneous loss",
            new("COM254"), recordRaw: true, recordText: true, recordTerminal: true), recording, 100);
        await session.ProcessOutputAsync(deadline.Token);
        if (paused) await session.PauseRecordingAsync(deadline.Token);
        try
        {
            await session.ProcessOutputAsync(deadline.Token);
            throw new InvalidOperationException("A driver-reported loss waited for a third read.");
        }
        catch (SerialLineException error)
        {
            if (error.Fault != fault) throw;
            if (fault == SerialReceiveFault.OverrunAndParityOrFraming) CheckBothErrors(error.Message);
            if (failFlush) file.CompleteFlush.TrySetException(new IOException("Fixture disk failure."));
        }
        await session.DisposeAsync().AsTask().WaitAsync(deadline.Token);
        if (!ReferenceEquals(session.TransportStatus.DeliveryFailure, wire.ReceiveError))
            throw new IOException("Recording cleanup replaced the original serial error.");
        try
        {
            await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), deadline.Token);
            throw new IOException("Serial loss left input enabled.");
        }
        catch (TransportClosedException) { }
        if (failFlush)
        {
            if (!file.Closed || file.FlushCalls == 0 || !(await session.GetOutputAsync()).Contains("ABC"))
                throw new IOException("The failed file or the serial prefix was not settled.");
            await session.ReleaseRetainedOutputAsync();
            return;
        }
        string saved = paused ? "A" : "ABC";
        if (!files[RecordingFormat.Text].Bytes.ToArray().SequenceEqual(Encoding.Unicode.GetBytes(saved)) ||
            !files[RecordingFormat.Terminal].Bytes.ToArray().SequenceEqual(Encoding.Unicode.GetBytes(saved)))
            throw new IOException("A simultaneous COM fault changed a saved projection.");
        if (fault == SerialReceiveFault.OverrunAndParityOrFraming)
        {
            CheckBothErrors(session.RecordingStatus.Failure!.Message);
            CheckBothErrors(session.DrainRecordingNotices().Single().Failure.Message);
        }
        var wanted = paused ? RecordingDisposition.Saved : RecordingDisposition.Incomplete;
        if (session.RecordingStatus.Disposition != wanted || !file.Closed ||
            !file.Bytes.ToArray().AsSpan().SequenceEqual(Encoding.ASCII.GetBytes(saved)) ||
            !(await session.GetOutputAsync(deadline.Token)).Contains("ABC"))
            throw new InvalidOperationException("A COM completion with both data and loss crossed a recording cutoff.");
        await session.ReleaseRetainedOutputAsync();

        void CheckBothErrors(string message)
        {
            if (!message.Contains("overrun") || !message.Contains("parity or framing"))
                throw new IOException($"Missing simultaneous COM errors: {message}");
        }
    }

    private sealed class SerialCompletionWithLoss(SerialReceiveFault fault) : ISerialSessionWire
    {
        private int reads;
        public IOException? ReceiveError { get; private set; }
        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token)
        {
            if (++reads > 2) throw new IOException("Read again after serial loss.");
            ReadOnlySpan<byte> payload = reads == 1 ? "A"u8 : "BC"u8;
            payload.CopyTo(buffer.Span);
            if (reads == 2) ReceiveError = new SerialLineException(fault);
            return ValueTask.FromResult(payload.Length);
        }
        public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token) => throw new NotSupportedException();
        public bool CanSetDtr => false;
        public bool CanSetRts => false;
        public void SetLine(bool dtr, bool enabled) => throw new NotSupportedException();
        public Task SendBreakAsync(CancellationToken token) => throw new NotSupportedException();
        public void Dispose() { }
    }

    internal static async Task CancelledRecordingPreparationRetainsItsWholeGroupAsync(bool failSecondOpen)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var activation = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
        var closeStarted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var permitClose = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var secondOpen = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var permitOpen = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var first = new PreparationFile(closeStarted, permitClose);
        var second = new PreparationFile(null, null);
        int claimed = 0;
        try
        {
            for (; claimed < 3; claimed++) await ApplicationResources.FilePreparations.WaitAsync(deadline.Token);
            Task<SessionRecording> cancelled = RecordingLifecycle.PreparePartAsync(_ => new SessionRecording(
                [RecordingFormat.Raw, RecordingFormat.Text], TimeProvider.System, format =>
                {
                    if (format == RecordingFormat.Raw) return first;
                    secondOpen.SetResult();
                    permitOpen.Task.WaitAsync(deadline.Token).GetAwaiter().GetResult();
                    if (failSecondOpen) throw new IOException("The second format could not open.");
                    return second;
                }), activation.Token);
            await secondOpen.Task.WaitAsync(deadline.Token);
            activation.Cancel();
            try
            {
                await cancelled.WaitAsync(deadline.Token);
                throw new InvalidOperationException("Cancelled preparation activated a recording.");
            }
            catch (OperationCanceledException) when (activation.IsCancellationRequested) { }
            permitOpen.SetResult();
            await closeStarted.Task.WaitAsync(deadline.Token);

            Task<SessionRecording> next = RecordingLifecycle.PreparePartAsync(_ => new SessionRecording(
                [RecordingFormat.Raw], TimeProvider.System, _ => new PreparationFile(null, null)), deadline.Token);
            if (next.IsCompleted || first.Closed)
                throw new InvalidOperationException("Preparation released its admission before the old handle closed.");
            permitClose.SetResult();
            await (await next.WaitAsync(deadline.Token)).FinishAsync().WaitAsync(deadline.Token);
            if (!first.Closed || second.Closed == failSecondOpen)
                throw new InvalidOperationException("Preparation did not close exactly the handles it acquired.");
        }
        finally
        {
            permitOpen.TrySetResult();
            permitClose.TrySetResult();
            if (claimed > 0) ApplicationResources.FilePreparations.Release(claimed);
        }
    }

    private sealed class PreparationFile(TaskCompletionSource? closeStarted, TaskCompletionSource? permitClose)
        : IRecordingFile
    {
        public bool Closed { get; private set; }

        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token) =>
            throw new InvalidOperationException("Unactivated recording reached its output.");

        public ValueTask FlushAsync(CancellationToken token) => ValueTask.CompletedTask;

        public async ValueTask DisposeAsync()
        {
            closeStarted?.SetResult();
            if (permitClose is not null) await permitClose.Task;
            Closed = true;
        }
    }

    internal static async Task RepeatedEofAndPauseShareOneRecordingDrainAsync(bool failRawFlush = false)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var wire = new SplitSourceWire();
        var files = Enum.GetValues<RecordingFormat>().ToDictionary(format => format, _ => new HeldRecordingFile(holdFlush: true));
        var profile = ConnectionProfile.CreateSsh("Split source log", "127.0.0.1", "fixture",
            recordRaw: true, recordText: true, recordTerminal: true);
        var part = new SessionRecording([.. files.Keys], TimeProvider.System, format => files[format]);
        await using var session = new TerminalSession(wire, profile, part, 100);
        await session.ReadOutputAsync(deadline.Token);
        await session.ReadOutputAsync(deadline.Token);
        Task<IReadOnlyList<string>?> eof = session.ReadOutputAsync(deadline.Token);
        try
        {
            await files[RecordingFormat.Raw].FlushStarted.Task.WaitAsync(deadline.Token);
            Task<RecordingOperationResult> pause = session.ChangeRecordingAsync(resume: false, deadline.Token);
            Task close = session.DisposeAsync().AsTask();
            if (await session.ReadOutputAsync(deadline.Token) is not null || pause.IsCompleted || close.IsCompleted ||
                !session.RecordingReleasePending || eof.IsCompleted)
                throw new InvalidOperationException("Repeated EOF or overlapping close changed ownership of pending file work.");
            if (failRawFlush)
            {
                using var replacementWire = new HeldWriteWire("replacement"u8.ToArray());
                var replacementFile = new HeldRecordingFile(holdFlush: true);
                replacementFile.CompleteFlush.SetResult();
                var replacementRecording = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => replacementFile);
                var replacementProfile = ConnectionProfile.CreateSsh("Replacement log", "127.0.0.1", "fixture", recordRaw: true);
                await using var replacement = new TerminalSession(replacementWire, replacementProfile, replacementRecording, 100);
                await replacement.ReadOutputAsync(deadline.Token);
                files[RecordingFormat.Raw].CompleteFlush.SetException(new IOException("Controlled late durable flush failure."));
                foreach (var pair in files.Where(pair => pair.Key != RecordingFormat.Raw))
                    pair.Value.CompleteFlush.TrySetResult();
                await Task.WhenAll(eof, pause, close).WaitAsync(deadline.Token);
                if ((await pause).Status.Disposition != RecordingDisposition.Incomplete ||
                    session.RecordingStatus.Disposition != RecordingDisposition.Incomplete ||
                    session.RecordingReleasePending || replacement.RecordingStatus.Disposition != RecordingDisposition.Active)
                    throw new InvalidOperationException("A late flush did not settle only the original recording generation.");
                replacementWire.ReleaseWrite.SetResult();
                await replacement.DeliverInputAsync(new(TerminalInputKind.Text, "alive"), deadline.Token);
                await replacement.PauseRecordingAsync(deadline.Token);
                if (!replacementWire.Written.ToArray().AsSpan().SequenceEqual("alive"u8) ||
                    !replacementFile.Bytes.ToArray().AsSpan().SequenceEqual("replacement"u8))
                    throw new InvalidOperationException("The replacement's I/O was affected by the old disk failure.");
            }
            else
            {
                foreach (var file in files.Values) file.CompleteFlush.TrySetResult();
                await Task.WhenAll(eof, pause, close).WaitAsync(deadline.Token);
            }
        }
        finally
        {
            foreach (var file in files.Values) file.CompleteFlush.TrySetResult();
        }

        if (!files[RecordingFormat.Raw].Bytes.ToArray().AsSpan().SequenceEqual(new byte[] { 65, 0xe3, 66, 0xe3 }) ||
            !files[RecordingFormat.Text].Bytes.ToArray().AsSpan().SequenceEqual(Encoding.Unicode.GetBytes("A!![[FRG:hex=E3]]!!B!![[FRG:hex=E3]]!!")) ||
            !files[RecordingFormat.Terminal].Bytes.ToArray().AsSpan().SequenceEqual(Encoding.Unicode.GetBytes("AB��")) ||
            files.Any(pair => !pair.Value.Closed || pair.Value.FlushCalls !=
                (failRawFlush && pair.Key != RecordingFormat.Raw ? 0 : 1)))
            throw new InvalidOperationException("EOF did not finalize each decoder and log exactly once.");
    }

    private sealed class SplitSourceWire : ISessionWire
    {
        private int step;
        public TerminalReceiveSource Source { get; private set; }
        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token)
        {
            if (step == 2) return ValueTask.FromResult(0);
            Source = step == 0 ? TerminalReceiveSource.Data : TerminalReceiveSource.StandardError;
            buffer.Span[0] = (byte)('A' + step++);
            buffer.Span[1] = 0xe3;
            return ValueTask.FromResult(2);
        }
        public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token) => ValueTask.CompletedTask;
        public void Dispose() { }
    }

    private static void ArchiveReinspectionDoesNotMoveTheReplacement()
    {
        var directory = Directory.CreateTempSubdirectory("TabTtyArchive-");
        string source = Path.Combine(directory.FullName, "vault.tttykey");
        try
        {
            File.WriteAllBytes(source, "confirmed damaged vault"u8.ToArray());
            var evidence = CredentialVault.InspectFile(source)!;
            try
            {
                CredentialVault.ArchiveFile(source, evidence, (from, to) =>
                {
                    File.Move(from, to);
                    File.WriteAllBytes(from, "external replacement"u8.ToArray());
                    throw new IOException("The issued move lost its original source name.");
                });
                throw new InvalidOperationException("The archive was accepted with a replacement at its source.");
            }
            catch (IOException) { }

            var pending = VerifiedFilePublication.GetUnresolvedArchive(source) ??
                throw new InvalidOperationException("Archive evidence was discarded.");
            try
            {
                CredentialVault.ReconcileArchive(source);
                throw new InvalidOperationException("Reinspection accepted the unresolved source.");
            }
            catch (IOException) { }
            if (!VerifiedFilePublication.IsUnresolved(source) ||
                !File.ReadAllBytes(source).AsSpan().SequenceEqual("external replacement"u8) ||
                CredentialVault.InspectFile(pending.Destination) != evidence)
                throw new InvalidOperationException("Reinspection changed or lost the independently observed file effects.");

            File.Move(source, Path.Combine(directory.FullName, "external-replacement.tttykey"));
            if (CredentialVault.ReconcileArchive(source) != pending.Destination ||
                VerifiedFilePublication.IsUnresolved(source) || File.Exists(source))
                throw new InvalidOperationException("Reinspection did not retire the verified original move.");
        }
        finally { directory.Delete(recursive: true); }
    }

    private static async Task PublicationObservationLeavesAnIssuedMutationOwnedAsync()
    {
        var directory = Directory.CreateTempSubdirectory("TabTtyPublication-");
        string target = Path.Combine(directory.FullName, "candidate.ttty");
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var mutation = new ManualResetEventSlim();
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        byte[] candidate = "admitted bytes"u8.ToArray();
        FilePublicationOperation operation = VerifiedFilePublication.Begin(new(target, candidate, null, null, 1024,
            Issue: (stage, installed, _) =>
            {
                File.Move(stage, installed);
                entered.TrySetResult();
                mutation.Wait(deadline.Token);
            }), deadline.Token);
        try
        {
            candidate.AsSpan().Fill(0);
            await entered.Task.WaitAsync(deadline.Token);
            if (operation.Phase != FilePublicationPhase.MutationIssued || operation.ActualRelease.IsCompleted)
                throw new InvalidOperationException("Issued publication ownership was retired early.");
            try
            {
                await operation.ObserveAsync(new CancellationToken(canceled: true));
                throw new InvalidOperationException("Publication observation did not cancel.");
            }
            catch (OperationCanceledException) { }
            try
            {
                VerifiedFilePublication.Begin(new(target, "replacement"u8.ToArray(), null, null, 1024));
                throw new InvalidOperationException("Another operation was admitted during the original mutation.");
            }
            catch (IOException) { }
        }
        finally
        {
            mutation.Set();
            try
            {
                var result = await operation.ObserveAsync(deadline.Token);
                if (result.Status != FilePublicationStatus.Verified || result.OperationId != operation.Id ||
                    operation.Phase != FilePublicationPhase.Retired ||
                    !File.ReadAllBytes(target).AsSpan().SequenceEqual("admitted bytes"u8))
                    throw new InvalidOperationException("The verified image did not match the admitted operation.");
            }
            finally { directory.Delete(recursive: true); }
        }
    }

    private static async Task PublicationCapacityStaysOwnedUntilActualReleaseAsync()
    {
        using var directory = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var release = new ManualResetEventSlim();
        var entered = Enumerable.Range(0, 4).Select(_ =>
            new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously)).ToArray();
        var operations = new List<FilePublicationOperation>(entered.Length);
        string extra = Path.Combine(directory.Path, "later.ttty");
        try
        {
            for (int index = 0; index < entered.Length; index++)
            {
                var signal = entered[index];
                string target = Path.Combine(directory.Path, $"owned-{index}.ttty");
                operations.Add(VerifiedFilePublication.Begin(new(target, "owned"u8.ToArray(), null, null, 1024,
                    Issue: (staged, path, _) =>
                    {
                        File.Move(staged, path);
                        signal.SetResult();
                        release.Wait(deadline.Token);
                    })));
            }
            await Task.WhenAll(entered.Select(signal => signal.Task)).WaitAsync(deadline.Token);
            try
            {
                await VerifiedFilePublication.Begin(new(extra, "later"u8.ToArray(), null, null, 1024)).ObserveAsync(deadline.Token);
                throw new InvalidOperationException("An additional file mutation bypassed active admission capacity.");
            }
            catch (IOException) when (!File.Exists(extra)) { }
        }
        finally
        {
            release.Set();
            foreach (var operation in operations)
                if ((await operation.ObserveAsync(deadline.Token)).Status != FilePublicationStatus.Verified)
                    throw new InvalidOperationException("An admitted file publication did not settle after release.");
        }
        var result = await VerifiedFilePublication.Begin(new(extra, "later"u8.ToArray(), null, null, 1024))
            .ObserveAsync(deadline.Token);
        if (result.Status != FilePublicationStatus.Verified || !File.ReadAllBytes(extra).AsSpan().SequenceEqual("later"u8))
            throw new InvalidOperationException("Actual publication release did not return admission capacity.");
    }

    internal static async Task DelayedReleaseLeavesTheNewPressIntactAsync()
    {
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var token = limit.Token;
        using var peer = new HeldWriteWire([]);
        peer.ReleaseWrite.SetResult();
        await using var session = new TerminalSession(peer, ConnectionProfile.CreateSerial("Mouse", new("COM1")), null, 100);
        async Task<TerminalMouseInput> Press(string mode, int column)
        {
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(mode), token);
            var view = (TerminalSnapshot)await session.GetOutputAsync(token);
            var press = new TerminalMouseInput(0, column, 0, false, false, TerminalModifiers.None, view.Mouse.Generation);
            await session.SendMouseAsync(press, token);
            return press;
        }
        var old = await Press("\u001b[?1006h\u001b[?1000h", 0);
        var current = await Press("\u001b[?1000l\u001b[?1000h", 1);
        await session.SendMouseAsync(old with { Release = true }, token);
        await session.SendMouseAsync(current with { Release = true }, token);
        await session.SendMouseAsync(current with { Release = true }, token);
        if (!peer.Written.ToArray().AsSpan().SequenceEqual("\u001b[<0;1;1M\u001b[<0;2;1M\u001b[<0;2;1m"u8))
            throw new IOException("A delayed release consumed the current generation's press.");
    }

    internal static async Task StoppedJisPasteReleasesOneCursorReplyAsync()
    {
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        using var stop = new CancellationTokenSource();
        var token = limit.Token;
        var partial = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var resume = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        using var wire = new PartialInputWire(4, partial.SetResult, resume.Task);
        var profile = ConnectionProfile.CreateTelnet("JIS with CPR", "localhost", transmitEncoding: "jis");
        await using var session = new TerminalSession(wire, profile, null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
        using var text = TerminalPaste.Create("日本");
        var paste = session.SendPasteAsync(text, 0, 0, stop.Token, token);
        await partial.Task.WaitAsync(token);
        try
        {
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004l\u001b[6n"u8.ToArray(), token);
            stop.Cancel();
        }
        finally { resume.SetResult(); }
        if (await paste.WaitAsync(token)) throw new IOException("Stopped paste sent the second scalar.");
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        if (!wire.Bytes.ToArray().AsSpan().SequenceEqual("\u001b[200~\u001b$BF|\u001b(B\u001b[201~\u001b[1;1RK"u8))
            throw new IOException("Expected one JIS reset, closing marker, cursor report and following key in order.");
        await session.ReleaseRetainedOutputAsync();
    }

    private static async Task PartialPasteStopsAtACompleteUnitAsync(string encoding, string source,
        int firstWrite, byte[] expected, string expectedEcho, bool ai = false)
    {
        using var stop = new CancellationTokenSource();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var wire = new PartialInputWire(firstWrite, stop.Cancel);
        var profile = ConnectionProfile.CreateTelnet("Partial paste", "127.0.0.1", transmitEncoding: encoding);
        await using var session = new TerminalSession(wire, profile, null, 100);
        using var paste = TerminalPaste.Create(source);
        bool completed;
        if (ai)
        {
            var lease = session.TryGrantAiInput() ?? throw new InvalidOperationException("AI input was not admitted.");
            try
            {
                long layout = await session.ObserveAiAsync((_, observed) => observed.LayoutEpoch, deadline.Token);
                var attempt = new AiInputAttempt(lease, layout, stop.Token);
                completed = await session.SendAiPasteAsync(paste, 0, 0, framePaste: true, attempt, deadline.Token);
                if (attempt.CompletedWrites != 1)
                    throw new InvalidOperationException("AI paste did not retain the definite submitted operation.");
            }
            finally { await session.ReleaseAiInputAsync(lease); }
        }
        else completed = await session.SendPasteAsync(paste, 0, 0, stop.Token, deadline.Token);
        if (completed ||
            !wire.Bytes.ToArray().AsSpan().SequenceEqual(expected) ||
            string.Concat(await session.GetOutputAsync(deadline.Token)) != expectedEcho)
            throw new InvalidOperationException($"A stopped {encoding} paste split a unit or echoed unsubmitted text.");
    }

    private static async Task AiOrdinaryInputStopsAtACompleteUnitAsync(string encoding, string source,
        int firstWrite, byte[] expected, string echo, int definite, bool takeover = false, bool alt = false)
    {
        using var stop = new CancellationTokenSource();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        AiInputLease? lease = null;
        using var wire = new PartialInputWire(firstWrite, () =>
        {
            if (takeover) lease!.Revoke();
            else stop.Cancel();
        });
        var profile = ConnectionProfile.CreateTelnet("Stopped AI input", "127.0.0.1", transmitEncoding: encoding);
        await using var session = new TerminalSession(wire, profile, null, 100);
        lease = session.TryGrantAiInput() ?? throw new InvalidOperationException("AI input was not admitted.");
        try
        {
            long layout = await session.ObserveAiAsync((_, observed) => observed.LayoutEpoch, deadline.Token);
            var attempt = new AiInputAttempt(lease, layout, stop.Token);
            try
            {
                await session.SendAiInputAsync(new(TerminalInputKind.Text, source, Alt: alt), null, attempt, deadline.Token);
                throw new InvalidOperationException("An interrupted AI send reported full submission.");
            }
            catch (OperationCanceledException) when (attempt.Submission == TransportSubmission.Partial &&
                attempt.DefinitePayloadBytes == definite) { }
            if (!wire.Bytes.ToArray().AsSpan().SequenceEqual(expected) ||
                string.Concat(await session.GetOutputAsync(deadline.Token)) != echo)
                throw new InvalidOperationException($"An interrupted AI {encoding} send split a unit or sent its remaining text.");
        }
        finally { await session.ReleaseAiInputAsync(lease); }
    }

    private static async Task AiOrdinaryInputReservesBeforeEncodingAsync()
    {
        using var wire = new PartialInputWire(1, () => throw new InvalidOperationException("Unreserved input reached the wire."));
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("AI quota", "127.0.0.1"), null, 100);
        var lease = session.TryGrantAiInput() ?? throw new InvalidOperationException("AI input was not admitted.");
        try
        {
            long layout = await session.ObserveAiAsync((_, observed) => observed.LayoutEpoch, default);
            var quota = (ResourceQuota)typeof(TerminalSession).GetField("inputBytes",
                System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic)!.GetValue(session)!;
            using var held = quota.Reserve(2 * 1024 * 1024);
            foreach (int length in new[] { 128, 128 * 1024 })
            {
                var attempt = new AiInputAttempt(lease, layout, default);
                var input = new TerminalInput(TerminalInputKind.Text, new string('A', length));
                long start = GC.GetAllocatedBytesForCurrentThread();
                try
                {
                    await session.SendAiInputAsync(input, null, attempt, default);
                    throw new InvalidOperationException("AI text exceeded the available session input budget.");
                }
                catch (ResourceLimitException) when (!attempt.Admitted) { }
                if (GC.GetAllocatedBytesForCurrentThread() - start > 16 * 1024 || wire.Bytes.Length != 0)
                    throw new InvalidOperationException("Rejected AI text allocated input-sized buffers or wrote to the wire.");
            }
        }
        finally { await session.ReleaseAiInputAsync(lease); }
    }

    private sealed class PartialInputWire(int firstWrite, Action afterFirst, Task? resumeBody = null) : ISessionWire
    {
        public MemoryStream Bytes { get; } = new();
        private bool first = true;

        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token) => ValueTask.FromResult(0);

        public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token) => Bytes.WriteAsync(buffer, token);

        public async ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
        {
            if (!first || (resumeBody is not null && Bytes.Length == 0))
            {
                await WriteAsync(buffer, token);
                return buffer.Length;
            }
            first = false;
            await WriteAsync(buffer[..firstWrite], token);
            afterFirst();
            if (resumeBody is not null) await resumeBody.WaitAsync(token);
            return firstWrite;
        }

        public void Dispose() => Bytes.Dispose();
    }

    internal static async Task SshCreditRecordingAndTransferProgressAsync(int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        var profile = ConnectionProfile.CreateSsh("Concurrent ownership", "127.0.0.1", "tabtty-ownership", port,
            recordRaw: true, methods: ["password"]);
        var interactions = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        var wire = await SshSessionWire.OpenAsync(profile, interactions, _ => Task.FromResult((80, 24)),
            (_, _, _) => Task.CompletedTask, deadline.Token, deadline.Token);
        var file = new HeldRecordingFile(holdFlush: true);
        var part = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => file);
        await using var session = new TerminalSession(wire, profile, part, 100);
        Task sending = session.DeliverInputAsync(new(TerminalInputKind.Text, "manual"), deadline.Token);
        using var transfer = await session.OpenFileTransferAsync(deadline.Token);
        try
        {
            byte[] handle = await transfer.OpenAsync("/home/held-reads"u8.ToArray(), write: false, deadline.Token);
            var reads = Enumerable.Range(0, 8).Select(index => transfer.ReadAsync(handle, index, 1, deadline.Token)).ToArray();
            while (await transfer.StatAsync("/fixture-held-read-count"u8.ToArray(), deadline.Token) is not { Size: 8 })
                await Task.Delay(10, deadline.Token);
            using var excessStop = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
            var excess = transfer.ReadAsync(handle, 0, 1, excessStop.Token);
            await transfer.CreateDirectoryAsync("/home/fixture-input"u8.ToArray(), deadline.Token);
            var displayed = await session.ReadOutputAsync(deadline.Token);
            if (displayed is null || !displayed.Any(row => row == "marker") || sending.IsCompleted)
                throw new InvalidOperationException("Input waiting for credit blocked receive or was sent before credit.");

            session.ProtectRecordingClose();
            Task pause = session.PauseRecordingAsync(deadline.Token);
            await file.FlushStarted.Task.WaitAsync(deadline.Token);
            await transfer.CreateDirectoryAsync("/home/fixture-rekey"u8.ToArray(), deadline.Token);
            await sending.WaitAsync(deadline.Token);
            do
            {
                displayed = await session.ReadOutputAsync(deadline.Token);
                if (displayed is null) throw new InvalidOperationException("The peer ended before receiving committed input and reply.");
            } while (!displayed.Any(row => row == "confirmed"));
            if (pause.IsCompleted || !session.RecordingReleasePending || reads.Any(read => read.IsCompleted) ||
                excess.IsCompleted || await transfer.StatAsync("/fixture-held-read-count"u8.ToArray(), deadline.Token) is not { Size: 8 })
                throw new InvalidOperationException("SSH control, SFTP capacity or held recording ownership changed.");
            excessStop.Cancel();
            try
            {
                await excess;
                throw new InvalidOperationException("An extra request entered the eight held file slots.");
            }
            catch (OperationCanceledException) when (excessStop.IsCancellationRequested) { }
            await transfer.CreateDirectoryAsync("/home/fixture-release-reads"u8.ToArray(), deadline.Token);
            byte[] replies = (await Task.WhenAll(reads).WaitAsync(deadline.Token))
                .SelectMany(reply => reply ?? throw new InvalidOperationException("A held read ended early.")).ToArray();
            if (!replies.AsSpan().SequenceEqual("01234567"u8))
                throw new InvalidOperationException("Reverse-order SFTP responses were associated with the wrong requests.");
            await transfer.CloseAsync(handle, deadline.Token);
            file.CompleteFlush.SetResult();
            await pause.WaitAsync(deadline.Token);
            if (!file.Bytes.ToArray().AsSpan().SequenceEqual("marker\r\n\u001b[6n"u8))
                throw new InvalidOperationException("Raw recording included unrelated SFTP or post-pause input.");
        }
        finally { file.CompleteFlush.TrySetResult(); }
    }

    private static async Task SshEofBeforeShellSuccessPreservesReverseInputAsync(int port)
    {
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        string profile = Path.Combine(folder.Path, "early-eof.ttty");
        await ConnectionProfile.CreateSsh("Early EOF", "127.0.0.1", "tabtty-early-eof", port,
            recordRaw: true, methods: ["password"]).SaveNewAsync(profile, token);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        string? lineAtReadiness;
        await using (var session = await TerminalSession.ConnectAsync(profile, token, interaction))
        {
            lineAtReadiness = (await session.GetOutputAsync(token)).FirstOrDefault();
            using var input = TerminalPaste.Create("reverse");
            await session.SendPasteAsync(input, 0, 0, cancellationToken: token);
            while (!session.ConnectionDetails.Contains("exit-status: 7")) await Task.Delay(10, token);
        }
        string raw = Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.raw.tttylog").Single();
        byte[] expected = [.. "early stderr"u8, 0xe3];
        if (!(await File.ReadAllBytesAsync(raw, token)).AsSpan().SequenceEqual(expected))
            throw new InvalidOperationException("Early SSH EOF changed the recorded stdout or stderr bytes.");
        if (lineAtReadiness != "early stderr�")
            throw new InvalidOperationException($"Expected stderr flushed at shell readiness, got '{lineAtReadiness}'.");
    }

    private static async Task SshTerminalEofKeepsTheActiveAndReopenedTransferAsync(int port)
    {
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var token = deadline.Token;
        string profile = Path.Combine(folder.Path, "transfer-eof.ttty");
        await ConnectionProfile.CreateSsh("Transfer EOF", "127.0.0.1", "tabtty-transfer-eof", port,
            methods: ["password"]).SaveNewAsync(profile, token);
        int passwords = 0;
        var interaction = new SshInteraction((_, _) => Task.FromResult(true), (_, _) =>
        {
            passwords++;
            return Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray()));
        });
        await using var session = await TerminalSession.ConnectAsync(profile, token, interaction);
        using (var transfer = await session.OpenFileTransferAsync(token))
        {
            byte[] handle = await transfer.OpenAsync("/home/pending"u8.ToArray(), write: false, token);
            var read = transfer.ReadAsync(handle, 0, 5, token);
            while (await session.ProcessOutputAsync(token)) { }
            if (read.IsCompleted || !(await session.GetOutputAsync(token)).Contains("read pending"))
                throw new InvalidOperationException("The pending SFTP read did not span terminal EOF.");
            using var input = TerminalPaste.Create("A");
            await session.SendPasteAsync(input, 0, 0, cancellationToken: token);
            if (!(await read).AsSpan().SequenceEqual("first"u8))
                throw new InvalidOperationException("Terminal EOF interrupted the active SFTP read.");
            await transfer.CloseAsync(handle, token);
        }

        using var reopened = await session.OpenFileTransferAsync(token);
        using var next = TerminalPaste.Create("B");
        await session.SendPasteAsync(next, 0, 0, cancellationToken: token);
        byte[] file = await reopened.OpenAsync("/home/reopened"u8.ToArray(), write: false, token);
        if (!(await reopened.ReadAsync(file, 0, 5, token)).AsSpan().SequenceEqual("again"u8) || passwords != 1)
            throw new InvalidOperationException("The reopened transfer did not share the original SSH shell.");
        await reopened.CloseAsync(file, token);
    }

    private static async Task ReleaseMouseAfterInboundEofAsync(int port)
    {
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        var token = deadline.Token;
        string path = Path.Combine(folder.Path, "mouse.ttty");
        await ConnectionProfile.CreateSsh("Mouse", "127.0.0.1", "tabtty-mouse-eof", port, methods: ["password"]).SaveNewAsync(path, token);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        await using var session = await TerminalSession.ConnectAsync(path, token, interaction);
        while ((await session.ObserveAiAsync((_, view) => view.Mouse.Tracking, token)) == 0)
            await session.ProcessOutputAsync(token);
        var lease = session.TryGrantAiInput() ?? throw new IOException("Missing input lease.");
        var layout = await session.ObserveAiAsync((_, view) => view.LayoutEpoch, token);
        await session.SendAiInputAsync(new(TerminalInputKind.Mouse), new AiMouseAction("press", 0, 2, 2, default),
            new AiInputAttempt(lease, layout, token), token);
        while (await session.ProcessOutputAsync(token)) { }
        lease.Revoke();
        await session.ReleaseAiInputAsync(lease);
        if (lease.ConfirmedReleaseBytes != 9) throw new IOException("Missing reverse mouse release after EOF.");
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        await session.WaitForTerminalPeerCloseAsync(token);
    }

    private static async Task SftpPreservesLargeOffsetsAndRefusesUnadvertisedReplacementAsync(int port)
    {
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var token = deadline.Token;
        string profile = Path.Combine(folder.Path, "high-offset.ttty");
        var settings = ConnectionProfile.CreateSsh("High offset", "127.0.0.1", "tabtty-sftp", port,
            methods: ["password"]);
        var document = System.Text.Json.Nodes.JsonNode.Parse(settings.ToEditorJson())!;
        document["connection"]!["waitSeconds"] = 2;
        await settings.Edit(document.ToJsonString()).SaveNewAsync(profile, token);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        await using var session = await TerminalSession.ConnectAsync(profile, token, interaction);
        using var transfer = await session.OpenFileTransferAsync(token);
        const long offset = 0x1_0000_0001;
        byte[] path = "/home/high-offset.bin"u8.ToArray();
        byte[] tail = [0x00, 0xff, 0x41];
        byte[] output = await transfer.OpenAsync(path, write: true, token);
        // Argument checks precede admission, even when the caller does not await yet.
        try
        {
            _ = transfer.WriteAsync(output, -1, tail, token);
            throw new InvalidOperationException("A negative SFTP offset reached asynchronous submission.");
        }
        catch (ArgumentOutOfRangeException error) when (error.ParamName == "offset") { }
        await transfer.WriteAsync(output, offset, tail, token);
        var attributes = await transfer.GetAttributesAsync(output, token);
        await transfer.CloseAsync(output, token);
        var entry = (await transfer.ListAsync("/home"u8.ToArray(), token))
            .Single(item => item.Name.AsSpan().SequenceEqual("high-offset.bin"u8));
        if (attributes.Kind != TransferKind.File || attributes.Size != offset + tail.Length ||
            entry.Attributes != attributes || await transfer.StatAsync(path, token) != attributes)
            throw new InvalidOperationException("SFTP lost the high bits of the remote file size.");

        byte[] target = "/home/replacement.bin"u8.ToArray();
        try
        {
            _ = transfer.RenameAsync(path, target, replace: true, token);
            throw new InvalidOperationException("SFTP replaced a file without the POSIX rename extension.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.CannotReplace) { }
        if (transfer.CanReplace || await transfer.StatAsync(target, token) is not null)
            throw new InvalidOperationException("SFTP fell back to a different mutation.");
        byte[] input = await transfer.OpenAsync(path, write: false, token);
        var elapsed = System.Diagnostics.Stopwatch.StartNew();
        var received = await transfer.ReadAsync(input, offset, tail.Length, token);
        if (session.FileTransferWait != TimeSpan.FromSeconds(2) || elapsed.Elapsed <= session.FileTransferWait)
            throw new InvalidOperationException("The fragmented SFTP read did not span an inactivity interval.");
        if (!received.AsSpan().SequenceEqual(tail) ||
            await transfer.ReadAsync(input, offset + tail.Length, 1, token) is not null)
            throw new InvalidOperationException("SFTP lost the data or EOF beyond the 32-bit offset limit.");
        await transfer.CloseAsync(input, token);

        using var text = TerminalPaste.Create("shell");
        await session.SendPasteAsync(text, 0, 0, cancellationToken: token);
        while (!(await session.ReadOutputAsync(token) ?? throw new IOException("SFTP ended the shell.")).Contains("shell")) { }
        await transfer.RemoveAsync(path, directory: false, token);
        if (await transfer.StatAsync(path, token) is not null)
            throw new InvalidOperationException("SFTP did not remove the high-offset fixture.");
        byte[] small = "/home/held.bin"u8.ToArray();
        byte[] writer = await transfer.OpenAsync(small, true, token);
        await transfer.WriteAsync(writer, 0, tail, token);
        await transfer.CloseAsync(writer, token);
        byte[] reader = await transfer.OpenAsync(small, false, token);
        long baseline = SshSessionWire.TransferBytesReserved;
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var resume = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var reading = transfer.ReadAndConsumeAsync(reader, 0, 3, async bytes =>
        {
            entered.SetResult();
            await resume.Task.WaitAsync(token);
            if (!bytes.SequenceEqual(tail)) throw new IOException("The held SFTP block changed.");
        }, token);
        await entered.Task.WaitAsync(token);
        transfer.Dispose();
        using var replacement = await session.OpenFileTransferAsync(token);
        try
        {
            if (SshSessionWire.TransferBytesReserved <= baseline)
                throw new IOException("The old SFTP response lost its storage reservation before consumption.");
        }
        finally { resume.TrySetResult(); }
        if (!await reading.WaitAsync(token) || SshSessionWire.TransferBytesReserved != baseline)
            throw new IOException("The SFTP response reservation survived its last consumer.");
    }

    internal static async Task SshEofFlushesWhileReverseInputRemainsAvailableAsync(int port)
    {
        await SshEofBeforeShellSuccessPreservesReverseInputAsync(port);
        await ReleaseMouseAfterInboundEofAsync(port);
        await SshTerminalEofKeepsTheActiveAndReopenedTransferAsync(port);
        await SftpPreservesLargeOffsetsAndRefusesUnadvertisedReplacementAsync(port);
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var token = deadline.Token;
        string profile = Path.Combine(folder.Path, "directional-eof.ttty");
        await ConnectionProfile.CreateSsh("Directional EOF", "127.0.0.1", "tabtty-eof", port,
            recordRaw: true, recordText: true, recordTerminal: true, methods: ["password"]).SaveNewAsync(profile, token);
        var document = System.Text.Json.Nodes.JsonNode.Parse(await File.ReadAllTextAsync(profile, token))!;
        document["logging"]!["filenameTemplate"] = "fixed";
        document["logging"]!["collision"] = "overwrite";
        await File.WriteAllTextAsync(profile, document.ToJsonString(), token);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        int startupSizes = 0;
        await using var session = await TerminalSession.ConnectAsync(profile, token, interaction,
            viewport: _ => Task.FromResult(++startupSizes == 1 ? (80, 24) : (132, 50)));
        IReadOnlyList<string>? screen = null;
        while (await session.ReadOutputAsync(token) is { } output) screen = output;
        if (screen?.Contains("tail�") != true || !session.AcceptsInput || !session.CanTransfer ||
            session.RecordingStatus is not { Disposition: RecordingDisposition.Active, ReleasePending: true })
            throw new InvalidOperationException("SSH EOF ended the reverse direction or discarded its eligible tail.");

        string logs = Path.Combine(folder.Path, "Logs");
        string raw = Directory.GetFiles(logs, "*.raw.tttylog").Single();
        string text = Directory.GetFiles(logs, "*.log").Single();
        string terminal = Directory.GetFiles(logs, "*.term.tttylog").Single();
        byte[] expectedText = [0xff, 0xfe, .. Encoding.Unicode.GetBytes("tail!![[FRG:hex=E3]]!!")];
        while (new FileInfo(raw).Length < 5 || new FileInfo(text).Length < expectedText.Length)
            await Task.Delay(10, token);
        using (var stream = new FileStream(terminal, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
        {
            byte[] beforePause = new byte[stream.Length];
            await stream.ReadExactlyAsync(beforePause, token);
            if (!beforePause.AsSpan().SequenceEqual(new byte[] { 0xff, 0xfe }))
                throw new InvalidOperationException("Directional EOF captured the still-editable terminal row.");
        }

        await session.PauseRecordingAsync(token);
        try
        {
            await session.ResumeRecordingAsync(token);
            throw new InvalidOperationException("Recording resumed after receive EOF.");
        }
        catch (TransportClosedException) { }
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "reverse input"), token);
        await session.WaitForTerminalPeerCloseAsync(token);
        // Shutdown from another thread must not inherit a stuck recording lock.
        await CloseFromAnotherThread(session);
        byte[] expectedRaw = [0x74, 0x61, 0x69, 0x6c, 0xe3];
        if (session.RecordingReleasePending || !(await File.ReadAllBytesAsync(raw, token)).AsSpan().SequenceEqual(expectedRaw) ||
            !(await File.ReadAllBytesAsync(text, token)).AsSpan().SequenceEqual(expectedText) ||
            await File.ReadAllTextAsync(terminal, token) != "tail�")
            throw new InvalidOperationException("EOF, reverse input and Pause did not preserve the three exact logs.");

        foreach (PausedRecordingClock clock in new PausedRecordingClock[] { new PausedNameExpansion(token), new PausedRecordingWriter(token) })
        {
            await CheckResumeAtEofAsync(clock);
        }

        async Task CheckResumeAtEofAsync(PausedRecordingClock clock)
        {
            var settings = await ConnectionProfile.LoadAsync(profile, token);
            await using var racing = await TerminalSession.ConnectReviewedAsync(profile, settings, null, token, interaction,
                prepareRecording: preparation => preparation.OpenAsync(ct =>
                    SessionRecording.Open(profile, settings, timeProvider: clock, token: ct)));
            await racing.ProcessOutputAsync(token);
            await racing.PauseRecordingAsync(token);
            string[] files = [raw, text, terminal];
            var saved = files.Select(File.ReadAllBytes).ToArray();
            if (!saved[0].SequenceEqual(expectedRaw)) throw new InvalidOperationException("Missing pre-EOF payload.");
            clock.Hold = true;
            var resume = racing.ResumeRecordingAsync(token);
            try
            {
                await clock.Started.Task.WaitAsync(token);
                if (clock is PausedRecordingWriter)
                {
                    while (racing.RecordingStatus.Part != 2) await Task.Delay(1, token);
                    if (ApplicationResources.FilePreparations.CurrentCount == 4)
                        throw new InvalidOperationException("The preparation slot was released before the terminal preamble.");
                }
                while (await racing.ProcessOutputAsync(token)) { }
            }
            finally { clock.Continue.TrySetResult(); }
            try
            {
                await resume;
                throw new InvalidOperationException("Resume crossed receive EOF.");
            }
            catch (TransportClosedException) { }
            for (int i = 0; i < files.Length; i++)
                if (!File.ReadAllBytes(files[i]).SequenceEqual(saved[i]))
                    throw new InvalidOperationException("Rejected resume overwrote a saved recording.");
            if (!racing.AcceptsInput || !racing.CanTransfer || racing.RecordingStartFailure is not null ||
                racing.RecordingStatus is not { Part: 1, Disposition: RecordingDisposition.Saved })
                throw new InvalidOperationException("Rejected resume changed the session or recording state.");
            await CloseFromAnotherThread(racing);
        }

        Task CloseFromAnotherThread(TerminalSession target) =>
            Task.Factory.StartNew(async () => await target.DisposeAsync(), token,
                TaskCreationOptions.LongRunning, TaskScheduler.Default).Unwrap().WaitAsync(token);
    }

    internal static async Task RawAdmissionPrecedesDisplayRetryAsync()
    {
        foreach (int spare in new[] { 0, 128, 32 * 1024 })
        foreach (bool combined in new[] { false, true })
        {
            const int capacity = 16 * 1024 * 1024;
            var quota = new ResourceQuota(capacity, collectOnPressure: false);
            var terminal = new TerminalOutput(8, 100, 4, "utf-8", false, 1, quota);
            var profile = ConnectionProfile.CreateTelnet("Raw admission", "localhost", recordRaw: true,
                recordText: combined, recordTerminal: combined);
            var files = Enum.GetValues<RecordingFormat>().ToDictionary(format => format, _ => new HeldRecordingFile(holdFlush: true));
            foreach (var file in files.Values) file.CompleteFlush.SetResult();
            var writerQuota = new ResourceQuota(1024, collectOnPressure: false);
            var part = new SessionRecording(combined ? Enum.GetValues<RecordingFormat>() : [RecordingFormat.Raw],
                TimeProvider.System, format => files[format], writerQuota);
            using var pressure = quota.Reserve(0);
            int refusals = 0;
            TerminalRecordings? adapter = null;
            adapter = new TerminalRecordings(terminal, profile, () =>
            {
                refusals++;
                adapter!.End(2, abort: true);
                pressure.Resize(0);
            });
            try
            {
                adapter.Start(part, 1);
                pressure.Resize(capacity - quota.Used - spare);
                byte[] payload = "A\u001b[6n"u8.ToArray();
                adapter.Receive(TerminalReceiveSource.Data, payload, default);
                await part.FinishAsync();
                if (writerQuota.Used != 0 || refusals != 1 || terminal.GetRows()[0] != "A" ||
                    terminal.TakeReplies() is not [var reply] || !reply.AsSpan().SequenceEqual("\u001b[1;2R"u8) ||
                    !files[RecordingFormat.Raw].Bytes.ToArray().AsSpan().SequenceEqual(payload) ||
                    files[RecordingFormat.Text].WriteCalls != 0 || files[RecordingFormat.Terminal].WriteCalls != 0)
                    throw new InvalidOperationException("Display admission failure lost or replayed an accepted effect.");
            }
            finally
            {
                await part.FinishAsync();
                terminal.ReleaseNativeState();
            }
        }
        await RawWriterReservesBeforeCopyAsync();
        await ReopenedRawWriterKeepsItsQuotaAsync();
    }

    private static async Task ReopenedRawWriterKeepsItsQuotaAsync()
    {
        var quota = new ResourceQuota(0, collectOnPressure: false);
        var files = new List<HeldRecordingFile>();
        var first = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ =>
        {
            var file = new HeldRecordingFile(holdFlush: true);
            file.CompleteFlush.SetResult();
            files.Add(file);
            return file;
        }, quota);
        await first.FinishAsync();
        var second = first.OpenPart(2);
        second.EnqueueRaw("A"u8);
        await second.FinishAsync();
        if (second.FailureDetail != RecordingFailure.ApplicationLimit || files[1].WriteCalls != 0 || quota.Used != 0)
            throw new InvalidOperationException("Reopening a recording changed its payload quota.");
    }

    private static async Task RawWriterReservesBeforeCopyAsync()
    {
        const int size = TerminalOutput.ReceiveBatchBytes;
        foreach (int available in new[] { 0, 128, size })
        {
            var quota = new ResourceQuota(available, collectOnPressure: false);
            var file = new HeldRecordingFile(holdFlush: true, holdWrite: true);
            file.CompleteFlush.SetResult();
            var writer = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => file, quota);
            var input = Enumerable.Repeat((byte)'A', size).ToArray();
            try
            {
                writer.EnqueueRaw(input);
                if (available < size)
                {
                    if (writer.FailureDetail != RecordingFailure.ApplicationLimit || quota.Used != 0)
                        throw new InvalidOperationException("Raw admission did not fail the group at the writer limit.");
                }
                else
                {
                    await file.WriteStarted.Task.WaitAsync(TimeSpan.FromSeconds(5));
                    if (quota.Used != size) throw new InvalidOperationException("Raw payload charge was not held once.");
                    input.AsSpan().Clear();
                }
            }
            finally
            {
                file.CompleteWrite.TrySetResult();
                await writer.FinishAsync();
            }
            byte[] expected = available < size ? [] : Enumerable.Repeat((byte)'A', size).ToArray();
            if (quota.Used != 0 || !file.Bytes.ToArray().AsSpan().SequenceEqual(expected))
                throw new InvalidOperationException("Raw ownership or final writer charge changed.");
        }
    }

    internal static async Task RejectDuplicateRecordingAsync()
    {
        foreach (bool combined in new[] { false, true })
        {
            var profile = ConnectionProfile.CreateTelnet("Raw ownership", "localhost", recordRaw: true,
                recordText: combined, recordTerminal: combined);
            var terminal = new TerminalOutput();
            var adapter = new TerminalRecordings(terminal, profile, () => throw new ResourceLimitException());
            var files = Enum.GetValues<RecordingFormat>().ToDictionary(format => format, _ => new HeldRecordingFile(holdFlush: true));
            foreach (var file in files.Values) file.CompleteFlush.SetResult();
            var part = new SessionRecording(combined ? Enum.GetValues<RecordingFormat>() : [RecordingFormat.Raw],
                TimeProvider.System, format => files[format]);
            try
            {
                adapter.Start(part, 1);
                byte[] input = [65];
                adapter.Receive(TerminalReceiveSource.Data, input, default);
                input[0] = 66;
                try { adapter.Start(part, 2); throw new InvalidOperationException("The duplicate interval was accepted."); }
                catch (InvalidDataException) { }
                adapter.Receive(TerminalReceiveSource.StandardError, input, default);
                adapter.End(3, false);
                await part.FinishAsync();
                if (!files[RecordingFormat.Raw].Bytes.ToArray().AsSpan().SequenceEqual("AB"u8))
                    throw new InvalidOperationException("A rejected start changed ownership of accepted Raw bytes.");
            }
            finally
            {
                await part.FinishAsync();
                terminal.ReleaseNativeState();
            }
        }
    }

    internal static async Task OrdersSessionEventsAsync()
    {
        var gate = new SessionOrderGate();
        using var stop = new CancellationTokenSource();
        await gate.WaitAsync();
        var cancelled = gate.WaitAsync(stop.Token);
        var queued = gate.WaitAsync();
        stop.Cancel();
        try { await cancelled; throw new InvalidOperationException("The cancelled event ran."); }
        catch (OperationCanceledException) when (stop.IsCancellationRequested) { }
        if (gate.CurrentOrdinal != 1 || gate.TryWait(default)) throw new InvalidOperationException();
        gate.Release();
        await queued;
        if (gate.CurrentOrdinal != 3) throw new InvalidOperationException("An event lost its admission ordinal.");
        gate.Release();
        if (!gate.TryWait(default) || gate.CurrentOrdinal != 4) throw new InvalidOperationException();
        gate.Release();
    }

    internal static async Task FailedRetryKeepsMacroOnHoldAsync()
    {
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var token = limit.Token;
        var clock = new PausedRecordingWriter(token);
        var second = new HeldRecordingFile(holdFlush: true, holdWrite: true);
        second.CompleteFlush.SetResult();
        var first = new SessionRecording([RecordingFormat.Raw], clock, (part, _) =>
        {
            if (part == 2) return second;
            var sink = new HeldRecordingFile(holdFlush: true);
            sink.CompleteFlush.SetResult();
            return sink;
        });
        var profile = ConnectionProfile.CreateTelnet("Recording retry", "localhost", recordRaw: true);
        using var wire = new HeldWriteWire([]);
        using var macro = new MacroRun(MacroProgram.Parse("test.tttym", "#tttym 1\nvar n = 0;"), [], null!);
        await using var session = new TerminalSession(wire, profile, first, 100, macro: macro);
        var firstFailed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var retryFailed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        session.RecordingNoticesChanged += () =>
            (session.RecordingStatus.Part == 1 ? firstFailed : retryFailed).TrySetResult();
        first.MarkIncomplete("First part failed");
        await firstFailed.Task.WaitAsync(token);
        await first.ActualRelease.WaitAsync(token);
        clock.Hold = true;
        var retry = session.RetryRecordingAsync(token);
        try
        {
            await clock.Started.Task.WaitAsync(token);
            while (session.RecordingStatus.Part != 2) await Task.Delay(1, token);
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "outside"u8.ToArray(), token);
            if (session.RecordingStatus.Disposition == RecordingDisposition.Active ||
                macro.Status.Holds != MacroHold.RecordingFailure)
                throw new InvalidOperationException("Recording began before the writer was ready.");
        }
        finally { clock.Continue.TrySetResult(); }
        await retry.WaitAsync(token);
        try
        {
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, [42], token);
            await second.WriteStarted.Task.WaitAsync(token);
            for (int i = 0; i < 4096; i++)
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data, [0], token);
            await retryFailed.Task.WaitAsync(token);
        }
        finally { second.CompleteWrite.TrySetResult(); }
        await session.RecordingActualRelease.WaitAsync(token);
        if (session.RecordingStatus.Disposition != RecordingDisposition.Incomplete ||
            macro.Status.Holds != MacroHold.RecordingFailure ||
            session.DrainRecordingNotices() is not
                [{ FailedPart: 1, ResumedPart: 2 }, { FailedPart: 2, ResumedPart: null }] ||
            second.Bytes.ToArray().FirstOrDefault() != 42)
            throw new InvalidOperationException("A failed recording retry incorrectly released the macro hold or announced recovery.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task DiscardBeforeOverwritePreservesSavedPartAsync()
    {
        using var folder = new TemporaryDirectory();
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = limit.Token;
        string path = Path.Combine(folder.Path, "discard.ttty");
        await ConnectionProfile.CreateTelnet("Discard", "localhost", recordRaw: true).SaveNewAsync(path, token);
        var document = System.Text.Json.Nodes.JsonNode.Parse(await File.ReadAllTextAsync(path, token))!;
        document["logging"]!["filenameTemplate"] = "fixed";
        document["logging"]!["collision"] = "overwrite";
        await File.WriteAllTextAsync(path, document.ToJsonString(), token);
        var settings = await ConnectionProfile.LoadAsync(path, token);
        var clock = new PausedRecordingWriter(token);
        var recording = SessionRecording.Open(path, settings, timeProvider: clock);
        using var wire = new HeldWriteWire("SAFE"u8.ToArray());
        await using var session = new TerminalSession(wire, settings, recording, 100);
        await session.ProcessOutputAsync(token);
        await session.PauseRecordingAsync(token);
        string raw = Directory.GetFiles(folder.Path, "*.raw.tttylog", SearchOption.AllDirectories).Single();
        if (!File.ReadAllBytes(raw).AsSpan().SequenceEqual("SAFE"u8))
            throw new InvalidOperationException("The first part was not saved.");
        clock.Hold = true;
        var resume = session.ResumeRecordingAsync(token);
        try
        {
            await clock.Started.Task.WaitAsync(token);
            while (session.RecordingStatus.Part != 2) await Task.Delay(5, token);
            session.ProtectRecordingClose();
            session.Disconnect();
            if (!session.AbandonCleanup()) throw new InvalidOperationException("Discard was not accepted.");
        }
        finally { clock.Continue.TrySetResult(); }
        try { await resume.WaitAsync(token); }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        await session.DisposeAsync().AsTask().WaitAsync(token);
        if (session.RecordingStatus.Disposition != RecordingDisposition.Incomplete ||
            !File.ReadAllBytes(raw).AsSpan().SequenceEqual("SAFE"u8))
            throw new InvalidOperationException("Discard let a pending writer replace a saved part.");
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task RejectedRecordingRemainsOwnedUntilClosedAsync(bool duringOpen)
    {
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = limit.Token;
        var clock = new PausedRecordingWriter(token);
        var rejected = new HeldRecordingFile(holdClose: true);
        var recording = new SessionRecording([RecordingFormat.Raw], duringOpen ? TimeProvider.System : clock,
            (part, _) =>
            {
                if (part == 1) return new HeldRecordingFile();
                if (duringOpen) clock.GetTimestamp();
                return rejected;
            });
        using var wire = new HeldWriteWire([]);
        var profile = ConnectionProfile.CreateTelnet("Release", "localhost", recordRaw: true);
        await using var session = new TerminalSession(wire, profile, recording, 100);
        await session.PauseRecordingAsync(token);
        clock.Hold = true;
        var resume = session.ResumeRecordingAsync(token);
        try
        {
            await clock.Started.Task.WaitAsync(token);
            if (!duringOpen)
                while (session.RecordingStatus.Part != 2) await Task.Delay(5, token);
            if (!session.RecordingReleasePending)
                throw new InvalidOperationException("File preparation was not counted as pending work.");
            var release = session.RecordingActualRelease;
            var eof = session.ProcessOutputAsync(token);
            while (!session.TransportStatus.ReceiveEnded) await Task.Delay(5, token);
            clock.Continue.TrySetResult();
            await rejected.CloseStarted.Task.WaitAsync(token);
            session.ProtectRecordingClose();
            session.Disconnect();
            var dispose = session.DisposeAsync().AsTask();
            if (session.RecordingStatus is not { Part: 1, Disposition: RecordingDisposition.Saved, ReleasePending: true } ||
                session.RecordingActualRelease.IsCompleted || release.IsCompleted || !session.AbandonCleanup())
                throw new InvalidOperationException("A rejected part lost its outstanding file release.");
            rejected.CompleteClose.SetException(new IOException("Rejected file close failed."));
            try
            {
                await resume.WaitAsync(token);
                throw new InvalidOperationException("A part was started after receive EOF.");
            }
            catch (RecordingReceiveEndedException) { }
            await Task.WhenAll(eof, dispose).WaitAsync(token);
            if (!release.IsCompleted || session.RecordingReleasePending)
                throw new InvalidOperationException("The closed writer still owns a file.");
            if (session.RecordingStatus is not { Part: 1, Disposition: RecordingDisposition.Saved } ||
                session.DrainRecordingNotices() is not [{ FailedPart: 2, Failure.Message: "Rejected file close failed." }] ||
                session.DrainRecordingNotices().Length != 0)
                throw new InvalidOperationException("Closing the rejected part must report its own failure exactly once.");
        }
        finally
        {
            clock.Continue.TrySetResult();
            rejected.CompleteClose.TrySetResult();
        }
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task PartialOpenCloseTimeoutAsync(bool protectClose = false)
    {
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = limit.Token;
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
        var clock = new RecordingClock();
        var raw = new HeldRecordingFile(holdClose: true);
        var recording = new SessionRecording([RecordingFormat.Raw, RecordingFormat.Text, RecordingFormat.Terminal],
            clock, (part, format) =>
            {
                if (part == 2 && format == RecordingFormat.Raw) return raw;
                if (part == 2 && format == RecordingFormat.Text) stop.Cancel();
                return new HeldRecordingFile();
            });
        using var wire = new HeldWriteWire([]);
        var profile = ConnectionProfile.CreateTelnet("Partial open", "localhost",
            recordRaw: true, recordText: true, recordTerminal: true);
        await using var session = new TerminalSession(wire, profile, recording, 100);
        await session.PauseRecordingAsync(token);
        try
        {
            var resume = session.ResumeRecordingAsync(stop.Token);
            await raw.CloseStarted.Task.WaitAsync(token);
            if (protectClose) session.ProtectRecordingClose();
            clock.ExpireIo();
            var notices = session.DrainRecordingNotices();
            if (!session.RecordingReleasePending || session.RecordingActualRelease.IsCompleted ||
                (protectClose ? notices.Length != 0 :
                    notices is not [{ FailedPart: 2, Failure.Kind: RecordingFailureKind.CloseTimeout }]))
                throw new InvalidOperationException("A partial open did not retain and report its stalled file close.");
            if (protectClose) raw.CompleteClose.SetResult();
            else raw.CompleteClose.SetException(new IOException("Late failure."));
            try
            {
                await resume.WaitAsync(token);
                throw new InvalidOperationException("The cancelled part started.");
            }
            catch (OperationCanceledException) when (stop.IsCancellationRequested && !token.IsCancellationRequested) { }
            await session.RecordingActualRelease.WaitAsync(token);
            if (session.RecordingReleasePending || session.DrainRecordingNotices().Length != 0 ||
                session.RecordingStatus is not { Part: 1, Disposition: RecordingDisposition.Saved })
                throw new InvalidOperationException("A late close exception replaced the original timeout or saved part.");
        }
        finally { raw.CompleteClose.TrySetResult(); }
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    internal static async Task RetryDuringRejectedRecordingReleaseAsync()
    {
        using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = limit.Token;
        var clock = new PausedRecordingWriter(token);
        var first = new HeldRecordingFile(holdFlush: true);
        var rejected = new HeldRecordingFile(holdClose: true);
        var recording = new SessionRecording([RecordingFormat.Raw], clock,
            (part, _) => part switch { 1 => first, 2 => rejected, _ => new HeldRecordingFile() });
        using var wire = new HeldWriteWire([65]);
        var profile = ConnectionProfile.CreateTelnet("Retry", "localhost", recordRaw: true);
        await using var session = new TerminalSession(wire, profile, recording, 100);
        var notice = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        session.RecordingNoticesChanged += () => notice.TrySetResult();
        first.CompleteFlush.SetException(new IOException("First flush failed."));
        await session.ProcessOutputAsync(token);
        var paused = await session.ChangeRecordingAsync(false, token);
        if (paused.Status is not { Part: 1, Disposition: RecordingDisposition.Incomplete, Failure.Message: "First flush failed." })
            throw new InvalidOperationException("The initial flush failure was not recorded.");
        await notice.Task.WaitAsync(token);
        await recording.ActualRelease.WaitAsync(token);
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
        clock.Hold = true;
        try
        {
            var resume = session.ChangeRecordingAsync(true, stop.Token);
            await clock.Started.Task.WaitAsync(token);
            while (session.RecordingStatus.Part != 2) await Task.Delay(5, token);
            stop.Cancel();
            try
            {
                await resume.WaitAsync(token);
                throw new InvalidOperationException("The second part started despite cancellation.");
            }
            catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
            var retry = session.ChangeRecordingAsync(true, token);
            clock.Continue.TrySetResult();
            await rejected.CloseStarted.Task.WaitAsync(token);
            clock.ExpireIo();
            rejected.CompleteClose.SetException(new IOException("Late close failure."));
            var outcome = await retry.WaitAsync(token);
            var notices = session.DrainRecordingNotices();
            if (outcome.Status is not { Part: 3, Disposition: RecordingDisposition.Active } ||
                !notices.Any(n => n is { FailedPart: 1, ResumedPart: 3 }) ||
                notices.Where(n => n.FailedPart == 2).ToArray() is not
                    [{ Failure.Message: "Recording file close timed out.", ResumedPart: null }])
                throw new InvalidOperationException("The rejected part replaced recovery history or lost its close timeout.");
        }
        finally
        {
            clock.Continue.TrySetResult();
            rejected.CompleteClose.TrySetResult();
        }
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    private abstract class PausedRecordingClock(CancellationToken token) : RecordingClock
    {
        internal volatile bool Hold;
        internal TaskCompletionSource Started { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Continue { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        protected void PauseOnce()
        {
            if (Hold && Started.TrySetResult()) Continue.Task.Wait(token);
        }
    }

    private sealed class PausedRecordingWriter(CancellationToken token) : PausedRecordingClock(token)
    {
        public override long GetTimestamp()
        {
            PauseOnce();
            return base.GetTimestamp();
        }
    }

    private sealed class PausedNameExpansion(CancellationToken token) : PausedRecordingClock(token)
    {
        public override DateTimeOffset GetUtcNow()
        {
            PauseOnce();
            return DateTimeOffset.UtcNow;
        }
    }

    private static void SharedChannelCreditRequiresCommitment()
    {
        var window = new SshChannelWindow(capacity: 16, maximumPacket: 4);
        window.Open(window: 7, packet: 3);
        var send = new SshSendProgress(10);
        foreach (int expected in new[] { 3, 3, 1, 0 })
        {
            int count = send.Reserve(window, window, 10, () => true, rekey: false);
            if (count != expected)
                throw new InvalidOperationException("Channel packet or send window was exceeded.");
            if (count == 0) break;
            send.Commit(count, () => { });
            send.Submitted();
        }
        send.Settle();
        if (send.Result != SshSendProgress.Outcome.Interrupted || send.State.DefiniteBytes != 7)
            throw new InvalidOperationException("The stopped send lost its submitted prefix.");
        for (int i = 0; i < 4; i++) window.AcceptReceive(4);
        int grant = window.Consume(4);
        if (grant != 4 || window.Consume(4) != 0)
            throw new InvalidOperationException("Receive grants were not coalesced.");
        try
        {
            window.AcceptReceive(1);
            throw new InvalidOperationException("Queued receive credit was exposed before commitment.");
        }
        catch (InvalidDataException) { }
        window.CommitGrant(grant);
        window.AcceptReceive(4);
        if (window.CompleteGrant() != 4)
            throw new InvalidOperationException("Consumption during an issued grant was lost.");
    }

    private static void VerifiedPublicationReconcilesTheOriginalOperation()
    {
        string directory = Path.Combine(Path.GetTempPath(), "TabTtyPublication-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(directory);
        try
        {
            string target = Path.Combine(directory, "profile.ttty");
            string preserved = target + ".bak";
            byte[] original = "editing basis"u8.ToArray();
            byte[] candidate = "verified candidate"u8.ToArray();
            byte[] digest = System.Security.Cryptography.SHA256.HashData(original);
            File.WriteAllBytes(target, original);
            int issued = 0;
            var result = VerifiedFilePublication.Publish(target, candidate, digest, preserved, 1024, default,
                issue: (source, installed, backup) =>
                {
                    issued++;
                    File.Replace(source, installed, backup);
                    File.Delete(backup!);
                    throw new IOException("Fixture lost access to preservation after replacement.");
                });
            if (result.Status != FilePublicationStatus.UnverifiedPreservation || result.Target != FileImageStatus.Candidate ||
                result.Preservation != FileImageStatus.Missing || result.OperationId == Guid.Empty)
                throw new InvalidOperationException("The publication did not distinguish installed bytes from verified preservation.");

            try
            {
                VerifiedFilePublication.Publish(target, original, System.Security.Cryptography.SHA256.HashData(candidate),
                    preserved, 1024, default);
                throw new InvalidOperationException("Ordinary publication bypassed unresolved preservation.");
            }
            catch (IOException) { }
            var pending = VerifiedFilePublication.Reconcile(target);
            if (pending?.OperationId != result.OperationId || pending.Status == FilePublicationStatus.Verified)
                throw new InvalidOperationException("Reconciliation changed or prematurely accepted the prior operation.");

            File.WriteAllBytes(preserved, original);
            bool adopted = false;
            var verified = VerifiedFilePublication.Reconcile(target, path =>
            {
                adopted = File.ReadAllBytes(path).AsSpan().SequenceEqual(candidate);
            }, result.OperationId);
            if (verified?.Status != FilePublicationStatus.Verified || !adopted || issued != 1 ||
                VerifiedFilePublication.IsUnresolved(target) ||
                !File.ReadAllBytes(preserved).AsSpan().SequenceEqual(original))
                throw new InvalidOperationException("Reconciliation did not adopt the exact verified image and original once.");
        }
        finally { Directory.Delete(directory, recursive: true); }
    }

    private static void DisplayRetainsWidthAndAdvancesPastOmittedScalars()
    {
        Verify("\u2764\uFE0F" + new string('\u0301', 254), "\uFE0EX", 2, "X");
        Verify("\u2764\uFE0F" + new string('\u0301', 253) + "\uFE0E", "X", 1, "X");
        Verify("\U0001F469" + new string('\u0301', 254) + "\u200D", "\U0001F4BB\U0001F600", 2, "\U0001F600");
        VerifyRetirement();

        static void Verify(string retained, string suffix, int width, string final)
        {
            var terminal = new TerminalOutput(columns: 16, retainedRowLimit: 100);
            try
            {
                byte[] stream = Encoding.UTF8.GetBytes(retained + suffix);
                for (int offset = 0; offset < stream.Length; offset += 7)
                    terminal.Receive(TerminalReceiveSource.Data, stream.AsSpan(offset, Math.Min(7, stream.Length - offset)));
                var cells = terminal.GetRows().GetCells(0).Span;
                if (cells.Length != 2 || cells[0].Text != retained || cells[0].Width != width ||
                    cells[1].Column != width || cells[1].Text != final)
                    throw new InvalidOperationException("An omitted scalar changed width or split the retained grapheme.");
            }
            finally { terminal.ReleaseNativeState(); }
        }

        static void VerifyRetirement()
        {
            string retained = "\u0915" + new string('\u093C', 255);
            var terminal = new TerminalOutput(columns: 8, retainedRowLimit: 100, screenRows: 2);
            try
            {
                terminal.Receive(TerminalReceiveSource.Data, Encoding.UTF8.GetBytes(retained + "\u094D\u0915X"));
                var before = terminal.GetRows();
                terminal.Resize(2, 2);
                var cells = terminal.GetRows().GetCells(0).Span;
                if (cells.Length != 2 || cells[0].Text != retained || cells[1].Text != "X")
                    throw new InvalidOperationException("Reflow split the retained Indic span.");
                terminal.Receive(TerminalReceiveSource.Data, Encoding.ASCII.GetBytes(string.Concat(
                    Enumerable.Repeat("\r\n1", 105))));
                if (terminal.GetRows().Any(row => row.Contains('\u0915')) || before.GetCells(0).Span[0].Text != retained)
                    throw new InvalidOperationException("Retirement retained an evicted span or changed an earlier snapshot.");
            }
            finally { terminal.ReleaseNativeState(); }
        }
    }

    private static void ExactEmojiWidthsSurviveEveryByteSplit()
    {
        (string Text, int Width)[] cases =
        [
            ("\u00A9", 1),
            ("\u00A9\uFE0F\u0301", 2),
            ("\u00A9\uFE0F\uFE0E", 1),
            ("\u00A9\uFE0F\uFE00", 1),
            ("\u2194\uFE0F", 2),
            ("#\u20E3", 2),
            ("#\uFE0F\u20E3", 2),
            ("#\u0301\uFE0F\u20E3", 1),
        ];
        foreach (var (text, width) in cases)
        {
            byte[] bytes = Encoding.UTF8.GetBytes(text + "x");
            for (int split = 0; split <= bytes.Length; split++)
            {
                var terminal = new TerminalOutput(columns: 8, retainedRowLimit: 100, screenRows: 2);
                try
                {
                    terminal.Receive(TerminalReceiveSource.Data, bytes.AsSpan(0, split));
                    terminal.Receive(TerminalReceiveSource.Data, bytes.AsSpan(split));
                    var cells = terminal.GetRows().GetCells(0).Span;
                    if (cells.Length != 2 || cells[0].Text != text || cells[0].Width != width ||
                        cells[1].Column != width || cells[1].Text != "x")
                        throw new InvalidOperationException($"Emoji width or segmentation changed for {text} at byte {split}.");
                }
                finally { terminal.ReleaseNativeState(); }
            }
        }
    }

    private static async Task DisconnectBetweenPasteChunksAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var token = deadline.Token;
        foreach (var bracket in new[] { false, true })
        {
            using var lifetime = CancellationTokenSource.CreateLinkedTokenSource(token);
            using var wire = new HeldWriteWire([]);
            wire.ReleaseWrite.SetResult();
            await using var session = new TerminalSession(wire, ConnectionProfile.CreateSerial("Paced", new("COM254")), null, 100);
            if (bracket) await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), token);
            using var paste = TerminalPaste.Create("XZ");
            var progress = new InlineProgress<int>(_ => { session.Disconnect(); lifetime.Cancel(); });
            using var target = await session.PreparePasteAsync(paste, 1500, 0, token, lifetime.Token, progress, Task.FromResult(true));
            try { await target.SendAsync(token); }
            catch (Exception error) when (error is OperationCanceledException or IOException && !token.IsCancellationRequested) { }
            if (target.Paste?.Range != TerminalSession.PasteRange.Prefix || target.DefinitePayloadBytes != 1 ||
                !wire.Written.ToArray().AsSpan().SequenceEqual(bracket ? "\u001b[200~X"u8 : "X"u8))
                throw new InvalidOperationException("The unsent suffix became uncertain while pacing a paste.");
            await session.DisposeAsync();
            await session.ReleaseRetainedOutputAsync();
        }
    }

    private static async Task BroadcastPasteReservesEveryStartBeforeSubmissionAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var firstWire = new HeldWriteWire("\u001b[?2004h"u8.ToArray());
        using var secondWire = new HeldWriteWire("\u001b[?2004h"u8.ToArray());
        var profile = ConnectionProfile.CreateTelnet("Input admission", "127.0.0.1", 23);
        await using var first = new TerminalSession(firstWire, profile, null, 100);
        await using var second = new TerminalSession(secondWire, profile, null, 100);
        await first.ReadOutputAsync(deadline.Token);
        await second.ReadOutputAsync(deadline.Token);
        var commit = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var paste = TerminalPaste.Create(new string('x', 1024 * 1024 + 1));
        using var a = await first.PreparePasteAsync(paste, 0, 0, deadline.Token, deadline.Token, null, commit.Task);
        using var b = await second.PreparePasteAsync(paste, 0, 0, deadline.Token, deadline.Token, null, commit.Task);
        Task<bool> sendingFirst = a.SendAsync(deadline.Token);
        try
        {
            if (!await a.PasteReady!.WaitAsync(deadline.Token) || firstWire.WriteStarted.Task.IsCompleted)
                throw new InvalidOperationException("The first target started before the second target armed.");
            Task<bool> sendingSecond = b.SendAsync(deadline.Token);
            if (!await b.PasteReady!.WaitAsync(deadline.Token) || secondWire.WriteStarted.Task.IsCompleted)
                throw new InvalidOperationException("The second target started before collective commitment.");
            commit.SetResult(true);
            firstWire.ReleaseWrite.SetResult();
            secondWire.ReleaseWrite.SetResult();
            if (!await sendingFirst.WaitAsync(deadline.Token) || !await sendingSecond.WaitAsync(deadline.Token))
                throw new InvalidOperationException("The collectively admitted paste was stopped.");
            var expected = "[200~" + paste.Text + "\u001b[201~";
            foreach (var wire in new[] { firstWire, secondWire })
            {
                byte[] received = wire.Written.ToArray();
                if (received.Length != expected.Length + 1 || received[0] != 0x1b ||
                    !received.AsSpan(1).SequenceEqual(Encoding.ASCII.GetBytes(expected)))
                    throw new InvalidOperationException("The target lost bytes or changed bracket framing above 1 MiB.");
            }
        }
        finally
        {
            commit.TrySetResult(false);
            firstWire.ReleaseWrite.TrySetResult();
            secondWire.ReleaseWrite.TrySetResult();
        }
    }

    private static async Task PasteDeliveryPreservesPreviewBoundariesAsync()
    {
        string text = new string('x', 1023) + "\r\ne" + new string('\u0301', 3000) + "😀";
        using var paste = TerminalPaste.Create(text);
        var paced = paste.GetChunks(characterDelay: 1, lineDelay: 2).ToArray();
        if (paced.Sum(chunk => chunk.CompletedGraphemes) != 1026 ||
            paced.Count(chunk => chunk.Delay == 1) != 1025 ||
            paced.Single(chunk => chunk.Delay == 3).Length != 2 ||
            paced.Any(chunk => chunk.CompletedGraphemes == 0 && chunk.Delay != 0))
            throw new InvalidOperationException("Paste pacing split CRLF or waited inside a continued grapheme.");

        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        foreach (int lineDelay in new[] { 0, 1 })
        {
            using var wire = new HeldWriteWire([]);
            wire.ReleaseWrite.SetResult();
            var profile = ConnectionProfile.CreateTelnet("Paste pages", "127.0.0.1");
            await using var session = new TerminalSession(wire, profile, null, 100);
            if (!await session.SendPasteAsync(paste, 0, lineDelay, cancellationToken: deadline.Token) ||
                !wire.Written.ToArray().AsSpan().SequenceEqual(Encoding.UTF8.GetBytes(text)))
                throw new InvalidOperationException("Paste delivery changed a continued grapheme or a CRLF.");
        }
    }

    private static async Task BoundedPasteAndReceiveHaveIndependentLifetimesAsync()
    {
        using (var vectors = TerminalPaste.Create("🇦🇧🇨क्‍क👩‍💻á\r\n"))
        {
            string[] exactUnits = ["🇦🇧", "🇨", "क्‍क", "👩‍💻", "á", "\r\n"];
            if (vectors.CharacterCount != exactUnits.Length || vectors.LineCount != 2 ||
                !vectors.GetChunks(1, 0).Select(chunk => vectors.Text.Substring(chunk.Offset, chunk.Length))
                    .SequenceEqual(exactUnits))
                throw new InvalidOperationException("Paste input changed RI, Indic, ZWJ, or combining boundaries.");
        }
        using (var empty = TerminalPaste.Create(""))
            if (empty.CharacterCount != 0 || empty.GetChunks(0, 0).Any())
                throw new InvalidOperationException("Empty paste reported outbound units.");
        try
        {
            using var malformed = TerminalPaste.Create(new string('X', 64 * 1024) + "\ud800");
            throw new InvalidOperationException("Paste accepted an unpaired surrogate at the final boundary.");
        }
        catch (ArgumentException) { }
        string text = "a" + new string('\u0301', 3000) + "\r\n\U0001F600";
        var paste = TerminalPaste.Create(text);
        if (paste.CharacterCount != 3 || paste.LineCount != 2 || !paste.RequiresConfirmation ||
            TerminalPaste.Create(new string('a', 512)).RequiresConfirmation)
            throw new InvalidOperationException("Native paste analysis did not preserve actual source boundaries.");
        var chunks = paste.GetChunks(characterDelay: 1, lineDelay: 2).ToArray();
        if (chunks[0].CompletedGraphemes != 0 || chunks[0].Delay != 0 ||
            chunks.Sum(chunk => chunk.CompletedGraphemes) != 3 ||
            chunks.Single(chunk => chunk.Delay == 3).Length != 2)
            throw new InvalidOperationException("Pacing advanced inside a grapheme or split CRLF.");

        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var stop = new CancellationTokenSource();
        using var wire = new HeldWriteWire("received"u8.ToArray());
        var profile = ConnectionProfile.CreateTelnet("Owned input fixture", "127.0.0.1", 23);
        await using var session = new TerminalSession(wire, profile, null, 100);

        Task<bool> sending = session.SendPasteAsync(paste, 0, 0, stop.Token, timeout.Token);
        try
        {
            await wire.WriteStarted.Task.WaitAsync(timeout.Token);
            var output = await session.ReadOutputAsync(timeout.Token);
            if (output is null || !output.Any(row => row.Contains("received", StringComparison.Ordinal)))
                throw new InvalidOperationException("A blocked write prevented ordered receive processing.");
            stop.Cancel();
        }
        finally { wire.ReleaseWrite.TrySetResult(); }

        if (await sending.WaitAsync(timeout.Token)) throw new InvalidOperationException("Stop did not end the paste.");
        byte[] exactPrefix = Encoding.UTF8.GetBytes(text.AsSpan(0, chunks[0].Length).ToString());
        if (!wire.Written.ToArray().AsSpan().SequenceEqual(exactPrefix))
            throw new InvalidOperationException("Stop repeated or split an already submitted UTF-8 chunk.");
    }

    private static async Task ReceiveConverterFailureOnlyEndsItsOwnSessionAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var failReceive = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var failedWire = new HeldWriteWire("ready\r\n"u8.ToArray(), nextInput: failReceive.Task);
        using var workingWire = new HeldWriteWire("other"u8.ToArray(), nextInput: Task.FromResult<byte[]>([0xA4, 0xA2]));
        var profile = ConnectionProfile.CreateSerial("ICU receive failure", new("COM254"), recordRaw: true);
        var untouched = ConnectionProfile.CreateSerial("Working ICU receive", new("COM253"), receiveEncoding: "euc-jp");
        var file = new HeldRecordingFile(holdFlush: true);
        file.CompleteFlush.SetResult();
        var part = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => file);
        await using var failed = new TerminalSession(failedWire, profile, part, 100);
        await using var working = new TerminalSession(workingWire, untouched, null, 100);
        try
        {
            if (!(await failed.ReadOutputAsync(token))!.Contains("ready") || !(await working.ReadOutputAsync(token))!.Contains("other"))
                throw new InvalidOperationException("The sessions did not receive their initial output.");

            failReceive.SetException(new ReceiveConverterInitializationException());
            try
            {
                await failed.ProcessOutputAsync(token);
                throw new InvalidOperationException("The ICU receive failure was not reported.");
            }
            catch (ReceiveConverterInitializationException) { }

            await failedWire.CloseStarted.Task.WaitAsync(token);
            await part.Incomplete.WaitAsync(token);
            if (await failed.ProcessOutputAsync(token) || !(await failed.GetOutputAsync(token)).Contains("ready") ||
                failed.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete, Failure.Message: ReceiveConverterInitializationException.Description })
                throw new InvalidOperationException("The failed session did not retain its output and incomplete capture status.");
            if (!(await working.ReadOutputAsync(token))!.Contains("otherあ") || workingWire.CloseCalls != 0)
                throw new InvalidOperationException("The other session stopped receiving after the ICU failure.");
        }
        finally
        {
            await failed.ReleaseRetainedOutputAsync();
            await working.ReleaseRetainedOutputAsync();
        }
    }

    private static async Task ReceiveConverterFailureDoesNotRelabelPausedPartAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var failReceive = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var wire = new HeldWriteWire("ready"u8.ToArray(), nextInput: failReceive.Task);
        var profile = ConnectionProfile.CreateSerial("JIS receive after pause", new("COM254"),
            recordRaw: true, recordTerminal: true, receiveEncoding: "jis");
        var raw = new HeldRecordingFile(holdFlush: true);
        var terminal = new HeldRecordingFile(holdFlush: true);
        raw.CompleteFlush.SetResult();
        terminal.CompleteFlush.SetResult();
        var part = new SessionRecording([RecordingFormat.Raw, RecordingFormat.Terminal], TimeProvider.System,
            format => format == RecordingFormat.Raw ? raw : terminal);
        await using var session = new TerminalSession(wire, profile, part, 100);
        try
        {
            await session.ReadOutputAsync(token);
            await session.PauseRecordingAsync(token);
            var saved = session.RecordingStatus;
            var rawBytes = raw.Bytes.ToArray();
            var terminalBytes = terminal.Bytes.ToArray();
            if (saved is not { Part: 1, Disposition: RecordingDisposition.Saved, Failure: null, ReleasePending: false } ||
                !rawBytes.AsSpan().SequenceEqual("ready"u8) || !terminalBytes.AsSpan().SequenceEqual(Encoding.Unicode.GetBytes("ready")))
                throw new InvalidOperationException("Pause did not save the initial recording part.");

            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b$B$"u8.ToArray(), token);
            failReceive.SetException(new ReceiveConverterInitializationException());
            try
            {
                await session.ProcessOutputAsync(token);
                throw new InvalidOperationException("The session did not propagate the converter failure.");
            }
            catch (ReceiveConverterInitializationException) { }

            await session.DisposeAsync().AsTask().WaitAsync(token);
            if (session.RecordingStatus != saved || !rawBytes.AsSpan().SequenceEqual(raw.Bytes.ToArray()) ||
                !terminalBytes.AsSpan().SequenceEqual(terminal.Bytes.ToArray()) || !(await session.GetOutputAsync(token)).Contains("ready"))
                throw new InvalidOperationException($"The converter failure changed the saved part to {session.RecordingStatus}.");
        }
        finally { await session.ReleaseRetainedOutputAsync(); }
    }

    private static async Task ReceiveConverterFailureDuringSshDrainMarksCaptureIncompleteAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var profile = ConnectionProfile.CreateSsh("SSH drain", "localhost", "fixture",
            recordRaw: true, receiveEncoding: "euc-jp", recordTerminal: true);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true), (_, _) => Task.FromResult<VaultSecret?>(null));
        using var socket = new TcpClient();
        using var packets = new MemoryStream();
        using var wire = new SshSessionWire(socket, packets, SshDestination.Parse("localhost", 22), profile, interaction);
        var raw = new HeldRecordingFile(holdFlush: true);
        var terminal = new HeldRecordingFile(holdFlush: true);
        raw.CompleteFlush.SetResult();
        terminal.CompleteFlush.SetResult();
        var recording = new SessionRecording([RecordingFormat.Raw, RecordingFormat.Terminal], TimeProvider.System,
            format => format == RecordingFormat.Raw ? raw : terminal);
        var session = new TerminalSession(wire, profile, recording, 100);
        try
        {
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "ready"u8.ToArray(), token);
            wire.CommitTerminalOpen();
            using var confirmation = new SshWriter();
            confirmation.Byte(91);
            foreach (uint field in new uint[] { 0, 1, 512 * 1024, 32768 }) confirmation.Number(field);
            await wire.ProcessAsync(confirmation.Memory.ToArray(), token);
            // Inject the terminal failure during the disconnect-owned receive callback.
            session.Bell += () => throw new ReceiveConverterInitializationException();
            using var data = new SshWriter();
            data.Byte(94); // SSH_MSG_CHANNEL_DATA
            data.Number(0);
            data.String([7]);
            await wire.ProcessAsync(data.Memory.ToArray(), token);
            using var stderr = new SshWriter();
            stderr.Byte(95); // SSH_MSG_CHANNEL_EXTENDED_DATA
            stderr.Number(0);
            stderr.Number(1);
            stderr.String([0xa4, 0xa2]);
            await wire.ProcessAsync(stderr.Memory.ToArray(), token);
            await wire.ProcessAsync([96, 0, 0, 0, 0], token); // SSH_MSG_CHANNEL_EOF
            wire.Dispose();
            try
            {
                await session.DisposeAsync().AsTask().WaitAsync(token);
                throw new InvalidOperationException("SSH drain did not report the converter failure.");
            }
            catch (ReceiveConverterInitializationException) { }

            if (session.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete,
                Failure.Message: ReceiveConverterInitializationException.Description, ReleasePending: false })
                throw new InvalidOperationException($"SSH drain left the recording {session.RecordingStatus}.");
            if (!(await session.GetOutputAsync(token)).Contains("ready") ||
                terminal.Bytes.ToArray().Length != 0 ||
                !raw.Bytes.ToArray().AsSpan().SequenceEqual("ready\a"u8))
                throw new InvalidOperationException("SSH drain changed the retained output or consumed data after the failure.");
        }
        finally { await session.ReleaseRetainedOutputAsync(); }
    }

    private static async Task RecordingOwnershipSurvivesObserverAndWriteFailureAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var observation = new CancellationTokenSource();
        using var wire = new HeldWriteWire("raw line\r\n"u8.ToArray());
        var clock = new RecordingClock();
        var file = new HeldRecordingFile();
        var profile = ConnectionProfile.CreateTelnet("Recording failure", "127.0.0.1", 23, recordRaw: true);
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => file);
        await using var session = new TerminalSession(wire, profile, part, 100);

        await session.ReadOutputAsync(deadline.Token);
        Task pause = session.PauseRecordingAsync(observation.Token);
        try
        {
            await file.WriteStarted.Task.WaitAsync(deadline.Token);
            observation.Cancel();
            try
            {
                await pause.WaitAsync(deadline.Token);
                throw new InvalidOperationException("Cancellation did not stop observation.");
            }
            catch (OperationCanceledException) when (observation.IsCancellationRequested) { }

            clock.ExpireIo();
            await part.Incomplete.WaitAsync(deadline.Token);
            if (session.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete, ReleasePending: true })
                throw new InvalidOperationException("The write timed out before release of its issued buffers.");
            try
            {
                await session.RetryRecordingAsync(deadline.Token);
                throw new InvalidOperationException("Retry did not respect the old part's retained files.");
            }
            catch (IOException) { }
        }
        finally { file.CompleteWrite.TrySetResult(); }

        await session.RecordingActualRelease.WaitAsync(deadline.Token);
        if (session.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete, ReleasePending: false } ||
            file.WriteCalls != 1 || file.FlushCalls != 0 || !file.Closed ||
            !file.Bytes.ToArray().AsSpan().SequenceEqual("raw"u8))
            throw new InvalidOperationException("A late partial write changed the saved outcome or was replayed.");
    }

    private static async Task ProtectedCloseRetainsPendingRecordingAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var wire = new HeldWriteWire("raw line\r\n"u8.ToArray());
        var clock = new RecordingClock();
        var file = new HeldRecordingFile(holdFlush: true);
        var profile = ConnectionProfile.CreateTelnet("Protected recording", "127.0.0.1", 23, recordRaw: true);
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => file);
        await using var session = new TerminalSession(wire, profile, part, 100);

        await session.ReadOutputAsync(deadline.Token);
        session.ProtectRecordingClose();
        Task close = session.DisposeAsync().AsTask();
        try
        {
            await file.FlushStarted.Task.WaitAsync(deadline.Token);
            clock.ExpireIo();
            if (close.IsCompleted || part.Incomplete.IsCompleted || !session.RecordingStatus.ReleasePending)
                throw new InvalidOperationException("The protected flush was automatically abandoned.");
            if (!session.AbandonCleanup() || close.IsCompleted)
                throw new InvalidOperationException("Explicit loss released ownership before the issued flush returned.");
        }
        finally { file.CompleteFlush.TrySetResult(); }
        await close.WaitAsync(deadline.Token);
        if (session.RecordingStatus is not { Disposition: RecordingDisposition.Incomplete, ReleasePending: false } ||
            !file.Closed || file.FlushCalls != 1 || !file.Bytes.ToArray().AsSpan().SequenceEqual("raw line\r\n"u8))
            throw new InvalidOperationException("A late flush replaced an incomplete result or lost issued data.");
    }

    private static async Task CompletedRecordingDoesNotWaitForTransportReleaseAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        using var wire = new HeldWriteWire("recorded\r"u8.ToArray(), holdClose: true);
        var file = new HeldRecordingFile(holdFlush: true);
        var profile = ConnectionProfile.CreateTelnet("Transport release", "127.0.0.1", 23, recordRaw: true);
        var part = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => file);
        await using var session = new TerminalSession(wire, profile, part, 100);
        await session.ReadOutputAsync(deadline.Token);
        session.ProtectRecordingClose();
        Task close = session.DisposeAsync().AsTask();
        try
        {
            await file.FlushStarted.Task.WaitAsync(deadline.Token);
            file.CompleteFlush.SetResult();
            await session.RecordingActualRelease.WaitAsync(deadline.Token);
            if (close.IsCompleted || session.TransportActualRelease.IsCompleted ||
                session.TransportStatus is not { ReleasePending: true, ReceiveEnded: true } ||
                session.RecordingReleasePending || session.AbandonCleanup() ||
                session.RecordingStatus.Disposition != RecordingDisposition.Saved ||
                !file.Bytes.ToArray().AsSpan().SequenceEqual("recorded\r"u8))
                throw new InvalidOperationException("Recording and transport release did not settle independently.");
        }
        finally
        {
            file.CompleteFlush.TrySetResult();
            wire.ReleaseClose.TrySetResult();
        }
        await close.WaitAsync(deadline.Token);
    }

    private static async Task PreparedPasteRetainsSourceAndCapacityUntilSendReturnsAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        using var wire = new HeldWriteWire("ready"u8.ToArray());
        var profile = ConnectionProfile.CreateTelnet("Paste capacity", "127.0.0.1");
        await using var session = new TerminalSession(wire, profile, null, 100);
        await session.ReadOutputAsync(deadline.Token);
        using var pressure = await session.PrepareInputAsync(
            new TerminalInput(TerminalInputKind.Text, new string('p', 31 * 16 * 1024)), null, deadline.Token);
        using var paste = TerminalPaste.Create("kept");
        using var another = TerminalPaste.Create("next");
        using var prepared = await session.PreparePasteAsync(paste, 0, 0, deadline.Token, deadline.Token, null,
            Task.FromResult(true));
        paste.Dispose();
        Task<bool> sending = prepared.SendAsync(deadline.Token);
        try
        {
            await wire.WriteStarted.Task.WaitAsync(deadline.Token);
            prepared.Dispose();
            using (paste.HoldSource())
            {
                try
                {
                    await session.ValidatePasteAsync(another, deadline.Token);
                    throw new InvalidOperationException("Disposing an observer returned capacity before its write completed.");
                }
                catch (ResourceLimitException) { }
            }
        }
        finally { wire.ReleaseWrite.TrySetResult(); }
        if (!await sending || !wire.Written.ToArray().AsSpan().SequenceEqual("kept"u8))
            throw new InvalidOperationException("Early observer disposal changed the actual submitted bytes.");
        await session.ValidatePasteAsync(another, deadline.Token);
        try
        {
            using var leaked = paste.HoldSource();
            throw new InvalidOperationException("The finished paste retained its source.");
        }
        catch (ObjectDisposedException) { }
    }

    private static async Task ReservedPasteEchoSurvivesPressureThenEnforcesLaterAdmissionAsync()
    {
        const int capacity = 8 * 1024 * 1024;
        var quota = new ResourceQuota(capacity, collectOnPressure: false);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var keepReceiving = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var wire = new HeldWriteWire("ready"u8.ToArray(), nextInput: keepReceiving.Task);
        using var otherWire = new HeldWriteWire("other"u8.ToArray());
        var profile = ConnectionProfile.CreateSerial("Echo capacity", new("COM254"), localEcho: true);
        await using var session = new TerminalSession(wire, profile, null, 100, terminalState: quota);
        await using var other = new TerminalSession(otherWire,
            ConnectionProfile.CreateSerial("Independent", new("COM253")), null, 100);
        await session.ReadOutputAsync(deadline.Token);
        await other.ReadOutputAsync(deadline.Token);
        wire.ReleaseWrite.SetResult();
        otherWire.ReleaseWrite.SetResult();
        using var pressure = quota.Reserve(0);
        using var paste = TerminalPaste.Create("A😀Z");
        var commit = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var progress = new InlineProgress<int>(sent =>
        {
            if (sent != 1) throw new InvalidOperationException("A later echo bypassed terminal-state admission.");
            pressure.Add(capacity - quota.Used);
        });
        using var prepared = await session.PreparePasteAsync(paste, 1, 0, deadline.Token, deadline.Token, progress, commit.Task);
        long echoed = Interlocked.Read(ref NativeTerminalCoreDiagnostics.EchoBytes);
        var send = prepared.SendAsync(deadline.Token);
        try
        {
            if (!await prepared.PasteReady!.WaitAsync(deadline.Token))
                throw new InvalidOperationException("The first local echo was not reserved.");
            pressure.Add(capacity - quota.Used);
            commit.SetResult(true);
            try
            {
                await send;
                throw new InvalidOperationException("Later local echo used unavailable terminal-state capacity.");
            }
            catch (ResourceLimitException) { }
            if (!wire.Written.ToArray().AsSpan().SequenceEqual("A😀"u8) ||
                Interlocked.Read(ref NativeTerminalCoreDiagnostics.EchoBytes) - echoed != 1)
                throw new InvalidOperationException("The first echo was double-charged or the unsent suffix was sent.");
            await other.DeliverInputAsync(new(TerminalInputKind.Text, "alive"), deadline.Token);
            if (!otherWire.Written.ToArray().AsSpan().SequenceEqual("alive"u8))
                throw new InvalidOperationException("Echo capacity pressure affected an independent session.");
        }
        finally { commit.TrySetResult(false); }
    }

    private sealed class InlineProgress<T>(Action<T> report) : IProgress<T>
    {
        public void Report(T value) => report(value);
    }

    private static async Task PasteAdmissionRejectsChangedTerminalModeAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var switched = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var wire = new HeldWriteWire("ready"u8.ToArray(), nextInput: switched.Task);
        var profile = ConnectionProfile.CreateSerial("Paste mode", new("COM254"));
        await using var session = new TerminalSession(wire, profile, null, 100);
        await session.ReadOutputAsync(deadline.Token);
        using var paste = TerminalPaste.Create("refused");
        var commit = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var prepared = await session.PreparePasteAsync(paste, 0, 0, deadline.Token, deadline.Token, null, commit.Task);
        var send = prepared.SendAsync(deadline.Token);
        try
        {
            if (!await prepared.PasteReady!.WaitAsync(deadline.Token) || !prepared.CanCommitPaste)
                throw new InvalidOperationException("The unchanged target did not finish paste admission.");
            switched.SetResult("\u001b[?2004h"u8.ToArray());
            await session.ReadOutputAsync(deadline.Token);
            if (prepared.CanCommitPaste)
                throw new InvalidOperationException("A terminal mode change left an old paste admission valid.");
        }
        finally
        {
            commit.TrySetResult(false);
            wire.ReleaseWrite.TrySetResult();
        }
        if (await send || wire.Written.ToArray().Length != 0)
            throw new InvalidOperationException("A stale paste sent its bracket or input before commitment.");
    }

    private static async Task RecordingCloseFailureKeepsTheGroupOwnedAsync(bool timeOut)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        using var observer = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
        var nextInput = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var wire = new HeldWriteWire("old"u8.ToArray(), nextInput: nextInput.Task);
        var raw = new HeldRecordingFile(holdFlush: true, holdClose: true);
        var text = new HeldRecordingFile(holdFlush: true, holdClose: true);
        var nextRaw = new HeldRecordingFile(holdFlush: true);
        var nextText = new HeldRecordingFile(holdFlush: true);
        foreach (var file in new[] { raw, text, nextRaw, nextText }) file.CompleteFlush.SetResult();
        var clock = new RecordingClock();
        var part = new SessionRecording([RecordingFormat.Raw, RecordingFormat.Text], clock,
            (number, format) => (number, format) switch
            {
                (1, RecordingFormat.Raw) => raw,
                (1, RecordingFormat.Text) => text,
                (2, RecordingFormat.Raw) => nextRaw,
                (2, RecordingFormat.Text) => nextText,
                _ => throw new InvalidOperationException("Unexpected recording part or format."),
            });
        var profile = ConnectionProfile.CreateSsh("Held recording close", "127.0.0.1", "fixture",
            recordRaw: true, recordText: true);
        await using var session = new TerminalSession(wire, profile, part, 100);
        try
        {
            await session.ReadOutputAsync(deadline.Token);
            var abandonedObserver = session.ChangeRecordingAsync(resume: false, observer.Token);
            await raw.CloseStarted.Task.WaitAsync(deadline.Token);
            if (abandonedObserver.IsCompleted || !session.RecordingReleasePending)
                throw new InvalidOperationException("The recording reported a save before file close returned.");
            observer.Cancel();
            try
            {
                await abandonedObserver;
                throw new InvalidOperationException("The recording observer did not stop.");
            }
            catch (OperationCanceledException) when (observer.IsCancellationRequested) { }

            wire.ReleaseWrite.SetResult();
            await session.DeliverInputAsync(new(TerminalInputKind.Text, "terminal remains active"), deadline.Token);
            var pause = session.ChangeRecordingAsync(resume: false, deadline.Token);
            if (timeOut)
            {
                clock.ExpireIo();
                if (raw.Closed || text.CloseStarted.Task.IsCompleted)
                    throw new InvalidOperationException("A close timeout released the issued handle.");
            }
            else
            {
                raw.CompleteClose.SetException(new IOException("Controlled late file close failure."));
                await text.CloseStarted.Task.WaitAsync(deadline.Token);
            }
            if ((await pause).Status is not { Disposition: RecordingDisposition.Incomplete, ReleasePending: true })
                throw new InvalidOperationException("A failed close with another file held did not report incomplete work.");
            try
            {
                await session.RetryRecordingAsync(deadline.Token);
                throw new InvalidOperationException("Retry acquired files before the failed part released its group.");
            }
            catch (RecordingOperationException error) when (error.Failure.Kind == RecordingFailureKind.FilesInUse) { }

            raw.CompleteClose.TrySetResult();
            text.CompleteClose.SetResult();
            await part.ActualRelease.WaitAsync(deadline.Token);
            await session.RetryRecordingAsync(deadline.Token);
            if (session.RecordingStatus is not
                { Disposition: RecordingDisposition.Active, Part: 2 })
                throw new InvalidOperationException("Retry did not start a new recording part after actual release.");
            // The new part starts at its first eligible received byte.
            nextInput.SetResult(" mixed\r\nnew"u8.ToArray());
            await session.ReadOutputAsync(deadline.Token);
            await session.PauseRecordingAsync(deadline.Token);
            if (!raw.Bytes.ToArray().AsSpan().SequenceEqual("old"u8) ||
                !text.Bytes.ToArray().AsSpan().SequenceEqual(Encoding.Unicode.GetBytes("old")) ||
                !nextRaw.Bytes.ToArray().AsSpan().SequenceEqual(" mixed\r\nnew"u8) ||
                !nextText.Bytes.ToArray().AsSpan().SequenceEqual(Encoding.Unicode.GetBytes(" mixed\r\nnew")) ||
                !wire.Written.ToArray().AsSpan().SequenceEqual("terminal remains active"u8))
                throw new InvalidOperationException($"The recording retry mixed intervals or affected terminal input: " +
                    $"old Raw={Convert.ToHexString(raw.Bytes.ToArray())}, old Text={Convert.ToHexString(text.Bytes.ToArray())}, " +
                    $"new Raw={Convert.ToHexString(nextRaw.Bytes.ToArray())}, new Text={Convert.ToHexString(nextText.Bytes.ToArray())}, " +
                    $"sent={Convert.ToHexString(wire.Written.ToArray())}.");
        }
        finally
        {
            wire.ReleaseWrite.TrySetResult();
            raw.CompleteClose.TrySetResult();
            text.CompleteClose.TrySetResult();
        }
    }

    internal sealed class HeldRecordingFile(bool holdFlush = false, bool holdClose = false, bool holdWrite = false) : IRecordingFile
    {
        public TaskCompletionSource WriteStarted { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource FlushStarted { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource CompleteWrite { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource CompleteFlush { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource CloseStarted { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource CompleteClose { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public MemoryStream Bytes { get; } = new();
        public int WriteCalls { get; private set; }
        public int FlushCalls { get; private set; }
        public bool Closed { get; private set; }

        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token) =>
            write.Submit(async () =>
            {
                WriteCalls++;
                WriteStarted.TrySetResult();
                if (holdWrite) await CompleteWrite.Task;
                if (!holdFlush)
                {
                    await CompleteWrite.Task;
                    Bytes.Write(payload.Span[..3]);
                    throw new IOException("Fixture partial write.");
                }
                Bytes.Write(payload.Span);
            });

        public async ValueTask FlushAsync(CancellationToken token)
        {
            FlushCalls++;
            FlushStarted.TrySetResult();
            if (holdFlush) await CompleteFlush.Task;
        }

        public async ValueTask DisposeAsync()
        {
            CloseStarted.TrySetResult();
            try { if (holdClose) await CompleteClose.Task; }
            finally
            {
                Closed = true;
                Bytes.Dispose();
            }
        }
    }

    private class RecordingClock : TimeProvider
    {
        private readonly System.Collections.Concurrent.ConcurrentQueue<Action> pending = new();
        internal TaskCompletionSource Armed { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);

        public override ITimer CreateTimer(TimerCallback callback, object? state, TimeSpan dueTime, TimeSpan period)
        {
            if (dueTime == TimeSpan.FromSeconds(10))
            {
                var timer = new InactiveTimer();
                pending.Enqueue(() => { if (!timer.Disposed) callback(state); });
                Armed.TrySetResult();
                return timer;
            }
            return System.CreateTimer(callback, state, dueTime, period);
        }

        public void ExpireIo()
        {
            while (pending.TryDequeue(out var fire)) fire();
        }

        private sealed class InactiveTimer : ITimer
        {
            public bool Disposed { get; private set; }
            public bool Change(TimeSpan dueTime, TimeSpan period) => !Disposed;
            public void Dispose() => Disposed = true;
            public ValueTask DisposeAsync()
            {
                Dispose();
                return ValueTask.CompletedTask;
            }
        }
    }

    private sealed class HeldWriteWire(byte[] payload, bool holdClose = false, bool failReadAfterPayload = false,
        Task<byte[]>? nextInput = null) : ISessionWire
    {
        public TaskCompletionSource WriteStarted { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource ReleaseWrite { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource ReleaseClose { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public TaskCompletionSource CloseStarted { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public MemoryStream Written { get; } = new();
        public bool FailWrites { get; set; }
        public int CloseCalls { get; private set; }
        private bool received;

        public async ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken)
        {
            cancellationToken.ThrowIfCancellationRequested();
            if (received)
            {
                if (failReadAfterPayload) throw new IOException("COM receive overrun. Some input was lost.");
                if (nextInput is null) return 0;
                byte[] following = await nextInput.WaitAsync(cancellationToken);
                nextInput = null;
                following.AsSpan().CopyTo(buffer.Span);
                return following.Length;
            }
            received = true;
            payload.AsSpan().CopyTo(buffer.Span);
            return payload.Length;
        }

        public async ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken)
        {
            WriteStarted.TrySetResult();
            await ReleaseWrite.Task.WaitAsync(cancellationToken);
            if (FailWrites) throw new IOException("Controlled wire write failure.");
            await Written.WriteAsync(buffer, cancellationToken);
        }

        public async ValueTask CloseAsync()
        {
            CloseCalls++;
            CloseStarted.TrySetResult();
            if (holdClose) await ReleaseClose.Task;
            Dispose();
        }

        public void Dispose()
        {
            ReleaseClose.TrySetResult();
            ReleaseWrite.TrySetResult();
            Written.Dispose();
        }
    }
}
