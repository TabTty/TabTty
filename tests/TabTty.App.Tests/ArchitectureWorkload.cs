using System.Diagnostics;
using System.IO;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Windows.Controls;
using System.Windows.Threading;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private sealed record TabSwitchTiming(int Sample, double DelayBeforeSubmissionMs, double DispatchWaitMs,
        long SelectionElapsedTicks, long LayoutElapsedTicks, double SelectionMs, double LayoutMs,
        double TotalMs, double GcPauseMs,
        DateTimeOffset SubmittedUtc, DateTimeOffset CallbackUtc, bool ForegroundAvailable);

    private sealed record InteractionTiming(int Sample, string Operation, DateTimeOffset SubmittedUtc,
        DateTimeOffset CallbackUtc, long SubmittedElapsedTicks, long CallbackElapsedTicks,
        long CompletedElapsedTicks, double TotalMs);

    private static async Task ArchitectureWorkload(App app, string directory, int port, int duration, string report)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(duration + 240));
        using var end = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
        var token = end.Token;
        var windows = new[] { new MainWindow(app), new MainWindow(app) };
        var tabs = new List<TerminalTab>();
        var disconnects = new List<string>();
        var requestedDisconnects = new HashSet<TerminalTab>();
        bool draining = false;
        var peers = new List<AiCollaboration.Counterpart>();
        var reads = new int[4];
        var observationErrors = new Dictionary<string, int>();
        int transfers = 0, pastes = 0, stops = 0;
        var latencies = new List<double>();
        var samplesByKind = new[] { new List<double>(), new List<double>(), new List<double>() };
        var tabSwitchTiming = new List<TabSwitchTiming>();
        var interactionTiming = new List<InteractionTiming>();
        string phase = "setup";
        string? sessionBackend = null;
        var stopLatencies = new List<double>();
        var pressureStops = new List<double>();
        var disconnectLatencies = new List<double>();
        long[] pressureSent = [], pressureReceived = [];
        long transferStorageBefore = SshSessionWire.TransferBytesReserved;
        long heldTransferBytes = 0;
        bool pressureVerified = false;
        var countsPath = Environment.GetEnvironmentVariable("TABTTY_ARCH_COUNTS")
            ?? throw new InvalidOperationException("Missing producer count path.");
        long[] expectedBytes = [];
        DateTimeOffset? measurementStartUtc = null;
        bool remoteDesktop = System.Windows.SystemParameters.IsRemoteSession;
        TimeSpan gcAtStart = default, gcDuringMeasurement = default;
        long peakPrivate = 0, peakWorkingSet = 0;
        TimeSpan cpuStart = default, cpuElapsed = default;
        using var process = Process.GetCurrentProcess();
        var transferTask = Task.CompletedTask;
        var broadcastTask = Task.CompletedTask;
        var observeTask = Task.CompletedTask;
        var interaction = new SshInteraction((key, _) => Task.FromResult(key.Destination.Port == port),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        string[] patterns = ["INFO", "WARN", "ERROR", "code=[0-9]+", "count=[0-9]+", "[0-9]{4}",
            "status", "progress", "接続状態", "X{16}"];
        uint[] colors = [0x80CBC4, 0xFFD54F, 0xEF5350, 0xFFAB91, 0xFFCC80, 0xC5CAE9,
            0x81D4FA, 0xAED581, 0xF48FB1, 0xB0BEC5];
        var highlights = new HighlightSet(Guid.NewGuid(), "Fixture highlights", true, patterns.Select((pattern, index) =>
            new TerminalHighlightRule(Guid.NewGuid(), pattern, pattern, true, false, new(colors[index], null, null, null))).ToArray());
        var watch = new Stopwatch();
        long payloadBytes = 0;
        double actualSeconds = 0;
        bool measured = false;
        TerminalSession[] sessions = [];
        long[] before = [];
        long[] Received() => sessions.Select(session => session.ReceivedPayloadBytes).ToArray();
        long[] measuredBytes = [];
        int transferIndex = Environment.GetEnvironmentVariable("TABTTY_ARCH_DISTRIBUTION") == "one-busy" ? 10 : 18;
        string? failureMessage = null;
        var rawLogs = new List<(string File, long Bytes, long Expected, bool CycleMatches)>();
        int textLogs = 0, terminalLogs = 0;
        long textBytes = 0, terminalBytes = 0, transferBytes = 0;
        bool menuCheckAvailable = true;
        try
        {
            try { RequireDesktopInput(); }
            catch (DesktopInputUnavailableException exception)
            {
                menuCheckAvailable = false;
                Console.WriteLine($"NOT RUN workload menu interaction: {exception.Message}");
            }
            foreach (var window in windows) { window.Width = 1250; window.Height = 830; window.Show(); }
            for (int i = 0; i < 20; i++)
            {
                string path = Path.Combine(directory, $"load-{i:D2}.ttty");
                await ConnectionProfile.CreateSsh($"Load {i:D2}", "127.0.0.1", "tabtty-load-" + i, port,
                    recordRaw: true, recordText: true, recordTerminal: true).SaveNewAsync(path, token);
                if (i == transferIndex)
                {
                    // Keep the deliberately unanswered WRITE alive across both sets of 20 samples.
                    var profile = JsonNode.Parse(await File.ReadAllTextAsync(path, token))!;
                    profile["connection"]!["waitSeconds"] = 180;
                    await File.WriteAllTextAsync(path, profile.ToJsonString(), token);
                }
                var tab = new TerminalTab(path, interaction, (120, 40), highlights);
                tabs.Add(tab);
                windows[i / 10].AddTerminalTab(tab);
                var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                tab.Connected += _ => ready.TrySetResult();
                tab.Disconnected += () =>
                {
                    if (!token.IsCancellationRequested && !requestedDisconnects.Contains(tab))
                        disconnects.Add($"{tab.TabCaption}: {tab.ConnectionStatus}");
                };
                tab.Start();
                await ready.Task.WaitAsync(token);
                string backend = tab.InputSession!.SessionBackend;
                sessionBackend ??= backend;
                if (sessionBackend != backend) throw new InvalidOperationException("Mixed workload session backends.");
            }

            var controller = tabs[19].InputSession!;
            var transferSession = tabs[transferIndex].InputSession!;
            using var sftp = await transferSession.OpenFileTransferAsync(token);
            var owner = new FileOperationOwnership();
            var files = new TransferFiles(sftp, transferSession.FileTransferWait, owner);
            var operations = new FileOperations(files, owner, token);
            var upload = await files.ResolveAsync(false, directory, null, token);
            var remote = await files.ResolveAsync(true, ".", null, token);
            string downloadsPath = Path.Combine(directory, "downloads");
            Directory.CreateDirectory(downloadsPath);
            var downloads = await files.ResolveAsync(false, downloadsPath, null, token);
            string payload = Path.Combine(directory, "payload.bin");
            byte[] fixture = Enumerable.Range(0, 262145).Select(i => unchecked((byte)i)).ToArray();
            string expectedDigest = Convert.ToHexString(SHA256.HashData(fixture));
            await File.WriteAllBytesAsync(payload, fixture, token);
            var uploadItem = (await files.ListAsync(upload, token)).Single(item => item.Label == "payload.bin");

            // Start the fixture producers only once the windows and all streams are ready.
            await SubmitAsync(controller, "START", token);
            await Task.Delay(TimeSpan.FromSeconds(35), token);
            peers.Add(app.Ai.Attach("synthetic history peer A", "history host", 1)!);
            peers.Add(app.Ai.Attach("synthetic history peer B", "history host", 1)!);
            for (int i = 0; i < peers.Count; i++)
                if (app.Ai.Share(tabs[10 + i], peers[i]) is { } failure)
                    throw new InvalidOperationException(failure);
            app.Broadcast.Start(windows[0]);
            app.Broadcast.SetAll(windows[0], false);
            foreach (var target in tabs.Skip(1).Take(2)) app.Broadcast.Select(windows[0], target, true);
            var historyCommands = tabs.Skip(10).Take(peers.Count).Select(tab =>
            {
                string session = tab.AiSharing!.Id;
                return new[]
                {
                    JsonSerializer.SerializeToElement(new { session, max_rows = 12 }),
                    JsonSerializer.SerializeToElement(new { session, query = "code=0123", limit = 4 }),
                };
            }).ToArray();
            // Finish configuring the fixture window before injecting its first input.
            await Dispatcher.Yield(DispatcherPriority.ContextIdle);
            sessions = tabs.Select(tab => tab.InputSession ?? throw new IOException("Disconnected before the baseline.")).ToArray();
            before = Received();

            gcAtStart = GC.GetTotalPauseDuration();
            cpuStart = process.TotalProcessorTime;
            phase = "baseline";
            measurementStartUtc = DateTimeOffset.UtcNow;
            watch.Start();
            Task sampleInteractions = Task.Run(MeasureInteractionsAsync, token);
            transferTask = app.Dispatcher.InvokeAsync(TransferLoop, DispatcherPriority.Background, token).Task.Unwrap();
            broadcastTask = app.Dispatcher.InvokeAsync(BroadcastLoop, DispatcherPriority.Background, token).Task.Unwrap();
            observeTask = Task.WhenAll(
                app.Dispatcher.InvokeAsync(() => ObserveLoop(0), DispatcherPriority.Background, token).Task.Unwrap(),
                app.Dispatcher.InvokeAsync(() => ObserveLoop(1), DispatcherPriority.Background, token).Task.Unwrap());
            await sampleInteractions;
            if (disconnects.Count != 0) throw new InvalidOperationException(disconnects[0]);
            if (transferTask.IsFaulted || broadcastTask.IsFaulted || observeTask.IsFaulted)
                await (transferTask.IsFaulted ? transferTask : broadcastTask.IsFaulted ? broadcastTask : observeTask);
            while (watch.Elapsed.TotalSeconds < duration)
                await Task.Delay(TimeSpan.FromMilliseconds(Math.Max(1, duration * 1000 - watch.Elapsed.TotalMilliseconds)), token);
            measuredBytes = Received().Zip(before, (end, start) => end - start).ToArray();
            payloadBytes = measuredBytes.Sum();
            watch.Stop();
            actualSeconds = watch.Elapsed.TotalSeconds;
            gcDuringMeasurement = GC.GetTotalPauseDuration() - gcAtStart;
            process.Refresh();
            cpuElapsed = process.TotalProcessorTime - cpuStart;
            // Let the last transfer finish without cancelling the shared SFTP channel.
            phase = "drain";
            draining = true;
            await Task.WhenAll(transferTask, broadcastTask, observeTask);
            if (transfers == 0 || pastes == 0 || stops == 0 || reads[0] == 0 || reads[1] == 0)
                throw new InvalidOperationException("The three operation paths were not all exercised.");

            // Freeze the producer totals before comparing the full streams, including the final fragment.
            using var drain = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
            void BeginStep(string name)
            {
                phase = name;
                drain.CancelAfter(TimeSpan.FromSeconds(30));
            }
            BeginStep("drain-receipts");
            await SubmitAsync(controller, "DRAIN", drain.Token);
            expectedBytes = await ReadReceiptAsync<long[]>(countsPath, drain.Token);
            if (expectedBytes.Length != tabs.Count) throw new InvalidDataException("Missing producer counts.");
            while (Received().Sum() < expectedBytes.Sum()) await Task.Delay(100, drain.Token);
            if (!Received().SequenceEqual(expectedBytes)) throw new InvalidDataException("Incomplete baseline payload.");

            // Keep recording on all tabs. The fixture continues the cycle at each drained offset.
            BeginStep("overload-write");
            var handle = await sftp.OpenAsync("/home/pressure.bin"u8.ToArray(), true, drain.Token);
            await SubmitAsync(controller, "PRESSURE", drain.Token);
            var heldWrite = sftp.WriteAsync(handle, 0, fixture.AsMemory(0, SftpClient.BlockSize), token);
            heldTransferBytes = await ReadReceiptAsync<long>(countsPath + ".write", drain.Token);
            if (heldTransferBytes != SftpClient.BlockSize) throw new InvalidDataException("Missing pressure WRITE.");
            BeginStep("overload-receive");
            pressureSent = await ReadReceiptAsync<long[]>(countsPath + ".pressure", drain.Token);
            if (pressureSent.Length != tabs.Count || pressureSent.Any(count => count < 65536))
                throw new InvalidDataException("The overload producers did not all start.");
            do
            {
                await Task.Delay(50, drain.Token);
                pressureReceived = Received().Zip(expectedBytes, (bytes, baseline) => bytes - baseline).ToArray();
            } while (pressureReceived.Any(bytes => bytes < 65536));

            void RequireOverlap(TerminalTab tab)
            {
                if (heldWrite.IsCompleted || !sftp.IsOpen || tab.InputSession is null ||
                    tab.RecordingCloseStatus?.Disposition != RecordingDisposition.Active)
                    throw new InvalidOperationException("The session, recording or held SFTP write ended before the sample.");
            }
            for (int i = 1; i <= 20; i++)
            {
                BeginStep($"overload-stop-{i}");
                var paste = app.Broadcast.PasteAsync(windows[0], tabs[0], TerminalPaste.Create("*test"),
                    (_, _) => throw new InvalidOperationException("Unexpected preview."), new(10000, 0, false));
                string receipt = countsPath + ".paste-" + i;
                pressureStops.Add(await Task.Run(async () =>
                {
                    if (!await ReadReceiptAsync<bool>(receipt, drain.Token).ConfigureAwait(false))
                        throw new InvalidDataException("Missing paste acknowledgement.");
                    return await MeasureAcceptanceAsync(app.Dispatcher, () =>
                    {
                        RequireOverlap(tabs[1]);
                        if (paste.IsCompleted || !app.Broadcast.CanStopPaste(windows[0]))
                            throw new InvalidOperationException("No active broadcast paste to stop.");
                        app.Broadcast.StopPaste(windows[0]);
                    }, drain.Token);
                }, drain.Token));
                if (await paste.WaitAsync(drain.Token) != BroadcastInput.PasteOutcome.Stopped)
                    throw new InvalidOperationException("Overload paste did not stop.");
            }
            app.Broadcast.Stop(windows[0]);

            // Disconnect the shared connection last, so every sample overlaps the SFTP request.
            foreach (var tab in tabs.OrderBy(tab => tab == tabs[transferIndex]))
            {
                BeginStep($"overload-disconnect-{disconnectLatencies.Count + 1}");
                var firstByte = new FirstPasteProgress();
                using var stopPaste = CancellationTokenSource.CreateLinkedTokenSource(drain.Token);
                var paste = tab.InputSession!.SendPasteAsync(TerminalPaste.Create("paced"), 10000, 0,
                    stopPaste.Token, drain.Token, firstByte);
                try
                {
                    disconnectLatencies.Add(await Task.Run(async () =>
                    {
                        await firstByte.Started.Task.WaitAsync(drain.Token).ConfigureAwait(false);
                        return await MeasureAcceptanceAsync(app.Dispatcher, () =>
                        {
                            RequireOverlap(tab);
                            if (paste.IsCompleted) throw new InvalidOperationException("No paste in flight.");
                            requestedDisconnects.Add(tab);
                            tab.Disconnect();
                        }, drain.Token);
                    }, drain.Token));
                }
                finally { stopPaste.Cancel(); }
                try { await paste.WaitAsync(drain.Token); }
                catch (IOException) when (requestedDisconnects.Contains(tab)) { }
                catch (OperationCanceledException) when (!drain.IsCancellationRequested) { }
            }
            BeginStep("overload-release");
            try
            {
                await heldWrite.WaitAsync(drain.Token);
                throw new InvalidOperationException("The fixture acknowledged the held WRITE.");
            }
            catch (SftpException ex) when (ex.Failure is SftpFailure.Disconnected or SftpFailure.UnknownOutcome) { }
            if (disconnects.Count != 0) throw new InvalidOperationException(disconnects[0]);
            pressureVerified = true;
            measured = true;

            static async Task SubmitAsync(TerminalSession session, string command, CancellationToken cancellation)
            {
                TransportSendResult? result = null;
                await session.DeliverInputAsync(new(TerminalInputKind.Text, command + "|"),
                    cancellation, value => result = value);
                if (result is not { Status: TransportSubmission.Submitted })
                    throw new InvalidOperationException("The workload input was not accepted.");
            }

            async Task MeasureInteractionsAsync()
            {
                for (int sample = 0; sample < duration / 3; sample++)
                {
                    // Use the same elapsed clock for the schedule, dispatch and
                    // local acceptance. UTC observations are independent evidence.
                    var due = TimeSpan.FromSeconds(3 * sample);
                    TimeSpan remaining;
                    while ((remaining = due - watch.Elapsed) > TimeSpan.Zero)
                        await Task.Delay(TimeSpan.FromMilliseconds(Math.Max(1, remaining.TotalMilliseconds)), token).ConfigureAwait(false);
                    DateTimeOffset callbackUtc = default;
                    bool foregroundAvailable = false;
                    Task? submission = null;
                    TimeSpan? acceptedAt = null;
                    TimeSpan callbackAt = default, selectionAt = default, layoutAt = default;
                    TerminalSurface? surface = null;
                    TerminalSnapshot? previousViewport = null;
                    TaskCompletionSource<TimeSpan>? paint = sample % 3 == 0
                        ? new(TaskCreationOptions.RunContinuationsAsynchronously) : null;
                    var window = windows[sample % 2];
                    if (sample % 3 == 1 && !menuCheckAvailable) continue;
                    Action dispatch = () =>
                    {
                        callbackAt = watch.Elapsed;
                        callbackUtc = DateTimeOffset.UtcNow;
                        if (sample % 3 == 0)
                        {
                            foregroundAvailable = VisualCheckForegroundWindow() != 0;
                            var strip = (TabControl)window.FindName("tabs");
                            int next = (strip.SelectedIndex + 1) % strip.Items.Count;
                            var tab = (TerminalTab)((TabItem)strip.Items[next]).Content;
                            surface = FindControls<TerminalSurface>(tab).Single();
                            if (tab.HasPendingFrame) previousViewport = surface.Snapshot;
                            surface.ViewportRendered += OnViewportPaint;
                            strip.SelectedIndex = next;
                            selectionAt = watch.Elapsed;
                            window.UpdateLayout();
                            layoutAt = watch.Elapsed;
                        }
                        else if (sample % 3 == 1)
                        {
                            var button = (Button)window.FindName("menuButton");
                            button.RaiseEvent(new System.Windows.RoutedEventArgs(Button.ClickEvent, button));
                            window.UpdateLayout();
                        }
                        else
                        {
                            if (!sftp.IsOpen) throw new InvalidOperationException("The shared SFTP channel closed.");
                            submission = SubmitAsync(transferSession, "sample", token);
                            acceptedAt = watch.Elapsed;
                        }
                    };
                    // Charge all preparation to the delay before submission.
                    var dispatcher = app.Dispatcher;
                    TimeSpan gcBefore = GC.GetTotalPauseDuration();
                    var submittedUtc = DateTimeOffset.UtcNow;
                    var submittedAt = watch.Elapsed;
                    await dispatcher.InvokeAsync(dispatch, DispatcherPriority.Input, token).Task.ConfigureAwait(false);
                    if (paint is not null)
                        acceptedAt = await paint.Task.WaitAsync(token).ConfigureAwait(false);
                    if (sample % 3 == 1)
                    {
                        await app.Dispatcher.InvokeAsync(() =>
                        {
                            var menu = (Menu)window.FindName("mainMenu");
                            if (!menu.IsVisible || !ReferenceEquals(System.Windows.PresentationSource.FromVisual(menu),
                                System.Windows.PresentationSource.FromVisual(window)))
                                throw new InvalidOperationException("The application menu did not open in its window.");
                        }, DispatcherPriority.Loaded, token).Task.ConfigureAwait(false);
                        await app.Dispatcher.InvokeAsync(() =>
                        {
                            // Deactivation between callbacks can close this toggle menu.
                            var menu = (Menu)window.FindName("mainMenu");
                            if (!menu.IsVisible)
                                throw new InvalidOperationException("The application menu closed before the close request.");
                            var button = (Button)window.FindName("menuButton");
                            button.RaiseEvent(new System.Windows.RoutedEventArgs(Button.ClickEvent, button));
                            acceptedAt = watch.Elapsed;
                            if (menu.Visibility != System.Windows.Visibility.Collapsed)
                                throw new InvalidOperationException("The application menu did not close.");
                        }, DispatcherPriority.Input, token).Task.ConfigureAwait(false);
                    }
                    // Use the UI event time, never the continuation's resumption time.
                    var completedAt = acceptedAt ?? throw new InvalidOperationException("Missing local interaction result.");
                    double latency = (completedAt - due).TotalMilliseconds;
                    interactionTiming.Add(new(sample, (sample % 3) switch { 0 => "switch", 1 => "menu", _ => "input" },
                        submittedUtc, callbackUtc, submittedAt.Ticks, callbackAt.Ticks, completedAt.Ticks, latency));
                    // Validate the outcome outside the local input latency interval.
                    if (submission is not null) await submission.ConfigureAwait(false);
                    if (sample % 3 == 0)
                        tabSwitchTiming.Add(new(sample, (submittedAt - due).TotalMilliseconds,
                            (callbackAt - submittedAt).TotalMilliseconds, selectionAt.Ticks, layoutAt.Ticks,
                            (selectionAt - callbackAt).TotalMilliseconds, (layoutAt - selectionAt).TotalMilliseconds, latency,
                            (GC.GetTotalPauseDuration() - gcBefore).TotalMilliseconds, submittedUtc, callbackUtc, foregroundAvailable));
                    latencies.Add(latency);
                    samplesByKind[sample % 3].Add(latency);
                    process.Refresh();
                    peakPrivate = Math.Max(peakPrivate, process.PrivateMemorySize64);
                    peakWorkingSet = Math.Max(peakWorkingSet, process.WorkingSet64);
                    if ((sample + 1) % 100 == 0)
                        Console.WriteLine($"Measured {sample + 1} scheduled interactions.");

                    void OnViewportPaint()
                    {
                        if (!surface!.IsPresentationActive || !surface.IsCurrentSnapshotRendered ||
                            ReferenceEquals(previousViewport, surface.Snapshot)) return;
                        surface.ViewportRendered -= OnViewportPaint;
                        paint!.SetResult(watch.Elapsed);
                    }
                }
            }

            async Task TransferLoop()
            {
                try
                {
                    while (!draining && !token.IsCancellationRequested)
                    {
                        string up = await RequireAdmission(operations.Copy([uploadItem], remote, Approve));
                        if (token.IsCancellationRequested) return;
                        if (up != "TransferFinished") throw new InvalidOperationException(up);
                        var item = (await files.ListAsync(remote, token)).Single(value => value.Label == "payload.bin");
                        string down = await RequireAdmission(operations.Copy([item], downloads, Approve));
                        if (token.IsCancellationRequested) return;
                        if (down != "TransferFinished" || Convert.ToHexString(SHA256.HashData(
                            await File.ReadAllBytesAsync(Path.Combine(downloadsPath, "payload.bin"), token))) != expectedDigest)
                            throw new InvalidDataException("The concurrent payload differed.");
                        transfers++;
                        transferBytes += 2L * fixture.Length;
                        // Remove through the operation interface before the next upload.
                        string removed = await RequireAdmission(operations.Delete(remote, [item], Approve));
                        if (removed != "TransferFinished" && !token.IsCancellationRequested)
                            throw new InvalidOperationException(removed);
                        await Task.Delay(3000, token);
                    }
                }
                catch (OperationCanceledException) when (token.IsCancellationRequested) { }
            }
            Task<string> RequireAdmission(Task<string>? operation)
            {
                token.ThrowIfCancellationRequested();
                return operation ?? throw new InvalidOperationException(
                    $"SFTP mutation refused (open={sftp.IsOpen}, pending={owner.IsBusy}, refresh={owner.NeedsRefresh}). {tabs[transferIndex].ConnectionStatus}");
            }
            static ValueTask<TransferChoice> Approve(TransferQuestion question)
                => ValueTask.FromResult(TransferChoice.Overwrite);

            async Task BroadcastLoop()
            {
                while (!draining && !token.IsCancellationRequested)
                {
                    try
                    {
                        Task<BroadcastInput.PasteOutcome> paste = app.Broadcast.PasteAsync(windows[0], tabs[0],
                            TerminalPaste.Create("0123456789"), (_, _) => throw new InvalidOperationException("Unexpected preview."),
                            new((pastes + stops) % 3 == 2 ? 10000 : 200, 0, false));
                        if ((pastes + stops) % 3 == 2)
                        {
                            stopLatencies.Add(await Task.Run(async () =>
                            {
                                await Task.Delay(400, token).ConfigureAwait(false);
                                return await MeasureAcceptanceAsync(app.Dispatcher, () => app.Broadcast.StopPaste(windows[0]), token);
                            }, token));
                            if (await paste != BroadcastInput.PasteOutcome.Stopped)
                                throw new InvalidOperationException("Stop did not cancel the paced paste.");
                            stops++;
                        }
                        else if (await paste == BroadcastInput.PasteOutcome.Submitted) pastes++;
                        await Task.Delay(300, token);
                    }
                    catch (OperationCanceledException) when (token.IsCancellationRequested) { return; }
                }
            }
            async Task ObserveLoop(int index)
            {
                var peer = peers[index];
                try
                {
                    for (int iteration = 0; !draining && !token.IsCancellationRequested; iteration++)
                    {
                        var request = historyCommands[index][iteration % 2];
                        var lap = await app.Ai.CallAsync(peer, iteration % 2 == 0 ? "tabtty_read_history" : "tabtty_search_history", request, token);
                        await app.Ai.CommitReplyAsync(peer, lap, (body, admitted) =>
                        {
                            var result = (IReadOnlyDictionary<string, object?>)body;
                            bool success = admitted && Equals(result["status"], "ok");
                            reads[index + (success ? 0 : 2)]++;
                            if (!success && result["error"] is IReadOnlyDictionary<string, object?> error &&
                                error["code"] is string code)
                                observationErrors[code] = observationErrors.GetValueOrDefault(code) + 1;
                        }, token);
                        await Task.Delay(240, token);
                    }
                }
                catch (OperationCanceledException) when (token.IsCancellationRequested) { }
            }
        }
        catch (Exception error)
        {
            failureMessage = error.Message;
            if (watch.IsRunning)
            {
                actualSeconds = watch.Elapsed.TotalSeconds;
                payloadBytes = Received().Sum() - before.Sum();
                process.Refresh();
                cpuElapsed = process.TotalProcessorTime - cpuStart;
            }
            throw;
        }
        finally
        {
            end.Cancel();
            app.Broadcast.Stop(windows[0]);
            foreach (var peer in peers) app.Ai.Detach(peer);
            if (!measured) foreach (var tab in tabs) tab.Disconnect();
            try { await Task.WhenAll(tabs.Select(tab => tab.Completion)).WaitAsync(TimeSpan.FromSeconds(20)); }
            finally { foreach (var window in windows) if (!window.IsClosing) window.Close(); }
            // Sample after the final receive tail, independently of files and
            // the earlier pressure sample. A matching prefix may still be short.
            long[] finalReceived = Received();
            int savedRecordings = tabs.Count(tab => tab.RecordingCloseStatus is
                { Disposition: RecordingDisposition.Saved, Failure: null, ReleasePending: false });
            bool saveFailed = measured && savedRecordings != tabs.Count;
            if (saveFailed)
            {
                measured = false;
                phase = "recording-release";
                failureMessage = $"Only {savedRecordings} of {tabs.Count} sessions finished saving recordings.";
            }
            if (Directory.Exists(Path.Combine(directory, "Logs")) &&
                Environment.GetEnvironmentVariable("TABTTY_ARCH_CYCLE") is { } cyclePath)
            {
                var logs = new DirectoryInfo(Path.Combine(directory, "Logs"));
                var textFiles = logs.GetFiles("*.log");
                var terminalFiles = logs.GetFiles("*.term.tttylog");
                textLogs = textFiles.Length;
                terminalLogs = terminalFiles.Length;
                textBytes = textFiles.Sum(file => file.Length);
                terminalBytes = terminalFiles.Sum(file => file.Length);
                byte[] cycleData = await File.ReadAllBytesAsync(cyclePath);
                for (int index = 0; index < tabs.Count; index++)
                {
                    var file = logs.GetFiles($"load-{index:D2}_*.raw.tttylog").SingleOrDefault();
                    if (file is null) continue;
                    long expected = index < expectedBytes.Length ? expectedBytes[index] : -1;
                    rawLogs.Add((file.Name, file.Length, expected, await MatchesCycleAsync(file, cycleData)));
                }
            }
            {
                latencies.Sort();
                stopLatencies.Sort();
                pressureStops.Sort();
                disconnectLatencies.Sort();
                foreach (var samples in samplesByKind) samples.Sort();
                double p95 = Percentile(latencies), stopP95 = Percentile(stopLatencies);
                string fixture = Environment.GetEnvironmentVariable("TABTTY_ARCH_FIXTURE") ?? "";
                string cycle = Environment.GetEnvironmentVariable("TABTTY_ARCH_CYCLE") ?? "";
                await File.WriteAllTextAsync(report, JsonSerializer.Serialize(new
                {
                    sessions = tabs.Count, windows = 2, duration, completed = measured, sessionBackend, savedRecordings,
                    failurePhase = measured ? null : phase, measurementStartUtc, remoteDesktop,
                    pressureVerified, pressureSent, pressureReceived, heldTransferBytes,
                    pressureStopSamples = pressureStops.Count, pressureStopP95Ms = Percentile(pressureStops),
                    pressureStopMaxMs = pressureStops.LastOrDefault(),
                    pressureStopTargetPassed = pressureStops.Count == 20 && Percentile(pressureStops) <= 250,
                    transferStorageBefore, transferStoragePeak = SshSessionWire.PeakTransferBytesReserved,
                    transferStorageAfter = SshSessionWire.TransferBytesReserved,
                    transferStorageReleased = SshSessionWire.TransferBytesReserved == transferStorageBefore &&
                        SshSessionWire.PeakTransferBytesReserved > transferStorageBefore,
                    disconnectSamples = disconnectLatencies.Count,
                    disconnectP95Ms = Percentile(disconnectLatencies), disconnectMaxMs = disconnectLatencies.LastOrDefault(),
                    disconnectTargetPassed = disconnectLatencies.Count == 20 && Percentile(disconnectLatencies) <= 250,
                    distribution = Environment.GetEnvironmentVariable("TABTTY_ARCH_DISTRIBUTION"),
                    actualSeconds, throughputBytesPerSecond = actualSeconds > 0 ? payloadBytes / actualSeconds : 0,
                    interactions = latencies.Count, localP95Ms = p95, localMaxMs = latencies.LastOrDefault(),
                    gcPauseMs = gcDuringMeasurement.TotalMilliseconds,
                    stopP95Ms = stopP95, stopMaxMs = stopLatencies.LastOrDefault(),
                    tabSwitchP95Ms = Percentile(samplesByKind[0]),
                    tabSwitchMaxMs = samplesByKind[0].LastOrDefault(),
                    tabSwitchOver100Ms = samplesByKind[0].Count(sample => sample > 100),
                    tabSwitchTiming, interactionTiming, stopLatencies, pressureStops, disconnectLatencies,
                    menuCheckAvailable,
                    menuP95Ms = menuCheckAvailable ? Percentile(samplesByKind[1]) : (double?)null,
                    transferIndex, inputSamples = samplesByKind[2].Count, measuredBytes,
                    inputP95Ms = Percentile(samplesByKind[2]),
                    localTargetPassed = menuCheckAvailable ? latencies.Count > 0 && p95 <= 100 : (bool?)null,
                    stopTargetPassed = stopLatencies.Count > 0 && stopP95 <= 250,
                    failureMessage, disconnects,
                    transfers, pastes, stops, acceptedReads = reads.Take(2), declinedReads = reads.Skip(2),
                    observationErrors,
                    peakState = ApplicationResources.TerminalState.Peak, peakAi = TerminalHistory.WorkQuota.Peak,
                    peakLogs = ApplicationResources.LogPayload.Peak, peakReceive = ApplicationResources.Receive.Peak,
                    peakPrivate, peakWorkingSet,
                    appCpuSeconds = cpuElapsed.TotalSeconds, transferBytes,
                    finalReceived,
                    rawComplete = pressureVerified && rawLogs.Count == 20 && finalReceived.Length == 20 &&
                        pressureReceived.Length == 20 && rawLogs.Select((file, i) =>
                            file.CycleMatches && file.Bytes == finalReceived[i] &&
                            file.Bytes - file.Expected >= pressureReceived[i] && pressureReceived[i] >= 65536).All(ok => ok),
                    rawLogs = rawLogs.Select(file => new { file.File, file.Bytes, baselineBytes = file.Expected,
                        pressureRecorded = file.Bytes - file.Expected, file.CycleMatches }),
                    textLogs, terminalLogs, textBytes, terminalBytes,
                    os = System.Runtime.InteropServices.RuntimeInformation.OSDescription,
                    processors = Environment.ProcessorCount,
                    packageSha256 = Hash(typeof(App).Assembly.Location),
                    fixtureSha256 = Hash(fixture), cycleSha256 = Hash(cycle)
                }, new JsonSerializerOptions { WriteIndented = true }));
            }
            if (saveFailed) throw new IOException(failureMessage);
        }

        static async Task<bool> MatchesCycleAsync(FileInfo file, byte[] cycle)
        {
            using var input = file.OpenRead();
            var buffer = new byte[128 * 1024];
            int offset = 0, count;
            while ((count = await input.ReadAsync(buffer)) != 0)
            {
                int position = 0;
                while (position < count)
                {
                    int length = Math.Min(count - position, cycle.Length - offset);
                    if (!buffer.AsSpan(position, length).SequenceEqual(cycle.AsSpan(offset, length))) return false;
                    offset = (offset + length) % cycle.Length;
                    position += length;
                }
            }
            return true;
        }
        static string? Hash(string path) => File.Exists(path) ? Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(path))) : null;
        static double Percentile(List<double> samples) => samples.Count == 0 ? 0 : samples[(int)Math.Ceiling(samples.Count * .95) - 1];
    }

    private sealed class FirstPasteProgress : IProgress<int>
    {
        internal TaskCompletionSource Started { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public void Report(int value) { if (value > 0) Started.TrySetResult(); }
    }

    private static async Task<T> ReadReceiptAsync<T>(string path, CancellationToken token)
    {
        // The peer publishes complete JSON by rename. A Windows reader can see
        // the final name before the publishing handle has released its lock.
        while (true)
        {
            token.ThrowIfCancellationRequested();
            try
            {
                string json = await File.ReadAllTextAsync(path, token).ConfigureAwait(false);
                return JsonSerializer.Deserialize<T>(json) ?? throw new InvalidDataException("Empty workload receipt.");
            }
            catch (FileNotFoundException) { }
            catch (IOException error) when ((error.HResult & 0xffff) is 32 or 33) { }
            await Task.Delay(10, token).ConfigureAwait(false);
        }
    }

    private static async Task<double> MeasureAcceptanceAsync(Dispatcher dispatcher, Action action, CancellationToken token)
    {
        if (dispatcher.CheckAccess()) throw new InvalidOperationException("Acceptance must include dispatcher delay.");
        long requested = Stopwatch.GetTimestamp();
        long accepted = await dispatcher.InvokeAsync(() =>
        {
            action();
            return Stopwatch.GetTimestamp();
        }, DispatcherPriority.Input, token).Task.ConfigureAwait(false);
        return Stopwatch.GetElapsedTime(requested, accepted).TotalMilliseconds;
    }
}
