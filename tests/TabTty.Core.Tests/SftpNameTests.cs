using System.Text;
using TabTty.Core;

internal static class SftpNameTests
{
    // A null column means the name is unrepresentable in that transmit encoding.
    private static readonly (string Name, string Jis, string? Cp932, string? EucJp)[] Names =
    [
        ("あ.txt", "1B244224221B28422E747874", "82A02E747874", "A4A22E747874"),
        ("あ", "1B244224221B2842", "82A0", "A4A2"),
        ("日本語", "1B2442467C4B5C386C1B2842", "93FA967B8CEA", "C6FCCBDCB8EC"),
        ("aあb", "611B244224221B284262", "6182A062", "61A4A262"),
        ("漢字.txt", "1B244234413B7A1B28422E747874", "8ABF8E9A2E747874", "B4C1BBFA2E747874"),
        ("あいう順", "1B24422422242424263D671B2842", "82A082A282A48F87", "A4A2A4A4A4A6BDE7"),
        ("abc.txt", "6162632E747874", "6162632E747874", "6162632E747874"),
        ("ｶﾅ.txt", "B6C52E747874", "B6C52E747874", "8EB68EC52E747874"),
        ("é.txt", "1B2E411B4E692E747874", null, null),
        ("あéあ.txt", "1B244224221B2E411B4E6924221B28422E747874", null, null),
        ("ΐ.txt", "1B2E461B4E402E747874", null, null)
    ];

