using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using TabTty.Core;

try
{
    if (args is ["--macro-receive"]) { await MacroReceiveContracts.RunAsync(); return 0; }
    if (args is ["--ssh-transport"])
    {
        CheckSshChannelLayout();
        CheckSshAuthenticationLayout();
        await SshIdentificationBeforeKeyExchange();
        Console.WriteLine("PASS SSH identification before KEXINIT");
        await InvalidHostSignatureEndsBeforeApproval(omitSignature: true);
        Console.WriteLine("PASS Missing SSH exchange signature classified before approval");
        await InvalidHostSignatureEndsBeforeApproval(omitSignature: false);
        Console.WriteLine("PASS Invalid SSH exchange signature rejected before trust or credentials");
        await SshPacketsAuthenticateBeforeReleasingPayload();
        await MaximumPacketsDuringRekey();
        await SshCredentialPacketsUseCoarseLengthBuckets();
        Console.WriteLine("PASS SSH packet protection and credential padding");
        SftpReplyTests.Run();
        await SshChannelRoutingTests.RunAsync();
        Console.WriteLine("PASS Fragmented SFTP replies and SSH channel isolation after reopen");
        return 0;
    }
    if (args is ["--ssh-signing-failure", var signPort])
    {
        try
        {
            await SshPublicKeySignatureIsVerifiedByThePeer(int.Parse(signPort));
            throw new InvalidOperationException("SSH opened a shell despite the injected signing failure.");
        }
        catch (CryptographicException error) when (error.Message == "OpenSSL SSH cryptographic operation failed.")
        {
            Console.WriteLine("PASS SSH signing failure ended authentication");
            return 0;
        }
    }
    if (args is ["--ssh-directional-eof", var eofPort])
    {
        await ArchitectureOwnershipContracts.SshEofFlushesWhileReverseInputRemainsAvailableAsync(int.Parse(eofPort));
        Console.WriteLine("PASS directional EOF, recording drain and reverse input");
        return 0;
    }
    if (args is ["--ssh-send-progress", var progressPort])
    {
        await ArchitectureOwnershipContracts.SshTerminalAndSftpRetainCommittedPacketsAsync(int.Parse(progressPort));
        Console.WriteLine("PASS SSH send progress against independent peer");
        return 0;
    }
    if (args is ["--sftp-names", var namesPort])
    {
        await SftpNameTests.RunAsync(int.Parse(namesPort));
        return 0;
    }
    if (args is ["--ssh-session-contracts", var sessionPort])
    {
        int ssh = int.Parse(sessionPort);
        await FailedChannelStartup(ssh, "tabtty-short-confirm", SessionProtocolError.SshChannelFrame);
        await FailedChannelStartup(ssh, "tabtty-short-global", SessionProtocolError.SshControlMessage);
        await FailedChannelStartup(ssh, "tabtty-refuse-open", SessionProtocolError.SshStartupRefused);
        await IndependentOpenDuringStartup(ssh);
        await ArchitectureOwnershipContracts.SshStartupReplyWaitsForReceiveCreditAsync(ssh);
        Console.WriteLine("PASS SSH startup replies allow receive credit and precede keys");
        await ArchitectureOwnershipContracts.SshReplyTimeoutSurvivesChannelCloseAsync(ssh);
        Console.WriteLine("PASS SSH reply timeout survives channel close");
        await ArchitectureOwnershipContracts.SshFailedReceiveGrantEndsSessionAsync(ssh);
        Console.WriteLine("PASS SSH receive grant failure ends the session with an error");
        await ArchitectureOwnershipContracts.SshStartupRetainsAdmittedBatchesAsync(ssh, cancel: false);
        Console.WriteLine("PASS SSH partial batch history after reply exhaustion");
        await ArchitectureOwnershipContracts.SshStartupRetainsAdmittedBatchesAsync(ssh, cancel: true);
        Console.WriteLine("PASS SSH post-shell history during cancelled measurement");
        await ArchitectureOwnershipContracts.SshStartupDeliversOnlyPriorOutputAsync(ssh);
        Console.WriteLine("PASS SSH initial grid, prior delivery and post-shell output");
        await ArchitectureOwnershipContracts.SshStartupFailurePreservesOriginalRecordingAsync(ssh);
        Console.WriteLine("PASS SSH startup refusal and cancellation retain tab history and recordings");
        await PasswordAfterAnotherFactor(ssh, expired: true);
        await PasswordAfterAnotherFactor(ssh, expired: false);
        await PublicKeyAfterPasswordFactor(ssh);
        await DisconnectDuringPrompt(ssh, "password");
        await ArchitectureOwnershipContracts.SshTinyAlternatingPayloadPreservesOrderAsync(ssh);
        await RemoteExitInformationPreservesOutput(ssh);
        await SshPasswordSessionPreservesChannelBytes(ssh);
        await SshPublicKeySignatureIsVerifiedByThePeer(ssh);
        await SshKeyboardInteractiveUsesEachChallenge(ssh);
        await SshPublicKeySignatureIsVerifiedByThePeer(ssh, secondFactor: true);
        await SshPublicKeySignatureIsVerifiedByThePeer(ssh, secondFactor: true, cancelFactor: true);
        await SftpUsesTheSameSshConnectionWithoutRecordingFileData(ssh);
        Console.WriteLine("PASS SSH password, public key, interactive, partial success, cancelled factor and concurrent SFTP");
        return 0;
    }
    if (args is [var trial, var rekeyPort] && trial.StartsWith("--ssh-rekey-", StringComparison.Ordinal))
    {
        int trialPort = int.Parse(rekeyPort);
        await (trial switch
        {
            "--ssh-rekey-initial" or "--ssh-rekey-stalled" => RekeyDuringHostDecision(trialPort),
            "--ssh-rekey-cancel" => CancelPasswordDuringRekey(trialPort),
            "--ssh-rekey-disconnect" => DisconnectAtRekeyAfterShell(trialPort),
            "--ssh-rekey-open-history" => PreserveApprovedOutputAcrossRekeys(trialPort, duringOpen: true),
            "--ssh-rekey-open-close" => EndStartupDecision(trialPort, channelClosed: true, duringOpen: true),
            "--ssh-rekey-history" => PreserveApprovedOutputAcrossRekeys(trialPort),
            "--ssh-rekey-close" => EndStartupDecision(trialPort, channelClosed: true),
            "--ssh-rekey-reject" => EndStartupDecision(trialPort, channelClosed: false),
            "--ssh-rekey-service" => ApproveRotatedKey(trialPort, "tabtty-rekey-service"),
            "--ssh-rekey-pty" => ApproveRotatedKey(trialPort, "tabtty-rekey-pty"),
            "--ssh-rekey-shell" => ApproveRotatedKey(trialPort, "tabtty-rekey-shell"),
            "--ssh-rekey-auth" => ApproveRotatedKey(trialPort, "tabtty-rekey-auth"),
            _ => throw new ArgumentException("Unknown rekey scenario.")
        });
        return 0;
    }
    if (args is ["--ssh-prompt-disconnect", var disconnectPort])
    {
        await DisconnectDuringPrompt(int.Parse(disconnectPort), "host");
        await DisconnectDuringPrompt(int.Parse(disconnectPort), "vault");
        return 0;
    }
    if (args is ["--ssh-trust-cancel", var trustPort])
    {
        await CancelledHostDecisionEndsTheAttempt(int.Parse(trustPort));
        Console.WriteLine("PASS CancelledHostDecisionEndsTheAttempt");
        return 0;
    }
    if (args is ["--ssh-prompt-cancel", var promptPort, var method])
    {
        await CancelledCredentialPromptReleasesLateAnswers(int.Parse(promptPort), method);
        Console.WriteLine($"PASS cancelled {method} prompt and late answer cleanup");
        return 0;
    }
    if (args is ["--serial-session"])
    {
        await ArchitectureOwnershipContracts.InterruptedSerialKeyBlocksContinuationAsync();
        await ArchitectureOwnershipContracts.SerialReceiveFailurePreservesAcceptedOutputAsync();
        await SerialPendingIo.ReadWithFailedStatusAsync();
        await SerialPendingIo.ReadWithFailedStatusAsync(closePeer: true);
        await SerialPendingIo.ReplyAndPasteAfterBreakAsync();
        await SerialPendingIo.BreakKeepsConfirmedBroadcastPrefixAsync();
        await SerialPendingIo.BreakAtTextBoundaryAsync();
        await SerialPendingIo.StopWithFailedResetAsync();
        await SerialPendingIo.StopDuringFirstWriteAsync(asciiOnly: true);
        await SerialPendingIo.StopDuringFirstWriteAsync(asciiOnly: false);
        await SerialPendingIo.EchoBeforeFollowingWriteAsync(paste: false);
        await SerialPendingIo.EchoBeforeFollowingWriteAsync(paste: true);
        await SerialPendingIo.RejectControlsAfterDisconnectAsync(readFailure: false);
        await SerialPendingIo.RejectControlsAfterDisconnectAsync(readFailure: true);
        await SerialPendingIo.RejectDuringReceiveFinalizationAsync(overrun: false);
        await SerialPendingIo.RejectDuringReceiveFinalizationAsync(overrun: true);
        await SerialPendingIo.RejectBeforeDriverWriteAsync();
        await SerialPendingIo.CancelBeforeDriverWriteAsync();
        await SerialPendingIo.DisconnectAfterFirstWriteAsync();
        await SerialPendingIo.StopWithFailedCompletionAsync();
        await SerialPendingIo.BreakAtPasteBoundaryAsync(complete: true);
        await SerialPendingIo.BreakAtPasteBoundaryAsync(complete: false);
        await SerialPendingIo.BreakAtPasteBoundaryAsync(complete: true, bracketed: false);
        await SerialPendingIo.MatchingReleaseWaitsForBreakAsync(modeChanges: false);
        await SerialPendingIo.MatchingReleaseWaitsForBreakAsync(modeChanges: true);
        await SerialPendingIo.BreakDuringBracketedPasteAsync(rejectClosingMarker: false);
        await SerialPendingIo.BreakDuringBracketedPasteAsync(rejectClosingMarker: true);
        await SerialPendingIo.FailedBreakReleaseBlocksWritesAsync();
        await SerialPendingIo.DisconnectDuringBreakAsync(releaseSucceedsOnRetry: true);
        await SerialPendingIo.DisconnectDuringBreakAsync(releaseSucceedsOnRetry: false);
        await MissingComPortFailsTheSavedConnectionAttempt();
        await SavedSerialProfileKeepsItsLineSettings();
        await SerialPasteStopsOnShortPhysicalWritesAsync();
        await SerialPendingIo.CheckAsync();
        Console.WriteLine("PASS serial connection failure, saved line settings and short writes");
        return 0;
    }
    if (args is ["--session-recording-order"])
    {
        await ArchitectureOwnershipContracts.TelnetGeometryReportsSupersessionAndFailureAsync();
        await ArchitectureOwnershipContracts.TelnetEofReleasesWireBeforeFileAsync();
        await ArchitectureOwnershipContracts.DiscardBeforeOverwritePreservesSavedPartAsync();
        await ArchitectureOwnershipContracts.RejectedRecordingRemainsOwnedUntilClosedAsync(duringOpen: true);
        await ArchitectureOwnershipContracts.RejectedRecordingRemainsOwnedUntilClosedAsync(duringOpen: false);
        await ArchitectureOwnershipContracts.RetryDuringRejectedRecordingReleaseAsync();
        await ArchitectureOwnershipContracts.PartialOpenCloseTimeoutAsync();
        await ArchitectureOwnershipContracts.PartialOpenCloseTimeoutAsync(protectClose: true);
        await ArchitectureOwnershipContracts.OrdersSessionEventsAsync();
        await ArchitectureOwnershipContracts.RejectDuplicateRecordingAsync();
        await ArchitectureOwnershipContracts.RawAdmissionPrecedesDisplayRetryAsync();
        await ArchitectureOwnershipContracts.CancelledRecordingPreparationRetainsItsWholeGroupAsync(failSecondOpen: false);
        await ArchitectureOwnershipContracts.CancelledRecordingPreparationRetainsItsWholeGroupAsync(failSecondOpen: true);
        await ArchitectureOwnershipContracts.RepeatedEofAndPauseShareOneRecordingDrainAsync();
        await ArchitectureOwnershipContracts.RepeatedEofAndPauseShareOneRecordingDrainAsync(failRawFlush: true);
        await ArchitectureOwnershipContracts.FailedRetryKeepsMacroOnHoldAsync();
        await TelnetSessionContracts.RecordingIntervalsDuringReception();
        await ArchitectureOwnershipContracts.MalformedTelnetTailPreservesCrAsync(peerEof: true);
        await ArchitectureOwnershipContracts.InvalidTelnetPreservesAcceptedPrefixAsync(split: false);
        await ArchitectureOwnershipContracts.InvalidTelnetPreservesAcceptedPrefixAsync(split: true);
        await ArchitectureOwnershipContracts.MalformedTelnetTailPreservesCrAsync(peerEof: false);
        await ArchitectureOwnershipContracts.TruncatedTelnetFinalizesDecoderAsync(peerEof: true);
        await ArchitectureOwnershipContracts.TruncatedTelnetFinalizesDecoderAsync(peerEof: false);
        await TelnetSessionContracts.PauseWhilePeerIsSending();
        Console.WriteLine("PASS recording intervals and concurrent receive cutoff");
        return 0;
    }
    if (args is ["--session-input-order"])
    {
        await SessionOrderContracts.CheckAsync();
        await MacroContracts.SessionCharacterSetsAsync();
        await ArchitectureOwnershipContracts.OrdinaryTextEchoKeepsOnlyDefiniteCompleteUnitsAsync();
        await DirectKeypadEnterUsesSessionMappingAsync();
        await FailedUtf8InputDoesNotEchoOrReplay();
        await ArchitectureOwnershipContracts.DisconnectReleasesUnissuedInputAsync();
        await ArchitectureOwnershipContracts.DisconnectReleasesInputWaitingForPasteAsync();
        await TelnetSessionContracts.AiHandoffRespectsEarlierCursorQuery();
        await ArchitectureOwnershipContracts.BrokenTelnetUnitsBlockNextKeyAsync();
        await ArchitectureOwnershipContracts.CancelledBroadcastReportsTransportAdmissionAsync(queued: true);
        await ArchitectureOwnershipContracts.BroadcastPasteCancelledBeforeOpeningAsync();
        await ArchitectureOwnershipContracts.IncompletePasteCloserStopsInputAsync();
        await ArchitectureOwnershipContracts.InterruptedReplyBlocksQueuedKeyAsync();
        await ArchitectureOwnershipContracts.AiPastePrecedesFailedReplyAsync();
        await ArchitectureOwnershipContracts.InterruptedReplyBlocksQueuedPasteAsync();
        await ArchitectureOwnershipContracts.MouseReleaseFollowsPasteAndRepliesAsync();
        await ArchitectureOwnershipContracts.PasteReplyDuringObservationAsync();
        await ArchitectureOwnershipContracts.StoppedJisPasteReleasesOneCursorReplyAsync();
        await ArchitectureOwnershipContracts.DelayedReleaseLeavesTheNewPressIntactAsync();
        await ArchitectureOwnershipContracts.CancelledBroadcastReportsTransportAdmissionAsync(queued: false);
        await TelnetSessionContracts.GrantedAiInputFollowsBothReplies();
        await TelnetSessionContracts.ReplyFollowsPreviouslyQueuedInput();
        await TelnetSessionContracts.PastePreservesReplyOrder();
        await TelnetSessionContracts.CancelledPasteReleasesReply();
        await TelnetSessionContracts.StoppedPastePreservesFullReplyQueue();
        await TelnetSessionContracts.RepliesWaitingAcrossReadsShareOneLimit();
        Console.WriteLine("PASS queued input, terminal reply and bracketed paste order");
        return 0;
    }
    if (args is ["--telnet-negotiation"])
    {
        using var large = new TelnetProtocol("xterm", 80, 24);
        byte[] plain = Enumerable.Repeat((byte)'a', 8193).ToArray();
        if (!large.Receive(plain).Payload.SequenceEqual(plain)) throw new IOException("Long Telnet read was truncated.");
        byte[] prefix = plain[..8191];
        var combined = large.Receive([.. prefix, 255, 251, 1, .. prefix, 255, 255, 13, 0]);
        byte[] expectedPayload = [.. prefix, .. prefix, 255, 13];
        if (!large.RemoteEcho || !combined.Payload.SequenceEqual(expectedPayload) ||
            !combined.Reply.SequenceEqual(new byte[] { 255, 253, 1 }))
            throw new IOException("Telnet parsing changed at a read boundary.");
        await TelnetSessionContracts.FullSubnegotiationRetainsReceiveBudget();
        TelnetSessionContracts.PublicReceivePreservesDenseEchoChanges();
        await TelnetSessionContracts.NegotiatedOptionsControlBothDirections();
        Console.WriteLine("PASS NegotiatedOptionsControlBothDirections");
        return 0;
    }
    if (args is ["--rust-tcp-session"])
    {
        await TelnetSessionContracts.LateNegotiationCannotOpenACancelledAttempt();
        Console.WriteLine("PASS LateNegotiationCannotOpenACancelledAttempt");
        await TelnetSessionContracts.NativeConnectionExchangesBytes();
        Console.WriteLine("PASS NativeConnectionExchangesBytes");
        await TelnetSessionContracts.CancelledProfileOpenDoesNotWaitForLateViewport();
        Console.WriteLine("PASS CancelledProfileOpenDoesNotWaitForLateViewport");
        await TelnetSessionContracts.FailedProfileOpenCanReconnect();
        Console.WriteLine("PASS FailedProfileOpenCanReconnect");
        return 0;
    }
    if (args is ["--telnet-session-contracts"])
    {
        (string Name, Func<Task> Run)[] cases =
        [
            (nameof(SavedProfileConnectsAndExchangesTerminalData), SavedProfileConnectsAndExchangesTerminalData),
            (nameof(RawRecordingContainsOnlyReceivedTerminalPayload), RawRecordingContainsOnlyReceivedTerminalPayload),
            (nameof(RawResumeStartsANewPartWithoutBackfilling), RawResumeStartsANewPartWithoutBackfilling),
            (nameof(RecordingFormatsProjectTheSameSessionIndependently), RecordingFormatsProjectTheSameSessionIndependently),
            (nameof(RecordingResumeDoesNotBackfillSplitUnits), RecordingResumeDoesNotBackfillSplitUnits),
            (nameof(ResizeKeepsTextRecordingBoundaries), ResizeKeepsTextRecordingBoundaries),
            (nameof(EveryTerminalEncodingUsesTheSavedProfile), EveryTerminalEncodingUsesTheSavedProfile),
            (nameof(TextTabsUseTheSerializedLogicalColumn), TextTabsUseTheSerializedLogicalColumn),
            (nameof(PasteUsesNegotiatedBracketsWithoutAppendingEnter), PasteUsesNegotiatedBracketsWithoutAppendingEnter),
            (nameof(TelnetSessionContracts.SixSessionDuplexAndEof), TelnetSessionContracts.SixSessionDuplexAndEof),
            (nameof(TelnetSessionContracts.LocalCloseWithPendingRead), TelnetSessionContracts.LocalCloseWithPendingRead),
            (nameof(TelnetSessionContracts.OrderCancellationAndHandoff), TelnetSessionContracts.OrderCancellationAndHandoff),
            (nameof(TelnetSessionContracts.EscapedIacAndPendingCr), TelnetSessionContracts.EscapedIacAndPendingCr),
            (nameof(TelnetSessionContracts.FragmentedEchoAndTruncatedIac), TelnetSessionContracts.FragmentedEchoAndTruncatedIac),
            (nameof(TelnetSessionContracts.RemoteBinaryPreservesCrNul), TelnetSessionContracts.RemoteBinaryPreservesCrNul),
            (nameof(TelnetSessionContracts.QueuedPasteKeepsBinaryOrder), TelnetSessionContracts.QueuedPasteKeepsBinaryOrder),
            (nameof(TelnetSessionContracts.RejectedBinaryReplyStopsSubmissionBeforeFinalization), TelnetSessionContracts.RejectedBinaryReplyStopsSubmissionBeforeFinalization),
            (nameof(TelnetSessionContracts.FragmentedTerminalTypeRequest), TelnetSessionContracts.FragmentedTerminalTypeRequest),
        ];
        foreach (var (name, run) in cases)
        {
            await run().WaitAsync(TimeSpan.FromSeconds(45));
            Console.WriteLine($"PASS {name}");
        }
        return 0;
    }
    if (args is ["--recording-formats"])
    {
        await FailedRecordingCannotStopTheSessionOrItsReplacementPart();
        Console.WriteLine("PASS FailedRecordingCannotStopTheSessionOrItsReplacementPart");
        await RecordingCollisionContracts.RunAsync();
        return 0;
    }
    if (args is ["--recording-names"])
    {
        await ProfileEditsPreserveIdentityAndRejectExternalChanges();
        Console.WriteLine("PASS ProfileEditsPreserveIdentityAndRejectExternalChanges");
        await ProfileAndRecordingPathsUseOrdinaryFiles();
        Console.WriteLine("PASS ProfileAndRecordingPathsUseOrdinaryFiles");
        await RecordingNamesShareDailySequences();
        Console.WriteLine("PASS RecordingNamesShareDailySequences");
        await RecordingTemplatesFormatAndReplaceFiles();
        Console.WriteLine("PASS RecordingTemplatesFormatAndReplaceFiles");
        await RecordingStartErrorsDisconnect();
        Console.WriteLine("PASS RecordingStartErrorsDisconnect");
        await RecordingCollisionContracts.RunAsync();
        await MacroContracts.RecordingStartAsync();
        Console.WriteLine("PASS MacroRecordingStartsBeforeTransport");
        return 0;
    }
    if (args is ["--terminal-contracts"])
    {
        NativeTerminalContracts.Run();
        await ArchitectureOwnershipContracts.RunTerminalInputAsync();
        await TextRecordingAllocationContracts.RunAsync();
        Console.WriteLine("PASS native terminal and recording contracts");
        return 0;
    }
    if (args is ["--history-proofs"])
    {
        HistoryProofs.Run();
        Console.WriteLine("PASS RetainedHistoryRevisionProofs");
        return 0;
    }
    if (args is ["--native-bundle"])
    {
        NativeTerminalContracts.CheckBundle();
        Console.WriteLine("PASS NativeBundlePairing");
        return 0;
    }
    if (args is ["--native-bundle-probe"])
    {
        var terminal = new TerminalOutput();
        terminal.ReleaseNativeState();
        Console.WriteLine("PASS NativeBundleProbe");
        return 0;
    }
    if (args is ["--post-connection-ssh", var postConnectionPort])
    {
        await MacroContracts.PostConnectionSshEarlyDataAsync(int.Parse(postConnectionPort));
        Console.WriteLine("PASS PostConnectionMacroReceivesRealSshStartupData");
        return 0;
    }
    if (args is ["--single-byte-mappings", var referenceDirectory])
    {
        SingleByteMappings.Run(referenceDirectory);
        Console.WriteLine("PASS SingleByteMappings");
        return 0;
    }
    if (args is ["--independent-openssh", var port, var username, var userKey, var hostFingerprint, var sharedDirectory, .. var options]
        && options.Length <= 1)
    {
        await IndependentOpenSsh.RunAsync(int.Parse(port), username, userKey, hostFingerprint, sharedDirectory,
            options.FirstOrDefault() ?? "ssh-ed25519");
        Console.WriteLine("PASS IndependentOpenSshTerminalAndSftp");
        return 0;
    }
    if (args is ["--vault-ssh-auth"] or ["--vault-ssh-auth", _])
    {
        await VaultEditsUseNamesAndRestoreAnOlderPasswordGeneration();
        await VaultImportsAnIndependentEd25519Key();
        await VaultReplacesKeysAndDeletesSelectedEntries();
        Console.WriteLine("PASS VaultEditsAndKeyImport");
        if (args.Length == 2)
        {
            int authPort = int.Parse(args[1]);
            await SshVaultFallbackUsesAllowedMethodsAsync(authPort);
            await SshKeyboardInteractiveUsesEachChallenge(authPort);
            Console.WriteLine("PASS SshFallbackAndKeyboardInteractive");
        }
        return 0;
    }
    if (args is not ["--terminal-search"])
    {
        NativeTerminalContracts.Run();
        Console.WriteLine("PASS NativeTerminalContracts");
    }
    await TerminalSearchRevealsNearbyMatchesAndPrioritizesVisibleRows();
    Console.WriteLine("PASS TerminalSearchRevealsNearbyMatchesAndPrioritizesVisibleRows");
    if (args is ["--terminal-search"]) return 0;
    await ArchitectureOwnershipContracts.RunAsync();
    Console.WriteLine("PASS ArchitectureOwnershipContracts");
    await MacroContracts.RunAsync();
    if (args.Contains("--macros")) return 0;
    _ = CoreWorkload.Cycle();
    Console.WriteLine("PASS PerformanceCycleMatchesTheIndependentDigest");
    ResourceReservationsRejectOverflowAndReleaseTheirOwnership();
    Console.WriteLine("PASS ResourceReservationsRejectOverflowAndReleaseTheirOwnership");
    TerminalStateBudgetRefusesGrowthWithoutChangingOtherTerminals();
    Console.WriteLine("PASS TerminalStateBudgetRefusesGrowthWithoutChangingOtherTerminals");
    await QueuedInputRejectsExcessWithoutDisconnecting();
    Console.WriteLine("PASS QueuedInputRejectsExcessWithoutDisconnecting");
    await TemporaryLocalEchoDoesNotRewriteTheProfile();
    Console.WriteLine("PASS TemporaryLocalEchoDoesNotRewriteTheProfile");
    BroadcastMouseRespectsGridAndGeneration();
    Console.WriteLine("PASS BroadcastMouseRespectsGridAndGeneration");
    HistoryProofs.Run();
    Console.WriteLine("PASS RetainedHistoryRevisionProofs");
    SplitUtf8AppearsOnlyAfterItsFinalByte();
    Console.WriteLine("PASS SplitUtf8AppearsOnlyAfterItsFinalByte");
    InterleavedReceiveSourcesCompleteTheirOwnCharacters();
    Console.WriteLine("PASS InterleavedReceiveSourcesCompleteTheirOwnCharacters");
    OnlyTheInitialUtf8SignatureOfEachSourceIsConsumed();
    Console.WriteLine("PASS OnlyTheInitialUtf8SignatureOfEachSourceIsConsumed");
    ReceiveEofReplacesEachIncompleteCharacterOnce();
    Console.WriteLine("PASS ReceiveEofReplacesEachIncompleteCharacterOnce");
    CarriageReturnOverwritesWithoutErasingTheSuffix();
    Console.WriteLine("PASS CarriageReturnOverwritesWithoutErasingTheSuffix");
    LineFeedKeepsTheCurrentColumn();
    Console.WriteLine("PASS LineFeedKeepsTheCurrentColumn");
    BackspaceMovesWithoutErasing();
    Console.WriteLine("PASS BackspaceMovesWithoutErasing");
    FullRowWrapsOnTheNextPrintableCharacter();
    Console.WriteLine("PASS FullRowWrapsOnTheNextPrintableCharacter");
    SearchJoinsOnlySoftWrappedRows();
    Console.WriteLine("PASS SearchJoinsOnlySoftWrappedRows");
    SearchRangesSurviveUnrelatedTextAppends();
    Console.WriteLine("PASS SearchRangesSurviveUnrelatedTextAppends");
    SearchRangesSurviveReflowThatRetiresAnEarlierPrefix();
    Console.WriteLine("PASS SearchRangesSurviveReflowThatRetiresAnEarlierPrefix");
    RenditionKeepsTextAndCellsIndependent();
    Console.WriteLine("PASS RenditionKeepsTextAndCellsIndependent");
    ErasedCellsUseTheCurrentBackgroundWithoutInventingText();
    Console.WriteLine("PASS ErasedCellsUseTheCurrentBackgroundWithoutInventingText");
    ReflowPreservesWideCellsAndHardBoundaries();
    Console.WriteLine("PASS ReflowPreservesWideCellsAndHardBoundaries");
    InsertDeleteAndScrollMarginsKeepCellsConsistent();
    Console.WriteLine("PASS InsertDeleteAndScrollMarginsKeepCellsConsistent");
    AlternateModesPreserveAndClearTheirOwnPages();
    Console.WriteLine("PASS AlternateModesPreserveAndClearTheirOwnPages");
    HighlightMatchesOnlyTheConfiguredRange();
    Console.WriteLine("PASS HighlightMatchesOnlyTheConfiguredRange");
    TabMovesToTheNextDefaultStopWithoutErasing();
    Console.WriteLine("PASS TabMovesToTheNextDefaultStopWithoutErasing");
    VerticalTabAndFormFeedUseTheLineFeedMovement();
    Console.WriteLine("PASS VerticalTabAndFormFeedUseTheLineFeedMovement");
    RetentionRetiresTheOldestRowOnlyAfterTheLimit();
    Console.WriteLine("PASS RetentionRetiresTheOldestRowOnlyAfterTheLimit");
    SplitCursorPositionAppliesOnlyAfterCompletion();
    Console.WriteLine("PASS SplitCursorPositionAppliesOnlyAfterCompletion");
    RelativeCursorMovementClipsToTheScreen();
    Console.WriteLine("PASS RelativeCursorMovementClipsToTheScreen");
    EraseInLineClearsTheRequestedCellsAndKeepsTheCursor();
    Console.WriteLine("PASS EraseInLineClearsTheRequestedCellsAndKeepsTheCursor");
    ControlStringPayloadStaysOutOfTheTerminalRows();
    Console.WriteLine("PASS ControlStringPayloadStaysOutOfTheTerminalRows");
    EraseDisplayClearsThePageWithoutMovingItToScrollback();
    Console.WriteLine("PASS EraseDisplayClearsThePageWithoutMovingItToScrollback");
    EraseScrollbackKeepsTheActivePageAndCursor();
    Console.WriteLine("PASS EraseScrollbackKeepsTheActivePageAndCursor");
    await SavedTelnetProfileKeepsItsSettings();
    Console.WriteLine("PASS SavedTelnetProfileKeepsItsSettings");
    await FirstProfileSaveCreatesTheParentFolders();
    Console.WriteLine("PASS FirstProfileSaveCreatesTheParentFolders");
    await ProfileAndRecordingPathsUseOrdinaryFiles();
    Console.WriteLine("PASS ProfileAndRecordingPathsUseOrdinaryFiles");
    await RecordingNamesShareDailySequences();
    Console.WriteLine("PASS RecordingNamesShareDailySequences");
    await RecordingTemplatesFormatAndReplaceFiles();
    Console.WriteLine("PASS RecordingTemplatesFormatAndReplaceFiles");
    await RecordingStartErrorsDisconnect();
    Console.WriteLine("PASS RecordingStartErrorsDisconnect");
    await RecordingCollisionContracts.RunAsync();
    await ProfileEditsPreserveIdentityAndRejectExternalChanges();
    Console.WriteLine("PASS ProfileEditsPreserveIdentityAndRejectExternalChanges");
    await ExclusiveProfilePublicationReportsConcurrentCollision();
    Console.WriteLine("PASS ExclusiveProfilePublicationReportsConcurrentCollision");
    await SavedSshProfileKeepsTheCredentialReference();
    Console.WriteLine("PASS SavedSshProfileKeepsTheCredentialReference");
    await SavedSerialProfileKeepsItsLineSettings();
    Console.WriteLine("PASS SavedSerialProfileKeepsItsLineSettings");
    LegacyReceiveResynchronizesBeforeControlBytes();
    Console.WriteLine("PASS LegacyReceiveResynchronizesBeforeControlBytes");
    EveryProfileEncodingDecodesAscii();
    Console.WriteLine("PASS EveryProfileEncodingDecodesAscii");
    JisDesignationsRemainIndependentOfVtCommands();
    Console.WriteLine("PASS JisDesignationsRemainIndependentOfVtCommands");
    WideCellsWrapAndEraseAsAWhole();
    Console.WriteLine("PASS WideCellsWrapAndEraseAsAWhole");
    UnicodeClustersKeepTheirTextAcrossReceiveChunks();
    Console.WriteLine("PASS UnicodeClustersKeepTheirTextAcrossReceiveChunks");
    TerminalModesControlWrapAndLineMovement();
    Console.WriteLine("PASS TerminalModesControlWrapAndLineMovement");
    await MissingComPortFailsTheSavedConnectionAttempt();
    Console.WriteLine("PASS MissingComPortFailsTheSavedConnectionAttempt");
    await JisTransmissionUsesIcuDesignations();
    Console.WriteLine("PASS JisTransmissionUsesIcuDesignations");
    await EveryTerminalEncodingUsesTheSavedProfile();
    Console.WriteLine("PASS EveryTerminalEncodingUsesTheSavedProfile");
    FragmentedTelnetCommandsStayOutOfTerminalData();
    Console.WriteLine("PASS FragmentedTelnetCommandsStayOutOfTerminalData");
    await SavedProfileConnectsAndExchangesTerminalData();
    Console.WriteLine("PASS SavedProfileConnectsAndExchangesTerminalData");
    await RawRecordingContainsOnlyReceivedTerminalPayload();
    Console.WriteLine("PASS RawRecordingContainsOnlyReceivedTerminalPayload");
    await RawResumeStartsANewPartWithoutBackfilling();
    Console.WriteLine("PASS RawResumeStartsANewPartWithoutBackfilling");
    await RecordingFormatsProjectTheSameSessionIndependently();
    Console.WriteLine("PASS RecordingFormatsProjectTheSameSessionIndependently");
    await MacroContracts.SessionCharacterSetsAsync();
    await RecordingPreservesUnicodeAcrossLargeLogBuffers();
    Console.WriteLine("PASS RecordingPreservesUnicodeAcrossLargeLogBuffers");
    await TextRecordingAllocationContracts.RunAsync();
    Console.WriteLine("PASS TextRecordingAllocationContracts");
    await RecordingResumeDoesNotBackfillSplitUnits();
    Console.WriteLine("PASS RecordingResumeDoesNotBackfillSplitUnits");
    await FailedRecordingCannotStopTheSessionOrItsReplacementPart();
    Console.WriteLine("PASS FailedRecordingCannotStopTheSessionOrItsReplacementPart");
    await ResizeKeepsTextRecordingBoundaries();
    Console.WriteLine("PASS ResizeKeepsTextRecordingBoundaries");
    await TextTabsUseTheSerializedLogicalColumn();
    Console.WriteLine("PASS TextTabsUseTheSerializedLogicalColumn");
    await PasteUsesNegotiatedBracketsWithoutAppendingEnter();
    Console.WriteLine("PASS PasteUsesNegotiatedBracketsWithoutAppendingEnter");
    await SerialPasteStopsOnShortPhysicalWritesAsync();
    await DirectKeypadEnterUsesSessionMappingAsync();
    Console.WriteLine("PASS SerialPasteStopsOnShortPhysicalWrites and DirectKeypadEnterUsesSessionMapping");
    await FailedUtf8InputDoesNotEchoOrReplay();
    Console.WriteLine("PASS FailedUtf8InputDoesNotEchoOrReplay");
    CredentialInputBoundsPreserveValidEncodings();
    Console.WriteLine("PASS CredentialInputBoundsPreserveValidEncodings");
    if (File.Exists(Path.Combine(AppContext.BaseDirectory, "libcrypto-3-x64.dll")))
    {
        VaultDecryptsAnIndependentFixedContainer();
        Console.WriteLine("PASS VaultDecryptsAnIndependentFixedContainer");
        await SshPacketsAuthenticateBeforeReleasingPayload();
        Console.WriteLine("PASS SshPacketsAuthenticateBeforeReleasingPayload");
        await SshCredentialPacketsUseCoarseLengthBuckets();
        Console.WriteLine("PASS SshCredentialPacketsUseCoarseLengthBuckets");
        OpenSslCiphersMatchIndependentVectors();
        Console.WriteLine("PASS OpenSslCiphersMatchIndependentVectors");
        await VaultCopyUnlocksAndRejectsTampering();
        Console.WriteLine("PASS VaultCopyUnlocksAndRejectsTampering");
        await VaultEditsUseNamesAndRestoreAnOlderPasswordGeneration();
        Console.WriteLine("PASS VaultEditsUseNamesAndRestoreAnOlderPasswordGeneration");
        await VaultRecoveryVerifiesBackupBeforeReplacingDamage();
        Console.WriteLine("PASS VaultRecoveryVerifiesBackupBeforeReplacingDamage");
        await VaultInitializesAnEmptyFileAndArchivesItsEncryptedContents();
        Console.WriteLine("PASS VaultInitializesAnEmptyFileAndArchivesItsEncryptedContents");
        await VaultImportsAnIndependentEd25519Key();
        Console.WriteLine("PASS VaultImportsAnIndependentEd25519Key");
        await VaultReplacesKeysAndDeletesSelectedEntries();
        Console.WriteLine("PASS VaultReplacesKeysAndDeletesSelectedEntries");
        if (Environment.GetEnvironmentVariable("TABTTY_OPENSSH_FIXTURE") is { } openSshFixture)
        {
            await VaultImportsAnEncryptedOpenSshKey(openSshFixture);
            Console.WriteLine("PASS VaultImportsAnEncryptedOpenSshKey");
        }
    }
    if (int.TryParse(Environment.GetEnvironmentVariable("TABTTY_INTEROP_SSH_PORT"), out int sshPort))
    {
        await SshPasswordSessionPreservesChannelBytes(sshPort);
        Console.WriteLine("PASS SshPasswordSessionPreservesChannelBytes");
        if (Environment.GetEnvironmentVariable("TABTTY_INTEROP_EARLY_DATA") is not null)
        {
            await MacroContracts.SshEarlyDataAsync(sshPort);
            Console.WriteLine("PASS MacroReceivesRealSshStartupData");
            await ArchitectureOwnershipContracts.SshStartupFailurePreservesOriginalRecordingAsync(sshPort);
            Console.WriteLine("PASS SshStartupFailurePreservesOriginalRecording");
        }
        await SshKeyboardInteractiveUsesEachChallenge(sshPort);
        Console.WriteLine("PASS SshKeyboardInteractiveUsesEachChallenge");
        await SshPublicKeySignatureIsVerifiedByThePeer(sshPort);
        Console.WriteLine("PASS SshPublicKeySignatureIsVerifiedByThePeer");
        await SshVaultFallbackUsesAllowedMethodsAsync(sshPort);
        Console.WriteLine("PASS SshVaultFallbackUsesAllowedMethods");
        if (Environment.GetEnvironmentVariable("TABTTY_INTEROP_SFTP") is not null)
        {
            await SftpUsesTheSameSshConnectionWithoutRecordingFileData(sshPort);
            Console.WriteLine("PASS SftpUsesTheSameSshConnectionWithoutRecordingFileData");
            if (Environment.GetEnvironmentVariable("TABTTY_INTEROP_OWNERSHIP") is not null)
            {
                await ArchitectureOwnershipContracts.SshCreditRecordingAndTransferProgressAsync(sshPort);
                await ArchitectureOwnershipContracts.SshTerminalAndSftpRetainCommittedPacketsAsync(sshPort);
                Console.WriteLine("PASS SshTerminalAndSftpRetainCommittedPackets");
                await ArchitectureOwnershipContracts.SftpLateOpenAndClosePreserveTheOriginalSlotAsync(sshPort);
                Console.WriteLine("PASS SftpLateOpenAndClosePreserveTheOriginalSlot");
                await ArchitectureOwnershipContracts.SftpLateOpenAndClosePreserveTheOriginalSlotAsync(sshPort, timeOut: true);
                Console.WriteLine("PASS SftpUnansweredOpenAndCloseExpireWaitersWithoutReusingTheSlot");
                Console.WriteLine("PASS SshCreditRecordingAndTransferProgress");
                await ArchitectureOwnershipContracts.SshEofFlushesWhileReverseInputRemainsAvailableAsync(sshPort);
                Console.WriteLine("PASS SshEofFlushesWhileReverseInputRemainsAvailable");
                await ArchitectureOwnershipContracts.SshTinyAlternatingPayloadPreservesOrderAsync(sshPort);
                Console.WriteLine("PASS SshTinyAlternatingPayloadPreservesOrder");
            }
        }
        if (Environment.GetEnvironmentVariable("TABTTY_INTEROP_USER_KEY") is { } keyFixture)
        {
            await VaultImportsAnEncryptedIndependentPrivateKey(keyFixture);
            Console.WriteLine("PASS VaultImportsAnEncryptedIndependentPrivateKey");
        }
    }
    if (int.TryParse(Environment.GetEnvironmentVariable("TABTTY_STRESS_SECONDS"), out int stressSeconds) &&
        stressSeconds is >= 1 and <= 1800)
        await CoreWorkload.RunAsync(stressSeconds, Environment.GetEnvironmentVariable("TABTTY_STRESS_OUTPUT") ??
            Path.Combine(Environment.CurrentDirectory, "artifacts", "core-stress-" + Guid.NewGuid().ToString("N")));
    return 0;
}
catch (InvalidOperationException exception)
{
    Console.Error.WriteLine(exception.Message);
    return 1;
}
catch (Exception exception)
{
    Console.Error.WriteLine(exception);
    return 1;
}

