using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json.Nodes;
using TabTty.Core;

internal static class TelnetSessionContracts
{
    public static void PublicReceivePreservesDenseEchoChanges()
    {
        foreach (bool start in new[] { false, true })
        foreach (int count in new[] { 256, 257, 258 })
        {
            using var whole = new TelnetProtocol("xterm", 80, 24);
            using var split = new TelnetProtocol("xterm", 80, 24);
            if (start) { whole.Start(); split.Start(); }
            byte[] commands = Enumerable.Range(0, count)
                .SelectMany(i => new byte[] { 255, (byte)(i % 2 == 0 ? 251 : 252), 1 }).ToArray();
            var first = split.Receive(commands.AsSpan(0, 768));
            var last = split.Receive(commands.AsSpan(768));
            var result = whole.Receive(commands);
            if (whole.RemoteEcho != (count % 2 == 1) || whole.RemoteEcho != split.RemoteEcho ||
                result.Payload.Length != 0 || !result.Reply.SequenceEqual(first.Reply.Concat(last.Reply)))
                throw new IOException("The public Telnet decoder changed ECHO or replies at the event boundary.");
        }
    }

    public static async Task FullSubnegotiationRetainsReceiveBudget()
    {
        using (var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5)))
        {
            var probe = new QueuedWritePeer { Incoming = [65, 255, 255, 255, 251, 1, 66] };
            probe.Resume();
            await using var unrecorded = new TerminalSession(probe,
                ConnectionProfile.CreateTelnet("Payload counter", "localhost"), null, 100);
            await unrecorded.ProcessOutputAsync(deadline.Token);
            await probe.Started.Task.WaitAsync(deadline.Token);
            if (unrecorded.ReceivedPayloadBytes != 3)
                throw new IOException("Expected A, literal IAC and B without Telnet negotiation or logging.");
        }
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = timeout.Token;
        long baseline = ApplicationResources.Receive.Used;
        var wire = new QueuedWritePeer();
        var raw = new ArchitectureOwnershipContracts.HeldRecordingFile(holdFlush: true);
        raw.CompleteFlush.SetResult();
        var recording = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => raw);
        await using var session = new TerminalSession(wire,
            ConnectionProfile.CreateTelnet("Control budget", "localhost", recordRaw: true), recording, 100);
        try
        {
            // Hold a control reply while using the full subnegotiation allowance.
            wire.Incoming = [255, 251, 99, 255, 250];
            await session.ProcessOutputAsync(token);
            await wire.Started.Task.WaitAsync(token);
            var block = new byte[8192];
            for (int i = 0; i < 8; i++)
            {
                wire.Incoming = block;
                await session.ProcessOutputAsync(token);
            }
            if (ApplicationResources.Receive.Used - baseline < 65536 + block.Length + 3)
                throw new IOException("The receive reservation omitted live control or read buffers.");
            wire.Incoming = [255, 240, 65];
            await session.ProcessOutputAsync(token);
        }
        finally { wire.Resume(); }
        await session.DisposeAsync();
        ExpectBytes(wire.Payload.ToArray(), [255, 254, 99]);
        ExpectBytes(raw.Bytes.ToArray(), [65]);
        if (session.ReceivedPayloadBytes != 1)
            throw new IOException("Subnegotiation bytes reached the terminal payload.");
        if (ApplicationResources.Receive.Used != baseline || !(await session.GetOutputAsync(token)).Contains("A"))
            throw new IOException($"Disconnect did not release the protocol buffers while retaining output. Before {baseline}, after {ApplicationResources.Receive.Used}.");
        await session.ReleaseRetainedOutputAsync();
    }

    public static async Task RecordingIntervalsDuringReception()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        var token = deadline.Token;
        using var folder = new TemporaryDirectory();
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(folder.Path, "intervals.ttty");
        await ConnectionProfile.CreateTelnet("Intervals", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
            recordRaw: true, recordText: true, recordTerminal: true).SaveNewAsync(path, token);
        var accepting = listener.AcceptTcpClientAsync(token);
        await using var session = await TerminalSession.ConnectAsync(path, token);
        using var peer = await accepting;
        var wire = peer.GetStream();
        await wire.ReadExactlyAsync(new byte[15], token);
        Task receive = Drain();
        string first = string.Concat(Enumerable.Range(1, 512).Select(n => $"first {n:D4}\r\n"));
        string second = string.Concat(Enumerable.Range(1, 512).Select(n => $"second {n:D4}\r\n"));
        await Task.WhenAll(SendAndConfirm(first), session.ResizeAsync(64, 16, token));
        await session.PauseRecordingAsync(token);
        await SendAndConfirm("paused\r\n");
        await session.ResumeRecordingAsync(token);
        await Task.WhenAll(SendAndConfirm(second), session.ResizeAsync(100, 32, token));
        await wire.WriteAsync("tail\r"u8.ToArray(), token);
        peer.Client.Shutdown(SocketShutdown.Send);
        await receive;
        await Task.WhenAll(session.DisposeAsync().AsTask(), session.DisposeAsync().AsTask()).WaitAsync(token);
        var retained = await session.GetOutputAsync(token);
        if (!retained.Contains("paused") || !retained.Contains("tail")) throw new IOException("Disconnected history lost received text.");
        string logs = Path.Combine(folder.Path, "Logs");
        await CheckPart(first, "*.raw.tttylog", "*.log", "*.term.tttylog", secondPart: false);
        await CheckPart(second, "*.raw.tttylog", "*.log", "*.term.tttylog", secondPart: true);
        await session.ReleaseRetainedOutputAsync();

        async Task Drain() { while (await session.ProcessOutputAsync(token)) { } }
        async Task SendAndConfirm(string payload)
        {
            await wire.WriteAsync(Encoding.UTF8.GetBytes(payload + "\u001b[5n"), token);
            var reply = new byte[4];
            await wire.ReadExactlyAsync(reply, token);
            ExpectBytes(reply, "\u001b[0n"u8.ToArray());
        }
        async Task CheckPart(string lines, string rawPattern, string textPattern, string terminalPattern, bool secondPart)
        {
            string FindPart(string pattern) => Directory.GetFiles(logs, pattern).Single(file =>
                Path.GetFileName(file).Contains("_0001.", StringComparison.Ordinal) == secondPart);
            string tail = secondPart ? "tail\r" : "";
            ExpectBytes(await File.ReadAllBytesAsync(FindPart(rawPattern), token), Encoding.UTF8.GetBytes(lines + "\u001b[5n" + tail));
            ExpectBytes(await File.ReadAllBytesAsync(FindPart(textPattern), token), [0xff, 0xfe, .. Encoding.Unicode.GetBytes(lines + "!![[DSR:5]]!!" + tail)]);
            string expected = lines + (secondPart ? "tail" : "");
            if (await File.ReadAllTextAsync(FindPart(terminalPattern), token) != expected)
                throw new IOException("Terminal recording differed from the surviving lines of its interval.");
        }
    }

    public static async Task PauseWhilePeerIsSending()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        var token = deadline.Token;
        using var folder = new TemporaryDirectory();
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(folder.Path, "cutoff.ttty");
        await ConnectionProfile.CreateTelnet("Cutoff", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
            recordRaw: true).SaveNewAsync(path, token);
        var accepting = listener.AcceptTcpClientAsync(token);
        await using var session = await TerminalSession.ConnectAsync(path, token);
        using var peer = await accepting;
        var stream = peer.GetStream();
        await stream.ReadExactlyAsync(new byte[15], token);
        var receive = Drain();
        var prefix = "before\r\n\u001b[5n"u8.ToArray();
        await stream.WriteAsync(prefix, token);
        var reply = new byte[4];
        await stream.ReadExactlyAsync(reply, token);
        ExpectBytes(reply, "\u001b[0n"u8.ToArray());
        byte[] burst = Encoding.ASCII.GetBytes(string.Concat(Enumerable.Range(0, 1024).Select(n => $"{n:D4}\r\n")));
        var send = stream.WriteAsync(burst, token).AsTask();
        await Task.WhenAll(send, session.PauseRecordingAsync(token));
        await stream.WriteAsync("after\r\n"u8.ToArray(), token);
        peer.Client.Shutdown(SocketShutdown.Send);
        await receive;
        await session.DisposeAsync();
        var bytes = await File.ReadAllBytesAsync(Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.raw.tttylog").Single(), token);
        if (!bytes.AsSpan().StartsWith(prefix) || !burst.AsSpan().StartsWith(bytes.AsSpan(prefix.Length)) ||
            !(await session.GetOutputAsync(token)).Contains("after"))
            throw new IOException("The Raw cutoff was not a prefix of the concurrently delivered stream.");
        await session.ReleaseRetainedOutputAsync();

        async Task Drain() { while (await session.ProcessOutputAsync(token)) { } }
    }

    public static async Task NegotiatedOptionsControlBothDirections()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        using var folder = new TemporaryDirectory();
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(folder.Path, "binary.ttty");
        await ConnectionProfile.CreateTelnet("Options", "localhost", ((IPEndPoint)listener.LocalEndpoint).Port,
            recordRaw: true, receiveEncoding: "iso-8859-1").SaveNewAsync(path, token);
        var profile = JsonNode.Parse(await File.ReadAllTextAsync(path, token))!;
        profile["terminal"]!["enter"] = "cr";
        profile["connection"]!["initiateBinary"] = true;
        await File.WriteAllTextAsync(path, profile.ToJsonString(), token);
        var accepting = listener.AcceptTcpClientAsync(token);
        await using var session = await TerminalSession.ConnectAsync(path, token);
        using var peer = await accepting;
        var wire = peer.GetStream();
        await ExpectWire([255, 251, 24, 255, 251, 31, 255, 253, 1, 255, 251, 3, 255, 253, 3, 255, 251, 0, 255, 253, 0]);
        await session.DeliverInputAsync(new(TerminalInputKind.Enter), token);
        await ExpectWire([13, 0]);
        await Receive([88, 13, 255, 252, 0, 0, 89]);
        await Receive([65, 255, 251, 1, 66, 255, 253, 0, 255, 251, 0, 13, 0]);
        if (session.LocalEchoEnabled) throw new InvalidOperationException("WILL ECHO did not suppress local echo.");
        await session.DeliverInputAsync(new(TerminalInputKind.Enter), token);
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "ÿ"), token);
        await ExpectWire([255, 253, 0, 13, 255, 255]);
        await Receive([67, 255, 252, 1, 68, 255, 254, 0, 255, 252, 0, 13, 0]);
        if (!session.LocalEchoEnabled) throw new InvalidOperationException("WONT ECHO did not restore local echo.");
        await session.DeliverInputAsync(new(TerminalInputKind.Enter), token);
        await ExpectWire([255, 254, 1, 255, 252, 0, 255, 254, 0, 13, 0]);
        peer.Client.Shutdown(SocketShutdown.Send);
        while (await session.ProcessOutputAsync(token)) { }
        string raw = Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.raw.tttylog").Single();
        ExpectBytes(await File.ReadAllBytesAsync(raw, token), [88, 13, 89, 65, 66, 13, 0, 67, 68, 13]);
        await session.ReleaseRetainedOutputAsync();

        // Refuse the initial WILL on a fresh session. The peer must still see CR NUL.
        var reconnect = listener.AcceptTcpClientAsync(token);
        await using var refused = await TerminalSession.ConnectAsync(path, token);
        using var second = await reconnect;
        var other = second.GetStream();
        await other.ReadExactlyAsync(new byte[21], token);
        foreach (byte value in new byte[] { 255, 254, 0 })
        {
            await other.WriteAsync(new byte[] { value }, token);
            if (!await refused.ProcessOutputAsync(token)) throw new IOException("Early EOF during BINARY refusal.");
        }
        using var payload = TerminalPaste.Create("A\rB");
        await refused.SendPasteAsync(payload, 0, 0, cancellationToken: token);
        byte[] seen = new byte[4];
        await other.ReadExactlyAsync(seen, token);
        ExpectBytes(seen, [65, 13, 0, 66]);
        await refused.DisposeAsync();
        await refused.ReleaseRetainedOutputAsync();

        async Task Receive(byte[] bytes)
        {
            foreach (byte value in bytes)
            {
                await wire.WriteAsync(new byte[] { value }, token);
                if (!await session.ProcessOutputAsync(token)) throw new IOException("Early EOF in option exchange.");
            }
        }

        async Task ExpectWire(byte[] expected)
        {
            var actual = new byte[expected.Length];
            await wire.ReadExactlyAsync(actual, token);
            ExpectBytes(actual, expected);
        }
    }

    public static async Task NativeConnectionExchangesBytes()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        // With dual-stack resolution, listen only on the second family so
        // that the normal resolver and the native candidate loop both run.
        var resolved = await Dns.GetHostAddressesAsync("localhost", token);
        var alternate = resolved.FirstOrDefault(a => IPAddress.IsLoopback(a) &&
            a.AddressFamily != resolved[0].AddressFamily);
        using var peer = new TcpListener(alternate ?? IPAddress.IPv6Loopback, 0);
        peer.Start();
        var destination = (IPEndPoint)peer.LocalEndpoint;
        var accepting = peer.AcceptTcpClientAsync(token);
        using var session = await NativeTcpSessionWire.OpenAsync(
            alternate is null ? destination.Address.ToString() : "localhost", destination.Port, token);
        using var server = await accepting;
        if (alternate is not null)
            Console.WriteLine($"TCP fallback from {resolved[0]} to {server.Client.LocalEndPoint}");
        await session.WriteAsync("hi"u8.ToArray(), token);
        byte[] received = new byte[2];
        await server.GetStream().ReadExactlyAsync(received, token);
        ExpectBytes(received, "hi"u8.ToArray());
        await server.GetStream().WriteAsync("!"u8.ToArray(), token);
        server.Client.Shutdown(SocketShutdown.Send);
        if (await session.ReadAsync(received, token) != 1 || received[0] != (byte)'!' ||
            await session.ReadAsync(received, token) != 0)
            throw new IOException("The peer's final byte and EOF were not delivered in order.");
    }

    public static Task EscapedIacAndPendingCr() =>
        CheckFragmentedStream([65, 255, 255, 66, 13, 0, 67, 13], [65, 255, 66, 13, 67, 13], _ => []);

    public static async Task CancelledProfileOpenDoesNotWaitForLateViewport()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(timeout.Token);
        using var folder = new TemporaryDirectory();
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(folder.Path, "retry.ttty");
        await ConnectionProfile.CreateTelnet("retry", "localhost", ((IPEndPoint)listener.LocalEndpoint).Port)
            .SaveNewAsync(path, timeout.Token);
        var requested = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var late = new TaskCompletionSource<(int, int)>(TaskCreationOptions.RunContinuationsAsynchronously);
        Task<TerminalSession> opening = TerminalSession.ConnectAsync(path, stop.Token, viewport: _ =>
        {
            requested.TrySetResult();
            return late.Task;
        });
        try
        {
            await requested.Task.WaitAsync(timeout.Token);
            stop.Cancel();
            try
            {
                await using var unexpected = await opening.WaitAsync(timeout.Token);
                throw new InvalidOperationException("Cancelled attempt reached readiness.");
            }
            catch (OperationCanceledException) when (stop.IsCancellationRequested && !timeout.IsCancellationRequested) { }

            var accepting = listener.AcceptTcpClientAsync(timeout.Token);
            await using var replacement = await TerminalSession.ConnectAsync(path, timeout.Token);
            using var peer = await accepting;
            late.SetResult((120, 40));
            await peer.GetStream().WriteAsync("replacement"u8.ToArray(), timeout.Token);
            if (!(await replacement.ReadOutputAsync(timeout.Token))!.SequenceEqual(["replacement"]))
                throw new InvalidOperationException("The replacement session lost its received output.");
            if (listener.Pending()) throw new InvalidOperationException("The cancelled attempt opened a late connection.");
        }
        finally { late.TrySetResult((80, 24)); }
    }

    public static Task RemoteBinaryPreservesCrNul() =>
        CheckFragmentedStream([255, 251, 0, 65, 13, 0, 66], [65, 13, 0, 66], _ => [255, 253, 0]);

    public static async Task LateNegotiationCannotOpenACancelledAttempt()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        using var cancelled = CancellationTokenSource.CreateLinkedTokenSource(timeout.Token);
        var oldPeer = new QueuedWritePeer { CompleteIssuedWrite = true };
        var replacementPeer = new QueuedWritePeer();
        replacementPeer.Resume();
        var profile = ConnectionProfile.CreateTelnet("Retry", "localhost");
        SessionTransport Connect(QueuedWritePeer peer) => new(peer, profile, (80, 24),
            (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        var previous = Connect(oldPeer);
        var current = Connect(replacementPeer);
        try
        {
            var opening = previous.StartAsync(cancelled.Token);
            await oldPeer.Started.Task.WaitAsync(timeout.Token);
            cancelled.Cancel();
            await current.StartAsync(timeout.Token);
            oldPeer.Resume();
            try
            {
                await opening.WaitAsync(timeout.Token);
                throw new InvalidOperationException("A late negotiation completion reopened a cancelled connection.");
            }
            catch (OperationCanceledException) when (!timeout.IsCancellationRequested) { }
            await previous.DisconnectAsync().WaitAsync(timeout.Token);
            if (previous.Status.Ready || previous.Status.ReleasePending || !current.Status.Ready)
                throw new IOException("Retiring the old transport affected the new connection.");
        }
        finally
        {
            oldPeer.Resume();
            await Task.WhenAll(previous.DisconnectAsync(), current.DisconnectAsync());
        }
    }

    public static async Task FailedProfileOpenCanReconnect()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var folder = new TemporaryDirectory();
        using var peer = new TcpListener(IPAddress.IPv6Loopback, 0);
        peer.Start();
        int port = ((IPEndPoint)peer.LocalEndpoint).Port;
        peer.Stop();
        string path = Path.Combine(folder.Path, "retry.ttty");
        await ConnectionProfile.CreateTelnet("IPv6", "::1", port).SaveNewAsync(path, timeout.Token);
        try
        {
            await using var unexpected = await TerminalSession.ConnectAsync(path, timeout.Token);
            throw new InvalidOperationException("The unused loopback port accepted a connection.");
        }
        catch (SocketException error) when (error.SocketErrorCode == SocketError.ConnectionRefused) { }

        var document = JsonNode.Parse(await File.ReadAllTextAsync(path, timeout.Token))!;
        document["connection"]!["waitSeconds"] = 1;
        await File.WriteAllTextAsync(path, document.ToJsonString(), timeout.Token);
        var late = new TaskCompletionSource<(int, int)>(TaskCreationOptions.RunContinuationsAsynchronously);
        try
        {
            await using var unexpected = await TerminalSession.ConnectAsync(path, timeout.Token, viewport: _ => late.Task)
                .WaitAsync(timeout.Token);
            throw new InvalidOperationException("The saved connection deadline did not end the attempt.");
        }
        catch (OperationCanceledException) when (!timeout.IsCancellationRequested) { }
        finally { late.SetResult((80, 24)); }

        using var listening = new TcpListener(IPAddress.IPv6Loopback, port);
        listening.Start();
        var accepting = listening.AcceptTcpClientAsync(timeout.Token);
        await using var replacement = await TerminalSession.ConnectAsync(path, timeout.Token);
        using var server = await accepting;
        await server.GetStream().WriteAsync("ready"u8.ToArray(), timeout.Token);
        server.Client.Shutdown(SocketShutdown.Send);
        while (await replacement.ProcessOutputAsync(timeout.Token)) { }
        if (!(await replacement.GetOutputAsync(timeout.Token)).SequenceEqual(["ready"]))
            throw new IOException("Disconnected session lost its final output.");
        await replacement.ReleaseRetainedOutputAsync();
    }

    public static Task FragmentedTerminalTypeRequest() =>
        CheckFragmentedStream([255, 253, 24, 255, 250, 24, 1, 255, 240, 65], [65],
            profile => [255, 250, 24, 0, .. Encoding.ASCII.GetBytes(profile.AdvertisedType), 255, 240]);

    private static async Task CheckFragmentedStream(byte[] input, byte[] payload, Func<ConnectionProfile, byte[]> expectedReply)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        using var folder = new TemporaryDirectory();
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string path = Path.Combine(folder.Path, "fragmented.ttty");
        var profile = ConnectionProfile.CreateTelnet("fragmented", "127.0.0.1",
            ((IPEndPoint)listener.LocalEndpoint).Port, recordRaw: true);
        await profile.SaveNewAsync(path, token);
        var incoming = listener.AcceptTcpClientAsync(token);
        await using var session = await TerminalSession.ConnectAsync(path, token);
        using var peer = await incoming;
        var wire = peer.GetStream();
        await wire.ReadExactlyAsync(new byte[15], token);
        foreach (byte value in input)
        {
            await wire.WriteAsync(new byte[] { value }, token);
            if (!await session.ProcessOutputAsync(token))
                throw new IOException("Session ended before the peer closed its send side.");
        }
        byte[] expected = expectedReply(profile);
        var received = new byte[expected.Length];
        await wire.ReadExactlyAsync(received, token);
        ExpectBytes(received, expected);
        peer.Client.Shutdown(SocketShutdown.Send);
        while (await session.ProcessOutputAsync(token)) { }
        string log = Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.raw.tttylog").Single();
        ExpectBytes(await File.ReadAllBytesAsync(log, token), payload);
        await session.ReleaseRetainedOutputAsync();
    }

    public static async Task SixSessionDuplexAndEof()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(25));
        var token = deadline.Token;
        using var publication = new SemaphoreSlim(1);
        for (int round = 0; round < 3; round++)
        {
            var ready = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            int count = 0;
            await Task.WhenAll(Enumerable.Range(round * 6, 6).Select(id => Run(id, async () =>
            {
                if (Interlocked.Increment(ref count) == 6) ready.TrySetResult();
                await ready.Task.WaitAsync(token);
            })));
        }

        async Task Run(int id, Func<Task> synchronize)
        {
            using var folder = new TemporaryDirectory();
            using var listener = new TcpListener(IPAddress.Loopback, 0);
            listener.Start();
            string path = Path.Combine(folder.Path, "session.ttty");
            await publication.WaitAsync(token);
            try
            {
                await ConnectionProfile.CreateTelnet($"S{id}", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
                    recordRaw: true).SaveNewAsync(path, token);
            }
            finally { publication.Release(); }
            var accept = listener.AcceptTcpClientAsync(token);
            await using var session = await TerminalSession.ConnectAsync(path, token);
            using var peer = await accept;
            var wire = peer.GetStream();
            await wire.ReadExactlyAsync(new byte[15], token);
            await synchronize();
            using (var cancel = CancellationTokenSource.CreateLinkedTokenSource(token))
            {
                var blocked = session.ProcessOutputAsync(cancel.Token);
                cancel.CancelAfter(12);
                try { await blocked; throw new Exception("Canceled receive completed without cancellation."); }
                catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
            }
            var input = Enumerable.Range(0, 64).Select(i => $"s{id:D2}/{i:D2};").ToArray();
            var expected = Encoding.ASCII.GetBytes(string.Concat(input));
            var echoed = new byte[expected.Length];
            var receive = Drain();
            var check = wire.ReadExactlyAsync(echoed, token).AsTask();
            var send = Send();
            var chunks = Enumerable.Range(0, 64).Select(i => Encoding.UTF8.GetBytes($"R{id:D2}/{i:D2}界\r\n")).ToArray();
            foreach (var chunk in chunks)
            {
                await wire.WriteAsync(chunk.AsMemory(0, 7), token);
                await wire.WriteAsync(chunk.AsMemory(7), token);
            }
            await wire.WriteAsync(new byte[] { 13 }, token);
            await Task.WhenAll(check, send);
            peer.Client.Shutdown(SocketShutdown.Send);
            await receive;
            if (await session.ProcessOutputAsync(token)) throw new Exception("Repeated EOF delivered again.");
            ExpectBytes(echoed, expected);
            var raw = await File.ReadAllBytesAsync(Directory.GetFiles(Path.Combine(folder.Path, "Logs"), "*.raw.tttylog").Single(), token);
            ExpectBytes(raw, [.. chunks.SelectMany(x => x), 13]);
            await session.ReleaseRetainedOutputAsync();

            async Task Drain() { while (await session.ProcessOutputAsync(token)) { } }
            async Task Send() { foreach (var item in input) await session.DeliverInputAsync(new(TerminalInputKind.Text, item), token); }
        }
    }

    public static async Task LocalCloseWithPendingRead()
    {
        for (int i = 0; i < 24; i++)
        {
            using var limit = new CancellationTokenSource(TimeSpan.FromSeconds(4));
            var token = limit.Token;
            using var folder = new TemporaryDirectory();
            using var listener = new TcpListener(IPAddress.Loopback, 0);
            listener.Start();
            string path = Path.Combine(folder.Path, "close.ttty");
            await ConnectionProfile.CreateTelnet("close", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port).SaveNewAsync(path, token);
            var incoming = listener.AcceptTcpClientAsync(token);
            var session = await TerminalSession.ConnectAsync(path, token);
            using var peer = await incoming;
            await peer.GetStream().ReadExactlyAsync(new byte[15], token);
            var pending = session.ProcessOutputAsync(token);
            if (pending.IsCompleted) throw new InvalidOperationException("Expected a pending read on an idle connection.");
            session.Disconnect();
            try { await pending.WaitAsync(token); }
            catch (Exception e) when (!token.IsCancellationRequested &&
                e is IOException or ObjectDisposedException or SocketException or OperationCanceledException)
            { }
            await session.DisposeAsync().AsTask().WaitAsync(token);
            await session.DisposeAsync().AsTask().WaitAsync(token);
            if (session.AcceptsInput) throw new Exception("Disconnected session still accepts input.");
            await session.ReleaseRetainedOutputAsync();
        }
    }

    public static async Task OrderCancellationAndHandoff()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(30));
        var wire = new QueuedWritePeer();
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Queue", "localhost", 23), null, 5000);
        for (int i = 0; i < 1000; i++)
        {
            wire.HoldFirstWrite();
            Task Send(string value, CancellationToken token) =>
                session.DeliverInputAsync(new(TerminalInputKind.Text, value), token);
            Task first = Send("A", timeout.Token);
            await wire.Started.Task.WaitAsync(timeout.Token);
            using var stop = CancellationTokenSource.CreateLinkedTokenSource(timeout.Token);
            Task racing = Send("B", stop.Token);
            Task next = Send("C", timeout.Token);
            Task last = Send("D", timeout.Token);
            Task cancellation = Task.Run(stop.Cancel);
            wire.Resume();
            await first;
            try { await racing; }
            catch (OperationCanceledException) when (stop.IsCancellationRequested && !timeout.IsCancellationRequested) { }
            await Task.WhenAll(next, last, cancellation).WaitAsync(timeout.Token);
            string observed = Encoding.ASCII.GetString(wire.Payload.ToArray());
            if (observed is not ("ABCD" or "ACD"))
                throw new InvalidOperationException($"Peer received out-of-order input: {observed}");
        }
    }

    public static async Task RejectedBinaryReplyStopsSubmissionBeforeFinalization()
    {
        await CheckBinaryReplyRegistrationAsync(null);
        await CheckBinaryReplyRegistrationAsync(new OperationCanceledException());
        await CheckBinaryReplyRegistrationAsync(new IOException("Failed to register the negotiation reply."));
        await CheckBinaryFailureAsync(malformed: false);
        await CheckBinaryFailureAsync(malformed: true);
        await CheckShutdownBeforeBinaryReplyAsync();
    }

    private static async Task CheckBinaryReplyRegistrationAsync(Exception? failure)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        using var receive = CancellationTokenSource.CreateLinkedTokenSource(token);
        var wire = new QueuedWritePeer { Incoming = [255, 253, 0] };
        wire.Resume();
        var finalizing = new TaskCompletionSource<Exception>(TaskCreationOptions.RunContinuationsAsynchronously);
        var finish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int registrations = 0;
        var writer = new SessionOrderGate(() =>
        {
            if (++registrations == 1 && failure is not null)
            {
                if (failure is OperationCanceledException) receive.Cancel();
                throw failure;
            }
            return new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        });
        var transport = new SessionTransport(wire, ConnectionProfile.CreateTelnet("BINARY", "localhost"),
            (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask,
            receiveFailed: (_, error) => { finalizing.SetResult(error); return finish.Task.WaitAsync(token); },
            writer: writer);
        try
        {
            await transport.StartAsync(token);
            wire.Payload.SetLength(0);
            await writer.WaitAsync(token);
            Task<ReceiveOutcome> reading;
            ValueTask<TransportSendResult> sending;
            try
            {
                reading = transport.ReceiveAsync(receive.Token);
                await Task.WhenAny(reading, finalizing.Task).WaitAsync(token);
                if (registrations != 1) throw new IOException("The reply did not queue behind the active writer.");
                sending = transport.SubmitPayloadAsync([13], token);
            }
            finally { writer.Release(); }
            var result = await sending.AsTask().WaitAsync(token);
            ExpectBytes(wire.Payload.ToArray(), failure is null ? [255, 251, 0, 13] : []);
            if (failure is null)
            {
                await reading;
                await transport.CompleteControlWritesAsync(token);
                return;
            }
            if (!result.DefinitelyUnsent || transport.AcceptsTerminalWork ||
                !finalizing.Task.IsCompletedSuccessfully || !ReferenceEquals(await finalizing.Task, failure))
                throw new IOException("Failed reply registration did not seal input before receive finalization.");
            finish.SetResult();
            try { await reading; throw new IOException("Lost the reply registration error."); }
            catch (Exception error) when (ReferenceEquals(error, failure)) { }
        }
        finally
        {
            finish.TrySetResult();
            await transport.DisconnectAsync().WaitAsync(token);
            await transport.ActualRelease.WaitAsync(token);
        }
    }

    private static async Task CheckShutdownBeforeBinaryReplyAsync()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        var wire = new QueuedWritePeer { Incoming = [255, 253, 0] };
        var transport = new SessionTransport(wire, ConnectionProfile.CreateTelnet("Close", "localhost"),
            (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask);
        try
        {
            var active = transport.WriteAsync("X"u8.ToArray(), token);
            await wire.Started.Task.WaitAsync(token);
            await transport.ReceiveAsync(token);
            await transport.DisconnectAsync().WaitAsync(token);
            await active;
            await transport.CompleteControlWritesAsync(token);
            ExpectBytes(wire.Payload.ToArray(), [88]);
        }
        finally { wire.Resume(); await transport.DisconnectAsync(); }
    }

    private static async Task CheckBinaryFailureAsync(bool malformed)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        var wire = new QueuedWritePeer
        {
            Incoming = malformed ? [65, 13, 255, 253, 0, 255, 240] : [65, 13, 255, 253, 0]
        };
        wire.Resume();
        var prefix = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        var finish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var transport = new SessionTransport(wire, ConnectionProfile.CreateTelnet("Control limit", "localhost"),
            (80, 24), (_, _, _) => Task.CompletedTask, (_, _) => Task.CompletedTask, (_, _) => Task.CompletedTask,
            receiveFailed: (bytes, _) => { prefix.SetResult(bytes); return finish.Task.WaitAsync(token); });
        try
        {
            var receive = ApplicationResources.Receive;
            using var pressure = malformed ? null : receive.Reserve(128L * 1024 * 1024 - receive.Used);
            var reading = transport.ReceiveAsync(token);
            try
            {
                ExpectBytes(await prefix.Task.WaitAsync(token), [65, 13]);
                var result = await transport.SubmitPayloadAsync([13], token);
                if (transport.AcceptsTerminalWork || !result.DefinitelyUnsent || wire.Payload.Length != 0)
                    throw new IOException("Input passed a BINARY reply that could not be queued.");
            }
            finally { finish.TrySetResult(); }
            try { await reading; throw new IOException("The rejected negotiation was not reported."); }
            catch (ResourceLimitException) when (!malformed) { }
            catch (InvalidDataException error) when (malformed &&
                SessionProtocolErrors.Code(error) == SessionProtocolError.TelnetCommand) { }
        }
        finally
        {
            finish.TrySetResult();
            await transport.DisconnectAsync().WaitAsync(token);
        }
    }

    public static async Task FragmentedEchoAndTruncatedIac()
    {
        byte[] input = [65, 255, 251, 1, 66, 255, 255, 255, 252, 1, 67, 13, 255];
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        var token = deadline.Token;
        for (int cut = 0; cut < input.Length; cut++)
        {
            using var folder = new TemporaryDirectory();
            var profile = ConnectionProfile.CreateTelnet("Echo", "localhost", recordRaw: true, receiveEncoding: "iso-8859-1");
            var wire = new QueuedWritePeer();
            wire.Resume();
            var group = SessionRecording.Open(Path.Combine(folder.Path, "echo.ttty"), profile);
            await using var session = new TerminalSession(wire, profile, group, 100);
            if (cut != 0)
            {
                wire.Incoming = input[..cut];
                await session.ProcessOutputAsync(token);
                if (session.LocalEchoEnabled == (cut >= 4 && cut < 10))
                    throw new IOException($"An incomplete option changed ECHO at {cut}.");
            }
            wire.Incoming = input[cut..];
            await session.ProcessOutputAsync(token);
            if (!session.LocalEchoEnabled) throw new IOException("WONT ECHO did not apply.");
            await session.SendAreYouThereAsync(token);
            ExpectBytes(wire.Payload.ToArray(), [255, 253, 1, 255, 254, 1, 255, 246]);
            wire.Incoming = [];
            InvalidDataException failure;
            try { await session.ProcessOutputAsync(token); throw new IOException("Missing incomplete IAC."); }
            catch (InvalidDataException error) when (error.Message == "Incomplete Telnet command.") { failure = error; }
            await session.DisposeAsync();
            if (!ReferenceEquals(failure, session.TransportStatus.DeliveryFailure) ||
                session.RecordingStatus.Disposition != RecordingDisposition.Incomplete ||
                !(await session.GetOutputAsync(token)).Contains("ABÿC"))
                throw new IOException($"The first failure or visible bytes changed at {cut}.");
            var raw = Directory.GetFiles(folder.Path, "*.raw.tttylog", SearchOption.AllDirectories).Single();
            ExpectBytes(await File.ReadAllBytesAsync(raw, token), [65, 66, 255, 67, 13]);
            await session.ReleaseRetainedOutputAsync();
        }
    }

    public static async Task QueuedPasteKeepsBinaryOrder()
    {
        foreach (bool enable in new[] { true, false })
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var token = deadline.Token;
            var wire = new QueuedWritePeer();
            await using var session = new TerminalSession(wire,
                ConnectionProfile.CreateTelnet("BINARY order", "localhost"), null, 100);
            if (!enable)
            {
                wire.Resume();
                wire.Incoming = [255, 253, 0];
                await session.ProcessOutputAsync(token);
                await session.SendAreYouThereAsync(token);
                wire.HoldFirstWrite();
            }

            var lease = session.TryGrantAiInput() ?? throw new InvalidOperationException();
            long epoch = await session.ObserveAiAsync((_, state) => state.LayoutEpoch, token);
            var queued = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            session.InputSendQueued += () => queued.TrySetResult();
            using var paste = TerminalPaste.Create("A\rB");
            wire.Incoming = [255, 251, 137]; // Keep the first writer busy with an option refusal.
            await session.ProcessOutputAsync(token);
            await wire.Started.Task.WaitAsync(token);
            var sending = session.SendAiPasteAsync(paste, 0, 0, true, new AiInputAttempt(lease, epoch, token), token);
            try
            {
                await queued.Task.WaitAsync(token);
                wire.Incoming = [255, enable ? (byte)253 : (byte)254, 0];
                await session.ProcessOutputAsync(token);
            }
            finally { wire.Resume(); }
            if (!await sending) throw new IOException("Paste cancelled.");
            await session.ReleaseAiInputAsync(lease);
            await session.SendPasteAsync(paste, 0, 0, cancellationToken: token);
            byte[] nvt = [65, 13, 0, 66], binary = [65, 13, 66];
            ExpectBytes(wire.Payload.ToArray(), enable
                ? [255, 254, 137, .. nvt, 255, 251, 0, .. binary]
                : [255, 254, 137, .. binary, 255, 252, 0, .. nvt]);
        }
    }

    private sealed class QueuedWritePeer : ISessionWire
    {
        internal bool CompleteIssuedWrite { get; init; }
        internal byte[]? Incoming { get; set; }
        public ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken token)
        {
            var incoming = Incoming ?? throw new InvalidOperationException("No peer data scheduled.");
            Incoming = null;
            incoming.CopyTo(buffer);
            return ValueTask.FromResult(incoming.Length);
        }
        public MemoryStream Payload { get; } = new();
        public TaskCompletionSource Started { get; private set; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        private TaskCompletionSource resume = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public void HoldFirstWrite()
        {
            Payload.SetLength(0);
            Started = new(TaskCreationOptions.RunContinuationsAsynchronously);
            resume = new(TaskCreationOptions.RunContinuationsAsynchronously);
        }
        public void Resume() => resume.TrySetResult();
        public async ValueTask WriteAsync(ReadOnlyMemory<byte> bytes, CancellationToken token)
        {
            Started.TrySetResult();
            await resume.Task.WaitAsync(CompleteIssuedWrite ? CancellationToken.None : token);
            Payload.Write(bytes.Span);
        }
        public void Dispose() => Resume();
    }

    private static void ExpectBytes(byte[] actual, byte[] expected)
    {
        if (!actual.AsSpan().SequenceEqual(expected))
            throw new InvalidOperationException($"Expected {Convert.ToHexString(expected)}, received {Convert.ToHexString(actual)}.");
    }

    public static async Task AiHandoffRespectsEarlierCursorQuery()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(8));
        var token = deadline.Token;
        var wire = new QueuedWritePeer { Incoming = "\u001b[?1000h\u001b[?1006h"u8.ToArray() };
        wire.Resume();
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Handoff", "localhost"), null, 100);
        await session.ProcessOutputAsync(token);
        var lease = session.TryGrantAiInput() ?? throw new InvalidOperationException("AI input grant failed.");
        var epoch = await session.ObserveAiAsync((_, state) => state.LayoutEpoch, token);
        await session.SendAiInputAsync(new(TerminalInputKind.Mouse), new("press", 0, 1, 1, default),
            new(lease, epoch, token), token);
        Task? handoff = null;
        session.Bell += () => handoff = session.ReleaseAiInputAsync(lease);
        wire.Incoming = "\u001b[6n\u0007"u8.ToArray();
        await session.ProcessOutputAsync(token);
        await (handoff ?? throw new IOException("Missing bell after cursor query.")).WaitAsync(token);
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        ExpectBytes(wire.Payload.ToArray(), "\u001b[<0;1;1M\u001b[1;1R\u001b[<0;1;1mK"u8.ToArray());
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    public static async Task GrantedAiInputFollowsBothReplies()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        var wire = new QueuedWritePeer();
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("AI input", "localhost"), null, 100);
        var lease = session.TryGrantAiInput() ?? throw new InvalidOperationException("AI input grant failed.");
        try
        {
            var epoch = await session.ObserveAiAsync((_, state) => state.LayoutEpoch, token);
            wire.Incoming = "\u001b[5n"u8.ToArray();
            await session.ProcessOutputAsync(token);
            await wire.Started.Task.WaitAsync(token);
            wire.Incoming = "\u001b[6n"u8.ToArray();
            await session.ProcessOutputAsync(token);
            var key = session.SendAiInputAsync(new(TerminalInputKind.Text, "B"), null, new(lease, epoch, token), token);
            wire.Resume();
            await key.WaitAsync(token);
            ExpectBytes(wire.Payload.ToArray(), "\u001b[0n\u001b[1;1RB"u8.ToArray());
        }
        finally { wire.Resume(); await session.ReleaseAiInputAsync(lease); }
        await session.DisposeAsync();
        await session.ReleaseRetainedOutputAsync();
    }

    public static async Task ReplyFollowsPreviouslyQueuedInput()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        var wire = new QueuedWritePeer();
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Input", "localhost"), null, 5000);
        Task Type(string text) => session.DeliverInputAsync(new(TerminalInputKind.Text, text), token);
        Task first = Type("A");
        await wire.Started.Task.WaitAsync(token);
        Task second = Type("B");
        wire.Incoming = "received\u001b[5n"u8.ToArray();
        try
        {
            await session.ProcessOutputAsync(token);
            if (!(await session.GetOutputAsync(token)).Contains("received"))
                throw new IOException("A blocked writer stopped terminal reception.");
            var otherWire = new QueuedWritePeer { Incoming = "independent"u8.ToArray() };
            otherWire.Resume();
            await using (var other = new TerminalSession(otherWire, ConnectionProfile.CreateTelnet("Other", "localhost"), null, 5000))
            {
                await other.DeliverInputAsync(new(TerminalInputKind.Text, "X"), token);
                ExpectBytes(otherWire.Payload.ToArray(), "X"u8.ToArray());
                if (!(await other.ReadOutputAsync(token))!.Any(row => row.Contains("independent", StringComparison.Ordinal)))
                    throw new IOException("An unrelated session stalled behind another session's writer.");
            }
            Task following = Type("C");
            wire.Resume();
            await Task.WhenAll(first, second, following);
            ExpectBytes(wire.Payload.ToArray(), "AB\u001b[0nC"u8.ToArray());
        }
        finally { wire.Resume(); }
    }

    public static async Task PastePreservesReplyOrder()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var token = deadline.Token;
        var wire = new QueuedWritePeer { Incoming = "\u001b[?02004h\u001b[005n"u8.ToArray() };
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Paste", "localhost"), null, 100);
        using var paste = TerminalPaste.Create("paste");
        Task typing = session.DeliverInputAsync(new(TerminalInputKind.Text, "A"), token);
        try
        {
            await wire.Started.Task.WaitAsync(token);
            Task second = session.DeliverInputAsync(new(TerminalInputKind.Text, "B"), token);
            await session.ProcessOutputAsync(token);
            using var prepared = await session.PreparePasteAsync(paste, 0, 0, token, token, null, Task.FromResult(true));
            Task<bool> pasting = prepared.SendAsync(token);
            if (!await prepared.PasteReady!.WaitAsync(token))
                throw new InvalidOperationException("The pending write prevented paste admission.");
            wire.Resume();
            await Task.WhenAll(typing, second);
            if (!await pasting) throw new InvalidOperationException("Paste was interrupted.");
            ExpectBytes(wire.Payload.ToArray(), "AB\u001b[0n\u001b[200~paste\u001b[201~"u8.ToArray());
            await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "\u001b[?02004l"u8.ToArray(), token);
            if (!await session.SendPasteAsync(paste, 0, 0, cancellationToken: token))
                throw new InvalidOperationException("Unbracketed paste was interrupted.");
            ExpectBytes(wire.Payload.ToArray(), "AB\u001b[0n\u001b[200~paste\u001b[201~paste"u8.ToArray());
        }
        finally { wire.Resume(); }
    }

    public static async Task RepliesWaitingAcrossReadsShareOneLimit()
    {
        foreach (int count in new[] { 64, 65, 127 })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var token = timeout.Token;
            var wire = new QueuedWritePeer();
            await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Reply limit", "localhost"), null, 100);
            var key = session.DeliverInputAsync(new(TerminalInputKind.Text, "A"), token);
            try
            {
                await wire.Started.Task.WaitAsync(token);
                var queries = System.Text.Encoding.ASCII.GetBytes(string.Concat(Enumerable.Repeat("\u001b[5n", count)));
                wire.Incoming = queries;
                await session.ProcessOutputAsync(token);
                wire.Incoming = queries;
                try { await session.ProcessOutputAsync(token); }
                catch (ResourceLimitException) when (count > 64 && !session.AcceptsInput) { continue; }
                if (count > 64) throw new IOException($"Admitted {2 * count} waiting terminal replies.");
            }
            finally { wire.Resume(); await key.WaitAsync(token); }
            await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
            string expected = "A" + string.Concat(Enumerable.Repeat("\u001b[0n", 128)) + "K";
            ExpectBytes(wire.Payload.ToArray(), System.Text.Encoding.ASCII.GetBytes(expected));
        }
    }

    public static async Task StoppedPastePreservesFullReplyQueue()
    {
        await CheckStoppedPasteCapacity(127);
        await CheckStoppedPasteCapacity(128);
        await CheckStoppedPasteCapacity(255);
        await CheckStoppedPasteBehindActiveReplies();
    }

    private static async Task CheckStoppedPasteBehindActiveReplies()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var stop = new CancellationTokenSource();
        var token = deadline.Token;
        var queries = System.Text.Encoding.ASCII.GetBytes(string.Concat(Enumerable.Repeat("\u001b[5n", 128)));
        var wire = new QueuedWritePeer { Incoming = queries };
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Active replies", "localhost"), null, 100);
        using var text = TerminalPaste.Create("X");
        Task key;
        try
        {
            await session.ProcessOutputAsync(token);
            await wire.Started.Task.WaitAsync(token);
            var queued = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            session.InputSendQueued += () => queued.TrySetResult();
            var paste = session.SendPasteAsync(text, 0, 0, stop.Token, token);
            await queued.Task.WaitAsync(token);
            wire.Incoming = queries;
            await session.ProcessOutputAsync(token);
            stop.Cancel();
            if (await paste.WaitAsync(token)) throw new IOException("Stopped paste reported success.");
            key = session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        }
        finally { wire.Resume(); }
        await key.WaitAsync(token);
        string expected = string.Concat(Enumerable.Repeat("\u001b[0n", 256)) + "K";
        ExpectBytes(wire.Payload.ToArray(), System.Text.Encoding.ASCII.GetBytes(expected));
    }

    private static async Task CheckStoppedPasteCapacity(int precedingKeys)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var stop = new CancellationTokenSource();
        var token = deadline.Token;
        var wire = new QueuedWritePeer { Incoming = "\u001b[?2004h"u8.ToArray() };
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Pending replies", "localhost"), null, 100);
        await session.ProcessOutputAsync(token);
        using var text = TerminalPaste.Create("X");
        var keys = Enumerable.Range(0, precedingKeys).Select(_ =>
            session.DeliverInputAsync(new(TerminalInputKind.Text, "A"), token)).ToArray();
        try
        {
            await wire.Started.Task.WaitAsync(token);
            var queued = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            session.InputSendQueued += () => queued.TrySetResult();
            var paste = session.SendPasteAsync(text, 0, 0, stop.Token, token);
            await queued.Task.WaitAsync(token);
            wire.Incoming = System.Text.Encoding.ASCII.GetBytes(string.Concat(Enumerable.Repeat("\u001b[5n", 128)));
            if (precedingKeys == 127)
            {
                await session.ProcessOutputAsync(token);
                stop.Cancel();
                if (await paste.WaitAsync(token)) throw new IOException("Stopped paste reported success.");
                keys = [.. keys, session.DeliverInputAsync(new(TerminalInputKind.Text, "A"), token)];
                try
                {
                    await session.DeliverInputAsync(new(TerminalInputKind.Text, "B"), token);
                    throw new IOException("An extra key passed a full input queue.");
                }
                catch (InputQueueFullException) { }
            }
            else
            {
                try { await session.ProcessOutputAsync(token); throw new IOException("Deferred replies exceeded 256 queued units."); }
                catch (InputQueueFullException) { }
                stop.Cancel();
                try { await paste.WaitAsync(token); }
                catch (IOException) { }
            }
        }
        finally { wire.Resume(); }
        if (precedingKeys > 127)
        {
            try { await Task.WhenAll(keys).WaitAsync(token); }
            catch (IOException) { }
            try { await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token); }
            catch (IOException) when (!session.AcceptsInput) { return; }
            throw new IOException("Input continued after unrecoverable reply overflow.");
        }
        await Task.WhenAll(keys).WaitAsync(token);
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "K"), token);
        string expected = new string('A', 127) + string.Concat(Enumerable.Repeat("\u001b[0n", 128)) + "AK";
        ExpectBytes(wire.Payload.ToArray(), System.Text.Encoding.ASCII.GetBytes(expected));
    }

    public static async Task CancelledPasteReleasesReply()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var cancel = new CancellationTokenSource();
        var token = timeout.Token;
        var wire = new QueuedWritePeer { Incoming = "\u001b[5n"u8.ToArray() };
        wire.Resume();
        await using var session = new TerminalSession(wire, ConnectionProfile.CreateTelnet("Cancel", "localhost"), null, 100);
        using var paste = TerminalPaste.Create("paste");
        var commit = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        using var prepared = await session.PreparePasteAsync(paste, 0, 0, token, token, null, commit.Task);
        var pending = prepared.SendAsync(cancel.Token);
        if (!await prepared.PasteReady!.WaitAsync(token)) throw new InvalidOperationException("Paste was not admitted.");
        await session.ProcessOutputAsync(token);
        cancel.Cancel();
        try { if (await pending.WaitAsync(token)) throw new IOException("Cancelled paste reported success."); }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        await wire.Started.Task.WaitAsync(token);
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "B"), token);
        ExpectBytes(wire.Payload.ToArray(), "\u001b[0nB"u8.ToArray());
    }
}