    internal static async Task RunAsync(int port)
    {
        using var folder = new TemporaryDirectory();
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(20));
        var token = deadline.Token;
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        foreach (string encoding in new[] { "jis", "cp932", "euc-jp", "utf-8" })
        {
            string path = Path.Combine(folder.Path, $"{encoding}.ttty");
            var profile = ConnectionProfile.CreateSsh("File names", "127.0.0.1", "tabtty-sftp", port,
                transmitEncoding: encoding);
            await profile.SaveNewAsync(path, token);
            await using var session = await TerminalSession.ConnectAsync(path, token, interaction);
            using var client = await session.OpenFileTransferAsync(token);
            await CheckFirstRequestIdAsync(client, token);
            CheckNames(client, encoding);
            if (encoding == "jis") await UndecodableEntryKeepsItsWireNameAsync(client, token);
        }
        Console.WriteLine("PASS strict SFTP name and path conversion in JIS, CP932, EUC-JP and UTF-8");
    }

    private static async Task CheckFirstRequestIdAsync(SftpClient client, CancellationToken token)
    {
        try
        {
            await client.RenameAsync([97], [98, 0], false, token);
            throw new InvalidOperationException("Accepted a NUL in the second path.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.InvalidName) { }
        try
        {
            await client.WriteAsync([0], 0, new byte[32769], token);
            throw new InvalidOperationException("Accepted an oversized WRITE.");
        }
        catch (ArgumentOutOfRangeException error) when (error.ParamName == "data") { }

        var first = await client.ResolveAsync("/fixture-request-id"u8.ToArray(), token);
        if (!first.AsSpan().SequenceEqual("/1"u8))
            throw new InvalidOperationException("Rejected or sized requests consumed the first SFTP ID.");
    }

    private static async Task UndecodableEntryKeepsItsWireNameAsync(SftpClient client, CancellationToken token)
    {
        byte[] directory = await client.ResolveAsync("."u8.ToArray(), token);
        byte[] component = "x\u001b("u8.ToArray();
        byte[] path = SftpClient.Child(directory, component);
        byte[] handle = await client.OpenAsync(path, true, token);
        await client.CloseAsync(handle, token);
        var entries = await client.ListAsync(directory, token);
        byte[] listed = entries.Single(entry => entry.Name.AsSpan().SequenceEqual(component)).Name;
        if (client.DisplayPath(listed) != "<bytes:781B28>")
            throw new InvalidOperationException("A partial JIS designation exposed a truncated filename.");
        await client.RemoveAsync(SftpClient.Child(directory, listed), false, token);
        if (await client.StatAsync(path, token) is not null)
            throw new InvalidOperationException("The remote operation did not use the original bytes.");
    }

    private static void CheckNames(SftpClient client, string encoding)
    {
        foreach (var row in Names)
        {
            string? hex = encoding switch
            {
                "jis" => row.Jis,
                "cp932" => row.Cp932,
                "euc-jp" => row.EucJp,
                "utf-8" => Convert.ToHexString(Encoding.UTF8.GetBytes(row.Name)),
                _ => throw new ArgumentOutOfRangeException(nameof(encoding))
            };
            if (hex is null)
            {
                Reject(() => client.EncodeName(row.Name), $"{encoding} name {row.Name}");
                Reject(() => client.EncodePath("dir/" + row.Name), $"{encoding} path containing {row.Name}");
                continue;
            }

            byte[] wire = Convert.FromHexString(hex);
            if (client.DecodeName(wire) != row.Name || client.DisplayName(wire) != row.Name)
                throw new InvalidOperationException($"The {encoding} listing name {hex} did not display as {row.Name}.");
            if (!client.EncodeName(row.Name).AsSpan().SequenceEqual(wire))
                throw new InvalidOperationException($"The {encoding} name {row.Name} did not round-trip to {hex}.");
            byte[] path = [.. "dir/"u8, .. wire, (byte)'/', .. wire];
            string typed = $"dir/{row.Name}/{row.Name}";
            if (client.DisplayPath(path) != typed || !client.EncodePath(typed).AsSpan().SequenceEqual(path))
                throw new InvalidOperationException($"The {encoding} path {typed} lost a component boundary.");
        }

        foreach (string invalid in new[] { "", ".", "..", "x\0y", "x/y" })
            Reject(() => client.EncodeName(invalid), $"{encoding} invalid child");

        if (encoding == "jis") CheckJis(client);
        else if (client.DecodeName("\u001b(B"u8) != "\u001b(B")
            throw new InvalidOperationException($"{encoding} discarded a literal escape in a name.");
        if (encoding == "utf-8" && client.DecodeName("\ufeffx"u8) != "\ufeffx")
            throw new InvalidOperationException("SFTP stripped a leading UTF-8 signature.");
    }

    private static void CheckJis(SftpClient client)
    {
        // The first component ends in the Japanese repertoire. The next starts in ASCII.
        if (client.DisplayPath([0x1b, 0x24, 0x42, 0x24, 0x22, (byte)'/', (byte)'A', (byte)'B']) != "あ/AB")
            throw new InvalidOperationException("A JIS designation leaked into the next remote component.");
        byte[] literal = "\u001b(0q"u8.ToArray();
        if (client.DecodeName(literal) != "\u001b(0q" || client.DisplayName(literal) != "<U+001B>(0q" ||
            client.DecodeName([14, 0x71, 15]) != "\u000eq\u000f")
            throw new InvalidOperationException("SFTP interpreted a terminal escape or kana shift in a JIS name.");

        foreach (string hex in new[] { "1B", "1B28", "1B244224", "FF" })
        {
            byte[] bad = Convert.FromHexString(hex);
            Reject(() => client.DecodeName(bad), $"malformed JIS {hex}");
            Reject(() => client.DisplayName(bad), $"malformed JIS label {hex}");
            if (client.DisplayPath([.. bad, (byte)'/', (byte)'q']) != $"<bytes:{hex}>/q")
                throw new InvalidOperationException($"The remote byte label changed for {hex}.");
        }
        Reject(() => client.EncodeName("\u001b(B"), "non-round-tripping JIS designation");
        // JIS X 0208 encodes く as 24 2F, which contains an SFTP separator.
        Reject(() => client.EncodeName("く"), "JIS child containing a separator byte");
        Reject(() => client.EncodePath("dir/く"), "JIS path component containing a separator byte");
    }

    private static void Reject(Action action, string description)
    {
        try { action(); }
        catch (SftpException error) when (error.Failure == SftpFailure.InvalidName) { return; }
        throw new InvalidOperationException($"SFTP accepted {description}.");
    }
}