static void BroadcastMouseRespectsGridAndGeneration()
{
    var terminal = new TerminalOutput(columns: 60, screenRows: 24);
    terminal.Receive(TerminalReceiveSource.Data, "\u001b[?1002h\u001b[?1006h"u8);
    var press = new TerminalMouseInput(0, 49, 4, false, false, TerminalModifiers.None, terminal.MouseMode.Generation);
    ExpectBytes(terminal.PlanMouse(press).Payload, "\u001b[<0;50;5M"u8.ToArray());
    ExpectBytes(terminal.PlanMouse(press with { Column = 69, Motion = true }).Payload, []);
    ExpectBytes(terminal.PlanMouse(press with { Column = 58, Motion = true }).Payload, "\u001b[<32;59;5M"u8.ToArray());
    ExpectBytes(terminal.PlanMouse(press with { Column = 69, Release = true }, press).Payload, "\u001b[<0;60;5m"u8.ToArray());
    terminal.Receive(TerminalReceiveSource.Data, "\u001b[?1002l\u001b[?9h"u8);
    ExpectBytes(terminal.PlanMouse(press with { Release = true }).Payload, []);
    ExpectBytes(terminal.PlanMouse(press with { Release = true, Generation = terminal.MouseMode.Generation }).Payload, []);
    terminal.Resize(400, 300);
    terminal.Receive(TerminalReceiveSource.Data, "\u001b[?1006l\u001b[?1000h"u8);
    var classic = press with { Generation = terminal.MouseMode.Generation, Column = 223 };
    ExpectBytes(terminal.PlanMouse(classic).Payload, []);
    var classicPress = terminal.PlanMouse(classic with { Column = 222 });
    ExpectBytes(classicPress.Payload, [27, 91, 77, 32, 255, 37]);
    ExpectBytes(terminal.PlanMouse(classic with { Release = true }, classicPress.Effective).Payload, [27, 91, 77, 35, 255, 37]);
    ExpectBytes(terminal.PlanMouse(classic with { Row = 11, Release = true }, classicPress.Effective).Payload,
        [27, 91, 77, 35, 255, 44]);
    var lowerPress = terminal.PlanMouse(classic with { Column = 49, Row = 4 });
    ExpectBytes(terminal.PlanMouse(classic with { Row = 11, Release = true }, lowerPress.Effective).Payload,
        [27, 91, 77, 35, 255, 44]);
    ExpectBytes(terminal.PlanMouse(classic with { Column = 11, Row = 223, Release = true }, lowerPress.Effective).Payload,
        [27, 91, 77, 35, 44, 255]);
}

static void SplitUtf8AppearsOnlyAfterItsFinalByte()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, [0xE3, 0x81]);
    ExpectRows(output, []);

    output.Receive(TerminalReceiveSource.Data, [0x82]);
    ExpectRows(output, ["あ"]);
}

static async Task SftpUsesTheSameSshConnectionWithoutRecordingFileData(int port)
{
    await SftpNameTests.RunAsync(port);
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
    CancellationToken token = deadline.Token;
    string path = Path.Combine(folder.Path, "transfer.ttty");
    await ConnectionProfile.CreateSsh("SSH", "127.0.0.1", "tabtty-sftp", port, recordRaw: true).SaveNewAsync(path);
    int passwords = 0;
    var interaction = new SshInteraction((_, _) => Task.FromResult(true), (_, _) =>
    {
        passwords++;
        return Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray()));
    });
    await using (var session = await TerminalSession.ConnectAsync(path, token, interaction))
    {
        using var transfer = await session.OpenFileTransferAsync(token);
        if (transfer.DisplayName("notes\r01"u8.ToArray()) != "notes<U+000D>01" ||
            transfer.DisplayName("notes<U+000D>01"u8.ToArray()) == "notes<U+000D>01" ||
            transfer.DisplayName("<bytes:FF>"u8.ToArray()) == SftpClient.DisplayBytes([0xff]) ||
            transfer.DisplayPath("/home/notes\r01"u8.ToArray()) != "/home/notes<U+000D>01")
            throw new InvalidOperationException("SFTP file labels must distinguish text, controls and byte markers.");
        byte[] directory = await transfer.ResolveAsync("."u8.ToArray(), token);
        byte[] staged = SftpClient.Child(directory, transfer.EncodeName(".stage"));
        byte[] final = SftpClient.Child(directory, transfer.EncodeName("試験.bin"));
        byte[] contents = Enumerable.Range(0, 70_000).Select(i => (byte)i).ToArray();
        byte[] output = await transfer.OpenAsync(staged, true, token);
        Task terminal = session.DeliverInputAsync(new(TerminalInputKind.Text, "shell"), token);
        for (int offset = 0; offset < contents.Length; offset += SftpClient.BlockSize)
            await transfer.WriteAsync(output, offset, contents.AsMemory(offset, Math.Min(SftpClient.BlockSize, contents.Length - offset)), token);
        await transfer.CloseAsync(output, token);
        await transfer.RenameAsync(staged, final, false, token);
        SftpEntry[] entries = await transfer.ListAsync(directory, token);
        if (entries.Length != 1 || transfer.DecodeName(entries[0].Name) != "試験.bin")
            throw new InvalidOperationException("SFTP did not list the uploaded file.");
        byte[] input = await transfer.OpenAsync(final, false, token);
        using var received = new MemoryStream();
        while (await transfer.ReadAsync(input, received.Length, SftpClient.BlockSize, token) is { } bytes) received.Write(bytes);
        await transfer.CloseAsync(input, token);
        ExpectBytes(received.ToArray(), contents);
        await transfer.RemoveAsync(final, false, token);
        await terminal;
        IReadOnlyList<string>? screen = await session.ReadOutputAsync(token);
        while (screen is not null && !screen.Contains("shell")) screen = await session.ReadOutputAsync(token);
        if (screen is null || passwords != 1) throw new InvalidOperationException("SFTP affected shell I/O or repeated SSH login.");
        try
        {
            await transfer.ResolveAsync("/fixture-oversize-frame"u8.ToArray(), token);
            throw new InvalidOperationException("An oversized SFTP frame was accepted.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.InvalidReply) { }
        using var reopened = await session.OpenFileTransferAsync(token);
        ExpectBytes(await reopened.ResolveAsync("."u8.ToArray(), token), "/home"u8.ToArray());
        if (!session.AcceptsInput || passwords != 1)
            throw new InvalidOperationException("An invalid SFTP response closed the shell or reopened the SSH connection.");
        session.Disconnect();
    }
    string log = Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.raw.tttylog").Single();
    ExpectBytes(await File.ReadAllBytesAsync(log, token), "shell"u8.ToArray());
    string denied = Path.Combine(folder.Path, "denied.ttty");
    await ConnectionProfile.CreateSsh("SSH", "127.0.0.1", "tabtty-sftp-denied", port).SaveNewAsync(denied);
    await using var deniedSession = await TerminalSession.ConnectAsync(denied, token, interaction);
    try
    {
        using var rejected = await deniedSession.OpenFileTransferAsync(token);
        throw new InvalidOperationException("The fixture was expected to refuse SFTP.");
    }
    catch (SftpException error) when (error.Failure == SftpFailure.SubsystemRefused) { }
    await deniedSession.DeliverInputAsync(new(TerminalInputKind.Text, "shell"), token);
    IReadOnlyList<string>? available = await deniedSession.ReadOutputAsync(token);
    if (available is null || !available.Contains("shell")) throw new InvalidOperationException("SFTP refusal affected the terminal.");
}

static async Task CancelledCredentialPromptReleasesLateAnswers(int port, string method)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
    using var attempt = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
    string path = Path.Combine(folder.Path, "credential-prompt.ttty");
    string username = method switch { "password" => "tabtty-interop", "publicKey" => "tabtty-key",
        "keyboardInteractive" => "tabtty-interactive", _ => throw new ArgumentException("Unknown method.") };
    await ConnectionProfile.CreateSsh("Pending credential", "127.0.0.1", username, port,
        methods: [method == "publicKey" ? method : "password"]).SaveNewAsync(path);
    var prompted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
    var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
    byte[] lateAnswer = "late fixture response"u8.ToArray();
    async Task<VaultSecret?> PromptAsync(string actual)
    {
        if (method != actual) throw new InvalidOperationException("Unexpected credential prompt.");
        prompted.SetResult();
        await release.Task;
        return new(lateAnswer);
    }
    var interaction = new SshInteraction((_, _) => Task.FromResult(true), (_, _) => PromptAsync("password"),
        RequestPrivateKey: (_, _) => PromptAsync("publicKey"),
        RequestChallenge: async (_, _) => [(await PromptAsync("keyboardInteractive"))!]);
    var connecting = TerminalSession.ConnectAsync(path, attempt.Token, interaction);
    try
    {
        if (await Task.WhenAny(prompted.Task, connecting).WaitAsync(deadline.Token) == connecting)
        {
            await using var early = await connecting;
            throw new InvalidOperationException("Connected before credential prompt.");
        }
        attempt.Cancel();
        try
        {
            await using var unexpected = await connecting.WaitAsync(TimeSpan.FromSeconds(2));
            throw new InvalidOperationException("A cancelled credential prompt opened a session.");
        }
        catch (OperationCanceledException) when (attempt.IsCancellationRequested) { }
        release.SetResult();
        while (lateAnswer.Any(b => b != 0)) await Task.Delay(10, deadline.Token);
    }
    finally { release.TrySetResult(); }
}

