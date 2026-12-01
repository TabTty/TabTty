using System.IO;
using System.Text;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task CheckListedWindowsFolderIdentityAsync(string root)
    {
        var parent = new TransferPath(Directory.CreateDirectory(Path.Combine(root, "listed-folder-identity")).FullName);
        string target = Directory.CreateDirectory(Path.Combine(parent.Local!, "target")).FullName;
        var io = new TransferFiles(null!, TimeSpan.FromSeconds(5));
        TransferPath selected = (await io.ListAsync(parent, CancellationToken.None)).Single().Path;
        if (selected.DirectoryIdentity is null) throw new InvalidOperationException("A listed folder did not retain its identity.");
        Directory.Move(target, Path.Combine(parent.Local!, "original"));
        Directory.CreateDirectory(target);
        try
        {
            await io.GetDestinationNameComparerAsync(selected, CancellationToken.None);
            throw new InvalidOperationException("A listed folder's replacement was accepted as the selected destination.");
        }
        catch (SftpException error) when (error.ObservedPathChange == PathChange.Replaced) { }
    }

    private static async Task CheckExistingDestinationAliasesAsync(bool folders, bool mixed = false)
    {
        var source = new TransferPath("/in"u8.ToArray());
        var target = new TransferPath("out");
        string longLabel = folders ? "ExampleLongFolder" : "ExampleLongFileName.txt";
        string shortLabel = folders ? "EXAMPL~1" : "EXAMPL~1.TXT";
        var longName = RemoteChild(source, longLabel);
        var shortName = RemoteChild(source, shortLabel);
        var normal = RemoteChild(source, "normal.txt");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var directory = ControlledFiles.Directory with { Modified = file.Modified };
        var longSource = folders || mixed ? directory : file;
        var shortSource = folders ? directory : file;
        var localAlias = shortSource with { LocalIdentity = (1, Guid.NewGuid()) };
        var localFile = file with { LocalIdentity = (1, Guid.NewGuid()) };
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
        };
        io.Inspect = path => path.SamePath(longName) ? longSource : path.SamePath(shortName) ? shortSource :
            path.SamePath(normal) ? file :
            path.Local == $"out/{longLabel}" || path.Local == $"out/{shortLabel}" ? localAlias :
            path.Local?.EndsWith(".part", StringComparison.Ordinal) == true ||
            io.CommitCount != 0 && path.Local == "out/normal.txt" ? localFile : null;
        var operations = new FileOperations(io, new(), CancellationToken.None);
        var capture = operations.CaptureClipboardAsync([new(longName, longLabel, longLabel, longSource),
            new(shortName, shortLabel, shortLabel, shortSource), new(normal, "normal.txt", "normal.txt", file)], CancellationToken.None);
        ClipboardEntry[] retained = [];
        int warnings = 0;
        await operations.Paste(capture, target, true, false, " Copy", _ =>
        {
            warnings++;
            return ValueTask.FromResult(TransferChoice.Overwrite);
        }, entries => retained = entries)!;
        if (warnings != 0 || !io.Removed.SequenceEqual(["/in/normal.txt"]) ||
            !retained.Select(entry => entry.Item.Name).SequenceEqual([longLabel, shortLabel]) ||
            operations.Results.Count(row => row.Reason == "TransferCollision") != 2)
            throw new InvalidOperationException("Two names for one existing destination were allowed to write.");
    }

    private static async Task CheckUnlistedSourceReservesLocalAliasAsync()
    {
        var source = new TransferPath("/in"u8.ToArray());
        var target = new TransferPath("out");
        var longName = RemoteChild(source, "ExampleLongFolder");
        var shortName = RemoteChild(source, "EXAMPL~1");
        var child = RemoteChild(shortName, "child");
        var normal = RemoteChild(source, "normal.txt");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var folder = ControlledFiles.Directory with { Modified = file.Modified };
        var localAlias = folder with { LocalIdentity = (1, Guid.NewGuid()) };
        var stagedFile = file with { LocalIdentity = (1, Guid.NewGuid()) };
        bool available = false;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
            Inspect = path => path.SamePath(longName) || path.SamePath(shortName) ? folder :
                path.SamePath(child) || path.SamePath(normal) ? file :
                path.Local is ("out/ExampleLongFolder" or "out/EXAMPL~1") ? localAlias :
                path.Local?.EndsWith(".part", StringComparison.Ordinal) == true ? stagedFile : null,
            ListOverride = (path, _) => path.SamePath(longName) ? throw new SftpException(SftpFailure.Permission) :
                Task.FromResult<TransferItem[]>(path.SamePath(shortName) ? [new(child, "child", "child", file)] : []),
        };
        io.CaseSensitivity = (path, _) => !available && path.SamePath(target)
            ? throw SftpException.PathChangeAt(target, PathChange.Missing, SftpFailure.Missing) : Task.FromResult(false);
        TransferItem[] selected = [new(longName, "ExampleLongFolder", "ExampleLongFolder", folder),
            new(shortName, "EXAMPL~1", "EXAMPL~1", folder), new(normal, "normal.txt", "normal.txt", file)];
        int prompts = 0;
        ValueTask<TransferChoice> Approve(TransferQuestion _) { prompts++; return ValueTask.FromResult(TransferChoice.Overwrite); }
        foreach (bool retry in new[] { false, true })
        {
            io.Staged.Clear();
            available = !retry;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy(selected, target, Approve)!;
            if (retry)
            {
                available = true;
                await operations.Retry(Approve)!;
            }
            if (prompts != 0 || operations.CanRetry || !io.Staged.SequenceEqual(["/in/normal.txt"]) ||
                !operations.Results.Any(row => row is { Path: "out/EXAMPL~1", Reason: "TransferCollision" }))
                throw new InvalidOperationException(
                    $"An unavailable long-name source did not reserve its destination against an alias. Retry: {retry}. " +
                    $"Prompts: {prompts}. Staged: {string.Join(", ", io.Staged)}. " +
                    $"Results: {string.Join(", ", operations.Results.Select(row => $"{row.Path}={row.Reason}"))}.");
        }
    }

    private static async Task CheckRetryDestinationNameCollisionAsync(bool folders = false)
    {
        var source = new TransferPath("/in"u8.ToArray());
        var target = new TransferPath("out");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var directory = ControlledFiles.Directory with { Modified = file.Modified };
        string[] names = folders ? ["Exam", "EXAM", "normal.txt"] : ["Example.txt", "EXAMPLE.TXT", "normal.txt"];
        var selected = names.Select(name => new TransferItem(RemoteChild(source, name), name, name,
            folders && name != "normal.txt" ? directory : file)).ToArray();
        bool targetPresent = false;
        int childListings = 0;
        var io = new ControlledFiles
        {
            Inspect = path => selected.FirstOrDefault(item => item.Path.SamePath(path))?.Attributes,
            CaseSensitivity = (_, _) => targetPresent ? Task.FromResult(false) :
                throw SftpException.PathChangeAt(target, PathChange.Missing, SftpFailure.Missing),
            ListOverride = (path, _) =>
            {
                if (folders && selected.Take(2).Any(item => item.Path.SamePath(path)))
                {
                    childListings++;
                    throw new SftpException(SftpFailure.Permission);
                }
                return Task.FromResult<TransferItem[]>([]);
            },
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        await operations.Copy(selected, target, Approve)!;
        if (!operations.CanRetry || io.Staged.Count != 0)
            throw new InvalidOperationException("A missing destination should have stopped the first copy.");
        targetPresent = true;
        await operations.Retry(Approve)!;
        if (childListings != 0 || !io.Staged.SequenceEqual(["/in/normal.txt"]) || io.CommitCount != 1 || operations.CanRetry ||
            operations.Results.Count(row => row.Reason == "TransferCollision") != 2)
            throw new InvalidOperationException(
                $"Retry did not isolate the colliding names. Staged: {string.Join(", ", io.Staged)}. " +
                $"Results: {string.Join(", ", operations.Results.Select(row => row.Reason))}.");
    }

    private static async Task CheckBlockedNameCheckKeepsChildEvidenceAsync(bool removed, bool nested = false)
    {
        var source = new TransferPath("/in"u8.ToArray());
        var target = new TransferPath("out");
        var folder = RemoteChild(source, "folder");
        var extra = RemoteChild(source, "extra");
        var middle = nested ? RemoteChild(folder, "middle") : folder;
        var child = RemoteChild(middle, "child");
        var directory = ControlledFiles.Directory;
        var file = ControlledFiles.File with { Size = null };
        int attempt = 0;
        int finalAttempt = nested ? 3 : 2;
        var io = new ControlledFiles
        {
            StageBytes = nested ? 100 : 60,
            EnforceStagedLength = true,
            Inspect = path => path.SamePath(folder) || path.SamePath(middle) || path.SamePath(extra) ? directory :
                path.SamePath(child) && !(removed && attempt == finalAttempt)
                    ? attempt == 0 ? throw new SftpException(SftpFailure.Permission) : file : null,
            ListOverride = (path, _) =>
            {
                if (nested && path.SamePath(middle) && attempt == 2) throw new SftpException(SftpFailure.Permission);
                return Task.FromResult<TransferItem[]>(path.SamePath(middle) && !(removed && attempt == finalAttempt)
                    ? [new(child, "child", "child", attempt == 0 ? file with { Size = 100 } : file)]
                    : nested && path.SamePath(folder) ? [new(middle, "middle", "middle", directory)] : []);
            },
            CreateFolder = (_, _) => attempt == 0 ? throw new SftpException(SftpFailure.Permission) : Task.CompletedTask,
            CaseSensitivity = (path, _) => attempt == 1 && path.SamePath(target)
                ? throw SftpException.PathChangeAt(target, PathChange.Missing, SftpFailure.Missing) : Task.FromResult(false),
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        await operations.Copy([new(folder, "folder", "folder", directory), new(extra, "extra", "extra", directory)], target, Approve)!;
        attempt = 1;
        await operations.Retry(Approve)!;
        attempt = 2;
        await operations.Retry(Approve)!;
        if (nested)
        {
            attempt = 3;
            await operations.Retry(Approve)!;
        }
        string childPath = nested ? "out/folder/middle/child" : "out/folder/child";
        bool complete = nested && !removed;
        string expected = removed ? "SftpMissing" : complete ? "TransferDone" : "SftpSourceChanged";
        if ((!removed && io.SizeBeforeStage != (null, 100L)) || io.CommitCount != (complete ? 1 : 0) ||
            operations.CanRetry == complete || operations.Results.Where(row => row.Path == childPath).ToArray() is not [{ } outcome] ||
            outcome.Reason != expected)
            throw new InvalidOperationException("A blocked retry preflight lost the covered child's failure or known size.");
    }

    private static async Task CheckBatchDoesNotReplaceItsOwnPublicationAsync()
    {
        var source = new TransferPath("/in"u8.ToArray());
        var target = new TransferPath("out");
        var first = RemoteChild(source, "original.txt");
        var second = RemoteChild(source, "alias.txt");
        var remoteFile = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var localFile = remoteFile with { LocalIdentity = (1, Guid.NewGuid()) };
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
        };
        io.Inspect = path => path.Remote is not null ? remoteFile :
            path.Local!.EndsWith(".part", StringComparison.Ordinal) ||
            io.CommitCount != 0 && path.Local is ("out/original.txt" or "out/alias.txt") ? localFile : null;
        int prompts = 0;
        var operations = new FileOperations(io, new(), CancellationToken.None);
        await operations.Move([new(first, "original.txt", "original.txt", remoteFile),
            new(second, "alias.txt", "alias.txt", remoteFile)], target, _ =>
            {
                prompts++;
                return ValueTask.FromResult(TransferChoice.Overwrite);
            })!;
        if (prompts != 0 || io.CommitCount != 1 || !io.Removed.SequenceEqual(["/in/original.txt"]) ||
            !operations.Results.Any(row => row is { Path: "out/alias.txt", Reason: "SftpCannotReplace" }))
            throw new InvalidOperationException("A batch offered to overwrite its own publication through another name.");
    }

    private static async Task CheckMovedFolderAfterDestinationLossAsync()
    {
        foreach (PathChange change in new[] { PathChange.None, PathChange.Missing, PathChange.Replaced })
        {
            var source = new TransferPath("local/in");
            var target = new TransferPath("/out"u8.ToArray());
            var io = new ControlledFiles { SupportsHistory = true, ChildOverride = Child };
            var file = io.Child(source, "a");
            var folder = io.Child(source, "b");
            var targetFile = io.Child(target, "a");
            var targetFolder = io.Child(target, "b");
            var time = DateTimeOffset.FromUnixTimeSeconds(901);
            var remoteFile = ControlledFiles.File with { Modified = time };
            var remoteFolder = ControlledFiles.Directory with { Modified = time };
            var localFile = remoteFile with { LocalIdentity = (1, Guid.NewGuid()) };
            var localFolder = remoteFolder with { LocalIdentity = (1, Guid.NewGuid()) };
            bool observed = false;
            int folderCreations = 0;
            int publications = 0;
            io.Inspect = path => path.SamePath(file) ? localFile : path.SamePath(folder) ? localFolder :
                path.SamePath(targetFile) ? remoteFile with { Kind = TransferKind.Unknown } :
                path.SamePath(targetFolder) && folderCreations != 0 ? remoteFolder :
                io.Display(path).EndsWith(".part", StringComparison.Ordinal) ? remoteFile : null;
            io.ListOverride = (path, _) =>
            {
                if (!path.SamePath(target)) return Task.FromResult<TransferItem[]>([]);
                if (!observed && change != PathChange.None)
                {
                    observed = true;
                    throw SftpException.PathChangeAt(target, change);
                }
                return Task.FromResult<TransferItem[]>(io.StagedPath is { } stage
                    ? [new(targetFile, "a", "a", remoteFile), new(stage, "part", "part", remoteFile)]
                    : [new(targetFile, "a", "a", remoteFile)]);
            };
            io.CreateFolder = (_, _) => { folderCreations++; return Task.CompletedTask; };
            io.RenameOverride = (_, _, _) => { publications++; return Task.CompletedTask; };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Move([new(file, "a", "a", localFile), new(folder, "b", "b", localFolder)], target,
                _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            if (change == PathChange.None)
            {
                if (folderCreations != 1 || publications != 1 || io.Removed.Count != 2)
                    throw new InvalidOperationException("The stable destination did not allow both moves.");
            }
            else if (!observed || folderCreations != 0 || publications != 0 || io.Removed.Count != 0 ||
                operations.Results.Count(row => row is { Path: "local/in/b", Reason: "TransferMoveSourceRetained" }) != 1)
                throw new InvalidOperationException("A move continued after the destination directory changed.");
        }

        foreach (int changedListing in new[] { 2, 3 })
        foreach (bool replaced in new[] { false, true })
        {
            var source = new TransferPath("local/in");
            var target = new TransferPath("/out"u8.ToArray());
            var io = new ControlledFiles { SupportsHistory = true, ChildOverride = Child };
            var a = io.Child(source, "a");
            var b = io.Child(source, "b");
            var targetA = io.Child(target, "a");
            var targetB = io.Child(target, "b");
            var remoteFile = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
            var remoteFolder = ControlledFiles.Directory with { Modified = remoteFile.Modified };
            var localFile = remoteFile with { LocalIdentity = (1, Guid.NewGuid()) };
            var localFolder = remoteFolder with { LocalIdentity = (1, Guid.NewGuid()) };
            int listings = 0;
            io.Inspect = path => path.SamePath(a) ? localFolder : path.SamePath(b) ? localFile :
                path.SamePath(targetA) ? remoteFolder : path.SamePath(targetB) ? remoteFile with { Modified = null } :
                io.Display(path).EndsWith(".part", StringComparison.Ordinal) ? remoteFile : null;
            io.ListOverride = (path, _) =>
            {
                if (!path.SamePath(target)) return Task.FromResult<TransferItem[]>([]);
                var listed = new List<TransferItem> { new(targetB, "b", "b", remoteFile) };
                if (io.StagedPath is { } stage) listed.Add(new(stage, "part", "part", remoteFile));
                bool changed = ++listings == changedListing;
                if (!changed || replaced) listed.Add(new(targetA, "a", "a", changed ? remoteFile : remoteFolder));
                return Task.FromResult(listed.ToArray());
            };
            io.RenameOverride = (_, _, _) => Task.CompletedTask;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Move([new(b, "b", "b", localFile), new(a, "a", "a", localFolder)], target,
                _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            if (listings < changedListing || !io.Removed.SequenceEqual(["local/in/b"]) ||
                operations.Results.Count(row => row is { Path: "local/in/a", Reason: "TransferMoveSourceRetained" }) != 1)
                throw new InvalidOperationException("A destination change during overwrite or commit was lost.");
        }

        static TransferPath Child(TransferPath parent, string name) => parent.Local is { } local
            ? new(local + "/" + name) { ParentPath = parent } : RemoteChild(parent, name);
    }

    private static async Task CheckSameSideOperationsAfterDirectoryLossAsync()
    {
        var source = new TransferPath("/in"u8.ToArray());
        var target = new TransferPath("/out"u8.ToArray());
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var items = new TransferItem[] { new(RemoteChild(source, "a"), "a", "a", file), new(RemoteChild(source, "b"), "b", "b", file) };
        foreach (string scenario in new[]
            { "stable", "admission-cancel", "admission-timeout", "admission-disconnect", "before-rename", "rename-cancel",
                "rename-unknown", "after-rename", "source-retarget", "same-selected-retarget", "name-timeout",
                "history-permission", "history-timeout", "history-cancel", "duplicate-parent", "duplicate-permission",
                "duplicate-retarget" })
        {
            var published = new List<TransferPath>();
            int renames = 0;
            int sourceResolutions = 0;
            bool observed = false;
            bool duplicate = scenario.StartsWith("duplicate", StringComparison.Ordinal);
            (int ChangedOn, TransferPath? Reply, int TotalCalls, string? Path, string? Reason, int Rows) resolution = scenario switch
            {
                "source-retarget" => (2, new TransferPath("/other"u8.ToArray()), 2, null, "SftpSourceChanged", 2),
                "same-selected-retarget" => (1, target, 2, "/in", "SftpDestinationChanged", 1),
                "duplicate-retarget" => (3, new TransferPath("/other"u8.ToArray()), 3, "/in", "SftpDestinationChanged", 1),
                _ => default,
            };
            string? admissionFailure = scenario switch
            {
                "admission-cancel" => "TransferCancelled",
                "admission-timeout" => "SftpTimeout",
                "admission-disconnect" => "SftpDisconnected",
                _ => null,
            };
            var io = new ControlledFiles
            {
                ChildOverride = RemoteChild,
                SupportsHistory = true,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                DirectoryResolution = path =>
                {
                    if (!path.SamePath(source)) return path;
                    return ++sourceResolutions == resolution.ChangedOn ? resolution.Reply! : path;
                },
                CaseSensitivity = (_, _) => scenario == "name-timeout"
                    ? Task.FromException<bool>(new SftpException(SftpFailure.Timeout)) : Task.FromResult(true),
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            bool pasting = false;
            io.Inspect = path =>
            {
                if (admissionFailure is not null && pasting && !observed && path.SamePath(items[0].Path))
                {
                    observed = true;
                    if (scenario == "admission-timeout") throw new SftpException(SftpFailure.Timeout);
                    if (scenario == "admission-disconnect") throw new SftpException(SftpFailure.Disconnected);
                    operations.Cancel();
                    throw new OperationCanceledException();
                }
                if (!observed && (scenario is ("after-rename" or "history-permission" or "history-timeout" or "history-cancel") && published.Any(path.SamePath) ||
                    scenario is ("duplicate-parent" or "duplicate-permission") && path.SamePath(RemoteChild(source, "a Copy"))))
                {
                    observed = true;
                    throw scenario switch
                    {
                        "duplicate-permission" or "history-permission" => new SftpException(SftpFailure.Permission),
                        "history-timeout" => new SftpException(SftpFailure.Timeout),
                        "history-cancel" => new OperationCanceledException(),
                        _ => SftpException.PathChangeAt(duplicate ? source : target, PathChange.Missing),
                    };
                }
                if (items.Any(item => path.SamePath(item.Path)) || published.Any(path.SamePath) ||
                    io.Display(path).EndsWith(".part", StringComparison.Ordinal)) return file;
                return null;
            };
            io.RenameOverride = (_, to, token) =>
            {
                if (scenario == "rename-cancel" && published.Count != 0)
                {
                    operations.Cancel();
                    token.ThrowIfCancellationRequested();
                }
                renames++;
                if (scenario == "rename-unknown")
                    throw new SftpException(SftpFailure.UnknownOutcome);
                if (scenario == "before-rename")
                    throw SftpException.PathChangeAt(target, PathChange.Missing);
                published.Add(to);
                return Task.CompletedTask;
            };
            var capture = Task.FromResult(await operations.CaptureClipboardAsync(items, CancellationToken.None));
            pasting = true;
            TransferPath destination = duplicate || scenario == "same-selected-retarget" ? source : target;
            string status = await operations.Paste(capture, destination, !duplicate, true, " Copy",
                _ => ValueTask.FromResult(TransferChoice.Overwrite), _ => { })!;
            int expectedRequests = resolution.ChangedOn != 0 ? 0 : scenario switch
            {
                "stable" or "history-permission" => 2,
                "duplicate-parent" or "admission-cancel" or "admission-timeout" or "admission-disconnect" => 0,
                "name-timeout" => 0,
                _ => 1,
            };
            int expectedSuccesses = scenario is "before-rename" or "rename-unknown" ? 0 : expectedRequests;
            if (renames != expectedRequests || published.Count != expectedSuccesses ||
                operations.Results.Count(row => row.Reason == "TransferDone") != expectedSuccesses ||
                scenario == "before-rename" &&
                    (operations.Results.Count(row => row is { Path: "/out", Reason: "SftpDestinationChanged" }) != 1 ||
                     operations.Results.Count(row => row is { Path: "/in/b", Reason: "TransferUnfinished" }) != 1 ||
                     operations.Results.Any(row => row.Reason == "SftpSourceChanged")) ||
                scenario == "rename-cancel" && (status != "TransferCancelled" ||
                    operations.Results.Count(row => row is { Path: "/in/b", Reason: "TransferUnfinished" }) != 1) ||
                resolution.ChangedOn != 0 && (sourceResolutions != resolution.TotalCalls || io.Staged.Count != 0 ||
                    operations.Results.Count(row => row.Reason == resolution.Reason &&
                        (resolution.Path is null || row.Path == resolution.Path)) != resolution.Rows) ||
                scenario == "name-timeout" && (status != "SftpTimeout" ||
                    operations.Results.Count(row => row.Reason == "SftpTimeout") != 2 ||
                    operations.Results.Any(row => row.Reason == "TransferUnfinished")) ||
                scenario == "rename-unknown" && (status != "SftpUnknownOutcome" ||
                    operations.Results.Count(row => row is { Path: "/in/a", Reason: "SftpUnknownOutcome" }) != 1 ||
                    operations.Results.Count(row => row is { Path: "/in/b", Reason: "TransferUnfinished" }) != 1) ||
                admissionFailure is not null && (!observed || status != admissionFailure ||
                    operations.Results.Count(row => row is { Path: "/in/b", Reason: "TransferUnfinished" }) != 1 ||
                    operations.Results.Count(row => scenario == "admission-cancel"
                        ? row is { Path: "/in/a", Reason: "TransferUnfinished" }
                        : row.Path == "a" && row.Reason == admissionFailure) != 1) ||
                scenario == "after-rename" &&
                    (operations.Results.Count(row => row.Path is "a" or "/out/a") != 1 ||
                     operations.Results.Count(row => row is { Path: "/in/b", Reason: "TransferUnfinished" }) != 1) ||
                scenario is ("history-permission" or "history-timeout" or "history-cancel") && (!observed ||
                    operations.Results.Count(row => row.Path == "/out/a") != 1 ||
                    operations.Results.Count(row => row.Reason == "TransferHistoryUnavailable") != 1 ||
                    operations.Results.Count(row => row is { Path: "/in/b", Reason: "TransferUnfinished" }) !=
                        (scenario == "history-permission" ? 0 : 1)) ||
                scenario == "duplicate-permission" && !operations.Results.Any(row => row is { Path: "a", Reason: "SftpPermission" }))
                throw new InvalidOperationException($"Unexpected same-side mutation or result after {scenario}.");
        }
    }

    private static async Task CheckChildrenOfBlockedFolderRetryAsync()
    {
        await CheckBlockedFolderRetryAsync(loseDestination: false);
        await CheckBlockedFolderRetryAsync(loseDestination: true);
        await CheckBlockedFolderRetryAsync(loseDestination: true, whileComparingNames: true);
        await CheckBlockedFolderRetryAsync(loseDestination: true, whileComparingNames: true, nested: true);
        await CheckBlockedFolderRetryAsync(loseDestination: true, whileComparingNames: true, nested: true, onlyChild: true);
    }

    private static async Task CheckBlockedFolderRetryAsync(bool loseDestination, bool whileComparingNames = false,
        bool nested = false, bool onlyChild = false)
    {
        var source = new TransferPath("/in"u8.ToArray());
        var target = new TransferPath("out");
        var a = RemoteChild(source, "a");
        var b = RemoteChild(source, "b");
        var subfolder = RemoteChild(a, "new");
        var child = RemoteChild(subfolder, "file");
        var discoveredOnly = RemoteChild(b, "listed");
        var deep = RemoteChild(discoveredOnly, "deep");
        var sibling = RemoteChild(b, "ok");
        var done = new TransferPath("/other/ok"u8.ToArray());
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var directory = ControlledFiles.Directory with { Modified = file.Modified };
        var created = new HashSet<string>(StringComparer.Ordinal);
        int phase = 0;
        int discovered = 0;
        var io = new ControlledFiles();
        io.Inspect = path =>
        {
            if (phase == 1 && loseDestination && !whileComparingNames && path.Local == "out/b")
                throw SftpException.PathChangeAt(target, PathChange.Missing, SftpFailure.Missing);
            if (path.SamePath(a) || path.SamePath(b) || path.SamePath(subfolder) || nested && path.SamePath(discoveredOnly) ||
                created.Contains(io.Display(path)))
                return directory;
            return path.SamePath(child) || path.SamePath(done) || path.SamePath(sibling) ? file : null;
        };
        io.ListOverride = (path, _) =>
        {
            if (phase != 0 && path.SamePath(a))
            {
                discovered++;
                return Task.FromResult<TransferItem[]>([new(subfolder, "new", "new", directory)]);
            }
            if (phase == 1 && !loseDestination && path.SamePath(b))
                throw SftpException.PathChangeAt(source, PathChange.Missing, SftpFailure.Missing);
            if (phase == 1 && whileComparingNames && path.SamePath(b))
                return Task.FromResult<TransferItem[]>(onlyChild
                    ? [new(discoveredOnly, "listed", "listed", directory), new(sibling, "ok", "ok", file)]
                    : [new(discoveredOnly, "listed", "listed", nested ? directory : file)]);
            if (phase == 1 && nested && path.SamePath(discoveredOnly))
                return Task.FromResult<TransferItem[]>([new(deep, "deep", "deep", file)]);
            return Task.FromResult<TransferItem[]>(path.SamePath(subfolder) ? [new(child, "file", "file", file)] : []);
        };
        io.CaseSensitivity = (folder, _) => phase == 1 && whileComparingNames && folder.Local == (nested ? "out/b/listed" : "out/b")
            ? throw (onlyChild ? SftpException.PathChangeAt(folder, PathChange.Replaced, SftpFailure.InvalidName) :
                SftpException.PathChangeAt(target, PathChange.Missing, SftpFailure.Missing))
            : Task.FromResult(true);
        io.CreateFolder = (path, _) =>
        {
            if (phase == 0) throw new SftpException(SftpFailure.Permission);
            created.Add(io.Display(path));
            return Task.CompletedTask;
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        await operations.Copy([new(done, "ok", "ok", file), new(a, "a", "a", directory), new(b, "b", "b", directory)], target, Approve)!;
        io.SupportsHistory = loseDestination;
        phase = 1;
        await operations.Retry(Approve)!;
        if (onlyChild)
        {
            if (!io.Staged.Contains("/in/b/ok") || io.Staged.Any(path => path == "/in/b/listed/deep") ||
                !operations.Results.Any(row => row is { Path: "out/b/listed", Reason: "SftpInvalidName" }) ||
                operations.Results.Count(row => row is { Path: "out/b/listed/deep", Reason: "TransferUnfinished" }) != 1 ||
                !operations.Results.Any(row => row is { Path: "out/b/ok", Reason: "TransferDone" }))
                throw new InvalidOperationException("A replaced child destination hid a discovered file or blocked an independent sibling.");
            return;
        }
        if (!operations.CanRetry || created.Count != 0 || io.Staged.Count != 1 || discovered != 1 ||
            operations.Results.First() is not { Path: "out/ok", Reason: "TransferDone" } ||
            operations.Results.Count(row => row is { Path: "out/b", Reason: "SftpMissing" }) != 1 ||
            operations.Results.Count(row => row is { Path: "out/b/listed", Reason: "TransferUnfinished" }) != (whileComparingNames ? 1 : 0) ||
            operations.Results.Count(row => row is { Path: "out/b/listed/deep", Reason: "TransferUnfinished" }) != (nested ? 1 : 0) ||
            operations.Results.Count(row => row is { Path: "out/a/new", Reason: "TransferUnfinished" }) != 1 ||
            operations.Results.Count(row => row is { Path: "out/a/new/file", Reason: "TransferUnfinished" }) != 1)
            throw new InvalidOperationException("The retry did not report each discovered descendant without starting its copy.");
        phase = 2;
        await operations.Retry(Approve)!;
        if (operations.CanRetry || discovered != 2 || io.Staged.Count(source => source == "/in/a/new/file") != 1 ||
            operations.Results.Any(row => row.Reason == "TransferUnfinished"))
            throw new InvalidOperationException("Retry did not revisit the unfinished descendants only through their parent.");
    }

    private static async Task CheckPasteAndMoveDestinationNamesAsync()
    {
        var remote = new TransferPath("/in"u8.ToArray());
        var target = new TransferPath("/out"u8.ToArray());
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        foreach (var (first, second) in new[] { ("ſ", "S"), ("ᾀ", "ἀι"), ("a\u200Cb", "AB"), ("Ⴀ", "ა"), ("Ⴀ", "ⴀ") })
        foreach (bool paste in new[] { false, true })
        foreach (bool aliases in new[] { false, true })
        foreach (bool caseSensitive in new[] { false, true })
        {
            var names = aliases ? new[] { first + "\uFFFE.txt", second + "\uFFFE.txt", "normal.txt" } : new[] { first + "\uFFFE.txt", "normal.txt" };
            var selection = names.Select(name => new TransferItem(RemoteChild(remote, name), name, name, file)).ToArray();
            var renamed = new List<string>();
            var io = new ControlledFiles
            {
                ChildOverride = RemoteChild,
                Inspect = path => selection.Any(item => path.SamePath(item.Path)) ? file : null,
                CaseSensitivity = (_, _) => Task.FromResult(caseSensitive),
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
            };
            io.RenameOverride = (_, to, _) => { renamed.Add(io.Display(to)); return Task.CompletedTask; };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            if (paste)
                await operations.Paste(operations.CaptureClipboardAsync(selection, CancellationToken.None), target, true, true, " Copy",
                    _ => ValueTask.FromResult(TransferChoice.Cancel), _ => { })!;
            else
                await operations.MoveToFolder(selection, target)!;
            bool collision = aliases && !caseSensitive;
            string[] expected = collision ? ["/out/normal.txt"] : names.Select(name => "/out/" + name).ToArray();
            if (!renamed.SequenceEqual(expected) || operations.Results.Count(row => row.Reason == "TransferCollision") != (collision ? 2 : 0))
                throw new InvalidOperationException("An encodable name was rejected or unknown remote comparison rules allowed a collision.");
        }

        var local = new TransferPath("local");
        var localFile = file with { LocalIdentity = (1, Guid.NewGuid()) };
        const string unpaired = "bad\uD800.txt";
        var invalid = new TransferItem(new TransferPath("local/" + unpaired) { ParentPath = local }, unpaired, "invalid", localFile);
        var normal = new TransferItem(new TransferPath("local/normal.txt") { ParentPath = local }, "normal.txt", "normal.txt", localFile);
        var strictUtf8 = new UTF8Encoding(false, true);
        var copyIo = new ControlledFiles
        {
            ChildOverride = (dir, name) => new(SftpClient.Child(dir.Remote!, strictUtf8.GetBytes(name))) { ParentPath = dir },
            FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
        };
        copyIo.Inspect = path => path.Local is not null ? localFile :
            copyIo.Display(path).EndsWith(".part", StringComparison.Ordinal) ? file : null;
        copyIo.RenameOverride = (_, _, _) => Task.CompletedTask;
        var copy = new FileOperations(copyIo, new(), CancellationToken.None);
        await copy.Paste(copy.CaptureClipboardAsync([invalid, normal], CancellationToken.None), target, false, false, " Copy",
            _ => ValueTask.FromResult(TransferChoice.Cancel), _ => { })!;
        if (!copyIo.Staged.SequenceEqual(["local/normal.txt"]) ||
            copy.Results.Count(row => row is { Path: "invalid", Reason: "SftpInvalidName" }) != 1 ||
            !copy.Results.Any(row => row is { Path: "/out/normal.txt", Reason: "TransferDone" }))
            throw new InvalidOperationException("A name that cannot be encoded blocked an independent Paste entry.");
    }
}
