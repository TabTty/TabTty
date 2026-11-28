using System.IO;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    private static async Task CheckFileOperations(string root)
    {
        string folderPath = Path.Combine(root, "private-transfer-folder");
        using (var parent = new TransferWindowsPath(root))
        {
            parent.CreateDirectory(folderPath);
            if (!PrivateWindowsFile.HasPrivateAccess(new DirectoryInfo(folderPath)))
                throw new InvalidOperationException("A newly created transfer folder lacks its private inheritable ACL.");
            try
            {
                parent.CreateDirectory(folderPath);
                throw new InvalidOperationException("Transfer folder creation silently reused an existing folder.");
            }
            catch (IOException) { }
        }

        if (TransferFiles.NextOffset(5, 3, 8) != 8 || TransferFiles.NextOffset(5, 3, null) != 8)
            throw new InvalidOperationException("A valid transfer byte range was rejected.");
        try
        {
            TransferFiles.NextOffset(5, 4, 8);
            throw new InvalidOperationException("A transfer block exceeded the declared length.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.SourceChanged) { }

        string stage = Path.Combine(root, "transfer-stage.part"), target = Path.Combine(root, "transfer-target.txt");
        string replacement = Path.Combine(root, "transfer-other.part");
        File.WriteAllText(stage, "staged");
        File.WriteAllText(replacement, "other");
        FileObjectIdentity identity;
        using (var file = File.OpenRead(stage)) identity = FileObjectIdentity.Read(file.SafeFileHandle);
        if (FileObjectIdentity.MoveIfSame(replacement, identity, target, false) ||
            FileObjectIdentity.DeleteIfSame(replacement, identity) || !File.Exists(replacement) ||
            !FileObjectIdentity.MoveIfSame(stage, identity, target, false) || File.ReadAllText(target) != "staged")
            throw new InvalidOperationException("Local transfer publication or cleanup lost the staged file identity.");

        File.WriteAllText(target + ":Zone.Identifier", "[ZoneTransfer]\r\nZoneId=2\r\n");
        using (var file = TransferWindowsPath.CreateDownload(stage))
        {
            identity = FileObjectIdentity.Read(file.SafeFileHandle);
            TransferWindowsPath.MarkDownload(stage, file);
            file.Write("download"u8);
        }
        using (TransferWindowsPath.OpenVerifiedDownloadMark(stage, identity))
            if (!FileObjectIdentity.MoveIfSame(stage, identity, target, replace: true))
                throw new InvalidOperationException("The verified download could not be published.");
        if (File.ReadAllText(target) != "download" ||
            File.ReadAllText(target + ":Zone.Identifier") != "[ZoneTransfer]\r\nZoneId=3\r\n")
            throw new InvalidOperationException("A replaced download did not retain its own Internet zone.");
        using (var published = File.OpenRead(target))
            if (!PrivateWindowsFile.HasPrivateAccess(published))
                throw new InvalidOperationException("A replaced download lost its private access rules.");
        File.WriteAllText(target + ":Zone.Identifier", "[ZoneTransfer]\r\nZoneId=2\r\n");
        try
        {
            using var invalid = TransferWindowsPath.OpenVerifiedDownloadMark(target, identity);
            throw new InvalidOperationException("A changed zone mark passed the download publication check.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.DownloadOrigin) { }

        var io = new ControlledFiles();
        var owner = new FileOperationOwnership();
        var ops = new FileOperations(io, owner, CancellationToken.None);
        var a = new TransferItem(new TransferPath("a"), "a", "a", ControlledFiles.File);
        var source = new TransferPath("out");
        var response = new TaskCompletionSource<TransferChoice>();
        Task<string> cancelled = ops.Delete(source, [a], _ => new(response.Task))!;
        ops.Cancel();
        if (await cancelled.WaitAsync(TimeSpan.FromSeconds(5)) != "TransferCancelled" || !ops.CanStart)
            throw new InvalidOperationException("A cancelled confirmation retained admission.");
        response.SetResult(TransferChoice.Overwrite);
        if (io.Removed.Count != 0)
            throw new InvalidOperationException("An obsolete deletion approval reached the provider.");

        var folder = new TransferItem(new TransferPath("tree"), "tree", "tree", ControlledFiles.Directory);
        var other = new TransferItem(new TransferPath("other"), "other", "other", ControlledFiles.File);
        io.Children =
        [
            new(new TransferPath("tree/first"), "first", "first", ControlledFiles.File),
            new(new TransferPath("tree/fail"), "fail", "fail", ControlledFiles.File),
            new(new TransferPath("tree/unfinished"), "unfinished", "unfinished", ControlledFiles.File)
        ];
        await ops.Delete(new TransferPath("root"u8.ToArray()), [folder, other],
            _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
        if (!io.Removed.SequenceEqual(["tree/first", "other"]) ||
            !ops.Results.Any(x => x.Path == "tree/fail" && x.Reason == "SftpPermission") ||
            !ops.Results.Any(x => x.Path == "tree/unfinished" && x.Reason == "TransferUnfinished"))
            throw new InvalidOperationException("Deletion did not preserve the failed tree and continue the other tree.");

        io.FailRecheck = true;
        var questions = new List<TransferQuestionKind>();
        await ops.Delete(source, [a], question =>
        {
            questions.Add(question.Kind);
            return ValueTask.FromResult(TransferChoice.Overwrite);
        })!;
        if (!questions.SequenceEqual([TransferQuestionKind.Delete]) || io.RecycleCalls != 0)
            throw new InvalidOperationException("A failed identity recheck permitted a permanent-delete fallback.");
        io.FailRecheck = false;
        questions.Clear();
        string unclearRecycle = await ops.Delete(source, [a], question =>
        {
            questions.Add(question.Kind);
            return ValueTask.FromResult(TransferChoice.Overwrite);
        })!;
        if (unclearRecycle != "SftpUnknownOutcome" || !questions.SequenceEqual([TransferQuestionKind.Delete]) ||
            io.RecycleCalls != 1 || !owner.NeedsRefresh)
            throw new InvalidOperationException("Unknown recycling permitted another destructive operation.");
        DisplayFreshListings(owner);

        int recycled = io.RecycleCalls;
        int permanentQuestions = 0;
        await ops.Delete(source, [a], question =>
        {
            if (question.Kind != TransferQuestionKind.Delete || !question.Permanent)
                throw new InvalidOperationException("Direct local deletion did not request permanent confirmation.");
            permanentQuestions++;
            return ValueTask.FromResult(TransferChoice.Overwrite);
        }, permanent: true)!;
        if (io.RecycleCalls != recycled || permanentQuestions != 1 || !io.Removed.Contains("a"))
            throw new InvalidOperationException("Direct local deletion used recycling or did not delete the confirmed item.");

        var unknown = new ControlledFiles { LoseMutation = true };
        var uncertainOwner = new FileOperationOwnership();
        var uncertain = new FileOperations(unknown, uncertainOwner, CancellationToken.None);
        var remote = new TransferPath("/remote"u8.ToArray());
        var original = new TransferItem(new TransferPath("/remote/original"u8.ToArray()), "original", "original", ControlledFiles.File);
        await CheckUnknown(uncertain.Create(remote, "folder"), FileMutation.CreateFolder, "/remote/folder");
        await CheckUnknown(uncertain.Rename(remote, original, "renamed"), FileMutation.Rename, "/remote/original", "/remote/renamed");
        var subtree = new TransferItem(new TransferPath("tree"), "tree", "tree", ControlledFiles.Directory);
        unknown.Children = [original];
        await CheckUnknown(uncertain.Delete(remote, [subtree], _ => ValueTask.FromResult(TransferChoice.Overwrite)),
            FileMutation.Delete, "/remote/original");
        if (unknown.MutationCalls != 3) throw new InvalidOperationException("Refreshing retried an uncertain mutation.");

        async Task CheckUnknown(Task<string>? action, FileMutation kind, string path, string? destination = null)
        {
            if (action is null || await action != "SftpUnknownOutcome" ||
                uncertain.UnresolvedForClose() is not [{ } result] || result != new FileOperationUpdate.Entry(path, "SftpUnknownOutcome", kind, destination))
                throw new InvalidOperationException("An uncertain mutation lost its operation kind or full paths.");
            object window = new();
            uncertainOwner.OpenListings(window);
            var stale = uncertainOwner.BeginListing(window, remote: false);
            uncertainOwner.RequireRefresh();
            uncertainOwner.DisplayListing(window, stale);
            uncertainOwner.DisplayListing(window, uncertainOwner.BeginListing(window, remote: true));
            if (!uncertainOwner.NeedsRefresh) throw new InvalidOperationException("A stale listing cleared a newer unknown outcome.");
            uncertainOwner.DisplayListing(window, uncertainOwner.BeginListing(window, remote: false));
            if (uncertainOwner.NeedsRefresh) throw new InvalidOperationException("One pane could not complete the current listing pair.");
            if (uncertain.UnresolvedForClose() is not [{ } after] || after != result)
                throw new InvalidOperationException("Refreshing changed the retained uncertain mutation result.");
        }

        string sameSizeFile = Path.Combine(root, "same-size.txt");
        File.WriteAllText(sameSizeFile, "equal");
        File.SetLastWriteTimeUtc(sameSizeFile, File.GetLastWriteTimeUtc(replacement));
        var firstFile = TransferWindowsPath.Stat(replacement)!;
        var secondFile = TransferWindowsPath.Stat(sameSizeFile)!;
        if (firstFile.LocalIdentity is null || secondFile.LocalIdentity is null || firstFile.Size != secondFile.Size ||
            firstFile.Modified != secondFile.Modified || firstFile.LocalIdentity == secondFile.LocalIdentity)
            throw new InvalidOperationException("Local status did not distinguish ordinary files with equal metadata.");
        TransferAttributes[] versions = [firstFile with { Size = 1 }, firstFile, secondFile];
        io.CopyTargetVersions = new Queue<TransferAttributes>(versions);
        int overwriteQuestions = 0;
        string copied = await ops.Copy([a], source, question =>
        {
            if (question.Kind != TransferQuestionKind.Overwrite || question.Existing != versions[overwriteQuestions++])
                throw new InvalidOperationException("A changed copy target reused the earlier approval.");
            return ValueTask.FromResult(TransferChoice.Overwrite);
        })!;
        if (copied != "TransferFinished" || overwriteQuestions != versions.Length)
            throw new InvalidOperationException("Copy did not obtain a fresh approval for a changed target.");
        io.CopyTargetVersions.Clear();

        var b = new TransferItem(new TransferPath("b"), "b", "b", ControlledFiles.File);
        var c = new TransferItem(new TransferPath("c"), "c", "c", ControlledFiles.File);
        io.Staged.Clear();
        io.FailStageFor = "b";
        await ops.Copy([a, b, c], source, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
        if (ops.Results.Count != 3 || !ops.CanRetry || !io.Staged.SequenceEqual(["a", "b", "c"]))
            throw new InvalidOperationException("A partial batch did not retain its results and retryable item.");
        io.Staged.Clear();
        io.FailStageFor = null;
        var stagingB = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        TransferAttributes updatedB = ControlledFiles.File with { Size = 2, Modified = DateTimeOffset.UnixEpoch };
        io.Inspect = path => path.Local == "b" ? updatedB : ControlledFiles.File;
        io.WaitForStage = stagingB.Task;
        FileOperationUpdate.Progress? retryProgress = null;
        ops.Changed += update => { if (update is FileOperationUpdate.Progress report) retryProgress = report; };
        Task<string> retry = ops.Retry(question =>
        {
            if (question.Source?.Attributes != updatedB)
                throw new InvalidOperationException("Retry confirmation displayed stale source attributes.");
            return ValueTask.FromResult(TransferChoice.Overwrite);
        })!;
        if (retry.IsCompleted || retryProgress?.Path != "out/b" ||
            !ops.Results.Select(entry => entry.Path).SequenceEqual(["out/a", "out/c"]))
            throw new InvalidOperationException("Retry did not keep completed rows visible while B was running.");
        stagingB.SetResult();
        await retry;
        io.WaitForStage = null;
        io.Inspect = null;
        if (!io.Staged.SequenceEqual(["b"]) || ops.CanRetry || ops.Results.Count != 3 ||
            !ops.Results.Select(entry => entry.Path).SequenceEqual(["out/a", "out/c", "out/b"]) ||
            ops.Results.Any(entry => entry.Reason != "TransferDone"))
            throw new InvalidOperationException("Retry copied completed files or discarded their results.");

        ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var changed = Task.FromResult(new ClipboardEntry[] { new(b, null, "SftpSourceChanged") });
        io.FailStageFor = "a";
        await ops.Copy([a], source, Approve)!;
        var blocked = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        owner.Track(blocked.Task);
        if (ops.Paste(changed, source, false, true, "copy", Approve, _ => { }) is not null ||
            ops.Results is not [{ Path: "out/a", Reason: "SftpServerError" }])
            throw new InvalidOperationException("A rejected Paste replaced the failed copy result.");
        blocked.SetResult();
        await WaitForRetirement(owner);
        if (!ops.CanRetry || await ops.Paste(changed, source, false, true, "copy", Approve, _ => { })! != "TransferFinished" ||
            ops.CanRetry || ops.Results is not [{ Path: "b", Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("An accepted Paste that skipped every item kept a stale copy retry.");

        io.FailStageFor = "a";
        io.SecondStageFailure = "b";
        await ops.Copy([a, b, c], source, Approve)!;
        io.SecondStageFailure = null;
        io.WaitForStage = new TaskCompletionSource().Task;
        Task<string> cancelledRetry = ops.Retry(Approve)!;
        ops.Cancel();
        if (await cancelledRetry != "TransferCancelled" || !ops.CanRetry ||
            !ops.Results.Select(entry => (entry.Path, entry.Reason)).SequenceEqual([
                ("out/c", "TransferDone"), ("out/a", "SftpServerError"), ("out/b", "TransferUnfinished")]))
            throw new InvalidOperationException("A cancelled retry retained obsolete failures or lost unfinished items.");
        io.WaitForStage = null;
        io.FailStageFor = null;
        io.Staged.Clear();
        await ops.Retry(Approve)!;
        if (!io.Staged.SequenceEqual(["a"]) || ops.CanRetry)
            throw new InvalidOperationException("A retry repeated an unfinished copy.");

        var cleanup = new TransferItem(new TransferPath("cleanup"), "cleanup", "cleanup", ControlledFiles.File);
        io.FailManyCleanups = true;
        await ops.Copy([a, cleanup, c], source, Approve)!;
        var retained = ops.Results.Where(entry => entry.RetryId is null).ToArray();
        io.FailManyCleanups = false;
        await ops.Retry(Approve)!;
        if (retained is not [{ Path: "out/a" }, { Reason: "TransferTemporaryRemains" }, { Path: "out/c" }] ||
            !ops.Results.Take(retained.Length).SequenceEqual(retained) ||
            ops.Results.Last() is not { Path: "out/cleanup", Reason: "TransferDone" })
            throw new InvalidOperationException("Retry replaced an unresolved temporary path or reordered retained results.");

        var empty = new TransferItem(new TransferPath("empty"), "empty", "empty", ControlledFiles.Directory);
        io.Children = [];
        io.Inspect = path => path.Local switch
        {
            "empty" => ControlledFiles.Directory,
            "empty/new" => ControlledFiles.File,
            _ => null,
        };
        io.CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission));
        await ops.Copy([empty], source, Approve)!;
        io.Children = [new(new TransferPath("empty/new"), "new", "new", ControlledFiles.File)];
        io.Staged.Clear();
        io.SupportsHistory = true;
        var collisionStarted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var finishCollision = new TaskCompletionSource<TransferAttributes?>(TaskCreationOptions.RunContinuationsAsynchronously);
        int childStats = 0;
        io.InspectAsync = (path, token) =>
        {
            if (path.Local == "empty/new" && ++childStats > 1)
                return Task.FromResult<TransferAttributes?>(ControlledFiles.File with { Size = null });
            if (path.Local != "out/empty") return Task.FromResult(io.Inspect(path));
            collisionStarted.TrySetResult();
            return finishCollision.Task.WaitAsync(token);
        };
        io.CreateFolder = null;
        retryProgress = null;
        Task<string> folderRetry = ops.Retry(Approve)!;
        await collisionStarted.Task.WaitAsync(TimeSpan.FromSeconds(5));
        if (folderRetry.IsCompleted || retryProgress?.Path != "out/empty" || ops.Results.Count != 0)
            throw new InvalidOperationException("Retry did not identify the folder during its destination collision check.");
        finishCollision.SetResult(null);
        await folderRetry;
        if (!io.Staged.SequenceEqual(["empty/new"]) || io.LastStagedAttributes?.Size != 1 ||
            !ops.Results.Any(entry => entry.Path == "out/empty/new" && entry.Reason == "TransferDone"))
            throw new InvalidOperationException("Retry did not copy a file added to the source folder.");
        io.CreateFolder = null;
        io.Inspect = null;
        io.InspectAsync = null;
        io.SupportsHistory = false;

        var planningIo = new ControlledFiles
        {
            Inspect = path => path.Local == "empty" ? ControlledFiles.Directory : ControlledFiles.File,
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
            FailStageFor = "b",
        };
        var planningOps = new FileOperations(planningIo, new FileOperationOwnership(), CancellationToken.None);
        // The folder target must be absent so its initial creation really fails.
        planningIo.Inspect = path => path.Local switch
        {
            "empty" => ControlledFiles.Directory,
            "out/empty" => null,
            _ => ControlledFiles.File,
        };
        var newChild = new TransferItem(new TransferPath("empty/new"), "new", "new", ControlledFiles.File);
        await planningOps.Copy([empty, b], source, Approve)!;
        planningIo.Children = [newChild];
        var childStat = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        planningIo.InspectAsync = async (path, token) =>
        {
            if (path.SamePath(newChild.Path))
            {
                childStat.TrySetResult();
                await Task.Delay(Timeout.Infinite, token);
            }
            return planningIo.Inspect(path);
        };
        Task<string> cancelledPlanning = planningOps.Retry(Approve)!;
        await childStat.Task.WaitAsync(TimeSpan.FromSeconds(5));
        planningOps.Cancel();
        if (await cancelledPlanning != "TransferCancelled" || planningOps.Results is not
            [{ Path: "out/empty", Reason: "TransferUnfinished" },
             { Path: "out/empty/new", Reason: "TransferUnfinished" },
             { Path: "out/b", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("Cancellation during retry planning omitted a newly listed child.");

        planningIo.Children = [];
        planningIo.InspectAsync = null;
        await planningOps.Copy([empty, b], source, Approve)!;
        planningIo.Children = Enumerable.Repeat(newChild, SftpClient.MaxEntries).ToArray();
        if (await planningOps.Retry(Approve)! != "SftpCapacity" || planningOps.Results is not
            [{ Path: "out/empty", Reason: "SftpCapacity" }, { Path: "out/b", Reason: "TransferUnfinished" },
             { Reason: "TransferResultsLimit" }])
            throw new InvalidOperationException("A retry planning limit hid the failing target or later work.");

        var secondFolder = new TransferItem(new TransferPath("second"), "second", "second", ControlledFiles.Directory);
        var oldChild = new TransferItem(new TransferPath("second/old"), "old", "old", ControlledFiles.File);
        planningIo.Inspect = path => path.Local switch
        {
            "empty" or "second" => ControlledFiles.Directory,
            "out/empty" or "out/second" => null,
            _ => ControlledFiles.File,
        };
        planningIo.ListOverride = (path, _) => Task.FromResult(path.Local == "second" ? new[] { oldChild } : []);
        await planningOps.Copy([empty, secondFolder], source, Approve)!;
        planningIo.ListOverride = (path, _) => Task.FromResult(path.Local == "empty" ? new[] { newChild } : []);
        var retryChildStat = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        planningIo.InspectAsync = async (path, token) =>
        {
            if (path.SamePath(newChild.Path))
            {
                retryChildStat.TrySetResult();
                await Task.Delay(Timeout.Infinite, token);
            }
            return planningIo.Inspect(path);
        };
        Task<string> cancelledBeforeSecond = planningOps.Retry(Approve)!;
        await retryChildStat.Task.WaitAsync(TimeSpan.FromSeconds(5));
        planningOps.Cancel();
        if (await cancelledBeforeSecond != "TransferCancelled" ||
            planningOps.Results.Count(entry => entry.Path == "out/second/old") != 1 ||
            !planningOps.Results.Any(entry => entry.Path == "out/second" && entry.Reason == "TransferUnfinished"))
            throw new InvalidOperationException("Cancellation reported stale children of a directory not reached by this retry.");

        planningIo.InspectAsync = null;
        planningIo.ListOverride = (_, _) => Task.FromResult<TransferItem[]>([]);
        await planningOps.Copy([empty, secondFolder], source, Approve)!;
        TransferItem[] overLimit = Enumerable.Repeat(oldChild, SftpClient.MaxEntries).ToArray();
        planningIo.ListOverride = (path, _) => Task.FromResult(path.Local == "empty" ? new[] { newChild } : overLimit);
        if (await planningOps.Retry(Approve)! != "SftpCapacity" || planningOps.Results is not
            [{ Path: "out/second", Reason: "SftpCapacity" }, { Path: "out/empty", Reason: "TransferUnfinished" },
             { Path: "out/empty/new", Reason: "TransferUnfinished" }, { Reason: "TransferResultsLimit" }])
            throw new InvalidOperationException("The planning limit hid a child discovered in an earlier retry target.");

        planningIo.ListOverride = (_, _) => Task.FromResult<TransferItem[]>([]);
        await planningOps.Copy([empty, secondFolder], source, Approve)!;
        planningIo.ListOverride = (path, _) => Task.FromResult(path.Local == "second" ? new[] { oldChild } : []);
        planningIo.InspectAsync = (path, _) => path.SamePath(oldChild.Path)
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Permission))
            : Task.FromResult(planningIo.Inspect(path));
        await planningOps.Retry(Approve)!;
        planningIo.InspectAsync = null;
        planningIo.ListOverride = (path, _) => Task.FromResult(path.Local == "empty" ? overLimit : new[] { oldChild });
        if (await planningOps.Retry(Approve)! != "SftpCapacity" || planningOps.Results is not
            [{ Path: "out/empty", Reason: "SftpCapacity" }, { Path: "out/second", Reason: "TransferUnfinished" },
             { Path: "out/second/old", Reason: "TransferUnfinished" }, { Reason: "TransferResultsLimit" }])
            throw new InvalidOperationException("The planning limit hid a failed child of a folder whose retry had not started.");

        static TransferItem[] FilesIn(string directory, int count) => Enumerable.Range(0, count)
            .Select(index => new TransferItem(new TransferPath($"{directory}/{index}"), index.ToString(),
                index.ToString(), ControlledFiles.File)).ToArray();
        TransferItem[] retainedChildren = FilesIn("empty", 30_000);
        TransferItem[] freshChildren = FilesIn("second", 30_000);
        planningIo.ListOverride = (path, _) => Task.FromResult(path.Local == "empty" ? retainedChildren : []);
        await planningOps.Copy([empty, secondFolder], source, Approve)!;
        planningIo.ListOverride = (path, _) => path.Local == "empty"
            ? Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission))
            : Task.FromResult(freshChildren);
        if (await planningOps.Retry(Approve)! != "SftpCapacity" ||
            !planningOps.Results.Any(entry => entry.Path == "out/empty" && entry.Reason == "SftpPermission") ||
            !planningOps.Results.Any(entry => entry.Path == "out/second" && entry.Reason == "SftpCapacity"))
            throw new InvalidOperationException("Retry did not charge retained children against its combined planning limit.");

        planningIo.ListOverride = (_, _) => Task.FromResult<TransferItem[]>([]);
        await planningOps.Copy([empty], source, Approve)!;
        planningIo.Inspect = path => path.Local switch
        {
            "empty/new" => ControlledFiles.File,
            "out/empty" => null,
            _ => ControlledFiles.Directory,
        };
        planningIo.ListOverride = (path, _) =>
        {
            var nested = new TransferItem(new TransferPath($"{path.Local}/deep"), "deep", "deep", ControlledFiles.Directory);
            return Task.FromResult(path.Local == "empty" ? new[] { newChild, nested } : new[] { nested });
        };
        if (await planningOps.Retry(Approve)! != "SftpCapacity" ||
            planningOps.Results.Count(entry => entry.Path == "out/empty/new" && entry.Reason == "TransferUnfinished") != 1)
            throw new InvalidOperationException("A retry depth limit omitted an already discovered file under the active folder.");

        var remoteParent = new TransferPath("/retry-shared"u8.ToArray());
        var remoteSelection = Enumerable.Range(0, 40).Select(index =>
        {
            string name = $"file-{index}";
            var path = new TransferPath(System.Text.Encoding.UTF8.GetBytes($"/retry-shared/{name}")) { ParentPath = remoteParent };
            return new TransferItem(path, name, name, ControlledFiles.File);
        }).ToArray();
        int parentReads = 0;
        var sharedIo = new ControlledFiles
        {
            Inspect = path => path.Remote is not null ? ControlledFiles.File with { Size = null } : ControlledFiles.File,
            BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
            ListOverride = (path, _) =>
            {
                if (!path.SamePath(remoteParent)) throw new InvalidOperationException("Expected the shared source parent.");
                parentReads++;
                return Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission));
            },
        };
        var sharedOps = new FileOperations(sharedIo, new FileOperationOwnership(), CancellationToken.None);
        await sharedOps.Copy(remoteSelection, source, Approve)!;
        sharedIo.BeforeFinishingStage = null;
        if (await sharedOps.Retry(Approve)! != "TransferFinished" || parentReads != 1 ||
            sharedOps.Results.Count != remoteSelection.Length || sharedOps.Results.Any(entry => entry.Reason != "TransferDone"))
            throw new InvalidOperationException("Retry did not share denied parent lookups or continue with available file attributes.");

        sharedIo.BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission));
        await sharedOps.Copy(remoteSelection, source, Approve)!;
        sharedIo.BeforeFinishingStage = null;
        parentReads = 0;
        sharedIo.ListOverride = (_, _) =>
        {
            parentReads++;
            return Task.FromResult(remoteSelection);
        };
        if (await sharedOps.Retry(Approve)! != "TransferFinished" || parentReads != 1 ||
            sharedOps.Results.Count != remoteSelection.Length || sharedOps.Results.Any(entry => entry.Reason != "TransferDone"))
            throw new InvalidOperationException("Retry listed the same readable source parent more than once.");

        sharedIo.BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission));
        await sharedOps.Copy(remoteSelection, source, Approve)!;
        sharedIo.BeforeFinishingStage = null;
        sharedIo.Inspect = _ => ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch };
        parentReads = 0;
        sharedIo.ListOverride = (_, _) =>
        {
            parentReads++;
            return Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Capacity));
        };
        if (await sharedOps.Retry(Approve)! != "TransferFinished" || parentReads != 0 ||
            sharedOps.Results.Count != remoteSelection.Length || sharedOps.Results.Any(entry => entry.Reason != "TransferDone"))
            throw new InvalidOperationException("Retry requested an oversized parent despite sufficient file attributes.");

        TransferItem[] conflictingSelection = remoteSelection.Take(2)
            .Select(item => item with { Attributes = item.Attributes with { Size = 100, Modified = DateTimeOffset.UnixEpoch } }).ToArray();
        foreach (bool changeTime in new[] { false, true })
        foreach (TransferItem[] selection in new[] { conflictingSelection, conflictingSelection.Reverse().ToArray() })
        {
            var checkedIo = new ControlledFiles
            {
                Inspect = path => path.Remote is not null ? ControlledFiles.File with { Size = 100 } : ControlledFiles.File,
                ListOverride = (_, _) => Task.FromResult(conflictingSelection),
                BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
            };
            var checkedOps = new FileOperations(checkedIo, new FileOperationOwnership(), CancellationToken.None);
            await checkedOps.Copy(selection, source, Approve)!;
            checkedIo.BeforeFinishingStage = null;
            checkedIo.Staged.Clear();
            checkedIo.Inspect = path => path.Remote is null ? ControlledFiles.File :
                path.SamePath(conflictingSelection[0].Path)
                    ? (changeTime ? conflictingSelection[0].Attributes with { Modified = DateTimeOffset.UnixEpoch.AddSeconds(1) } :
                        conflictingSelection[0].Attributes with { Size = 1 })
                    : conflictingSelection[1].Attributes with { Size = null };
            await checkedOps.Retry(Approve)!;
            if (!checkedIo.Staged.SequenceEqual(["/retry-shared/file-1"]) ||
                !checkedOps.Results.Any(entry => entry.Path == "out/file-0" && entry.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException("Retry ignored a conflict between listing and path attributes.");
        }

        foreach (TransferKind? listedKind in new TransferKind?[] { TransferKind.Link, TransferKind.Directory, null })
        foreach (TransferItem[] selection in new[] { conflictingSelection, conflictingSelection.Reverse().ToArray() })
        {
            TransferItem changedSource = conflictingSelection[0];
            TransferItem unchanged = conflictingSelection[1];
            TransferItem[] listing = listedKind is { } kind
                ? [changedSource with { Attributes = changedSource.Attributes with { Kind = kind } }, unchanged] : [unchanged];
            var checkedIo = new ControlledFiles
            {
                Inspect = path => path.Remote is null ? ControlledFiles.File : changedSource.Attributes,
                ListOverride = (_, _) => Task.FromResult(listing),
                BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
            };
            var checkedOps = new FileOperations(checkedIo, new FileOperationOwnership(), CancellationToken.None);
            await checkedOps.Copy(selection, source, Approve)!;
            checkedIo.BeforeFinishingStage = null;
            checkedIo.Staged.Clear();
            checkedIo.Inspect = path => path.Remote is null ? ControlledFiles.File :
                (path.SamePath(changedSource.Path) ? changedSource.Attributes : unchanged.Attributes with { Size = null });
            await checkedOps.Retry(Approve)!;
            if (checkedIo.CommitCount != 1 || !checkedIo.Staged.SequenceEqual(["/retry-shared/file-1"]) ||
                !checkedOps.Results.Any(entry => entry.Path == "out/file-0" && entry.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException($"Retry overwrote a target after its source listing reported {listedKind?.ToString() ?? "absence"}.");
        }

        TransferItem[] unknownSelection = conflictingSelection.Select(item => item with
            { Attributes = item.Attributes with { Size = null } }).ToArray();
        foreach (TransferItem[] selection in new[] { unknownSelection, unknownSelection.Reverse().ToArray() })
        {
            TransferPath denied = unknownSelection[1].Path;
            var deniedIo = new ControlledFiles
            {
                Inspect = path => path.Remote is null ? ControlledFiles.File : unknownSelection[0].Attributes,
                ListOverride = (_, _) => Task.FromResult(conflictingSelection),
                BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
                EnforceStagedLength = true,
                StageBytes = 100,
            };
            var deniedOps = new FileOperations(deniedIo, new FileOperationOwnership(), CancellationToken.None);
            await deniedOps.Copy(selection, source, Approve)!;
            deniedIo.BeforeFinishingStage = null;
            deniedIo.InspectAsync = (path, _) => path.SamePath(denied)
                ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Permission))
                : Task.FromResult(deniedIo.Inspect(path));
            await deniedOps.Retry(Approve)!;
            if (deniedIo.CommitCount != 1 || !deniedOps.CanRetry)
                throw new InvalidOperationException("The shared listing test did not leave only the denied file for retry.");
            deniedIo.InspectAsync = null;
            deniedIo.ListOverride = (_, _) => Task.FromResult(unknownSelection);
            deniedIo.StageBytes = 60;
            await deniedOps.Retry(Approve)!;
            if (deniedIo.CommitCount != 1 || deniedIo.SizeBeforeStage != (null, 100L) ||
                !deniedOps.Results.Any(entry => entry.Path == "out/file-1" && entry.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException("Retry discarded a denied sibling's size from the shared listing.");
        }

        var timeoutIo = new ControlledFiles
        {
            BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        var timeoutOps = new FileOperations(timeoutIo, new FileOperationOwnership(), CancellationToken.None);
        await timeoutOps.Copy(conflictingSelection.Select(item => item with { Attributes = ControlledFiles.File }).ToArray(),
            source, Approve)!;
        int laterStats = 0;
        timeoutIo.InspectAsync = (path, _) =>
        {
            if (path.SamePath(conflictingSelection[0].Path))
                return Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout));
            if (path.SamePath(conflictingSelection[1].Path)) laterStats++;
            return Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Disconnected));
        };
        if (await timeoutOps.Retry(Approve)! != "SftpTimeout" || laterStats != 0 || timeoutOps.Results is not
            [{ Path: "out/file-0", Reason: "SftpTimeout" }, { Path: "out/file-1", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("Retry continued querying sources after an attribute request timed out.");

        var rebuiltIo = new ControlledFiles
        {
            Inspect = path => path.Local switch
            {
                "empty" => ControlledFiles.Directory,
                "out/empty" => null,
                _ => ControlledFiles.File,
            },
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        var rebuiltOps = new FileOperations(rebuiltIo, new FileOperationOwnership(), CancellationToken.None);
        await rebuiltOps.Copy([empty], source, Approve)!;
        rebuiltIo.Children = [newChild];
        rebuiltIo.SupportsHistory = true;
        rebuiltIo.InspectAsync = (path, _) => path.Local == "out/empty"
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout))
            : Task.FromResult(rebuiltIo.Inspect(path));
        if (await rebuiltOps.Retry(Approve)! != "SftpTimeout" || rebuiltOps.Results is not
            [{ Path: "out/empty", Reason: "SftpTimeout" }, { Path: "out/empty/new", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("A collision check timeout hid the rebuilt directory's newly discovered child.");

        rebuiltIo.InspectAsync = null;
        rebuiltIo.SupportsHistory = false;
        rebuiltIo.Children = [];
        await rebuiltOps.Copy([empty], source, Approve)!;
        var sibling = new TransferItem(new TransferPath("empty/sibling"), "sibling", "sibling", ControlledFiles.File);
        rebuiltIo.Children = [newChild, sibling];
        rebuiltIo.CreateFolder = null;
        rebuiltIo.InspectAsync = (path, _) => path.SamePath(newChild.Path)
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Permission))
            : Task.FromResult(rebuiltIo.Inspect(path));
        await rebuiltOps.Retry(Approve)!;
        if (!rebuiltOps.CanRetry || !rebuiltIo.Staged.SequenceEqual(["empty/sibling"]) ||
            !rebuiltOps.Results.Any(entry => entry.Path == "out/empty/new" && entry.Reason == "SftpPermission"))
            throw new InvalidOperationException("A denied source discovered by retry planning could not be retried.");
        rebuiltIo.InspectAsync = null;
        rebuiltIo.Staged.Clear();
        await rebuiltOps.Retry(Approve)!;
        if (rebuiltOps.CanRetry || !rebuiltIo.Staged.SequenceEqual(["empty/new"]))
            throw new InvalidOperationException("The retry did not copy only the child whose attributes were previously denied.");

        var lastCheckIo = new ControlledFiles
        {
            Inspect = _ => ControlledFiles.File with { Size = null },
            StageBytes = 100,
            RecheckReportedSize = 100,
        };
        var lastCheckOps = new FileOperations(lastCheckIo, new FileOperationOwnership(), CancellationToken.None);
        var progressBeforeCommit = new List<FileOperationUpdate.Progress>();
        lastCheckOps.Changed += update =>
        {
            if (update is FileOperationUpdate.Progress report) progressBeforeCommit.Add(report);
        };
        TransferItem finalSizeSource = remoteSelection[0] with { Attributes = ControlledFiles.File with { Size = null } };
        await lastCheckOps.Copy([finalSizeSource], source, Approve)!;
        if (!progressBeforeCommit.Any(report => report is { Bytes: 100, Total: null }) ||
            progressBeforeCommit.LastOrDefault() is not { Bytes: 100, Total: 100 } ||
            lastCheckOps.Results is not [{ Reason: "TransferDone" }])
            throw new InvalidOperationException("The source size first learned just before commit was not reported.");

        var remoteFolderPath = new TransferPath("/replan"u8.ToArray());
        var remoteFolder = new TransferItem(remoteFolderPath, "replan", "replan", ControlledFiles.Directory);
        var remoteChild = new TransferItem(new TransferPath("/replan/child"u8.ToArray()) { ParentPath = remoteFolderPath },
            "child", "child", ControlledFiles.File with { Size = 100 });
        var replanIo = new ControlledFiles
        {
            Children = [remoteChild],
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        replanIo.Inspect = path => replanIo.Display(path) switch
        {
            "/replan" => ControlledFiles.Directory,
            "/replan/child" => ControlledFiles.File with { Size = null },
            "out/replan" => null,
            _ => ControlledFiles.File,
        };
        var replanOps = new FileOperations(replanIo, new FileOperationOwnership(), CancellationToken.None);
        await replanOps.Copy([remoteFolder], source, Approve)!;
        replanIo.Children = [remoteChild with { Attributes = remoteChild.Attributes with { Size = null } }];
        replanIo.CreateFolder = null;
        replanIo.StageReportedSize = 80;
        if (await replanOps.Retry(Approve)! != "TransferFinished" ||
            replanIo.SizeBeforeStage != (null, 100L) ||
            !replanOps.Results.Any(entry => entry.Path == "out/replan/child" && entry.Reason == "TransferDone"))
            throw new InvalidOperationException("A rebuilt folder treated a child's old size as a current observation.");

        var stagedBeforeCancel = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        io.BeforeFinishingStage = async token =>
        {
            stagedBeforeCancel.SetResult();
            await Task.Delay(Timeout.Infinite, token);
        };
        io.LoseTemporaryDelete = true;
        Task<string> cancelledCopy = ops.Copy([a, b], source, Approve)!;
        await stagedBeforeCancel.Task.WaitAsync(TimeSpan.FromSeconds(5));
        ops.Cancel();
        if (await cancelledCopy != "SftpUnknownOutcome" || ops.CanRetry || ops.Results is not
            [{ Path: "out/a", Reason: "TransferUnfinished" }, { Reason: "TransferTemporaryRemains" }, { Path: "out/b", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("Unresolved cleanup hid the cancelled copy or its unfinished successor.");
        DisplayFreshListings(owner);
        io.BeforeFinishingStage = null;
        io.LoseTemporaryDelete = false;

        io.LoseCommit = true;
        if (await ops.Copy([a], source, _ => ValueTask.FromResult(TransferChoice.Overwrite))! != "SftpUnknownOutcome" ||
            ops.CanRetry || !owner.NeedsRefresh || io.Removed.Any(path => path.EndsWith(".part")) ||
            ops.UnresolvedForClose() is not [{ Reason: "TransferTemporaryRemains" }, { Path: "out/a", Reason: "SftpUnknownOutcome" }])
            throw new InvalidOperationException("Uncertain commit effects were retried or cleaned up.");
        DisplayFreshListings(owner);
        var provider = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        owner.Track(provider.Task);
        var reopened = new FileOperations(io, owner, CancellationToken.None);
        var reconnected = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        if (reopened.Results.Count != 0 || reconnected.Results.Count != 0 ||
            await reconnected.Create(source, "independent")! != "TransferFinished" || !owner.IsBusy)
            throw new InvalidOperationException("A new view restored prior results or a new connection released old ownership.");
        if (reopened.Create(source, "later") is not null)
            throw new InvalidOperationException("Reopened view admitted a mutation during pending I/O.");
        var retired = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        owner.Changed += () => { if (!owner.IsBusy) retired.TrySetResult(); };
        provider.SetResult();
        await retired.Task.WaitAsync(TimeSpan.FromSeconds(5));
        if (await reopened.Create(source, "later")! != "TransferFinished")
            throw new InvalidOperationException("Provider completion did not reopen admission.");

        var faults = new ControlledFiles { FailManyCleanups = true };
        var reported = new FileOperations(faults, new FileOperationOwnership(), CancellationToken.None);
        var liveResults = reported.Results;
        bool observedDisplacement = false;
        ((System.Collections.Specialized.INotifyCollectionChanged)liveResults).CollectionChanged += (_, change) =>
        {
            observedDisplacement |= change.Action == System.Collections.Specialized.NotifyCollectionChangedAction.Remove;
            if (liveResults.Take(Math.Max(0, liveResults.Count - 1)).Any(entry => entry.Reason == "TransferResultsLimit"))
                throw new InvalidOperationException("The omission notice was followed by a result.");
        };
        var batch = Enumerable.Range(0, 35).Select(index =>
        {
            string name = index == 34 ? "unknown" : index >= 22 ? $"cleanup{index}" : $"ordinary{index}";
            return new TransferItem(new TransferPath(name), name, name, ControlledFiles.File);
        }).ToArray();
        if (await reported.Copy(batch, source, _ => ValueTask.FromResult(TransferChoice.Overwrite))! != "SftpUnknownOutcome")
            throw new InvalidOperationException("The uncertain rename did not stop the transfer.");
        var unresolved = reported.UnresolvedForClose();
        if (unresolved.Length != 13 || unresolved.Count(entry => entry.Reason == "TransferTemporaryRemains") != 12 ||
            unresolved.Count(entry => entry.Reason == "SftpUnknownOutcome" && entry.Path == "out/unknown") != 1 ||
            !ReferenceEquals(liveResults, reported.Results) || !observedDisplacement ||
            liveResults.Last().Reason != "TransferResultsLimit")
            throw new InvalidOperationException("The latest result budget omitted an unresolved path.");
        await CheckMoveSafetyAsync(root);
        await CheckListingRecoveryAsync();
        await CheckDeferredRetryChildrenAsync();
        await CheckInterruptedRetryEvidenceAsync();
        await CheckPartialDirectoryRebuildAsync();
        await CheckDeferredDirectorySizesAsync();
        await CheckRestoredRetryChildrenAsync();
        await CheckRetainedDirectoryBudgetAsync();
        await CheckInterruptedRetryBudgetAsync();
        await CheckMoveHistoryConflictAsync();
        await CheckRetryDirectoryListingAsync();
        await CheckCopyPreparationTimesAsync();
        await CheckCopyPlanningFailuresAsync();
        await CheckInitialFolderEvidenceAsync();
        await CheckMoveUsesReadEvidenceAsync();
        await CheckMoveFinalDestinationAsync();
        await CheckRetryListingTimesAndCapacityAsync();
        await CheckRetryMetadataEvidenceAsync();
        await CheckRetryDuplicateListingsAndRetainedNamesAsync();
        Console.WriteLine("PASS CheckFileOperations");
    }

    private static async Task CheckDeferredRetryChildrenAsync()
    {
        ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var target = new TransferPath("out");
        var parent = new TransferPath("/retained"u8.ToArray());
        var child = new TransferPath("/retained/child"u8.ToArray()) { ParentPath = parent };
        var leaf = new TransferPath("/retained/child/leaf"u8.ToArray()) { ParentPath = child };
        var folder = new TransferItem(parent, "retained", "retained", ControlledFiles.Directory);
        var leafItem = new TransferItem(leaf, "leaf", "leaf", ControlledFiles.File);

        foreach (bool failParentAgain in new[] { false, true })
        {
            var listedChild = new TransferItem(child, "child", "child", ControlledFiles.File with { Size = 100 });
            var io = new ControlledFiles
            {
                StageBytes = failParentAgain ? 100 : 60,
                EnforceStagedLength = true,
                CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
                ListOverride = (_, _) => Task.FromResult(new[] { listedChild }),
                Inspect = path => path.SamePath(parent) ? ControlledFiles.Directory :
                    path.Local == "out/retained" ? null : ControlledFiles.File with { Size = null },
            };
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            await operations.Copy([folder], target, Approve)!;
            listedChild = listedChild with { Attributes = listedChild.Attributes with { Size = null } };
            io.InspectAsync = (path, _) => path.SamePath(child)
                ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Permission))
                : Task.FromResult(io.Inspect(path));
            if (!failParentAgain) io.CreateFolder = null;
            await operations.Retry(Approve)!;
            if (!operations.CanRetry || !operations.Results.Any(entry =>
                    entry.Path == "out/retained/child" && entry.Reason == "SftpPermission"))
                throw new InvalidOperationException("Retry planning did not retain the denied child.");

            io.InspectAsync = null;
            io.CreateFolder = null;
            await operations.Retry(Approve)!;
            if (!io.Staged.SequenceEqual(["/retained/child"]) || io.SizeBeforeStage != (null, 100L) ||
                io.CommitCount != (failParentAgain ? 1 : 0) ||
                operations.Results.Count(entry => entry.Path == "out/retained/child" &&
                    entry.Reason == (failParentAgain ? "TransferDone" : "SftpSourceChanged")) != 1)
                throw new InvalidOperationException("Retry lost the child's size or staged a child already covered by its parent.");
        }

        foreach (TransferKind recovered in new[] { TransferKind.File, TransferKind.Directory, TransferKind.Link, TransferKind.Unknown })
        {
            TransferItem[] entries = [];
            var io = new ControlledFiles
            {
                CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
                ListOverride = (path, _) => Task.FromResult(path.SamePath(parent) ? entries : new[] { leafItem }),
                Inspect = path => path.SamePath(parent) ? ControlledFiles.Directory :
                    path.SamePath(child) ? ControlledFiles.File with { Kind = recovered } :
                    path.Local is "out/retained" or "out/retained/child" ? null : ControlledFiles.File,
            };
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            await operations.Copy([folder], target, Approve)!;
            entries = [new(child, "child", "child", new TransferAttributes(TransferKind.Unknown, null, null))];
            io.CreateFolder = null;
            io.InspectAsync = (path, _) => path.SamePath(child)
                ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Permission))
                : Task.FromResult(io.Inspect(path));
            await operations.Retry(Approve)!;
            if (!operations.CanRetry) throw new InvalidOperationException("Retry did not retain the child with an unknown kind.");
            io.InspectAsync = null;
            await operations.Retry(Approve)!;
            if (recovered is TransferKind.Link or TransferKind.Unknown)
            {
                if (io.Staged.Count != 0 || operations.CanRetry || operations.Results is not
                    [{ Path: "out/retained", Reason: "TransferDone" }, { Path: "out/retained/child", Reason: "TransferSkippedType" }])
                    throw new InvalidOperationException("A child of an unsupported kind remained eligible for retry.");
                continue;
            }
            string expectedSource = recovered == TransferKind.Directory ? "/retained/child/leaf" : "/retained/child";
            if (!io.Staged.SequenceEqual([expectedSource]) || operations.CanRetry ||
                !operations.Results.Any(entry => entry.Path == "out/retained/child" && entry.Reason == "TransferDone"))
                throw new InvalidOperationException($"Retry could not copy a child resolved to {recovered}.");
        }
    }

    private static async Task CheckPartialDirectoryRebuildAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/rebuild"u8.ToArray());
        var file = new TransferPath("/rebuild/file"u8.ToArray()) { ParentPath = parent };
        var sibling = new TransferPath("/rebuild/sibling"u8.ToArray()) { ParentPath = parent };
        var folder = new TransferItem(parent, "rebuild", "rebuild", ControlledFiles.Directory);
        var fileItem = new TransferItem(file, "file", "file", ControlledFiles.File with { Size = null });
        var siblingItem = new TransferItem(sibling, "sibling", "sibling", fileItem.Attributes);
        var target = new TransferPath("out");
        var io = new ControlledFiles
        {
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
            EnforceStagedLength = true,
            StageBytes = 60,
            Inspect = path => path.SamePath(parent) ? ControlledFiles.Directory :
                path.Local == "out/rebuild" ? null : fileItem.Attributes,
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([folder], target, Approve)!;
        io.InspectAsync = (path, _) => path.SamePath(sibling)
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout))
            : Task.FromResult(io.Inspect(path));
        foreach (long listedSize in new[] { 60L, 100L })
        {
            io.Children = [siblingItem, fileItem with { Attributes = fileItem.Attributes with { Size = listedSize } }];
            if (await operations.Retry(Approve)! != "SftpTimeout")
                throw new InvalidOperationException("The rebuild did not stop on the first child's timeout.");
        }
        io.InspectAsync = null;
        io.Children = [fileItem];
        io.CreateFolder = null;
        await operations.Retry(Approve)!;
        if (io.SizeBeforeStage != (null, 100L) || io.CommitCount != 0 ||
            !operations.Results.Any(entry => entry.Path == "out/rebuild/file" && entry.Reason == "SftpSourceChanged") ||
            !operations.Results.Any(entry => entry.Path == "out/rebuild/sibling" && entry.Reason == "SftpMissing"))
            throw new InvalidOperationException("Retry lost a size or the result of a previously failed child that disappeared.");
        io.Children = [fileItem, siblingItem];
        io.StageBytes = 100;
        await operations.Retry(Approve)!;
        if (operations.Results.Count(entry => entry.Path == "out/rebuild/sibling" && entry.Reason == "TransferDone") != 1)
            throw new InvalidOperationException("A restored child was no longer eligible for retry.");

        var sub = new TransferPath("/rebuild/sub"u8.ToArray()) { ParentPath = parent };
        var grandchild = new TransferPath("/rebuild/sub/member"u8.ToArray()) { ParentPath = sub };
        var subItem = new TransferItem(sub, "sub", "sub", ControlledFiles.Directory);
        var grandchildItem = new TransferItem(grandchild, "member", "member", ControlledFiles.File);
        io = new ControlledFiles
        {
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
            Inspect = path => path.SamePath(parent) || path.SamePath(sub) ? ControlledFiles.Directory :
                path.Local == "out/rebuild" ? null : ControlledFiles.File,
        };
        operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([folder], target, Approve)!;
        io.ListOverride = (path, _) => Task.FromResult(path.SamePath(parent) ? new[] { subItem } : new[] { grandchildItem });
        io.InspectAsync = (path, _) => path.SamePath(grandchild)
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout))
            : Task.FromResult(io.Inspect(path));
        if (await operations.Retry(Approve)! != "SftpTimeout")
            throw new InvalidOperationException("The nested retry did not preserve the grandchild timeout.");
        var checkingSubfolder = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        io.InspectAsync = async (path, token) =>
        {
            if (path.SamePath(sub))
            {
                checkingSubfolder.TrySetResult();
                await Task.Delay(Timeout.Infinite, token);
            }
            return io.Inspect(path);
        };
        Task<string> cancelled = operations.Retry(Approve)!;
        await checkingSubfolder.Task.WaitAsync(TimeSpan.FromSeconds(5));
        operations.Cancel();
        if (await cancelled != "TransferCancelled" || operations.Results is not
            [{ Path: "out/rebuild", Reason: "TransferUnfinished" },
             { Path: "out/rebuild/sub", Reason: "TransferUnfinished" },
             { Path: "out/rebuild/sub/member", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("A partial listing hid an earlier failed grandchild on cancellation.");
    }

    private static async Task CheckDeferredDirectorySizesAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var root = new TransferPath("/root"u8.ToArray());
        var sub = new TransferPath("/root/sub"u8.ToArray()) { ParentPath = root };
        var member = new TransferPath("/root/sub/member"u8.ToArray()) { ParentPath = sub };
        var sibling = new TransferPath("/root/sub/sibling"u8.ToArray()) { ParentPath = sub };
        var rootItem = new TransferItem(root, "root", "root", ControlledFiles.Directory);
        var subItem = new TransferItem(sub, "sub", "sub", ControlledFiles.Directory);
        var unknownSize = ControlledFiles.File with { Size = null };
        var memberItem = new TransferItem(member, "member", "member", unknownSize);
        var siblingItem = new TransferItem(sibling, "sibling", "sibling", unknownSize);
        var io = new ControlledFiles
        {
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
            EnforceStagedLength = true,
            StageBytes = 60,
            Inspect = path => path.SamePath(root) || path.SamePath(sub) ? ControlledFiles.Directory :
                path.Local is "out/root" or "out/root/sub" ? null : unknownSize,
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([rootItem], new TransferPath("out"), Approve)!;
        io.ListOverride = (path, _) => Task.FromResult(path.SamePath(root) ? new[] { subItem } : new[] { memberItem, siblingItem });
        io.InspectAsync = (path, _) => path.SamePath(sibling)
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout))
            : Task.FromResult(path.SamePath(member) ? unknownSize with { Size = 100 } : io.Inspect(path));
        if (await operations.Retry(Approve)! != "SftpTimeout")
            throw new InvalidOperationException("The nested listing did not stop after observing the member's size.");

        io.InspectAsync = null;
        io.CreateFolder = null;
        io.ListOverride = (path, _) => path.SamePath(root) ? Task.FromResult(new[] { subItem }) :
            Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission));
        await operations.Retry(Approve)!;
        if (!operations.Results.Any(entry => entry.Path == "out/root/sub" && entry.Reason == "SftpPermission"))
            throw new InvalidOperationException("The nested folder was not deferred after the access error.");
        io.ListOverride = (_, _) => Task.FromResult(new[] { memberItem });
        await operations.Retry(Approve)!;
        if (io.CommitCount != 0 || io.SizeBeforeStage != (null, 100L) ||
            !operations.Results.Any(entry => entry.Path == "out/root/sub/member" && entry.Reason == "SftpSourceChanged"))
            throw new InvalidOperationException("A deferred subfolder lost its member's size or published a short file.");
    }

    private static async Task CheckRestoredRetryChildrenAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var root = new TransferItem(new TransferPath("root"), "root", "root", ControlledFiles.Directory);
        var sub = new TransferItem(new TransferPath("root/sub"), "sub", "sub", ControlledFiles.Directory);
        var memberPath = new TransferPath("/root/sub/member"u8.ToArray())
            { ParentPath = new TransferPath("/root/sub"u8.ToArray()) };
        var member = new TransferItem(memberPath, "member", "member",
            ControlledFiles.File with { Size = 100 });
        var other = new TransferItem(new TransferPath("other"), "other", "other", ControlledFiles.Directory);
        var target = new TransferPath("out");
        static Task Deny(TransferPath _, CancellationToken __) => Task.FromException(new SftpException(SftpFailure.Permission));
        TransferAttributes? Stat(TransferPath path) => path.Local switch
        {
            "root" or "root/sub" or "other" => ControlledFiles.Directory,
            "out/root" or "out/root/sub" or "out/other" => null,
            _ => ControlledFiles.File with { Size = null },
        };

        foreach (long bytes in new[] { 100L, 60L })
        {
            var io = new ControlledFiles { Inspect = Stat, CreateFolder = Deny, StageBytes = bytes, EnforceStagedLength = true };
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            await operations.Copy([root], target, Approve)!;
            io.ListOverride = (path, _) => Task.FromResult(path.SamePath(root.Path) ? new[] { sub } : new[] { member });
            io.InspectAsync = (path, _) => path.SamePath(member.Path)
                ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Permission))
                : Task.FromResult(Stat(path));
            await operations.Retry(Approve)!;

            io.InspectAsync = null;
            io.ListOverride = (path, _) => Task.FromResult(path.SamePath(root.Path) ? new[] { sub } : []);
            io.CreateFolder = (path, token) => path.Local == "out/root/sub" ? Deny(path, token) : Task.CompletedTask;
            await operations.Retry(Approve)!;
            if (!operations.Results.Any(entry => entry.Path == "out/root/sub/member" && entry.Reason == "SftpMissing") ||
                !operations.Results.Any(entry => entry.Path == "out/root/sub" && entry.Reason == "SftpPermission"))
                throw new InvalidOperationException("The restored-child test did not leave the folder and missing child eligible for retry.");

            io.CreateFolder = null;
            io.ListOverride = (_, _) => Task.FromResult(new[] { member with { Attributes = member.Attributes with { Size = null } } });
            await operations.Retry(Approve)!;
            if (!io.Staged.SequenceEqual(["/root/sub/member"]) || io.CommitCount != (bytes == 100 ? 1 : 0) ||
                operations.Results.Count(entry => entry.Path == "out/root/sub/member" &&
                    entry.Reason == (bytes == 100 ? "TransferDone" : "SftpSourceChanged")) != 1)
                throw new InvalidOperationException("A restored child was retried separately from its rebuilt parent.");
        }

        static TransferItem[] Members(string folder) => Enumerable.Range(0, 26_000).Select(index =>
            new TransferItem(new TransferPath($"{folder}/{index}"), index.ToString(), index.ToString(), ControlledFiles.File)).ToArray();
        TransferItem[] retained = Members("root/sub");
        TransferItem[] fresh = Members("other");
        var planningIo = new ControlledFiles
        {
            Inspect = Stat,
            CreateFolder = Deny,
            ListOverride = (path, _) => Task.FromResult(path.Local switch { "root" => new[] { sub }, "root/sub" => retained, _ => [] }),
        };
        var planning = new FileOperations(planningIo, new FileOperationOwnership(), CancellationToken.None);
        await planning.Copy([root, other], target, Approve)!;
        planningIo.ListOverride = (path, _) => path.Local == "root/sub"
            ? Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission))
            : Task.FromResult(path.Local == "root" ? new[] { sub } : []);
        await planning.Retry(Approve)!;
        planningIo.ListOverride = (path, _) => Task.FromResult(path.Local == "other" ? fresh : []);
        if (await planning.Retry(Approve)! != "SftpCapacity" ||
            planning.Results.Count(entry => entry.Path == "out/root/sub" && entry.Reason == "SftpMissing") != 1 ||
            !planning.Results.Any(entry => entry.Path == "out/other" && entry.Reason == "SftpCapacity"))
            throw new InvalidOperationException("The planning limit did not include the missing folder's retained children.");
    }

    private static async Task CheckRetainedDirectoryBudgetAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        static TransferItem Item(string path, TransferAttributes attributes) =>
            new(new TransferPath(path), path[(path.LastIndexOf('/') + 1)..], path, attributes);
        TransferItem other = Item("other", ControlledFiles.Directory);
        TransferItem root = Item("root", ControlledFiles.Directory);
        TransferItem[] directories = Enumerable.Range(0, 13_000).Select(index =>
            Item($"root/d{index}", ControlledFiles.Directory)).Append(Item("root/stop", ControlledFiles.File)).ToArray();
        TransferItem[] flat = Enumerable.Range(0, 26_000).Select(index => Item($"other/f{index}", ControlledFiles.File)).ToArray();
        var io = new ControlledFiles
        {
            Inspect = path => path.Local switch
            {
                "out/other" or "out/root" => null,
                "other" or "root" => ControlledFiles.Directory,
                { } name when name.StartsWith("root/d", StringComparison.Ordinal) && !name.EndsWith("/file", StringComparison.Ordinal)
                    => ControlledFiles.Directory,
                _ => ControlledFiles.File,
            },
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([other, root], new TransferPath("out"), Approve)!;
        io.ListOverride = (path, _) => path.Local switch
        {
            "other" => Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission)),
            "root" => Task.FromResult(directories),
            _ => Task.FromResult(new[] { Item($"{path.Local}/file", ControlledFiles.File) }),
        };
        io.InspectAsync = (path, _) => path.Local == "root/stop"
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout))
            : Task.FromResult(io.Inspect(path));
        if (await operations.Retry(Approve)! != "SftpTimeout")
            throw new InvalidOperationException("The evidence scan did not reach the final interrupted item.");
        io.InspectAsync = null;
        io.ListOverride = (path, _) => path.Local == "other" ? Task.FromResult(flat) :
            Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission));
        if (await operations.Retry(Approve)! != "SftpCapacity" ||
            !operations.Results.Any(entry => entry.Path == "out/root" && entry.Reason == "SftpCapacity"))
            throw new InvalidOperationException("The retry budget excluded the directories retaining size evidence.");
    }

    private static async Task CheckMoveHistoryConflictAsync()
    {
        var root = new TransferPath("/move"u8.ToArray());
        var child = new TransferPath("/move/file"u8.ToArray()) { ParentPath = root };
        int renames = 0;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            Inspect = path => path.SamePath(root) ? ControlledFiles.Directory :
                path.SamePath(child) ? ControlledFiles.File with { Size = 60 } : null,
            Children = [new(child, "file", "file", ControlledFiles.File with { Size = 100 })],
            RenameOverride = (_, _, _) => { renames++; return Task.CompletedTask; },
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.MoveToFolder([new(root, "move", "move", ControlledFiles.Directory)],
            new TransferPath("/target"u8.ToArray()))!;
        if (renames != 0 || operations.Results is not [{ Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("A same-pane move proceeded after history detected changed source attributes.");
        io.Inspect = path => path.SamePath(root) ? ControlledFiles.Directory : null;
        await operations.MoveToFolder([new(root, "move", "move", ControlledFiles.Directory)],
            new TransferPath("/target"u8.ToArray()))!;
        if (renames != 0 || operations.Results is not [{ Reason: "SftpMissing" }])
            throw new InvalidOperationException("A same-pane move proceeded after a listed child vanished.");
    }

    private static async Task CheckRetryDirectoryListingAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/source"u8.ToArray());
        var dir = new TransferPath("/source/dir"u8.ToArray()) { ParentPath = parent };
        var file = new TransferPath("/source/file"u8.ToArray()) { ParentPath = parent };
        var child = new TransferPath("/source/dir/child"u8.ToArray()) { ParentPath = dir };
        var folder = new TransferItem(dir, "dir", "dir", ControlledFiles.Directory);
        var sibling = new TransferItem(file, "file", "file", ControlledFiles.File);
        var nested = new TransferItem(child, "child", "child", ControlledFiles.File);
        foreach (bool link in new[] { false, true })
        foreach (TransferItem[] selection in new[] { new[] { folder, sibling }, new[] { sibling, folder } })
        {
            TransferItem[] listing = link ? [sibling, folder with { Attributes = new(TransferKind.Link, null, null) }] : [sibling];
            int folderReads = 0;
            var io = new ControlledFiles
            {
                Inspect = path => path.SamePath(dir) ? ControlledFiles.Directory : path.Local == "out/dir" ? null :
                    path.SamePath(file) ? ControlledFiles.File with { Size = null } : ControlledFiles.File,
                ListOverride = (path, _) => path.SamePath(parent) ? Task.FromResult(listing) : ++folderReads == 1
                    ? Task.FromResult(new[] { nested }) : Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Capacity)),
                CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
                BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
            };
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            await operations.Copy(selection, new TransferPath("out"), Approve)!;
            io.CreateFolder = null;
            io.BeforeFinishingStage = null;
            io.Staged.Clear();
            await operations.Retry(Approve)!;
            if (!io.Staged.SequenceEqual(["/source/file"]) || io.CommitCount != 1 || folderReads != 1 ||
                !operations.Results.Any(entry => entry.Path == "out/dir" && entry.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException("Retry copied a directory that the shared parent listing no longer showed as a directory.");
        }
    }

    private static async Task CheckCopyPreparationTimesAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/source"u8.ToArray());
        var path = new TransferPath("/source/file"u8.ToArray()) { ParentPath = parent };
        var attributes = ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch };
        var item = new TransferItem(path, "file", "file", attributes);
        var destination = new TransferPath("out");
        foreach (bool retry in new[] { false, true })
        {
            var io = new ControlledFiles { Inspect = _ => attributes };
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            if (retry)
            {
                io.BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission));
                await operations.Copy([item], destination, Approve)!;
                io.BeforeFinishingStage = null;
                io.Staged.Clear();
            }
            int sourceQueries = 0;
            io.Inspect = candidate => candidate.SamePath(path) && ++sourceQueries > 1
                ? attributes with { Modified = attributes.Modified!.Value.AddSeconds(1) } : attributes;
            await (retry ? operations.Retry(Approve) : operations.Copy([item], destination, Approve))!;
            if (io.Staged.Count != 0 || io.CommitCount != 0 ||
                operations.Results is not [{ Reason: "SftpSourceChanged" }])
                throw new InvalidOperationException("Copy execution ignored a source time that changed after planning.");
        }

        var listed = new ControlledFiles { Inspect = _ => attributes with { Size = 3 } };
        var listedOperations = new FileOperations(listed, new FileOperationOwnership(), CancellationToken.None);
        await listedOperations.Copy([item], destination, Approve)!;
        if (!listedOperations.CanRetry || listed.CommitCount != 0 ||
            listedOperations.Results is not [{ Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("A file whose size conflicted during initial planning could not be retried.");
        listed.Children = [item with { Attributes = item.Attributes with { Size = 3 } }];
        listed.Inspect = candidate => candidate.SamePath(path) ? attributes with { Size = null, Modified = null } : attributes;
        DateTimeOffset? confirmedTime = null;
        await listedOperations.Retry(question =>
        {
            if (question.Kind == TransferQuestionKind.Overwrite) confirmedTime = question.Source?.Attributes.Modified;
            return Approve(question);
        })!;
        if (confirmedTime != attributes.Modified || listed.CommitCount != 1)
            throw new InvalidOperationException("Retry did not use the current listing's time in overwrite confirmation.");
    }

    private static async Task CheckCopyPlanningFailuresAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var output = new TransferPath("out");
        var local = new TransferPath("source");
        var stable = ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch, LocalIdentity = (1, Guid.NewGuid()) };
        var replacement = stable with { LocalIdentity = (1, Guid.NewGuid()) };
        var selected = new TransferItem(local, "source", "source", stable);
        int sourceStats = 0;
        var io = new ControlledFiles
        {
            Inspect = path => path.SamePath(local) ? (++sourceStats == 1 ? stable : replacement) : stable,
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([selected], new TransferPath("/target"u8.ToArray()), Approve)!;
        if (io.Staged.Count != 0 || io.CommitCount != 0 || operations.Results is not [{ Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("Copy published a local source replaced with a different file ID.");

        var remote = new TransferItem(new TransferPath("/source"u8.ToArray()), "source", "source", ControlledFiles.File);
        bool appeared = false;
        io = new ControlledFiles
        {
            Inspect = path => path.Local == "out/source" && !appeared ? null : ControlledFiles.File,
            StageReportedModified = DateTimeOffset.UnixEpoch,
            BeforeFinishingStage = _ => { appeared = true; return Task.CompletedTask; },
        };
        operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        DateTimeOffset? shown = null;
        await operations.Copy([remote], output, question =>
        {
            if (question.Kind == TransferQuestionKind.Overwrite) shown = question.Source?.Attributes.Modified;
            return Approve(question);
        })!;
        if (shown != io.StageReportedModified || io.CommitCount != 1)
            throw new InvalidOperationException("Overwrite confirmation lost the timestamp learned during staging.");

        var folder = new TransferItem(new TransferPath("/folder"u8.ToArray()), "folder", "folder", ControlledFiles.Directory);
        io = new ControlledFiles
        {
            Inspect = path => path.SamePath(folder.Path) ? ControlledFiles.Directory : null,
            ListOverride = (_, _) => Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission)),
        };
        operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([folder], output, Approve)!;
        if (!operations.CanRetry || operations.Results is not [{ Reason: "SftpPermission" }])
            throw new InvalidOperationException("A folder denied during initial enumeration could not be retried.");
        io.ListOverride = null;
        if (await operations.Retry(Approve)! != "TransferFinished" ||
            operations.Results is not [{ Path: "out/folder", Reason: "TransferDone" }])
            throw new InvalidOperationException("Retry did not process the folder after enumeration access was restored.");

        var firstStat = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        io.InspectAsync = async (_, token) =>
        {
            firstStat.TrySetResult();
            await Task.Delay(Timeout.Infinite, token);
            return null;
        };
        var second = new TransferItem(new TransferPath("second"), "second", "second", stable);
        Task<string> pending = operations.Copy([selected, second], output, Approve)!;
        await firstStat.Task.WaitAsync(TimeSpan.FromSeconds(5));
        operations.Cancel();
        if (await pending != "TransferCancelled" || operations.Results is not
            [{ Path: "out/source", Reason: "TransferUnfinished" }, { Path: "out/second", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("Cancelling initial planning did not retain both unfinished file results.");
    }

    private static async Task CheckInitialFolderEvidenceAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var root = new TransferPath("/folder"u8.ToArray());
        var destination = new TransferPath("out");
        var folder = new TransferItem(root, "folder", "folder", ControlledFiles.Directory);
        var known = new TransferItem(new TransferPath("/folder/a"u8.ToArray()) { ParentPath = root }, "a", "a",
            ControlledFiles.File with { Size = 100 });
        var timeout = new TransferItem(new TransferPath("/folder/b"u8.ToArray()) { ParentPath = root }, "b", "b", ControlledFiles.File);
        var unknown = known with { Attributes = known.Attributes with { Size = null } };
        var io = new ControlledFiles
        {
            Inspect = path => path.SamePath(root) || path.Local == "out/folder" ? ControlledFiles.Directory : unknown.Attributes,
            Children = [timeout, known],
            EnforceStagedLength = true,
            StageBytes = 60,
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        io.InspectAsync = (path, _) => path.SamePath(timeout.Path)
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout)) : Task.FromResult(io.Inspect(path));
        if (await operations.Copy([folder], destination, Approve)! != "SftpTimeout" || !operations.CanRetry)
            throw new InvalidOperationException("The initial folder timeout did not leave a retryable plan.");
        io.InspectAsync = null;
        io.Children = [unknown];
        await operations.Retry(Approve)!;
        if (io.CommitCount != 0 || io.SizeBeforeStage != (null, 100L) ||
            !operations.Results.Any(entry => entry is { Path: "out/folder/a", Reason: "SftpSourceChanged" }))
            throw new InvalidOperationException("Retry published a short child after interrupted initial planning discarded its size.");

        var initialTime = ControlledFiles.Directory with { Modified = DateTimeOffset.UnixEpoch };
        int sourceStats = 0;
        int creates = 0;
        io = new ControlledFiles
        {
            Inspect = path => path.SamePath(root) ? initialTime with
                { Modified = initialTime.Modified!.Value.AddSeconds(sourceStats++) } : null,
            CreateFolder = (_, _) => { creates++; return Task.CompletedTask; },
        };
        operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([folder with { Attributes = initialTime }], destination, Approve)!;
        if (creates != 0 || operations.Results is not [{ Path: "out/folder", Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("Copy used an obsolete plan for a changed folder.");

        var first = new TransferItem(new TransferPath("first"), "first", "first", ControlledFiles.File);
        var last = new TransferItem(new TransferPath("last"), "last", "last", ControlledFiles.File);
        io.Inspect = path => path.SamePath(root) ? ControlledFiles.Directory : ControlledFiles.File;
        io.ListOverride = (_, _) => Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Capacity));
        if (await operations.Copy([first, folder, last], destination, Approve)! != "SftpCapacity" ||
            io.CommitCount != 0 || creates != 0 ||
            operations.Results is not [{ Path: "out/folder", Reason: "SftpCapacity" },
                { Path: "out/first", Reason: "TransferUnfinished" }, { Path: "out/last", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("Initial planning capacity did not identify the folder and unfinished selections.");

        io.SupportsHistory = true;
        int targetStats = 0;
        io.InspectAsync = (path, _) => path.Local == "out/first" && ++targetStats == 1
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout))
            : Task.FromResult(io.Inspect(path));
        if (await operations.Copy([first, last], destination, Approve)! != "SftpTimeout" ||
            io.CommitCount != 0 || targetStats != 1 ||
            operations.Results is not [{ Path: "out/first", Reason: "SftpTimeout" },
                { Path: "out/last", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("Initial copy continued after a timeout during destination preflight.");
    }

    private static async Task CheckMoveUsesReadEvidenceAsync()
    {
        var time = DateTimeOffset.UnixEpoch;
        var parent = new TransferPath("/folder"u8.ToArray());
        var path = new TransferPath("/folder/file"u8.ToArray()) { ParentPath = parent };
        var verified = ControlledFiles.File with { Size = 60, Modified = time };
        foreach (bool merge in new[] { false, true })
        {
            var incomplete = verified with { Size = null, Modified = merge ? null : time };
            var selected = new TransferItem(path, "file", "file", incomplete);
            var io = new ControlledFiles { StageBytes = 60, StageReportedSize = 60, StageReportedModified = time };
            var directory = ControlledFiles.Directory with { LocalIdentity = (1, Guid.NewGuid()) };
            io.Inspect = candidate => candidate.SamePath(path) ? (io.Staged.Count == 0 ? incomplete : verified) :
                candidate.SamePath(parent) || candidate.Local == "out/folder" ? directory : verified with { LocalIdentity = (2, Guid.Empty) };
            io.ListOverride = (_, _) => Task.FromResult(io.Removed.Contains("/folder/file") ? [] : new[] { selected });
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            TransferItem root = merge ? new(parent, "folder", "folder", directory) : selected;
            await operations.Move([root], new TransferPath("out"), _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            if (!io.Removed.Contains("/folder/file") || io.ExpectedMoveSource != verified ||
                !operations.Results.Any(entry => entry is { Path: "/folder/file", Reason: "TransferMoved" }))
                throw new InvalidOperationException("Move did not use attributes learned while copying the verified source.");
        }
    }

    private static async Task CheckMoveFinalDestinationAsync()
    {
        var sourcePath = new TransferPath("source");
        var parent = new TransferPath("/out"u8.ToArray());
        var targetPath = new TransferPath("/out/file"u8.ToArray()) { ParentPath = parent };
        var time = DateTimeOffset.FromUnixTimeSeconds(901);
        var expected = ControlledFiles.File with { Size = 60, Modified = time };
        var source = new TransferItem(sourcePath, "file", "file", expected);
        foreach (string variant in new[] { "shortened", "unknown-time", "listed-size" })
        {
            int targetStats = 0;
            int lists = 0;
            bool published = false;
            var io = new ControlledFiles
            {
                StageBytes = 60,
                ChildOverride = (directory, name) =>
                    new TransferPath(System.Text.Encoding.UTF8.GetBytes($"/out/{name}")) { ParentPath = directory },
                RenameOverride = (_, _, _) => { published = true; return Task.CompletedTask; },
                StagedHandleAttributes = expected with { Modified = null },
                ListOverride = (_, _) =>
                {
                    lists++;
                    return Task.FromResult(new[] { new TransferItem(targetPath, "file", "file",
                        variant == "unknown-time" ? expected with { Modified = null } : expected) });
                },
            };
            io.Inspect = path =>
            {
                if (path.SamePath(targetPath))
                {
                    if (!published) return null;
                    targetStats++;
                    return variant switch
                    {
                        "shortened" => expected with { Size = targetStats == 1 ? 60 : 12 },
                        "unknown-time" => expected with { Modified = null },
                        _ => expected with { Size = null },
                    };
                }
                return variant == "unknown-time" && path.Remote is not null ? expected with { Modified = null } : expected;
            };
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            await operations.Move([source], parent, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            bool shouldMove = variant == "listed-size";
            if (!published || io.Removed.Contains("source") != shouldMove ||
                operations.Results.Any(entry => entry.Reason == "TransferMoved") != shouldMove ||
                !shouldMove && !operations.Results.Any(entry => entry.Reason == "TransferMoveSourceRetained") ||
                variant != "shortened" && lists != 1)
                throw new InvalidOperationException($"Move made the wrong decision with final destination attributes ({variant}).");
        }
    }

    private static async Task CheckRetryListingTimesAndCapacityAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/shared"u8.ToArray());
        var file = new TransferPath("/shared/file"u8.ToArray()) { ParentPath = parent };
        var folder = new TransferPath("/shared/folder"u8.ToArray()) { ParentPath = parent };
        var listedTime = DateTimeOffset.FromUnixTimeSeconds(901);
        var selected = new TransferItem(file, "file", "file", ControlledFiles.File with { Modified = listedTime });
        var selectedFolder = new TransferItem(folder, "folder", "folder", ControlledFiles.Directory with { Modified = listedTime });
        var output = new TransferPath("out");
        int folderStats = 0;
        var io = new ControlledFiles
        {
            Inspect = path => path.Local == "out/folder" ? null : path.SamePath(folder) ?
                ControlledFiles.Directory : ControlledFiles.File,
            ListOverride = (path, _) => Task.FromResult(path.SamePath(parent) ? new[] { selected, selectedFolder } : []),
            BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([selectedFolder, selected], output, Approve)!;
        io.BeforeFinishingStage = null;
        io.Inspect = path => path.SamePath(folder)
            ? ControlledFiles.Directory with { Modified = ++folderStats == 1 ? null : listedTime.AddMinutes(1) }
            : path.Local == "out/folder" ? null : ControlledFiles.File;
        int creates = 0;
        io.CreateFolder = (_, _) => { creates++; return Task.CompletedTask; };
        await operations.Retry(Approve)!;
        if (creates != 0 || io.CommitCount != 1 || io.LastStagedAttributes?.Modified != listedTime ||
            !operations.Results.Any(entry => entry is { Path: "out/folder", Reason: "SftpSourceChanged" }))
            throw new InvalidOperationException("Retry lost a parent listing's timestamp for the file or folder.");

        io.Inspect = path => path.SamePath(folder) ? ControlledFiles.Directory : null;
        ClipboardEntry[] clipboard = await operations.CaptureClipboardAsync([selectedFolder], CancellationToken.None);
        io.CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission));
        await operations.Paste(Task.FromResult(clipboard), output, false, false, "copy", Approve, _ => { })!;
        io.CreateFolder = (_, _) => { creates++; return Task.CompletedTask; };
        if (!operations.CanRetry || await operations.Retry(Approve)! != "TransferFinished" || creates != 1 ||
            operations.Results is not [{ Path: "out/folder", Reason: "TransferDone" }])
            throw new InvalidOperationException("Retry treated an omitted path timestamp as a change to a pasted directory.");

        io.Inspect = _ => ControlledFiles.File;
        string longParent = new('p', 20_900);
        TransferItem[] many = Enumerable.Range(0, 460).Select(index =>
            new TransferItem(new TransferPath($"{longParent}/{index}"), index.ToString(), index.ToString(), ControlledFiles.File)).ToArray();
        if (await operations.Copy(many, output, Approve)! != "SftpCapacity" ||
            operations.Results.Count(entry => entry.Reason == "SftpCapacity") != 1 ||
            operations.Results.Count(entry => entry.Reason == "TransferResultsLimit") != 1)
            throw new InvalidOperationException("The initial plan's byte limit did not show its failed item and omitted selections.");
    }

    private static async Task CheckRetryMetadataEvidenceAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/source"u8.ToArray());
        var path = new TransferPath("/source/file"u8.ToArray()) { ParentPath = parent };
        var output = new TransferPath("out");
        var unknown = ControlledFiles.File with { Size = null };
        var selected = new TransferItem(path, "file", "file", unknown);
        var io = new ControlledFiles
        {
            Inspect = candidate => candidate.SamePath(path) ? unknown : ControlledFiles.File,
            StageBytes = 60, EnforceStagedLength = true,
            BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([selected], output, Approve)!;
        io.Inspect = candidate => candidate.SamePath(path) ? unknown with { Size = 100 } : ControlledFiles.File;
        io.ListOverride = (_, _) => Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Timeout));
        if (await operations.Retry(Approve)! != "SftpTimeout" || !operations.CanRetry)
            throw new InvalidOperationException("The parent listing did not interrupt retry preparation.");
        io.ListOverride = (_, _) => Task.FromResult(new[] { selected });
        io.Inspect = candidate => candidate.SamePath(path) ? unknown : ControlledFiles.File;
        io.BeforeFinishingStage = null;
        await operations.Retry(Approve)!;
        if (io.CommitCount != 0 || io.SizeBeforeStage != (null, 100L))
            throw new InvalidOperationException("A timeout getting the parent timestamp discarded the known length.");

        var original = ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch };
        io.Inspect = candidate => candidate.SamePath(path) ? original : null;
        io.FingerprintOverride = (_, _, _) => Task.FromResult(new byte[] { 1 });
        io.BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission));
        ClipboardEntry[] clipboard = await operations.CaptureClipboardAsync([selected with { Attributes = original }], CancellationToken.None);
        await operations.Paste(Task.FromResult(clipboard), output, false, false, "copy", Approve, _ => { })!;
        if (!operations.CanRetry) throw new InvalidOperationException("The paste did not prepare a failed copy for retry.");
        io.Staged.Clear();
        io.BeforeFinishingStage = null;
        io.Inspect = candidate => candidate.SamePath(path) ? original with { Modified = null } : null;
        io.ListOverride = (_, _) => Task.FromResult(new[] { selected with
            { Attributes = original with { Modified = original.Modified!.Value.AddSeconds(1) } } });
        await operations.Retry(Approve)!;
        if (io.Staged.Count != 0 || io.CommitCount != 0 ||
            operations.Results is not [{ Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("Clipboard retry accepted a changed timestamp from the parent listing.");

        var root = new TransferItem(new TransferPath("root"), "root", "root", ControlledFiles.Directory);
        var longDestination = new TransferPath(new string('d', 2_091));
        int targetPaths = 0;
        io = new ControlledFiles
        {
            Inspect = candidate => candidate.SamePath(root.Path) ? ControlledFiles.Directory : null,
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
            ChildOverride = (directory, name) =>
            {
                if (name != "root") targetPaths++;
                return new TransferPath(directory.Local + "/" + name) { ParentPath = directory };
            },
        };
        operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([root], longDestination, Approve)!;
        io.Children = Enumerable.Range(0, 18_000).Select(index => new TransferItem(new TransferPath($"root/{index}"),
            index.ToString(), index.ToString(), ControlledFiles.File)).ToArray();
        if (await operations.Retry(Approve)! != "SftpCapacity" || targetPaths >= io.Children.Length ||
            operations.Results.Count(entry => entry.Reason == "TransferResultsLimit") != 1)
            throw new InvalidOperationException("The retry budget failed to charge long destination paths.");
    }

    private static async Task CheckRetryDuplicateListingsAndRetainedNamesAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/source"u8.ToArray());
        var path = new TransferPath("/source/file"u8.ToArray()) { ParentPath = parent };
        var output = new TransferPath("out");
        TransferAttributes unknown = ControlledFiles.File with { Size = null };
        var selected = new TransferItem(path, "file", "file", unknown);
        var known = selected with { Attributes = unknown with { Size = 100 } };
        foreach (bool reverse in new[] { false, true })
        {
            var io = new ControlledFiles
            {
                Inspect = candidate => candidate.SamePath(path) ? unknown : ControlledFiles.File,
                StageBytes = 60, EnforceStagedLength = true,
                BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
                Children = reverse ? [selected, known] : [known, selected],
            };
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            await operations.Copy([selected], output, Approve)!;
            io.BeforeFinishingStage = null;
            await operations.Retry(Approve)!;
            if (io.CommitCount != 0 || io.SizeBeforeStage != (100L, 100L) ||
                !operations.Results.Any(entry => entry.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException("A duplicate listing row erased a previous size observation.");
        }

        var folder = new TransferItem(parent, "source", "source", ControlledFiles.Directory);
        var prep = new ControlledFiles
        {
            Inspect = candidate => candidate.SamePath(parent) ? ControlledFiles.Directory :
                candidate.Local == "out/source" ? null : ControlledFiles.File,
            Children = [known],
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        prep.InspectAsync = (candidate, _) => candidate.SamePath(path)
            ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Permission))
            : Task.FromResult(prep.Inspect(candidate));
        var retry = new FileOperations(prep, new FileOperationOwnership(), CancellationToken.None);
        await retry.Copy([folder], output, Approve)!;
        prep.InspectAsync = null;
        prep.CaseSensitivity = (candidate, _) => candidate.Local == "out/source"
            ? Task.FromException<bool>(new SftpException(SftpFailure.InvalidName)) : Task.FromResult(true);
        await retry.Retry(Approve)!;
        if (retry.Results is not [{ Path: "out/source", Reason: "SftpInvalidName" },
            { Path: "out/source/file", Reason: "TransferUnfinished" }])
            throw new InvalidOperationException("A preparation failure hid a child already discovered during retry.");

        int childTargets = 0;
        string prefix = new('n', 700);
        var budget = new ControlledFiles
        {
            SupportsHistory = true,
            Inspect = candidate => candidate.SamePath(parent) ? ControlledFiles.Directory : null,
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
            ChildOverride = (directory, name) =>
            {
                if (name != "source") childTargets++;
                return new TransferPath(directory.Local + "/" + name) { ParentPath = directory };
            },
        };
        var limited = new FileOperations(budget, new FileOperationOwnership(), CancellationToken.None);
        await limited.Copy([folder], output, Approve)!;
        budget.Children = Enumerable.Range(0, 5_000).Select(index =>
        {
            string name = prefix + index;
            return new TransferItem(new TransferPath(System.Text.Encoding.UTF8.GetBytes("/source/" + name)) { ParentPath = parent },
                name, name, ControlledFiles.File);
        }).ToArray();
        if (await limited.Retry(Approve)! != "SftpCapacity" || childTargets >= budget.Children.Length ||
            limited.Results.Count(entry => entry.Reason == "TransferResultsLimit") != 1)
            throw new InvalidOperationException("Names and directory membership bypassed the retry planning budget.");
    }

    private static async Task CheckInterruptedRetryBudgetAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var root = new TransferPath("root");
        TransferItem[] Children(string prefix) => Enumerable.Range(0, 30_000).Select(index =>
            new TransferItem(new TransferPath($"root/{prefix}{index}"), $"{prefix}{index}", $"{prefix}{index}",
                ControlledFiles.File with { Size = null })).ToArray();
        var io = new ControlledFiles
        {
            Children = Children("old"),
            Inspect = path => path.SamePath(root) ? ControlledFiles.Directory :
                path.Local == "out/root" ? null : ControlledFiles.File with { Size = null },
            CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
        await operations.Copy([new(root, "root", "root", ControlledFiles.Directory)], new TransferPath("out"), Approve)!;
        io.Children = Children("new");
        io.InspectAsync = (path, _) => path.SamePath(root) ? Task.FromResult(io.Inspect(path)) :
            Task.FromException<TransferAttributes?>(new SftpException(path.Local == "root/new29999"
                ? SftpFailure.Timeout : SftpFailure.Permission));
        string status = await operations.Retry(Approve)!;
        if (status != "SftpCapacity" || io.CommitCount != 0 ||
            !operations.Results.Any(entry => entry is { Path: "out/root", Reason: "SftpCapacity" } or { Reason: "TransferResultsLimit" }))
            throw new InvalidOperationException($"Previously planned children and newly retained failures exceeded the retry budget ({status}).");
    }

    private static async Task CheckInterruptedRetryEvidenceAsync()
    {
        ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var target = new TransferPath("out");
        var parent = new TransferPath("/interrupted"u8.ToArray());
        var child = new TransferPath("/interrupted/child"u8.ToArray()) { ParentPath = parent };
        var folder = new TransferItem(parent, "interrupted", "interrupted", ControlledFiles.Directory);
        var childItem = new TransferItem(child, "child", "child", ControlledFiles.File with { Size = 100 });

        foreach (long? bytes in new long?[] { 100, 60, null })
        {
            TransferItem[] entries = [];
            var io = new ControlledFiles
            {
                StageBytes = bytes,
                EnforceStagedLength = true,
                CreateFolder = (_, _) => Task.FromException(new SftpException(SftpFailure.Permission)),
                ListOverride = (_, _) => Task.FromResult(entries),
                Inspect = path => path.SamePath(parent) ? ControlledFiles.Directory :
                    path.Local == "out/interrupted" ? null : ControlledFiles.File with { Size = null },
            };
            var operations = new FileOperations(io, new FileOperationOwnership(), CancellationToken.None);
            await operations.Copy([folder], target, Approve)!;
            entries = [childItem];
            io.InspectAsync = (path, _) => path.SamePath(child)
                ? Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout))
                : Task.FromResult(io.Inspect(path));
            if (await operations.Retry(Approve)! != "SftpTimeout" || !operations.CanRetry)
                throw new InvalidOperationException("The interrupted folder did not leave retry candidates.");

            if (bytes is null)
            {
                var checkingParent = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
                io.InspectAsync = async (path, token) =>
                {
                    if (path.SamePath(parent))
                    {
                        checkingParent.TrySetResult();
                        await Task.Delay(Timeout.Infinite, token);
                    }
                    return io.Inspect(path);
                };
                Task<string> cancelled = operations.Retry(Approve)!;
                await checkingParent.Task.WaitAsync(TimeSpan.FromSeconds(5));
                operations.Cancel();
                if (await cancelled != "TransferCancelled" || operations.Results is not
                    [{ Path: "out/interrupted", Reason: "TransferUnfinished" },
                     { Path: "out/interrupted/child", Reason: "TransferUnfinished" }])
                    throw new InvalidOperationException("Cancellation before listing hid the covered retry child.");
                continue;
            }
            entries = [childItem with { Attributes = childItem.Attributes with { Size = null } }];
            io.InspectAsync = null;
            io.CreateFolder = null;
            await operations.Retry(Approve)!;
            if (!io.Staged.SequenceEqual(["/interrupted/child"]) || io.SizeBeforeStage != (null, 100L) ||
                io.CommitCount != (bytes == 100 ? 1 : 0))
                throw new InvalidOperationException("A child timed out during rebuild and then ran twice or lost its known size.");
        }

        var beforeDestinationTimeout = new ControlledFiles
        {
            SupportsHistory = true,
            StageBytes = 60,
            EnforceStagedLength = true,
            BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
            Inspect = path => ControlledFiles.File with { Size = path.SamePath(child) ? null : 20 },
        };
        var single = new FileOperations(beforeDestinationTimeout, new FileOperationOwnership(), CancellationToken.None);
        TransferItem withoutSize = childItem with { Attributes = childItem.Attributes with { Size = null } };
        beforeDestinationTimeout.Children = [withoutSize];
        await single.Copy([withoutSize], target, Approve)!;
        beforeDestinationTimeout.InspectAsync = (path, _) => path.SamePath(child)
            ? Task.FromResult<TransferAttributes?>(ControlledFiles.File with { Size = 100 })
            : Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Timeout));
        if (await single.Retry(Approve)! != "SftpTimeout" || !single.CanRetry)
            throw new InvalidOperationException("The destination timeout did not leave the copy eligible for retry.");
        beforeDestinationTimeout.InspectAsync = null;
        beforeDestinationTimeout.BeforeFinishingStage = null;
        await single.Retry(Approve)!;
        if (beforeDestinationTimeout.SizeBeforeStage != (null, 100L) || beforeDestinationTimeout.CommitCount != 0 ||
            single.Results is not [{ Path: "out/child", Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("The destination timeout discarded the source size found in preflight.");
    }

    private static void DisplayFreshListings(FileOperationOwnership owner)
    {
        object window = new();
        owner.OpenListings(window);
        owner.DisplayListing(window, owner.BeginListing(window, remote: false));
        owner.DisplayListing(window, owner.BeginListing(window, remote: true));
        owner.CloseListings(window);
    }

    private static async Task WaitForRetirement(FileOperationOwnership owner)
    {
        var retired = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        void Changed() { if (!owner.IsBusy) retired.TrySetResult(); }
        owner.Changed += Changed;
        try
        {
            Changed();
            await retired.Task.WaitAsync(TimeSpan.FromSeconds(5));
        }
        finally { owner.Changed -= Changed; }
    }

    private static async Task CheckListingRecoveryAsync()
    {
        var owner = new FileOperationOwnership();
        var provider = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        object oldWindow = new(), newWindow = new();
        owner.OpenListings(oldWindow);
        owner.RequireRefresh();
        owner.Track(provider.Task);
        var early = owner.BeginListing(oldWindow, remote: false);
        provider.SetResult();
        await WaitForRetirement(owner);
        var local = owner.BeginListing(oldWindow, remote: false);
        var remote = owner.BeginListing(oldWindow, remote: true);
        owner.DisplayListing(oldWindow, early);
        owner.DisplayListing(oldWindow, remote);
        if (!owner.NeedsRefresh || owner.TryEnter())
            throw new InvalidOperationException("A listing started during pending I/O qualified after retirement.");
        var replacement = owner.BeginListing(oldWindow, remote: true);
        owner.DisplayListing(oldWindow, local);
        owner.DisplayListing(oldWindow, remote);
        if (!owner.NeedsRefresh) throw new InvalidOperationException("A superseded remote listing qualified.");
        owner.DisplayListing(oldWindow, replacement);
        if (owner.NeedsRefresh || !owner.TryEnter())
            throw new InvalidOperationException("Replacing one pane could not recover admission.");
        owner.RequireRefresh();
        owner.Leave();
        local = owner.BeginListing(oldWindow, remote: false);
        owner.DisplayListing(oldWindow, local);
        owner.CloseListings(oldWindow);
        owner.OpenListings(newWindow);
        owner.DisplayListing(newWindow, owner.BeginListing(newWindow, remote: true));
        owner.DisplayListing(oldWindow, local);
        owner.DisplayListing(newWindow, local);
        if (!owner.NeedsRefresh) throw new InvalidOperationException("Evidence carried over from a closed window.");
        owner.DisplayListing(newWindow, owner.BeginListing(newWindow, remote: false));
        if (owner.NeedsRefresh) throw new InvalidOperationException("The new window's pair could not recover admission.");

        owner.RequireRefresh();
        local = owner.BeginListing(newWindow, remote: false);
        remote = owner.BeginListing(newWindow, remote: true);
        var lateProvider = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        owner.Track(lateProvider.Task);
        owner.DisplayListing(newWindow, local);
        owner.DisplayListing(newWindow, remote);
        lateProvider.SetResult();
        await WaitForRetirement(owner);
        if (!owner.NeedsRefresh || owner.TryEnter())
            throw new InvalidOperationException("Listings begun before late provider retirement released mutation admission.");
        owner.DisplayListing(newWindow, owner.BeginListing(newWindow, remote: false));
        owner.DisplayListing(newWindow, owner.BeginListing(newWindow, remote: true));
        if (owner.NeedsRefresh) throw new InvalidOperationException("Fresh reads could not recover after late provider retirement.");
    }

    private static async Task CheckMoveSafetyAsync(string root)
    {
        string local = Path.Combine(root, "move-source.txt");
        File.WriteAllText(local, "original");
        var before = TransferWindowsPath.Stat(local)!;
        File.WriteAllText(local, "modified");
        File.SetLastWriteTimeUtc(local, before.Modified!.Value.UtcDateTime.AddMinutes(1));
        try
        {
            TransferWindowsPath.DeleteMovedSource(local, before);
            throw new InvalidOperationException("Move removed a changed source file.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.SourceChanged) { }
        if (File.ReadAllText(local) != "modified") throw new InvalidOperationException("Move did not retain the changed source.");

        var stamp = new TransferAttributes(TransferKind.File, 1, DateTimeOffset.UnixEpoch);
        var staged = stamp with { LocalIdentity = (1, Guid.NewGuid()) };
        var source = new TransferItem(new TransferPath("/move"u8.ToArray()), "move", "move", stamp);
        foreach (var (loseReply, sameDestination, choice, removesSource) in new[]
        {
            (false, true, TransferChoice.Overwrite, true),
            (false, true, TransferChoice.Skip, false),
            (false, false, TransferChoice.Overwrite, false),
            (true, true, TransferChoice.Overwrite, false),
        })
        {
            int destinationReads = 0;
            var io = new ControlledFiles
            {
                LoseCommit = loseReply,
                Inspect = path => path.Local is null ? stamp :
                    path.Local == "out/move" && ++destinationReads > 2 && !sameDestination
                        ? staged with { LocalIdentity = (1, Guid.NewGuid()) } : staged,
            };
            var ownership = new FileOperationOwnership();
            var ops = new FileOperations(io, ownership, CancellationToken.None);
            string status = await ops.Move([source], new("out"), _ => ValueTask.FromResult(choice))!;
            if (io.Removed.Contains("/move") != removesSource || ops.CanRetry || ownership.NeedsRefresh != loseReply ||
                status != (loseReply ? "SftpUnknownOutcome" : "TransferFinished"))
                throw new InvalidOperationException("Move removed a source without a verified destination or offered a copy retry.");
        }
        Console.WriteLine("PASS MoveRetainsSourcesOnSkipAndUnverifiedCommit");
    }

    private sealed class ControlledFiles : IFileOperationIo
    {
        public static readonly TransferAttributes File = new(TransferKind.File, 1, null);
        public static readonly TransferAttributes Directory = new(TransferKind.Directory, null, null);
        public TransferItem[] Children = [];
        public List<string> Removed { get; } = [];
        public bool LoseCommit;
        public bool LoseMutation;
        public int MutationCalls;
        public int CommitCount;
        public bool FailRecheck;
        public bool EnforceStagedLength;
        public bool FailManyCleanups;
        public string? FailStageFor;
        public string? SecondStageFailure;
        public Task? WaitForStage;
        public List<string> Staged { get; } = [];
        public TransferAttributes? LastStagedAttributes;
        public long? StageReportedSize;
        public TransferAttributes? StagedHandleAttributes;
        public TransferAttributes? ExpectedMoveSource;
        public DateTimeOffset? StageReportedModified;
        public long? StageBytes;
        public long? RecheckReportedSize;
        public (long? Observed, long? Effective) SizeBeforeStage;
        public Queue<TransferAttributes> CopyTargetVersions = new();
        public Func<TransferPath, TransferAttributes?>? Inspect;
        public Func<TransferPath, CancellationToken, Task<TransferAttributes?>>? InspectAsync;
        public Func<TransferPath, CancellationToken, Task<TransferItem[]>>? ListOverride;
        public Func<TransferPath, string, TransferPath>? ChildOverride;
        public Func<TransferPath, CancellationToken, Task<bool>>? CaseSensitivity;
        public Func<TransferPath, TransferAttributes, CancellationToken, Task<byte[]>>? FingerprintOverride;
        public Func<TransferPath, CancellationToken, Task>? CreateFolder;
        public Func<TransferPath, TransferPath, CancellationToken, Task>? RenameOverride;
        public Func<CancellationToken, Task>? BeforeFinishingStage;
        public bool LoseTemporaryDelete;
        public int RecycleCalls;
        public bool IsOpen => true;
        public bool SupportsHistory { get; set; }
        public string Display(TransferPath path)
        {
            string value = path.Local ?? System.Text.Encoding.UTF8.GetString(path.Remote!);
            return FailManyCleanups && value.StartsWith("out/ordinary", StringComparison.Ordinal)
                ? value + new string('x', 100_000) : value;
        }
        public TransferPath Child(TransferPath path, string name) => ChildOverride?.Invoke(path, name) ??
            new(Display(path) + "/" + name) { ParentPath = path };
        public Task<byte[]> FingerprintAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
            TransferReadEvidence? size = null) => FingerprintOverride?.Invoke(path, expected, token) ??
            Task.FromException<byte[]>(new SftpException(SftpFailure.Unsupported));
        public Task<TransferAttributes?> ReadStagedHandleAttributesAsync(TransferPath temporary, CancellationToken token) =>
            Task.FromResult(StagedHandleAttributes);
        public TransferPath Parent(TransferPath path) => path.ParentPath!;
        public Task<TransferItem[]> ListAsync(TransferPath path, CancellationToken token) =>
            ListOverride?.Invoke(path, token) ?? Task.FromResult(Children);
        public Task<TransferAttributes?> StatAsync(TransferPath path, CancellationToken token) =>
            InspectAsync?.Invoke(path, token) ?? Task.FromResult<TransferAttributes?>(Inspect is not null ? Inspect(path) : path.Local == "/remote/renamed" ? null : path.Local == "tree" ? Directory :
                path.Local == "out/a" && CopyTargetVersions.Count > 0 ?
                    (CopyTargetVersions.Count == 1 ? CopyTargetVersions.Peek() : CopyTargetVersions.Dequeue()) : File);
        public Task<bool> IsCaseSensitiveAsync(TransferPath path, CancellationToken token) =>
            CaseSensitivity?.Invoke(path, token) ?? Task.FromResult(true);
        public Task CreateAsync(TransferPath path, CancellationToken token)
        {
            if (LoseMutation) return UnknownMutation();
            return CreateFolder?.Invoke(path, token) ?? Task.CompletedTask;
        }
        public Task RenameAsync(TransferPath source, TransferPath target, bool replace, CancellationToken token) =>
            LoseMutation ? UnknownMutation() : RenameOverride?.Invoke(source, target, token) ?? throw new NotSupportedException();
        public Task<bool> TryCommitLocalAsync(TransferPath source, TransferPath target, TransferAttributes? approved, CancellationToken token)
        {
            CommitCount++;
            if (LoseCommit || FailManyCleanups && target.Local == "out/unknown")
                throw new SftpException(SftpFailure.UnknownOutcome);
            return Task.FromResult(true);
        }
        public Task DeleteAsync(TransferPath path, TransferKind kind, CancellationToken token)
        {
            if (LoseMutation) return UnknownMutation();
            if (LoseTemporaryDelete && path.Local?.EndsWith(".part", StringComparison.Ordinal) == true)
                throw new SftpException(SftpFailure.UnknownOutcome);
            if (path.Local == "tree/fail" || FailManyCleanups && path.Local?.EndsWith(".part") == true)
                throw new SftpException(SftpFailure.Permission);
            Removed.Add(Display(path));
            return Task.CompletedTask;
        }
        public Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token, bool contentVerified = false)
        {
            if (expected.Kind == TransferKind.File) ExpectedMoveSource = expected;
            return DeleteAsync(path, expected.Kind, token);
        }
        private Task UnknownMutation()
        {
            MutationCalls++;
            throw new SftpException(SftpFailure.UnknownOutcome);
        }
        public Task RecycleAsync(TransferPath path, CancellationToken token)
        {
            RecycleCalls++;
            throw new SftpException(SftpFailure.UnknownOutcome);
        }
        public async Task<StagedCopy> StageAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
            Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence? size = null)
        {
            Staged.Add(Display(source));
            LastStagedAttributes = snapshot;
            SizeBeforeStage = (size?.Observed, size?.Value);
            size?.Observe(StageReportedSize);
            size?.ObserveModified(StageReportedModified);
            if (source.Local is { } name && (name == FailStageFor || name == SecondStageFailure))
                throw new IOException("Synthetic staging failure.");
            if (FailManyCleanups && source.Local == "unknown") return new(false, 1);
            if (WaitForStage is not null) await WaitForStage.WaitAsync(token);
            creation(StageCreation.Confirmed);
            if (BeforeFinishingStage is not null) await BeforeFinishingStage(token);
            if (FailManyCleanups && source.Local?.StartsWith("cleanup", StringComparison.Ordinal) == true)
                throw new IOException("Synthetic interruption after creating a temporary path.");
            if (StageBytes is { } bytes) progress(bytes, size?.Observed);
            return new(false, StageBytes ?? 1, size?.Modified ?? snapshot.Modified);
        }
        public Task RecheckAsync(TransferPath source, TransferAttributes expected, long? length, CancellationToken token,
            TransferReadEvidence? size = null)
        {
            if (FailRecheck) throw new IOException("Synthetic recheck failure.");
            size?.Observe(RecheckReportedSize);
            if (EnforceStagedLength && size?.Value is { } known && length != known)
                throw new SftpException(SftpFailure.SourceChanged);
            return Task.CompletedTask;
        }
    }
}