static async Task InvalidHostSignatureEndsBeforeApproval(bool omitSignature)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    var token = deadline.Token;
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    listener.Start();
    string path = Path.Combine(folder.Path, "invalid-proof.ttty");
    await ConnectionProfile.CreateSsh("Host proof", "127.0.0.1", "test", ((IPEndPoint)listener.LocalEndpoint).Port)
        .SaveNewAsync(path);
    var interaction = new SshInteraction((_, _) => throw new InvalidOperationException("Unverified key reached approval."),
        (_, _) => throw new InvalidOperationException("Unverified key reached credentials."));
    var connection = TerminalSession.ConnectAsync(path, token, interaction);
    using var peer = await listener.AcceptTcpClientAsync(token);
    var stream = peer.GetStream();
    await stream.ReadExactlyAsync(new byte["SSH-2.0-TabTty\r\n"u8.Length], token);
    await stream.WriteAsync("SSH-2.0-test\r\n"u8.ToArray(), token);
    using var packets = new SshPackets(stream);
    if ((await packets.ReadAsync(token))[0] != 20) throw new IOException("Missing SSH KEXINIT.");
    using var proposal = new SshWriter();
    proposal.Byte(20);
    proposal.Raw(new byte[16]);
    foreach (var name in new[] { "curve25519-sha256", "ssh-ed25519", "aes128-gcm@openssh.com",
        "aes128-gcm@openssh.com", "hmac-sha2-256-etm@openssh.com", "hmac-sha2-256-etm@openssh.com",
        "none", "none", "", "" }) proposal.Text(name);
    proposal.Byte(0);
    proposal.Number(0);
    await packets.SendAsync(proposal.Memory, token);
    if ((await packets.ReadAsync(token))[0] != 30) throw new IOException("Missing SSH key agreement request.");
    using var host = new SshWriter();
    host.Text("ssh-ed25519");
    host.String(Convert.FromHexString("D75A980182B10AB7D54BFED3C964073A0EE172F3DAA62325AF021A68F707511A"));
    using var proof = new SshWriter();
    proof.Text("ssh-ed25519");
    proof.String(new byte[64]);
    using var reply = new SshWriter();
    using var agreement = new SshAgreement("curve25519-sha256");
    reply.Byte(31);
    reply.String(host.Span);
    reply.String(agreement.PublicKey);
    if (!omitSignature) reply.String(proof.Span);
    await packets.SendAsync(reply.Memory, token);
    try
    {
        await using var unexpected = await connection;
        throw new InvalidOperationException("The invalid SSH proof was accepted.");
    }
    catch (InvalidDataException error) when (SessionProtocolErrors.Code(error) == SessionProtocolError.SshExchangeProof &&
        (omitSignature || error.GetBaseException() is CryptographicException)) { }
    if (await stream.ReadAsync(new byte[1], token) != 0)
        throw new IOException("The client sent NEWKEYS after an invalid signature.");
}

static async Task SshIdentificationBeforeKeyExchange()
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    var token = deadline.Token;
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    listener.Start();
    string path = Path.Combine(folder.Path, "identification.ttty");
    await ConnectionProfile.CreateSsh("Identification", "127.0.0.1", "test", ((IPEndPoint)listener.LocalEndpoint).Port).SaveNewAsync(path);
    var interaction = new SshInteraction((_, _) => throw new InvalidOperationException("Unexpected trust prompt."),
        (_, _) => throw new InvalidOperationException("Unexpected credential request."));
    foreach (var (line, valid) in new[] { ("SSH-2.0-\r\n", false), ("SSH-2.0- comment\r\n", false),
        ("SSH-1.5-peer\r\n", false), ("Welcome\r\nSSH-2.0-peer comments\r\n", true), ("SSH-1.99-peer\n", true) })
    {
        var connection = TerminalSession.ConnectAsync(path, token, interaction);
        using var tcp = await listener.AcceptTcpClientAsync(token);
        var stream = tcp.GetStream();
        var version = new byte["SSH-2.0-TabTty\r\n"u8.Length];
        await stream.ReadExactlyAsync(version, token);
        ExpectBytes(version, "SSH-2.0-TabTty\r\n"u8.ToArray());
        await stream.WriteAsync(System.Text.Encoding.ASCII.GetBytes(line), token);
        byte[] header = new byte[6];
        int read = await stream.ReadAtLeastAsync(header, header.Length, throwOnEndOfStream: false, token);
        tcp.Close();
        if (valid ? read != 6 || header[5] != 20 : read != 0)
            throw new InvalidOperationException($"Unexpected KEXINIT decision for {line.Trim()}.");
        try { await using var unexpected = await connection; throw new InvalidOperationException("Incomplete peer was accepted."); }
        catch (IOException) { }
        catch (InvalidDataException) { }
        catch (SocketException) { }
    }
}

static async Task CancelledHostDecisionEndsTheAttempt(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
    using var attempt = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
    string path = Path.Combine(folder.Path, "host-decision.ttty");
    await ConnectionProfile.CreateSsh("Pending approval", "127.0.0.1", "tabtty-interop", port).SaveNewAsync(path);
    var presented = new TaskCompletionSource<SshHostKey>(TaskCreationOptions.RunContinuationsAsynchronously);
    var answer = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
    int passwordRequests = 0;
    var interaction = new SshInteraction((key, _) => { presented.SetResult(key); return answer.Task; },
        (_, _) => { Interlocked.Increment(ref passwordRequests); throw new InvalidOperationException("Unexpected password request."); });
    var connecting = TerminalSession.ConnectAsync(path, attempt.Token, interaction);
    try
    {
        if (await Task.WhenAny(presented.Task, connecting).WaitAsync(deadline.Token) == connecting)
        {
            await using var early = await connecting;
            throw new InvalidOperationException("Session connected before host approval.");
        }
        var key = await presented.Task;
        if (key.Destination.Port != port || key.PublicBlob.IsEmpty) throw new InvalidOperationException("Wrong host key.");
        attempt.Cancel();
        try { await using var session = await connecting.WaitAsync(TimeSpan.FromSeconds(2)); }
        catch (OperationCanceledException) when (attempt.IsCancellationRequested)
        {
            // Start the replacement on exactly the same destination and key.
            // Approval of the abandoned prompt must not count on this wire.
            var reopened = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var replacementAnswer = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
            var replacement = new SshInteraction((next, _) =>
            {
                if (next.Fingerprint != key.Fingerprint) throw new InvalidOperationException("Fixture host key changed.");
                reopened.SetResult();
                return replacementAnswer.Task;
            }, (_, _) =>
            {
                if (!replacementAnswer.Task.IsCompletedSuccessfully)
                    throw new InvalidOperationException("The old approval released a new credential.");
                return Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray()));
            });
            var retry = TerminalSession.ConnectAsync(path, deadline.Token, replacement);
            try
            {
                await reopened.Task.WaitAsync(deadline.Token);
                answer.SetResult(true);
                if (retry.IsCompleted) throw new InvalidOperationException("Stale approval opened the replacement.");
            }
            finally { replacementAnswer.TrySetResult(true); }
            await using var session = await retry.WaitAsync(deadline.Token);
            return;
        }
        throw new InvalidOperationException("Cancelled host approval opened a session.");
    }
    finally
    {
        answer.TrySetResult(true);
        try { await using var session = await connecting.WaitAsync(deadline.Token); }
        catch (OperationCanceledException) when (attempt.IsCancellationRequested) { }
        if (Volatile.Read(ref passwordRequests) != 0) throw new InvalidOperationException("Late approval requested credentials.");
    }
}

static async Task SshPasswordSessionPreservesChannelBytes(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
    string path = Path.Combine(folder.Path, "interop.ttty");
    await ConnectionProfile.CreateSsh("SSH", "127.0.0.1", "tabtty-interop", port,
        recordRaw: true, receiveEncoding: "cp932").SaveNewAsync(path);
    bool approved = false;
    var interaction = new SshInteraction((key, _) =>
    {
        string format = Environment.GetEnvironmentVariable("TABTTY_INTEROP_HOST_KEY_FORMAT") ?? "ssh-ed25519";
        approved = key.Format == format && key.Destination.Port == port &&
            key.Fingerprint.StartsWith("SHA256:", StringComparison.Ordinal);
        return Task.FromResult(approved);
    }, (request, _) =>
    {
        if (!approved || request.Attempt != 1)
            throw new InvalidOperationException("SSH requested an unexpected password.");
        return Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray()));
    });
    bool expectEarlyData = Environment.GetEnvironmentVariable("TABTTY_INTEROP_EARLY_DATA") is not null;
    Task<TerminalSession> connecting = TerminalSession.ConnectAsync(path, deadline.Token, interaction,
        viewport: _ => Task.FromResult((120, 40)));
    if (expectEarlyData)
    {
        string directory = Path.Combine(folder.Path, "Logs");
        while (!connecting.IsCompleted)
        {
            string? current = Directory.Exists(directory)
                ? Directory.EnumerateFiles(directory, "*.raw.tttylog").SingleOrDefault() : null;
            if (current is not null && new FileInfo(current).Length >= 6) break;
            await Task.Delay(25, deadline.Token);
        }
    }
    bool startupRecorded = !connecting.IsCompleted;
    await using var session = await connecting;
    if (expectEarlyData && !startupRecorded)
        throw new InvalidOperationException("Early SSH data did not reach the log while terminal startup was pending.");
    await session.DeliverInputAsync(new(TerminalInputKind.Text, "go"), deadline.Token);
    IReadOnlyList<string>? last = null;
    while (await session.ReadOutputAsync(deadline.Token) is { } rows) last = rows;
    if (last is null || !last.SequenceEqual(new[] { expectEarlyData ? "early あ!" : "あ!" }))
        throw new InvalidOperationException("The SSH terminal did not decode DATA and stderr.");
    await session.WaitForTerminalPeerCloseAsync(deadline.Token);
    await session.DisposeAsync();
    string log = Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.raw.tttylog").Single();
    byte[] expected = expectEarlyData ? [.. "early "u8, 0x82, 0xA0, 0x21] : [0x82, 0xA0, 0x21];
    ExpectBytes(await File.ReadAllBytesAsync(log), expected);
}

static async Task SshKeyboardInteractiveUsesEachChallenge(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
    string path = Path.Combine(folder.Path, "interactive.ttty");
    await ConnectionProfile.CreateSsh("SSH", "127.0.0.1", "tabtty-interactive", port,
        methods: ["password"]).SaveNewAsync(path);
    byte[] rejected = "synthetic-answer"u8.ToArray();
    var malformed = new SshInteraction((_, _) => Task.FromResult(true),
        (_, _) => throw new InvalidOperationException("Unexpected password request."),
        RequestChallenge: (_, _) => Task.FromResult<VaultSecret[]?>([new VaultSecret(rejected)]));
    try
    {
        await using var unexpected = await TerminalSession.ConnectAsync(path, deadline.Token, malformed);
        throw new InvalidOperationException("One response satisfied a two-prompt challenge.");
    }
    catch (InvalidDataException error) when (SessionProtocolErrors.Code(error) == SessionProtocolError.SshAuthenticationReply)
    {
        if (rejected.Any(b => b != 0) || error.ToString().Contains("synthetic-answer", StringComparison.Ordinal))
            throw new InvalidOperationException("An invalid challenge response escaped cleanup.");
    }
    int rounds = 0;
    var interaction = new SshInteraction((_, _) => Task.FromResult(true),
        (_, _) => throw new InvalidOperationException("Interactive authentication requested a stored password."),
        RequestChallenge: (challenge, _) =>
        {
            rounds++;
            if (rounds == 1 && challenge.Prompts is [{ Echo: true }, { Echo: false }])
                return Task.FromResult<VaultSecret[]?>([new VaultSecret("local-user"u8.ToArray()), new VaultSecret([])]);
            if (rounds == 2 && challenge.Prompts is [{ Echo: false }])
                return Task.FromResult<VaultSecret[]?>([new VaultSecret("local-response"u8.ToArray())]);
            throw new InvalidOperationException("Unexpected SSH challenge shape.");
        });
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
    if (rounds != 2) throw new InvalidOperationException("SSH did not finish both challenge rounds.");
}

static async Task DisconnectDuringPrompt(int port, string stage)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
    string path = Path.Combine(folder.Path, "disconnect.ttty");
    await ConnectionProfile.CreateSsh("Disconnect", "127.0.0.1", "tabtty-close-prompt", port,
        password: stage == "vault" ? new CredentialReference("fixture", "password") : null).SaveNewAsync(path);
    var entered = new TaskCompletionSource<CancellationToken>(TaskCreationOptions.RunContinuationsAsynchronously);
    var pending = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
    async Task<T> Hold<T>(T answer, CancellationToken token)
    {
        entered.SetResult(token);
        await pending.Task;
        return answer;
    }
    var interaction = new SshInteraction(
        (_, token) => stage == "host" ? Hold(true, token) : Task.FromResult(true),
        (_, token) => Hold<VaultSecret?>(null, token),
        CheckSavedCredentials: (_, token) => Hold(new SshCredentialAvailability(new Dictionary<string, string>()), token));
    var connection = TerminalSession.ConnectAsync(path, deadline.Token, interaction);
    try
    {
        var prompt = await entered.Task.WaitAsync(deadline.Token);
        try
        {
            await using var unexpected = await connection.WaitAsync(TimeSpan.FromSeconds(3));
            throw new InvalidOperationException("Opened a shell after disconnection.");
        }
        catch (IOException) when (prompt.IsCancellationRequested && !deadline.IsCancellationRequested) { }
    }
    finally
    {
        deadline.Cancel();
        pending.TrySetResult();
    }
    Console.WriteLine($"PASS DisconnectDuringPrompt ({stage})");
}

static async Task CancelPasswordDuringRekey(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
    string path = Path.Combine(folder.Path, "cancel.ttty");
    await ConnectionProfile.CreateSsh("Cancel", "127.0.0.1", "tabtty-rekey-cancel", port).SaveNewAsync(path);
    int decisions = 0;
    bool cancelled = false;
    var interaction = new SshInteraction((_, _) => Task.FromResult(++decisions == 1), async (_, token) =>
    {
        await Task.Delay(650, token);
        cancelled = true;
        return null;
    });
    try
    {
        await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        throw new InvalidOperationException("Opened a shell after password cancellation.");
    }
    catch (SshInteractionCancelledException) when (cancelled && decisions == 1) { }
    Console.WriteLine("PASS Password cancellation discards a pending key change");
}

static async Task RekeyDuringHostDecision(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    string path = Path.Combine(folder.Path, "trust.ttty");
    var profile = ConnectionProfile.CreateSsh("Trust", "127.0.0.1", "test", port);
    var settings = JsonNode.Parse(profile.ToEditorJson())!;
    settings["connection"]!["waitSeconds"] = 2;
    await profile.Edit(settings.ToJsonString()).SaveNewAsync(path);
    int shown = 0;
    var interaction = new SshInteraction(async (_, token) =>
    {
        shown++;
        await Task.Delay(650, token);
        return false;
    }, (_, _) => throw new InvalidOperationException("Credentials requested before approval."));
    try
    {
        await using var unexpected = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        throw new InvalidOperationException("A rejected connection opened a shell.");
    }
    catch (SshInteractionCancelledException) when (shown == 1) { }
    Console.WriteLine("PASS One rejected decision ends the connection during rekey");
}

static async Task IndependentOpenDuringStartup(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(6));
    string path = Path.Combine(folder.Path, "cross.ttty");
    await ConnectionProfile.CreateSsh("Open", "127.0.0.1", "tabtty-cross-open", port).SaveNewAsync(path);
    var interaction = new SshInteraction((_, _) => Task.FromResult(true),
        (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("test"u8.ToArray())));
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
    while (!string.Concat(await session.GetOutputAsync(deadline.Token)).Contains("crossed"))
        if (!await session.ProcessOutputAsync(deadline.Token)) throw new IOException("No shell after crossed OPEN.");
    Console.WriteLine("PASS Final SSH extension at the control limit and crossed channel open preserved the shell");
}

static async Task FailedChannelStartup(int port, string username, SessionProtocolError expected)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(6));
    string path = Path.Combine(folder.Path, "open.ttty");
    await ConnectionProfile.CreateSsh("Open", "127.0.0.1", username, port).SaveNewAsync(path);
    var interaction = new SshInteraction((_, _) => Task.FromResult(true),
        (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("test"u8.ToArray())));
    try
    {
        await using var unexpected = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        throw new InvalidOperationException($"Unexpected shell for {username}.");
    }
    catch (Exception error) when (SessionProtocolErrors.Code(error) == expected)
    {
        Console.WriteLine($"PASS SSH startup {username} reported {expected}");
    }
}

static async Task EndStartupDecision(int port, bool channelClosed, bool duringOpen = false)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(6));
    string path = Path.Combine(folder.Path, "startup.ttty");
    string user = duringOpen ? "tabtty-rekey-open-close" : channelClosed ? "tabtty-rekey-close" : "tabtty-rekey-pty";
    await ConnectionProfile.CreateSsh("Startup", "127.0.0.1", user, port).SaveNewAsync(path);
    int decisions = 0;
    CancellationToken prompt = default;
    var interaction = new SshInteraction(async (_, token) =>
    {
        if (++decisions == 1) return true;
        prompt = token;
        await Task.Delay(channelClosed ? 3000 : 150, token);
        return false;
    }, (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("test"u8.ToArray())));
    try
    {
        await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
    }
    catch (IOException error) when (channelClosed && prompt.IsCancellationRequested &&
        SessionProtocolErrors.Code(error) == SessionProtocolError.SshChannelClosed)
    {
        Console.WriteLine("PASS Terminal close cancels startup trust approval");
        return;
    }
    catch (SshInteractionCancelledException) when (!channelClosed && decisions == 2)
    {
        Console.WriteLine("PASS Startup key rejection remains an interaction cancellation");
        return;
    }
    throw new InvalidOperationException("The startup trust decision did not end correctly.");
}

static void CheckSshAuthenticationLayout()
{
    static void CheckFields<T>(int start, params string[] names) where T : struct
    {
        for (int i = 0; i < names.Length; i++)
            if (Marshal.OffsetOf<T>(names[i]) != start + 4 * i)
                throw new InvalidOperationException($"Wrong SSH {typeof(T).Name} offset for {names[i]}.");
    }

    if (Marshal.SizeOf<SshAuthProgress.State>() != 36 || Marshal.SizeOf<SshSessionWire.AuthDriver>() != 76)
        throw new InvalidOperationException("SSH authentication ABI requires a 36-byte state and a 76-byte driver.");
    CheckFields<SshAuthProgress.State>(0, "Passwords", "Probes", "StageProbe", "Conversations", "Rounds",
        "Stages", "PasswordUsed", "KeyUsed", "ChangeRequired");
    CheckFields<SshSessionWire.AuthDriver>(0, "Counters");
    CheckFields<SshSessionWire.AuthDriver>(36, "Started", "Action", "Offered", "Skipped", "Unavailable",
        "Keys", "PasswordRequests", "Index", "Alternative", "PadCredentials");
    Console.WriteLine("PASS SSH authentication state and driver sizes and offsets");
}

static void CheckSshChannelLayout()
{
    // The Rust side tests the same ABI, including both nested identities.
    string[] fields = ["Next", "Active", "TerminalPending", "TransferPending", "TerminalState",
        "TerminalPeer", "TransferState", "TransferPeer", "Waiting"];
    int size = Marshal.SizeOf<NativeSshMux.Channels>();
    if (size != 36) throw new InvalidOperationException($"SSH Channels ABI requires 36 bytes, got {size}.");
    for (int i = 0; i < fields.Length; i++)
        if (Marshal.OffsetOf<NativeSshMux.Channels>(fields[i]) != i * 4)
            throw new InvalidOperationException($"Wrong SSH Channels offset for {fields[i]}.");
    Console.WriteLine("PASS SSH Channels size and all nine offsets");

    if (Marshal.SizeOf<SshSendProgress.Counts>() != 20 || Marshal.SizeOf<SshSendProgress.Cursor>() != 40 ||
        Marshal.OffsetOf<SshSendProgress.Counts>(nameof(SshSendProgress.Counts.Confirmed)) != 0 ||
        Marshal.OffsetOf<SshSendProgress.Counts>(nameof(SshSendProgress.Counts.Pending)) != 4 ||
        Marshal.OffsetOf<SshSendProgress.Counts>(nameof(SshSendProgress.Counts.Uncertain)) != 8 ||
        Marshal.OffsetOf<SshSendProgress.Counts>(nameof(SshSendProgress.Counts.Settled)) != 12 ||
        Marshal.OffsetOf<SshSendProgress.Counts>(nameof(SshSendProgress.Counts.Result)) != 16 ||
        Marshal.OffsetOf<SshSendProgress.Cursor>(nameof(SshSendProgress.Cursor.Counts)) != 0 ||
        Marshal.OffsetOf<SshSendProgress.Cursor>(nameof(SshSendProgress.Cursor.Generation)) != 24 ||
        Marshal.OffsetOf<SshSendProgress.Cursor>(nameof(SshSendProgress.Cursor.Reserved)) != 32 ||
        Marshal.OffsetOf<SshSendProgress.Cursor>(nameof(SshSendProgress.Cursor.FinalPacket)) != 36)
        throw new InvalidOperationException("SSH send progress layout differs from the native ABI.");
    Console.WriteLine("PASS SSH send progress sizes and all nine offsets");
}

static async Task PreserveApprovedOutputAcrossRekeys(int port, bool duringOpen = false)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
    string path = Path.Combine(folder.Path, "history.ttty");
    string user = duringOpen ? "tabtty-rekey-open-history" : "tabtty-rekey-history";
    await ConnectionProfile.CreateSsh("History", "127.0.0.1", user, port, recordRaw: true)
        .SaveNewAsync(path);
    var profile = System.Text.Json.Nodes.JsonNode.Parse(await File.ReadAllTextAsync(path))!;
    var logs = Path.Combine(folder.Path, "logs");
    profile["logging"]!["directory"] = logs;
    await File.WriteAllTextAsync(path, profile.ToJsonString());
    int decisions = 0;
    long baseline = ApplicationResources.Receive.Used;
    long held = 0;
    var interaction = new SshInteraction(async (_, token) =>
    {
        if (++decisions == 1) return true;
        await Task.Delay(decisions == 2 ? 750 : 150, token);
        held = Math.Max(held, ApplicationResources.Receive.Used - baseline);
        return decisions == 2;
    }, (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("test"u8.ToArray())));
    string output = "";
    try
    {
        await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        while (await session.ReadOutputAsync(deadline.Token) is { } rows) output = string.Concat(rows);
    }
    catch (SshInteractionCancelledException) when (decisions == 3)
    {
        if (held > 2 * 1024 * 1024 || ApplicationResources.Receive.Used != baseline)
            throw new IOException($"Rekey receive reservation peaked at {held} bytes with {ApplicationResources.Receive.Used - baseline} left.");
        if ((!duringOpen && output != "trusted") || await File.ReadAllTextAsync(Directory.GetFiles(logs).Single()) != "trusted")
            throw new InvalidOperationException($"Expected only the approved output, got '{output}'.");
        Console.WriteLine(duringOpen ? "PASS Approved startup output reaches Raw before the next rejection" :
            "PASS Approved rekey output reaches the terminal and Raw before the next rejection");
        return;
    }
    throw new InvalidOperationException("Expected rejection of the third host key.");
}

