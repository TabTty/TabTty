using TabTty.Core;

internal static partial class ArchitectureOwnershipContracts
{
    internal static async Task SshTinyAlternatingPayloadPreservesOrderAsync(int port)
    {
        using var directory = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(15));
        var token = deadline.Token;
        string path = Path.Combine(directory.Path, "burst.ttty");
        var profile = ConnectionProfile.CreateSsh("SSH stderr burst", "127.0.0.1", "tabtty-stderr-burst", port, recordRaw: true);
        await profile.SaveNewAsync(path, token);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        await using var session = await TerminalSession.ConnectAsync(path, token, interaction);
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "burst"), token);
        // Hold the terminal consumer while the independent packet reader
        // receives the peer's exit request between stdout/stderr fragments.
        await Task.Delay(500, token);
        for (int index = 0; index < 1536; index++)
        {
            if (index < 768 && session.ConnectionDetails.Contains("exit-status"))
                throw new InvalidOperationException($"Exit status overtook terminal data at byte {index}.");
            if (!await session.ProcessOutputAsync(token))
                throw new InvalidOperationException("The terminal ended during the alternating data/stderr burst.");
        }
        if (!session.ConnectionDetails.Contains("exit-status: 7"))
            throw new InvalidOperationException("Exit status was not published after the preceding terminal data.");
        while (!(await session.ReadOutputAsync(token) ?? throw new IOException("The burst ended before its marker."))
            .Contains("burst finished")) { }
        if (!session.AcceptsInput) throw new InvalidOperationException("Exit status ended the reverse input direction.");
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "reverse"), token);
        IReadOnlyList<string>? last = null;
        while (await session.ReadOutputAsync(token) is { } output) last = output;
        if (last?.Contains("reverse confirmed") != true)
            throw new InvalidOperationException("Input after exit status did not reach the peer.");
        await session.PauseRecordingAsync(token);
        string file = Directory.EnumerateFiles(Path.Combine(directory.Path, "Logs"), "*.raw.tttylog").Single();
        byte[] expected = System.Text.Encoding.ASCII.GetBytes(string.Concat(Enumerable.Repeat("AB", 768)) +
            "\r\nburst finished\r\nreverse confirmed");
        if (!(await File.ReadAllBytesAsync(file, token)).AsSpan().SequenceEqual(expected))
            throw new InvalidOperationException("Alternating SSH data/stderr or exit status changed the exact raw payload.");
    }

    internal static async Task SshStartupDeliversOnlyPriorOutputAsync(int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        var profile = ConnectionProfile.CreateSsh("Startup order", "127.0.0.1", "tabtty-startup-order", port);
        // A changed host key after each group proves the packet reader reached
        // that point even while measurement or local delivery is suspended.
        var openRead = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var laterRead = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var admitting = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var resume = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int decisions = 0;
        var interaction = new SshInteraction((_, _) =>
        {
            decisions++;
            if (decisions == 2) openRead.SetResult();
            if (decisions == 3) laterRead.SetResult();
            return Task.FromResult(true);
        }, (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        bool sized = false;
        string startup = "";
        async Task<(int, int)> MeasureAsync(CancellationToken cancellation)
        {
            await openRead.Task.WaitAsync(cancellation);
            sized = true;
            return (80, 24);
        }
        async Task ConsumeAsync(TerminalReceiveSource source, byte[] bytes, CancellationToken cancellation)
        {
            if (!sized) throw new InvalidOperationException("Early data raced with the initial terminal resize.");
            if (source == TerminalReceiveSource.StandardError)
            {
                if (startup != "openpri" || !bytes.AsSpan().SequenceEqual("or"u8))
                    throw new InvalidOperationException("SSH startup stderr was lost or reordered.");
                admitting.SetResult();
                await resume.Task.WaitAsync(token);
            }
            startup += System.Text.Encoding.ASCII.GetString(bytes);
        }

        var opening = SshSessionWire.OpenAsync(profile, interaction, MeasureAsync, ConsumeAsync, token, token);
        try
        {
            var both = Task.WhenAll(laterRead.Task, admitting.Task);
            if (await Task.WhenAny(opening, both).WaitAsync(token) == opening)
            {
                var early = await opening;
                await early.CloseAsync();
                throw new InvalidOperationException("A shell became ready before the receiver admitted stderr.");
            }
        }
        finally { resume.TrySetResult(); }
        var wire = await opening;
        try
        {
            if (startup != "openprior") throw new InvalidOperationException($"Unexpected SSH startup output: {startup}");
            await wire.DeliverPayloadAsync(new byte[64], ConsumeAsync, token);
            if (startup != "openpriorlater") throw new InvalidOperationException("The ready session lost post-shell output.");
        }
        finally { await wire.CloseAsync(); }
    }

    internal static async Task SshReplyTimeoutSurvivesChannelCloseAsync(int port)
    {
        using var directory = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        string path = Path.Combine(directory.Path, "timeout.ttty");
        await ConnectionProfile.CreateSsh("No send credit", "127.0.0.1", "tabtty-startup-timeout", port)
            .SaveNewAsync(path);
        var document = System.Text.Json.Nodes.JsonNode.Parse(await File.ReadAllTextAsync(path))!;
        document["connection"]!["waitSeconds"] = 2;
        await File.WriteAllTextAsync(path, document.ToJsonString());
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        await using var session = await TerminalSession.ConnectAsync(path, deadline.Token, interaction);
        try
        {
            while (await session.ProcessOutputAsync(deadline.Token)) { }
            await session.WaitForTerminalPeerCloseAsync(deadline.Token);
            throw new InvalidOperationException("The timed-out reply was reported as a clean disconnect.");
        }
        catch (OperationCanceledException) when (!deadline.IsCancellationRequested) { }
        if (!(await session.GetOutputAsync(deadline.Token)).Contains("SAFE"))
            throw new InvalidOperationException("The timed-out reply erased earlier SSH output.");
    }

    internal static async Task SshFailedReceiveGrantEndsSessionAsync(int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        var token = deadline.Token;
        var profile = ConnectionProfile.CreateSsh("Receive grant", "127.0.0.1", "tabtty-startup-credit", port);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        PacketWriteFixture? packets = null;
        // Consume the startup query separately. The peer then sends half the
        // receive window, so the first outgoing packet is a window adjustment.
        var wire = await SshSessionWire.OpenAsync(profile, interaction, _ => Task.FromResult((80, 24)),
            (_, _, _) => Task.CompletedTask, token, token, stream => packets = new(stream));
        await using var session = new TerminalSession(wire, profile, null, 100);
        using var grant = packets!.PauseWrite(1);
        grant.Release.TrySetResult();
        try
        {
            while (await session.ProcessOutputAsync(token)) { }
            await session.WaitForTerminalPeerCloseAsync(token);
            throw new InvalidOperationException("A failed receive grant was reported as a clean disconnect.");
        }
        catch (IOException) when (grant.Issued.Task.IsCompletedSuccessfully) { }
        finally
        {
            await session.DisposeAsync();
            await session.ReleaseRetainedOutputAsync();
        }
    }

    internal static async Task SshStartupReplyWaitsForReceiveCreditAsync(int port)
    {
        using var directory = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        var profile = ConnectionProfile.CreateSsh("Startup credit", "127.0.0.1", "tabtty-startup-credit", port);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        await using var session = await TerminalSession.ConnectReviewedAsync(
            Path.Combine(directory.Path, "credit.ttty"), profile, null, token, interaction);
        // The peer opens its send window only after receiving consumption credit.
        Task key = session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        while (await session.ProcessOutputAsync(token))
        {
            if (!(await session.GetOutputAsync(token)).Contains("ordered")) continue;
            await key;
            return;
        }
        throw new InvalidOperationException("Startup reply and subsequent key did not reach the peer in order.");
    }

    internal static async Task SshStartupRetainsAdmittedBatchesAsync(int port, bool cancel)
    {
        using var directory = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
        string user = cancel ? "tabtty-startup-drain" : "tabtty-startup-limit";
        var profile = ConnectionProfile.CreateSsh("Startup history", "127.0.0.1", user, port);
        var afterRead = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int keys = 0, samples = 0;
        var interaction = new SshInteraction((_, _) =>
        {
            if (++keys == 2) afterRead.SetResult();
            return Task.FromResult(true);
        }, (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        async Task<(int, int)> MeasureAsync(CancellationToken token)
        {
            if (cancel && ++samples == 2)
            {
                await afterRead.Task.WaitAsync(token);
                stop.Cancel();
                token.ThrowIfCancellationRequested();
            }
            return (80, 24);
        }
        TerminalSession? history = null;
        try
        {
            await using var unexpected = await TerminalSession.ConnectReviewedAsync(
                Path.Combine(directory.Path, "history.ttty"), profile, null, stop.Token, interaction,
                viewport: MeasureAsync, retainReceiveFailure: session => history = session);
            throw new InvalidOperationException("Startup unexpectedly succeeded.");
        }
        catch (OperationCanceledException) when (cancel && stop.IsCancellationRequested && !deadline.IsCancellationRequested) { }
        catch (ResourceLimitException error) when (!cancel && SessionProtocolErrors.Code(error) == SessionProtocolError.TerminalReplyLimit) { }
        try
        {
            if (history is null || !(await history.GetOutputAsync(deadline.Token)).Contains(cancel ? "AFTER" : "SAFE"))
                throw new InvalidOperationException("A completed startup batch was missing from history.");
        }
        finally { if (history is not null) await history.ReleaseRetainedOutputAsync(); }
    }

    internal static async Task SshStartupFailurePreservesOriginalRecordingAsync(int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        var token = deadline.Token;
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        const string output = "early data early stderr";
        byte[] expectedRaw = System.Text.Encoding.UTF8.GetBytes(output);
        byte[] expectedText = [0xff, 0xfe, .. System.Text.Encoding.Unicode.GetBytes(output)];
        await CheckAsync(cancel: false);
        await CheckAsync(cancel: true);

        async Task CheckAsync(bool cancel)
        {
            using var directory = new TemporaryDirectory();
            using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
            string path = Path.Combine(directory.Path, "startup.ttty");
            string user = cancel ? "tabtty-shell-cancelled" : "tabtty-shell-refused";
            var profile = ConnectionProfile.CreateSsh("Startup recording", "127.0.0.1", user, port, recordRaw: true,
                recordText: true, recordTerminal: true);
            await profile.SaveNewAsync(path, token);
            string logs = Path.Combine(directory.Path, "Logs");
            TerminalSession? history = null;
            Task<TerminalSession> connecting = TerminalSession.ConnectReviewedAsync(path, profile, null, stop.Token,
                interaction, retainReceiveFailure: failed => history = failed);
            if (cancel)
            {
                while (!Directory.Exists(logs) || !Directory.EnumerateFiles(logs, "*.raw.tttylog")
                    .Any(file => new FileInfo(file).Length == expectedRaw.Length))
                {
                    if (connecting.IsCompleted) throw new InvalidOperationException("The held shell did not remain pending.");
                    await Task.Delay(15, token);
                }
                stop.Cancel();
            }
            try
            {
                await using var unexpected = await connecting.WaitAsync(token);
                throw new InvalidOperationException("A failed startup activated its session.");
            }
            catch (OperationCanceledException) when (cancel && stop.IsCancellationRequested && !token.IsCancellationRequested) { }
            catch (IOException error) when (!cancel && SessionProtocolErrors.Code(error) == SessionProtocolError.SshStartupRefused) { }

            try
            {
                if (history is null || !(await history.GetOutputAsync(token)).SequenceEqual(new[] { output }))
                    throw new InvalidOperationException("The tab lost output admitted before shell startup ended.");
            }
            finally
            {
                if (history is not null) await history.ReleaseRetainedOutputAsync();
            }

            foreach (var (pattern, expected) in new[]
            {
                ("*.raw.tttylog", expectedRaw), ("*.log", expectedText), ("*.term.tttylog", expectedText)
            })
            {
                string file = Directory.EnumerateFiles(logs, pattern).Single();
                var bytes = await File.ReadAllBytesAsync(file, token);
                if (!bytes.AsSpan().SequenceEqual(expected))
                    throw new InvalidOperationException($"Startup failure changed its admitted output in {pattern}.");
                using var closed = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.None);
            }
        }
    }

    internal static async Task SftpLateOpenAndClosePreserveTheOriginalSlotAsync(int port, bool timeOut = false)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        using var cancelOpen = new CancellationTokenSource();
        using var cancelReopen = new CancellationTokenSource();
        var token = deadline.Token;
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        var old = await OpenAsync("tabtty-delayed-sftp");
        try
        {
            if (timeOut)
            {
                Task<SftpClient> attempt = old.OpenTransferAsync("utf-8", token);
                await ExpectLineAsync(old, "old open pending\n");
                try
                {
                    using var unexpected = await attempt;
                    throw new InvalidOperationException("The unanswered OPEN unexpectedly completed.");
                }
                catch (TimeoutException) { }
                await ExpectReopenTimeoutAsync();
                await old.WriteAsync("release open"u8.ToArray(), token);
                await ExpectLineAsync(old, "old close pending\n");
                await ExpectReopenTimeoutAsync();
                await old.WriteAsync("release close"u8.ToArray(), token);
                using var reopened = await old.OpenTransferAsync("utf-8", token);
                await reopened.CreateDirectoryAsync("/home/after-expiry"u8.ToArray(), token);
                if (await reopened.StatAsync("/home/after-expiry"u8.ToArray(), token) is null)
                    throw new InvalidOperationException("An expired waiter changed the new SFTP instance.");
                return;
            }
            Task<SftpClient> opening = old.OpenTransferAsync("utf-8", cancelOpen.Token);
            await ExpectLineAsync(old, "old open pending\n");
            cancelOpen.Cancel();
            await ExpectCancelledAsync(opening);
            Task<SftpClient> cancelledReopen = old.OpenTransferAsync("utf-8", cancelReopen.Token);
            try
            {
                using var unexpected = await old.OpenTransferAsync("utf-8", token);
                throw new InvalidOperationException("More than one reopen waiter was admitted.");
            }
            catch (SftpException error) when (error.Failure == SftpFailure.Capacity) { }
            cancelReopen.Cancel();
            await ExpectCancelledAsync(cancelledReopen);
            Task<SftpClient> reopening = old.OpenTransferAsync("utf-8", token);
            await old.WriteAsync("release open"u8.ToArray(), token);
            await ExpectLineAsync(old, "old close pending\n");
            if (reopening.IsCompleted)
                throw new InvalidOperationException("Late OPEN released the closing slot before CLOSE.");
            await old.WriteAsync("probe"u8.ToArray(), token);
            await ExpectLineAsync(old, "terminal alive\n");

            var replacement = await OpenAsync("tabtty-send-progress");
            try
            {
                using var newSftp = await replacement.OpenTransferAsync("utf-8", token);
                await newSftp.CreateDirectoryAsync("/home/replacement"u8.ToArray(), token);
                await old.WriteAsync("release close"u8.ToArray(), token);
                using var oldSftp = await reopening.WaitAsync(token);
                await oldSftp.CreateDirectoryAsync("/home/reopened"u8.ToArray(), token);
                if ((await newSftp.StatAsync("/home/replacement"u8.ToArray(), token)) is null ||
                    (await newSftp.StatAsync("/home/reopened"u8.ToArray(), token)) is not null)
                    throw new InvalidOperationException("Old channel completion changed the replacement provider's state.");
            }
            finally { await replacement.CloseAsync(); }
        }
        finally { await old.CloseAsync(); }

        async Task<SshSessionWire> OpenAsync(string user)
        {
            var profile = ConnectionProfile.CreateSsh("SFTP slot fixture", "127.0.0.1", user, port, methods: ["password"]);
            if (timeOut)
            {
                var json = System.Text.Json.Nodes.JsonNode.Parse(profile.ToEditorJson())!;
                json["connection"]!["waitSeconds"] = 2;
                profile = profile.Edit(json.ToJsonString());
            }
            return (SshSessionWire)await SshSessionWire.OpenAsync(profile, interaction, _ => Task.FromResult((80, 24)),
                (_, _, _) => Task.CompletedTask, token, token);
        }

        async Task ExpectReopenTimeoutAsync()
        {
            var reopening = old.OpenTransferAsync("utf-8", token);
            await old.WriteAsync("probe"u8.ToArray(), token);
            await ExpectLineAsync(old, "terminal alive\n");
            try
            {
                using var unexpected = await reopening;
                throw new InvalidOperationException("An unanswered channel released the original SFTP slot.");
            }
            catch (SftpException error) when (error.Failure == SftpFailure.Timeout) { }
        }

        async Task ExpectLineAsync(ISessionWire wire, string expected)
        {
            byte[] bytes = new byte[expected.Length];
            byte[] scratch = new byte[bytes.Length];
            for (int offset = 0; offset < bytes.Length;)
            {
                int read = await wire.DeliverPayloadAsync(scratch.AsMemory(0, bytes.Length - offset),
                    (source, payload, _) =>
                    {
                        if (source != TerminalReceiveSource.Data)
                            throw new InvalidOperationException("Unexpected stderr during SFTP slot retirement.");
                        payload.CopyTo(bytes.AsSpan(offset));
                        return Task.CompletedTask;
                    }, token);
                if (read <= 0) throw new IOException("The terminal channel ended during SFTP slot retirement.");
                offset += read;
            }
            if (System.Text.Encoding.ASCII.GetString(bytes) != expected)
                throw new InvalidOperationException("Unexpected terminal data during SFTP slot retirement.");
        }

        async Task ExpectCancelledAsync(Task<SftpClient> attempt)
        {
            try
            {
                using var unexpected = await attempt.WaitAsync(token);
                throw new InvalidOperationException("A cancelled SFTP attempt remained active.");
            }
            catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        }
    }

    private static async Task CancelledPacketLeavesTheCipherAndCreditUntouchedAsync()
    {
        using var memory = new MemoryStream();
        using var writer = new SshPackets(memory);
        using var reader = new SshPackets(memory);
        byte[] key = new byte[16], nonce = new byte[12];
        const string cipher = "aes128-gcm@openssh.com";
        writer.SetKeys(true, key.ToArray(), nonce.ToArray(), true, cipher, null, []);
        reader.SetKeys(false, key.ToArray(), nonce.ToArray(), true, cipher, null, []);
        using var stopped = new CancellationTokenSource();
        stopped.Cancel();
        byte[] payload = "channel data"u8.ToArray();
        var abandoned = new SshSendProgress(payload.Length);
        try
        {
            await writer.SendChannelAsync(payload, default, stopped.Token,
                () => throw new InvalidOperationException("Uncommitted credit was consumed."), abandoned, payload.Length);
            throw new InvalidOperationException("Precommit cancellation did not stop the packet.");
        }
        catch (OperationCanceledException) { }
        abandoned.Settle();
        if (memory.Length != 0 || abandoned.State != new SshSendState(payload.Length, 0, null, null, true))
            throw new InvalidOperationException("Cancellation changed the uncommitted packet or its disposition.");

        var progress = new SshSendProgress(payload.Length);
        int credit = 0;
        await writer.SendChannelAsync(payload, default, default, () => credit += payload.Length, progress, payload.Length);
        progress.Settle();
        memory.Position = 0;
        if (!(await reader.ReadAsync(default)).AsSpan().SequenceEqual(payload) || credit != payload.Length ||
            progress.State != new SshSendState(payload.Length, payload.Length, null, null, true))
            throw new InvalidOperationException("The packet after precommit cancellation used a changed cipher or credit state.");
    }

    internal static async Task SshTerminalAndSftpRetainCommittedPacketsAsync(int port)
    {
        SharedChannelCreditRequiresCommitment();
        await StopAtEmptyWindowDuringRekeyAsync(port);
        await CancelSplitDirectoryCreationAsync(port);
        await IncompleteSshInputStopsTheNextKeyAsync(port);
        await MacroCannotLeaveAnOpenUnitAsync(port);
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        var token = deadline.Token;
        var profile = ConnectionProfile.CreateSsh("Send progress", "127.0.0.1", "tabtty-send-progress", port,
            methods: ["password"]);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        PacketWriteFixture? packets = null;

        using var echoed = new MemoryStream();
        var transport = await ConnectAsync();
        try
        {
            const int packet = 32768;
            byte[] input = new byte[2 * packet + 8];
            input.AsSpan(0, packet).Fill(0x41);
            input.AsSpan(packet).Fill(0x42);
            var progress = new SshSendProgress(input.Length);
            SshSendState initial = progress.State;
            using var stopped = CancellationTokenSource.CreateLinkedTokenSource(token);
            using var abandoned = new CancellationTokenSource();
            Task waiting = progress.WaitForChangeAsync(initial, token);
            using var pause = packets!.PauseWrite(ordinal: 2);
            var sending = transport.SubmitPreparedAsync(input, stopped.Token, progress).AsTask();
            await pause.Issued.Task.WaitAsync(token);
            await waiting;
            SshSendState pending = progress.State;
            if (pending != new SshSendState(input.Length, packet, new(packet, packet), null, false) ||
                pending.Uncommitted != new SshSendRange(2 * packet, 8))
                throw new InvalidOperationException($"The terminal's committed range was incorrect: {pending}.");
            Task observation = progress.WaitForChangeAsync(pending, abandoned.Token);
            abandoned.Cancel();
            try { await observation; throw new InvalidOperationException("The abandoned observer still waited."); }
            catch (OperationCanceledException) { }
            stopped.Cancel();
            if (sending.IsCompleted || progress.State != pending)
                throw new InvalidOperationException("Stop ended a write after cipher commitment.");
            using (var receipt = CancellationTokenSource.CreateLinkedTokenSource(token))
            {
                receipt.CancelAfter(TimeSpan.FromSeconds(3));
                while (echoed.Length < packet && await transport.ReceiveAsync(receipt.Token) == ReceiveOutcome.Delivered) { }
                if (!echoed.ToArray().AsSpan().SequenceEqual(input.AsSpan(0, packet)))
                    throw new IOException("The peer did not receive exactly the first committed SSH payload.");
            }
            Task uncertain = progress.WaitForChangeAsync(pending, token);
            pause.Dispose();
            await uncertain;
            var result = await sending.WaitAsync(token);
            if (result.Status != TransportSubmission.Uncertain || result.DefiniteBytes != packet ||
                result.Error is not IOException ||
                result.Ssh != new SshSendState(input.Length, packet, null, new(packet, packet), true) ||
                packets.WritesSinceArm != 2)
                throw new InvalidOperationException("The terminal lost its definite prefix, uncertain packet or unsent suffix.");
            await RequireFailedDrainAsync(transport);
        }
        finally { await transport.DisconnectAsync().WaitAsync(token); }

        transport = await ConnectAsync();
        try
        {
            using var startup = packets!.PauseWrite(int.MaxValue);
            using var sftp = await transport.OpenTransferAsync("utf-8", token);
            if (!sftp.IsOpen || packets.WritesSinceArm != 3)
                throw new InvalidOperationException("Expected one channel OPEN, one subsystem request and one INIT before VERSION.");
            await QueuedWritesKeepOneFrameAsync(sftp, packets!, token);
            await DelayedConsumersKeepBoundedBlocksAsync(sftp, token);
            await BoundSftpWaitersAsync(sftp, packets!, token);
            using var stopped = CancellationTokenSource.CreateLinkedTokenSource(token);
            using var pause = packets!.PauseWrite(ordinal: 1);
            Task mutation = sftp.CreateDirectoryAsync("/home/uncertain-final-fixture"u8.ToArray(), stopped.Token);
            await pause.Issued.Task.WaitAsync(token);
            stopped.Cancel();
            if (mutation.IsCompleted)
                throw new InvalidOperationException("The SFTP request released an in-flight final mutation packet.");
            pause.Dispose();
            try { await mutation.WaitAsync(token); throw new InvalidOperationException("The failed final packet was reported as successful."); }
            catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome) { }
            if (sftp.IsOpen) throw new InvalidOperationException("SFTP admitted a follow-up after an uncertain frame.");
            await RequireFailedDrainAsync(transport);
        }
        finally { await transport.DisconnectAsync().WaitAsync(token); }

        var pasteProfile = ConnectionProfile.CreateSsh("Paste progress", "127.0.0.1", "tabtty-paste-progress", port,
            methods: ["password"]);
        var interrupted = new TerminalSession(await OpenWireAsync(pasteProfile), pasteProfile, null, 100);
        IOException? packetFailure = null;
        try
        {
            using var paste = TerminalPaste.Create("A😀Z");
            using var pause = packets!.PauseWrite(ordinal: 3);
            Task<bool> sending = interrupted.SendPasteAsync(paste, 0, 0, token, token);
            await pause.Issued.Task.WaitAsync(token);
            pause.Dispose();
            try { await sending.WaitAsync(token); throw new InvalidOperationException("An uncertain paste succeeded."); }
            catch (PasteWriteException error) when (error is { DefiniteBytes: 4, InnerException: IOException cause })
            {
                packetFailure = cause;
            }
            if (packets.WritesSinceArm != 3)
                throw new InvalidOperationException("The paste replayed bytes after the uncertain packet.");
        }

        finally
        {
            // An interrupted paste starts the drain itself. With no reader,
            // the pending failure must reach the owner awaiting disposal.
            try
            {
                await interrupted.DisposeAsync();
                if (packetFailure is not null) throw new InvalidOperationException("Paste lost its packet failure.");
            }
            catch (IOException error) when (ReferenceEquals(packetFailure, error)) { }
            finally { await interrupted.ReleaseRetainedOutputAsync(); }
        }

        async Task RequireFailedDrainAsync(SessionTransport connection)
        {
            await connection.PeerClosed.WaitAsync(token);
            if (connection.PeerCloseFailure is not IOException cause)
                throw new InvalidOperationException("Packet failure was reported as normal closure.");
            try
            {
                while (await connection.ReceiveAsync(token) == ReceiveOutcome.Delivered) { }
                throw new InvalidOperationException("Drain did not report the interrupted packet.");
            }
            catch (IOException error) when (ReferenceEquals(error, cause)) { }
        }

        await CheckAiCutoffAsync("ABC", expectedBytes: 2, expectedPackets: 1);
        await CheckAiCutoffAsync("😀Z", expectedBytes: 4, expectedPackets: 2);
        await CheckAiPasteWithoutCreditAsync();

        async Task CheckAiPasteWithoutCreditAsync()
        {
            var initial = ConnectionProfile.CreateSsh("Zero credit", "127.0.0.1", "tabtty-ownership", port, methods: ["password"]);
            var json = System.Text.Json.Nodes.JsonNode.Parse(initial.ToEditorJson())!;
            json["connection"]!["waitSeconds"] = 2;
            var zeroCredit = initial.Edit(json.ToJsonString());
            await using var terminal = new TerminalSession(await OpenWireAsync(zeroCredit), zeroCredit, null, 100);
            var lease = terminal.TryGrantAiInput() ?? throw new InvalidOperationException("AI input was not admitted.");
            try
            {
                long layout = await terminal.ObserveAiAsync((_, observed) => observed.LayoutEpoch, token);
                var attempt = new AiInputAttempt(lease, layout, token);
                using var monitor = packets!.PauseWrite(int.MaxValue);
                using var paste = TerminalPaste.Create("A");
                try
                {
                    await terminal.SendAiPasteAsync(paste, 0, 0, false, attempt, token);
                    throw new InvalidOperationException("A peer without credit received a paste.");
                }
                catch (PasteWriteException error) when (error is { Submission: TransportSubmission.NotIssued,
                    DefiniteBytes: 0, InnerException: TimeoutException } && !token.IsCancellationRequested) { }
                if (attempt.Admitted || attempt.Submission != TransportSubmission.NotIssued ||
                    packets.WritesSinceArm != 0 || terminal.AiConnectionEnded)
                    throw new InvalidOperationException("An SSH credit wait was treated as an issued paste or disconnected the session.");
            }
            finally { await terminal.ReleaseAiInputAsync(lease); }
        }

        async Task CheckAiCutoffAsync(string text, int expectedBytes, int expectedPackets)
        {
            await using var terminal = new TerminalSession(await OpenWireAsync(pasteProfile), pasteProfile, null, 100);
            var lease = terminal.TryGrantAiInput() ?? throw new InvalidOperationException("AI input was not admitted.");
            try
            {
                long layout = await terminal.ObserveAiAsync((_, observed) => observed.LayoutEpoch, token);
                var attempt = new AiInputAttempt(lease, layout, token);
                using var pause = packets!.PauseWrite(ordinal: 1, finishPacket: true);
                var sending = terminal.SendAiInputAsync(new(TerminalInputKind.Text, text), null, attempt, token);
                await pause.Issued.Task.WaitAsync(token);
                lease.Revoke();
                pause.Dispose();
                try { await sending.WaitAsync(token); throw new InvalidOperationException("An interrupted SSH input succeeded."); }
                catch (OperationCanceledException) when (!token.IsCancellationRequested &&
                    attempt.Submission == TransportSubmission.Partial && attempt.DefinitePayloadBytes == expectedBytes) { }
                if (packets.WritesSinceArm != expectedPackets || terminal.AiConnectionEnded)
                    throw new InvalidOperationException("SSH input sent its tail or closed a healthy connection on takeover.");
            }
            finally { await terminal.ReleaseAiInputAsync(lease); }
        }

        async Task<SessionTransport> ConnectAsync()
        {
            var wire = await OpenWireAsync(profile);
            return new SessionTransport(wire, profile, (80, 24), (_, bytes, _) =>
                { echoed.Write(bytes); return Task.CompletedTask; },
                (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        }

        Task<ISessionWire> OpenWireAsync(ConnectionProfile settings) =>
            SshSessionWire.OpenAsync(settings, interaction, _ => Task.FromResult((80, 24)),
                (_, _, _) => Task.CompletedTask, token, token, stream => packets = new(stream));
    }

    private static async Task QueuedWritesKeepOneFrameAsync(SftpClient client, PacketWriteFixture packets,
        CancellationToken token)
    {
        byte[] path = "/home/bounded-write"u8.ToArray();
        byte[] handle = await client.OpenAsync(path, true, token);
        byte[] data = new byte[SftpClient.BlockSize];
        Task[] writes = new Task[8];
        using var hold = packets.PauseWrite(1, finishPacket: true);
        writes[0] = client.WriteAsync(handle, 0, data, token);
        await hold.Issued.Task.WaitAsync(token);
        // All input buffers already exist. Seven further submissions must not
        // allocate a 32 KiB body or frame apiece behind the held writer.
        long start = GC.GetAllocatedBytesForCurrentThread();
        for (int i = 1; i < writes.Length; i++)
            writes[i] = client.WriteAsync(handle, i * data.Length, data, token);
        long queued = GC.GetAllocatedBytesForCurrentThread() - start;
        var controls = new[] { client.StatAsync(path, token), client.StatAsync(path, token) };
        hold.Dispose();
        await Task.WhenAll(writes).WaitAsync(token);
        await Task.WhenAll(controls).WaitAsync(token);
        await client.CloseAsync(handle, token);
        if ((await client.StatAsync(path, token))?.Size != 8 * data.Length || queued >= 128 * 1024)
            throw new IOException($"SFTP queued WRITE allocations or peer length exceeded the bound ({queued} bytes).");
    }

    private static async Task DelayedConsumersKeepBoundedBlocksAsync(SftpClient client, CancellationToken token)
    {
        byte[] path = "/home/consumer-block"u8.ToArray();
        byte[] writer = await client.OpenAsync(path, true, token);
        await client.WriteAsync(writer, 0, new byte[32768], token);
        await client.CloseAsync(writer, token);
        byte[] reader = await client.OpenAsync(path, false, token);
        byte[] copy = await client.OpenAsync("/home/consumer-copy"u8.ToArray(), true, token);
        var full = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var turns = Enumerable.Range(0, 3).Select(_ =>
            new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously)).ToArray();
        int held = 0;
        var pending = Enumerable.Range(0, 3).Select(i =>
            client.ReadAndConsumeAsync(reader, 0, 32768, async block =>
            {
                if (Interlocked.Add(ref held, block.Length) == 3 * 32768) full.TrySetResult();
                await turns[i].Task.WaitAsync(token);
                await client.WriteAsync(copy, i * 32768, block, token);
            }, token)).ToArray();
        try
        {
            await full.Task.WaitAsync(token);
            try
            {
                await client.ReadAndConsumeAsync(reader, 0, 32768, _ => Task.CompletedTask, token);
                throw new IOException("An extra consumer exceeded the channel buffer allowance.");
            }
            catch (SftpException error) when (error.Failure == SftpFailure.Capacity) { }
        }
        finally
        {
            // The peer accepts only sequential appends to this file.
            for (int i = 0; i < pending.Length; i++)
            {
                turns[i].TrySetResult();
                await pending[i].WaitAsync(token);
            }
        }
        if ((await client.GetAttributesAsync(copy, token)).Size != 3 * 32768 ||
            !await client.ReadAndConsumeAsync(reader, 0, 32768, _ => Task.CompletedTask, token))
            throw new IOException("A dependent write or a later consumer lost admission.");
        await client.CloseAsync(copy, token);
        await client.CloseAsync(reader, token);
    }

    private static async Task BoundSftpWaitersAsync(SftpClient client, PacketWriteFixture packets, CancellationToken token)
    {
        byte[] path = "/home/waiter-file"u8.ToArray();
        byte[] writer = await client.OpenAsync(path, true, token);
        await client.WriteAsync(writer, 0, new byte[] { 42 }, token);
        await client.CloseAsync(writer, token);
        byte[] handle = await client.OpenAsync(path, false, token);
        using var hold = packets.PauseWrite(1, finishPacket: true);
        var reads = Enumerable.Range(0, 8).Select(_ => client.ReadAsync(handle, 0, 1, token)).ToArray();
        await hold.Issued.Task.WaitAsync(token);
        var controls = new[] { client.StatAsync(path, token), client.StatAsync(path, token) };
        try
        {
            for (int round = 0; round < 2; round++)
            {
                using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
                var queued = Enumerable.Range(0, 512).Select(_ => client.ReadAsync(handle, 0, 1, stop.Token)).ToArray();
                var browse = Enumerable.Range(0, 8).Select(_ => client.StatAsync(path, stop.Token)).ToArray();
                stop.Cancel();
                await CheckAsync(queued, 8);
                await CheckAsync(browse, 2);
            }
        }
        finally
        {
            hold.Dispose();
            await Task.WhenAll(reads).WaitAsync(token);
            await Task.WhenAll(controls).WaitAsync(token);
        }
        if (reads.Any(read => read.Result is not [42]) || controls.Any(stat => stat.Result?.Size != 1))
            throw new IOException("Waiter rejection affected an active SFTP operation.");
        await client.CloseAsync(handle, token);

        static async Task CheckAsync(Task[] tasks, int limit)
        {
            int cancelled = 0, refused = 0;
            foreach (var task in tasks)
            {
                try { await task; }
                catch (OperationCanceledException) { cancelled++; }
                catch (SftpException error) when (error.Failure == SftpFailure.Capacity) { refused++; }
            }
            if (cancelled != limit || refused != tasks.Length - limit)
                throw new IOException($"SFTP waiters: {cancelled} cancelled, {refused} refused, limit {limit}.");
        }
    }

    private static async Task MacroCannotLeaveAnOpenUnitAsync(int port)
    {
        foreach (bool slow in new[] { false, true })
        {
            using var folder = new TemporaryDirectory();
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
            var token = deadline.Token;
            var profile = ConnectionProfile.CreateSsh("Macro", "127.0.0.1",
                slow ? "tabtty-macro-slow" : "tabtty-macro-fast", port, methods: ["password"]);
            var json = System.Text.Json.Nodes.JsonNode.Parse(profile.ToEditorJson())!;
            json["connection"]!["waitSeconds"] = 1;
            string path = Path.Combine(folder.Path, "macro.ttty");
            await profile.Edit(json.ToJsonString()).SaveNewAsync(path, token);
            var interaction = new SshInteraction((_, _) => Task.FromResult(true),
                (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
            using var program = MacroProgram.ParsePostConnection(path, "WriteLine(\"日\");");
            using var run = new MacroRun(program, [], null!);
            await using var session = await TerminalSession.ConnectReviewedAsync(path, await ConnectionProfile.LoadAsync(path, token),
                run, token, interaction);
            run.Start(session);
            await run.Completion.WaitAsync(token);
            if (slow)
            {
                if (run.Status.Result != "UncertainDelivery" || session.AcceptsInput)
                    throw new IOException($"Unsafe macro prefix: {run.Status.Result}, ready={session.AcceptsInput}.");
                continue;
            }
            await session.DeliverInputAsync(new(TerminalInputKind.Text, "X"), token);
            await session.WaitForTerminalPeerCloseAsync(token);
        }
    }

    private static async Task IncompleteSshInputStopsTheNextKeyAsync(int port)
    {
        foreach (var input in new[] { new TerminalInput(TerminalInputKind.Key, Key: TerminalKey.Up),
            new TerminalInput(TerminalInputKind.Text, "日") })
        {
            using var folder = new TemporaryDirectory();
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
            var token = deadline.Token;
            var profile = ConnectionProfile.CreateSsh("Window expiry", "127.0.0.1", "tabtty-key-timeout", port, methods: ["password"]);
            var json = System.Text.Json.Nodes.JsonNode.Parse(profile.ToEditorJson())!;
            json["connection"]!["waitSeconds"] = 1;
            string path = Path.Combine(folder.Path, "test.ttty");
            await profile.Edit(json.ToJsonString()).SaveNewAsync(path, token);
            var interaction = new SshInteraction((_, _) => Task.FromResult(true),
                (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
            await using var session = await TerminalSession.ConnectAsync(path, token, interaction);
            var lease = session.TryGrantAiInput() ?? throw new IOException("Missing input lease.");
            var layout = await session.ObserveAiAsync((_, view) => view.LayoutEpoch, token);
            var attempt = new AiInputAttempt(lease, layout, token);
            try { await session.SendAiInputAsync(input, null, attempt, token); }
            catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
            lease.Revoke();
            await session.ReleaseAiInputAsync(lease);
            if (attempt.DefinitePayloadBytes != 2 || session.AcceptsInput)
                throw new IOException($"SSH accepted input after a partial {input.Kind} at {attempt.DefinitePayloadBytes} bytes.");
        }
    }

    private static async Task CancelSplitDirectoryCreationAsync(int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(16));
        var token = deadline.Token;
        var profile = ConnectionProfile.CreateSsh("Split MKDIR", "127.0.0.1", "tabtty-split-mkdir", port);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        PacketWriteFixture? packets = null;
        var wire = (SshSessionWire)await SshSessionWire.OpenAsync(profile, interaction, _ => Task.FromResult((80, 24)),
            (_, _, _) => Task.CompletedTask, token, token, stream => packets = new(stream));
        try
        {
            foreach (var (fragment, denied, completed) in new[] { (1, false, '0'), (2, false, '1'), (2, true, '2') })
            {
                using var sftp = await wire.OpenTransferAsync("utf-8", token);
                using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
                using var pause = packets!.PauseWrite(fragment, finishPacket: true);
                var path = denied ? "/home/deny!"u8.ToArray() : "/home/split"u8.ToArray();
                var mkdir = sftp.CreateDirectoryAsync(path, stop.Token);
                await pause.Issued.Task.WaitAsync(token);
                stop.Cancel();
                pause.Dispose();
                try
                {
                    await mkdir.WaitAsync(token);
                    if (fragment == 1 || denied) throw new IOException("A partial or denied directory request succeeded.");
                }
                catch (OperationCanceledException) when (fragment == 1 && !token.IsCancellationRequested) { }
                catch (SftpException error) when (denied && error.Failure == SftpFailure.Permission) { }
                // The same shell observes how many complete operations the peer saw.
                await wire.WriteAsync("?"u8.ToArray(), token);
                var observed = new byte[1];
                if (await wire.DeliverPayloadAsync(observed, (_, _, _) => Task.CompletedTask, token) != 1 ||
                    observed[0] != completed)
                    throw new IOException("An interrupted directory request was issued or replayed.");
            }

            // Let the server answer the complete request before the writer reports
            // an error. The terminal marker follows STATUS on the same connection.
            using var last = await wire.OpenTransferAsync("utf-8", token);
            using var failure = packets!.PauseWrite(2, failAfterPacket: true);
            var accepted = last.CreateDirectoryAsync("/home/after"u8.ToArray(), token);
            await failure.Issued.Task.WaitAsync(token);
            var marker = new byte[1];
            if (await wire.DeliverPayloadAsync(marker, (_, _, _) => Task.CompletedTask, token) != 1 || marker[0] != '3')
                throw new IOException("The peer did not confirm the final SFTP request exactly once.");
            failure.Dispose();
            await accepted.WaitAsync(token);
            if (last.IsOpen) throw new IOException("A failing writer left the transfer channel reusable.");
        }
        finally { await wire.CloseAsync(); }
    }

    private static async Task StopAtEmptyWindowDuringRekeyAsync(int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(12));
        var token = deadline.Token;
        var profile = ConnectionProfile.CreateSsh("Small window", "127.0.0.1", "tabtty-window-stop", port);
        var rekey = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var resume = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        int prompts = 0;
        var interaction = new SshInteraction((_, _) =>
        {
            if (++prompts == 1) return Task.FromResult(true);
            rekey.TrySetResult();
            return resume.Task;
        }, (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        var wire = await SshSessionWire.OpenAsync(profile, interaction, _ => Task.FromResult((80, 24)),
            (_, _, _) => Task.CompletedTask, token, token);
        using var observed = new MemoryStream();
        var transport = new SessionTransport(wire, profile, (80, 24),
            (_, bytes, _) => { observed.Write(bytes); return Task.CompletedTask; },
            (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        try
        {
            using var stop = CancellationTokenSource.CreateLinkedTokenSource(token);
            var first = transport.SubmitPreparedAsync("ABCD"u8.ToArray(), stop.Token).AsTask();
            await rekey.Task.WaitAsync(token);
            stop.Cancel();
            var partial = await first.WaitAsync(token);
            if (partial.Status != TransportSubmission.Partial ||
                partial.Ssh != new SshSendState(4, 2, null, null, true))
                throw new InvalidOperationException("Cancellation lost the prefix at the empty SSH window.");
            resume.SetResult(true);
            var last = await transport.SubmitPreparedAsync("XYZ"u8.ToArray(), token);
            if (last.Ssh != new SshSendState(3, 2, null, null, true))
                throw new InvalidOperationException("Peer CLOSE did not stop the send at the new grant.");
            while (observed.Length < 4 && await transport.ReceiveAsync(token) == ReceiveOutcome.Delivered) { }
            if (!observed.ToArray().AsSpan().SequenceEqual("ABXY"u8) || prompts != 2)
                throw new IOException("The peer received duplicate or uncredited SSH data across rekey.");
        }
        finally
        {
            resume.TrySetResult(false);
            await transport.DisconnectAsync();
        }
    }

    private sealed class PacketWriteFixture(Stream stream) : Stream
    {
        private PausedWrite? pause;
        private int writes;
        internal int WritesSinceArm => Volatile.Read(ref writes);

        internal PausedWrite PauseWrite(int ordinal, bool finishPacket = false, bool failAfterPacket = false)
        {
            Volatile.Write(ref writes, 0);
            var next = new PausedWrite(ordinal, finishPacket, failAfterPacket);
            Volatile.Write(ref pause, next);
            return next;
        }

        public override async ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token = default)
        {
            if (Volatile.Read(ref pause) is not { } held || Interlocked.Increment(ref writes) != held.Ordinal)
            {
                await stream.WriteAsync(buffer, token);
                return;
            }
            // The cipher state has advanced. Hold after the length or after the full write.
            await stream.WriteAsync(held.FailAfterPacket ? buffer : buffer[..4], token);
            held.Issued.TrySetResult();
            await held.Release.Task.WaitAsync(token);
            if (held.FinishPacket)
            {
                await stream.WriteAsync(buffer[4..], token);
                return;
            }
            throw new IOException("Controlled failure after the encrypted write was issued.");
        }

        public override ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token = default) =>
            stream.ReadAsync(buffer, token);
        public override bool CanRead => true;
        public override bool CanSeek => false;
        public override bool CanWrite => true;
        public override long Length => throw new NotSupportedException();
        public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }
        public override void Flush() => stream.Flush();
        public override int Read(byte[] buffer, int offset, int count) => stream.Read(buffer, offset, count);
        public override void Write(byte[] buffer, int offset, int count) => stream.Write(buffer, offset, count);
        public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();
        public override void SetLength(long value) => throw new NotSupportedException();

        internal sealed class PausedWrite(int ordinal, bool finishPacket, bool failAfterPacket) : IDisposable
        {
            internal bool FinishPacket { get; } = finishPacket;
            internal bool FailAfterPacket { get; } = failAfterPacket;
            internal int Ordinal { get; } = ordinal;
            internal TaskCompletionSource Issued { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
            internal TaskCompletionSource Release { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
            public void Dispose() => Release.TrySetResult();
        }
    }
}
