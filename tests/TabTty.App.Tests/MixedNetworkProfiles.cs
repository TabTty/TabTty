using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Net;
using System.Net.Sockets;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task CheckMixedNetworkProfiles(App app, string directory, int sshPort)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(60));
        var token = deadline.Token;
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        string telnetPath = Path.Combine(directory, "telnet.ttty");
        string sshPath = Path.Combine(directory, "ssh.ttty");
        await app.SaveSettingsAsync(app.SettingsRevision, new(AutoClose: false, LogDirectory: Path.Combine(directory, "Logs")));
        await ConnectionProfile.CreateTelnet("Telnet", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
            recordRaw: true, recordText: true, recordTerminal: true).SaveNewAsync(telnetPath, token);
        await ConnectionProfile.CreateSsh("SSH", "127.0.0.1", "tabtty-sftp", sshPort,
            recordRaw: true, recordText: true, recordTerminal: true).SaveNewAsync(sshPath, token);
        string serialPath = Path.Combine(directory, "serial.ttty");
        await ConnectionProfile.CreateSerial("Serial", new("COM1"), recordRaw: true, recordText: true,
            recordTerminal: true).SaveNewAsync(serialPath, token);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        long receiveBefore = ApplicationResources.Receive.Used;
        long logsBefore = ApplicationResources.LogPayload.Used;
        var window = new MainWindow(app) { ShowActivated = false, ShowInTaskbar = false };
        var telnet = new TerminalTab(telnetPath);
        var ssh = new TerminalTab(sshPath, interaction);
        window.AddTerminalTab(telnet);
        window.AddTerminalTab(ssh);
        window.Show();
        telnet.Start();
        ssh.Start();
        try
        {
            using var first = await listener.AcceptTcpClientAsync(token);
            var wire = first.GetStream();
            await wire.ReadExactlyAsync(new byte[15], token);
            while (telnet.InputSession is null || !ssh.CanTransfer) await Task.Delay(10, token);
            var shell = ssh.InputSession!;
            using var transfer = await shell.OpenFileTransferAsync(token);
            var filename = transfer.EncodePath("/home/mixed-test.bin");
            byte[] data = Enumerable.Range(0, 8192).Select(i => (byte)(i * 19)).ToArray();
            var upload = await transfer.OpenAsync(filename, true, token);
            await transfer.WriteAsync(upload, 0, data.AsMemory(0, 4096), token);
            var simulatedSerial = ExerciseSerialDuringTransferAsync(serialPath, token);
            await shell.DeliverInputAsync(new(TerminalInputKind.Text, "shell alive"), token);
            await telnet.InputSession.SetLocalEchoAsync("off", token);
            await telnet.InputSession.DeliverInputAsync(new(TerminalInputKind.Text, "from telnet"), token);
            byte[] incoming = new byte[11];
            await wire.ReadExactlyAsync(incoming, token);
            if (!incoming.AsSpan().SequenceEqual("from telnet"u8))
                throw new InvalidDataException("Manual Telnet input changed during an SSH transfer.");
            await wire.WriteAsync("first interval"u8.ToArray(), token);
            first.Client.Shutdown(SocketShutdown.Send);
            await telnet.Completion.WaitAsync(token);
            var retained = telnet.AiSession ?? throw new InvalidDataException("The closed Telnet tab lost retained history.");
            var finalScreen = await retained.GetOutputAsync(token);
            if (!finalScreen.Contains("first interval"))
                throw new InvalidDataException($"Unexpected retained Telnet screen: {string.Join(" / ", finalScreen)}");
            telnet.Start();
            using var second = await listener.AcceptTcpClientAsync(token);
            await second.GetStream().ReadExactlyAsync(new byte[15], token);
            await second.GetStream().WriteAsync("second interval"u8.ToArray(), token);
            await simulatedSerial;
            await transfer.WriteAsync(upload, 4096, data.AsMemory(4096), token);
            await transfer.CloseAsync(upload, token);
            var download = await transfer.OpenAsync(filename, false, token);
            using var copy = new MemoryStream();
            while (await transfer.ReadAsync(download, copy.Length, data.Length, token) is { } part)
                await copy.WriteAsync(part, token);
            await transfer.CloseAsync(download, token);
            if (!copy.ToArray().AsSpan().SequenceEqual(data))
                throw new InvalidDataException("SFTP file contents changed across Telnet reconnect.");
            second.Client.Shutdown(SocketShutdown.Send);
            await telnet.Completion.WaitAsync(token);
            while (!(await shell.GetOutputAsync(token)).Contains("shell alive")) await Task.Delay(10, token);
            ssh.Disconnect();
            await ssh.Completion.WaitAsync(token);
            var files = Directory.GetFiles(directory, "*.raw.tttylog", SearchOption.AllDirectories);
            var logs = files.Select(File.ReadAllBytes).ToArray();
            if (logs.Length != 4 || !logs.Any(b => b.AsSpan().SequenceEqual("serial interval"u8)) ||
                !logs.Any(b => b.AsSpan().SequenceEqual("shell alive"u8)) ||
                !logs.Any(b => b.AsSpan().SequenceEqual("first interval"u8)) ||
                !logs.Any(b => b.AsSpan().SequenceEqual("second interval"u8)))
                throw new InvalidDataException("The mixed sessions did not preserve their separate Raw recordings.");
            foreach (string pattern in new[] { "*.log", "*.term.tttylog" })
                if (Directory.GetFiles(directory, pattern, SearchOption.AllDirectories).Length != 4)
                    throw new InvalidDataException($"Expected four finalized {pattern} files.");
            window.Close();
            while (window.IsVisible || telnet.AiSession is not null || ssh.AiSession is not null)
                await Task.Delay(10, token);
            if (ApplicationResources.Receive.Used != receiveBefore || ApplicationResources.LogPayload.Used != logsBefore)
                throw new InvalidDataException("Closing the mixed tabs retained receive or recording capacity.");
        }
        finally
        {
            telnet.Disconnect();
            ssh.Disconnect();
            await Task.WhenAll(telnet.Completion, ssh.Completion).WaitAsync(TimeSpan.FromSeconds(10));
            if (!window.IsClosing) window.Close();
        }
    }

    // Exercise native serial writes while the SFTP handle is open. Feed incoming
    // bytes at the payload boundary because a named pipe has no COM line status.
    private static async Task ExerciseSerialDuringTransferAsync(string path, CancellationToken token)
    {
        var profile = await ConnectionProfile.LoadAsync(path, token);
        string name = $"TabTty-mixed-{Guid.NewGuid():N}";
        using var peer = new NamedPipeServerStream(name, PipeDirection.In, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous);
        var connected = peer.WaitForConnectionAsync(token);
        using var handle = OpenSerialTestPipe(@"\\.\pipe\" + name, 0x40000000, 0, 0, 3, 0x40000000, 0);
        if (handle.IsInvalid) throw new System.ComponentModel.Win32Exception(Marshal.GetLastPInvokeError());
        await connected;
        using var wire = new NativeSerialSessionWire(handle, profile.Serial);
        var session = new TerminalSession(wire, profile, SessionRecording.Open(path, profile, token: token), 100);
        try
        {
            await using (session)
            {
                byte[] sent = new byte[11];
                var received = peer.ReadExactlyAsync(sent, token);
                await session.DeliverInputAsync(new(TerminalInputKind.Text, "from serial"), token);
                await received;
                if (!sent.AsSpan().SequenceEqual("from serial"u8))
                    throw new InvalidDataException("Serial input changed during the SSH transfer.");
                await session.ProcessPayloadAsync(TerminalReceiveSource.Data, "serial interval"u8.ToArray(), token);
                session.Disconnect();
            }
            if (!(await session.GetOutputAsync(token)).Contains("serial interval"))
                throw new InvalidDataException("The closed serial session lost its output.");
        }
        finally { await session.ReleaseRetainedOutputAsync(); }
    }
}