static async Task DisconnectAtRekeyAfterShell(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
    string path = Path.Combine(folder.Path, "shell.ttty");
    await ConnectionProfile.CreateSsh("Shell", "127.0.0.1", "tabtty-rekey-disconnect", port).SaveNewAsync(path);
    var started = new TaskCompletionSource<CancellationToken>(TaskCreationOptions.RunContinuationsAsynchronously);
    var decision = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
    string? original = null;
    var interaction = new SshInteraction((host, token) =>
    {
        if (original is null) { original = host.Fingerprint; return Task.FromResult(true); }
        if (original == host.Fingerprint) throw new InvalidOperationException("Redundant trust decision.");
        started.SetResult(token);
        return decision.Task;
    }, (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("test"u8.ToArray())));
    try
    {
        await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        var token = await started.Task.WaitAsync(deadline.Token);
        var invalidated = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        using var registration = token.Register(() => invalidated.TrySetResult());
        await invalidated.Task.WaitAsync(TimeSpan.FromSeconds(3));
        decision.SetResult(true);
        while (await session.ProcessOutputAsync(deadline.Token)) { }
    }
    catch (IOException error) when (SessionProtocolErrors.Code(error) == SessionProtocolError.SshRemoteDisconnect &&
        decision.Task.IsCompletedSuccessfully)
    {
        Console.WriteLine("PASS Disconnect invalidates established rekey approval");
        return;
    }
    finally { decision.TrySetResult(true); }
    throw new InvalidOperationException("The rekey disconnect was not reported.");
}

static async Task ApproveRotatedKey(int port, string username)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    string path = Path.Combine(folder.Path, "rekey.ttty");
    var profile = ConnectionProfile.CreateSsh("Rekey", "127.0.0.1", username, port);
    var settings = JsonNode.Parse(profile.ToEditorJson())!;
    settings["connection"]!["waitSeconds"] = 2;
    await profile.Edit(settings.ToJsonString()).SaveNewAsync(path);
    var approved = new List<string>();
    var interaction = new SshInteraction(async (host, token) =>
    {
        if (approved.Count != 0) await Task.Delay(username == "tabtty-rekey-auth" ? 500 : 2500, token);
        approved.Add(host.Fingerprint);
        return true;
    }, (_, _) => approved.Count == (username is "tabtty-rekey-pty" or "tabtty-rekey-shell" ? 1 : 2)
        ? Task.FromResult<VaultSecret?>(new VaultSecret("test"u8.ToArray()))
        : throw new InvalidOperationException("Credential released before rekey approval."));
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
    if (approved.Count != 2 || approved[0] == approved[1])
        throw new InvalidOperationException("Expected one approval for each distinct host key.");
    Console.WriteLine($"PASS {username} accepted the reply after approval");
}

static async Task RemoteExitInformationPreservesOutput(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
    foreach (var (user, expected) in new[] { ("tabtty-status", "exit-status: 37"), ("tabtty-signal", "exit-signal: TERM") })
    {
        string path = Path.Combine(folder.Path, user + ".ttty");
        var profile = ConnectionProfile.CreateSsh(user, "127.0.0.1", user, port, methods: ["password"], recordRaw: true);
        var settings = JsonNode.Parse(profile.ToEditorJson())!;
        settings["connection"]!["waitSeconds"] = 1;
        await profile.Edit(settings.ToJsonString()).SaveNewAsync(path);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("test"u8.ToArray())));
        await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        if (session.ConnectionDetails.Contains("exit-")) throw new InvalidOperationException("Invented a remote result.");
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "finish"), deadline.Token);
        IReadOnlyList<string>? last = null;
        while (await session.ReadOutputAsync(deadline.Token) is { } rows) last = rows;
        await session.DisposeAsync();
        if (last is null || !last.SequenceEqual(new[] { "after notification" }))
            throw new InvalidOperationException("Exit information changed terminal output.");
        if (!session.ConnectionDetails.Contains(expected))
            throw new InvalidOperationException($"Missing retained {expected}.");
    }
    string[] logs = Directory.GetFiles(folder.Path, "*.raw.tttylog", SearchOption.AllDirectories);
    if (logs.Length != 2) throw new IOException("Missing remote exit recording.");
    foreach (string file in logs)
        ExpectBytes(await File.ReadAllBytesAsync(file), "after notification"u8.ToArray());
    Console.WriteLine("PASS AuthenticationApprovalAndRemoteExitInformation");
}

static VaultSecret SshFixtureKey()
{
    string? fixture = Environment.GetEnvironmentVariable("TABTTY_INTEROP_USER_KEY");
    return new VaultSecret(fixture is null ? Convert.FromHexString(
        "302E020100300506032B6570042204209D61B19DEFFD5A60BA844AF492EC2CC44449C5697B326919703BAC031CAE7F60") :
        File.ReadAllBytes(fixture + ".der"));
}

static async Task PublicKeyAfterPasswordFactor(int port)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    string path = Path.Combine(folder.Path, "reprobe.ttty");
    await ConnectionProfile.CreateSsh("Retry", "127.0.0.1", "tabtty-reprobe", port,
        methods: ["publicKey", "password"]).SaveNewAsync(path);
    int keys = 0, passwords = 0;
    var interaction = new SshInteraction((_, _) => Task.FromResult(true), (_, _) =>
    {
        passwords++;
        return Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray()));
    }, RequestPrivateKey: (_, _) =>
    {
        keys++;
        return Task.FromResult<VaultSecret?>(SshFixtureKey());
    });
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
    if (!session.AcceptsInput || keys != 1 || passwords != 1)
        throw new InvalidOperationException("A new authentication stage must reuse the selected key.");
    Console.WriteLine("PASS PublicKeyAfterPasswordFactor");
}

static async Task PasswordAfterAnotherFactor(int port, bool expired)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    string path = Path.Combine(folder.Path, "retry.ttty");
    var saved = new CredentialReference("test password", "password");
    await ConnectionProfile.CreateSsh("Retry", "127.0.0.1", expired ? "tabtty-expired" : "tabtty-rejected", port,
        password: saved, methods: ["password", "publicKey"]).SaveNewAsync(path);
    int passwords = 0, keys = 0;
    var interaction = new SshInteraction((_, _) => Task.FromResult(true), (request, _) =>
    {
        passwords++;
        if (request.Attempt != passwords || request.SavedPassword != (passwords == 1 ? saved : null))
            throw new InvalidOperationException("Rejected password offered again after partial success.");
        if (expired && passwords != 1) throw new InvalidOperationException("Expired password requested again after partial success.");
        return Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray()));
    }, RequestPrivateKey: (_, _) =>
    {
        keys++;
        return Task.FromResult<VaultSecret?>(SshFixtureKey());
    });
    try
    {
        await using var unexpected = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        throw new InvalidOperationException("Partial authentication opened a shell.");
    }
    catch (IOException error) when (keys == 1 && (expired
        ? SessionProtocolErrors.Code(error) == SessionProtocolError.SshPasswordChange && passwords == 1
        : SessionProtocolErrors.Code(error) == SessionProtocolError.SshAuthenticationFailed && passwords == 4)) { }
    Console.WriteLine($"PASS PasswordAfterAnotherFactor (expired={expired})");
}

static async Task SshPublicKeySignatureIsVerifiedByThePeer(int port, bool secondFactor = false, bool cancelFactor = false)
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
    string path = Path.Combine(folder.Path, "public-key.ttty");
    await ConnectionProfile.CreateSsh("SSH key", "127.0.0.1", secondFactor ? "tabtty-mfa" : "tabtty-key", port,
        methods: ["publicKey"]).SaveNewAsync(path);
    int keys = 0, challenges = 0;
    var interaction = new SshInteraction((_, _) => Task.FromResult(true),
        (_, _) => throw new InvalidOperationException("Public-key authentication requested a password."),
        RequestChallenge: (challenge, _) =>
        {
            if (!secondFactor || keys != 1 || challenge.Prompts is not [{ Echo: false }])
                throw new InvalidOperationException("Unexpected second factor.");
            challenges++;
            return Task.FromResult<VaultSecret[]?>(cancelFactor ? null : [new VaultSecret("local-second-factor"u8.ToArray())]);
        }, RequestPrivateKey: (_, _) =>
        {
            keys++;
            return Task.FromResult<VaultSecret?>(SshFixtureKey());
        });
    try
    {
        await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        if (cancelFactor || !session.AcceptsInput) throw new InvalidOperationException("Wrong shell readiness after authentication.");
    }
    catch (SshInteractionCancelledException) when (cancelFactor) { }
    if (keys != 1 || challenges != (secondFactor ? 1 : 0)) throw new InvalidOperationException("Wrong SSH credential sequence.");
}

static async Task VaultEditsUseNamesAndRestoreAnOlderPasswordGeneration()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "edit-vault.tttykey");
    string backup = Path.Combine(folder.Path, "backup.tttykey");
    const string oldMaster = "Original vault master passphrase";
    const string newMaster = "Test master 14";
    const string renamed = "Renamed";
    const string third = "Third";
    Guid vaultId = Guid.NewGuid();
    byte[] duplicatePayload = JsonSerializer.SerializeToUtf8Bytes(new
    {
        schemaVersion = 1, vaultId, entries = Enumerable.Repeat(new
        {
            kind = "password", name = renamed, passwordUtf8 = "b25l",
        }, 2),
    });
    try
    {
        _ = VaultPayload.Read(duplicatePayload, vaultId, null, out _, out _);
        throw new InvalidOperationException("An authenticated payload could contain multiple entries with the same name.");
    }
    catch (InvalidDataException) { }
    byte[] legacyPayload = JsonSerializer.SerializeToUtf8Bytes(new
    {
        schemaVersion = 1, vaultId, entries = new[]
        {
            new { kind = "password", name = renamed, username = "operator", passwordUtf8 = "b25l" },
        },
    });
    try
    {
        _ = VaultPayload.Read(legacyPayload, vaultId, null, out _, out _);
        throw new InvalidOperationException("A legacy vault username field was accepted.");
    }
    catch (InvalidDataException) { }
    using (var vault = await CredentialVault.CreateAsync(path, oldMaster.AsMemory()))
    {
        try
        {
            await vault.AddPasswordAsync("", "unused"u8.ToArray());
            throw new InvalidOperationException("An empty credential name was accepted.");
        }
        catch (ArgumentException) { }
        string first = await vault.AddPasswordAsync("First", "one"u8.ToArray());
        string second = await vault.AddPasswordAsync("Second", "two"u8.ToArray());
        await vault.AddPasswordAsync(third, "three"u8.ToArray());
        try
        {
            await vault.UpdateEntryAsync(first, third);
            throw new InvalidOperationException("A rename accepted a duplicate name.");
        }
        catch (DuplicateCredentialNameException) { }
        await vault.DeleteEntryAsync(second);
        long preRenameRevision = vault.Revision;
        await vault.UpdateEntryAsync(first, renamed, "new-one"u8.ToArray());
        try
        {
            using var missing = await vault.GetPasswordAsync(first);
            throw new InvalidOperationException("The old name still resolved after rename.");
        }
        catch (CredentialLookupException error) when (error.Code == MacroErrorCode.CredentialUnavailable) { }
        await vault.AddPasswordAsync(first, "new item at old name"u8.ToArray());
        using (VaultSecret replacement = await vault.GetPasswordAsync(first))
            ExpectBytes(replacement.Bytes.ToArray(), "new item at old name"u8.ToArray());
        try
        {
            await vault.DeleteEntryAsync(first, preRenameRevision);
            throw new InvalidOperationException("A stale operation affected a new item with the same name.");
        }
        catch (InvalidOperationException error) when (error.Message.Contains("revision", StringComparison.Ordinal)) { }
        await vault.DeleteEntryAsync(first);
        await vault.AddPasswordAsync("renamed", "lowercase"u8.ToArray());
        using (VaultSecret lower = await vault.GetPasswordAsync("renamed"))
            ExpectBytes(lower.Bytes.ToArray(), "lowercase"u8.ToArray());
        await vault.DeleteEntryAsync("renamed");
        var entries = await vault.ListEntriesAsync();
        if (!entries.Select(entry => entry.Name).SequenceEqual(new[] { renamed, third }))
            throw new InvalidOperationException("Vault edits did not preserve the expected names and entry order.");
        using (VaultSecret secret = await vault.GetPasswordAsync(renamed))
            ExpectBytes(secret.Bytes.ToArray(), "new-one"u8.ToArray());
        await vault.BackupAsync(backup);
        await vault.ChangeMasterPasswordAsync(newMaster.AsMemory());
    }
    try
    {
        using var old = await CredentialVault.UnlockAsync(path, oldMaster.AsMemory());
        throw new InvalidOperationException("A changed vault still accepted its old master password.");
    }
    catch (CryptographicException) { }
    using (var vault = await CredentialVault.UnlockAsync(path, newMaster.AsMemory()))
    {
        await vault.DeleteEntryAsync(renamed);
        await vault.RestoreAsync(backup, oldMaster.AsMemory());
        using VaultSecret secret = await vault.GetPasswordAsync(renamed);
        ExpectBytes(secret.Bytes.ToArray(), "new-one"u8.ToArray());
    }
    using var restored = await CredentialVault.UnlockAsync(path, oldMaster.AsMemory());
    if (!(await restored.ListEntriesAsync()).Select(entry => entry.Name).SequenceEqual(new[] { renamed, third }) ||
        Directory.GetFiles(folder.Path, "*.recovery-*.tttykey").Length != 1)
        throw new InvalidOperationException("Restore did not preserve the previous encrypted generation.");
}

static async Task SshVaultFallbackUsesAllowedMethodsAsync(int port)
{
    using var folder = new TemporaryDirectory();
    using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(25));
    var token = timeout.Token;
    string path = Path.Combine(folder.Path, "fallback.ttty");
    const string account = "tabtty-auth-fallback";
    var profile = ConnectionProfile.CreateSsh("Fallback", "127.0.0.1", account, port,
        methods: ["publicKey", "password"], allowKeyboardInteractive: false);
    await profile.SaveNewAsync(path, token);
    int passwords = 0, pickers = 0, notices = 0;
    var interaction = new SshInteraction((_, _) => Task.FromResult(true), (request, _) =>
    {
        if (request.Username != account || request.SavedPassword is not null || request.Attempt != 1)
            throw new InvalidOperationException("SSH fallback changed the account or the configured password source.");
        passwords++;
        return Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray()));
    }, RequestPrivateKey: (request, _) =>
    {
        if (!request.CanTryAnotherMethod) throw new InvalidOperationException("The offered password was not available as an alternative.");
        pickers++;
        throw new SshMethodUnavailableException("No eligible private key");
    }, CredentialNotice: _ => notices++);

    await using (var session = await TerminalSession.ConnectAsync(path, token, interaction)) session.Disconnect();
    if (passwords != 1 || pickers != 1 || notices != 1)
        throw new InvalidOperationException("A locally unavailable key did not advance the same SSH attempt.");

    string savedPath = Path.Combine(folder.Path, "fallback-saved.ttty");
    var reference = new CredentialReference("configured test key", "privateKey");
    await ConnectionProfile.CreateSsh("Fallback saved", "127.0.0.1", account, port,
        methods: ["publicKey", "password"], privateKey: reference).SaveNewAsync(savedPath, token);
    var missing = interaction with
    {
        CheckSavedCredentials = (request, _) =>
        {
            if (request.PrivateKey != reference)
                throw new InvalidOperationException("SSH did not preflight the profile's exact key reference.");
            return Task.FromResult(new SshCredentialAvailability(new Dictionary<string, string> { ["publicKey"] = "Vault missing" }));
        }
    };
    await using (var session = await TerminalSession.ConnectAsync(savedPath, token, missing)) session.Disconnect();
    if (passwords != 2 || pickers != 1 || notices != 2)
        throw new InvalidOperationException("A saved key with an unavailable vault was still requested.");

    using var vault = await CredentialVault.CreateAsync(Path.Combine(folder.Path, "shared.tttykey"),
        "Shared test vault master password".AsMemory(), token);
    string name = await vault.AddPasswordAsync("shared password", "local-test-password"u8.ToArray(), token);
    var savedPassword = new CredentialReference(name, "password");
    foreach (string username in new[] { account, "tabtty-interop" })
    {
        string profilePath = Path.Combine(folder.Path, username + ".ttty");
        await ConnectionProfile.CreateSsh(username, "127.0.0.1", username, port, password: savedPassword)
            .SaveNewAsync(profilePath, token);
        var shared = new SshInteraction((_, _) => Task.FromResult(true), (request, ct) =>
        {
            if (request.Username != username || request.SavedPassword != savedPassword)
                throw new InvalidOperationException("The saved password changed the profile's SSH username.");
            return ReadPasswordAsync(ct);
        }, CheckSavedCredentials: (request, _) =>
        {
            if (request.Password != savedPassword || request.PrivateKey is not null)
                throw new InvalidOperationException("SSH did not preflight the profile's exact password reference.");
            return Task.FromResult(new SshCredentialAvailability(new Dictionary<string, string>()));
        });
        // The early-data fixture also checks the initial PTY size for the shared interop account.
        await using var session = await TerminalSession.ConnectAsync(profilePath, token, shared,
            viewport: _ => Task.FromResult((120, 40)));
        session.Disconnect();
    }

    async Task<VaultSecret?> ReadPasswordAsync(CancellationToken ct) => await vault.GetPasswordAsync(name, ct);
}

static async Task VaultRecoveryVerifiesBackupBeforeReplacingDamage()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "target.tttykey");
    string backup = Path.Combine(folder.Path, "backup.tttykey");
    const string master = "Recovery test master passphrase";
    Guid id;
    string entry;
    using (var original = await CredentialVault.CreateAsync(path, master.AsMemory()))
    {
        id = original.Id;
        entry = await original.AddPasswordAsync("Test", "value"u8.ToArray());
        await original.BackupAsync(backup);
    }
    byte[] newer = await File.ReadAllBytesAsync(path);
    newer[9] = 2;
    await File.WriteAllBytesAsync(path, newer);
    try
    {
        using var rejected = await CredentialVault.RecoverAsync(path, backup, master.AsMemory());
        throw new InvalidOperationException("Recovery overwrote a newer container.");
    }
    catch (InvalidDataException) { }
    ExpectBytes(await File.ReadAllBytesAsync(path), newer);
    byte[] damaged = "truncated vault"u8.ToArray();
    await File.WriteAllBytesAsync(path, damaged);
    try
    {
        using var rejected = await CredentialVault.RecoverAsync(path, backup, "Wrong recovery passphrase".AsMemory());
        throw new InvalidOperationException("Recovery accepted a wrong backup password.");
    }
    catch (CryptographicException) { }
    ExpectBytes(await File.ReadAllBytesAsync(path), damaged);
    using (var recovered = await CredentialVault.RecoverAsync(path, backup, master.AsMemory()))
    {
        if (recovered.Id != id) throw new InvalidOperationException("Recovery changed the vault identity.");
        using VaultSecret secret = await recovered.GetPasswordAsync(entry);
        ExpectBytes(secret.Bytes.ToArray(), "value"u8.ToArray());
    }
    ExpectBytes(await File.ReadAllBytesAsync(path), await File.ReadAllBytesAsync(backup));
    string preserved = Directory.GetFiles(folder.Path, "*.recovery-*.tttykey").Single();
    ExpectBytes(await File.ReadAllBytesAsync(preserved), damaged);
}

static async Task VaultInitializesAnEmptyFileAndArchivesItsEncryptedContents()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "credentials.tttykey");
    const string master = "e\u0301abcdefghijklm";
    try
    {
        using var tooShort = await CredentialVault.CreateAsync(path, master.AsMemory(0, master.Length - 1));
        throw new InvalidOperationException("A vault accepted a master password with 13 normalized characters.");
    }
    catch (ArgumentException) { }
    await File.WriteAllBytesAsync(path, []);
    Guid vaultId;
    string entryName;
    VaultFileEvidence originalEmpty = CredentialVault.InspectFile(path)!;
    using (var initialized = await CredentialVault.InitializeEmptyAsync(path, master.AsMemory(), originalEmpty))
    {
        vaultId = initialized.Id;
        entryName = await initialized.AddPasswordAsync("Test", "test-secret"u8.ToArray());
    }
    byte[] encrypted = await File.ReadAllBytesAsync(path);
    try
    {
        using var replaced = await CredentialVault.InitializeEmptyAsync(path, master.AsMemory(), originalEmpty);
        throw new InvalidOperationException("Empty-file initialization replaced an existing encrypted vault.");
    }
    catch (IOException) { }
    ExpectBytes(await File.ReadAllBytesAsync(path), encrypted);
    string archived = CredentialVault.ArchiveFile(path) ??
        throw new InvalidOperationException("The existing vault was not archived.");
    if (File.Exists(path) || Path.GetDirectoryName(archived) != folder.Path)
        throw new InvalidOperationException("Archiving did not leave the configured path free in the same folder.");
    ExpectBytes(await File.ReadAllBytesAsync(archived), encrypted);
    using (var preserved = await CredentialVault.UnlockAsync(archived, "\u00e9abcdefghijklm".AsMemory()))
    {
        using VaultSecret secret = await preserved.GetPasswordAsync(entryName);
        ExpectBytes(secret.Bytes.ToArray(), "test-secret"u8.ToArray());
    }
    using var replacement = await CredentialVault.CreateAsync(path, master.AsMemory());
    if (replacement.Id == vaultId || (await replacement.ListEntriesAsync()).Count != 0)
        throw new InvalidOperationException("The new vault inherited the archived vault's identity or entries.");
}

static async Task VaultImportsAnEncryptedOpenSshKey(string fixture)
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "openssh-key.tttykey");
    using var vault = await CredentialVault.CreateAsync(path, "OpenSSH key test master password".AsMemory());
    try
    {
        await vault.ImportPrivateKeyAsync("OpenSSH fixture", fixture);
        throw new InvalidOperationException("Encrypted OpenSSH import did not request its passphrase.");
    }
    catch (PrivateKeyPassphraseRequiredException) { }
    string entryName = await vault.ImportPrivateKeyAsync("OpenSSH fixture", fixture, passphrase: "import-test-passphrase"u8.ToArray());
    var entry = (await vault.ListEntriesAsync()).Single();
    string[] publicFile = (await File.ReadAllTextAsync(fixture + ".pub")).Split(' ', StringSplitOptions.RemoveEmptyEntries);
    string expected = "SHA256:" + Convert.ToBase64String(SHA256.HashData(Convert.FromBase64String(publicFile[1]))).TrimEnd('=');
    if (entry.Name != entryName || entry.Fingerprint != expected)
        throw new InvalidOperationException("OpenSSH import changed the independently generated key.");
    using VaultSecret material = await vault.GetPrivateKeyAsync(entryName);
    if (material.Bytes.IsEmpty) throw new InvalidOperationException("OpenSSH import did not retain the key.");
}

static async Task VaultImportsAnEncryptedIndependentPrivateKey(string fixture)
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "encrypted-key.tttykey");
    string source = Path.Combine(folder.Path, "source.der");
    string suffix = Environment.GetEnvironmentVariable("TABTTY_KEY_SOURCE_SUFFIX") ?? ".encrypted";
    await File.WriteAllBytesAsync(source, await File.ReadAllBytesAsync(fixture + suffix));
    using var vault = await CredentialVault.CreateAsync(path, "Encrypted key test master password".AsMemory());
    try
    {
        await vault.ImportPrivateKeyAsync("Fixture", source);
        throw new InvalidOperationException("Encrypted-key import did not request its passphrase.");
    }
    catch (PrivateKeyPassphraseRequiredException) { }
    try
    {
        await vault.ImportPrivateKeyAsync("Fixture", source, passphrase: "wrong-passphrase"u8.ToArray());
        throw new InvalidOperationException("Encrypted-key import accepted a wrong passphrase.");
    }
    catch (CryptographicException) { }
    if ((await vault.ListEntriesAsync()).Count != 0)
        throw new InvalidOperationException("A failed import changed the vault.");
    string entry = await vault.ImportPrivateKeyAsync("Fixture", source, passphrase: "import-test-passphrase"u8.ToArray());
    File.Delete(source);
    try
    {
        await vault.AddPasswordAsync(entry, "duplicate name"u8.ToArray());
        throw new InvalidOperationException("A password reused a private-key name.");
    }
    catch (DuplicateCredentialNameException) { }
    using VaultSecret material = await vault.GetPrivateKeyAsync(entry);
    var imported = (await vault.ListEntriesAsync()).Single();
    string expected = "SHA256:" + Convert.ToBase64String(
        SHA256.HashData(await File.ReadAllBytesAsync(fixture + ".pubblob"))).TrimEnd('=');
    if (imported.Fingerprint != expected || material.Bytes.IsEmpty)
        throw new InvalidOperationException("Encrypted-key import lost its independent public identity.");
}

