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
        bool folderCreated = false;
        int childStats = 0;
        io.InspectAsync = (path, token) =>
        {
            if (path.Local == "empty/new" && ++childStats > 1)
                return Task.FromResult<TransferAttributes?>(ControlledFiles.File with { Size = null });
            if (path.Local != "out/empty") return Task.FromResult(io.Inspect(path));
            if (folderCreated) return Task.FromResult<TransferAttributes?>(ControlledFiles.Directory);
            collisionStarted.TrySetResult();
            return finishCollision.Task.WaitAsync(token);
        };
        io.CreateFolder = (_, _) => { folderCreated = true; return Task.CompletedTask; };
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
        await CheckRemotePublicationEvidenceAsync();
        await CheckRemoteStagingEvidenceAsync();
        await CheckInterruptedStagedTimeEvidenceAsync();
        await CheckCopyTimestampWithoutHistoryAsync();
        await CheckCopyReadbackTimeInUndoAsync();
        await CheckUndoObservesMissingOriginalAsync();
        await CheckUndoBatchObservesMissingOriginalAsync(atFirstRemoval: false);
        await CheckUndoBatchObservesMissingOriginalAsync(atFirstRemoval: true);
        CheckRenameHistoryChargesDescendantPaths();
        CheckTransferChargesGeneratedAncestors();
        await CheckStagedTypeFallbackAsync();
        await CheckDeleteConfirmationKeepsKnownTypeAsync();
        await CheckWindowsStagedTimeAndMissingSourceAsync(root);
        await CheckRetryListingTimesAndCapacityAsync();
        await CheckRetryKindEvidenceAsync();
        await CheckRetryFreshSizesAsync();
        await CheckListedTransferTargetsAsync();
        await CheckReappearingOverwriteAsync();
        await CheckPublicationOverwriteAsync();
        await CheckLocalCommitReapprovalAsync();
        await CheckCutWithLocalDestinationFailureAsync();
        await CheckCutSourceOutcomesAsync();
        await CheckInvalidatedCutSourcesAsync();
        await CheckCutVerificationPhasesAsync();
        await CheckCutDirectoryListingChangesAsync();
        await CheckCutDirectorySiblingEvidenceAsync();
        await CheckCutRetainsUnmodifiedItemsAsync();
        await CheckCutSharedParentChangeAsync();
        await CheckCutCancelledDuringCaptureAsync(cancelTwice: false);
        await CheckCutCancelledDuringCaptureAsync(cancelTwice: true);
        await CheckDeferredCutAfterCreateAsync();
        await CheckDeferredCutCapacityAsync();
        await CheckDuplicateDirectoryListingAsync();
        await CheckRecursiveDeleteMergesRowsAsync();
        await CheckRecursiveDeleteAfterAncestorLossAsync();
        await CheckContradictoryCopyNamesAsync();
        await CheckListedWindowsFolderIdentityAsync(root);
        await CheckExistingDestinationAliasesAsync(folders: true);
        await CheckExistingDestinationAliasesAsync(folders: false);
        await CheckExistingDestinationAliasesAsync(folders: false, mixed: true);
        await CheckUnlistedSourceReservesLocalAliasAsync();
        await CheckRetryDestinationNameCollisionAsync();
        await CheckRetryDestinationNameCollisionAsync(folders: true);
        await CheckBlockedNameCheckKeepsChildEvidenceAsync(removed: false);
        await CheckBlockedNameCheckKeepsChildEvidenceAsync(removed: true);
        await CheckBlockedNameCheckKeepsChildEvidenceAsync(removed: false, nested: true);
        await CheckBlockedNameCheckKeepsChildEvidenceAsync(removed: true, nested: true);
        await CheckBatchDoesNotReplaceItsOwnPublicationAsync();
        await CheckMovedFolderAfterDestinationLossAsync();
        await CheckSameSideOperationsAfterDirectoryLossAsync();
        await CheckChildrenOfBlockedFolderRetryAsync();
        await CheckPasteAndMoveDestinationNamesAsync();
        await CheckRetryKeepsSizeAfterTimeConflictAsync();
        await CheckRetryConflictingDirectoryRowAsync();
        await CheckCutNewDirectoryMemberAsync();
        await CheckMovePublishedSizeConflictAsync();
        await CheckDirectMoveReplacementAsync();
        await CheckMissingDirectoryMoveSourceAsync();
        await CheckInterruptedFolderExecutionAsync();
        await CheckFolderVerificationAndCutAsync();
        await CheckSharedOverwritePreflightAsync();
        await CheckConflictingOverwritePreflightAsync();
        await CheckPreflightKindEvidenceAsync();
        await CheckRetryMetadataEvidenceAsync();
        await CheckUnfinishedDuplicateAfterParentLossAsync();
        await CheckUnfinishedDuplicateAfterParentLossAsync(afterFirstName: true);
        await CheckDuplicateRetryReportsChangedSourceDirectoryAsync(TransferKind.File);
        await CheckDuplicateRetryReportsChangedSourceDirectoryAsync(TransferKind.File, atStage: true);
        await CheckDuplicateRetryReportsChangedSourceDirectoryAsync(TransferKind.Directory);
        await CheckChildRetryReportsChangedDirectoryAsync(CopyDirectoryChange.Source);
        await CheckChildRetryReportsChangedDirectoryAsync(CopyDirectoryChange.Destination);
        foreach (CopyRetryFailurePoint failurePoint in new[] { CopyRetryFailurePoint.OverwriteCheck,
            CopyRetryFailurePoint.StageCreation, CopyRetryFailurePoint.StagedRead, CopyRetryFailurePoint.Publication })
            await CheckChildRetryReportsChangedDirectoryAsync(CopyDirectoryChange.Destination, duplicate: false, failurePoint: failurePoint);
        foreach (CopyRetryFailurePoint failurePoint in new[] { CopyRetryFailurePoint.OverwriteCheck, CopyRetryFailurePoint.OverwriteUnknownKind })
            await CheckChildRetryReportsChangedDirectoryAsync(CopyDirectoryChange.Destination, duplicate: false,
                failurePoint: failurePoint, supportsHistory: true);
        foreach (CopyRetryFailurePoint failurePoint in new[] { CopyRetryFailurePoint.StageListing, CopyRetryFailurePoint.StagedRead,
            CopyRetryFailurePoint.Publication, CopyRetryFailurePoint.PublicationListing })
            await CheckChildRetryReportsChangedDirectoryAsync(CopyDirectoryChange.SharedFromDestination, duplicate: false,
                failurePoint: failurePoint);
        await CheckChildRetryReportsChangedDirectoryAsync(CopyDirectoryChange.SharedFromSource, duplicate: false,
            failurePoint: CopyRetryFailurePoint.StageListing);
        await CheckChildRetryReportsChangedDirectoryAsync(CopyDirectoryChange.Source, duplicate: false,
            failurePoint: CopyRetryFailurePoint.PublicationListing);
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
            TransferPath? stage = null;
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
                    if (!published)
                        return Task.FromResult<TransferItem[]>([new(stage!, null, "stage", expected with { Modified = null })]);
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
                if (path.Remote is not null)
                {
                    stage = path;
                    if (variant == "unknown-time") return expected with { Modified = null };
                }
                return expected;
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

    private static async Task CheckRemotePublicationEvidenceAsync()
    {
        var source = new TransferPath("source");
        var parent = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(parent, "file");
        var file = ControlledFiles.File with { Size = 60, Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = file with { LocalIdentity = (1, Guid.Empty) };
        foreach (var (scenario, shouldRemove) in new[]
        {
            ("full-lstat-conflict", false), ("sparse-lstat-conflict", false), ("listing-failed", false), ("listing-timeout", false),
            ("not-listed", false), ("full-lstat-agrees", true), ("hash-count", true), ("wrong-count", false),
            ("without-hash-fstat", true), ("without-hash-list", true), ("without-hash-size", false),
            ("omitted-kind", true), ("without-hash-omitted-kind", true),
            ("last-kind-unverified", false), ("without-hash-last-kind-unverified", false),
            ("last-kind-from-list", true), ("last-kind-from-lstat", true),
            ("late-stage-time", true),
        })
        {
            bool published = false;
            int listings = 0, handleReads = 0, stageReads = 0, destinationReads = 0;
            TransferPath? stage = null;
            bool lateStageTime = scenario == "late-stage-time";
            bool hasStagedHash = !scenario.StartsWith("without-hash", StringComparison.Ordinal);
            bool omittedKind = scenario.EndsWith("omitted-kind", StringComparison.Ordinal);
            bool verifyLastKind = scenario.Contains("last-kind", StringComparison.Ordinal);
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = 60,
                ChildOverride = RemoteChild,
                RenameOverride = (_, _, _) => { published = true; return Task.CompletedTask; },
                Inspect = path =>
                {
                    if (path.SamePath(source)) return local;
                    if (path.SamePath(target))
                    {
                        if (!published) return null;
                        if (verifyLastKind)
                            return file with { Kind = ++destinationReads == 1 || scenario == "last-kind-from-lstat"
                                ? TransferKind.File : TransferKind.Unknown };
                        return omittedKind ? file with { Kind = TransferKind.Unknown } :
                            scenario.StartsWith("full-lstat", StringComparison.Ordinal) || lateStageTime ? file : file with { Size = null };
                    }
                    stage = path;
                    return lateStageTime && ++stageReads == 1 ? file with { Modified = null } : file;
                },
                ListOverride = (path, _) =>
                {
                    if (!published && lateStageTime)
                        return Task.FromResult<TransferItem[]>([new(stage!, null, "stage", file with { Modified = null })]);
                    if (!published || !path.SamePath(parent)) throw new InvalidOperationException("List must follow publication.");
                    listings++;
                    if (scenario == "listing-failed") throw new SftpException(SftpFailure.Permission);
                    if (scenario == "listing-timeout") throw new SftpException(SftpFailure.Timeout);
                    if (scenario == "not-listed") return Task.FromResult<TransferItem[]>([]);
                    long? size = scenario switch
                    {
                        "full-lstat-conflict" or "sparse-lstat-conflict" => 12,
                        "full-lstat-agrees" or "without-hash-list" => 60,
                        _ => null,
                    };
                    return Task.FromResult<TransferItem[]>([new(target, "file", "file", file with
                    {
                        Size = size,
                        Kind = verifyLastKind && scenario != "last-kind-from-list" ? TransferKind.Unknown : TransferKind.File,
                    })]);
                },
                FingerprintEvidence = (path, evidence) =>
                {
                    if (!hasStagedHash && !path.SamePath(source)) throw new SftpException(SftpFailure.Permission);
                    if (path.SamePath(target)) evidence!.Complete(scenario == "wrong-count" ? 59 : 60);
                    return [1];
                },
                HandleAttributes = path =>
                {
                    if (lateStageTime && !published) return file with { Modified = null };
                    if (!path.SamePath(target)) throw new InvalidOperationException("Unexpected handle verification.");
                    handleReads++;
                    return scenario == "without-hash-fstat" ? file : file with { Size = null };
                },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var selected = new TransferItem[] { new(source, "file", "file", local) };
            static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
            if (scenario == "listing-timeout")
            {
                ClipboardEntry[]? retained = null;
                var clipboard = operations.CaptureClipboardAsync(selected, CancellationToken.None);
                if (await operations.Paste(clipboard, parent, true, false, "copy", Approve, entries => retained = entries)! != "SftpTimeout" ||
                    retained is not [{ Item.Path.Local: "source" }] ||
                    !operations.Results.Any(entry => entry.Path == io.Display(target) && entry.Reason == "SftpTimeout"))
                    throw new InvalidOperationException("Cut lost the published file's listing timeout or retained clipboard entry.");
            }
            else await operations.Move(selected, parent, Approve)!;
            if (!published || listings != 1 || io.Removed.Contains("source") != shouldRemove ||
                handleReads != (scenario is "without-hash-fstat" or "without-hash-size" ? 1 : 0) ||
                !operations.Results.Any(entry => entry.Reason == (shouldRemove ? "TransferMoved" : "TransferMoveSourceRetained")) ||
                !hasStagedHash && !operations.Results.Any(entry => entry.Reason == "TransferHistoryUnavailable"))
                throw new InvalidOperationException($"Incorrect evidence for remote move publication ({scenario}).");
        }
    }

    private static async Task CheckRemoteStagingEvidenceAsync()
    {
        var sourceDirectory = new TransferPath("/source"u8.ToArray());
        var source = RemoteChild(sourceDirectory, "file");
        var parent = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(parent, "file");
        var time = DateTimeOffset.FromUnixTimeSeconds(901);
        var file = ControlledFiles.File with { Size = 60, Modified = time };
        var local = file with { LocalIdentity = (1, Guid.Empty) };
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);

        foreach (bool move in new[] { false, true })
        {
            bool disappeared = false;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = 60,
                Inspect = path => path.SamePath(source) ? file :
                    path.Local == "out/file" ? null : local,
                FingerprintEvidence = (path, _) =>
                {
                    if (path.SamePath(source) && !disappeared)
                    {
                        disappeared = true;
                        throw new SftpException(SftpFailure.Missing);
                    }
                    return [1];
                },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var selection = new[] { new TransferItem(source, "file", "file", file) };
            var output = new TransferPath("out");
            await (move ? operations.Move(selection, output, Approve) : operations.Copy(selection, output, Approve))!;
            if (!disappeared || io.Staged.Count != 0 || io.CommitCount != 0 || io.Removed.Count != 0 ||
                !operations.Results.Any(entry => entry.Reason == "SftpMissing"))
                throw new InvalidOperationException("Transfer continued after the selected remote source disappeared.");
        }

        var hashTime = DateTimeOffset.FromUnixTimeSeconds(600);
        var replacementTime = DateTimeOffset.FromUnixTimeSeconds(700);
        TransferAttributes? setterEvidence = null;
        int timeWrites = 0, publications = 0;
        var timeIo = new ControlledFiles
        {
            SupportsHistory = true,
            StageBytes = 60,
            RecheckReportedModified = time,
            ChildOverride = RemoteChild,
            Inspect = path => path.SamePath(target) ? null : file with { Modified = null },
            FingerprintEvidence = (path, evidence) =>
            {
                if (!path.SamePath(source)) evidence!.ObserveModified(hashTime);
                return [1];
            },
            SetStagedTime = (_, expected, _, _) =>
            {
                setterEvidence = expected;
                if (expected is not null && TransferAttributes.Changed(expected, file with { Modified = replacementTime }))
                    throw new SftpException(SftpFailure.SourceChanged);
                timeWrites++;
                return true;
            },
            RenameOverride = (_, _, _) => { publications++; return Task.CompletedTask; },
        };
        var timed = new FileOperations(timeIo, new(), CancellationToken.None);
        await timed.Copy([new(source, "file", "file", file with { Modified = null })], parent, Approve)!;
        if (setterEvidence?.Modified != hashTime || timeWrites != 0 || publications != 0 || timeIo.Removed.Count != 0 ||
            !timed.Results.Any(entry => entry.Reason == "SftpSourceChanged"))
            throw new InvalidOperationException("Setting the staged time lost the observations from hashing.");

        foreach (string scenario in new[] { "time-present", "time-omitted", "listed-size", "conflicting-list", "no-listed-size",
            "listed-time", "conflicting-listed-time", "no-listed-time", "listed-kind", "no-listed-kind", "listed-link" })
        {
            bool onlyListingHasSize = scenario is "listed-size" or "conflicting-list" or "no-listed-size";
            bool onlyListingHasTime = scenario is "listed-time" or "conflicting-listed-time" or "no-listed-time";
            bool onlyListingHasKind = scenario is "listed-kind" or "no-listed-kind" or "listed-link";
            bool failedPublication = false;
            int stats = 0, listings = 0;
            TransferPath? stage = null;
            var upload = new TransferPath("upload");
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = 60,
                ChildOverride = RemoteChild,
                Inspect = path =>
                {
                    if (path.SamePath(upload)) return local;
                    if (path.SamePath(target)) return null;
                    if (onlyListingHasSize) return file with { Size = null };
                    if (!failedPublication) return file;
                    if (onlyListingHasKind) return file with { Kind = TransferKind.Unknown };
                    if (onlyListingHasTime) return file with { Modified = null };
                    if (++stats != 1) return file with { Modified = time.AddSeconds(60) };
                    return scenario == "time-omitted" ? file with { Modified = null } : file;
                },
                FingerprintEvidence = (_, _) => [1],
                RenameOverride = (temporary, _, _) =>
                {
                    stage = temporary;
                    failedPublication = true;
                    throw new SftpException(SftpFailure.Permission);
                },
                ListOverride = (_, _) =>
                {
                    listings++;
                    var attributes = file with
                    {
                        Kind = scenario switch
                        {
                            "no-listed-kind" => TransferKind.Unknown,
                            "listed-link" => TransferKind.Link,
                            _ => TransferKind.File,
                        },
                        Size = scenario == "no-listed-size" ? null : 60,
                        Modified = scenario switch
                        {
                            "no-listed-time" => null,
                            "conflicting-listed-time" => time.AddSeconds(60),
                            _ => time,
                        },
                    };
                    var entry = new TransferItem(stage!, null, "stage", attributes);
                    return Task.FromResult<TransferItem[]>(scenario == "conflicting-list"
                        ? [entry, entry with { Attributes = file with { Size = 12 } }] : [entry]);
                },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy([new(upload, "file", "file", local)], parent, Approve)!;
            bool shouldDelete = scenario is "listed-size" or "listed-time" or "listed-kind";
            if (stage is null || io.Removed.Contains(io.Display(stage)) != shouldDelete ||
                listings != (onlyListingHasSize || onlyListingHasTime || onlyListingHasKind ? 1 : 0) ||
                operations.Results.Any(entry => entry.Reason == "TransferTemporaryRemains") == shouldDelete)
                throw new InvalidOperationException($"Incorrect evidence for remote staging cleanup ({scenario}).");
        }
    }

    private static async Task CheckInterruptedStagedTimeEvidenceAsync()
    {
        var source = RemoteChild(new TransferPath("/source"u8.ToArray()), "file");
        var parent = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(parent, "file");
        var intended = DateTimeOffset.FromUnixTimeSeconds(901);
        var file = ControlledFiles.File with { Size = 60, Modified = null };
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);

        foreach (string scenario in new[] { "cancel-hash", "hash-refused", "hash-stage-missing", "hash-stage-resized",
            "setter-refused", "copy-readback", "move-readback",
            "kind-omitted-readback", "link-readback" })
        {
            bool failedBeforeCleanup = false;
            int setters = 0, writes = 0, renames = 0, handleReads = 0;
            FileOperations? operations = null;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = 60,
                RecheckReportedModified = intended,
                ChildOverride = RemoteChild,
                Inspect = path => path.SamePath(target) ? null : path.SamePath(source) ? file :
                    failedBeforeCleanup ? file with { Modified = intended.AddSeconds(60) } :
                    scenario == "hash-refused" ? file with { Size = null } : file,
                FingerprintEvidence = (path, evidence) =>
                {
                    if (path.SamePath(source)) return [1];
                    if (scenario == "hash-refused") throw new SftpException(SftpFailure.Permission);
                    if (scenario == "hash-stage-missing") throw SftpException.PathChangeAt(path, PathChange.Missing);
                    if (scenario == "hash-stage-resized") evidence!.Observe(67);
                    if (scenario == "cancel-hash")
                    {
                        evidence!.ObserveModified(intended);
                        failedBeforeCleanup = true;
                        operations!.Cancel();
                        throw new OperationCanceledException();
                    }
                    return [1];
                },
                SetStagedTime = (_, expected, _, observe) =>
                {
                    setters++;
                    if (scenario == "hash-refused" && TransferAttributes.Changed(expected, file with { Size = 67 }))
                        throw new SftpException(SftpFailure.SourceChanged);
                    if (scenario == "setter-refused")
                    {
                        observe(file with { Modified = intended.AddSeconds(-1) });
                        return false;
                    }
                    writes++;
                    return true;
                },
                HandleAttributes = _ =>
                {
                    handleReads++;
                    return scenario switch
                    {
                        "kind-omitted-readback" => file with { Kind = TransferKind.Unknown, Modified = intended },
                        "link-readback" => file with { Kind = TransferKind.Link, Modified = intended },
                        _ => file with { Modified = intended.AddSeconds(60) },
                    };
                },
                RenameOverride = (_, _, _) =>
                {
                    renames++;
                    if (scenario == "setter-refused")
                    {
                        failedBeforeCleanup = true;
                        throw new SftpException(SftpFailure.Permission);
                    }
                    return Task.CompletedTask;
                },
            };
            operations = new FileOperations(io, new(), CancellationToken.None);
            var selection = new[] { new TransferItem(source, "file", "file", file) };
            await (scenario == "move-readback" ? operations.Move(selection, parent, Approve) : operations.Copy(selection, parent, Approve))!;
            var (expectedSetters, expectedWrites, expectedRenames, expectedReads, reason) = scenario switch
            {
                "cancel-hash" => (0, 0, 0, 0, "TransferUnfinished"),
                "hash-refused" => (1, 0, 0, 0, "SftpSourceChanged"),
                "hash-stage-missing" => (0, 0, 0, 0, "SftpTemporaryMissing"),
                "hash-stage-resized" => (0, 0, 0, 0, "SftpTemporaryChanged"),
                "setter-refused" => (1, 0, 1, 0, "SftpPermission"),
                "kind-omitted-readback" => (1, 1, 1, 1, "TransferDone"),
                "link-readback" => (1, 1, 0, 1, "SftpTemporaryChanged"),
                _ => (1, 1, 1, 1, "TransferMetadataWarning"),
            };
            if ((setters, writes, renames, handleReads) != (expectedSetters, expectedWrites, expectedRenames, expectedReads) ||
                io.Removed.Count != 0 || !operations.Results.Any(entry => entry.Reason == reason) ||
                operations.Results.Any(entry => entry.Reason == "TransferTemporaryRemains") !=
                    (expectedWrites == 0 && scenario != "hash-stage-missing" || scenario == "link-readback") ||
                scenario == "move-readback" && !operations.Results.Any(entry => entry.Reason == "TransferMoveSourceRetained"))
                throw new InvalidOperationException($"Incorrect staged time or cleanup result ({scenario}).");
            if (scenario is "hash-stage-missing" or "hash-stage-resized" &&
                !operations.Results.Any(entry => entry.Reason == reason && entry.Destination == "/out/file" &&
                    entry.Path.EndsWith(".part", StringComparison.Ordinal)))
                throw new InvalidOperationException("Hash verification did not report the affected temporary file.");
        }
    }

    private static async Task CheckCopyTimestampWithoutHistoryAsync()
    {
        var source = new TransferPath("source");
        var parent = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(parent, "file");
        var intended = DateTimeOffset.FromUnixTimeSeconds(901);
        var file = ControlledFiles.File with { Size = 60, Modified = intended };
        var local = file with { LocalIdentity = (1, Guid.Empty) };
        foreach (string scenario in new[] { "path-matches", "path-differs", "list-matches", "list-differs", "time-unknown" })
        {
            bool timeOmitted = !scenario.StartsWith("path-", StringComparison.Ordinal);
            bool warning = scenario is "path-differs" or "list-differs" or "time-unknown";
            int pathStats = 0, handleStats = 0, listings = 0, published = 0;
            TransferPath? stage = null;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = 60,
                ChildOverride = RemoteChild,
                FingerprintEvidence = (_, _) => throw new SftpException(SftpFailure.Permission),
                Inspect = path =>
                {
                    if (path.SamePath(source)) return local;
                    if (path.SamePath(target)) return null;
                    pathStats++;
                    stage = path;
                    return file with { Modified = timeOmitted ? null : warning ? intended.AddSeconds(60) : intended };
                },
                HandleAttributes = _ => { handleStats++; return file with { Modified = null }; },
                ListOverride = (_, _) =>
                {
                    listings++;
                    DateTimeOffset? time = scenario == "time-unknown" ? null : warning ? intended.AddSeconds(60) : intended;
                    return Task.FromResult<TransferItem[]>([new(stage!, null, "stage", file with { Modified = time })]);
                },
                RenameOverride = (_, _, _) => { published++; return Task.CompletedTask; },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy([new(source, "file", "file", local)], parent, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            if (pathStats != 2 || handleStats != (timeOmitted ? 1 : 0) || listings != (timeOmitted ? 1 : 0) || published != 1 ||
                !operations.Results.Any(entry => entry.Reason == (warning ? "TransferMetadataWarning" : "TransferDone")) ||
                !operations.Results.Any(entry => entry.Reason == "TransferHistoryUnavailable"))
                throw new InvalidOperationException("A copy without history ignored a staged timestamp available by path.");
        }
    }

    private static async Task CheckCopyReadbackTimeInUndoAsync()
    {
        var source = new TransferPath("source");
        var parent = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(parent, "file");
        var intended = DateTimeOffset.FromUnixTimeSeconds(901);
        var file = ControlledFiles.File with { Size = 60, Modified = intended };
        var local = file with { LocalIdentity = (1, Guid.Empty) };
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        foreach (var (changed, warning) in new[] { (false, false), (true, false), (false, true), (true, true) })
        {
            var readback = warning ? intended.AddSeconds(60) : intended;
            DateTimeOffset destinationTime = readback;
            bool published = false;
            int handleReads = 0;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = 60,
                ChildOverride = RemoteChild,
                Inspect = path => path.SamePath(source) ? local : path.SamePath(target)
                    ? published ? file with { Modified = destinationTime } : null : file with { Modified = null },
                FingerprintEvidence = (_, _) => [1],
                HandleAttributes = _ => { handleReads++; return file with { Modified = readback }; },
                RenameOverride = (_, _, _) => { published = true; return Task.CompletedTask; },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy([new(source, "file", "file", local)], parent, Approve)!;
            if (!published || handleReads != 1 || !operations.CanUndo ||
                !operations.Results.Any(entry => entry.Reason == (warning ? "TransferMetadataWarning" : "TransferDone")))
                throw new InvalidOperationException("The copy did not record a verified handle timestamp for Undo.");
            if (changed) destinationTime = readback.AddSeconds(60);
            if (await operations.Undo(Approve)! != (changed ? "SftpSourceChanged" : "TransferFinished") ||
                io.Removed.Contains(io.Display(target)) != !changed)
                throw new InvalidOperationException("Undo made the wrong decision after comparing the readback timestamp.");
        }
    }

    private static async Task CheckUndoObservesMissingOriginalAsync()
    {
        var parent = new TransferPath("/p"u8.ToArray());
        var destination = RemoteChild(parent, "out");
        var source = RemoteChild(parent, "a");
        var target = RemoteChild(destination, "a");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch };
        var folder = ControlledFiles.Directory;
        var item = new TransferItem(source, "a", "a", file);
        var directory = new TransferItem(destination, "out", "out", folder);
        foreach (string observation in new[] { "none", "final hash", "before removal", "original size changed", "copy missing" })
        {
            bool published = false, confirmed = false;
            int targetHashes = 0;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                ChildOverride = RemoteChild,
                Inspect = path => path.SamePath(parent) || path.SamePath(destination) ? folder :
                    path.SamePath(target) && !published ? null : file,
                FingerprintEvidence = (_, _) => [1],
                RenameOverride = (_, _, _) => { published = true; return Task.CompletedTask; },
                ObserveFingerprintListings = (path, observe) =>
                {
                    if (!confirmed || !path.SamePath(target) || ++targetHashes != 3) return;
                    if (observation == "copy missing")
                        observe(destination, []);
                    else
                        observe(parent, observation switch
                        {
                            "final hash" => [directory],
                            "original size changed" => [directory, item with { Attributes = file with { Size = 0 } }],
                            _ => [directory, item],
                        });
                },
                ObserveRemovalListings = (_, observe) =>
                    observe(parent, observation == "before removal" ? [directory] : [directory, item]),
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy([item], destination, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            if (!operations.CanUndo) throw new InvalidOperationException("The copy did not record Undo history.");
            string outcome = await operations.Undo(_ =>
            {
                confirmed = true;
                return ValueTask.FromResult(TransferChoice.Overwrite);
            })!;

            if (observation == "none")
            {
                if (outcome != "TransferFinished" || io.Removed.Count != 1 || !operations.CanRedo)
                    throw new InvalidOperationException("Undo failed with the original present.");
            }
            else
            {
                string changed = io.Display(observation == "copy missing" ? target : source);
                if (outcome != "SftpSourceChanged" || io.Removed.Count != 0 || !operations.CanUndo || operations.CanRedo ||
                    operations.Results is not [{ Path: var path, Reason: "SftpSourceChanged" }] || path != changed)
                    throw new InvalidOperationException($"Undo did not protect the copy after observing {observation}.");
            }
        }
    }

    private static async Task CheckUndoBatchObservesMissingOriginalAsync(bool atFirstRemoval)
    {
        var parent = new TransferPath("/p"u8.ToArray());
        var destination = RemoteChild(parent, "out");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch };
        var folder = ControlledFiles.Directory;
        var a = new TransferItem(RemoteChild(parent, "a"), "a", "a", file);
        var b = new TransferItem(RemoteChild(parent, "b"), "b", "b", file);
        var directory = new TransferItem(destination, "out", "out", folder);
        var copyA = RemoteChild(destination, "a");
        var copyB = RemoteChild(destination, "b");
        var published = new HashSet<string>(StringComparer.Ordinal);
        bool confirmed = false;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            ChildOverride = RemoteChild,
            Inspect = path => path.SamePath(parent) || path.SamePath(destination) ? folder :
                (path.SamePath(copyA) || path.SamePath(copyB)) && !published.Contains(TransferSnapshot.NameOf(path)) ? null : file,
            FingerprintEvidence = (_, _) => [1],
            RenameOverride = (_, target, _) => { published.Add(TransferSnapshot.NameOf(target)); return Task.CompletedTask; },
            ObserveFingerprintListings = (path, observe) =>
            {
                if (!atFirstRemoval && confirmed && path.SamePath(copyB)) observe(parent, [directory, a]);
            },
            ObserveRemovalListings = (path, observe) =>
            {
                if (atFirstRemoval && path.SamePath(copyA)) observe(parent, [directory, a]);
            },
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        await operations.Copy([a, b], destination, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
        if (!operations.CanUndo) throw new InvalidOperationException("The batch did not record Undo history.");
        string outcome = await operations.Undo(_ =>
        {
            confirmed = true;
            return ValueTask.FromResult(TransferChoice.Overwrite);
        })!;
        if (outcome != "SftpSourceChanged" || io.Removed.Count != 0 || !operations.CanUndo || operations.CanRedo ||
            operations.Results is not [{ Path: "/p/b", Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("Undo removed part of a batch after observing a missing original before its first removal.");
    }

    private static void CheckRenameHistoryChargesDescendantPaths()
    {
        var root = new TransferPath("/verified"u8.ToArray());
        var destination = RemoteChild(root, "out");
        var file = new TransferSnapshot(ControlledFiles.File, [1]);
        const string name = "6C656166";
        var tree = new TransferSnapshot(ControlledFiles.Directory, null, [name], new Dictionary<string, TransferSnapshot>
        {
            [name] = file,
        });
        var io = new ControlledFiles { ChildOverride = RemoteChild };
        var budget = new TransferSnapshotBudget();
        budget.ReserveHistoryIndex(32L * 1024 * 1024 - 4096);
        new TransferHistoryObservations(io, budget).Track(
            new(RemoteChild(root, "tree"), RemoteChild(destination, "tree"), tree, tree, [], Renamed: true), removeCopies: false);

        var longSource = RemoteChild(root, new string('a', 4096));
        try
        {
            new TransferHistoryObservations(io, budget).Track(
                new(longSource, RemoteChild(destination, "long-tree"), tree, tree, [], Renamed: true), removeCopies: false);
        }
        catch (SftpException error) when (error.Failure == SftpFailure.Capacity) { return; }
        throw new InvalidOperationException("History replay did not charge generated descendant paths to the window's metadata budget.");
    }

    private static void CheckTransferChargesGeneratedAncestors()
    {
        int generated = 0;
        var io = new ControlledFiles
        {
            ParentOverride = path =>
            {
                if (path.ParentPath is { } known) return known;
                byte[] wire = path.Remote!;
                if (wire.Length == 1) return path;
                generated++;
                return new TransferPath(wire[..Math.Max(1, Array.LastIndexOf(wire, (byte)'/'))]);
            },
        };
        foreach (bool cut in new[] { false, true })
        foreach (bool oversized in new[] { false, true })
        {
            var run = new TransferRun(true);
            run.Budget.ReserveHistoryIndex(32L * 1024 * 1024 - 4096);
            string directory = "/" + new string('a', oversized ? 4096 : 8) + "/direct";
            var parent = new TransferPath(System.Text.Encoding.UTF8.GetBytes(directory));
            TransferPath path = RemoteChild(parent, "leaf");
            var file = ControlledFiles.File;
            bool rejected = false;
            generated = 0;
            try
            {
                if (cut) run.TrackClipboardSources(io, [new(new(path, "leaf", "leaf", file), new(file, [1]))], cut: true);
                else run.TrackRemoteDirectoryChain(io, parent);
            }
            catch (SftpException error) when (error.Failure == SftpFailure.Capacity) { rejected = true; }
            if (rejected != oversized || (generated == 0) != oversized)
                throw new InvalidOperationException("Transfer did not reserve space before expanding a direct path's ancestors.");
        }
    }

    private static async Task CheckStagedTypeFallbackAsync()
    {
        var source = new TransferPath("source");
        var parent = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(parent, "file");
        var file = ControlledFiles.File with { Size = 60, Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = file with { LocalIdentity = (1, Guid.Empty) };
        foreach (bool history in new[] { false, true })
        foreach (var kind in new[] { TransferKind.File, TransferKind.Unknown, TransferKind.Other })
        {
            TransferPath? temporary = null;
            int listings = 0, handleReads = 0, renames = 0;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = 60,
                ChildOverride = RemoteChild,
                Inspect = path =>
                {
                    if (path.SamePath(source)) return local;
                    if (path.SamePath(target)) return null;
                    temporary = path;
                    return file with { Kind = TransferKind.Unknown };
                },
                FingerprintEvidence = (_, _) => history ? [1] : throw new SftpException(SftpFailure.Permission),
                ListOverride = (_, _) =>
                {
                    listings++;
                    return Task.FromResult<TransferItem[]>([new(temporary!, null, "stage", file with { Kind = kind })]);
                },
                HandleAttributes = _ => { handleReads++; return file; },
                RenameOverride = (_, _, _) => { renames++; return Task.CompletedTask; },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy([new(source, "file", "file", local)], parent, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            bool shouldPublish = kind == TransferKind.File;
            if (listings != (shouldPublish ? 2 : 1) || handleReads != 0 || renames != (shouldPublish ? 1 : 0) ||
                operations.CanUndo != (shouldPublish && history) || io.Removed.Count != 0 ||
                !operations.Results.Any(entry => entry.Reason == (shouldPublish ? "TransferDone" : "TransferTemporaryRemains")))
                throw new InvalidOperationException("A staged file used the wrong fallback for an omitted or conflicting type.");
        }
    }

    private static async Task CheckDeleteConfirmationKeepsKnownTypeAsync()
    {
        var parent = new TransferPath("/out"u8.ToArray());
        var path = RemoteChild(parent, "item");
        var file = ControlledFiles.File with { Size = 60, Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        foreach (TransferKind listedKind in new[] { TransferKind.File, TransferKind.Other })
        {
            bool confirmed = false;
            var io = new ControlledFiles { Inspect = _ => confirmed ? file : file with { Kind = TransferKind.Unknown } };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Delete(parent, [new(path, "item", "item", file with { Kind = listedKind })], question =>
            {
                if (question.Selection is not [{ Attributes.Kind: var kind }] || kind != listedKind)
                    throw new InvalidOperationException("Delete confirmation discarded the listed item type.");
                confirmed = true;
                return ValueTask.FromResult(TransferChoice.Overwrite);
            })!;
            if (!confirmed || io.Removed.Contains(io.Display(path)) != (listedKind == TransferKind.File) ||
                !operations.Results.Any(entry => entry.Reason == (listedKind == TransferKind.File ? "TransferDeleted" : "SftpSourceChanged")))
                throw new InvalidOperationException("Permanent deletion accepted a replacement after sparse confirmation attributes.");
        }

        var unknown = file with { Kind = TransferKind.Unknown };
        var unreadable = new ControlledFiles { Inspect = _ => unknown, Children = [new(path, "item", "item", unknown)] };
        var operation = new FileOperations(unreadable, new(), CancellationToken.None);
        await operation.Delete(parent, [new(path, "item", "item", unknown)], _ =>
            throw new InvalidOperationException("Delete asked for confirmation before identifying the item type."))!;
        if (unreadable.Removed.Count != 0 || !operation.Results.Any(entry => entry.Reason == "SftpSourceChanged"))
            throw new InvalidOperationException("Delete did not reject an item with unresolved type.");

        foreach (var changed in new[] { file with { Size = 61 }, file with { Modified = file.Modified!.Value.AddSeconds(60) } })
        {
            int stats = 0;
            var io = new ControlledFiles { Inspect = _ => ++stats switch
            {
                1 => file,
                2 => file with { Size = null, Modified = null },
                _ => changed,
            } };
            operation = new FileOperations(io, new(), CancellationToken.None);
            await operation.Delete(parent, [new(path, "item", "item", file)], _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            if (io.Removed.Count != 0 || !operation.Results.Any(entry => entry.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException("Delete planning lost known attributes when LSTAT omitted them.");
        }

        foreach (var kind in new[] { TransferKind.File, TransferKind.Directory })
        {
            var known = file with { Kind = kind, Size = kind == TransferKind.File ? file.Size : null };
            var sparse = known with { Kind = TransferKind.Unknown };
            var io = new ControlledFiles
            {
                Inspect = _ => sparse,
                ListOverride = (directory, _) => Task.FromResult<TransferItem[]>(directory.SamePath(parent)
                    ? [new(path, "item", "item", known)] : []),
            };
            operation = new FileOperations(io, new(), CancellationToken.None);
            await operation.Delete(parent, [new(path, "item", "item", sparse)], question =>
            {
                if (question.Selection is not [{ Attributes.Kind: var confirmed }] || confirmed != kind)
                    throw new InvalidOperationException("The delete prompt did not receive the listed type.");
                return ValueTask.FromResult(TransferChoice.Overwrite);
            })!;
            if (!io.Removed.Contains(io.Display(path)))
                throw new InvalidOperationException("Permanent deletion rejected a type verified by a fresh parent listing.");
        }
    }

    private static async Task CheckWindowsStagedTimeAndMissingSourceAsync(string root)
    {
        var files = new TransferFiles(null!, TimeSpan.FromSeconds(5));
        var directory = new TransferPath(root);
        var staged = files.Child(directory, "checked-timestamp.part");
        var first = DateTimeOffset.FromUnixTimeSeconds(600);
        var changed = DateTimeOffset.FromUnixTimeSeconds(700);
        var intended = DateTimeOffset.FromUnixTimeSeconds(901);
        var token = CancellationToken.None;
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);

        File.WriteAllText(staged.Local!, "before");
        File.SetLastWriteTimeUtc(staged.Local!, first.UtcDateTime);
        using (var stream = File.OpenRead(staged.Local!)) staged.StagedIdentity = FileObjectIdentity.Read(stream.SafeFileHandle);
        TransferAttributes before = (await files.StatAsync(staged, token))!;
        File.WriteAllText(staged.Local!, "change");
        File.SetLastWriteTimeUtc(staged.Local!, changed.UtcDateTime);
        TransferAttributes actual = (await files.StatAsync(staged, token))!;
        try
        {
            await files.TrySetStagedTimeAsync(staged, before, intended, _ => { }, token);
            throw new InvalidOperationException("Timestamp setting went ahead on a changed Windows file.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.SourceChanged) { }
        if (actual.Size != before.Size || actual.LocalIdentity != before.LocalIdentity ||
            File.GetLastWriteTimeUtc(staged.Local!) != changed.UtcDateTime ||
            !await files.TrySetStagedTimeAsync(staged, actual, intended, _ => { }, token) ||
            File.GetLastWriteTimeUtc(staged.Local!) != intended.UtcDateTime)
            throw new InvalidOperationException("Timestamp setting failed to distinguish matching Windows file attributes.");

        var saved = files.Child(directory, "temporarily-missing-source");
        var heldAside = files.Child(directory, "temporarily-held-source");
        File.WriteAllText(saved.Local!, "source");
        TransferAttributes selected = (await files.StatAsync(saved, token))!;
        foreach (var (move, fromStage, rename) in new[] { (false, false, false), (false, true, false),
            (true, false, false), (true, true, false), (true, false, true) })
        {
            int hashes = 0;
            void OpenMissingSource()
            {
                File.Move(saved.Local!, heldAside.Local!);
                try { using var stream = TransferWindowsPath.OpenRead(saved.Local!); }
                finally { File.Move(heldAside.Local!, saved.Local!); }
            }
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = selected.Size,
                Inspect = path => path.SamePath(saved) ? TransferWindowsPath.Stat(saved.Local!) :
                    path.Local == "out/file" ? null : selected,
                FingerprintEvidence = (path, _) =>
                {
                    if (!path.SamePath(saved)) return [1];
                    hashes++;
                    if (!fromStage) OpenMissingSource();
                    return [1];
                },
                BeforeStartingStage = fromStage ? OpenMissingSource : null,
                RenameOverride = (_, _, _) => throw new InvalidOperationException("Same-pane move continued after a native missing error."),
            };
            var operations = new FileOperations(io, new(), token);
            var selection = new[] { new TransferItem(saved, "file", "file", selected) };
            var output = new TransferPath("out");
            await (rename ? operations.MoveToFolder(selection, output) :
                move ? operations.Move(selection, output, Approve) : operations.Copy(selection, output, Approve))!;
            if (hashes != 1 || io.Staged.Count != (fromStage ? 1 : 0) || io.CommitCount != 0 || io.Removed.Count != 0 || !File.Exists(saved.Local!) ||
                !operations.Results.Any(entry => entry.Reason == "SftpMissing"))
                throw new InvalidOperationException("The transfer continued after a native file-not-found error.");
        }
    }

    private static TransferPath RemoteChild(TransferPath parent, string name) =>
        new(System.Text.Encoding.UTF8.GetBytes(System.Text.Encoding.UTF8.GetString(parent.Remote!) + "/" + name)) { ParentPath = parent };

    private static async Task CheckRetryKindEvidenceAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/in"u8.ToArray());
        var a = RemoteChild(parent, "a");
        var b = RemoteChild(parent, "b");
        var output = new TransferPath("out");
        var file = ControlledFiles.File with { Size = 60, Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var unknown = file with { Kind = TransferKind.Unknown };
        TransferItem item = new(a, "a", "a", file);

        int phase = 0;
        var sparse = file with { Size = null };
        var interrupted = new ControlledFiles
        {
            Inspect = path => !path.SamePath(a) ? null : phase == 1 ? unknown with { Size = 100, Modified = null } : sparse,
            ListOverride = (_, _) => phase == 1
                ? Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Timeout))
                : Task.FromResult<TransferItem[]>([item with { Attributes = sparse }]),
            BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
        };
        var retry = new FileOperations(interrupted, new(), CancellationToken.None);
        await retry.Copy([item with { Attributes = sparse }], output, Approve)!;
        phase = 1;
        if (await retry.Retry(Approve)! != "SftpTimeout") throw new InvalidOperationException("Expected a kind lookup timeout.");
        phase = 2;
        await retry.Retry(Approve)!;
        if (interrupted.SizeBeforeStage != (null, 100L) || interrupted.CommitCount != 0)
            throw new InvalidOperationException("Retry lost a size observed before the kind lookup timed out.");

        foreach (bool reverse in new[] { false, true })
        {
            bool retrying = false;
            int lists = 0;
            TransferItem sibling = new(b, "b", "b", file);
            var files = new ControlledFiles
            {
                Inspect = path => path.SamePath(a) ? retrying ? unknown : file : path.SamePath(b) ? file : null,
                ListOverride = (_, _) =>
                {
                    lists++;
                    return Task.FromResult<TransferItem[]>([item, sibling with { Attributes = file with { Size = 61 } }]);
                },
                BeforeStartingStage = () => throw new SftpException(SftpFailure.Permission),
            };
            retry = new FileOperations(files, new(), CancellationToken.None);
            await retry.Copy(reverse ? [sibling, item] : [item, sibling], output, Approve)!;
            files.Staged.Clear();
            retrying = true;
            await retry.Retry(Approve)!;
            if (lists < 1 || !files.Staged.SequenceEqual(["/in/a"]) || files.CommitCount != 0 ||
                !retry.Results.Any(entry => entry is { Path: "out/b", Reason: "SftpSourceChanged" }))
                throw new InvalidOperationException("Retry ignored a sibling conflict from the shared parent listing.");
        }

        bool denied = true;
        var reclassified = new ControlledFiles
        {
            Inspect = path => !path.SamePath(a) ? null : denied ? throw new SftpException(SftpFailure.Permission) : unknown,
            ListOverride = (_, _) => Task.FromResult<TransferItem[]>([item]),
            StageBytes = 60,
        };
        retry = new FileOperations(reclassified, new(), CancellationToken.None);
        await retry.Copy([item with { Attributes = unknown }], output, Approve)!;
        denied = false;
        await retry.Retry(Approve)!;
        if (!reclassified.Staged.SequenceEqual(["/in/a"]) || reclassified.CommitCount != 1)
            throw new InvalidOperationException("Retry skipped an initially unclassified file verified by its parent listing.");

        reclassified.Staged.Clear();
        await retry.Copy([item with { Attributes = unknown }], output, Approve)!;
        if (!reclassified.Staged.SequenceEqual(["/in/a"]) || reclassified.CommitCount != 2)
            throw new InvalidOperationException("Initial copy skipped a file with a type verified by its parent listing.");

        reclassified.ListOverride = (_, _) => Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Capacity));
        if (await retry.Copy([item], output, Approve)! != "SftpCapacity" ||
            retry.Results is not [{ Reason: "SftpCapacity" }])
            throw new InvalidOperationException("An oversized required parent listing did not report its capacity error.");

        foreach (int interruptedStat in new[] { 1, 2, 0 })
        {
            bool retryConflict = interruptedStat == 0;
            int stats = 0;
            phase = 0;
            var files = new ControlledFiles
            {
                Inspect = path => !path.SamePath(a) ? null : phase switch
                {
                    0 when retryConflict => file with { Size = 100 },
                    0 when ++stats == interruptedStat => unknown with { Size = 100 },
                    1 => unknown with { Size = 100 },
                    _ => sparse,
                },
                ListOverride = (_, _) => phase switch
                {
                    0 => Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Timeout)),
                    1 => Task.FromResult<TransferItem[]>([item]),
                    _ => Task.FromResult<TransferItem[]>([item with { Attributes = sparse }]),
                },
                StageBytes = 60,
                EnforceStagedLength = true,
                BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
            };
            retry = new FileOperations(files, new(), CancellationToken.None);
            await retry.Copy([item with { Attributes = sparse }], output, Approve)!;
            if (retryConflict)
            {
                phase = 1;
                await retry.Retry(Approve)!;
                if (retry.Results is not [{ Reason: "SftpSourceChanged" }])
                    throw new InvalidOperationException("Retry accepted a conflicting size from the parent listing.");
            }
            else if (retry.Results is not [{ Reason: "SftpTimeout" }])
                throw new InvalidOperationException("Initial copy did not encounter the expected kind lookup timeout.");

            phase = 2;
            files.BeforeFinishingStage = null;
            await retry.Retry(Approve)!;
            if (files.SizeBeforeStage != (null, 100L) || files.CommitCount != 0 ||
                retry.Results is not [{ Reason: "SftpSourceChanged" }])
                throw new InvalidOperationException("Retry published a short file after losing its individually observed size.");
        }
    }

    private static async Task CheckRetryFreshSizesAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/input"u8.ToArray());
        var output = new TransferPath("out");
        var sparse = ControlledFiles.File with { Size = null, Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var first = new TransferItem(RemoteChild(parent, "first"), "first", "first", sparse);
        foreach (int changedStat in new[] { 1, 2, 0 })
        {
            int stats = 0;
            bool retrying = false;
            var changed = sparse with { Size = 100, Modified = sparse.Modified!.Value.AddMinutes(1) };
            var files = new ControlledFiles
            {
                Inspect = path => !path.SamePath(first.Path) ? null : retrying ? sparse : changedStat == 0
                    ? sparse with { Kind = TransferKind.Unknown, Modified = null } : ++stats == changedStat ? changed : sparse,
                ListOverride = (_, _) => Task.FromResult<TransferItem[]>(
                    [changedStat == 0 && !retrying ? first with { Attributes = changed } : first]),
                EnforceStagedLength = true,
                StageBytes = 60,
            };
            var operations = new FileOperations(files, new(), CancellationToken.None);
            await operations.Copy([first], output, Approve)!;
            if (operations.Results is not [{ Reason: "SftpSourceChanged" }] || files.Staged.Count != 0)
                throw new InvalidOperationException("A changed timestamp did not stop the original copy.");
            retrying = true;
            await operations.Retry(Approve)!;
            if (files.SizeBeforeStage != (null, 100L) || files.CommitCount != 0 ||
                operations.Results is not [{ Reason: "SftpSourceChanged" }])
                throw new InvalidOperationException("Retry lost the size reported with a changed timestamp.");
        }

        var denied = new TransferItem(RemoteChild(parent, "denied"), "denied", "denied", sparse with { Size = 60 });
        int attempt = 0;
        var shared = new ControlledFiles
        {
            Inspect = path => path.SamePath(first.Path) ? sparse : !path.SamePath(denied.Path) ? null : attempt switch
            {
                0 => denied.Attributes,
                1 => throw new SftpException(SftpFailure.Permission),
                _ => sparse,
            },
            ListOverride = (_, _) => Task.FromResult<TransferItem[]>([first,
                denied with { Attributes = sparse with { Size = attempt == 1 ? 100 : null } }]),
            BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission)),
            EnforceStagedLength = true,
            StageBytes = 60,
        };
        var batch = new FileOperations(shared, new(), CancellationToken.None);
        await batch.Copy([denied, first], output, Approve)!;
        attempt = 1;
        await batch.Retry(Approve)!;
        attempt = 2;
        shared.BeforeFinishingStage = null;
        await batch.Retry(Approve)!;
        if (shared.CommitCount != 1 || !batch.Results.Any(entry => entry is { Path: "out/denied", Reason: "SftpSourceChanged" }))
            throw new InvalidOperationException("An older saved size overrode the fresh listing for a denied source.");

        foreach (bool throwMissing in new[] { false, true })
        {
            attempt = 0;
            shared.CommitCount = 0;
            var original = denied with { Attributes = denied.Attributes with { Size = 100 } };
            shared.Inspect = path => path.SamePath(first.Path) ? sparse : !path.SamePath(original.Path) ? null : attempt switch
            {
                0 => original.Attributes,
                1 when throwMissing => throw new SftpException(SftpFailure.Missing),
                1 => null,
                _ => sparse,
            };
            shared.ListOverride = (_, _) => Task.FromResult<TransferItem[]>([first,
                original with { Attributes = sparse with { Size = attempt == 1 ? 60 : null } }]);
            shared.BeforeFinishingStage = _ => Task.FromException(new SftpException(SftpFailure.Permission));
            await batch.Copy([original, first], output, Approve)!;
            attempt = 1;
            await batch.Retry(Approve)!;
            if (!batch.Results.Any(entry => entry is { Path: "out/denied", Reason: "SftpMissing" }))
                throw new InvalidOperationException("Retry did not report the individually absent source.");
            attempt = 2;
            shared.BeforeFinishingStage = null;
            await batch.Retry(Approve)!;
            if (shared.CommitCount != 1 || !batch.Results.Any(entry => entry is { Path: "out/denied", Reason: "SftpSourceChanged" }))
                throw new InvalidOperationException("Retry adopted a listing size contradicted by an individual absence.");
        }
    }

    private static async Task CheckListedTransferTargetsAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var remote = new TransferPath("/remote"u8.ToArray());
        var local = new TransferPath("local");
        var remoteFile = RemoteChild(remote, "file");
        var localFile = new TransferPath("local/file");
        var file = ControlledFiles.File;
        var unclassified = file with { Kind = TransferKind.Unknown };
        var selected = new TransferItem(remoteFile, "file", "file", unclassified);
        var staged = file with { LocalIdentity = (1UL, Guid.NewGuid()) };
        var files = new ControlledFiles
        {
            Inspect = path => path.SamePath(remoteFile) ? unclassified :
                path.Local?.EndsWith(".part", StringComparison.Ordinal) == true ? staged : null,
            FingerprintOverride = (_, _, _) => Task.FromResult(new byte[] { 1 }),
        };
        var operations = new FileOperations(files, new(), CancellationToken.None);
        foreach (TransferAttributes attributes in new[] { unclassified, file })
        {
            files.ListOverride = (_, _) => Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission));
            await operations.Copy([selected with { Attributes = attributes }], local, Approve)!;
            if (!operations.CanRetry || operations.Results is not [{ Reason: "SftpPermission" }])
                throw new InvalidOperationException("A required parent listing lost its permission error or retry.");
            await operations.Retry(Approve)!;
            if (!operations.CanRetry || operations.Results is not [{ Reason: "SftpPermission" }])
                throw new InvalidOperationException("Retry lost the required listing permission error.");
        }
        files.ListOverride = (_, _) => Task.FromResult<TransferItem[]>([selected with { Attributes = file }]);
        var clipboard = operations.CaptureClipboardAsync([selected], CancellationToken.None);
        await operations.Paste(clipboard, local, false, false, "copy", Approve, _ => { })!;
        if (files.CommitCount != 1 || operations.Results is not [{ Reason: "TransferDone" }])
            throw new InvalidOperationException("Paste could not use a source whose type was supplied by a fresh parent listing.");

        files.ChildOverride = (path, name) => path.Remote is not null ? RemoteChild(path, name) : new(path.Local + "/" + name);
        files.Inspect = path => path.SamePath(remoteFile) ? unclassified : file;
        files.ListOverride = (_, _) => ListRemoteTarget(file);
        int prompts = 0, replacements = 0;
        files.RenameOverride = (_, target, _) =>
        {
            if (target.SamePath(remoteFile)) replacements++;
            return Task.CompletedTask;
        };
        await operations.Copy([new(localFile, "file", "file", file)], remote, question =>
        {
            if (question.Kind == TransferQuestionKind.Overwrite) prompts++;
            return Approve(question);
        })!;
        if (prompts != 1 || replacements != 1 || operations.Results is not [{ Reason: "TransferDone" }])
            throw new InvalidOperationException("Copy could not replace a file whose type was supplied by a fresh parent listing.");

        var targetTime = DateTimeOffset.FromUnixTimeSeconds(901);
        foreach (bool replacementChanged in new[] { true, false })
        {
            bool writing = false;
            int targetReads = 0;
            var sizes = new List<long?>();
            replacements = 0;
            files.Inspect = path => path.SamePath(remoteFile) ? file with
                { Kind = !replacementChanged && ++targetReads % 2 != 0 ? TransferKind.Unknown : TransferKind.File, Size = null }
                : file;
            files.ListOverride = (_, _) => ListRemoteTarget(file with { Size = writing && replacementChanged ? 120 : 60, Modified = targetTime });
            files.BeforeFinishingStage = _ => { writing = true; return Task.CompletedTask; };
            await operations.Copy([new(localFile, "file", "file", file)], remote, question =>
            {
                if (question.Kind != TransferQuestionKind.Overwrite) return Approve(question);
                sizes.Add(question.Existing?.Size);
                return ValueTask.FromResult(sizes.Count > 1 ? TransferChoice.Skip : TransferChoice.Overwrite);
            })!;
            if (replacementChanged ? !sizes.SequenceEqual([60L, 120L]) || replacements != 0
                : !sizes.SequenceEqual([60L]) || replacements != 1)
                throw new InvalidOperationException("The overwrite check discarded current destination attributes from the parent listing.");
        }
        files.BeforeFinishingStage = null;

        int listingReads = 0;
        prompts = 0;
        replacements = 0;
        files.Inspect = path => path.SamePath(remoteFile) ? file with { Size = null, Modified = targetTime } : file;
        files.ListOverride = (_, _) => ListRemoteTarget(file with { Size = ++listingReads % 2 == 1 ? 60 : null, Modified = targetTime });
        await operations.Copy([new(localFile, "file", "file", file)], remote, question =>
        {
            if (question.Kind != TransferQuestionKind.Overwrite) return Approve(question);
            return ValueTask.FromResult(++prompts < 4 ? TransferChoice.Overwrite : TransferChoice.Cancel);
        })!;
        if (prompts != 1 || replacements != 1 || operations.Results is not [{ Reason: "TransferDone" }])
            throw new InvalidOperationException("Omitted remote size caused a second overwrite confirmation.");

        Task<TransferItem[]> ListRemoteTarget(TransferAttributes attributes) =>
            Task.FromResult<TransferItem[]>(files.StagedPath is { Remote: not null } stage
                ? [selected with { Attributes = attributes }, new(stage, "part", "part", file)]
                : [selected with { Attributes = attributes }]);

        var targetFolder = RemoteChild(remote, "folder");
        var localFolder = new TransferPath("local/folder");
        var timestamp = DateTimeOffset.FromUnixTimeSeconds(901);
        var source = new TransferItem(localFolder, "folder", "folder", ControlledFiles.Directory with
            { Modified = timestamp, LocalIdentity = (1UL, Guid.NewGuid()) });
        foreach (var (initialSize, undoSize, changeTime, refuse) in new (long?, long?, bool, bool)[]
            { (null, null, true, false), (null, 0, false, false), (0, null, false, false), (null, null, false, true) })
        {
            bool created = false, undoing = false;
            var folder = ControlledFiles.Directory;
            files.SupportsHistory = true;
            files.Inspect = path => path.SamePath(localFolder) ? source.Attributes : path.SamePath(targetFolder) && created
                ? folder with { Kind = refuse ? TransferKind.Unknown : TransferKind.Directory, Size = undoing ? undoSize : initialSize } : null;
            files.ListOverride = (path, _) => !path.SamePath(remote) || !created ? Task.FromResult(Array.Empty<TransferItem>()) :
                refuse ? Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Permission)) :
                Task.FromResult<TransferItem[]>([new(targetFolder, "folder", "folder", folder with
                { Size = undoing ? undoSize : initialSize, Modified = undoing && changeTime ? timestamp.AddMinutes(1) : timestamp })]);
            files.CreateFolder = (_, _) => { created = true; return Task.CompletedTask; };
            operations = new FileOperations(files, new(), CancellationToken.None);
            await operations.Copy([source], remote, Approve)!;
            if (refuse)
            {
                if (!created || !operations.CanRetry || operations.CanUndo || operations.Results is not [{ Reason: "SftpPermission" }])
                    throw new InvalidOperationException("A directory readback failure was hidden by a success result.");
                continue;
            }
            if (!operations.CanUndo) throw new InvalidOperationException("The copied directory has no Undo record.");
            undoing = true;
            int confirmations = 0;
            string outcome = await operations.Undo(_ =>
            {
                confirmations++;
                return ValueTask.FromResult(TransferChoice.Cancel);
            })!;
            if (changeTime ? confirmations != 0 || outcome != "SftpSourceChanged" : confirmations != 1 || outcome != "TransferCancelled")
                throw new InvalidOperationException("Undo confused a directory's changed time with its omitted size.");
        }

        foreach (DateTimeOffset? finalTime in new DateTimeOffset?[] { null, timestamp.AddMinutes(1) })
        {
            bool created = false, undoing = false;
            int checks = 0;
            files.Inspect = path => path.SamePath(localFolder) ? source.Attributes : path.SamePath(targetFolder) && created
                ? ControlledFiles.Directory with { Modified = undoing ? timestamp.AddMinutes(1) : ++checks == 1 ? timestamp : finalTime }
                : null;
            files.ListOverride = (path, _) => Task.FromResult<TransferItem[]>(path.SamePath(remote)
                ? [new(targetFolder, "folder", "folder", ControlledFiles.Directory)] : []);
            files.CreateFolder = (_, _) => { created = true; return Task.CompletedTask; };
            operations = new FileOperations(files, new(), CancellationToken.None);
            await operations.Copy([source], remote, Approve)!;
            if (finalTime is not null)
            {
                if (operations.CanUndo || operations.Results is not [{ Reason: "SftpDestinationChanged" }])
                    throw new InvalidOperationException("The copied empty directory adopted a changed timestamp in its history.");
                continue;
            }
            if (!operations.CanUndo) throw new InvalidOperationException("The empty directory did not keep its history.");
            undoing = true;
            int confirms = 0;
            if (await operations.Undo(_ => { confirms++; return ValueTask.FromResult(TransferChoice.Cancel); })! != "SftpSourceChanged" || confirms != 0)
                throw new InvalidOperationException("Undo lost the timestamp recorded immediately after creating the empty directory.");
        }
    }

    private static async Task CheckReappearingOverwriteAsync()
    {
        var source = new TransferPath("local/a");
        var output = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(output, "a");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = file with { LocalIdentity = (1, Guid.NewGuid()) };
        foreach (bool useHistory in new[] { false, true })
        foreach (TransferChoice secondChoice in new[] { TransferChoice.Skip, TransferChoice.Overwrite })
        {
            int reads = 0, confirmations = 0, warnings = 0;
            bool staged = false;
            var modes = new List<bool>();
            var io = new ControlledFiles
            {
                SupportsHistory = useHistory,
                ChildOverride = RemoteChild,
                Inspect = path => path.SamePath(source) ? local : path.SamePath(target) && staged && ++reads == 1 ? null : file,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                BeforeStartingStage = () => staged = true,
                ObserveRenameMode = modes.Add,
                RenameOverride = (_, _, _) => modes.Count == 1
                    ? Task.FromException(new SftpException(SftpFailure.ServerError)) : Task.CompletedTask,
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy([new(source, "a", "a", local)], output, question =>
            {
                if (question.Kind == TransferQuestionKind.Irreversible) warnings++;
                return ValueTask.FromResult(question.Kind == TransferQuestionKind.Overwrite && ++confirmations == 2
                    ? secondChoice : TransferChoice.Overwrite);
            })!;
            bool skipped = secondChoice == TransferChoice.Skip;
            bool[] expectedModes = skipped ? [false] : [false, true];
            if (confirmations != 2 || warnings != (useHistory ? 2 : 0) || !modes.SequenceEqual(expectedModes) ||
                operations.Results is not [{ } row] || row.Reason != (skipped ? "TransferSkipped" : "TransferDone"))
                throw new InvalidOperationException("A new file at a previously approved but absent path reused the old overwrite approval.");
        }
    }

    private static async Task CheckPublicationOverwriteAsync()
    {
        var source = new TransferPath("local/a");
        var output = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(output, "a");
        var original = ControlledFiles.File with { Size = 8, Modified = DateTimeOffset.UnixEpoch };
        var replacement = original with { Size = 16, Modified = DateTimeOffset.UnixEpoch.AddSeconds(10) };
        foreach (var (secondChoice, observation) in new[]
        {
            (TransferChoice.Skip, "target-changed"), (TransferChoice.Overwrite, "target-changed"),
            (TransferChoice.Overwrite, "stage-changed"), (TransferChoice.Overwrite, "stage-missing"),
            (TransferChoice.Overwrite, "target-conflict"), (TransferChoice.Overwrite, "stage-conflict"),
        })
        {
            var displayed = new List<TransferAttributes?>();
            bool changed = false, published = false;
            var io = new ControlledFiles
            {
                ChildOverride = RemoteChild,
                Inspect = path => path.SamePath(target) ? changed ? replacement : original : ControlledFiles.File,
                ObservePublicationListings = (stage, path, observe) =>
                {
                    changed = true;
                    var rows = new List<TransferItem> { new(path, "a", "a", replacement with { Modified = null }) };
                    if (observation != "stage-missing")
                        rows.Add(new(stage, "part", "part", ControlledFiles.File with { Size = observation == "stage-changed" ? 2 : 1 }));
                    if (observation == "stage-conflict")
                        rows.Add(new(stage, "part", "part", ControlledFiles.File with { Size = 2 }));
                    rows.Add(new(path, "a", "a", replacement with { Size = observation == "target-conflict" ? 32 : null }));
                    observe(output, rows.ToArray());
                },
                RenameOverride = (_, _, _) => { published = true; return Task.CompletedTask; },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy([new(source, "a", "a", ControlledFiles.File)], output, question =>
            {
                if (question.Kind != TransferQuestionKind.Overwrite) return ValueTask.FromResult(TransferChoice.Overwrite);
                displayed.Add(question.Existing);
                return ValueTask.FromResult(displayed.Count == 1 ? TransferChoice.Overwrite : secondChoice);
            })!;
            if (observation != "target-changed")
            {
                string expectedReason = observation switch
                {
                    "target-conflict" => "SftpDestinationChanged",
                    "stage-missing" => "SftpTemporaryMissing",
                    _ => "SftpTemporaryChanged",
                };
                if (published || !displayed.SequenceEqual([original]) ||
                    !operations.Results.Any(row => row.Reason == expectedReason && (observation != "target-conflict"
                        ? row.Destination == "/out/a" && row.Path.StartsWith("/out/.tabtty-", StringComparison.Ordinal) &&
                            row.Path.EndsWith(".part", StringComparison.Ordinal)
                        : row.Path == "/out/a")) ||
                    io.Removed.Count != (observation == "target-conflict" ? 1 : 0))
                    throw new InvalidOperationException($"Publication did not handle the {observation} observation safely.");
                if (observation is "stage-changed" or "stage-conflict" &&
                    !operations.Results.Any(row => row is { Destination: "/out/a", Reason: "TransferTemporaryRemains" }))
                    throw new InvalidOperationException("The temporary cleanup result lost the transfer destination.");
            }
            else if (!displayed.SequenceEqual([original, replacement]) || published != (secondChoice == TransferChoice.Overwrite))
                throw new InvalidOperationException("Publication did not request a new overwrite approval for changed listing attributes.");
        }
    }

    private static async Task CheckLocalCommitReapprovalAsync()
    {
        var source = RemoteChild(new TransferPath("/in"u8.ToArray()), "a");
        var output = new TransferPath("out");
        var target = new TransferPath("out/a");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = file with { LocalIdentity = (1, Guid.NewGuid()) };
        var staged = file with { LocalIdentity = (1, Guid.NewGuid()) };
        foreach (TransferChoice secondChoice in new[] { TransferChoice.Skip, TransferChoice.Overwrite })
        {
            var prompts = new List<TransferQuestionKind>();
            int checks = 0;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                Inspect = path => path.SamePath(source) ? file : path.SamePath(target) ? local : staged,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                LocalCommitCheck = approved => TransferAttributes.SameOverwriteTarget(approved, ++checks == 1 ? null : local),
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy([new(source, "a", "a", file)], output, question =>
            {
                prompts.Add(question.Kind);
                return ValueTask.FromResult(question.Kind == TransferQuestionKind.Overwrite && prompts.Count == 4
                    ? secondChoice : TransferChoice.Overwrite);
            })!;
            bool skipped = secondChoice == TransferChoice.Skip;
            if (!prompts.SequenceEqual([TransferQuestionKind.Irreversible, TransferQuestionKind.Overwrite,
                    TransferQuestionKind.Irreversible, TransferQuestionKind.Overwrite]) || checks != (skipped ? 1 : 2) ||
                io.CommitCount != (skipped ? 0 : 1) || operations.Results is not [{ } row] ||
                row.Reason != (skipped ? "TransferSkipped" : "TransferDone"))
                throw new InvalidOperationException("A failed final local destination check did not invalidate overwrite approval.");
        }
    }

    private static async Task CheckCutWithLocalDestinationFailureAsync()
    {
        var source = RemoteChild(new TransferPath("/in"u8.ToArray()), "held");
        var output = new TransferPath("out");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = file with { LocalIdentity = (1, Guid.NewGuid()) };
        foreach (SftpFailure failure in new[] { SftpFailure.Permission, SftpFailure.Timeout, SftpFailure.UnknownOutcome })
        {
            bool beforeStage = failure == SftpFailure.Permission;
            bool unknown = failure == SftpFailure.UnknownOutcome;
            int removalChecks = 0;
            ClipboardEntry[]? retained = null;
            var io = new ControlledFiles { SupportsHistory = true, FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]) };
            io.Inspect = path => path.SamePath(source) ? file : path.Local == "out/held" && io.CommitCount == 0 ? null : local;
            if (beforeStage) io.BeforeStartingStage = () => throw new SftpException(failure);
            io.BeforeSourceRemoval = _ =>
            {
                removalChecks++;
                throw new SftpException(failure);
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = operations.CaptureClipboardAsync([new(source, "held", "held", file)], CancellationToken.None);
            string status = await operations.Paste(clipboard, output, true, false, "copy",
                _ => ValueTask.FromResult(TransferChoice.Overwrite), entries => retained = entries)!;
            if (status != (beforeStage ? "TransferFinished" : "Sftp" + failure) || io.CommitCount != (beforeStage ? 0 : 1) ||
                removalChecks != (beforeStage ? 0 : 1) || io.Removed.Contains("/in/held") || retained?.Length != (unknown ? 0 : 1) ||
                operations.Results.Count(entry => entry is { Path: "/in/held", Reason: "TransferMoveSourceRetained" }) != (unknown ? 0 : 1) ||
                !operations.Results.Any(entry => entry.Path == (beforeStage ? "out/held" : "/in/held") && entry.Reason == "Sftp" + failure) ||
                (unknown && operations.UnresolvedForClose() is not [{ Path: "/in/held", Reason: "SftpUnknownOutcome", Mutation: FileMutation.Delete }]))
                throw new InvalidOperationException($"Cut reported or retained the wrong source state after {failure}.");
        }
    }

    private static async Task CheckCutSourceOutcomesAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/in"u8.ToArray());
        var source = RemoteChild(parent, "held");
        var output = new TransferPath("out");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = file with { LocalIdentity = (1, Guid.NewGuid()) };
        var selected = new TransferItem(source, "held", "held", file);
        foreach (string scenario in new[] { "temporary-gone", "source-gone", "source-recreated" })
        {
            bool targetStaged = scenario != "temporary-gone";
            bool sourceMoved = scenario == "source-recreated";
            ClipboardEntry[] retained = [];
            var io = new ControlledFiles { SupportsHistory = true, FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]) };
            io.Inspect = path => path.SamePath(source) ? scenario == "source-gone" && io.CommitCount != 0 ? null : file :
                path.Local == "out/held" && io.CommitCount != 0 || path.Local?.EndsWith(".part", StringComparison.Ordinal) == true && targetStaged
                    ? local : null;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = operations.CaptureClipboardAsync([selected], CancellationToken.None);
            if (await operations.Paste(clipboard, output, true, false, "copy", Approve, entries => retained = entries)! != "TransferFinished" ||
                io.CommitCount != (targetStaged ? 1 : 0) || io.Removed.Count != (sourceMoved ? 1 : 0) ||
                retained.Length != (targetStaged ? 0 : 1) ||
                operations.Results.Count(entry => entry is { Path: "/in/held", Reason: "TransferMoveSourceRetained" }) != (targetStaged ? 0 : 1) ||
                operations.Results.Count(entry => entry is { Path: "/in/held", Reason: "TransferMoved" }) != (sourceMoved ? 1 : 0))
                throw new InvalidOperationException($"Cut did not reconcile the result and clipboard for {scenario}.");
            if (sourceMoved)
            {
                // The provider exposes the same bytes and attributes at the original path immediately after removal.
                await operations.Paste(Task.FromResult(retained), new TransferPath("out2"), true, false, "copy", Approve, _ => { })!;
                if (io.CommitCount != 1 || io.Removed.Count != 1)
                    throw new InvalidOperationException("Paste moved the file recreated at a completed cut path.");
            }
        }

        var renameOutput = new TransferPath("/out"u8.ToArray());
        var renameTarget = RemoteChild(renameOutput, "held");
        int renames = 0, afterRenameReads = 0;
        ClipboardEntry[]? renameRetained = null;
        var remoteIo = new ControlledFiles
        {
            SupportsHistory = true,
            ChildOverride = RemoteChild,
            Inspect = path => path.SamePath(source) ? file : path.SamePath(renameTarget) && renames != 0 && ++afterRenameReads == 1
                ? throw new SftpException(SftpFailure.ServerError) : null,
            FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
            RenameOverride = (_, _, _) => { renames++; return Task.CompletedTask; },
        };
        var remoteOperations = new FileOperations(remoteIo, new(), CancellationToken.None);
        await remoteOperations.Paste(remoteOperations.CaptureClipboardAsync([selected], CancellationToken.None), renameOutput,
            true, true, "copy", Approve, entries => renameRetained = entries)!;
        if (renames != 1 || remoteIo.Staged.Count != 0 || renameRetained is not { Length: 0 })
            throw new InvalidOperationException("A readback failure replayed a successful same-side cut rename.");
    }

    private static async Task CheckInvalidatedCutSourcesAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var input = new TransferPath("/in"u8.ToArray());
        var output = new TransferPath("out");
        var source = RemoteChild(input, "file");
        var time = DateTimeOffset.FromUnixTimeSeconds(901);
        var file = ControlledFiles.File with { Modified = time };
        var local = file with { LocalIdentity = (1, Guid.NewGuid()) };
        var selected = new TransferItem(source, "file", "file", file);
        foreach (bool missing in new[] { false, true })
        {
            int sourceReadsAfterCapture = 0;
            bool captured = false;
            ClipboardEntry[]? retained = null;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                Inspect = path => path.SamePath(source) ? captured && ++sourceReadsAfterCapture == 1 && missing ? null : file :
                    path.Local?.EndsWith(".part", StringComparison.Ordinal) == true ? local : null,
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = await operations.CaptureClipboardAsync([selected], CancellationToken.None);
            captured = true;
            await operations.Paste(Task.FromResult(clipboard), missing ? output : input, true, !missing, "copy", Approve,
                entries => retained = entries)!;
            if (missing)
            {
                if (retained is not { Length: 0 } || sourceReadsAfterCapture != 1 || io.CommitCount != 0 ||
                    operations.Results is not [{ Reason: "SftpSourceChanged" }])
                    throw new InvalidOperationException("Paste rechecked and retained a cut path already observed missing.");
                await operations.Paste(Task.FromResult(retained), output, true, false, "copy", Approve, _ => { })!;
                if (io.CommitCount != 0 || io.Removed.Count != 0)
                    throw new InvalidOperationException("A second Paste moved the file that reappeared at a stale cut path.");
            }
            else if (retained is not { Length: 1 } || io.CommitCount != 0 ||
                operations.Results is not [{ Reason: "TransferSkipped" }, { Path: "/in/file", Reason: "TransferMoveSourceRetained" }])
                throw new InvalidOperationException("Pasting into the source directory failed to report the verified retained cut entry.");
        }

        var tree = RemoteChild(input, "tree");
        var folder = ControlledFiles.Directory with { Modified = time };
        var localFolder = folder with { LocalIdentity = (1, Guid.NewGuid()) };
        foreach (bool nested in new[] { false, true })
        foreach (bool childDisappears in new[] { false, true })
        {
            var sourceFolder = nested ? RemoteChild(tree, "nested") : tree;
            var a = RemoteChild(sourceFolder, "a");
            var b = RemoteChild(sourceFolder, "b");
            string destination = nested ? "out/tree/nested" : "out/tree";
            var destinationFolder = nested ? localFolder with { LocalIdentity = (1, Guid.NewGuid()) } : localFolder;
            bool pasting = false;
            int childChecks = 0;
            ClipboardEntry[]? retained = null;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                ListOverride = (path, _) => Task.FromResult<TransferItem[]>(nested && path.SamePath(tree)
                    ? [new(sourceFolder, "nested", "nested", folder)]
                    : path.SamePath(sourceFolder) ? [new(a, "a", "a", file), new(b, "b", "b", file)] : []),
            };
            io.Inspect = path => path.SamePath(tree) || path.SamePath(sourceFolder) ? folder :
                path.SamePath(a) && pasting && ++childChecks == 2 && childDisappears ? null : path.SamePath(a) || path.SamePath(b) ? file :
                path.Local == "out/tree" ? localFolder : path.Local == destination ? destinationFolder :
                path.Local == destination + "/b" || path.Local == destination + "/a" && io.CommitCount != 0 ||
                    path.Local?.EndsWith(".part", StringComparison.Ordinal) == true ? local : null;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = await operations.CaptureClipboardAsync([new(tree, "tree", "tree", folder)], CancellationToken.None);
            pasting = true;
            await operations.Paste(Task.FromResult(clipboard), output, true, false, "copy", question => ValueTask.FromResult(
                question.Kind == TransferQuestionKind.Overwrite ? TransferChoice.Skip : TransferChoice.Overwrite), entries => retained = entries)!;
            string movedPath = io.Display(a);
            string[] deletedPaths = childDisappears ? [] : [movedPath];
            if (io.CommitCount != deletedPaths.Length || !io.Removed.SequenceEqual(deletedPaths) || retained is not { Length: 0 } ||
                operations.Results.Any(entry => entry.Path == movedPath && entry.Reason == "TransferMoved") == childDisappears)
                throw new InvalidOperationException("A missing or moved descendant did not invalidate its ancestor's cut snapshot.");
            await operations.Paste(Task.FromResult(retained), new TransferPath("out2"), true, false, "copy", Approve, _ => { })!;
            if (io.CommitCount != deletedPaths.Length || !io.Removed.SequenceEqual(deletedPaths))
                throw new InvalidOperationException("A later Paste moved the recreated child of an invalidated cut tree.");
        }
    }

    private static async Task CheckCutVerificationPhasesAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var parent = new TransferPath("/in"u8.ToArray());
        var source = RemoteChild(parent, "file");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = file with { LocalIdentity = (1, Guid.NewGuid()) };
        foreach (string phase in new[] { "planning", "execution", "same-side", "before-rename", "published", "omitted-kind", "collision",
            "plan-kind", "plan-time", "listed-kind", "listed-absent", "destination-parent", "final-kind",
            "listed-file-first", "listed-directory-first" })
        {
            bool retainedExpected = phase is "omitted-kind" or "collision" or "destination-parent";
            bool sameSide = phase is "same-side" or "before-rename" or "collision" or "destination-parent";
            var output = sameSide ? new TransferPath("/out"u8.ToArray()) : new TransferPath("out");
            var target = sameSide ? RemoteChild(output, "file") : new TransferPath("out/file");
            int sourceReads = 0, renames = 0;
            bool takingSnapshot = true, observedChange = false;
            ClipboardEntry[]? retained = null;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                ChildOverride = (path, name) => path.Remote is not null ? RemoteChild(path, name) : new(path.Local + "/" + name) { ParentPath = path },
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                ListOverride = (_, _) => Task.FromResult(CheckListing()),
                RenameOverride = (_, _, _) =>
                {
                    renames++;
                    return phase == "destination-parent" ? Task.FromException(new SftpException(SftpFailure.Missing)) : Task.CompletedTask;
                },
            };
            if (phase == "final-kind")
                io.BeforeSourceRemoval = _ =>
                {
                    observedChange = true;
                    TransferSnapshot.MergeFinalRemovalAttributes(ControlledFiles.Directory, file, TransferKind.File, TransferKind.File);
                };
            io.Inspect = path => path.SamePath(source) ? CheckSource() : path.SamePath(target) ?
                phase == "collision" ? file : io.CommitCount != 0 ? local : null :
                path.Local?.EndsWith(".part", StringComparison.Ordinal) == true ? local : null;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = await operations.CaptureClipboardAsync([new(source, "file", "file", file)], CancellationToken.None);
            takingSnapshot = false;
            await operations.Paste(Task.FromResult(clipboard), output, true, sameSide, "copy", Approve, entries => retained = entries)!;
            int publications = phase is "published" or "final-kind" ? 1 : 0;
            if (retained?.Length != (retainedExpected ? 1 : 0) || observedChange == retainedExpected || io.CommitCount != publications ||
                renames != (phase == "destination-parent" ? 1 : 0) || io.Removed.Contains("/in/file") ||
                operations.Results.Any(entry => entry is { Path: "/in/file", Reason: "TransferMoveSourceRetained" }) != retainedExpected)
                throw new InvalidOperationException($"Cut lost the observed source state during {phase}.");
            if (!retainedExpected)
            {
                await operations.Paste(Task.FromResult(retained!), new TransferPath("out2"), true, false, "copy", Approve, _ => { })!;
                if (io.CommitCount != publications || io.Removed.Contains("/in/file"))
                    throw new InvalidOperationException($"A later Paste moved a replacement after source absence during {phase}.");
            }

            TransferAttributes? CheckSource()
            {
                if (takingSnapshot) return file;
                sourceReads++;
                bool missing = phase switch
                {
                    "planning" or "same-side" => sourceReads == 2,
                    "execution" or "before-rename" => sourceReads == 3,
                    "published" => io.CommitCount != 0 && !observedChange,
                    _ => false,
                };
                if (missing) { observedChange = true; return null; }
                if (sourceReads == 2 && phase is "plan-kind" or "plan-time")
                {
                    observedChange = true;
                    return phase == "plan-kind" ? ControlledFiles.Directory : file with { Modified = file.Modified!.Value.AddMinutes(1) };
                }
                return sourceReads == 1 && phase is "omitted-kind" or "listed-kind" or "listed-absent" or
                    "listed-file-first" or "listed-directory-first"
                    ? file with { Kind = TransferKind.Unknown } : file;
            }

            TransferItem[] CheckListing()
            {
                if (phase is "listed-kind" or "listed-absent" or "listed-file-first" or "listed-directory-first") observedChange = true;
                if (phase == "listed-absent") return [];
                var regular = new TransferItem(source, "file", "file", file);
                var directory = regular with { Attributes = ControlledFiles.Directory };
                if (phase == "listed-file-first") return [regular, directory];
                if (phase == "listed-directory-first") return [directory, regular];
                return [new(source, "file", "file", phase == "listed-kind" ? ControlledFiles.Directory : file with { Kind = TransferKind.Unknown })];
            }
        }
    }

    private static async Task CheckCutDirectoryListingChangesAsync()
    {
        var source = RemoteChild(new TransferPath("/in"u8.ToArray()), "folder");
        var child = RemoteChild(source, "a");
        var time = DateTimeOffset.FromUnixTimeSeconds(901);
        var directory = ControlledFiles.Directory with { Modified = time };
        var file = ControlledFiles.File with { Modified = time };
        var selected = new TransferItem(source, "folder", "folder", directory);
        foreach (string change in new[] { "missing", "replaced", "verification-time", "verification-kind", "planning-time" })
        {
            bool pasting = false;
            int pasteListings = 0;
            bool duringVerification = change.StartsWith("verification", StringComparison.Ordinal);
            TransferAttributes saved = change == "planning-time" ? file with { Modified = null } : file;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                InspectAsync = (path, _) =>
                {
                    if (path.SamePath(source)) return Task.FromResult<TransferAttributes?>(directory);
                    if (!path.SamePath(child)) return Task.FromResult<TransferAttributes?>(null);
                    if (pasting && change == "verification-kind")
                        return Task.FromException<TransferAttributes?>(new SftpException(SftpFailure.Permission));
                    return Task.FromResult<TransferAttributes?>(change == "planning-time" && pasteListings == 2
                        ? file with { Modified = time.AddMinutes(1) } : saved);
                },
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                ListOverride = (path, _) =>
                {
                    if (!path.SamePath(source)) return Task.FromResult(Array.Empty<TransferItem>());
                    TransferAttributes observed = saved;
                    if (pasting && ++pasteListings == (duringVerification ? 1 : 2))
                    {
                        if (change == "missing") return Task.FromResult(Array.Empty<TransferItem>());
                        observed = change is "replaced" or "verification-kind" ? directory : file;
                        if (change == "verification-time") observed = file with { Modified = time.AddMinutes(1) };
                    }
                    return Task.FromResult<TransferItem[]>([new(child, "a", "a", observed)]);
                },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = await operations.CaptureClipboardAsync([selected], CancellationToken.None);
            pasting = true;
            ClipboardEntry[]? retained = null;
            await operations.Paste(Task.FromResult(clipboard), new TransferPath("out"), true, false, "copy",
                _ => ValueTask.FromResult(TransferChoice.Overwrite), entries => retained = entries)!;
            if (pasteListings < (duringVerification ? 1 : 2) || retained is not { Length: 0 } ||
                io.CommitCount != 0 || io.Removed.Count != 0 ||
                !operations.Results.Any(row => row.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException($"Cut kept a directory whose child listing showed {change}.");
        }
    }

    private static async Task CheckCutRetainsUnmodifiedItemsAsync()
    {
        var input = new TransferPath("C:/input");
        var output = new TransferPath("D:/out");
        var sourceFolder = ControlledFiles.Directory with { LocalIdentity = (1, Guid.NewGuid()) };
        var outputFolder = ControlledFiles.Directory with { LocalIdentity = (2, Guid.NewGuid()) };
        foreach (bool cancelAtWarning in new[] { false, true })
        {
            var items = (cancelAtWarning ? new[] { "a", "b" } : ["a"]).Select(name =>
                new TransferItem(new TransferPath(input.Local + "/" + name) { ParentPath = input }, name, name,
                    ControlledFiles.File with { LocalIdentity = (1, Guid.NewGuid()) })).ToArray();
            bool attempted = false;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                Inspect = path => path.SamePath(input) ? sourceFolder : path.SamePath(output) ? attempted ? null : outputFolder :
                    cancelAtWarning && path.Local == "D:/out/a" ? items[0].Attributes : items.FirstOrDefault(item => item.Path.SamePath(path))?.Attributes,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                BeforeStartingStage = () => { attempted = true; throw new DirectoryNotFoundException(); },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = await operations.CaptureClipboardAsync(items, CancellationToken.None);
            ClipboardEntry[]? retained = null;
            string status = await operations.Paste(Task.FromResult(clipboard), output, true, !cancelAtWarning, "copy",
                _ => ValueTask.FromResult(TransferChoice.Cancel), entries => retained = entries)!;
            string[] reported = operations.Results.Where(row => row.Reason == "TransferMoveSourceRetained").Select(row => row.Path).ToArray();
            if (attempted == cancelAtWarning || retained?.Length != items.Length || io.CommitCount != 0 || io.Removed.Count != 0 ||
                status != (cancelAtWarning ? "TransferCancelled" : "TransferFinished") ||
                !reported.SequenceEqual(items.Select(item => item.Path.Local)))
                throw new InvalidOperationException($"Cut did not retain and report the unchanged sources after {status}.");
        }
    }

    private static async Task CheckCutDirectorySiblingEvidenceAsync()
    {
        var tree = RemoteChild(new TransferPath("/in"u8.ToArray()), "tree");
        var a = RemoteChild(tree, "a");
        var b = RemoteChild(tree, "b");
        var time = DateTimeOffset.FromUnixTimeSeconds(901);
        var directory = ControlledFiles.Directory with { Modified = time };
        var file = ControlledFiles.File with { Modified = time };
        var localDirectory = directory with { LocalIdentity = (1, Guid.NewGuid()) };
        var localFile = file with { LocalIdentity = (1, Guid.NewGuid()) };
        var otherLocalFile = file with { LocalIdentity = (1, Guid.NewGuid()) };
        foreach (string phase in new[] { "later-sibling", "duplicate", "after-skips" })
        {
            bool pasting = false, listedChange = false;
            int skips = 0;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                Inspect = path => path.SamePath(tree) ? directory :
                    path.SamePath(a) && listedChange && phase == "later-sibling" ? throw new SftpException(SftpFailure.Permission) :
                    path.SamePath(a) || path.SamePath(b) ? file :
                    phase != "after-skips" ? null : path.Local switch
                    {
                        "out/tree" => localDirectory,
                        "out/tree/b" => otherLocalFile,
                        _ => localFile,
                    },
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                ListOverride = (path, _) =>
                {
                    if (!path.SamePath(tree)) return Task.FromResult(Array.Empty<TransferItem>());
                    var first = new TransferItem(a, "a", "a", file);
                    var second = new TransferItem(b, "b", "b", file);
                    if (!pasting || listedChange || phase == "after-skips" && skips != 2)
                        return Task.FromResult<TransferItem[]>([first, second]);
                    listedChange = true;
                    var replacement = second with { Attributes = directory };
                    return Task.FromResult<TransferItem[]>(phase == "duplicate" ? [first, second, replacement] : [first, replacement]);
                },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = await operations.CaptureClipboardAsync([new(tree, "tree", "tree", directory)], CancellationToken.None);
            pasting = true;
            ClipboardEntry[]? retained = null;
            await operations.Paste(Task.FromResult(clipboard), new TransferPath("out"), true, false, "copy", question =>
            {
                if (question.Kind != TransferQuestionKind.Overwrite) return ValueTask.FromResult(TransferChoice.Overwrite);
                skips++;
                return ValueTask.FromResult(TransferChoice.Skip);
            }, entries => retained = entries)!;
            if (!listedChange || retained is not { Length: 0 } || skips != (phase == "after-skips" ? 2 : 0) ||
                io.CommitCount != 0 || io.Removed.Count != 0 ||
                !operations.Results.Any(row => row.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException($"Cut retained a tree after its listing showed a changed child during {phase}.");
        }
    }

    private static async Task CheckCutSharedParentChangeAsync()
    {
        var ancestor = new TransferPath("/in"u8.ToArray());
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        foreach (string phase in new[] { "first-paste-item", "second-paste-item", "typed-directory", "capture", "ordinary-move",
            "ordinary-copy", "same-pane-drag" })
        {
            TransferPath parent = phase == "typed-directory" ? new("/in/typed"u8.ToArray()) : ancestor;
            var items = new[] { "a", "b" }.Select(name => new TransferItem(RemoteChild(parent, name), name, name, file)).ToArray();
            TransferPath failing = items[phase is "second-paste-item" or "capture" ? 1 : 0].Path;
            bool verifying = phase is "capture" or "ordinary-move" or "ordinary-copy" or "same-pane-drag", observed = false;
            int renames = 0;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                ChildOverride = (parent, name) => parent.Remote is not null ? RemoteChild(parent, name)
                    : new TransferPath(parent.Local + "/" + name) { ParentPath = parent },
                Inspect = path => items.Any(item => path.SamePath(item.Path)) ? file : null,
                RenameOverride = (_, _, _) => { renames++; return Task.CompletedTask; },
                FingerprintOverride = (path, _, _) =>
                {
                    if (verifying && !observed && path.SamePath(failing))
                    {
                        observed = true;
                        return Task.FromException<byte[]>(SftpException.PathChangeAt(ancestor, PathChange.Missing, SftpFailure.InvalidName));
                    }
                    return Task.FromResult<byte[]>([1]);
                },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            ClipboardEntry[]? retained = [];
            var destination = new TransferPath("out");
            if (phase == "ordinary-move")
                await operations.Move(items, destination, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            else if (phase == "ordinary-copy")
                await operations.Copy(items, destination, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            else if (phase == "same-pane-drag")
                await operations.MoveToFolder(items, new TransferPath("/out"u8.ToArray()))!;
            else
            {
                var clipboard = await operations.CaptureClipboardAsync(items, CancellationToken.None);
                verifying = true;
                await operations.Paste(Task.FromResult(clipboard), destination, true, false, "copy",
                    _ => ValueTask.FromResult(TransferChoice.Overwrite), entries => retained = entries)!;
            }
            if (!observed || retained is not { Length: 0 } || io.Staged.Count != 0 || io.Removed.Count != 0 || renames != 0 ||
                operations.Results.Count != 2)
                throw new InvalidOperationException($"Move continued after observing the shared parent missing during {phase}.");
        }
    }

    private static async Task CheckCutCancelledDuringCaptureAsync(bool cancelTwice)
    {
        var parent = new TransferPath("/in"u8.ToArray());
        var a = RemoteChild(parent, "a");
        var b = RemoteChild(parent, "b");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var ready = new TaskCompletionSource<byte[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        bool aRemoved = false;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            Inspect = path => aRemoved && path.SamePath(a) ? null : file,
            FingerprintOverride = (path, _, _) => path.SamePath(b) ? ready.Task : Task.FromResult<byte[]>([1]),
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        Task<ClipboardEntry[]> clipboard = operations.CaptureClipboardAsync(
            [new(a, "a", "a", file), new(b, "b", "b", file)], CancellationToken.None);
        var retained = new TaskCompletionSource<ClipboardEntry[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        Task<string> paste = operations.Paste(clipboard, new TransferPath("out"), true, false, "copy",
            _ => ValueTask.FromResult(TransferChoice.Overwrite), entries => retained.SetResult(entries))!;
        aRemoved = true;
        operations.Cancel();
        if (await paste.WaitAsync(TimeSpan.FromSeconds(2)) != "TransferCancelled" || retained.Task.IsCompleted)
            throw new InvalidOperationException("Cancelling paste waited for the independent cut capture.");
        if (cancelTwice)
        {
            Task<string> later = operations.Paste(clipboard, new TransferPath("out"), true, false, "copy",
                _ => ValueTask.FromResult(TransferChoice.Overwrite), _ => throw new InvalidOperationException("Cut was verified twice."))!;
            operations.Cancel();
            if (await later.WaitAsync(TimeSpan.FromSeconds(2)) != "TransferCancelled")
                throw new InvalidOperationException("Cancelling paste waited for pending Cut verification.");
        }
        ready.SetResult([1]);
        if (await retained.Task.WaitAsync(TimeSpan.FromSeconds(2)) is not { Length: 1 } || io.Staged.Count != 0 ||
            operations.Results is not [{ Path: "/in/b", Reason: "TransferMoveSourceRetained" }])
            throw new InvalidOperationException("Cancelled paste did not limit retention to sources verified after capture.");
    }

    private static async Task CheckDeferredCutAfterCreateAsync()
    {
        var parent = new TransferPath("/in"u8.ToArray());
        var a = RemoteChild(parent, "a");
        var b = RemoteChild(parent, "b");
        var target = new TransferPath("/out"u8.ToArray());
        var file = ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var captured = new TaskCompletionSource<ClipboardEntry[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        var retaining = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        bool missing = false;
        var moved = new HashSet<TransferPath>(TransferBatch.TransferPathComparer.Instance);
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            ChildOverride = RemoteChild,
            FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
            InspectAsync = async (path, _) =>
            {
                if (missing && path.SamePath(a)) return null;
                if (missing && path.SamePath(b))
                {
                    retaining.TrySetResult();
                    await release.Task;
                }
                return path.SamePath(a) && !moved.Contains(a) || path.SamePath(b) && !moved.Contains(b) ||
                    path.SamePath(RemoteChild(target, "a")) && moved.Contains(a) || path.SamePath(RemoteChild(target, "b")) && moved.Contains(b)
                    ? file : null;
            },
            RenameOverride = (path, _, _) => { moved.Add(path); return Task.CompletedTask; },
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        var clipboard = await operations.CaptureClipboardAsync([new(a, "a", "a", file), new(b, "b", "b", file)], CancellationToken.None);
        var retained = new TaskCompletionSource<ClipboardEntry[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var cancelled = operations.Paste(captured.Task, target, true, true, "copy", Approve, entries => retained.SetResult(entries))!;
        operations.Cancel();
        if (await cancelled.WaitAsync(TimeSpan.FromSeconds(2)) != "TransferCancelled")
            throw new InvalidOperationException("Paste did not cancel while waiting for Cut.");
        missing = true;
        captured.SetResult(clipboard);
        await retaining.Task.WaitAsync(TimeSpan.FromSeconds(2));
        await operations.Create(target, "new-folder")!;
        missing = false;
        var paste = operations.Paste(captured.Task, target, true, true, "copy", Approve, _ => { })!;
        bool waited = !paste.IsCompleted && moved.Count == 0;
        release.SetResult();
        await paste.WaitAsync(TimeSpan.FromSeconds(2));
        if (!waited || await retained.Task.WaitAsync(TimeSpan.FromSeconds(2)) is not [{ Item.Name: "b" }] ||
            moved.Contains(a) || !moved.Contains(b) || operations.Results.Any(row => row.Reason == "TransferMoveSourceRetained"))
            throw new InvalidOperationException("A later operation superseded the cancelled paste's clipboard invalidation.");
    }

    private static async Task CheckDeferredCutCapacityAsync()
    {
        var root = new TransferPath("/"u8.ToArray());
        var parent = new TransferPath("/in"u8.ToArray()) { ParentPath = root };
        var target = new TransferPath("/out"u8.ToArray()) { ParentPath = root };
        var source = RemoteChild(parent, "a");
        var missing = RemoteChild(parent, "b");
        var destination = RemoteChild(target, "a");
        var file = ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch };
        var capture = new TaskCompletionSource<ClipboardEntry[]>(TaskCreationOptions.RunContinuationsAsynchronously);
        var capacity = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        bool moved = false;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            ChildOverride = RemoteChild,
            FingerprintEvidence = (_, _) => [1],
            Inspect = path => (!moved && path.SamePath(source)) || (moved && path.SamePath(destination)) ? file : null,
            RenameOverride = (_, _, _) => { moved = true; return Task.CompletedTask; },
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        operations.Changed += update =>
        {
            if (update is FileOperationUpdate.Entry { Reason: "SftpMissing" }) capacity.TrySetResult();
        };
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        ClipboardEntry[] retained = [];
        var cancelled = operations.Paste(capture.Task, target, true, true, "copy", Approve, entries => retained = entries)!;
        var active = (TransferRun)typeof(FileOperations).GetField("activeEffects",
            System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance)!.GetValue(operations)!;
        active.Budget.ReserveHistoryIndex(32L * 1024 * 1024 - 100);
        operations.Cancel();
        if (await cancelled.WaitAsync(TimeSpan.FromSeconds(2)) != "TransferCancelled")
            throw new InvalidOperationException("Paste did not cancel while waiting for Cut.");
        capture.SetResult([
            new(new(source, "a", "a", file), new(file, [1])),
            new(new(missing, "b", "b", file), null, "SftpMissing"),
        ]);
        await capacity.Task.WaitAsync(TimeSpan.FromSeconds(2));
        if (retained is not [{ Snapshot: not null } entry] || !entry.Item.Path.SamePath(source) || moved || operations.Results is not
            [{ Path: "/in/a", Reason: "SftpCapacity" }, { Path: "/in/b", Reason: "SftpMissing" }])
            throw new InvalidOperationException("Capacity during deferred verification did not keep and report the pending Cut.");
        string outcome = await operations.Paste(Task.FromResult(retained), target, true, true, "copy", Approve, entries => retained = entries)!;
        if (outcome != "TransferFinished" || !moved || retained.Length != 0 ||
            operations.Results is not [{ Path: "/out/a", Reason: "TransferDone" }])
            throw new InvalidOperationException("A later Paste could not use the deferred Cut after a capacity failure.");
    }

    private static async Task CheckDuplicateDirectoryListingAsync()
    {
        var source = RemoteChild(new TransferPath("/in"u8.ToArray()), "tree");
        var child = RemoteChild(source, "sub");
        var directory = ControlledFiles.Directory with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var member = new TransferItem(child, "sub", "sub", directory);
        foreach (bool duplicateOnCapture in new[] { false, true })
        {
            int listings = 0, created = 0;
            var local = directory with { LocalIdentity = (1, Guid.NewGuid()) };
            var createdPaths = new HashSet<string>();
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                Inspect = path => path.Remote is not null ? directory : createdPaths.Contains(path.Local!) ? local : null,
                CreateFolder = (path, _) => { created++; createdPaths.Add(path.Local!); return Task.CompletedTask; },
                ListOverride = (path, _) => !path.SamePath(source) ? Task.FromResult(Array.Empty<TransferItem>()) :
                    Task.FromResult<TransferItem[]>(++listings == (duplicateOnCapture ? 1 : 3) ? [member, member] : [member]),
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var clipboard = await operations.CaptureClipboardAsync([new(source, "tree", "tree", directory)], CancellationToken.None);
            await operations.Paste(Task.FromResult(clipboard), new TransferPath("out"), false, false, "copy",
                _ => ValueTask.FromResult(TransferChoice.Overwrite), _ => { })!;
            if (clipboard is not [{ Snapshot.Children.Count: 1 }] || listings != 3 || created != 2 || operations.Results is not
                [{ Path: "out/tree/sub", Reason: "TransferDone" }, { Path: "out/tree", Reason: "TransferDone" }])
                throw new InvalidOperationException("A consistent duplicate directory row was not merged before capture or planning.");
        }
    }

    private static async Task CheckRecursiveDeleteMergesRowsAsync()
    {
        var parent = new TransferPath("/in"u8.ToArray());
        var tree = RemoteChild(parent, "tree");
        var child = RemoteChild(tree, "file");
        var file = ControlledFiles.File;
        var directory = ControlledFiles.Directory;
        foreach (bool conflict in new[] { false, true })
        {
            var first = new TransferItem(child, "file", "file", file);
            var second = conflict ? first with { Attributes = file with { Kind = TransferKind.Link } } : first;
            var io = new ControlledFiles
            {
                ListOverride = (_, _) => Task.FromResult<TransferItem[]>([first, second]),
            };
            io.Inspect = path => path.SamePath(tree) ? directory : io.Removed.Contains("/in/tree/file") ? null : file;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Delete(parent, [new(tree, "tree", "tree", directory)],
                _ => ValueTask.FromResult(TransferChoice.Overwrite), permanent: true)!;
            if (conflict ? io.Removed.Count != 0 || operations.Results is not [{ Path: "/in/tree/file", Reason: "SftpSourceChanged" }] :
                !io.Removed.SequenceEqual(["/in/tree/file", "/in/tree"]))
                throw new InvalidOperationException("A duplicate directory row was deleted twice or a conflicting row was not reported.");
        }
    }

    private static async Task CheckRecursiveDeleteAfterAncestorLossAsync()
    {
        var parent = new TransferPath("/in"u8.ToArray());
        var tree = RemoteChild(parent, "tree");
        var sibling = RemoteChild(parent, "sibling");
        var folder = new TransferItem(tree, "tree", "tree", ControlledFiles.Directory);
        var file = new TransferItem(sibling, "sibling", "sibling", ControlledFiles.File);
        foreach (TransferItem[] selection in new[] { new[] { folder, file }, new[] { file, folder } })
        {
            var io = new ControlledFiles
            {
                Inspect = path => path.SamePath(tree) ? folder.Attributes : file.Attributes,
                ListOverride = (_, _) => Task.FromException<TransferItem[]>(
                    SftpException.PathChangeAt(parent, PathChange.Missing, SftpFailure.Missing)),
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Delete(parent, selection, _ => ValueTask.FromResult(TransferChoice.Overwrite), permanent: true)!;
            if (io.Removed.Count != 0 || !operations.Results.Any(row => row is { Path: "/in", Reason: "SftpMissing" }) ||
                !operations.Results.Any(row => row is { Path: "sibling" or "/in/sibling", Reason: "SftpSourceChanged" }))
                throw new InvalidOperationException("A deletion plan survived the disappearance of its shared parent. " +
                    string.Join(", ", operations.Results.Select(row => $"{row.Path}={row.Reason}")));
        }
    }

    private static async Task CheckContradictoryCopyNamesAsync()
    {
        var parent = new TransferPath("/in"u8.ToArray());
        var source = RemoteChild(parent, "disputed");
        var alias = RemoteChild(parent, "DISPUTED");
        var file = new TransferItem(source, "disputed", "disputed",
            ControlledFiles.File with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) });
        var conflict = file with { Attributes = file.Attributes with { Size = 2 } };
        var other = file with { Path = alias, Name = "DISPUTED", Label = "DISPUTED" };
        var output = new TransferPath("out");
        var io = new ControlledFiles { CaseSensitivity = (_, _) => Task.FromResult(false) };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        await operations.Copy([file, conflict, other], output, Approve)!;
        if (io.Staged.Count != 0 || operations.CanRetry || !operations.Results.Any(row => row.Reason == "TransferCollision"))
            throw new InvalidOperationException("An excluded source allowed a destination alias to be written.");

        io.Inspect = path => path.SamePath(source) || path.SamePath(alias) ? file.Attributes : null;
        io.FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]);
        ClipboardEntry[] clipboard = await operations.CaptureClipboardAsync([file, conflict, other], CancellationToken.None);
        foreach (bool cut in new[] { false, true })
        {
            await operations.Paste(Task.FromResult(clipboard), output, cut, false, "copy", Approve, _ => { })!;
            if (io.Staged.Count != 0 || io.Removed.Count != 0 ||
                !operations.Results.Any(row => row is { Path: "DISPUTED", Reason: "TransferCollision" }))
                throw new InvalidOperationException("Paste ignored the reserved destination name of a failed capture.");
        }

        int renames = 0;
        io.ChildOverride = RemoteChild;
        io.RenameOverride = (_, _, _) => { renames++; return Task.CompletedTask; };
        await operations.MoveToFolder([file, other], new TransferPath("/out"u8.ToArray()))!;
        if (renames != 0 || operations.Results.Count(row => row.Reason == "TransferCollision") != 2)
            throw new InvalidOperationException("Same-pane move executed a rename before detecting destination aliases.");
    }

    private static async Task CheckRetryKeepsSizeAfterTimeConflictAsync()
    {
        var tree = RemoteChild(new TransferPath("/in"u8.ToArray()), "tree");
        var child = RemoteChild(tree, "disputed");
        var modified = DateTimeOffset.FromUnixTimeSeconds(901);
        var directory = ControlledFiles.Directory with { Modified = modified };
        var unknownSize = ControlledFiles.File with { Size = null, Modified = modified };
        foreach (int bytes in new[] { 1, 100 })
        {
            int phase = 1;
            var row = new TransferItem(child, "disputed", "disputed", unknownSize);
            var io = new ControlledFiles
            {
                StageBytes = bytes,
                EnforceStagedLength = true,
                Inspect = path => path.SamePath(tree) ? directory : path.SamePath(child) ?
                    phase == 1 ? throw new SftpException(SftpFailure.Permission) : unknownSize : null,
                ListOverride = (path, _) => Task.FromResult<TransferItem[]>(path.SamePath(tree) ? phase switch
                {
                    1 => [row with { Attributes = unknownSize with { Size = 100 } }],
                    2 => [row, row with { Attributes = unknownSize with { Modified = modified.AddSeconds(2) } }],
                    _ => [row],
                } : []),
                CreateFolder = (_, _) => phase == 1 ? Task.FromException(new SftpException(SftpFailure.Permission)) : Task.CompletedTask,
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
            await operations.Copy([new(tree, "tree", "tree", directory)], new TransferPath("out"), Approve)!;
            phase = 2;
            await operations.Retry(Approve)!;
            phase = 3;
            await operations.Retry(Approve)!;
            if (io.SizeBeforeStage.Effective != 100 || io.CommitCount != (bytes == 100 ? 1 : 0))
                throw new InvalidOperationException("A retry lost the known size after a timestamp-only listing conflict.");
        }
    }

    private static async Task CheckRetryConflictingDirectoryRowAsync()
    {
        var parent = new TransferPath("/in"u8.ToArray());
        var tree = RemoteChild(parent, "tree");
        var disputed = RemoteChild(tree, "disputed");
        var directory = ControlledFiles.Directory with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var row = new TransferItem(disputed, "disputed", "disputed", directory);
        var local = directory with { LocalIdentity = (1, Guid.NewGuid()) };
        var made = new HashSet<string>();
        bool conflict = true;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            Inspect = path => path.Remote is not null ? directory : made.Contains(path.Local!) ? local : null,
            CreateFolder = (path, _) => { made.Add(path.Local!); return Task.CompletedTask; },
            ListOverride = (path, _) => Task.FromResult<TransferItem[]>(!path.SamePath(tree) ? [] :
                conflict ? [row, row with { Attributes = directory with { Kind = TransferKind.Link } }] : [row]),
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        await operations.Copy([new(tree, "tree", "tree", directory)], new TransferPath("out"), Approve)!;
        if (!operations.CanRetry || made.Contains("out/tree/disputed"))
            throw new InvalidOperationException("A contradictory listing failed to produce a retryable child.");
        await operations.Retry(Approve)!;
        if (!operations.CanRetry || made.Contains("out/tree/disputed") ||
            operations.Results.Count(row => row is { Path: "out/tree/disputed", Reason: "SftpSourceChanged" }) != 1)
            throw new InvalidOperationException("Retry ignored the current listing conflict or duplicated its result.");
        conflict = false;
        await operations.Retry(Approve)!;
        if (!made.Contains("out/tree/disputed") || operations.CanRetry ||
            operations.Results.Any(row => row.Reason == "SftpSourceChanged"))
            throw new InvalidOperationException("Successful retry left the earlier listing failure in the results.");
    }

    private static async Task CheckCutNewDirectoryMemberAsync()
    {
        var source = RemoteChild(new TransferPath("/in"u8.ToArray()), "folder");
        var child = RemoteChild(source, "new");
        var directory = ControlledFiles.Directory with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = directory with { LocalIdentity = (1, Guid.NewGuid()) };
        bool created = false, observed = false;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            Inspect = path => path.SamePath(source) ? directory : path.Local == "out/folder" && created ? local : null,
            CreateFolder = (_, _) => { created = true; return Task.CompletedTask; },
            ListOverride = (path, _) =>
            {
                if (!created || observed || !path.SamePath(source)) return Task.FromResult(Array.Empty<TransferItem>());
                observed = true;
                return Task.FromResult<TransferItem[]>([new(child, "new", "new", ControlledFiles.File)]);
            },
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        var clipboard = await operations.CaptureClipboardAsync([new(source, "folder", "folder", directory)], CancellationToken.None);
        ClipboardEntry[]? retained = null;
        await operations.Paste(Task.FromResult(clipboard), new TransferPath("out"), true, false, "copy",
            _ => ValueTask.FromResult(TransferChoice.Overwrite), entries => retained = entries)!;
        if (!created || !observed || io.Removed.Count != 0 || retained is not { Length: 0 } || operations.Results is not
            [{ Reason: "TransferDone" }, { Path: "/in/folder", Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("Cut retained the original directory after observing a new member before removal.");
    }

    private static async Task CheckMovePublishedSizeConflictAsync()
    {
        var source = new TransferPath("source");
        var output = new TransferPath("/out"u8.ToArray());
        var target = RemoteChild(output, "file");
        var file = ControlledFiles.File with { Size = 60, Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        foreach (string phase in new[] { "initial-conflict", "listing-conflict", "initial-denied", "listing-denied", "missing-source-time" })
        {
            var local = file with { LocalIdentity = (1, Guid.NewGuid()), Modified = phase == "missing-source-time" ? null : file.Modified };
            var replaced = file with { Size = 12 };
            bool published = false;
            int listed = 0;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                StageBytes = 60,
                ChildOverride = RemoteChild,
                Inspect = path => path.SamePath(source) ? local : path.SamePath(target) ? published ? ReadPublished() : null : file,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                RenameOverride = (_, _, _) => { published = true; return Task.CompletedTask; },
                ListOverride = (_, _) =>
                {
                    listed++;
                    if (phase == "listing-denied") throw new SftpException(SftpFailure.Permission);
                    var attributes = phase is "initial-conflict" or "listing-conflict" ? replaced : file;
                    return Task.FromResult<TransferItem[]>([new(target, "file", "file", attributes)]);
                },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Move([new(source, "file", "file", local)], output, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            bool denied = phase == "initial-denied";
            string expectedFailure = phase switch
            {
                "initial-denied" or "listing-denied" => "SftpPermission",
                "missing-source-time" => "SftpSourceChanged",
                _ => "SftpDestinationChanged",
            };
            if (!published || io.Removed.Count != 0 || listed != (denied ? 0 : 1) || operations.Results is not
                [{ Path: "/out/file", Reason: "TransferDone" }, { Path: "/out/file" } failure,
                 { Path: "source", Reason: "TransferMoveSourceRetained" }] ||
                failure.Reason != expectedFailure)
                throw new InvalidOperationException($"Move did not report the {phase} at the published destination.");

            TransferAttributes ReadPublished() => phase switch
            {
                "initial-conflict" => replaced,
                "initial-denied" => throw new SftpException(SftpFailure.Permission),
                _ => file,
            };
        }
    }

    private static async Task CheckDirectMoveReplacementAsync()
    {
        var source = RemoteChild(new TransferPath("/in"u8.ToArray()), "file");
        var output = new TransferPath("out");
        var expected = ControlledFiles.File with { Size = 60, Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var replacement = expected with { Size = 120, Modified = expected.Modified!.Value.AddMinutes(1) };
        var local = expected with { LocalIdentity = (1, Guid.NewGuid()) };
        foreach (bool changedHash in new[] { false, true })
        {
            int finalSourceChecks = 0;
            var io = new ControlledFiles { SupportsHistory = true, StageBytes = 60 };
            io.FingerprintOverride = (path, _, _) => Task.FromResult<byte[]>(path.SamePath(source) && io.CommitCount != 0 && changedHash ? [2] : [1]);
            io.Inspect = path => path.SamePath(source) ? io.CommitCount == 0 ? expected : CheckPublishedSource() :
                path.Local == "out/file" && io.CommitCount != 0 || path.Local?.EndsWith(".part", StringComparison.Ordinal) == true ? local : null;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Move([new(source, "file", "file", expected)], output, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
            if (io.CommitCount != 1 || finalSourceChecks != 1 || io.Removed.Count != 0 || operations.Results is not
                [{ Path: "out/file", Reason: "TransferDone" }, { Path: "/in/file", Reason: "SftpSourceChanged" }])
                throw new InvalidOperationException("Move reported a different file at the original path as retained.");

            TransferAttributes? CheckPublishedSource() => ++finalSourceChecks == 1 ? changedHash ? expected : null : replacement;
        }
    }

    private static async Task CheckMissingDirectoryMoveSourceAsync()
    {
        var source = RemoteChild(new TransferPath("/in"u8.ToArray()), "folder");
        var output = new TransferPath("out");
        var folder = ControlledFiles.Directory with { Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        var local = folder with { LocalIdentity = (1, Guid.NewGuid()) };
        bool created = false, missing = false;
        int replacementReads = 0;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            Inspect = path => path.SamePath(source) ? ReadSource() : path.Local == "out/folder" && created ? local : null,
            CreateFolder = (_, _) => { created = true; return Task.CompletedTask; },
            ListOverride = (path, _) =>
            {
                if (!path.SamePath(source) || !created || missing) return Task.FromResult(Array.Empty<TransferItem>());
                missing = true;
                return Task.FromException<TransferItem[]>(new SftpException(SftpFailure.Missing));
            },
        };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        await operations.Move([new(source, "folder", "folder", folder)], output, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
        if (!created || !missing || replacementReads != 0 || io.Removed.Count != 0 || operations.Results is not
            [{ Path: "out/folder", Reason: "TransferDone" }, { Path: "/in/folder", Reason: "SftpMissing" }])
            throw new InvalidOperationException("A recreated directory cleared an observed absence during source removal.");

        created = missing = false;
        io.ListOverride = (_, _) => Task.FromResult(Array.Empty<TransferItem>());
        io.BeforeSourceRemoval = _ =>
        {
            missing = true;
            TransferSnapshot.MergeFinalRemovalAttributes(ControlledFiles.File, folder, TransferKind.Directory, TransferKind.Directory);
        };
        await operations.Move([new(source, "folder", "folder", folder)], output, _ => ValueTask.FromResult(TransferChoice.Overwrite))!;
        if (!created || !missing || replacementReads != 0 || io.Removed.Count != 0 || operations.Results is not
            [{ Path: "out/folder", Reason: "TransferDone" }, { Path: "/in/folder", Reason: "SftpSourceChanged" }])
            throw new InvalidOperationException("A recreated directory cleared an observed kind change during source removal.");

        TransferAttributes ReadSource()
        {
            if (missing) replacementReads++;
            return folder;
        }
    }

    private static async Task CheckInterruptedFolderExecutionAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var input = new TransferPath("/input"u8.ToArray());
        var output = new TransferPath("out");
        var root = RemoteChild(input, "folder");
        var nested = RemoteChild(root, "nested");
        var a = RemoteChild(nested, "a");
        var b = RemoteChild(nested, "b");
        var folder = ControlledFiles.Directory;
        var file = ControlledFiles.File;
        foreach (bool unknown in new[] { false, true })
        {
            bool retrying = false;
            var created = new HashSet<string>(StringComparer.Ordinal);
            var files = new ControlledFiles
            {
                Inspect = path => path.SamePath(root) || path.SamePath(nested) || path.Local is { } local && created.Contains(local)
                    ? folder : path.SamePath(a) || path.SamePath(b) ? file : null,
                ListOverride = (path, _) => Task.FromResult<TransferItem[]>(path.SamePath(root) ? [new(nested, "nested", "nested", folder)] :
                    path.SamePath(nested) ? [new(a, "a", "a", file), new(b, "b", "b", file)] : []),
                CreateFolder = (path, _) => { created.Add(path.Local!); return Task.CompletedTask; },
            };
            files.BeforeStartingStage = () =>
            {
                if (retrying || files.Staged[^1] != "/input/folder/nested/b") return;
                if (unknown) files.LoseCommit = true;
                else throw new SftpException(SftpFailure.Timeout);
            };
            var operations = new FileOperations(files, new(), CancellationToken.None);
            string end = await operations.Copy([new(root, "folder", "folder", folder)], output, Approve)!;
            if (created.Count != 2 || operations.Results.Count(entry => entry.Reason == "TransferDone") != 3)
                throw new InvalidOperationException("The child failure was reported against a successfully created directory.");
            if (unknown)
            {
                var unresolved = operations.UnresolvedForClose();
                if (end != "SftpUnknownOutcome" || unresolved.Length != 2 ||
                    unresolved.Count(entry => entry is { Path: "out/folder/nested/b", Reason: "SftpUnknownOutcome" }) != 1 || operations.CanRetry)
                    throw new InvalidOperationException("The child commit's unknown outcome was attributed to another path.");
                continue;
            }
            if (end != "SftpTimeout" || !operations.CanRetry) throw new InvalidOperationException("The failed child was not retryable.");
            retrying = true;
            files.Staged.Clear();
            if (await operations.Retry(Approve)! != "TransferFinished" ||
                !files.Staged.SequenceEqual(["/input/folder/nested/b"]) || files.CommitCount != 2 ||
                operations.Results.Count(entry => entry.Path == "out/folder/nested/a") != 1)
                throw new InvalidOperationException("Retry repeated a successful child after a sibling timed out.");
        }
    }

    private static async Task CheckFolderVerificationAndCutAsync()
    {
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var output = new TransferPath("/out"u8.ToArray());
        var source = new TransferPath("local/tree");
        var child = new TransferPath("local/tree/a") { ParentPath = source };
        var target = RemoteChild(output, "tree");
        var targetChild = RemoteChild(target, "a");
        var time = DateTimeOffset.FromUnixTimeSeconds(901);
        var folder = ControlledFiles.Directory with { Modified = time, LocalIdentity = (1, Guid.NewGuid()) };
        var localFile = ControlledFiles.File with { Modified = time, LocalIdentity = (1, Guid.NewGuid()) };
        var selected = new TransferItem(source, "tree", "tree", folder);
        var member = new TransferItem(child, "a", "a", localFile);
        foreach (string scenario in new[] { "parent-retry", "missing-source", "changed-source", "unchanged-folder", "changed-folder",
            "move-readback-refused", "child-timeout", "unknown-cut" })
        {
            bool empty = scenario is "unchanged-folder" or "changed-folder" or "move-readback-refused";
            bool retryFolder = scenario is "parent-retry" or "missing-source" or "changed-source";
            int directoryReads = 0, creates = 0, renames = 0, sourceChecksOnRetry = 0;
            bool retrying = false;
            var files = new ControlledFiles
            {
                SupportsHistory = true,
                ChildOverride = RemoteChild,
                Inspect = path => path.SamePath(source) ? ReadSource() : path.SamePath(child) ? localFile :
                    path.SamePath(target) && creates != 0 ? ReadDirectory() :
                    path.SamePath(targetChild) && renames != 0 || path.Remote is not null &&
                        System.Text.Encoding.UTF8.GetString(path.Remote).EndsWith(".part", StringComparison.Ordinal)
                        ? localFile with { LocalIdentity = null } : null,
                ListOverride = (path, _) => Task.FromResult<TransferItem[]>(path.SamePath(source) && !empty ? [member] : []),
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                CreateFolder = (_, _) => { creates++; return Task.CompletedTask; },
                BeforeStartingStage = () => { if (scenario == "child-timeout") throw new SftpException(SftpFailure.Timeout); },
                RenameOverride = (_, _, _) =>
                {
                    renames++;
                    if (scenario == "unknown-cut") throw new SftpException(SftpFailure.UnknownOutcome);
                    return Task.CompletedTask;
                },
            };
            var operations = new FileOperations(files, new(), CancellationToken.None);
            if (retryFolder)
            {
                await operations.Copy([selected], output, Approve)!;
                if (renames != 1 || !operations.CanRetry || operations.Results is not
                    [{ Path: "/out/tree/a", Reason: "TransferDone" }, { Path: "/out/tree", Reason: "SftpPermission" }])
                    throw new InvalidOperationException("Expected one published child followed by a failed directory readback.");
                retrying = true;
                files.Staged.Clear();
                int prompts = 0;
                string status = await operations.Retry(question =>
                {
                    prompts++;
                    return ValueTask.FromResult(TransferChoice.Skip);
                })!;
                string folderResult = scenario switch
                {
                    "missing-source" => "SftpMissing",
                    "changed-source" => "SftpSourceChanged",
                    _ => "TransferDone",
                };
                if (status != "TransferFinished" || renames != 1 || files.Staged.Count != 0 || prompts != 0 || creates != 1 ||
                    sourceChecksOnRetry != 1 || operations.Results is not
                        [{ Path: "/out/tree/a", Reason: "TransferDone" }, { Path: "/out/tree" } row] || row.Reason != folderResult)
                    throw new InvalidOperationException("Directory readback retry replayed a child or lost the source directory check.");
            }
            else if (scenario == "unknown-cut")
            {
                ClipboardEntry[]? retained = null;
                var capture = operations.CaptureClipboardAsync([selected], CancellationToken.None);
                if (await operations.Paste(capture, output, true, false, "copy", Approve, entries => retained = entries)! != "SftpUnknownOutcome" ||
                    renames != 1 || retained is not { Length: 0 } || files.Removed.Count != 0 ||
                    operations.Results.Count(entry => entry.Reason == "SftpUnknownOutcome") != 1)
                    throw new InvalidOperationException("Cut retained a folder whose child commit had an unknown outcome.");
            }
            else
            {
                string status = await operations.Move([selected], output, Approve)!;
                bool removed = scenario == "unchanged-folder";
                if (files.Removed.Contains("local/tree") != removed ||
                    operations.Results.Any(entry => entry is { Path: "local/tree", Reason: "TransferMoveSourceRetained" }) == removed ||
                    (scenario == "child-timeout" && status != "SftpTimeout") ||
                    (scenario == "changed-folder" &&
                        !operations.Results.Any(entry => entry is { Path: "/out/tree", Reason: "SftpDestinationChanged" })) ||
                    (scenario == "move-readback-refused" && !operations.Results.Any(entry => entry is { Path: "/out/tree", Reason: "SftpPermission" })))
                    throw new InvalidOperationException($"Incorrect source removal or result for folder move {scenario}.");
            }

            TransferAttributes ReadDirectory()
            {
                directoryReads++;
                if ((retryFolder || scenario == "move-readback-refused") && !retrying && directoryReads == 2)
                    throw new SftpException(SftpFailure.Permission);
                return folder with { LocalIdentity = null, Modified = scenario == "changed-folder" && directoryReads >= 3
                    ? time.AddMinutes(1) : time };
            }

            TransferAttributes? ReadSource()
            {
                if (!retrying) return folder;
                sourceChecksOnRetry++;
                return scenario switch
                {
                    "missing-source" => null,
                    "changed-source" => folder with { Modified = time.AddMinutes(1) },
                    _ => folder,
                };
            }
        }
    }

    private static async Task CheckSharedOverwritePreflightAsync()
    {
        var parent = new TransferPath("/out"u8.ToArray());
        var stamp = ControlledFiles.File with { Size = 60, Modified = DateTimeOffset.FromUnixTimeSeconds(901) };
        foreach (bool conflicting in new[] { false, true })
        {
            int listed = 0, writes = 0, warnings = 0;
            TransferItem[] existing = Enumerable.Range(0, conflicting ? 1 : 8).Select(index =>
                new TransferItem(new TransferPath($"local/file-{index}"), $"file-{index}", $"file-{index}", stamp)).ToArray();
            var newFile = new TransferItem(new TransferPath("local/new"), "new", "new", stamp);
            var files = new ControlledFiles
            {
                SupportsHistory = true,
                ChildOverride = RemoteChild,
                Inspect = path => path.Local is not null ? stamp : existing.Any(item => path.SamePath(RemoteChild(parent, item.Name!)))
                    ? stamp with { Modified = null, Size = conflicting ? 120 : 60 } : null,
                ListOverride = (_, _) =>
                {
                    listed++;
                    return Task.FromResult(existing.Select(item => item with { Path = RemoteChild(parent, item.Name!) }).ToArray());
                },
                BeforeStartingStage = () => writes++,
            };
            var operations = new FileOperations(files, new(), CancellationToken.None);
            if (await operations.Copy([newFile, .. existing], parent, question =>
                {
                    if (question.Kind != TransferQuestionKind.Irreversible) return ValueTask.FromResult(TransferChoice.Overwrite);
                    warnings++;
                    return ValueTask.FromResult(TransferChoice.Cancel);
                })! != "TransferCancelled" || warnings != 1 || listed != 1 || writes != 0)
                throw new InvalidOperationException("Preflight repeated a parent listing or allowed a write before its collision warning.");
        }

        var a = new TransferItem(new TransferPath("local/a"), "a", "a", stamp);
        var b = new TransferItem(new TransferPath("local/b"), "b", "b", stamp);
        var c = new TransferItem(new TransferPath("local/c"), "c", "c", stamp);
        var targetB = RemoteChild(parent, "b");
        var targetC = RemoteChild(parent, "c");
        foreach (string firstObservation in new[] { "missing", "denied", "directory" })
        foreach (bool listFirst in new[] { false, true })
        {
            int checksB = 0, listings = 0, publications = 0;
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                ChildOverride = RemoteChild,
                Inspect = path => path.Local is not null ? stamp : path.SamePath(targetB) ? ReadTarget() :
                    path.SamePath(targetC) ? stamp with { Kind = TransferKind.Unknown } :
                    System.Text.Encoding.UTF8.GetString(path.Remote!).EndsWith(".part", StringComparison.Ordinal) ? stamp : null,
                ListOverride = (_, _) =>
                {
                    listings++;
                    return Task.FromResult<TransferItem[]>([b with { Path = targetB }, c with { Path = targetC, Attributes = ControlledFiles.Directory }]);
                },
                RenameOverride = (_, _, _) => { publications++; return Task.CompletedTask; },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            TransferPath? warned = null;
            string status = await operations.Copy(listFirst ? [a, c, b] : [a, b, c], parent, question =>
            {
                if (question.Kind != TransferQuestionKind.Irreversible) return ValueTask.FromResult(TransferChoice.Overwrite);
                warned = question.Path;
                return ValueTask.FromResult(TransferChoice.Cancel);
            })!;
            if (status != "TransferCancelled" || warned?.SamePath(targetB) != true || publications != 0 || listings != 1 || checksB != 1)
                throw new InvalidOperationException("The sibling listing's collision was left out of the preflight warning.");

            TransferAttributes? ReadTarget()
            {
                if (++checksB != 1) return stamp;
                return firstObservation switch
                {
                    "denied" => throw new SftpException(SftpFailure.Permission),
                    "directory" => ControlledFiles.Directory,
                    _ => null,
                };
            }
        }
    }

    private static async Task CheckConflictingOverwritePreflightAsync()
    {
        var output = new TransferPath("/out"u8.ToArray());
        var a = RemoteChild(output, "a");
        var b = RemoteChild(output, "b");
        var c = RemoteChild(output, "c");
        var time = DateTimeOffset.FromUnixTimeSeconds(901);
        var file = ControlledFiles.File with { Modified = time };
        var local = file with { LocalIdentity = (1, Guid.NewGuid()) };
        var directory = ControlledFiles.Directory with { Modified = time };
        var source = new[] { "a", "b", "c" }.Select(name => new TransferItem(new TransferPath("local/" + name), name, name, local)).ToArray();
        foreach (bool listedAsFile in new[] { false, true })
        {
            int checks = 0, published = 0, overwritePrompts = 0;
            var writesAtWarning = new List<int>();
            TransferAttributes listed = listedAsFile ? file : directory with { Modified = time.AddMinutes(1) };
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                ChildOverride = RemoteChild,
                Inspect = path => path.Local is not null ? local : path.SamePath(b) ? ++checks == 1 ? directory : listed :
                    path.SamePath(c) ? directory with { Kind = TransferKind.Unknown } : path.SamePath(a) ? null : file,
                ListOverride = (_, _) => Task.FromResult<TransferItem[]>([new(b, "b", "b", listed), new(c, "c", "c", directory)]),
                RenameOverride = (_, _, _) => { published++; return Task.CompletedTask; },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            await operations.Copy(source, output, question =>
            {
                if (question.Kind == TransferQuestionKind.Irreversible) writesAtWarning.Add(published);
                if (question.Kind != TransferQuestionKind.Overwrite) return ValueTask.FromResult(TransferChoice.Overwrite);
                overwritePrompts++;
                return ValueTask.FromResult(TransferChoice.Skip);
            })!;
            if (published != 1 || overwritePrompts != (listedAsFile ? 1 : 0) ||
                !writesAtWarning.SequenceEqual(listedAsFile ? [0] : []))
                throw new InvalidOperationException("The conflicting preflight evidence caused a false or repeated overwrite warning.");
        }
    }

    private static async Task CheckPreflightKindEvidenceAsync()
    {
        var output = new TransferPath("/out"u8.ToArray());
        var a = RemoteChild(output, "a");
        var b = RemoteChild(output, "b");
        var c = RemoteChild(output, "c");
        var time = DateTimeOffset.FromUnixTimeSeconds(901);
        var file = ControlledFiles.File with { Modified = time };
        var local = file with { LocalIdentity = (1, Guid.NewGuid()) };
        var directory = ControlledFiles.Directory with { Modified = time.AddMinutes(1) };
        var source = new[] { "a", "b", "c" }.Select(name => new TransferItem(new TransferPath("local/" + name), name, name, local)).ToArray();
        foreach (string listing in new[] { "directory-first", "file-first", "directories-only", "omitted-first", "omitted-last", "individual-directory" })
        {
            bool duplicate = listing != "directories-only";
            bool listedFile = listing is "directory-first" or "file-first";
            bool mixedOmitted = listing is "omitted-first" or "omitted-last";
            bool individualDirectory = listing == "individual-directory";
            int checkedB = 0, published = 0, warnings = 0;
            TransferItem directoryB = new(b, "b", "b", directory);
            TransferItem fileB = new(b, "b", "b", file);
            TransferItem omittedB = new(b, "b", "b", new(TransferKind.Unknown, null, null));
            TransferItem directoryC = new(c, "c", "c", directory);
            var io = new ControlledFiles
            {
                SupportsHistory = true,
                ChildOverride = RemoteChild,
                Inspect = path => path.Local is not null ? local : path.SamePath(b) ? CheckB() :
                    path.SamePath(c) ? directory with { Kind = TransferKind.Unknown } : path.SamePath(a) ? null : file,
                ListOverride = (_, _) => Task.FromResult<TransferItem[]>(listing switch
                {
                    "directory-first" => [directoryB, fileB, directoryC],
                    "file-first" => [fileB, directoryB, directoryC],
                    "omitted-first" => [omittedB, directoryB, directoryC],
                    "omitted-last" => [directoryB, omittedB, directoryC],
                    "individual-directory" => [omittedB, directoryC],
                    _ => [directoryB],
                }),
                RenameOverride = (_, _, _) => { published++; return Task.CompletedTask; },
            };
            var operations = new FileOperations(io, new(), CancellationToken.None);
            string status = await operations.Copy(duplicate ? source : [source[1]], output, question =>
            {
                if (question.Kind != TransferQuestionKind.Irreversible) return ValueTask.FromResult(TransferChoice.Overwrite);
                warnings++;
                return ValueTask.FromResult(TransferChoice.Cancel);
            })!;
            if (published != (mixedOmitted || individualDirectory ? 1 : 0) || warnings != (listedFile ? 1 : 0) ||
                status != (listedFile ? "TransferCancelled" : "TransferFinished"))
                throw new InvalidOperationException("Preflight did not use every listed kind or warned for an incompatible target.");

            TransferAttributes CheckB() => !duplicate ? new(TransferKind.Unknown, null, time) : mixedOmitted ? omittedB.Attributes :
                individualDirectory || ++checkedB == 1 ? directory : file;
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

    private static async Task CheckUnfinishedDuplicateAfterParentLossAsync(bool afterFirstName = false)
    {
        var parent = new TransferPath("/in"u8.ToArray());
        var file = ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch };
        TransferItem[] selection = new[] { "a", "b" }
            .Select(name => new TransferItem(RemoteChild(parent, name), name, name, file)).ToArray();
        TransferPath firstCopy = RemoteChild(parent, "a Copy");
        var published = new List<TransferPath>();
        bool inject = true;
        bool missing = false;
        bool firstNameChecked = false;
        var io = new ControlledFiles
        {
            SupportsHistory = true,
            ChildOverride = RemoteChild,
            FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
        };
        io.Inspect = path =>
        {
            if (path.SamePath(firstCopy)) firstNameChecked = true;
            if (inject && (afterFirstName ? firstNameChecked && path.SamePath(selection[1].Path) : path.SamePath(firstCopy)))
            {
                inject = false;
                missing = true;
                throw SftpException.PathChangeAt(parent, PathChange.Missing);
            }
            if (missing) return null;
            if (path.SamePath(parent)) return ControlledFiles.Directory;
            return selection.Any(item => path.SamePath(item.Path)) || published.Any(path.SamePath) ||
                io.StagedPath?.SamePath(path) == true ? file : null;
        };
        io.ListOverride = (_, _) => Task.FromResult(missing ? [] : selection);
        io.RenameOverride = (_, target, _) => { published.Add(target); return Task.CompletedTask; };
        var operations = new FileOperations(io, new(), CancellationToken.None);
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);
        var capture = operations.CaptureClipboardAsync(selection, CancellationToken.None);
        await operations.Paste(capture, parent, cut: false, sameSide: true, " Copy", Approve, _ => { })!;
        if (published.Count != 0 || !operations.CanRetry ||
            operations.Results.Count(row => row is { Path: "b", Reason: "TransferUnfinished", RetryId: not null }) != 1 ||
            operations.Results.Count(row => row is { Path: "a", Reason: "TransferUnfinished", RetryId: not null }) !=
                (afterFirstName ? 1 : 0))
            throw new InvalidOperationException("A missing duplicate parent lost an unfinished peer from the retry.");
        missing = false;
        await operations.Retry(Approve)!;
        if (!published.Select(io.Display).SequenceEqual(["/in/a Copy", "/in/b Copy"]) ||
            operations.CanRetry || operations.Results.Any(row => row.Reason == "TransferUnfinished"))
            throw new InvalidOperationException("Retry did not finish both duplicates after the parent returned.");
    }

    private static async Task CheckDuplicateRetryReportsChangedSourceDirectoryAsync(TransferKind kind, bool atStage = false)
    {
        var source = new TransferPath("/selected"u8.ToArray());
        var target = new TransferPath("/a"u8.ToArray());
        var attributes = (kind == TransferKind.Directory ? ControlledFiles.Directory : ControlledFiles.File) with
            { Modified = DateTimeOffset.UnixEpoch };
        TransferItem[] selection = [new(RemoteChild(source, "one"), "one", "one", attributes),
            new(RemoteChild(source, "two"), "two", "two", attributes)];
        TransferItem[] canonicalSelection = selection.Select(item => item with { Path = RemoteChild(target, item.Name!) }).ToArray();
        bool folders = kind == TransferKind.Directory;
        TransferPath changedDirectory = folders ? selection[0].Path : source;
        string[] expected = ["/a/one Copy", "/a/two Copy"];
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);

        foreach (PathChange change in new[] { PathChange.Missing, PathChange.Replaced })
        {
            var published = new List<TransferPath>();
            bool sourceChanged = false;
            bool initial = true;
            var io = new ControlledFiles
            {
                ChildOverride = RemoteChild,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                DirectoryResolution = path =>
                {
                    if (!atStage && sourceChanged && path.SamePath(changedDirectory)) throw SourceFailure();
                    if (folders && path.ParentPath?.SamePath(source) == true)
                        return RemoteChild(target, TransferSnapshot.NameOf(path));
                    return path.SamePath(source) ? target : path;
                },
                ListOverride = (path, _) => Task.FromResult(path.SamePath(source) ? selection :
                    path.SamePath(target) ? canonicalSelection : []),
                RenameOverride = (_, path, _) => { published.Add(path); return Task.CompletedTask; },
                CreateFolder = (path, _) =>
                {
                    if (initial) throw new SftpException(SftpFailure.Permission);
                    published.Add(path);
                    return Task.CompletedTask;
                },
                BeforeStartingStage = () =>
                {
                    if (initial) throw new SftpException(SftpFailure.Permission);
                    if (!atStage || !sourceChanged) return;
                    sourceChanged = false;
                    throw SourceFailure();
                },
            };
            io.Inspect = path => path.SamePath(source) || path.SamePath(target) ? ControlledFiles.Directory :
                selection.Any(item => path.SamePath(item.Path)) || canonicalSelection.Any(item => path.SamePath(item.Path)) ||
                published.Any(path.SamePath) ||
                io.StagedPath?.SamePath(path) == true ? attributes : null;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var capture = operations.CaptureClipboardAsync(selection, CancellationToken.None);
            await operations.Paste(capture, target, cut: false, sameSide: true, " Copy", Approve, _ => { })!;
            if (!operations.CanRetry || operations.Results.Count(row => row.Reason == "SftpPermission") != selection.Length)
                throw new InvalidOperationException("The initial duplicate did not retain both failed copies for retry. " +
                    string.Join(", ", operations.Results.Select(row => $"{row.DisplayPath}={row.Reason}")));
            initial = false;
            sourceChanged = true;
            await operations.Retry(Approve)!;
            if (!published.Select(io.Display).SequenceEqual(folders ? expected[1..] : []) ||
                !operations.CanRetry || operations.Results.Count != 2 ||
                expected.Take(folders ? 1 : 2).Any(name => operations.Results.Count(row => row.Path == io.Display(changedDirectory) &&
                    row.Reason == "SftpSourceChanged" && row.Destination == name) != 1))
                throw new InvalidOperationException("The duplicate retry failed to identify the changed source directory for each affected copy.");

            sourceChanged = false;
            await operations.Retry(Approve)!;
            if (!published.Select(io.Display).Order().SequenceEqual(expected) || operations.CanRetry)
                throw new InvalidOperationException("The restored source did not allow both duplicates to be retried.");

            SftpException SourceFailure() => SftpException.PathChangeAt(changedDirectory, change, SftpFailure.InvalidName);
        }
    }

    private enum CopyDirectoryChange { Source, Destination, SharedFromSource, SharedFromDestination }
    private enum CopyRetryFailurePoint { OverwriteCheck, OverwriteUnknownKind, StageCreation, StageListing, StagedRead, Publication, PublicationListing }

    private static async Task CheckChildRetryReportsChangedDirectoryAsync(CopyDirectoryChange directoryChange, bool duplicate = true,
        CopyRetryFailurePoint failurePoint = CopyRetryFailurePoint.StageCreation, bool supportsHistory = false)
    {
        var root = new TransferPath("/"u8.ToArray());
        var parent = new TransferPath("/in"u8.ToArray()) { ParentPath = root };
        TransferPath source = RemoteChild(parent, "one");
        TransferPath destination = duplicate ? parent : RemoteChild(parent, "out");
        string targetName = duplicate ? "one Copy" : "one";
        TransferPath target = RemoteChild(destination, targetName);
        TransferPath changed = directoryChange switch
        {
            CopyDirectoryChange.Source => source,
            CopyDirectoryChange.Destination => target,
            _ => parent,
        };
        bool detectedAtDestination = directoryChange is CopyDirectoryChange.Destination or CopyDirectoryChange.SharedFromDestination;
        string firstReason = detectedAtDestination ? "SftpDestinationChanged" : "SftpSourceChanged";
        string secondReason = directoryChange == CopyDirectoryChange.SharedFromSource ? "SftpDestinationChanged" : firstReason;
        TransferAttributes file = ControlledFiles.File with { Modified = DateTimeOffset.UnixEpoch };
        TransferItem folder = new(source, "one", "one", ControlledFiles.Directory);
        TransferItem outputFolder = new(destination, "out", "out", ControlledFiles.Directory);
        TransferItem targetFolder = new(target, targetName, targetName, ControlledFiles.Directory);
        TransferItem[] children = [new(RemoteChild(source, "a.bin"), "a.bin", "a.bin", file),
            new(RemoteChild(source, "b.bin"), "b.bin", "b.bin", file)];
        TransferPath existingPath = RemoteChild(target, "a.bin");
        string[] expected = duplicate ? ["/in/one Copy/a.bin", "/in/one Copy/b.bin"] : ["/in/out/one/a.bin", "/in/out/one/b.bin"];
        static ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);

        foreach (PathChange change in new[] { PathChange.Missing, PathChange.Replaced })
        {
            int created = 0;
            bool existingTarget = false;
            bool faultPending = false;
            var published = new List<TransferPath>();
            var io = new ControlledFiles
            {
                ChildOverride = RemoteChild,
                SupportsHistory = supportsHistory,
                FingerprintOverride = (_, _, _) => Task.FromResult<byte[]>([1]),
                ListOverride = (path, _) =>
                {
                    if (path.SamePath(source)) return Task.FromResult(children);
                    if (existingTarget && path.SamePath(target)) FailOnce();
                    if (!duplicate && path.SamePath(destination))
                        return Task.FromResult<TransferItem[]>(created == 0 ? [] : [targetFolder]);
                    if (!path.SamePath(parent)) return Task.FromResult<TransferItem[]>([]);
                    if (!duplicate) return Task.FromResult<TransferItem[]>([folder, outputFolder]);
                    return Task.FromResult<TransferItem[]>(created == 0 ? [folder] : [folder, targetFolder]);
                },
                CreateFolder = (_, _) => { created++; return Task.CompletedTask; },
                RenameOverride = (_, path, _) => { published.Add(path); return Task.CompletedTask; },
                BeforeStartingStage = () => throw new SftpException(SftpFailure.Permission),
            };
            io.Inspect = path => existingTarget && path.SamePath(existingPath)
                ? failurePoint == CopyRetryFailurePoint.OverwriteUnknownKind ? file with { Kind = TransferKind.Unknown } : file with { Size = null }
                : path.SamePath(root) || path.SamePath(parent) || path.SamePath(source) || path.SamePath(destination) ||
                created != 0 && path.SamePath(target)
                ? ControlledFiles.Directory : children.Any(item => path.SamePath(item.Path)) || published.Any(path.SamePath) ||
                    io.StagedPath?.SamePath(path) == true ? file : null;
            var operations = new FileOperations(io, new(), CancellationToken.None);
            var capture = operations.CaptureClipboardAsync([folder], CancellationToken.None);
            await operations.Paste(capture, destination, cut: false, sameSide: true, " Copy", Approve, _ => { })!;
            if (created != 1 || !operations.CanRetry || operations.Results.Count(row => row.Reason == "SftpPermission") != 2)
                throw new InvalidOperationException("The folder copy did not retain both failed children for retry. " +
                    string.Join(", ", operations.Results.Select(row => $"{row.DisplayPath}={row.Reason}")));

            faultPending = true;
            existingTarget = failurePoint is CopyRetryFailurePoint.OverwriteCheck or CopyRetryFailurePoint.OverwriteUnknownKind;
            io.BeforeStartingStage = failurePoint == CopyRetryFailurePoint.StageCreation ? FailOnce : null;
            if (failurePoint == CopyRetryFailurePoint.StageListing)
            {
                io.ObserveStageListings = (observeSource, observeDestination) =>
                {
                    if (!faultPending) return;
                    if (!detectedAtDestination)
                    {
                        NotifyChangedDirectory(observeSource);
                        return;
                    }
                    observeSource(root, [new(parent, "in", "in", ControlledFiles.Directory)]);
                    NotifyChangedDirectory(observeDestination ?? throw new InvalidOperationException("The destination listing observer is missing."));
                };
            }
            if (failurePoint == CopyRetryFailurePoint.StagedRead)
            {
                io.FingerprintOverride = (path, _, _) =>
                {
                    if (io.StagedPath?.SamePath(path) == true) FailOnce();
                    return Task.FromResult<byte[]>([1]);
                };
            }
            if (failurePoint == CopyRetryFailurePoint.Publication)
            {
                io.RenameOverride = (_, path, _) =>
                {
                    FailOnce();
                    published.Add(path);
                    return Task.CompletedTask;
                };
            }
            if (failurePoint == CopyRetryFailurePoint.PublicationListing)
                io.ObservePublicationListings = (_, _, observe) => NotifyChangedDirectory(observe);
            int approvals = 0;
            await operations.Retry(question => { approvals++; return Approve(question); })!;
            int expectedStages = existingTarget || failurePoint == CopyRetryFailurePoint.StageListing ? 2 : 3;
            if (faultPending || published.Count != 0 || approvals != 0 || !operations.CanRetry || io.Staged.Count != expectedStages ||
                operations.Results.Count(row => row.Path == io.Display(changed) && row.Reason == firstReason && row.Destination == expected[0]) != 1 ||
                operations.Results.Count(row => row.Path == io.Display(changed) && row.Reason == secondReason && row.Destination == expected[1]) != 1)
                throw new InvalidOperationException($"The child retries did not report the changed folder for {directoryChange}/{failurePoint}/{change}. " +
                    string.Join(", ", operations.Results.Select(row => $"{row.DisplayPath}={row.Reason}")));
            bool stageRetained = detectedAtDestination && failurePoint is
                (CopyRetryFailurePoint.StagedRead or CopyRetryFailurePoint.Publication or CopyRetryFailurePoint.PublicationListing);
            FileOperationUpdate.Entry[] remaining = operations.UnresolvedForClose();
            if (remaining.Length != (stageRetained ? 1 : 0) || stageRetained &&
                !remaining.Any(stage => stage.Reason == "TransferTemporaryRemains" &&
                    stage.Destination == expected[0] && stage.Path == io.Display(io.StagedPath!)))
                throw new InvalidOperationException("The retry did not report the retained stage separately from the changed folder.");

            existingTarget = false;
            await operations.Retry(Approve)!;
            if (created != 1 || !published.Select(io.Display).Order().SequenceEqual(expected) || operations.CanRetry)
                throw new InvalidOperationException("The restored folder did not allow both children to be retried.");

            void FailOnce()
            {
                if (!faultPending) return;
                faultPending = false;
                // A kind mismatch found through a listing can reach the batch as SourceChanged.
                SftpFailure failure = detectedAtDestination && change == PathChange.Replaced
                    ? SftpFailure.SourceChanged : SftpFailure.InvalidName;
                throw SftpException.PathChangeAt(changed, change, failure);
            }

            void NotifyChangedDirectory(Action<TransferPath, TransferItem[]> observe)
            {
                if (!faultPending) return;
                faultPending = false;
                TransferItem[] rows = directoryChange == CopyDirectoryChange.Source ? [outputFolder] : [];
                if (change == PathChange.Replaced)
                {
                    string name = TransferSnapshot.NameOf(changed);
                    rows = [.. rows, new(changed, name, name, file)];
                }
                observe(changed.ParentPath!, rows);
            }
        }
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

        string directory = Directory.CreateDirectory(Path.Combine(root, "move-empty-source")).FullName;
        var savedDirectory = TransferWindowsPath.Stat(directory)!;
        Directory.SetLastWriteTimeUtc(directory, savedDirectory.Modified!.Value.UtcDateTime.AddMinutes(1));
        try
        {
            TransferWindowsPath.DeleteMovedSource(directory, savedDirectory);
            throw new InvalidOperationException("Move removed an empty directory with a changed timestamp.");
        }
        catch (SftpException error) when (error.Failure == SftpFailure.SourceChanged) { }
        if (!Directory.Exists(directory)) throw new InvalidOperationException("The changed empty directory was not retained.");
        TransferWindowsPath.DeleteMovedSource(directory, TransferWindowsPath.Stat(directory)!);
        if (Directory.Exists(directory)) throw new InvalidOperationException("The verified empty directory could not be removed.");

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
        public TransferPath? StagedPath { get; private set; }
        public TransferAttributes? LastStagedAttributes;
        public long? StageReportedSize;
        public TransferAttributes? StagedHandleAttributes;
        public TransferAttributes? ExpectedMoveSource;
        public DateTimeOffset? StageReportedModified;
        public DateTimeOffset? RecheckReportedModified;
        public long? StageBytes;
        public long? RecheckReportedSize;
        public (long? Observed, long? Effective) SizeBeforeStage;
        public Queue<TransferAttributes> CopyTargetVersions = new();
        public Func<TransferPath, TransferAttributes?>? Inspect;
        public Func<TransferPath, CancellationToken, Task<TransferAttributes?>>? InspectAsync;
        public Func<TransferPath, CancellationToken, Task<TransferItem[]>>? ListOverride;
        public Func<TransferPath, string, TransferPath>? ChildOverride;
        public Func<TransferPath, TransferPath>? ParentOverride;
        public Func<TransferPath, TransferPath>? DirectoryResolution;
        public Func<TransferPath, CancellationToken, Task<bool>>? CaseSensitivity;
        public Func<TransferPath, TransferAttributes, CancellationToken, Task<byte[]>>? FingerprintOverride;
        public Func<TransferPath, TransferReadEvidence?, byte[]>? FingerprintEvidence;
        public Action<TransferPath, Action<TransferPath, TransferItem[]>>? ObserveFingerprintListings;
        public Action<TransferPath, Action<TransferPath, TransferItem[]>>? ObserveRemovalListings;
        public Action<TransferPath, TransferPath, Action<TransferPath, TransferItem[]>>? ObservePublicationListings;
        public Action<Action<TransferPath, TransferItem[]>, Action<TransferPath, TransferItem[]>?>? ObserveStageListings;
        public Func<TransferPath, TransferAttributes?>? HandleAttributes;
        public Func<TransferPath, TransferAttributes, DateTimeOffset, Action<TransferAttributes>, bool>? SetStagedTime;
        public Func<TransferPath, CancellationToken, Task>? CreateFolder;
        public Func<TransferPath, TransferPath, CancellationToken, Task>? RenameOverride;
        public Action<bool>? ObserveRenameMode;
        public Func<TransferAttributes?, bool>? LocalCommitCheck;
        public Action<TransferPath>? BeforeSourceRemoval;
        public Func<CancellationToken, Task>? BeforeFinishingStage;
        public Action? BeforeStartingStage;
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
            TransferReadEvidence? size = null) => FingerprintEvidence is { } read ? Task.FromResult(read(path, size)) :
            FingerprintOverride?.Invoke(path, expected, token) ?? Task.FromException<byte[]>(new SftpException(SftpFailure.Unsupported));
        public Task<byte[]> FingerprintAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
            TransferReadEvidence? size, Action<TransferPath, TransferItem[]> observeListing)
        {
            ObserveFingerprintListings?.Invoke(path, observeListing);
            return FingerprintAsync(path, expected, token, size);
        }
        public Task<TransferAttributes?> ReadRemoteHandleAttributesAsync(TransferPath path, CancellationToken token,
            Action<TransferAttributes>? observe = null)
        {
            TransferAttributes? attributes = HandleAttributes is { } read ? read(path) : StagedHandleAttributes;
            if (attributes is not null) observe?.Invoke(attributes);
            return Task.FromResult(attributes);
        }
        public Task<bool> TrySetStagedTimeAsync(TransferPath path, TransferAttributes expected, DateTimeOffset modified,
            Action<TransferAttributes> observeRemote, CancellationToken token) =>
            Task.FromResult(SetStagedTime?.Invoke(path, expected, modified, observeRemote) ?? false);
        public TransferPath Parent(TransferPath path) => ParentOverride?.Invoke(path) ?? path.ParentPath!;
        public Task<TransferPath> ResolveDirectoryAsync(TransferPath path, CancellationToken token) =>
            Task.FromResult(DirectoryResolution?.Invoke(path) ?? path);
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
        public Task RenameAsync(TransferPath source, TransferPath target, bool replace, CancellationToken token)
        {
            ObserveRenameMode?.Invoke(replace);
            return LoseMutation ? UnknownMutation() : RenameOverride?.Invoke(source, target, token) ?? throw new NotSupportedException();
        }
        public async Task PublishStagedAsync(TransferPath source, TransferPath target, bool replace,
            Action<TransferPath, TransferItem[]> observeListing, CancellationToken token)
        {
            ObservePublicationListings?.Invoke(source, target, observeListing);
            await RenameAsync(source, target, replace, token);
            StagedPath = null;
        }
        public Task<bool> TryCommitLocalAsync(TransferPath source, TransferPath target, TransferAttributes? approved, CancellationToken token)
        {
            if (LocalCommitCheck?.Invoke(approved) == false) return Task.FromResult(false);
            CommitCount++;
            if (LoseCommit || FailManyCleanups && target.Local == "out/unknown")
                throw new SftpException(SftpFailure.UnknownOutcome);
            return Task.FromResult(true);
        }
        public Task DeleteAsync(TransferPath path, TransferKind kind, CancellationToken token, TransferAttributes? expected = null)
        {
            if (LoseMutation) return UnknownMutation();
            if (LoseTemporaryDelete && path.Local?.EndsWith(".part", StringComparison.Ordinal) == true)
                throw new SftpException(SftpFailure.UnknownOutcome);
            if (path.Local == "tree/fail" || FailManyCleanups && path.Local?.EndsWith(".part") == true)
                throw new SftpException(SftpFailure.Permission);
            Removed.Add(Display(path));
            if (StagedPath?.SamePath(path) == true) StagedPath = null;
            return Task.CompletedTask;
        }
        public Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token, bool contentVerified = false)
        {
            BeforeSourceRemoval?.Invoke(path);
            if (expected.Kind == TransferKind.File) ExpectedMoveSource = expected;
            return DeleteAsync(path, expected.Kind, token);
        }
        public Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token, bool contentVerified,
            Action<TransferPath, TransferItem[]> observeListing)
        {
            ObserveRemovalListings?.Invoke(path, observeListing);
            return DeleteMovedSourceAsync(path, expected, token, contentVerified);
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
        public Task<StagedCopy> StageAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
            Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence? size,
            Action<TransferPath, TransferItem[]> observeSourceListing, Action<TransferPath, TransferItem[]>? observeDestinationListing)
        {
            ObserveStageListings?.Invoke(observeSourceListing, observeDestinationListing);
            return StageAsync(source, temporary, snapshot, progress, creation, token, size);
        }
        public async Task<StagedCopy> StageAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
            Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence? size = null)
        {
            Staged.Add(Display(source));
            BeforeStartingStage?.Invoke();
            LastStagedAttributes = snapshot;
            SizeBeforeStage = (size?.Observed, size?.Value);
            size?.Observe(StageReportedSize);
            size?.ObserveModified(StageReportedModified);
            if (source.Local is { } name && (name == FailStageFor || name == SecondStageFailure))
                throw new IOException("Synthetic staging failure.");
            if (FailManyCleanups && source.Local == "unknown") return new(false, 1);
            if (WaitForStage is not null) await WaitForStage.WaitAsync(token);
            creation(StageCreation.Confirmed);
            StagedPath = temporary;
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
            size?.ObserveModified(RecheckReportedModified);
            if (EnforceStagedLength && size?.Value is { } known && length != known)
                throw new SftpException(SftpFailure.SourceChanged);
            return Task.CompletedTask;
        }
    }
}