static async Task VaultReplacesKeysAndDeletesSelectedEntries()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "edit.tttykey");
    string source = Path.Combine(folder.Path, "key.der");
    const string master = "Portable key test passphrase";
    // RFC 8032 section 7.1 test seeds in RFC 8410 PrivateKeyInfo envelopes.
    byte[] original = Convert.FromHexString(
        "302E020100300506032B6570042204209D61B19DEFFD5A60BA844AF492EC2CC44449C5697B326919703BAC031CAE7F60");
    byte[] replacement = Convert.FromHexString(
        "302E020100300506032B6570042204204CCD089B28FF96DA9DB6C346EC114E0F5B8A319F35ABA624DA8CF6ED4FB8A6FB");
    await File.WriteAllBytesAsync(source, original);
    using var vault = await CredentialVault.CreateAsync(path, master.AsMemory());
    await vault.AddPasswordAsync("First", "first"u8.ToArray());
    string keyName = await vault.ImportPrivateKeyAsync("Shared key", source);
    var before = (await vault.ListEntriesAsync()).Single(entry => entry.Name == keyName);
    await vault.AddPasswordAsync("Keep", "keep"u8.ToArray());
    await vault.AddPasswordAsync("Last", "last"u8.ToArray());
    long revision = vault.Revision;

    await File.WriteAllBytesAsync(source, "invalid key"u8.ToArray());
    using (var invalid = CredentialVault.ReadPrivateKeySource(source))
    {
        try
        {
            await vault.ReplacePrivateKeySourceAsync(keyName, keyName, invalid, null, revision);
            throw new InvalidOperationException("An invalid replacement key was accepted.");
        }
        catch (Exception error) when (error is InvalidDataException or CryptographicException) { }
    }
    using (VaultSecret saved = await vault.GetPrivateKeyAsync(keyName))
        ExpectBytes(saved.Bytes.ToArray(), original);
    if (vault.Revision != revision) throw new InvalidOperationException("Invalid replacement published a new revision.");

    await File.WriteAllBytesAsync(source, replacement);
    using (var acquired = CredentialVault.ReadPrivateKeySource(source))
        await vault.ReplacePrivateKeySourceAsync(keyName, keyName, acquired, null, revision);
    File.Delete(source);
    var after = (await vault.ListEntriesAsync()).Single(entry => entry.Name == keyName);
    if (after.Kind != before.Kind || after.PublicType != before.PublicType || after.Fingerprint == before.Fingerprint)
        throw new InvalidOperationException("Key replacement left the wrong public metadata.");
    using (var reopened = await CredentialVault.UnlockAsync(path, master.AsMemory()))
    using (VaultSecret saved = await reopened.GetPrivateKeyAsync(keyName))
        ExpectBytes(saved.Bytes.ToArray(), replacement);

    revision = vault.Revision;
    try
    {
        await vault.DeleteEntriesAsync(["First", "Missing"], revision);
        throw new InvalidOperationException("Deletion accepted a missing entry.");
    }
    catch (KeyNotFoundException) { }
    if (vault.Revision != revision || (await vault.ListEntriesAsync()).Count != 4)
        throw new InvalidOperationException("A failed deletion changed part of the selected set.");
    await vault.DeleteEntriesAsync(["First", keyName, "Last"], revision);
    if (vault.Revision != revision + 1 || (await vault.ListEntriesAsync()).Single().Name != "Keep")
        throw new InvalidOperationException("Bulk deletion did not remove exactly the selected set in one revision.");
}

static async Task VaultImportsAnIndependentEd25519Key()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "keys.tttykey");
    string source = Path.Combine(folder.Path, "key.der");
    // RFC 8032 section 7.1 test key, in the RFC 8410 PrivateKeyInfo envelope.
    byte[] der = Convert.FromHexString(
        "302E020100300506032B6570042204209D61B19DEFFD5A60BA844AF492EC2CC44449C5697B326919703BAC031CAE7F60");
    await File.WriteAllBytesAsync(source, der);
    const string master = "Portable key test passphrase";
    string entry;
    using (var vault = await CredentialVault.CreateAsync(path, master.AsMemory()))
    {
        using var acquired = CredentialVault.ReadPrivateKeySource(source);
        long reviewedRevision = vault.Revision;
        await File.WriteAllBytesAsync(source, "incompatible external replacement"u8.ToArray());
        string other = await vault.AddPasswordAsync("Other entry", "test password"u8.ToArray());
        try
        {
            await vault.ImportPrivateKeySourceAsync("Stale key", acquired, expectedRevision: reviewedRevision);
            throw new InvalidOperationException("Import accepted an obsolete vault revision.");
        }
        catch (InvalidOperationException error) when (error.Message == "The reviewed vault revision changed before the operation.") { }
        entry = await vault.ImportPrivateKeySourceAsync("Fixture key", acquired, expectedRevision: vault.Revision);
        if (!(await File.ReadAllBytesAsync(source)).AsSpan().SequenceEqual("incompatible external replacement"u8))
            throw new InvalidOperationException("Import mutated the external source file.");
        await vault.DeleteEntryAsync(other);
        try
        {
            using var deleted = await vault.GetPasswordAsync(other);
            throw new InvalidOperationException("A deleted reference still resolved after import.");
        }
        catch (CredentialLookupException) { }
        File.Delete(source);
    }
    using var reopened = await CredentialVault.UnlockAsync(path, master.AsMemory());
    var saved = (await reopened.ListEntriesAsync()).Single();
    if (saved.Name != entry || saved.Kind != "privateKey" || saved.PublicType != "ssh-ed25519" ||
        saved.Fingerprint != "SHA256:" + Convert.ToBase64String(SHA256.HashData(Convert.FromHexString(
            "0000000B7373682D6564323535313900000020D75A980182B10AB7D54BFED3C964073A0EE172F3DAA62325AF021A68F707511A"))).TrimEnd('='))
        throw new InvalidOperationException("Imported key metadata does not match the independent public-key vector.");
    using VaultSecret key = await reopened.GetPrivateKeyAsync(entry);
    ExpectBytes(key.Bytes.ToArray(), der);

    using (var file = new FileStream(source, FileMode.CreateNew)) file.SetLength(1024 * 1024);
    var sources = new List<CredentialVault.PrivateKeySource>();
    try
    {
        for (int index = 0; index < 8; index++) sources.Add(CredentialVault.ReadPrivateKeySource(source));
        try
        {
            using var excess = CredentialVault.ReadPrivateKeySource(source);
            throw new InvalidOperationException("A ninth source bypassed the secret-input budget.");
        }
        catch (ResourceLimitException) { }
    }
    finally
    {
        foreach (var sourceOwner in sources) sourceOwner.Dispose();
    }
    using var admittedAgain = CredentialVault.ReadPrivateKeySource(source);
}

static async Task VaultCopyUnlocksAndRejectsTampering()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "vault.tttykey");
    string copy = Path.Combine(folder.Path, "portable.tttykey");
    const string master = "A portable vault passphrase";
    string entry;
    using (var vault = await CredentialVault.CreateAsync(path, master.AsMemory()))
    {
        entry = await vault.AddPasswordAsync("Test credential", "sécret"u8.ToArray());
        await vault.BackupAsync(copy);
    }
    File.Delete(path);
    using (var vault = await CredentialVault.UnlockAsync(copy, master.AsMemory()))
    using (var secret = await vault.GetPasswordAsync(entry))
        ExpectBytes(secret.Bytes.ToArray(), "sécret"u8.ToArray());
    byte[] damaged = await File.ReadAllBytesAsync(copy);
    damaged[^1] ^= 1;
    await File.WriteAllBytesAsync(copy, damaged);
    try
    {
        using var vault = await CredentialVault.UnlockAsync(copy, master.AsMemory());
        throw new InvalidOperationException("Vault accepted an altered payload tag.");
    }
    catch (CryptographicException) { }
}

static void ReflowPreservesWideCellsAndHardBoundaries()
{
    var output = new TerminalOutput(columns: 4);
    output.Receive(TerminalReceiveSource.Data, "AあBC\r\nD"u8);
    TerminalSnapshot original = output.GetRows();
    TerminalMatch before = original.Find("あBC", matchCase: true)!.Value;
    output.Resize(3, 24);
    ExpectRows(output, ["Aあ", "BC", "D"]);
    TerminalMatch? after = output.GetRows().MapMatchFrom(original, before);
    if (after != new TerminalMatch(0, 1, 1, 2))
        throw new InvalidOperationException("Reflow discarded a surviving search anchor.");
    output.Resize(8, 24);
    ExpectRows(output, ["AあBC", "D"]);
    if (output.GetRows().GetCells(0).Span[1].Width != 2)
        throw new InvalidOperationException("Reflow split a wide cluster.");
    output.Receive(TerminalReceiveSource.Data, "E"u8);
    ExpectRows(output, ["AあBC", "DE"]);
}

static void InsertDeleteAndScrollMarginsKeepCellsConsistent()
{
    var output = new TerminalOutput(columns: 8, screenRows: 3);
    output.Receive(TerminalReceiveSource.Data, "ABCD\u001b[1;2H\u001b[2@xy\u001b[1P"u8);
    ExpectRows(output, ["AxyCD"]);
    output.Receive(TerminalReceiveSource.Data, "\u001b[2;1Htwo\u001b[3;1Hthree\u001b[2;3r\u001b[3;1H\n"u8);
    ExpectRows(output, ["AxyCD", "three", ""]);
    output.Receive(TerminalReceiveSource.Data, "\u001b[H\u001b[1@Z"u8);
    ExpectRows(output, ["ZAxyCD", "three", ""]);
}

static void AlternateModesPreserveAndClearTheirOwnPages()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "normal\u001b[?47halternate\u001b[?47l"u8);
    ExpectRows(output, ["normal"]);
    output.Receive(TerminalReceiveSource.Data, "\u001b[?47h"u8);
    ExpectRows(output, ["alternate"]);
    output.Receive(TerminalReceiveSource.Data, "\u001b[?1047l\u001b[?47h"u8);
    ExpectRows(output, []);
}

static void HighlightMatchesOnlyTheConfiguredRange()
{
    var style = new TerminalHighlightStyle(0xFF0000, null, null, true);
    var rules = new TerminalHighlightRules([
        new TerminalHighlightRule(Guid.NewGuid(), "Errors", "error\\d+", true, true, style),
        new TerminalHighlightRule(Guid.NewGuid(), "Disabled", "(", false, false, default),
    ]);
    var result = rules.Match("x ERROR42 y", new HashSet<Guid>());
    if (result.Spans is not [var span] || span.Start != 2 || span.End != 9 || span.Style != style)
        throw new InvalidOperationException("Highlighting changed the regex match range.");
}

static void RenditionKeepsTextAndCellsIndependent()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "\u001b[1;31;48:2::4:5:6mあ\u001b[39;49;22mB"u8);
    var snapshot = output.GetRows();
    if (snapshot[0] != "あB") throw new InvalidOperationException("SGR altered terminal text.");
    var cells = snapshot.GetCells(0).Span;
    if (cells.Length != 2 || cells[0].Width != 2 || cells[1].Column != 2 ||
        cells[0].Style.Foreground != 0xCD0000 || cells[0].Style.Background != 0x040506 ||
        !cells[0].Style.Flags.HasFlag(TerminalStyleFlags.Bold) || cells[1].Style != default)
        throw new InvalidOperationException("SGR did not preserve the expected cell attributes.");
}

static void SearchJoinsOnlySoftWrappedRows()
{
    var output = new TerminalOutput(columns: 4);
    output.Receive(TerminalReceiveSource.Data, "AbCdEf\r\nXYZ"u8);
    TerminalSnapshot snapshot = output.GetRows();
    var match = snapshot.Find("cDe", matchCase: false);
    if (match is null || match.Value.StartRow != 0 || match.Value.StartOffset != 2 ||
        match.Value.EndRow != 1 || match.Value.EndOffset != 1)
        throw new InvalidOperationException("A soft-wrapped match did not span the expected cells.");
    if (snapshot.Find("cDe", matchCase: true) is not null || snapshot.Find("fX", matchCase: false) is not null)
        throw new InvalidOperationException("Search ignored a case option or crossed a hard boundary.");
    output.Receive(TerminalReceiveSource.Data, "\u001b[?1049hAbCdEf"u8);
    if (output.GetRows().Find("cDe", matchCase: false) is not null)
        throw new InvalidOperationException("Alternate screen text entered retained-output search.");
}

static void ExpectRows(TerminalOutput output, string[] expected)
{
    var actual = output.GetRows();
    if (!actual.SequenceEqual(expected))
    {
        throw new InvalidOperationException(
            $"Expected rows [{string.Join(", ", expected)}], got [{string.Join(", ", actual)}].");
    }
}

static void InterleavedReceiveSourcesCompleteTheirOwnCharacters()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, [0xE3, 0x81]);
    output.Receive(TerminalReceiveSource.StandardError, [0x58]);
    output.Receive(TerminalReceiveSource.Data, [0x82]);

    ExpectRows(output, ["Xあ"]);
}

static void OnlyTheInitialUtf8SignatureOfEachSourceIsConsumed()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, [0xEF, 0xBB]);
    output.Receive(TerminalReceiveSource.StandardError, [0xEF, 0xBB, 0xBF, 0x58]);
    output.Receive(TerminalReceiveSource.Data, [0xBF, 0xEF, 0xBB, 0xBF, 0x59]);

    ExpectRows(output, ["X\uFEFFY"]);
}

static void ReceiveEofReplacesEachIncompleteCharacterOnce()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, [0x41, 0xE3, 0x81]);
    output.Receive(TerminalReceiveSource.StandardError, [0xF0, 0x9F]);
    ExpectRows(output, ["A"]);

    output.CompleteReceive();
    output.CompleteReceive();
    ExpectRows(output, ["A\uFFFD\uFFFD"]);
}

static void CarriageReturnOverwritesWithoutErasingTheSuffix()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "ABCDE\rX"u8);

    ExpectRows(output, ["XBCDE"]);
}

static void LineFeedKeepsTheCurrentColumn()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "AB\nX"u8);

    ExpectRows(output, ["AB", "  X"]);
}

static void BackspaceMovesWithoutErasing()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "ABC\b"u8);
    ExpectRows(output, ["ABC"]);

    output.Receive(TerminalReceiveSource.Data, "X"u8);
    ExpectRows(output, ["ABX"]);
}

static void FullRowWrapsOnTheNextPrintableCharacter()
{
    var output = new TerminalOutput(columns: 4);
    output.Receive(TerminalReceiveSource.Data, "ABCD"u8);
    ExpectRows(output, ["ABCD"]);

    output.Receive(TerminalReceiveSource.Data, "E"u8);
    ExpectRows(output, ["ABCD", "E"]);
}

static void TabMovesToTheNextDefaultStopWithoutErasing()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "ABC\r\tX"u8);

    ExpectRows(output, ["ABC     X"]);
}

static void VerticalTabAndFormFeedUseTheLineFeedMovement()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "A\vB\fC"u8);

    ExpectRows(output, ["A", " B", "  C"]);
}

static void RetentionRetiresTheOldestRowOnlyAfterTheLimit()
{
    var output = new TerminalOutput(retainedRowLimit: 100);
    output.Receive(TerminalReceiveSource.Data, "old\r\n"u8);
    for (int index = 0; index < 98; index++)
    {
        output.Receive(TerminalReceiveSource.Data, "keep\r\n"u8);
    }

    output.Receive(TerminalReceiveSource.Data, "before"u8);
    string[] middle = Enumerable.Repeat("keep", 98).ToArray();
    ExpectRows(output, ["old", .. middle, "before"]);

    output.Receive(TerminalReceiveSource.Data, "\r\nnew"u8);
    ExpectRows(output, [.. middle, "before", "new"]);
}

static void SplitCursorPositionAppliesOnlyAfterCompletion()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "ABC\r\nDEF\u001B[1;"u8);
    output.Receive(TerminalReceiveSource.StandardError, "Y"u8);
    ExpectRows(output, ["ABC", "DEFY"]);

    output.Receive(TerminalReceiveSource.Data, "2HX"u8);
    ExpectRows(output, ["AXC", "DEFY"]);
}

static void RelativeCursorMovementClipsToTheScreen()
{
    var output = new TerminalOutput(columns: 4, screenRows: 2);
    output.Receive(TerminalReceiveSource.Data, "ABCD\r\nEFGH\u001B[99A\u001B[99DX\u001B[99CY\u001B[99B\u001B[99DZ"u8);

    ExpectRows(output, ["XBCY", "ZFGH"]);
}

static void EraseInLineClearsTheRequestedCellsAndKeepsTheCursor()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "ABCDE\u001B[1;3H\u001B[KX"u8);
    ExpectRows(output, ["ABX"]);

    output.Receive(TerminalReceiveSource.Data, "\u001B[2KY"u8);
    ExpectRows(output, ["   Y"]);

    output.Receive(TerminalReceiveSource.Data, "\r12345\u001B[1;2H\u001B[1KZ"u8);
    ExpectRows(output, [" Z345"]);
}

static void ControlStringPayloadStaysOutOfTheTerminalRows()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "A\u001B]52;c;example"u8);
    output.Receive(TerminalReceiveSource.StandardError, "X"u8);
    output.Receive(TerminalReceiveSource.Data, "\aB\u001BP1;2|example\u001B"u8);
    ExpectRows(output, ["AXB"]);

    output.Receive(TerminalReceiveSource.Data, "\\C"u8);
    ExpectRows(output, ["AXBC"]);
}

static void EraseDisplayClearsThePageWithoutMovingItToScrollback()
{
    var output = new TerminalOutput(screenRows: 2);
    output.Receive(TerminalReceiveSource.Data, "old\r\nAB\r\nCD\u001B[2JX"u8);

    ExpectRows(output, ["old", "", "  X"]);
}

static void EraseScrollbackKeepsTheActivePageAndCursor()
{
    var output = new TerminalOutput(screenRows: 2);
    output.Receive(TerminalReceiveSource.Data, "old\r\nAB\r\nCD\u001B[3JX"u8);

    ExpectRows(output, ["AB", "CDX"]);
}

static async Task ProfileEditsPreserveIdentityAndRejectExternalChanges()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "edit.ttty");
    ConnectionProfile created = ConnectionProfile.CreateTelnet("Original", "localhost");
    await created.SaveNewAsync(path);
    ConnectionProfile loaded = await ConnectionProfile.LoadAsync(path);
    var draft = JsonNode.Parse(loaded.ToEditorJson())!.AsObject();
    if (draft.ContainsKey("displayName"))
        throw new InvalidOperationException("A new profile stored a name independently of its path.");
    draft["displayName"] = "Unrelated";
    draft["futureProperty"] = new JsonObject { ["data"] = 17 };
    ConnectionProfile revision = loaded.Edit(draft.ToJsonString());
    await revision.SaveEditAsync();
    ConnectionProfile saved = await ConnectionProfile.LoadAsync(path);
    var savedFields = JsonNode.Parse(saved.ToEditorJson())!.AsObject();
    if (saved.Id != loaded.Id || saved.DisplayName != "edit" ||
        savedFields["displayName"]!.GetValue<string>() != "Unrelated" ||
        savedFields["futureProperty"]!["data"]!.GetValue<int>() != 17 ||
        File.Exists(path + ".bak"))
        throw new InvalidOperationException("Profile editing lost identity or unknown fields, or left a backup after verification.");
    if (saved.Duplicate().Id == saved.Id) throw new InvalidOperationException("A duplicate reused the source ID.");
    draft["futureProperty"] = "External";
    string external = draft.ToJsonString();
    await File.WriteAllTextAsync(path, external);
    try
    {
        await saved.Edit(saved.ToEditorJson()).SaveEditAsync();
        throw new InvalidOperationException("Profile editing overwrote an external change.");
    }
    catch (IOException) { }
    if (await File.ReadAllTextAsync(path) != external)
        throw new InvalidOperationException("A failed profile save modified the external file.");
}

static async Task ExclusiveProfilePublicationReportsConcurrentCollision()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "import.ttty");
    byte[] bytes = "identical bytes"u8.ToArray();
    var operation = VerifiedFilePublication.Begin(new(path, bytes, null, null, 1024,
        Issue: (staged, destination, _) =>
        {
            File.WriteAllBytes(destination, bytes);
            File.Move(staged, destination, overwrite: false);
        }, ExclusiveCreate: true));
    var result = await operation.ObserveAsync();
    if (result.Status != FilePublicationStatus.Occupied || !File.ReadAllBytes(path).SequenceEqual(bytes) ||
        File.Exists(result.CandidatePath) || VerifiedFilePublication.HasPendingPublication(path))
        throw new InvalidOperationException("An identical file from a concurrent writer was mistaken for the imported copy.");
}

static async Task SavedSshProfileKeepsTheCredentialReference()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "ssh.ttty");
    var reference = new CredentialReference("運用 Password", "password");
    await ConnectionProfile.CreateSsh("SSH console", "Example.COM", "operator", password: reference,
        receiveEncoding: "cp932").SaveNewAsync(path);
    ConnectionProfile saved = await ConnectionProfile.LoadAsync(path);
    if (saved.Type != "ssh" || saved.Port != 22 || saved.SshUsername != "operator" ||
        saved.SshPassword != reference || saved.ReceiveEncoding != "cp932" || saved.LocalEcho != "off")
        throw new InvalidOperationException("The SSH profile changed its connection snapshot.");
}

static async Task SavedTelnetProfileKeepsItsSettings()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "console.ttty");
    await ConnectionProfile.CreateTelnet("Lab console", "localhost", 2323).SaveNewAsync(path);
    var saved = await ConnectionProfile.LoadAsync(path);
    if (saved.DisplayName != "console" || saved.Host != "localhost" ||
        saved.Port != 2323 || saved.ReceiveEncoding != "utf-8" ||
        saved.Enter != "crlf" || saved.RecordRaw || saved.RecordText || saved.RecordTerminal || saved.GroupName is not null)
    {
        throw new InvalidOperationException("The saved profile did not preserve the destination and defaults.");
    }
    var document = JsonNode.Parse(saved.ToEditorJson())!.AsObject();
    document["groupName"] = "  Lab_東京  ";
    await saved.Edit(document.ToJsonString()).SaveEditAsync();
    var grouped = await ConnectionProfile.LoadAsync(path);
    if (grouped.GroupName != "Lab_東京" || grouped.Duplicate().GroupName != grouped.GroupName || grouped.Id != saved.Id)
        throw new InvalidOperationException("The group name did not survive saving and duplicating the profile.");
}

static async Task FirstProfileSaveCreatesTheParentFolders()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "TabTty", "Profiles", "first.ttty");
    var profile = ConnectionProfile.CreateTelnet("First profile", "localhost");
    await profile.SaveNewAsync(path);
    ConnectionProfile saved = await ConnectionProfile.LoadAsync(path);
    if (saved.Id != profile.Id || saved.DisplayName != "first")
        throw new InvalidOperationException("The first profile was not saved in the requested folder.");
}

static async Task ProfileAndRecordingPathsUseOrdinaryFiles()
{
    using var folder = new TemporaryDirectory();
    var profile = ConnectionProfile.CreateTelnet("NUL.session", "localhost", recordText: true);
    var document = JsonNode.Parse(profile.ToEditorJson())!.AsObject();
    foreach (string rejected in new[] { @"//./directory", @"\/?\UNC\server\share", @"\\server\PIPE\channel",
        @"C:Logs", @"\Logs", "Logs:stream", "local/NUL.txt", @"COM¹.log" })
    {
        document["logging"]!["directory"] = rejected;
        try
        {
            profile.Edit(document.ToJsonString()).ValidateEditorSettings();
            throw new InvalidOperationException("The profile accepted a non-file recording destination.");
        }
        catch (InvalidDataException) { }
    }
    foreach (string accepted in new[] { "//server/share/Logs", @"\\server\\share\a\b", @"C:/Logs",
        @"C:\", "../Logs", @"./ログ/.local", @"./a/../Logs" })
        if (!OrdinaryWindowsPath.IsValid(accepted))
            throw new InvalidOperationException("An ordinary recording path was rejected.");

    string profilePath = Path.Combine(folder.Path, "record.ttty");
    await profile.SaveNewAsync(profilePath);
    SessionRecording recording = SessionRecording.Open(profilePath, profile);
    await recording.FinishAsync();
    string logs = Path.Combine(folder.Path, "Logs");
    if (!Directory.EnumerateFiles(logs, "record_*_0000.log").Any())
        throw new InvalidOperationException("The recording name did not use the profile file's name.");

    var longName = ConnectionProfile.CreateTelnet(new string('P', 64), "localhost", recordText: true);
    string macroPrefix = string.Concat(Enumerable.Repeat("🔧", 64));
    string macroName = macroPrefix + "truncated";
    SessionRecording macroRecording = SessionRecording.Open(profilePath, longName, macroName);
    await macroRecording.FinishAsync();
    if (!Directory.EnumerateFiles(logs, macroPrefix + "-" + new string('P', 64) + "_*_0000.log").Any())
        throw new InvalidOperationException("The macro recording label did not use the captured names within their scalar limits.");
}

static async Task RecordingNamesShareDailySequences()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "server.ttty");
    string logs = Path.Combine(folder.Path, "Logs");
    var clock = new RecordingDateClock(new DateTimeOffset(2026, 11, 21, 14, 59, 59, TimeSpan.Zero));
    var all = ConnectionProfile.CreateTelnet("Server", "localhost", recordRaw: true, recordText: true,
        recordTerminal: true);
    var raw = ConnectionProfile.CreateTelnet("Server", "localhost", recordRaw: true);
    var text = ConnectionProfile.CreateTelnet("Server", "localhost", recordText: true);
    var first = SessionRecording.Open(path, all, timeProvider: clock);
    await first.FinishAsync();
    foreach (string extension in new[] { ".log", ".raw.tttylog", ".term.tttylog" })
        if (!File.Exists(Path.Combine(logs, "Server_2026-11-21_0000" + extension)))
            throw new InvalidOperationException("Recording formats did not share the first stem.");

    var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
    var concurrent = new[] { OpenAndFinishAsync(raw), OpenAndFinishAsync(text) };
    ready.SetResult();
    await Task.WhenAll(concurrent);
    foreach (string sequence in new[] { "0001", "0002" })
        if (Directory.GetFiles(logs, $"Server_2026-11-21_{sequence}.*").Length != 1)
            throw new InvalidOperationException("Concurrent disjoint formats reused or skipped a daily sequence.");

    string runDirectory = Directory.CreateDirectory(Path.Combine(folder.Path, "serial")).FullName;
    string runPath = Path.Combine(runDirectory, "server.ttty");
    string runLogs = Directory.CreateDirectory(Path.Combine(runDirectory, "Logs")).FullName;
    var settings = RecordingSettings.Resolve(runPath, text, null,
        new RecordingDefaults("", "Run_<serial:0,4>", ""));
    await File.WriteAllTextAsync(Path.Combine(runLogs, "run_0007.raw.tttylog"), "earlier");
    await File.WriteAllTextAsync(Path.Combine(runLogs, "Run_00042.log"), "different formatting");
    await SessionRecording.Open(runPath, text, settings: settings).FinishAsync();
    await File.WriteAllTextAsync(Path.Combine(runLogs, "Run_9999.term.tttylog"), "four digits");
    await SessionRecording.Open(runPath, text, settings: settings).FinishAsync();
    if (!File.Exists(Path.Combine(runLogs, "Run_0008.log")) ||
        !File.Exists(Path.Combine(runLogs, "Run_10000.log")) ||
        await File.ReadAllTextAsync(Path.Combine(runLogs, "Run_00042.log")) != "different formatting")
        throw new InvalidOperationException("Recording serial discovery counted a noncanonical name.");

    foreach (bool cancelRecheck in new[] { false, true })
    {
        using var cancel = new CancellationTokenSource();
        using var resumeScan = new ManualResetEventSlim();
        var read = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var disposed = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int otherEntries = 0;
        int slots = ApplicationResources.FilePreparations.CurrentCount;
        string[] before = Directory.GetFiles(runLogs).Order().ToArray();
        var preparing = RecordingLifecycle.PreparePartAsync(token => SessionRecording.Open(runPath, text,
            settings: settings, token: token, enumerate: Enumerate), cancel.Token);
        try
        {
            await read.Task.WaitAsync(TimeSpan.FromSeconds(5));
            cancel.Cancel();
            try
            {
                await preparing.WaitAsync(TimeSpan.FromSeconds(5));
                throw new InvalidOperationException("Cancelled recording preparation succeeded.");
            }
            catch (OperationCanceledException) when (cancel.IsCancellationRequested) { }
            if (ApplicationResources.FilePreparations.CurrentCount >= slots)
                throw new InvalidOperationException("A cancelled directory read prematurely released its slot.");
        }
        finally { resumeScan.Set(); }
        await disposed.Task.WaitAsync(TimeSpan.FromSeconds(5));
        using var settle = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        while (ApplicationResources.FilePreparations.CurrentCount < slots) await Task.Delay(10, settle.Token);
        if (otherEntries != 0 || !before.SequenceEqual(Directory.GetFiles(runLogs).Order()))
            throw new InvalidOperationException("A cancelled serial scan read another entry or left a log or reservation.");

        IEnumerable<string> Enumerate(string directory, string pattern)
        {
            if (pattern.StartsWith("Run_*", StringComparison.Ordinal) == cancelRecheck)
            {
                foreach (string entry in Directory.EnumerateFiles(directory, pattern)) yield return entry;
                yield break;
            }
            try
            {
                read.SetResult();
                if (!resumeScan.Wait(TimeSpan.FromSeconds(10))) throw new TimeoutException();
                yield return Path.Combine(directory, "Run_1111.log");
                otherEntries++;
            }
            finally { disposed.SetResult(); }
        }
    }

    string oldLog = Path.Combine(logs, "job-server_2026-11-21_9999.RAW.TTTYLOG");
    await File.WriteAllTextAsync(oldLog, "previous run");
    var beforeMidnight = SessionRecording.Open(path, text, "Job", timeProvider: clock);
    clock.UtcNow = clock.UtcNow.AddSeconds(1);
    await beforeMidnight.FinishAsync();
    await beforeMidnight.OpenPart(2).FinishAsync();
    var otherProfile = ConnectionProfile.CreateTelnet("Other server", "localhost", recordRaw: true);
    await SessionRecording.Open(path, otherProfile, "Job", timeProvider: clock).FinishAsync();
    if (!File.Exists(Path.Combine(logs, "Job-Server_2026-11-21_10000.log")) ||
        !File.Exists(Path.Combine(logs, "Job-Server_2026-11-22_0000.log")) ||
        !File.Exists(Path.Combine(logs, "Job-Other server_2026-11-22_0000.raw.tttylog")) ||
        await File.ReadAllTextAsync(oldLog) != "previous run" || Directory.GetFiles(logs, "*.reserve").Length != 0)
        throw new InvalidOperationException("Macro recording did not preserve existing files and rotate its sequence by local date.");

    async Task OpenAndFinishAsync(ConnectionProfile profile)
    {
        await ready.Task;
        await SessionRecording.Open(path, profile, timeProvider: clock).FinishAsync();
    }
}

static async Task RecordingTemplatesFormatAndReplaceFiles()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "server.ttty");
    string logs = Path.Combine(folder.Path, "Logs");
    var clock = new RecordingDateClock(new DateTimeOffset(2026, 11, 21, 5, 30, 5, TimeSpan.Zero));
    var text = ConnectionProfile.CreateTelnet("Server", "localhost", recordText: true);
    var raw = ConnectionProfile.CreateTelnet("Server", "localhost", recordRaw: true);
    var both = ConnectionProfile.CreateTelnet("Server", "localhost", recordText: true, recordRaw: true);
    await SessionRecording.Open(path, text, timeProvider: clock).FinishAsync();
    await Open(text, "<cpname>_<datetime:yyyy-MM-dd_HH-mm-ss>_<serial:0,4>").FinishAsync();
    clock.UtcNow = clock.UtcNow.AddSeconds(1);
    clock.UtcNow = clock.UtcNow.AddTicks(12_347);
    const string precise = "<macroname>_<datetime:yyyy-MM-dd_HH-mm-ss-ffffff>_<serial:7,4>.log";
    await Open(text, precise, macro: "Backup").FinishAsync();
    await Open(raw, precise, macro: "Backup").FinishAsync();
    await Open(text, "<cpname>_<serial:0,4>").FinishAsync();
    clock.UtcNow = clock.UtcNow.AddDays(1);
    await Open(text, "<cpname>_<serial:0,4>").FinishAsync();
    string[] expected = ["Server_2026-11-21_0000.log", "Server_2026-11-21_14-30-05_0000.log",
        "Backup_2026-11-21_14-30-06-001234_0007.log.log", "Backup_2026-11-21_14-30-06-001234_0008.log.raw.tttylog",
        "Server_0000.log", "Server_0001.log"];
    if (!expected.Order().SequenceEqual(Directory.GetFiles(logs).Select(Path.GetFileName).Order()))
        throw new InvalidOperationException("The recording settings produced unexpected filenames.");

    var original = Open(both, "Server");
    original.Enqueue(RecordingFormat.Raw, "raw content"u8.ToArray());
    original.Enqueue(RecordingFormat.Text, System.Text.Encoding.Unicode.GetBytes("old text"));
    await original.FinishAsync();
    try { await Open(text, "Server").FinishAsync(); throw new InvalidOperationException("A closed log was overwritten by default."); }
    catch (IOException) { }
    var active = Open(text, "Server", LogCollisionPolicy.Overwrite);
    try
    {
        active.Enqueue(RecordingFormat.Text, System.Text.Encoding.Unicode.GetBytes("new"));
        if (OperatingSystem.IsWindows())
        {
            try
            {
                var conflicting = Open(both, "Server", LogCollisionPolicy.Overwrite);
                await conflicting.FinishAsync();
                throw new InvalidOperationException("A second writer opened an active recording.");
            }
            catch (IOException) { }
        }
    }
    finally { await active.FinishAsync(); }
    ExpectBytes(await File.ReadAllBytesAsync(Path.Combine(logs, "Server.log")), Utf16LogBytes("new"));
    ExpectBytes(await File.ReadAllBytesAsync(Path.Combine(logs, "Server.raw.tttylog")), "raw content"u8.ToArray());
    await Open(raw, "Server", LogCollisionPolicy.Overwrite).FinishAsync();
    ExpectBytes(await File.ReadAllBytesAsync(Path.Combine(logs, "Server.raw.tttylog")), []);

    var unique = Open(both, "<uuid>");
    await unique.FinishAsync();
    await unique.OpenPart(2).FinishAsync();
    string[] groups = Directory.GetFiles(logs, "*.log").Select(Path.GetFileNameWithoutExtension)
        .Where(name => Guid.TryParseExact(name, "D", out _)).Cast<string>().ToArray();
    if (groups.Length != 2 || groups.Any(name => !File.Exists(Path.Combine(logs, name + ".raw.tttylog"))))
        throw new InvalidOperationException("UUIDs were not shared by format and renewed on each part.");

    foreach (string invalid in new[] { "../log", "<datetime:d>", "<macroname>", "<serial:0,4><serial:0,4>" })
    {
        try { await Open(text, invalid).FinishAsync(); throw new InvalidOperationException("Accepted an invalid log template."); }
        catch (InvalidDataException) { }
    }

    SessionRecording Open(ConnectionProfile profile, string template, LogCollisionPolicy collision = LogCollisionPolicy.Error,
        string? macro = null) =>
        SessionRecording.Open(path, profile, macro, timeProvider: clock,
            settings: RecordingSettings.Resolve(path, profile, macro, overrides: new(null, template, collision)));
}

static async Task RecordingStartErrorsDisconnect()
{
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    string path = Path.Combine(folder.Path, "start.ttty");
    var profile = ConnectionProfile.CreateTelnet("Start", "localhost", recordRaw: true);
    var fixedName = RecordingSettings.Resolve(path, profile, null, overrides: new(null, "fixed", LogCollisionPolicy.Error));
    var recording = SessionRecording.Open(path, profile, settings: fixedName);
    await using (var session = new TerminalSession(new RecordingFailureWire(), profile, recording, 100))
    {
        await session.PauseRecordingAsync(deadline.Token);
        try { await session.ResumeRecordingAsync(deadline.Token); throw new InvalidOperationException("Resume accepted a collision."); }
        catch (IOException) { }
        if (session.AcceptsInput || session.RecordingStartFailure is null)
            throw new InvalidOperationException("A failed recording resume left the connection active.");
    }

    var firstWrite = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => new RejectFirstLogWrite());
    await using var firstSession = new TerminalSession(new RecordingFailureWire(), profile, firstWrite, 100);
    firstWrite.Enqueue(RecordingFormat.Raw, [65]);
    firstWrite.FlushReceived();
    while (firstSession.RecordingStartFailure is null || firstSession.AcceptsInput) await Task.Delay(10, deadline.Token);
}

static void FragmentedTelnetCommandsStayOutOfTerminalData()
{
    var protocol = new TelnetProtocol("xterm", 80, 24);
    ExpectBytes(protocol.Start(), [255, 251, 24, 255, 251, 31, 255, 253, 1, 255, 251, 3, 255, 253, 3]);
    var first = protocol.Receive([0x41, 13, 255, 251]);
    ExpectBytes(first.Payload, [0x41]);
    ExpectBytes(first.Reply, []);

    var second = protocol.Receive([1, 0, 255, 255, 0x42]);
    ExpectBytes(second.Payload, [13, 255, 0x42]);
    ExpectBytes(second.Reply, []);
    if (!protocol.RemoteEcho) throw new InvalidOperationException("Remote echo was not negotiated.");

    ExpectBytes(protocol.EncodeInput([13, 10, 13, 255]), [13, 10, 13, 0, 255, 255]);
}

static void ExpectBytes(byte[] actual, byte[] expected)
{
    if (!actual.AsSpan().SequenceEqual(expected))
        throw new InvalidOperationException($"Expected bytes {Convert.ToHexString(expected)}, got {Convert.ToHexString(actual)}.");
}

static async Task SavedProfileConnectsAndExchangesTerminalData()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    listener.Start();
    string path = Path.Combine(folder.Path, "loopback.ttty");
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    await ConnectionProfile.CreateTelnet("Loopback", "127.0.0.1", port).SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    using var session = await TerminalSession.ConnectAsync(path, deadline.Token,
        viewport: _ => Task.FromResult((120, 40)));
    using var server = await incoming;
    NetworkStream wire = server.GetStream();
    byte[] negotiation = new byte[15];
    await wire.ReadExactlyAsync(negotiation, deadline.Token);
    await wire.WriteAsync(new byte[] { 255, 253, 31, 255, 251, 1, 62, 32 }, deadline.Token);
    var rows = await session.ReadOutputAsync(deadline.Token);
    if (rows is not null && rows.SequenceEqual([">"]))
        rows = await session.ReadOutputAsync(deadline.Token);
    if (rows is null || !rows.SequenceEqual(["> "]))
        throw new InvalidOperationException("The remote prompt did not reach the terminal.");
    byte[] size = new byte[9];
    await wire.ReadExactlyAsync(size, deadline.Token);
    ExpectBytes(size, [255, 250, 31, 0, 120, 0, 40, 255, 240]);

    await session.DeliverInputAsync(new(TerminalInputKind.Enter), deadline.Token);
    byte[] enter = new byte[2];
    await wire.ReadExactlyAsync(enter, deadline.Token);
    ExpectBytes(enter, [13, 10]);
}

static async Task RawRecordingContainsOnlyReceivedTerminalPayload()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    listener.Start();
    string path = Path.Combine(folder.Path, "raw.ttty");
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    await ConnectionProfile.CreateTelnet("Raw console", "127.0.0.1", port, recordRaw: true)
        .SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
    using var server = await incoming;
    await server.GetStream().WriteAsync(new byte[] { 255, 251, 1, 239, 187, 191, 13, 0, 65 }, deadline.Token);
    server.Client.Shutdown(SocketShutdown.Send);
    while (await session.ReadOutputAsync(deadline.Token) is not null) { }
    string log = Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.raw.tttylog").Single();
    ExpectBytes(await File.ReadAllBytesAsync(log, deadline.Token), [239, 187, 191, 13, 65]);
}

static async Task RawResumeStartsANewPartWithoutBackfilling()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    listener.Start();
    string path = Path.Combine(folder.Path, "pause.ttty");
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    await ConnectionProfile.CreateTelnet("Raw pause", "127.0.0.1", port, recordRaw: true)
        .SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
    using var server = await incoming;
    NetworkStream wire = server.GetStream();
    await wire.WriteAsync("A"u8.ToArray(), deadline.Token);
    await session.ReadOutputAsync(deadline.Token);
    await session.PauseRecordingAsync(deadline.Token);
    await wire.WriteAsync("B"u8.ToArray(), deadline.Token);
    await session.ReadOutputAsync(deadline.Token);
    await session.ResumeRecordingAsync(deadline.Token);
    await wire.WriteAsync("C"u8.ToArray(), deadline.Token);
    await session.ReadOutputAsync(deadline.Token);
    await session.PauseRecordingAsync(deadline.Token);

    string directory = Path.Combine(folder.Path, "Logs");
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*_0000.raw.tttylog").Single()), [65]);
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*_0001.raw.tttylog").Single()), [67]);
}

static byte[] Utf16LogBytes(string text) => [0xff, 0xfe, .. System.Text.Encoding.Unicode.GetBytes(text)];

static async Task RecordingFormatsProjectTheSameSessionIndependently()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    listener.Start();
    string path = Path.Combine(folder.Path, "formats.ttty");
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    await ConnectionProfile.CreateTelnet("Formats", "127.0.0.1", port, recordRaw: true,
        recordText: true, recordTerminal: true).SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
    using var server = await incoming;
    await session.DeliverInputAsync(new(TerminalInputKind.Text, "echo"), deadline.Token);
    await server.GetStream().WriteAsync("old\r\0new\a\u001b[6n\r\ntail"u8.ToArray(), deadline.Token);
    server.Client.Shutdown(SocketShutdown.Send);
    while (await session.ReadOutputAsync(deadline.Token) is not null) { }
    string directory = Path.Combine(folder.Path, "Logs");
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*.raw.tttylog").Single()),
        "old\rnew\a\u001b[6n\r\ntail"u8.ToArray());
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*.log").Single()),
        Utf16LogBytes("old\rnew!![[BEL]]!!!![[DSR:6]]!!\r\ntail"));
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*.term.tttylog").Single()),
        Utf16LogBytes("newoold\r\ntail"));
}

static async Task RecordingResumeDoesNotBackfillSplitUnits()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    listener.Start();
    string path = Path.Combine(folder.Path, "cutoff.ttty");
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    await ConnectionProfile.CreateTelnet("Cutoff", "127.0.0.1", port, recordRaw: true,
        recordText: true, recordTerminal: true).SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
    using var server = await incoming;
    var wire = server.GetStream();
    await wire.WriteAsync(new byte[] { 65, 0xE3 }, deadline.Token);
    await session.ReadOutputAsync(deadline.Token);
    await session.PauseRecordingAsync(deadline.Token);
    await wire.WriteAsync(new byte[] { 0x81 }, deadline.Token);
    await session.ReadOutputAsync(deadline.Token);
    await session.ResumeRecordingAsync(deadline.Token);
    await wire.WriteAsync(new byte[] { 0x82, 13, 10, 66 }, deadline.Token);
    server.Client.Shutdown(SocketShutdown.Send);
    while (await session.ReadOutputAsync(deadline.Token) is not null) { }
    string directory = Path.Combine(folder.Path, "Logs");
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*_0000.raw.tttylog").Single()),
        [0x41, 0xe3]);
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*_0000.log").Single()),
        Utf16LogBytes("A!![[FRG:hex=E3]]!!"));
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*_0000.term.tttylog").Single()),
        Utf16LogBytes("A"));
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*_0001.raw.tttylog").Single()),
        [0x82, 13, 10, 66]);
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*_0001.log").Single()), Utf16LogBytes("!![[FRG:hex=82]]!!\r\nB"));
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*_0001.term.tttylog").Single()), Utf16LogBytes("あ\r\nB"));
}

static async Task ResizeKeepsTextRecordingBoundaries()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    listener.Start();
    string path = Path.Combine(folder.Path, "resize.ttty");
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    await ConnectionProfile.CreateTelnet("Resize", "127.0.0.1", port, recordText: true)
        .SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
    using var server = await incoming;
    await session.ResizeAsync(6, 24, deadline.Token);
    var wire = server.GetStream();
    await wire.WriteAsync("ABCDEFGHIJKL\r\nabc\r\0"u8.ToArray(), deadline.Token);
    await session.ReadOutputAsync(deadline.Token);
    await session.ResizeAsync(3, 24, deadline.Token);
    await session.ResizeAsync(9, 24, deadline.Token);
    await wire.WriteAsync("\ntail"u8.ToArray(), deadline.Token);
    server.Client.Shutdown(SocketShutdown.Send);
    while (await session.ReadOutputAsync(deadline.Token) is not null) { }
    string log = Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.log").Single();
    ExpectBytes(await File.ReadAllBytesAsync(log, deadline.Token), Utf16LogBytes("ABCDEFGHIJKL\r\nabc\r\ntail"));
}

static async Task EveryTerminalEncodingUsesTheSavedProfile()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(30));
    var token = deadline.Token;
    listener.Start();
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    foreach (string encoding in TerminalEncodings.Identifiers)
    {
        string path = Path.Combine(folder.Path, encoding + ".ttty");
        var profile = ConnectionProfile.CreateTelnet(encoding, "127.0.0.1", port,
            receiveEncoding: encoding, transmitEncoding: encoding);
        await profile.SaveNewAsync(path, token);
        var accepted = listener.AcceptTcpClientAsync(token);
        await using var session = await TerminalSession.ConnectAsync(path, token, defaultRetainedRows: 100);
        using var peer = await accepted;
        try
        {
            var stream = peer.GetStream();
            await stream.ReadExactlyAsync(new byte[15], token);
            await stream.WriteAsync("ready\u001b[6n\r\nreceived"u8.ToArray(), token);
            while (!(await session.ReadOutputAsync(token))!.Contains("received")) { }
            byte[] reply = new byte[6];
            await stream.ReadExactlyAsync(reply, token);
            if (!reply.AsSpan().SequenceEqual("\u001b[1;6R"u8))
                throw new InvalidOperationException("Wrong cursor reply for " + encoding + ".");
            await session.DeliverInputAsync(new(TerminalInputKind.Text, "AZ"), token);
            byte[] sent = new byte[2];
            await stream.ReadExactlyAsync(sent, token);
            if (!sent.AsSpan().SequenceEqual("AZ"u8))
                throw new InvalidOperationException("Wrong ASCII transmission for " + encoding + ".");
        }
        finally { await session.ReleaseRetainedOutputAsync(); }
    }
}

static async Task FailedRecordingCannotStopTheSessionOrItsReplacementPart()
{
    const string failure = "Controlled recording write failure.";
    using var folder = new TemporaryDirectory();
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    var profile = ConnectionProfile.CreateTelnet("Failure", "127.0.0.1", 23,
        recordRaw: true, recordText: true, recordTerminal: true);
    string path = Path.Combine(folder.Path, "failure.ttty");
    await profile.SaveNewAsync(path, deadline.Token);
    var first = SessionRecording.Open(path, profile);
    var wire = new RecordingFailureWire();
    await using var session = new TerminalSession(wire, profile, first, 100);
    wire.Next = "before\r\n"u8.ToArray();
    await session.ReadOutputAsync(deadline.Token);
    var failureObserved = new TaskCompletionSource<RecordingStatus>(TaskCreationOptions.RunContinuationsAsynchronously);
    session.RecordingNoticesChanged += () => failureObserved.TrySetResult(session.RecordingStatus);
    first.MarkIncomplete(failure);
    if (await failureObserved.Task.WaitAsync(deadline.Token) is not
        { Disposition: RecordingDisposition.Incomplete, Failure.Message: failure })
        throw new InvalidOperationException("The idle session did not publish the recording failure.");
    wire.Next = "visible only\r\n"u8.ToArray();
    if (!(await session.ReadOutputAsync(deadline.Token))!.Contains("visible only"))
        throw new InvalidOperationException("A failed recording stopped the healthy terminal.");
    try
    {
        await session.PauseRecordingAsync(deadline.Token);
        throw new InvalidOperationException("A failed writer reported a successful pause.");
    }
    catch (IOException error) when (error.Message == failure) { }
    await session.ResumeRecordingAsync(deadline.Token);
    first.MarkIncomplete("Obsolete writer notification.");
    wire.Next = "after\r\n"u8.ToArray();
    await session.ReadOutputAsync(deadline.Token);
    await session.PauseRecordingAsync(deadline.Token);
    string logs = Path.Combine(folder.Path, "Logs");
    foreach (var (part, output) in new[] { ("0000", "before\r\n"), ("0001", "after\r\n") })
    {
        string FileFor(string suffix) => Directory.GetFiles(logs, $"*_{part}.{suffix}").Single();
        byte[] text = Utf16LogBytes(output);
        ExpectBytes(await File.ReadAllBytesAsync(FileFor("raw.tttylog")), System.Text.Encoding.UTF8.GetBytes(output));
        ExpectBytes(await File.ReadAllBytesAsync(FileFor("log")), text);
        ExpectBytes(await File.ReadAllBytesAsync(FileFor("term.tttylog")), text);
    }
}

static async Task TextTabsUseTheSerializedLogicalColumn()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    listener.Start();
    string path = Path.Combine(folder.Path, "tabs.ttty");
    await ConnectionProfile.CreateTelnet("Tabs", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
        recordText: true).SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
    using var server = await incoming;
    await session.ResizeAsync(10, 4, deadline.Token);
    await server.GetStream().WriteAsync("ABCDEFGHIJA\tB\r\nA\tB\r\n"u8.ToArray(), deadline.Token);
    server.Client.Shutdown(SocketShutdown.Send);
    while (await session.ProcessOutputAsync(deadline.Token)) { }
    byte[] bytes = await File.ReadAllBytesAsync(Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.log").Single());
    ExpectBytes(bytes, Utf16LogBytes("ABCDEFGHIJA\tB\r\nA\tB\r\n"));
}

static async Task PasteUsesNegotiatedBracketsWithoutAppendingEnter()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    listener.Start();
    string path = Path.Combine(folder.Path, "paste.ttty");
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    await ConnectionProfile.CreateTelnet("Paste console", "127.0.0.1", port).SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
    using var server = await incoming;
    NetworkStream wire = server.GetStream();
    await wire.ReadExactlyAsync(new byte[15], deadline.Token);
    await wire.WriteAsync("\u001B[?2004h>"u8.ToArray(), deadline.Token);
    while (await session.ReadOutputAsync(deadline.Token) is { } snapshot && !snapshot.SequenceEqual([">"])) { }
    await session.SendPasteAsync(TerminalPaste.Create("AB\r\nC"), 0, 0, cancellationToken: deadline.Token);
    byte[] bytes = new byte[17];
    await wire.ReadExactlyAsync(bytes, deadline.Token);
    ExpectBytes(bytes, "\u001B[200~AB\r\nC\u001B[201~"u8.ToArray());

    using var stop = new CancellationTokenSource();
    Task<bool> paced = session.SendPasteAsync(TerminalPaste.Create("XY"), 10000, 0,
        stopToken: stop.Token, cancellationToken: deadline.Token);
    byte[] started = new byte[7];
    await wire.ReadExactlyAsync(started, deadline.Token);
    ExpectBytes(started, "\u001B[200~X"u8.ToArray());
    try
    {
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "blocked"), deadline.Token);
        throw new InvalidOperationException("Interactive input entered an active paste.");
    }
    catch (InvalidOperationException exception) when (exception.Message == "A paste is in progress.") { }
    await wire.WriteAsync("\u001B[5n\u001B[?2004l\rREADY"u8.ToArray(), deadline.Token);
    while (await session.ReadOutputAsync(deadline.Token) is { } frame &&
        !frame.Any(row => row.StartsWith("READY", StringComparison.Ordinal))) { }
    stop.Cancel();
    if (await paced) throw new InvalidOperationException("The paced paste was not stopped.");
    byte[] closed = new byte[10];
    await wire.ReadExactlyAsync(closed, deadline.Token);
    ExpectBytes(closed, "\u001B[201~\u001B[0n"u8.ToArray());
    await session.SendPasteAsync(TerminalPaste.Create("界"), 0, 0, cancellationToken: deadline.Token);
    byte[] next = new byte["界"u8.Length];
    await wire.ReadExactlyAsync(next, deadline.Token);
    ExpectBytes(next, "界"u8.ToArray());
}

static async Task TerminalSearchRevealsNearbyMatchesAndPrioritizesVisibleRows()
{
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    var token = deadline.Token;
    TerminalSnapshot Snapshot(int rows) => new(Enumerable.Range(0, rows).Select(index =>
        new TerminalSnapshot.Row(index, index, 0, "match", false, default, null, null, 0)).ToArray(),
        false, 0, 0, 6, 1, 0, false, TerminalCursorShape.Block, false, default);
    var snapshot = Snapshot(10_005);
    var startAggregation = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
    var search = Task.Run(async () =>
    {
        await startAggregation.Task.WaitAsync(token);
        return TerminalSearch.Count(snapshot, "match", true, token);
    }, token);
    foreach (var (backwards, anchorRow, expectedRow) in new[]
    {
        (false, 4096, 4097), (true, 4096, 4095), (false, 10_004, 0), (true, 0, 10_004),
    })
    {
        var anchor = new TerminalMatch(anchorRow, 0, anchorRow, 5);
        TerminalMatch? found = TerminalSearch.FindNext(snapshot, "match", true, anchor, backwards, token);
        if (found?.StartRow != expectedRow || search.IsCompleted)
            throw new InvalidOperationException("Navigation required the count or returned the wrong nearest match.");
    }
    startAggregation.SetResult();
    var result = TerminalSearch.Prioritize(snapshot, snapshot.FindMatches("match", true, token),
        [new(0, 2, 0, 6), new(10_003, 10_005, 0, 6)], token);
    if (await search != 10_001 || result.Incomplete.Count != 5 || result.Matches.Length != 10_000 ||
        !new[] { 0, 1, 10_003, 10_004 }.All(row => result.Matches.Any(match => match.StartRow == row)))
        throw new InvalidOperationException("The search cache did not retain both visible sets.");
    int exact = TerminalSearch.Count(Snapshot(10_000), "match", true, token);
    if (exact != 10_000) throw new InvalidOperationException("Search marked exactly 10,000 results as partial.");
    var allVisible = TerminalSearch.Prioritize(snapshot, snapshot.FindMatches("match", true, token).Reverse(),
        [new(5000, 10_005, 0, 6), new(0, 5001, 0, 6)], token);
    if (allVisible.Incomplete.Count != 5 || !allVisible.Matches.Select(match => match.StartRow)
        .SequenceEqual(Enumerable.Range(0, TerminalSearch.Limit)))
        throw new InvalidOperationException("Visible matches exceeded the cache in pane order instead of document order.");

    // The second pane sees only the last cell of the wide character,
    // and the start of the match is above its visible rows.
    var rows = Enumerable.Range(0, 10_000).Select(index => new TerminalSnapshot.Row(
        index, index, 0, "X界", false, default, null, null, 0,
        Positions: [new(0, 1, 0, 1), new(1, 2, 1, 2)])).ToList();
    rows.Add(new(10_000, 10_000, 0, "  X", true, default, null, null, 0));
    rows.Add(new(10_001, 10_000, 3, "界", false, default, null, null, 0, Positions: [new(0, 1, 0, 2)]));
    var wrapped = new TerminalSnapshot([.. rows], false, 0, 0, 3, 2, 10_000, false, TerminalCursorShape.Block, false, default);
    var clipped = TerminalSearch.Prioritize(wrapped, wrapped.FindMatches("X界", true, token),
        [new(0, 2, 0, 3), new(10_001, 10_002, 1, 2)], token);
    if (clipped.Incomplete.Count != 1 || clipped.Matches.Length != TerminalSearch.Limit ||
        !clipped.Matches.Contains(new TerminalMatch(10_000, 2, 10_001, 1)))
        throw new InvalidOperationException("Clipping a wrapped wide character hid a visible search match.");
    int missing = Enumerable.Range(0, 10_000).Except(clipped.Matches.Select(match => match.StartRow)).Single();
    var uncached = TerminalSearch.FindNext(wrapped, "X界", true, new(missing - 1, 0, missing - 1, 2), backwards: false, token);
    if (uncached?.StartRow != missing)
        throw new InvalidOperationException("Search could not reach the next uncached match.");

    var longLine = new TerminalSnapshot(Enumerable.Range(0, 65).Select(row => new TerminalSnapshot.Row(
        row, 0, row * 1024, new string('A', 1024), row < 64, default, null, null, 0)).ToArray(),
        false, 0, 0, 1024, 1, 64, false, TerminalCursorShape.Block, false, default);
    var dense = TerminalSearch.Prioritize(longLine, longLine.FindMatches("AA", true, token),
        [new(64, 65, 0, 1024)], token);
    if (!dense.Incomplete.SetEquals([0]) || dense.Matches.Count(match => match.EndRow == 64) != 1024 ||
        !dense.Matches.Contains(new TerminalMatch(64, 1022, 64, 1024)))
        throw new InvalidOperationException("Literal search lost overlapping matches past the rule limits.");

    // Only the first 20 fragments of a 130-row line are visible. Its
    // final B takes precedence over all 10,000 hits in the preceding rows.
    var continued = Enumerable.Range(0, 100).Select(row => new TerminalSnapshot.Row(
        row, row, 0, new string('B', 100), false, default, null, null, 0))
        .Concat(Enumerable.Range(0, 130).Select(row => new TerminalSnapshot.Row(
            row + 100, 100, row * 100, row == 129 ? "B" : new string('x', 100), row != 129,
            default, null, null, 0))).ToArray();
    var history = new TerminalSnapshot(continued, false, 0, 0, 100, 20, 210, false, TerminalCursorShape.Block, false, default);
    var near = TerminalSearch.Prioritize(history, history.FindMatches("B", true, token),
        [new(100, 120, 0, 100)], token);
    if (!near.Matches.Contains(new TerminalMatch(229, 0, 229, 1)) || !near.Incomplete.SetEquals([0]))
        throw new InvalidOperationException("Prefetch evicted the tail of a visible logical line.");

    // The entire dense line above two overlapping panes and a single B
    // below them tie at one row. Keep the first 10,000 in document order.
    const int fragments = 32_769;
    var above = new TerminalSnapshot(Enumerable.Range(0, fragments + 4).Select(row =>
        row < fragments ? new TerminalSnapshot.Row(row, 0, row * 2, "BB", row + 1 < fragments, default, null, null, 0)
            : new TerminalSnapshot.Row(row, row, 0, row == fragments + 3 ? "B" : "x", false, default, null, null, 0))
        .ToArray(), false, 0, 0, 2, 2, fragments + 2, false, TerminalCursorShape.Block, false, default);
    var tied = TerminalSearch.Prioritize(above, above.FindMatches("B", true, token),
        [new(fragments + 1, fragments + 3, 0, 2), new(fragments, fragments + 2, 0, 2)], token);
    if (!tied.Incomplete.SetEquals([0, fragments + 3]) || tied.Matches.Length != 10_000 ||
        tied.Matches[0] != new TerminalMatch(0, 0, 0, 1) || tied.Matches[^1] != new TerminalMatch(4999, 1, 4999, 2))
        throw new InvalidOperationException("A long prefetched line lost its earliest matches when distances tied.");
}

static async Task SerialPasteStopsOnShortPhysicalWritesAsync()
{
    var profile = ConnectionProfile.CreateSerial("Short write", new SerialSettings("COM15"), localEcho: true);
    foreach (bool broadcast in new[] { false, true })
    {
        var wire = new PartialSerialWire(shortRequest: 2, completed: 0);
        await using var session = new TerminalSession(wire, profile, null, 100);
        await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), default);
        using var paste = TerminalPaste.Create(new string('X', 128));
        using var target = broadcast ? await session.PreparePasteAsync(paste, 0, 0, default, default, null, Task.FromResult(true)) : null;
        try
        {
            await (target is null ? session.SendPasteAsync(paste, 0, 0) : target.SendAsync(default));
            throw new IOException("Zero-byte COM completion reported success.");
        }
        catch (PasteWriteException failure) when (failure.DefiniteBytes == 0) { }
        if (session.AcceptsInput || !wire.Requests.SequenceEqual([6, 128]) ||
            !wire.Submitted.SelectMany(bytes => bytes).SequenceEqual("\u001b[200~"u8.ToArray()))
            throw new IOException("Zero-byte COM completion continued the open paste or left the session writable.");
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }
    foreach (bool bracketed in new[] { false, true })
    {
        var wire = new PartialSerialWire(bracketed ? 2 : 1);
        await using var session = new TerminalSession(wire, profile, null, 100);
        if (bracketed) await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?2004h"u8.ToArray(), default);
        using var paste = TerminalPaste.Create(bracketed ? "界B" : "ABC");
        try
        {
            await session.SendPasteAsync(paste, 0, 0);
            throw new InvalidOperationException("A short physical write completed the paste.");
        }
        catch (PasteWriteException) { }
        var screen = await session.GetOutputAsync();
        if (screen.Contains("A") == bracketed || screen.Any(line => line.Contains('界')) ||
            wire.Requests.Count != (bracketed ? 2 : 1) || wire.Submitted[^1].Length != 1 || session.AcceptsInput)
            throw new InvalidOperationException("A short serial write sent the remainder or confirmed incomplete input.");
        await session.ReleaseRetainedOutputAsync();
    }

    var healthy = new PartialSerialWire(0);
    await using var connected = new TerminalSession(healthy, profile, null, 100);
    using var full = TerminalPaste.Create(new string('a', 2000));
    if (!await connected.SendPasteAsync(full, 0, 0) || !healthy.Requests.SequenceEqual([1024, 976]))
        throw new InvalidOperationException("Complete physical writes were classified as short serial writes.");
    await connected.ReleaseRetainedOutputAsync();
}

static async Task DirectKeypadEnterUsesSessionMappingAsync()
{
    var profile = ConnectionProfile.CreateSerial("Numeric keypad", new SerialSettings("COM15"), localEcho: true);
    var draft = JsonNode.Parse(profile.ToEditorJson())!;
    draft["terminal"]!["enter"] = "lf";
    profile = profile.Edit(draft.ToJsonString());
    var wire = new PartialSerialWire(0);
    await using var session = new TerminalSession(wire, profile, null, 100);
    await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "A"u8.ToArray(), default);
    await session.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.KeypadEnter));
    await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "B\u001b="u8.ToArray(), default);
    await session.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.KeypadEnter));
    await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "C"u8.ToArray(), default);
    ExpectBytes(wire.Submitted[0], [10]);
    ExpectBytes(wire.Submitted[1], "\u001bOM"u8.ToArray());
    if (!(await session.GetOutputAsync()).Take(2).SequenceEqual(["A", "BC"]))
        throw new InvalidOperationException("Keypad Enter did not apply the numeric and application echo rules.");
    await session.ReleaseRetainedOutputAsync();
}

static async Task FailedUtf8InputDoesNotEchoOrReplay()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "failed-input.ttty");
    var serial = new SerialSettings("COM15", 115200, 8, "none", 1, "none", false, false);
    var profile = ConnectionProfile.CreateSerial("Failed input", serial, localEcho: true, recordTerminal: true);
    var wire = new InterruptedInputWire();
    var recording = SessionRecording.Open(path, profile);
    await using var session = new TerminalSession(wire, profile, recording, 100);
    long exports = NativeTerminalCoreDiagnostics.SnapshotExports;
    await session.DeliverInputAsync(new(TerminalInputKind.Text, "済"), CancellationToken.None);
    if (NativeTerminalCoreDiagnostics.SnapshotExports != exports)
        throw new InvalidOperationException("Committed text exported a terminal snapshot during delivery.");
    try
    {
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "未送信"), CancellationToken.None);
        throw new InvalidOperationException("The fixture write was expected to fail.");
    }
    catch (IOException exception) when (exception.Message == InterruptedInputWire.Failure) { }
    var held = await session.GetOutputAsync();
    if (!held.Contains("済") || wire.Submitted.Count != 2)
        throw new InvalidOperationException("A failed write changed local echo or was replayed.");
    ExpectBytes(wire.Submitted[0], "済"u8.ToArray());
    ExpectBytes(wire.Submitted[1], "未送信"u8[..2].ToArray());
    await session.DisposeAsync();
    string file = Directory.EnumerateFiles(folder.Path, "*.term.tttylog", SearchOption.AllDirectories).Single();
    ExpectBytes(await File.ReadAllBytesAsync(file), Utf16LogBytes("済"));
    await session.ReleaseRetainedOutputAsync();
}

static async Task SavedSerialProfileKeepsItsLineSettings()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "serial.ttty");
    var settings = new SerialSettings("COM15", 115200, 7, "even", 2, "dsrDtr", false, true);
    await ConnectionProfile.CreateSerial("Lab serial", settings, localEcho: true, recordRaw: true).SaveNewAsync(path);
    var saved = await ConnectionProfile.LoadAsync(path);
    if (saved.Type != "serial" || saved.Serial != settings || saved.Enter != "cr" ||
        saved.Backspace != "bs" || saved.LocalEcho != "on" || !saved.RecordRaw)
        throw new InvalidOperationException("The serial profile did not preserve the line and terminal settings.");

    try
    {
        ConnectionProfile.CreateSerial("Invalid", settings with { PortName = @"\\.\COM15" });
        throw new InvalidOperationException("A device namespace was accepted as a COM port name.");
    }
    catch (InvalidDataException) { }
}

static void VaultDecryptsAnIndependentFixedContainer()
{
    using var vector = System.Text.Json.JsonDocument.Parse(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "vault-v1-vector.json")));
    var fields = vector.RootElement;
    byte[] file = Convert.FromHexString(fields.GetProperty("file").GetString()!);
    byte[] password = VaultContainer.NormalizeMaster(fields.GetProperty("password").GetString()!);
    byte[] root = new byte[32];
    byte[] kek = new byte[32];
    try
    {
        OpenSsl.DeriveVaultKey(password, file.AsSpan(52, 16), kek);
        ExpectBytes(kek, Convert.FromHexString(fields.GetProperty("kek").GetString()!));
        VaultContainer.Validate(file);
        VaultContainer.Unwrap(file, password, root);
        ExpectBytes(root, Convert.FromHexString(fields.GetProperty("root").GetString()!));
        byte[] plaintext = VaultContainer.Decrypt(file, root);
        try { ExpectBytes(plaintext, System.Text.Encoding.UTF8.GetBytes(fields.GetProperty("plaintext").GetString()!)); }
        finally { CryptographicOperations.ZeroMemory(plaintext); }
        file[^1] ^= 1;
        try { VaultContainer.Decrypt(file, root); throw new InvalidOperationException("An altered vault tag was accepted."); }
        catch (CryptographicException) { }
    }
    finally
    {
        CryptographicOperations.ZeroMemory(password);
        CryptographicOperations.ZeroMemory(root);
        CryptographicOperations.ZeroMemory(kek);
    }
}

static void CredentialInputBoundsPreserveValidEncodings()
{
    ExpectBytes(VaultContainer.NormalizeMaster("example phrase e\u0301"), "example phrase é"u8.ToArray());
    string maximum = string.Concat(Enumerable.Repeat("\U0001F600", VaultContainer.MaximumMasterLength));
    ExpectBytes(VaultContainer.NormalizeMaster(maximum), System.Text.Encoding.UTF8.GetBytes(maximum));
    ExpectBytes(OpenSsl.PositiveInteger([0, 128], 1).ToArray(), [128]);
    try
    {
        _ = OpenSsl.PositiveInteger([1, 0], 1);
        throw new InvalidOperationException("An SSH integer exceeded the allowed unsigned width.");
    }
    catch (InvalidDataException) { }
}

static async Task MaximumPacketsDuringRekey()
{
    foreach (int tag in new[] { 32, 64, 16 })
    {
        string cipher = tag == 16 ? "aes128-gcm@openssh.com" : "aes128-ctr";
        string mac = tag == 64 ? "hmac-sha2-512-etm@openssh.com" : "hmac-sha2-256-etm@openssh.com";
        int maximum = 262144 - tag - 16 - 5;
        using var proposal = new SshWriter(262144);
        proposal.Byte(20);
        proposal.Raw(new byte[16]);
        foreach (string name in new[] { "curve25519-sha256", "ssh-ed25519", cipher, cipher, mac, mac, "none", "none", "" })
            proposal.Text(name);
        int remaining = maximum - proposal.Span.Length - 9;
        proposal.Text(string.Join(',', Enumerable.Repeat("en", (remaining + 1) / 3)));
        proposal.Byte(0);
        proposal.Number(0);
        byte[] next = new byte[maximum];
        next[0] = 2; // SSH_MSG_IGNORE
        System.Buffers.Binary.BinaryPrimitives.WriteInt32BigEndian(next.AsSpan(1), maximum - 5);
        using var stream = new MemoryStream();
        using var sender = new SshPackets(stream);
        using var reader = new SshPackets(stream);
        foreach (var direction in new[] { sender, reader })
            direction.SetKeys(direction == sender, new byte[16], new byte[tag == 16 ? 12 : 16], true,
                cipher, mac, new byte[tag == 16 ? 0 : tag]);
        await sender.SendAsync(proposal.Memory, default);
        await sender.SendAsync(next, default);
        stream.Position = 0;
        byte[] retained = await reader.ReadAsync(default);
        NativeSshNegotiation.Choose(proposal.Span, retained);
        // MemoryStream completes synchronously. Measure the next read while
        // retaining KEXINIT, independently of the session reservation counter.
        long before = GC.GetAllocatedBytesForCurrentThread();
        var read = reader.ReadAsync(default);
        if (!read.IsCompletedSuccessfully) throw new IOException("Expected a synchronous packet fixture.");
        byte[] received = read.Result;
        long allocated = GC.GetAllocatedBytesForCurrentThread() - before;
        ExpectBytes(retained, proposal.Span.ToArray());
        ExpectBytes(received, next);
        // Allow 4 KiB for CLR headers and task objects outside buffer accounting.
        if (allocated > 2 * 262144 + 4096)
            throw new IOException($"Excess SSH workspace: {allocated} bytes with {retained.Length} retained.");
        Console.WriteLine($"PASS SSH rekey tag={tag} retained={retained.Length} payload={received.Length} allocated={allocated}");
        if (tag == 32) CheckLargeExchangeProof(retained);
    }
}

static void CheckLargeExchangeProof(byte[] retained)
{
    using var client = new SshAgreement("curve25519-sha256");
    using var peer = new SshAgreement("curve25519-sha256");
    using var tx = new SshTrafficKeys();
    using var rx = new SshTrafficKeys();
    using var local = new SshWriter();
    local.Byte(20);
    local.Raw(new byte[16]);
    foreach (string name in new[] { "curve25519-sha256", "ssh-ed25519", "aes128-ctr", "aes128-ctr",
        "hmac-sha2-256-etm@openssh.com", "hmac-sha2-256-etm@openssh.com", "none", "none", "", "" })
        local.Text(name);
    local.Byte(0);
    local.Number(0);
    using var proof = new SshWriter();
    proof.Text("ssh-ed25519");
    proof.String(new byte[64]);
    using var host = new SshWriter();
    host.Text("ssh-ed25519");
    host.String(Convert.FromHexString("D75A980182B10AB7D54BFED3C964073A0EE172F3DAA62325AF021A68F707511A"));
    using var reply = new SshWriter();
    reply.Byte(31);
    reply.String(host.Span);
    reply.String(peer.PublicKey);
    reply.String(proof.Span);
    long before = GC.GetAllocatedBytesForCurrentThread();
    try
    {
        NativeSshExchange.Complete(client, "ssh-ed25519", "SSH-2.0-test"u8, local.Span, retained,
            new byte[32], reply.Span, tx, rx);
        throw new IOException("An invalid exchange signature was accepted.");
    }
    catch (InvalidDataException error) when (SessionProtocolErrors.Code(error) == SessionProtocolError.SshExchangeProof)
    {
        long allocated = GC.GetAllocatedBytesForCurrentThread() - before;
        if (allocated >= 65536) throw new IOException($"Copied the retained proposal during proof verification: {allocated} bytes.");
        Console.WriteLine($"PASS Large SSH exchange proof allocated={allocated}");
    }
}

static async Task SshPacketsAuthenticateBeforeReleasingPayload()
{
    foreach (string cipher in new[] { "aes128-gcm@openssh.com", "aes256-gcm@openssh.com", "aes128-ctr", "aes256-ctr" })
    {
        bool ctr = cipher.EndsWith("-ctr", StringComparison.Ordinal);
        byte[] key = new byte[cipher.StartsWith("aes128", StringComparison.Ordinal) ? 16 : 32];
        byte[] nonce = new byte[ctr ? 16 : 12];
        byte[] mac = ctr ? new byte[32] : [];
        using var stream = new MemoryStream();
        using (var outgoing = new SshPackets(stream))
        {
            outgoing.SetKeys(true, key.ToArray(), nonce.ToArray(), true, cipher, "hmac-sha2-256-etm@openssh.com", mac.ToArray());
            await outgoing.SendAsync("\x5etest-payload"u8.ToArray(), default);
        }
        byte[] packet = stream.ToArray();
        using (var valid = new SshPackets(new MemoryStream(packet)))
        {
            valid.SetKeys(false, key.ToArray(), nonce.ToArray(), true, cipher, "hmac-sha2-256-etm@openssh.com", mac.ToArray());
            ExpectBytes(await valid.ReadAsync(default), "\x5etest-payload"u8.ToArray());
        }
        packet[^1] ^= 1;
        using var altered = new SshPackets(new MemoryStream(packet));
        altered.SetKeys(false, key, nonce, true, cipher, "hmac-sha2-256-etm@openssh.com", mac);
        try { await altered.ReadAsync(default); throw new InvalidOperationException("An altered SSH packet was accepted."); }
        catch (CryptographicException error) when (SessionProtocolErrors.Code(error) == SessionProtocolError.SshPacketProtection) { }
    }
}

static async Task SshCredentialPacketsUseCoarseLengthBuckets()
{
    using var stream = new MemoryStream();
    using var writer = new SshPackets(stream);
    using var reader = new SshPackets(stream);
    try { await writer.SendAsync(new byte[5], default, padCredentials: true); }
    catch (InvalidOperationException) { }
    if (stream.Length != 0) throw new InvalidOperationException("A credential packet was sent before encryption.");

    foreach (string cipher in new[] { "aes128-gcm@openssh.com", "aes256-gcm@openssh.com", "aes128-ctr", "aes256-ctr" })
    {
        bool ctr = cipher.EndsWith("-ctr", StringComparison.Ordinal);
        foreach (int tagSize in ctr ? new[] { 32, 64 } : new[] { 16 })
        {
            string? mac = ctr ? $"hmac-sha2-{tagSize * 8}-etm@openssh.com" : null;
            int keySize = cipher.StartsWith("aes128", StringComparison.Ordinal) ? 16 : 32;
            int nonceSize = ctr ? 16 : 12;
            writer.SetKeys(true, new byte[keySize], new byte[nonceSize], true, cipher, mac, ctr ? new byte[tagSize] : []);
            reader.SetKeys(false, new byte[keySize], new byte[nonceSize], true, cipher, mac, ctr ? new byte[tagSize] : []);
            foreach (var (length, expectedBody) in new[] { (5, 128), (85, 128), (123, 128), (124, 256), (65536, 65664) })
            {
                byte[] payload = new byte[length];
                long start = stream.Position;
                await writer.SendAsync(payload, default, padCredentials: true);
                if (stream.Position - start != 4 + expectedBody + tagSize)
                    throw new InvalidOperationException("Incorrect size of a padded SSH credential packet.");
                stream.Position = start;
                ExpectBytes(await reader.ReadAsync(default), payload);
            }
        }
    }
}

static void OpenSslCiphersMatchIndependentVectors()
{
    // AES-128-CBC fixture with the traditional PEM derivation and an empty passphrase.
    ExpectBytes(OpenSsl.DecryptLegacyPem("AES-128-CBC", Convert.FromHexString("000102030405060708090a0b0c0d0e0f"),
        [], Convert.FromHexString("cd356969e1b016b933899e2cfc983681")), "PEM fixture"u8.ToArray());
    byte[] result = new byte[16];
    using (var counter = new OpenSsl.Ctr(Convert.FromHexString("2b7e151628aed2a6abf7158809cf4f3c"),
        Convert.FromHexString("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff"), encrypt: true))
    {
        byte[] plaintext = Convert.FromHexString("6bc1bee22e409f96e93d7e117393172a");
        counter.Transform(plaintext.AsSpan(0, 7), result.AsSpan(0, 7));
        counter.Transform(plaintext.AsSpan(7), result.AsSpan(7));
    }
    ExpectBytes(result, Convert.FromHexString("874d6191b620e3261bef6864990db6ce"));

    byte[] tag = new byte[16];
    OpenSsl.Gcm(true, new byte[32], new byte[12], [], new byte[16], result, tag);
    ExpectBytes(result, Convert.FromHexString("cea7403d4d606b6e074ec5d3baf39d18"));
    ExpectBytes(tag, Convert.FromHexString("d0d1c8a799996bf0265b98b5d48ab919"));
    ExpectBytes(OpenSsl.Hmac("SHA256", Enumerable.Repeat((byte)0x0b, 20).ToArray(), "Hi There"u8),
        Convert.FromHexString("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"));
}

static async Task TemporaryLocalEchoDoesNotRewriteTheProfile()
{
    var transport = new PausedSendWire();
    transport.Resume();
    var profile = ConnectionProfile.CreateSerial("Echo", new SerialSettings("COM1"));
    await using var session = new TerminalSession(transport, profile, null, 5000);
    await session.DeliverInputAsync(new(TerminalInputKind.Text, "hidden"));
    await session.SetLocalEchoAsync("on");
    await session.DeliverInputAsync(new(TerminalInputKind.Text, "shown"));
    if (!session.LocalEchoEnabled || profile.LocalEcho != "off")
        throw new InvalidOperationException("A temporary echo change altered the saved policy.");
    if (!(await session.GetOutputAsync()).SequenceEqual(["shown"]))
        throw new InvalidOperationException("The changed local echo policy did not affect submitted input.");
    await session.SetLocalEchoAsync("off");
    await session.DeliverInputAsync(new(TerminalInputKind.Text, "hidden again"));
    if (!(await session.GetOutputAsync()).SequenceEqual(["shown"]))
        throw new InvalidOperationException("Disabling local echo changed retained output.");
}

static async Task QueuedInputRejectsExcessWithoutDisconnecting()
{
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
    var transport = new PausedSendWire(unblocked: 1);
    await using var session = new TerminalSession(transport,
        ConnectionProfile.CreateSerial("Input", new SerialSettings("COM1")), null, 5000);
    await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?1002h\u001b[?1006h"u8.ToArray(), deadline.Token);
    var frame = (TerminalSnapshot)await session.GetOutputAsync(deadline.Token);
    var press = new TerminalMouseInput(0, 1, 1, false, false, TerminalModifiers.None, frame.Mouse.Generation);
    await session.SendMouseAsync(press, deadline.Token);
    var sends = new List<Task>();
    for (int index = 0; index < 256; index++) sends.Add(session.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.Up), deadline.Token));
    try
    {
        await session.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.Up), deadline.Token);
        throw new InvalidOperationException("The input item limit was exceeded.");
    }
    catch (ResourceLimitException) { }
    var release = session.SendMouseAsync(press with { Release = true }, deadline.Token);
    transport.Resume();
    await Task.WhenAll(sends);
    await release;
    await session.SendMouseAsync(press with { Column = 2, Motion = true }, deadline.Token);
    if (!transport.Last.AsSpan().SequenceEqual("\u001b[<0;2;2m"u8))
        throw new InvalidOperationException("A full input queue stranded a pressed mouse button.");
    await session.DeliverInputAsync(new(TerminalInputKind.Text, "still connected"), deadline.Token);
    if (transport.Writes != 259) throw new InvalidOperationException("Input refusal lost or duplicated an accepted send.");
}

static void SearchRangesSurviveReflowThatRetiresAnEarlierPrefix()
{
    var output = new TerminalOutput(6, 100, 4);
    output.Receive(TerminalReceiveSource.Data, System.Text.Encoding.UTF8.GetBytes(new string('x', 650) + "MARKER"));
    var original = output.GetRows();
    var match = original.Find("MARKER", true)!.Value;
    output.Resize(4, 4);
    var updated = output.GetRows();
    TerminalMatch? mapped = updated.MapMatchFrom(original, match);
    if (mapped != updated.Find("MARKER", true))
        throw new InvalidOperationException("A surviving range lost its anchor when reflow retired the earlier prefix.");
}

static void SearchRangesSurviveUnrelatedTextAppends()
{
    var output = new TerminalOutput();
    output.Receive(TerminalReceiveSource.Data, "prefix match"u8);
    var original = output.GetRows();
    var found = original.Find("match", true)!.Value;
    output.Receive(TerminalReceiveSource.Data, " and more"u8);
    var updated = output.GetRows();
    if (updated.MapMatchFrom(original, found) != found)
        throw new InvalidOperationException("An unchanged search range was lost when its row grew.");
}

static void TerminalStateBudgetRefusesGrowthWithoutChangingOtherTerminals()
{
    var quota = new ResourceQuota(350000);
    var output = new TerminalOutput(20, 100, 4, "utf-8", false, 1, quota);
    bool refused = false;
    for (int index = 0; index < 1000 && !refused; index++)
    {
        try { output.Receive(TerminalReceiveSource.Data, "abcdefghijklmnopqrst\r\n"u8); }
        catch (ResourceLimitException) { refused = true; }
    }
    if (!refused || quota.Used > 350000 || quota.Used < 0)
        throw new InvalidOperationException("Terminal state admission exceeded its quota.");
    var unaffected = new TerminalOutput();
    unaffected.Receive(TerminalReceiveSource.Data, "still connected"u8);
    ExpectRows(unaffected, ["still connected"]);
}

static void ResourceReservationsRejectOverflowAndReleaseTheirOwnership()
{
    var quota = new ResourceQuota(100);
    using var first = quota.Reserve(60);
    using (var second = quota.Reserve(40))
    {
        try { using var extra = quota.Reserve(1); throw new InvalidOperationException("Quota overflow was admitted."); }
        catch (ResourceLimitException) { }
        if (quota.Used != 100) throw new InvalidOperationException("Failed admission altered resource ownership.");
    }
    if (quota.Used != 60) throw new InvalidOperationException("Released reservation remained charged.");
    first.Resize(100);
    first.Resize(20);
    if (quota.Used != 20) throw new InvalidOperationException("Reservation resize did not preserve accounting.");
    var child = new ResourceQuota(100, quota);
    using var nested = child.Reserve(80);
    try { using var extra = child.Reserve(1); throw new InvalidOperationException("Parent quota overflow was admitted."); }
    catch (ResourceLimitException) { }
    if (child.Used != 80 || quota.Used != 100)
        throw new InvalidOperationException("Parent quota failure changed resource ownership.");
}

static void ErasedCellsUseTheCurrentBackgroundWithoutInventingText()
{
    var output = new TerminalOutput(columns: 6, screenRows: 2);
    output.Receive(TerminalReceiveSource.Data, "ABCDE\r\u001b[44m\u001b[2C\u001b[K"u8);
    ExpectRows(output, ["AB"]);
    var snapshot = output.GetRows();
    var cells = snapshot.GetCells(0).Span;
    if (cells.Length != 6 || cells[2].Style.Background != 0x0000EE || cells[5].Style.Background != 0x0000EE)
        throw new InvalidOperationException("Erase did not paint blank cells with the current background.");
    output.Receive(TerminalReceiveSource.Data, "\u001b[0mX"u8);
    ExpectRows(output, ["ABX"]);
    output.Resize(8, 2);
    ExpectRows(output, ["ABX"]);
}

static void LegacyReceiveResynchronizesBeforeControlBytes()
{
    var output = new TerminalOutput(receiveEncoding: "cp932");
    output.Receive(TerminalReceiveSource.Data, [0x9B]);
    output.Receive(TerminalReceiveSource.StandardError, "X"u8);
    output.Receive(TerminalReceiveSource.Data, [0x5B, 0x81, 0x60, 0x82, 0x0D, 0x0A, 0x41]);
    ExpectRows(output, ["X\u5ABC\uFF5E\uFFFD", "A"]);

    var euc = new TerminalOutput(receiveEncoding: "euc-jp");
    euc.Receive(TerminalReceiveSource.Data, [0xA1, 0xC1, 0xF9, 0xA1, 0x8E, 0xB1, 0x8F, 0xA1, 0xA1]);
    ExpectRows(euc, ["\uFF5E\u7E8A\uFF71\uFFFD"]);

    var strict932 = new TerminalOutput(receiveEncoding: "cp932");
    strict932.Receive(TerminalReceiveSource.Data, [0xA0, 0xFD, 0xFE, 0xFF]);
    ExpectRows(strict932, ["\uFFFD\uFFFD\uFFFD\uFFFD"]);
    var strict857 = new TerminalOutput(receiveEncoding: "cp857");
    strict857.Receive(TerminalReceiveSource.Data, [0xD5]);
    ExpectRows(strict857, ["\uFFFD"]);
    var strict950 = new TerminalOutput(receiveEncoding: "cp950");
    strict950.Receive(TerminalReceiveSource.Data, [0xA2, 0xA4]);
    ExpectRows(strict950, ["\u2550"]);
}

static void EveryProfileEncodingDecodesAscii()
{
    if (TerminalEncodings.Identifiers.Distinct().Count() != 47)
        throw new InvalidOperationException("The profile encoding inventory is incomplete.");
    foreach (string encoding in TerminalEncodings.Identifiers)
    {
        var output = new TerminalOutput(receiveEncoding: encoding);
        output.Receive(TerminalReceiveSource.Data, "A"u8);
        ExpectRows(output, ["A"]);
        output.ReleaseNativeState();
    }
}

static void JisDesignationsRemainIndependentOfVtCommands()
{
    var output = new TerminalOutput(receiveEncoding: "jis", receiveSevenBitKana: true);
    output.Receive(TerminalReceiveSource.Data, "\u001B("u8);
    output.Receive(TerminalReceiveSource.StandardError, "X"u8);
    output.Receive(TerminalReceiveSource.Data, "J\\~\u001B$B!A\u001B$(D!!\u001B(B\u000E1\u000F"u8);
    ExpectRows(output, ["X\u00A5\u203E\uFF5E\uFFFD\uFF71"]);
    output.Receive(TerminalReceiveSource.Data, "\u001B[1;1HA"u8);
    ExpectRows(output, ["A\u00A5\u203E\uFF5E\uFFFD\uFF71"]);
}

static async Task MissingComPortFailsTheSavedConnectionAttempt()
{
    if (!OperatingSystem.IsWindows()) return;
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "missing-com.ttty");
    await ConnectionProfile.CreateSerial("Missing port", new SerialSettings("COM4294967295")).SaveNewAsync(path);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    try
    {
        await using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
        throw new InvalidOperationException("An unavailable COM port reported a successful connection.");
    }
    catch (SerialOpenException exception) when (exception.Port == "COM4294967295" && exception.InnerException is System.ComponentModel.Win32Exception)
    {
        if (!exception.Message.Contains("COM4294967295", StringComparison.Ordinal))
            throw new InvalidOperationException("The failure did not identify the selected COM device.", exception);
    }
}

static async Task JisTransmissionUsesIcuDesignations()
{
    using var folder = new TemporaryDirectory();
    using var listener = new TcpListener(IPAddress.Loopback, 0);
    using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
    listener.Start();
    string path = Path.Combine(folder.Path, "jis.ttty");
    int port = ((IPEndPoint)listener.LocalEndpoint).Port;
    await ConnectionProfile.CreateTelnet("JIS console", "127.0.0.1", port, receiveEncoding: "cp932",
        transmitEncoding: "jis", japanese: new JapaneseSettings("@", "J", TransmitKana: "soSi"))
        .SaveNewAsync(path, deadline.Token);
    var incoming = listener.AcceptTcpClientAsync(deadline.Token);
    await using var session = await TerminalSession.ConnectAsync(path, deadline.Token);
    using var server = await incoming;
    NetworkStream wire = server.GetStream();
    await wire.ReadExactlyAsync(new byte[15], deadline.Token);
    try
    {
        await session.SendPasteAsync(TerminalPaste.Create("A\u301C"), 0, 0, cancellationToken: deadline.Token);
        throw new InvalidOperationException("A best-fit substitution was accepted.");
    }
    catch (System.Text.EncoderFallbackException) { }

    await session.SendPasteAsync(TerminalPaste.Create("\uFF5E\\\uFF71"), 0, 0, cancellationToken: deadline.Token);
    byte[] expected = "\u001B$B!A\u001B(B\\\u000E1\u000F"u8.ToArray();
    byte[] actual = new byte[expected.Length];
    await wire.ReadExactlyAsync(actual, deadline.Token);
    ExpectBytes(actual, expected);
    await wire.WriteAsync("\u001B[?1h>"u8.ToArray(), deadline.Token);
    while (await session.ReadOutputAsync(deadline.Token) is { } rows && !rows.Any(row => row.EndsWith('>'))) { }
    await session.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.Up), deadline.Token);
    await session.DeliverInputAsync(new(TerminalInputKind.Key, Key: TerminalKey.Left, Modifiers: TerminalModifiers.Control), deadline.Token);
    byte[] keys = new byte[9];
    await wire.ReadExactlyAsync(keys, deadline.Token);
    ExpectBytes(keys, "\u001BOA\u001B[1;5D"u8.ToArray());
}

static void WideCellsWrapAndEraseAsAWhole()
{
    var output = new TerminalOutput(columns: 4);
    output.Receive(TerminalReceiveSource.Data, "ABあ"u8);
    ExpectRows(output, ["ABあ"]);
    output.Receive(TerminalReceiveSource.Data, "X"u8);
    ExpectRows(output, ["ABあ", "X"]);
    output.Receive(TerminalReceiveSource.Data, "\u001B[1;4HZ"u8);
    ExpectRows(output, ["AB Z", "X"]);
}

static void UnicodeClustersKeepTheirTextAcrossReceiveChunks()
{
    var combined = new TerminalOutput(columns: 3);
    combined.Receive(TerminalReceiveSource.Data, "ABe"u8);
    combined.Receive(TerminalReceiveSource.Data, "\u0301"u8);
    ExpectRows(combined, ["ABe\u0301"]);
    combined.Receive(TerminalReceiveSource.Data, "Z"u8);
    ExpectRows(combined, ["ABe\u0301", "Z"]);

    var emoji = new TerminalOutput(columns: 4);
    emoji.Receive(TerminalReceiveSource.Data, "ABC\u2764"u8);
    emoji.Receive(TerminalReceiveSource.Data, "\uFE0F"u8);
    ExpectRows(emoji, ["ABC", "\u2764\uFE0F"]);

    var zeroWidth = new TerminalOutput(columns: 2);
    zeroWidth.Receive(TerminalReceiveSource.Data, "A\uFEFFB"u8);
    ExpectRows(zeroWidth, ["A\uFEFFB"]);
}

static void TerminalModesControlWrapAndLineMovement()
{
    var output = new TerminalOutput(columns: 4);
    output.Receive(TerminalReceiveSource.Data, "\u001B[?7lABCあ"u8);
    ExpectRows(output, ["ABあ"]);
    output.Receive(TerminalReceiveSource.Data, "\u001B[20h\nX"u8);
    ExpectRows(output, ["ABあ", "X"]);
    output.Receive(TerminalReceiveSource.Data, "\u001BDY\u001BEZ"u8);
    ExpectRows(output, ["ABあ", "X", " Y", "Z"]);
}

// Add the invocation beside RecordingFormatsProjectTheSameSessionIndependently:
// await RecordingPreservesUnicodeAcrossLargeLogBuffers();
// Console.WriteLine("PASS RecordingPreservesUnicodeAcrossLargeLogBuffers");

static async Task RecordingPreservesUnicodeAcrossLargeLogBuffers()
{
    using var folder = new TemporaryDirectory();
    string path = Path.Combine(folder.Path, "unicode-log-buffers.ttty");
    var profile = ConnectionProfile.CreateSerial("Unicode log buffers", new SerialSettings("COM1"),
        recordRaw: true, recordText: true, recordTerminal: true);
    await profile.SaveNewAsync(path);
    var recording = SessionRecording.Open(path, profile);
    var terminal = new TerminalOutput(1024, 5000, 4);
    var order = new SessionOrderGate();
    var lifecycle = new RecordingLifecycle(terminal, order, () => true, () => { }, _ => { }, null, recording, 1);
    lifecycle.Bind(profile);
    // The first surrogate pair straddles the builder's original 16-character chunk.
    // The combined line is wider than the stack scratch buffer in UTF-16, but fits the grid.
    string cluster = "\U0001F642" + new string('\u0301', 10);
    string text = new string('x', 15) + string.Concat(Enumerable.Repeat(cluster, 400)) + "\r\n";
    byte[] expected = System.Text.Encoding.UTF8.GetBytes(text);
    try
    {
        lifecycle.Receive(TerminalReceiveSource.Data, expected, CancellationToken.None);
        lifecycle.CompleteReceive(keepInterval: false);
    }
    finally { await recording.FinishAsync(); }
    if (recording.Failure is { } failure) throw new InvalidOperationException(failure);
    string directory = Path.Combine(folder.Path, "Logs");
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*.term.tttylog").Single()), Utf16LogBytes(text));
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*.raw.tttylog").Single()), expected);
    ExpectBytes(await File.ReadAllBytesAsync(Directory.GetFiles(directory, "*.log").Single()), Utf16LogBytes(text));
}

sealed class TemporaryDirectory : IDisposable
{
    private readonly DirectoryInfo directory = Directory.CreateDirectory(
        System.IO.Path.Combine(AppContext.BaseDirectory, $"tabtty-tests-{Guid.NewGuid():N}"));
    public string Path => directory.FullName;
    public void Dispose() => directory.Delete(recursive: true);
}

sealed class RecordingDateClock(DateTimeOffset utcNow) : TimeProvider
{
    public DateTimeOffset UtcNow { get; set; } = utcNow;
    public override DateTimeOffset GetUtcNow() => UtcNow;
    public override TimeZoneInfo LocalTimeZone { get; } =
        TimeZoneInfo.CreateCustomTimeZone("Recording test time", TimeSpan.FromHours(9), "Recording test time", null);
}

sealed class PausedSendWire(int unblocked = 0) : ISessionWire
{
    public byte[] Last { get; private set; } = [];
    private readonly TaskCompletionSource resume = new(TaskCreationOptions.RunContinuationsAsynchronously);
    public int Writes { get; private set; }
    public void Resume() => resume.TrySetResult();
    public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken) => ValueTask.FromResult(0);
    public async ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken)
    {
        if (Writes >= unblocked) await resume.Task.WaitAsync(cancellationToken);
        Last = buffer.ToArray();
        Writes++;
    }
    public void Dispose() => Resume();
}

sealed class PartialSerialWire(int shortRequest, int completed = 1) : ISessionWire
{
    internal List<int> Requests { get; } = [];
    internal List<byte[]> Submitted { get; } = [];
    public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token) => ValueTask.FromResult(0);
    public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
    {
        _ = WriteSomeAsync(buffer, token);
        return ValueTask.CompletedTask;
    }
    public ValueTask<int> WriteSomeAsync(ReadOnlyMemory<byte> buffer, CancellationToken token)
    {
        Requests.Add(buffer.Length);
        int count = Requests.Count == shortRequest ? completed : buffer.Length;
        Submitted.Add(buffer[..count].ToArray());
        return ValueTask.FromResult(count);
    }
    public void Dispose() { }
}

sealed class InterruptedInputWire : ISessionWire
{
    internal const string Failure = "Fixture lost the connection within a UTF-8 scalar.";
    internal List<byte[]> Submitted { get; } = [];
    public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken) => ValueTask.FromResult(0);
    public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken)
    {
        if (Submitted.Count == 0)
        {
            Submitted.Add(buffer.ToArray());
            return ValueTask.CompletedTask;
        }
        Submitted.Add(buffer[..2].ToArray());
        return ValueTask.FromException(new IOException(Failure));
    }
    public void Dispose() { }
}

sealed class RejectFirstLogWrite : IRecordingFile
{
    public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token) =>
        write.Submit(() => ValueTask.FromException(new IOException("Test disk is full.")));
    public ValueTask FlushAsync(CancellationToken token) => ValueTask.CompletedTask;
    public ValueTask DisposeAsync() => ValueTask.CompletedTask;
}

sealed class RecordingFailureWire : ISessionWire
{
    internal byte[] Next { get; set; } = [];

    public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken)
    {
        Next.AsSpan().CopyTo(buffer.Span);
        int length = Next.Length;
        Next = [];
        return ValueTask.FromResult(length);
    }

    public ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken cancellationToken) => ValueTask.CompletedTask;
    public void Dispose() { }
}
