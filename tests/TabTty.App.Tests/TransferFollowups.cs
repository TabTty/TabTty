using System.IO;
using System.Reflection;
using System.Security.Cryptography;
using System.Text.Json.Nodes;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using TabTty.App;
using TabTty.Core;

internal static partial class Program
{
    // Run against tests/fixtures/ssh-peer.cjs with TABTTY_TRANSFER_FOLLOWUPS=1.
    private static async Task CheckTransferFollowupsAsync(string root, int port)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(60));
        CancellationToken token = deadline.Token;
        string profile = Path.Combine(root, "transfer-followups.ttty");
        var settings = ConnectionProfile.CreateSsh("Transfer follow-ups", "127.0.0.1", "tabtty-sftp", port);
        JsonNode profileJson = JsonNode.Parse(settings.ToEditorJson())!;
        profileJson["connection"]!["waitSeconds"] = 3;
        await settings.Edit(profileJson.ToJsonString()).SaveNewAsync(profile, token);
        var interaction = new SshInteraction((_, _) => Task.FromResult(true),
            (_, _) => Task.FromResult<VaultSecret?>(new VaultSecret("local-test-password"u8.ToArray())));
        await using var session = await TerminalSession.ConnectAsync(profile, token, interaction);
        string localSource = Directory.CreateDirectory(Path.Combine(root, "source")).FullName;
        string localDestination = Directory.CreateDirectory(Path.Combine(root, "destination")).FullName;
        await File.WriteAllTextAsync(Path.Combine(localSource, "report.csv"), "example", token);
        byte[] expected = Enumerable.Repeat((byte)'a', 100).ToArray();
        ValueTask<TransferChoice> Approve(TransferQuestion _) => ValueTask.FromResult(TransferChoice.Overwrite);

        using (var client = await session.OpenFileTransferAsync(token))
        {
            var files = new TransferFiles(client, session.FileTransferWait);
            var operations = new FileOperations(files, new FileOperationOwnership(), token);
            TransferPath home = await files.ResolveAsync(true, ".", null, token);
            TransferPath copies = await files.ResolveAsync(true, "copies", home, token);
            TransferPath local = await files.ResolveAsync(false, localDestination, null, token);
            TransferItem[] items = await files.ListAsync(home, token);
            TransferItem complete = items.Single(item => item.Name == "complete.bin");
            TransferItem shortFile = items.Single(item => item.Name == "short.bin");
            byte[] original = "original destination"u8.ToArray();
            string historyConflict = Path.Combine(localDestination, "history-conflict.bin");
            await File.WriteAllBytesAsync(historyConflict, original, token);
            await operations.Copy([items.Single(item => item.Name == "history-conflict.bin")], local, Approve)!;
            if (operations.Results is not [{ Reason: "SftpSourceChanged" }] ||
                !File.ReadAllBytes(historyConflict).SequenceEqual(original))
                throw new InvalidOperationException("The copy ignored a size conflict detected while hashing the source.");
            string historyShort = Path.Combine(localDestination, "history-short-once.bin");
            await File.WriteAllBytesAsync(historyShort, original, token);
            await operations.Copy([items.Single(item => item.Name == "history-short-once.bin")], local, Approve)!;
            if (operations.Results is not [{ Reason: "SftpSourceChanged" }] ||
                !File.ReadAllBytes(historyShort).SequenceEqual(original) ||
                (await client.StatAsync("/fixture-history-short-opens"u8.ToArray(), token))?.Size != 1)
                throw new InvalidOperationException("The copy staged the source after detecting premature EOF in its history read.");
            string omittedDestination = Path.Combine(localDestination, "omitted-short.bin");
            await File.WriteAllBytesAsync(omittedDestination, original, token);
            await operations.Copy([items.Single(item => item.Name == "omitted-short.bin")], local, Approve)!;
            if (operations.Results is not [{ Reason: "SftpSourceChanged" }] ||
                !File.ReadAllBytes(omittedDestination).SequenceEqual(original))
                throw new InvalidOperationException("A short read replaced the destination after later attributes omitted the planning size.");
            await operations.Retry(Approve)!;
            if (operations.Results is not [{ Reason: "SftpSourceChanged" }] ||
                !File.ReadAllBytes(omittedDestination).SequenceEqual(original))
                throw new InvalidOperationException("Retry lost the source size learned by the original path query.");

            string handleDestination = Path.Combine(localDestination, "first-handle-short.bin");
            await File.WriteAllBytesAsync(handleDestination, original, token);
            await operations.Copy([items.Single(item => item.Name == "first-handle-short.bin")], local, Approve)!;
            if (operations.Results is not [{ Reason: "SftpSourceChanged" }] ||
                !File.ReadAllBytes(handleDestination).SequenceEqual(original))
                throw new InvalidOperationException("The copy lost the size learned by the history hash before staging.");
            var fallbackProgress = new List<FileOperationUpdate.Progress>();
            void RecordFallbackProgress(FileOperationUpdate update)
            {
                if (update is FileOperationUpdate.Progress item) fallbackProgress.Add(item);
            }
            operations.Changed += RecordFallbackProgress;
            await operations.Retry(Approve)!;
            operations.Changed -= RecordFallbackProgress;
            if (operations.Results is not [{ Reason: "SftpSourceChanged" }] ||
                !File.ReadAllBytes(handleDestination).SequenceEqual(original))
                throw new InvalidOperationException("Retry lost the size learned from the original open handle.");
            if (fallbackProgress.Count == 0 || fallbackProgress.Any(item => item.Total.HasValue))
                throw new InvalidOperationException("Retry displayed an old file size as the current transfer total.");
            string changedDestination = Path.Combine(localDestination, "changed-handle-short.bin");
            await File.WriteAllBytesAsync(changedDestination, original, token);
            await operations.Copy([items.Single(item => item.Name == "changed-handle-short.bin")], local, Approve)!;
            if (operations.Results is not [{ Reason: "SftpSourceChanged" }])
                throw new InvalidOperationException("The initial read for the changed source did not fail.");
            await client.StatAsync("/fixture-change-handle-size"u8.ToArray(), token);
            await operations.Retry(Approve)!;
            if (operations.Results is not [{ Reason: "TransferDone" }] ||
                !File.ReadAllBytes(changedDestination).SequenceEqual(Enumerable.Repeat((byte)'b', 80)))
                throw new InvalidOperationException("Retry rejected the new complete size reported by the opened source.");
            string listedDestination = Directory.CreateDirectory(Path.Combine(localDestination, "listed")).FullName;
            string listedShort = Path.Combine(listedDestination, "listed-short.bin");
            await File.WriteAllBytesAsync(listedShort, original, token);
            await operations.Copy([items.Single(item => item.Name == "listed")], local, Approve)!;
            if (!File.ReadAllBytes(listedShort).SequenceEqual(original) ||
                !operations.Results.Any(entry => entry.Path == listedShort && entry.Reason == "SftpSourceChanged") ||
                !File.ReadAllBytes(Path.Combine(listedDestination, "listed-complete.bin")).SequenceEqual(expected))
                throw new InvalidOperationException("Recursive copy lost the size supplied only by READDIR.");
            long? listingCount = (await client.StatAsync("/fixture-listed-folder-reads"u8.ToArray(), token))?.Size;
            long? displayedSize = null;
            await operations.Retry(question =>
            {
                if (question.Kind == TransferQuestionKind.Overwrite) displayedSize = question.Source?.Attributes.Size;
                return Approve(question);
            })!;
            if (!File.ReadAllBytes(listedShort).SequenceEqual(original) ||
                !operations.Results.Any(entry => entry.Path == listedShort && entry.Reason == "SftpSourceChanged") ||
                (await client.StatAsync("/fixture-listed-folder-reads"u8.ToArray(), token))?.Size != listingCount + 1 ||
                displayedSize != 100)
                throw new InvalidOperationException("Retry failed to consult the current parent listing or protect the destination.");

            TransferItem listedFolder = items.Single(item => item.Name == "listed");
            ClipboardEntry capturedFolder = (await operations.CaptureClipboardAsync([listedFolder], token)).Single();
            if (capturedFolder is not { Snapshot: null, Error: "SftpSourceChanged" })
                throw new InvalidOperationException("A directory history hash ignored the size of a child from READDIR.");
            TransferItem[] listedChildren = await files.ListAsync(listedFolder.Path, token);
            ClipboardEntry[] capturedChildren = await operations.CaptureClipboardAsync(listedChildren, token);
            if (!capturedChildren.Any(entry => entry.Item.Name == "listed-complete.bin" &&
                    entry.Snapshot?.Fingerprint?.SequenceEqual(SHA256.HashData(expected)) == true) ||
                !capturedChildren.Any(entry => entry.Item.Name == "listed-short.bin" &&
                    entry is { Snapshot: null, Error: "SftpSourceChanged" }))
                throw new InvalidOperationException("History capture lost a selected file's listed size.");

            TransferItem completeFolder = items.Single(item => item.Name == "listed-folder");
            var capturedComplete = await operations.CaptureClipboardAsync([completeFolder], token);
            await operations.Paste(Task.FromResult(capturedComplete), local, false, false, "copy", Approve, _ => { })!;
            string pastedChild = Path.Combine(localDestination, "listed-folder", "listed-only.bin");
            if (!File.Exists(pastedChild) || !File.ReadAllBytes(pastedChild).SequenceEqual(expected) || !operations.CanUndo)
                throw new InvalidOperationException("Paste did not copy the complete child described by READDIR.");
            await client.StatAsync("/fixture-undo-listing-folder-link"u8.ToArray(), token);
            string folderUndo = await operations.Undo(Approve)!;
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            if (folderUndo != "SftpSourceChanged" || !File.Exists(pastedChild) ||
                operations.Results is not [{ Path: "/home/listed-folder/listed-only.bin", Reason: "SftpSourceChanged" }])
                throw new InvalidOperationException("Undo removed a folder copy after the source listing reported a link.");

            string listingTimeDirectory = Directory.CreateDirectory(Path.Combine(root, "listing-time")).FullName;
            TransferPath listingTimeTarget = await files.ResolveAsync(false, listingTimeDirectory, null, token);
            await client.StatAsync("/fixture-undo-listing-child-time-initial"u8.ToArray(), token);
            await operations.Copy([completeFolder], listingTimeTarget, Approve)!;
            await client.StatAsync("/fixture-undo-listing-child-time-changed"u8.ToArray(), token);
            if (!operations.CanUndo || await operations.Undo(Approve)! != "SftpSourceChanged" ||
                !File.Exists(Path.Combine(listingTimeDirectory, "listed-folder", "listed-only.bin")))
                throw new InvalidOperationException("Copy history lost the child's time supplied by its parent listing.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            foreach (string destinationName in new[] { "listed-destination", "size-hidden-destination" })
            {
                TransferPath remoteDestination = await files.ResolveAsync(true, destinationName, home, token);
                await operations.Copy([completeFolder], remoteDestination, Approve)!;
                TransferPath remoteFolderCopy = files.Child(remoteDestination, "listed-folder");
                if (!operations.CanUndo || await operations.Undo(Approve)! != "TransferFinished" ||
                    await files.StatAsync(remoteFolderCopy, token) is not null || !operations.CanRedo)
                    throw new InvalidOperationException($"Undo failed to remove a digest-verified copy in {destinationName}.");
            }

            TransferItem completeChild = (await files.ListAsync(completeFolder.Path, token)).Single();
            TransferPath undoRaceFolder = await files.ResolveAsync(true, "undo-race", home, token);
            await operations.Copy([completeChild], undoRaceFolder, Approve)!;
            TransferAttributes raceBefore = (await files.ListAsync(undoRaceFolder, token)).Single().Attributes;
            if (!operations.CanUndo || await operations.Undo(async question =>
                {
                    if (question.Kind == TransferQuestionKind.Delete)
                        await client.StatAsync("/fixture-arm-undo-race"u8.ToArray(), token);
                    return TransferChoice.Overwrite;
                })! != "SftpSourceChanged" ||
                (await client.StatAsync("/fixture-undo-race-removals"u8.ToArray(), token))?.Size != 0 ||
                (await files.ListAsync(undoRaceFolder, token)).SingleOrDefault()?.Attributes is not { Size: 100 } raceAfter ||
                raceAfter.Modified == raceBefore.Modified)
                throw new InvalidOperationException("Undo did not protect the same-size file updated after its final hash check.");

            TransferPath listedDestinationRoot = await files.ResolveAsync(true, "listed-destination", home, token);
            await operations.Copy([completeChild], listedDestinationRoot, Approve)!;
            TransferPath changedCopy = files.Child(listedDestinationRoot, completeChild.Name!);
            TransferAttributes copiedAttributes = (await files.ListAsync(listedDestinationRoot, token)).Single().Attributes;
            TransferSnapshot copiedSnapshot = await TransferSnapshot.CaptureAsync(files, changedCopy, copiedAttributes, token);
            await copiedSnapshot.VerifyAsync(files, changedCopy, token);
            await client.StatAsync("/fixture-undo-listing-last-removal-kind-omitted"u8.ToArray(), token);
            try
            {
                await files.DeleteMovedSourceAsync(changedCopy, copiedSnapshot.Attributes, token, contentVerified: true);
                throw new InvalidOperationException("Undo removed a file whose type was missing from both final path observations.");
            }
            catch (SftpException error) when (error.Failure == SftpFailure.SourceChanged) { }
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            if (await files.StatAsync(changedCopy, token) is not { Kind: TransferKind.File })
                throw new InvalidOperationException("The regular file was not retained after the deletion type check failed.");
            await client.StatAsync("/fixture-change-undo-target"u8.ToArray(), token);
            try
            {
                await files.DeleteMovedSourceAsync(changedCopy, copiedSnapshot.Attributes, token, contentVerified: true);
                throw new InvalidOperationException("A verified undo target was deleted after its listed size changed.");
            }
            catch (SftpException error) when (error.Failure == SftpFailure.SourceChanged) { }
            if ((await files.ListAsync(listedDestinationRoot, token)).Single().Attributes.Size != 80)
                throw new InvalidOperationException("The updated remote undo target did not survive.");

            TransferPath hiddenDestinationRoot = await files.ResolveAsync(true, "size-hidden-destination", home, token);
            const string hiddenMoveName = "eof-verified-move.bin";
            string hiddenMovePath = Path.Combine(localDestination, hiddenMoveName);
            await File.WriteAllBytesAsync(hiddenMovePath, new byte[60], token);
            File.SetLastWriteTimeUtc(hiddenMovePath, DateTimeOffset.FromUnixTimeSeconds(901).UtcDateTime);
            TransferItem hiddenMove = (await files.ListAsync(local, token)).Single(item => item.Name == hiddenMoveName);
            await operations.Move([hiddenMove], hiddenDestinationRoot, Approve)!;
            TransferPath hiddenPublished = files.Child(hiddenDestinationRoot, hiddenMoveName);
            if (File.Exists(hiddenMovePath) || !operations.Results.Any(entry => entry.Reason == "TransferMoved") ||
                (await files.StatAsync(hiddenPublished, token)) is not { Size: null } ||
                (await files.ListAsync(hiddenDestinationRoot, token)).Single(entry => entry.Name == hiddenMoveName).Attributes.Size is not null)
                throw new InvalidOperationException("A remote move did not verify its destination at EOF with size hidden.");

            await operations.Copy([completeChild], hiddenDestinationRoot, Approve)!;
            await client.StatAsync("/fixture-deny-undo-parent"u8.ToArray(), token);
            if (!operations.CanUndo || await operations.Undo(Approve)! != "TransferFinished" ||
                await files.StatAsync(files.Child(hiddenDestinationRoot, completeChild.Name!), token) is not null)
                throw new InvalidOperationException("Undo could not verify and remove a file whose parent listing was denied.");

            string clipboardDestination = Path.Combine(localDestination, completeChild.Name!);
            await File.WriteAllBytesAsync(clipboardDestination, original, token);
            var clipboard = await operations.CaptureClipboardAsync([completeChild], token);
            await operations.Paste(Task.FromResult(clipboard), local, false, false, "copy",
                question => question.Kind == TransferQuestionKind.Overwrite
                    ? ValueTask.FromException<TransferChoice>(new SftpException(SftpFailure.Permission)) : Approve(question),
                _ => { })!;
            if (!operations.CanRetry) throw new InvalidOperationException("The clipboard copy did not leave a retry candidate.");
            await client.StatAsync("/fixture-hide-clipboard-size"u8.ToArray(), token);
            var clipboardProgress = new List<FileOperationUpdate.Progress>();
            void RecordClipboardProgress(FileOperationUpdate update)
            {
                if (update is FileOperationUpdate.Progress item) clipboardProgress.Add(item);
            }
            operations.Changed += RecordClipboardProgress;
            await operations.Retry(Approve)!;
            operations.Changed -= RecordClipboardProgress;
            if (!File.ReadAllBytes(clipboardDestination).SequenceEqual(expected) ||
                !clipboardProgress.Any(item => item.Bytes == 100) || clipboardProgress.Any(item => item.Total.HasValue))
                throw new InvalidOperationException("Clipboard retry displayed a saved length as the current transfer total.");

            await operations.Copy([completeChild], hiddenDestinationRoot, Approve)!;
            if (!operations.CanUndo || await operations.Undo(Approve)! != "TransferFinished" || !operations.CanRedo)
                throw new InvalidOperationException("Could not prepare a copy with a saved length for redo.");
            clipboardProgress.Clear();
            operations.Changed += RecordClipboardProgress;
            await operations.Redo(Approve)!;
            operations.Changed -= RecordClipboardProgress;
            if (!operations.Results.Any(entry => entry.Reason == "TransferDone") ||
                !clipboardProgress.Any(item => item.Bytes == 100) || clipboardProgress.Any(item => item.Total.HasValue))
                throw new InvalidOperationException("Redo displayed a saved length as the current transfer total.");

            string cutDirectory = Directory.CreateDirectory(Path.Combine(localDestination, "cut-destination")).FullName;
            TransferPath cutTarget = await files.ResolveAsync(false, cutDirectory, null, token);
            var cutClipboard = await operations.CaptureClipboardAsync([completeChild], token);
            clipboardProgress.Clear();
            operations.Changed += RecordClipboardProgress;
            await operations.Paste(Task.FromResult(cutClipboard), cutTarget, true, false, "copy", Approve, _ => { })!;
            operations.Changed -= RecordClipboardProgress;
            if (!File.ReadAllBytes(Path.Combine(cutDirectory, completeChild.Name!)).SequenceEqual(expected) ||
                await files.StatAsync(completeChild.Path, token) is not null ||
                !clipboardProgress.Any(item => item.Bytes == 100) || clipboardProgress.Any(item => item.Total.HasValue))
                throw new InvalidOperationException("Cross-pane cut did not preserve unknown-size progress or complete the move.");

            string undoSourceDirectory = Directory.CreateDirectory(Path.Combine(root, "undo-source")).FullName;
            for (int index = 0; index < 8; index++)
                await File.WriteAllBytesAsync(Path.Combine(undoSourceDirectory, $"undo-{index}.bin"), expected, token);
            TransferPath undoSource = await files.ResolveAsync(false, undoSourceDirectory, null, token);
            TransferPath undoTarget = await files.ResolveAsync(true, "undo-shared", home, token);
            await operations.Copy(await files.ListAsync(undoSource, token), undoTarget, Approve)!;
            long? beforeUndo = (await client.StatAsync("/fixture-undo-shared-reads"u8.ToArray(), token))?.Size;
            long? atConfirmation = null;
            if (!operations.CanUndo || await operations.Undo(async question =>
            {
                if (question.Kind == TransferQuestionKind.Delete)
                    atConfirmation = (await client.StatAsync("/fixture-undo-shared-reads"u8.ToArray(), token))?.Size;
                return TransferChoice.Overwrite;
            })! != "TransferFinished" || beforeUndo is null || atConfirmation != beforeUndo + 1 ||
                (await files.ListAsync(undoTarget, token)).Length != 0)
                throw new InvalidOperationException("Multi-file undo did not share one parent listing during preflight.");

            TransferPath undoConflictSource = await files.ResolveAsync(true, "undo-conflict", home, token);
            TransferItem[] undoConflictEntries = await files.ListAsync(undoConflictSource, token);
            TransferItem[] undoConflictItems = undoConflictEntries.Where(item => item.Attributes.Kind == TransferKind.File)
                .OrderBy(item => item.Name).ToArray();
            foreach (string mismatch in new[] { "size", "missing", "link", "mtime" })
            foreach (bool reverse in new[] { false, true })
            {
                string directory = Directory.CreateDirectory(Path.Combine(root, $"undo-conflict-{mismatch}-{reverse}")).FullName;
                TransferPath undoConflictTarget = await files.ResolveAsync(false, directory, null, token);
                await operations.Copy(reverse ? undoConflictItems.Reverse().ToArray() : undoConflictItems, undoConflictTarget, Approve)!;
                if (!operations.CanUndo || operations.Results.Count(entry => entry.Reason == "TransferDone") != 3)
                    throw new InvalidOperationException("The Undo conflict test did not create all copies and their history.");
                await client.StatAsync(System.Text.Encoding.ASCII.GetBytes($"/fixture-undo-listing-{mismatch}"), token);
                string undoState = await operations.Undo(Approve)!;
                await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
                if (undoState != "SftpSourceChanged" || !operations.CanUndo ||
                    operations.Results is not [{ Reason: "SftpSourceChanged", Path: "/home/undo-conflict/b.bin" }] ||
                    undoConflictItems.Any(item => !File.Exists(Path.Combine(directory, item.Name!))))
                    throw new InvalidOperationException($"Undo ignored a {mismatch} conflict in the shared listing (reverse: {reverse}).");
            }

            TransferItem listedTime = undoConflictItems.Single(item => item.Name == "b.bin");
            await operations.Copy([listedTime], local, Approve)!;
            await client.StatAsync("/fixture-undo-listing-omitted-stat"u8.ToArray(), token);
            if (!operations.CanUndo || await operations.Undo(Approve)! != "TransferFinished" ||
                File.Exists(Path.Combine(localDestination, listedTime.Name!)))
                throw new InvalidOperationException("Undo rejected the unchanged file whose size and time were available only in the listing.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            TransferItem tree = undoConflictEntries.Single(item => item.Name == "tree");
            foreach (bool withSibling in new[] { false, true })
            {
                string rootTimeDirectory = Directory.CreateDirectory(Path.Combine(root, $"root-time-{withSibling}")).FullName;
                TransferPath rootTimeTarget = await files.ResolveAsync(false, rootTimeDirectory, null, token);
                await client.StatAsync("/fixture-undo-listing-root-time-initial"u8.ToArray(), token);
                await operations.Copy(withSibling ? [undoConflictItems[0], tree] : [tree], rootTimeTarget, Approve)!;
                await client.StatAsync("/fixture-undo-listing-root-time-changed"u8.ToArray(), token);
                if (!operations.CanUndo || await operations.Undo(Approve)! != "SftpSourceChanged" || !operations.CanUndo ||
                    !Directory.Exists(Path.Combine(rootTimeDirectory, "tree")) ||
                    withSibling && !File.Exists(Path.Combine(rootTimeDirectory, "a.bin")))
                    throw new InvalidOperationException("Undo ignored the selected folder's new time supplied only by its parent listing.");
                await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            }
            string nestedTimeDirectory = Directory.CreateDirectory(Path.Combine(root, "nested-time")).FullName;
            TransferPath nestedTimeTarget = await files.ResolveAsync(false, nestedTimeDirectory, null, token);
            await client.StatAsync("/fixture-undo-listing-nested-time-initial"u8.ToArray(), token);
            await operations.Copy([tree], nestedTimeTarget, Approve)!;
            await client.StatAsync("/fixture-undo-listing-nested-time-changed"u8.ToArray(), token);
            if (!operations.CanUndo || await operations.Undo(Approve)! != "SftpSourceChanged" ||
                !Directory.Exists(Path.Combine(nestedTimeDirectory, "tree", "nested")) ||
                operations.Results is not [{ Path: "/home/undo-conflict/tree/nested", Reason: "SftpSourceChanged" }])
                throw new InvalidOperationException("Undo ignored a child folder's changed timestamp from its parent listing.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            string knownConflictDirectory = Directory.CreateDirectory(Path.Combine(root, "known-conflict")).FullName;
            TransferPath knownConflictTarget = await files.ResolveAsync(false, knownConflictDirectory, null, token);
            await operations.Copy(undoConflictItems[..2], knownConflictTarget, Approve)!;
            await client.StatAsync("/fixture-undo-listing-size-before-hash"u8.ToArray(), token);
            if (!operations.CanUndo || await operations.Undo(Approve)! != "SftpSourceChanged" ||
                (await client.StatAsync("/fixture-conflicting-hash-opens"u8.ToArray(), token))?.Size != 0 ||
                !File.Exists(Path.Combine(knownConflictDirectory, "a.bin")) || !File.Exists(Path.Combine(knownConflictDirectory, "b.bin")))
                throw new InvalidOperationException("Undo opened a hash handle after the shared listing had already contradicted the file size.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            foreach (string mismatch in new[] { "shared-folder-missing", "shared-folder-link", "shared-folder-mtime" })
            foreach (bool reverse in new[] { false, true })
            {
                string directory = Directory.CreateDirectory(Path.Combine(root, $"{mismatch}-{reverse}")).FullName;
                TransferPath target = await files.ResolveAsync(false, directory, null, token);
                TransferItem[] selected = [undoConflictItems[0], tree, undoConflictItems[1]];
                await operations.Copy(reverse ? [tree, undoConflictItems[0], undoConflictItems[1]] : selected, target, Approve)!;
                long? treeReads = (await client.StatAsync("/fixture-history-tree-reads"u8.ToArray(), token))?.Size;
                await client.StatAsync(System.Text.Encoding.ASCII.GetBytes($"/fixture-undo-listing-{mismatch}"), token);
                if (!operations.CanUndo || await operations.Undo(Approve)! != "SftpSourceChanged" || !operations.CanUndo ||
                    !File.Exists(Path.Combine(directory, "a.bin")) || !Directory.Exists(Path.Combine(directory, "tree")) ||
                    !File.Exists(Path.Combine(directory, "b.bin")) ||
                    (await client.StatAsync("/fixture-history-tree-reads"u8.ToArray(), token))?.Size != treeReads ||
                    operations.Results is not [{ Path: "/home/undo-conflict/tree", Reason: "SftpSourceChanged" }])
                    throw new InvalidOperationException("Undo mutated a copy or walked a conflicting folder in its shared listing.");
                await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            }

            var redoClipboard = await operations.CaptureClipboardAsync(undoConflictItems[..2], token);
            await operations.Paste(Task.FromResult(redoClipboard), undoConflictSource, false, true, "-copy", Approve, _ => { })!;
            if (!operations.CanUndo || await operations.Undo(Approve)! != "TransferFinished" || !operations.CanRedo)
                throw new InvalidOperationException("The Redo test could not prepare two absent duplicate names.");
            await client.StatAsync("/fixture-undo-listing-redo-collision"u8.ToArray(), token);
            if (await operations.Redo(Approve)! != "SftpCannotReplace" || !operations.CanRedo ||
                await files.StatAsync(files.Child(undoConflictSource, "a-copy.bin"), token) is not null ||
                operations.Results is not [{ Path: "/home/undo-conflict/b-copy.bin", Reason: "SftpCannotReplace" }])
                throw new InvalidOperationException("Redo created an earlier copy despite a later destination in the shared listing.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            string historyTimeDirectory = Directory.CreateDirectory(Path.Combine(root, "history-time")).FullName;
            TransferPath historyTimeTarget = await files.ResolveAsync(false, historyTimeDirectory, null, token);
            await client.StatAsync("/fixture-undo-listing-handle-time-initial"u8.ToArray(), token);
            TransferItem handleTime = (await files.ListAsync(undoConflictSource, token)).Single(item => item.Name == "c.bin");
            await operations.Copy([handleTime], historyTimeTarget, Approve)!;
            await client.StatAsync("/fixture-undo-listing-handle-time-changed"u8.ToArray(), token);
            if (!operations.CanUndo || await operations.Undo(Approve)! != "SftpSourceChanged" ||
                !File.Exists(Path.Combine(historyTimeDirectory, "c.bin")))
                throw new InvalidOperationException("Undo ignored a changed time visible only on the open file handle.");

            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            TransferItem lateDownload = items.Single(item => item.Name == "late-download-time.bin");
            string lateDownloadedPath = Path.Combine(historyTimeDirectory, lateDownload.Name!);
            DateTimeOffset learnedTime = DateTimeOffset.FromUnixTimeSeconds(1);
            await operations.Copy([lateDownload], historyTimeTarget, Approve)!;
            if (operations.Results is not [{ Reason: "TransferDone" }] ||
                File.GetLastWriteTimeUtc(lateDownloadedPath) != learnedTime.UtcDateTime)
                throw new InvalidOperationException("A download did not apply the time first observed at the end of staging.");
            await client.StatAsync("/fixture-undo-listing-late-download-time-changed"u8.ToArray(), token);
            if (!operations.CanUndo || await operations.Undo(Approve)! != "SftpSourceChanged" || !File.Exists(lateDownloadedPath))
                throw new InvalidOperationException("Undo lost the source time observed after the download's final read.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            TransferItem lateRemoteCopy = items.Single(item => item.Name == "late-remote-copy-time.bin");
            await operations.Copy([lateRemoteCopy], undoRaceFolder, Approve)!;
            if (operations.Results is not [{ Reason: "TransferDone" }] ||
                (await files.ListAsync(undoRaceFolder, token)).Single(item => item.Name == lateRemoteCopy.Name).Attributes.Modified != learnedTime)
                throw new InvalidOperationException("A remote copy did not apply the time learned at the end of staging.");

            TransferItem publishLocal = items.Single(item => item.Name == "publish-time.bin");
            await operations.Copy([publishLocal], historyTimeTarget, Approve)!;
            if (operations.Results is not [{ Reason: "TransferDone" }] ||
                File.GetLastWriteTimeUtc(Path.Combine(historyTimeDirectory, publishLocal.Name!)) != learnedTime.UtcDateTime ||
                !operations.CanUndo || await operations.Undo(Approve)! != "TransferFinished")
                throw new InvalidOperationException("The downloaded file or its history lost the timestamp first observed before publication.");

            TransferItem publishRemote = items.Single(item => item.Name == "publish-remote-time.bin");
            await operations.Copy([publishRemote], undoRaceFolder, Approve)!;
            if (operations.Results is not [{ Reason: "TransferDone" }] ||
                (await files.ListAsync(undoRaceFolder, token)).Single(item => item.Name == publishRemote.Name).Attributes.Modified != learnedTime)
                throw new InvalidOperationException("A remote copy did not apply the timestamp first observed before publication.");

            TransferItem moveTime = items.Single(item => item.Name == "move-time.bin");
            await operations.Move([moveTime], historyTimeTarget, Approve)!;
            if (!operations.Results.Any(entry => entry is { Path: "/home/move-time.bin", Reason: "SftpSourceChanged" }) ||
                (await client.StatAsync("/fixture-move-time-removals"u8.ToArray(), token))?.Size != 0 ||
                await files.StatAsync(moveTime.Path, token) is null)
                throw new InvalidOperationException("Move deleted its source after the deletion-time listing contradicted the verified time.");

            TransferPath metadataFolder = await files.ResolveAsync(true, "late-metadata", home, token);
            foreach (var (mode, name, reason, published) in new[]
            {
                ("metadata-refused", "publish-refusal.bin", "TransferMetadataWarning", true),
                ("metadata-fstat", "publish-fstat.bin", "TransferMetadataWarning", true),
                ("metadata-close", "publish-close.bin", "SftpServerError", false),
                ("metadata-mismatch", "publish-mismatch.bin", "TransferMetadataWarning", true),
            })
            {
                TransferItem item = items.Single(entry => entry.Name == name);
                await client.StatAsync(System.Text.Encoding.ASCII.GetBytes($"/fixture-undo-listing-{mode}"), token);
                await (mode == "metadata-mismatch" ? operations.Move([item], metadataFolder, Approve) :
                    operations.Copy([item], metadataFolder, Approve))!;
                TransferAttributes? destination = await files.StatAsync(files.Child(metadataFolder, name), token);
                if (!operations.Results.Any(entry => entry.Reason == reason) ||
                    (destination?.Size == 60) != published || await files.StatAsync(item.Path, token) is null ||
                    operations.Results.Any(entry => entry.Reason == "TransferMoved"))
                    throw new InvalidOperationException($"Incorrect outcome for the staged timestamp fixture {mode}.");
                await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            }

            foreach (bool move in new[] { false, true })
            {
                string uploadName = move ? "handle-time-move.bin" : "handle-time-copy.bin";
                string uploadPath = Path.Combine(localDestination, uploadName);
                await File.WriteAllBytesAsync(uploadPath, new byte[60], token);
                File.SetLastWriteTimeUtc(uploadPath, DateTimeOffset.FromUnixTimeSeconds(901).UtcDateTime);
                TransferItem upload = (await files.ListAsync(local, token)).Single(item => item.Name == uploadName);
                await client.StatAsync("/fixture-undo-listing-handle-time-mismatch"u8.ToArray(), token);
                await (move ? operations.Move([upload], metadataFolder, Approve) : operations.Copy([upload], metadataFolder, Approve))!;
                if (!File.Exists(uploadPath) || operations.Results.Any(entry => entry.Reason == "TransferMoved") ||
                    !operations.Results.Any(entry => entry.Reason == "TransferMetadataWarning") ||
                    (await files.StatAsync(files.Child(metadataFolder, uploadName), token))?.Size != 60)
                    throw new InvalidOperationException("Publication ignored a timestamp mismatch reported by the staged handle.");
            }

            TransferItem unknownTime = items.Single(entry => entry.Name == "publish-list-time-unknown.bin");
            await client.StatAsync("/fixture-undo-listing-setter-time-list-unknown"u8.ToArray(), token);
            await operations.Copy([unknownTime], metadataFolder, Approve)!;
            if (operations.Results is not [{ Reason: "TransferMetadataWarning" }] ||
                (await files.StatAsync(files.Child(metadataFolder, unknownTime.Name!), token))?.Size != 60 ||
                (await client.StatAsync("/fixture-unsafe-time-requests"u8.ToArray(), token))?.Size != 0)
                throw new InvalidOperationException("Copy did not publish with a warning after skipping an unverifiable timestamp update.");
            await client.StatAsync("/fixture-undo-listing-setter-time-always-unknown"u8.ToArray(), token);
            const string noInitialTime = "publish-no-initial-stage-time.bin";
            await operations.Copy([items.Single(entry => entry.Name == noInitialTime)], metadataFolder, Approve)!;
            if (operations.Results is not [{ Reason: "TransferMetadataWarning" }] ||
                (await files.StatAsync(files.Child(metadataFolder, noInitialTime), token))?.Size != 60 ||
                (await client.StatAsync("/fixture-unsafe-time-requests"u8.ToArray(), token))?.Size != 0)
                throw new InvalidOperationException("Copy set a timestamp without any timestamp evidence for the staged file.");

            await client.StatAsync("/fixture-undo-listing-staged-replaced"u8.ToArray(), token);
            TransferItem replaceStage = items.Single(item => item.Name == "replace-stage.bin");
            await operations.Copy([replaceStage], metadataFolder, Approve)!;
            if ((await client.StatAsync("/fixture-replaced-stage-removals"u8.ToArray(), token))?.Size != 0 ||
                await files.StatAsync(files.Child(metadataFolder, replaceStage.Name!), token) is not null ||
                !(await files.ListAsync(metadataFolder, token)).Any(item =>
                    item.Name?.EndsWith(".part", StringComparison.Ordinal) == true && item.Attributes.Size == 67) ||
                !operations.Results.Any(entry => entry.Reason == "SftpTemporaryChanged") ||
                !operations.Results.Any(entry => entry.Reason == "TransferTemporaryRemains"))
                throw new InvalidOperationException("Cleanup removed a different file placed at the old staging path.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            foreach (var (mode, reason, published) in new[]
            {
                ("listed-time-mismatch", "TransferMetadataWarning", true),
                ("write-replaced", "SftpPermission", false),
                ("readback-close", "SftpPermission", false),
            })
            {
                string name = mode + ".bin";
                string inputPath = Path.Combine(localDestination, name);
                await File.WriteAllBytesAsync(inputPath, new byte[60], token);
                File.SetLastWriteTimeUtc(inputPath, DateTimeOffset.FromUnixTimeSeconds(901).UtcDateTime);
                TransferItem input = (await files.ListAsync(local, token)).Single(item => item.Name == name);
                await client.StatAsync(System.Text.Encoding.ASCII.GetBytes($"/fixture-undo-listing-{mode}"), token);
                await operations.Move([input], metadataFolder, Approve)!;
                if (!File.Exists(inputPath) || !operations.Results.Any(entry => entry.Reason == reason) ||
                    (await files.StatAsync(files.Child(metadataFolder, name), token) is not null) != published ||
                    operations.Results.Any(entry => entry.Reason == "TransferMoved") ||
                    mode is ("write-replaced" or "readback-close") &&
                        !operations.Results.Any(entry => entry.Reason == "TransferTemporaryRemains"))
                    throw new InvalidOperationException($"Move used unsafe evidence in the {mode} scenario.");
                if (mode == "readback-close")
                {
                    string stage = operations.Results.Single(entry => entry.Reason == "TransferTemporaryRemains").Path;
                    var surviving = (await files.ListAsync(metadataFolder, token)).SingleOrDefault(entry => files.Display(entry.Path) == stage);
                    if (surviving?.Attributes is not { Size: 60, Modified: { } modified } || modified.ToUnixTimeSeconds() != 961 ||
                        (await client.StatAsync("/fixture-unowned-stage-removals"u8.ToArray(), token))?.Size != 0)
                        throw new InvalidOperationException("Cleanup tried to remove the stage changed after readback CLOSE failed.");
                }
                await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            }

            TransferItem disappeared = items.Single(item => item.Name == "publish-disappeared.bin");
            await client.StatAsync("/fixture-undo-listing-stage-disappeared"u8.ToArray(), token);
            await operations.Copy([disappeared], metadataFolder, Approve)!;
            var absentStage = operations.Results.SingleOrDefault(entry => entry.Reason == "SftpTemporaryMissing");
            if ((await client.StatAsync("/fixture-unowned-stage-removals"u8.ToArray(), token))?.Size != 0 ||
                await files.StatAsync(files.Child(metadataFolder, disappeared.Name!), token) is not null ||
                absentStage is null || !(await files.ListAsync(metadataFolder, token))
                    .Any(item => files.Display(item.Path) == absentStage.Path))
                throw new InvalidOperationException("Cleanup removed an object that appeared after staging was reported missing.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            foreach (var (mode, item, reason) in new[]
            {
                ("hash-missing", replaceStage, "SftpTemporaryMissing"),
                ("hash-fstat-missing", replaceStage, "SftpMissing"),
                ("hash-read-missing", replaceStage, "SftpMissing"),
                ("setter-oversize", items.Single(entry => entry.Name == "publish-oversize.bin"), "SftpTemporaryChanged"),
                ("setter-oversize-without-hash", items.Single(entry => entry.Name == "publish-oversize-without-hash.bin"), "SftpTemporaryChanged"),
                ("setter-refusal", items.Single(entry => entry.Name == "publish-setter-refusal.bin"), "SftpPermission"),
                ("setter-mode-unverified", items.Single(entry => entry.Name == "publish-unverified-type.bin"), "SftpSourceChanged"),
                ("setter-time-list-conflict", items.Single(entry => entry.Name == "publish-list-time-conflict.bin"), "SftpTemporaryChanged"),
            })
            {
                await client.StatAsync(System.Text.Encoding.ASCII.GetBytes($"/fixture-undo-listing-{mode}"), token);
                await operations.Copy([item], metadataFolder, Approve)!;
                var stageNotice = operations.Results.SingleOrDefault(entry => entry.Reason == "TransferTemporaryRemains");
                if (await files.StatAsync(files.Child(metadataFolder, item.Name!), token) is not null ||
                    !operations.Results.Any(entry => entry.Reason == reason) ||
                    (stageNotice is null) != (mode == "hash-missing"))
                    throw new InvalidOperationException($"A copy published or removed an unverified temporary file in {mode}.");
                if (mode is ("hash-fstat-missing" or "hash-read-missing") &&
                    (stageNotice is null || !operations.UnresolvedForClose().Contains(stageNotice) ||
                     !(await files.ListAsync(metadataFolder, token)).Any(entry =>
                         files.Display(entry.Path) == stageNotice.Path && entry.Attributes.Size == 60)))
                    throw new InvalidOperationException($"A surviving temporary file was lost from close reporting in {mode}.");
                await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            }
            if ((await client.StatAsync("/fixture-unsafe-time-requests"u8.ToArray(), token))?.Size != 0)
                throw new InvalidOperationException("The timestamp setter modified a handle whose size disagreed with staged bytes.");
            if ((await client.StatAsync("/fixture-unowned-stage-removals"u8.ToArray(), token))?.Size != 0)
                throw new InvalidOperationException("Cleanup removed a file that replaced the verified staged file.");

            foreach (string mode in new[] { "write-shrunk", "cleanup-last-size", "cleanup-last-fifo", "cleanup-last-socket" })
            {
                string name = mode + ".bin";
                string path = Path.Combine(localDestination, name);
                await File.WriteAllBytesAsync(path, new byte[mode == "write-shrunk" ? SftpClient.BlockSize + 1 : 60], token);
                TransferItem item = (await files.ListAsync(local, token)).Single(entry => entry.Name == name);
                await client.StatAsync(System.Text.Encoding.ASCII.GetBytes($"/fixture-undo-listing-{mode}"), token);
                await operations.Copy([item], metadataFolder, Approve)!;
                if (await files.StatAsync(files.Child(metadataFolder, name), token) is not null ||
                    !operations.Results.Any(entry => entry.Reason == "SftpPermission") ||
                    !operations.Results.Any(entry => entry.Reason == "TransferTemporaryRemains"))
                    throw new InvalidOperationException($"Cleanup did not report an unverified remote temporary in {mode}.");
                await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            }
            if ((await client.StatAsync("/fixture-unowned-stage-removals"u8.ToArray(), token))?.Size != 0)
                throw new InvalidOperationException("Cleanup sent REMOVE after contradictory stage evidence.");
            if ((await client.StatAsync("/fixture-special-cleanup-checks"u8.ToArray(), token))?.Size != 2)
                throw new InvalidOperationException("Cleanup did not reach the checks for the FIFO and socket reported after listing.");

            const string omittedModeName = "omitted-stage-type.bin";
            string omittedModePath = Path.Combine(localDestination, omittedModeName);
            await File.WriteAllBytesAsync(omittedModePath, new byte[60], token);
            File.SetLastWriteTimeUtc(omittedModePath, DateTimeOffset.FromUnixTimeSeconds(901).UtcDateTime);
            TransferItem omittedModeItem = (await files.ListAsync(local, token)).Single(entry => entry.Name == omittedModeName);
            await client.StatAsync("/fixture-undo-listing-stage-mode-omitted"u8.ToArray(), token);
            await operations.Copy([omittedModeItem], metadataFolder, Approve)!;
            if (!operations.CanUndo || operations.Results is not [{ Reason: "TransferDone" }] ||
                (await files.StatAsync(files.Child(metadataFolder, omittedModeName), token)) is not { Kind: TransferKind.File, Size: 60 })
                throw new InvalidOperationException("A stage with an omitted LSTAT type could not be verified and published.");
            await client.StatAsync("/fixture-undo-listing-stage-mode-unverified"u8.ToArray(), token);
            await operations.Copy([omittedModeItem with { Name = "unverified-stage-type.bin" }], metadataFolder, Approve)!;
            if (await files.StatAsync(files.Child(metadataFolder, "unverified-stage-type.bin"), token) is not null ||
                !operations.Results.Any(entry => entry.Reason == "SftpSourceChanged"))
                throw new InvalidOperationException("The stage was published without verifying the path type.");

            await client.StatAsync("/fixture-undo-listing-published-mode-omitted"u8.ToArray(), token);
            TransferPath omittedCopy = files.Child(metadataFolder, "omitted-type-copy.bin");
            await operations.Copy([omittedModeItem with { Name = "omitted-type-copy.bin" }], metadataFolder, Approve)!;
            if (!operations.CanUndo || (await files.StatAsync(omittedCopy, token))?.Kind != TransferKind.Unknown ||
                await operations.Undo(Approve)! != "TransferFinished" || await files.StatAsync(omittedCopy, token) is not null)
                throw new InvalidOperationException("Undo could not remove a verified copy with a type supplied by its parent listing.");
            await operations.Move([omittedModeItem with { Name = "omitted-type-move.bin" }], metadataFolder, Approve)!;
            if (File.Exists(omittedModePath) || !operations.Results.Any(entry => entry.Reason == "TransferMoved"))
                throw new InvalidOperationException("Move retained the source despite the published file's verified type.");
            if (!operations.CanUndo || await operations.Undo(Approve)! != "TransferFinished" || !File.Exists(omittedModePath) ||
                await files.StatAsync(files.Child(metadataFolder, "omitted-type-move.bin"), token) is not null)
                throw new InvalidOperationException("Undo could not restore a moved file whose type was supplied by its parent listing.");
            TransferItem omittedSource = (await files.ListAsync(metadataFolder, token)).Single(item => item.Name == omittedModeName);
            var sparseDownload = new TransferPath(Directory.CreateDirectory(Path.Combine(root, "listed-type-download")).FullName);
            await operations.Copy([omittedSource], sparseDownload, Approve)!;
            if (!File.Exists(Path.Combine(sparseDownload.Local!, omittedModeName)) ||
                !operations.Results.Any(entry => entry.Reason == "TransferDone"))
                throw new InvalidOperationException("Download did not accept a source type supplied by its parent listing.");

            await client.StatAsync("/fixture-undo-listing-readback-fstat-failure"u8.ToArray(), token);
            await operations.Copy([omittedModeItem with { Name = "readback-failure.bin", Attributes = (await files.StatAsync(omittedModeItem.Path, token))! }], metadataFolder, Approve)!;
            if (operations.Results is not [{ Reason: "TransferDone" }] ||
                (await files.StatAsync(files.Child(metadataFolder, "readback-failure.bin"), token))?.Size != 60)
                throw new InvalidOperationException("A generic FSTAT failure did not fall back to the known listing time.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            foreach (string mode in new[] { "delete-before-remove-size", "delete-before-remove-time" })
            {
                string name = mode + ".bin";
                TransferItem selected = omittedModeItem with { Name = name, Attributes = (await files.StatAsync(omittedModeItem.Path, token))! };
                await operations.Copy([selected], metadataFolder, Approve)!;
                TransferItem remote = (await files.ListAsync(metadataFolder, token)).Single(item => item.Name == name);
                await client.StatAsync(System.Text.Encoding.ASCII.GetBytes($"/fixture-undo-listing-{mode}"), token);
                await operations.Delete(metadataFolder, [remote], Approve)!;
                if (!operations.Results.Any(entry => entry.Reason == "SftpSourceChanged") || await files.StatAsync(remote.Path, token) is null)
                    throw new InvalidOperationException("Permanent deletion failed to recheck known attributes at REMOVE.");
                await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            }

            TransferPath emptyCopy = files.Child(metadataFolder, "empty-copy");
            TransferPath emptyDelete = files.Child(metadataFolder, "empty-delete");
            await files.CreateAsync(emptyCopy, token);
            await files.CreateAsync(emptyDelete, token);
            TransferItem[] emptyFolders = (await files.ListAsync(metadataFolder, token))
                .Where(item => item.Name is "empty-copy" or "empty-delete").ToArray();
            TransferItem copyFolder = emptyFolders.Single(item => item.Path.SamePath(emptyCopy));
            TransferItem deleteFolder = emptyFolders.Single(item => item.Path.SamePath(emptyDelete));
            await client.StatAsync("/fixture-undo-listing-directory-mode-omitted"u8.ToArray(), token);
            await operations.Copy([copyFolder], sparseDownload, Approve)!;
            if (!Directory.Exists(Path.Combine(sparseDownload.Local!, copyFolder.Name!)) ||
                !operations.Results.Any(entry => entry.Reason == "TransferDone"))
                throw new InvalidOperationException("A remote directory with a listed-only type could not be enumerated and copied.");
            await operations.Delete(metadataFolder, [copyFolder], Approve)!;
            if (await files.StatAsync(emptyCopy, token) is not null ||
                !operations.Results.Any(entry => entry.Reason == "TransferDeleted"))
                throw new InvalidOperationException("A confirmed empty directory with a listed-only type could not be deleted.");
            await client.StatAsync("/fixture-undo-listing-delete-before-rmdir-time"u8.ToArray(), token);
            await operations.Delete(metadataFolder, [deleteFolder], Approve)!;
            if (!operations.Results.Any(entry => entry.Reason == "SftpSourceChanged") || await files.StatAsync(emptyDelete, token) is null)
                throw new InvalidOperationException("Permanent deletion failed to recheck an empty directory's time at RMDIR.");

            await client.StatAsync("/fixture-undo-listing-move-before-rmdir-time"u8.ToArray(), token);
            await operations.Move([deleteFolder], sparseDownload, Approve)!;
            if (!Directory.Exists(Path.Combine(sparseDownload.Local!, deleteFolder.Name!)) ||
                !operations.Results.Any(entry => entry.Reason == "SftpSourceChanged") ||
                !operations.Results.Any(entry => entry.Reason == "TransferMoveSourceRetained") ||
                await files.StatAsync(emptyDelete, token) is null)
                throw new InvalidOperationException("Move removed an empty directory that changed at the final LSTAT.");

            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);
            await operations.Delete(metadataFolder, [deleteFolder], Approve)!;
            TransferItem undoFolder = (await files.ListAsync(sparseDownload, token)).Single(item => item.Name == deleteFolder.Name);
            await operations.Copy([undoFolder], metadataFolder, Approve)!;
            if (!operations.CanUndo) throw new InvalidOperationException("The empty directory copy did not create an Undo entry.");
            await client.StatAsync("/fixture-undo-listing-undo-before-rmdir-time"u8.ToArray(), token);
            if (await operations.Undo(Approve)! != "SftpSourceChanged" || await files.StatAsync(emptyDelete, token) is null)
                throw new InvalidOperationException("Undo removed an empty directory that changed at the final LSTAT.");

            await client.StatAsync("/fixture-undo-listing-link-before-remove-time"u8.ToArray(), token);
            var link = new TransferItem(files.Child(metadataFolder, "link-delete"), "link-delete", "link-delete",
                new(TransferKind.Link, 0, DateTimeOffset.FromUnixTimeSeconds(901)));
            await operations.Delete(metadataFolder, [link], Approve)!;
            if (!operations.Results.Any(entry => entry.Reason == "SftpSourceChanged") ||
                (await files.StatAsync(link.Path, token))?.Kind != TransferKind.Link)
                throw new InvalidOperationException("Permanent deletion lost the link timestamp observed just before REMOVE.");

            await client.StatAsync("/fixture-undo-listing-directory-mode-omitted"u8.ToArray(), token);
            const string uploadFolderName = "empty-upload";
            Directory.CreateDirectory(Path.Combine(localDestination, uploadFolderName));
            TransferItem uploadFolder = (await files.ListAsync(local, token)).Single(item => item.Name == uploadFolderName);
            TransferPath uploaded = files.Child(metadataFolder, uploadFolderName);
            await operations.Copy([uploadFolder], metadataFolder, Approve)!;
            if (!operations.CanUndo || await operations.Undo(Approve)! != "TransferFinished" ||
                await files.StatAsync(uploaded, token) is not null)
                throw new InvalidOperationException("A newly uploaded directory with a listed-only type could not be undone.");
            await files.CreateAsync(uploaded, token);
            await operations.Copy([uploadFolder], metadataFolder, Approve)!;
            if (operations.Results is not [{ Reason: "TransferDone" }])
                throw new InvalidOperationException("An existing remote directory with a listed-only type could not be merged.");
            await client.StatAsync("/fixture-undo-listing-normal"u8.ToArray(), token);

            await File.WriteAllBytesAsync(Path.Combine(localDestination, "short.bin"), original, token);
            TransferPath remoteShort = files.Child(copies, "short.bin");
            byte[] originalHandle = await client.OpenAsync(remoteShort.Remote!, write: true, token);
            await client.WriteAsync(originalHandle, 0, original, token);
            await client.CloseAsync(originalHandle, token);
            if (complete.Attributes.Size is not null || shortFile.Attributes.Size is not null)
                throw new InvalidOperationException("The initial source attributes disclosed the handle-only size.");

            foreach (TransferPath destination in new[] { local, copies })
            {
                var progress = new List<(long Bytes, long? Total)>();
                void Observe(FileOperationUpdate update)
                {
                    if (update is FileOperationUpdate.Progress item) progress.Add((item.Bytes, item.Total));
                }
                operations.Changed += Observe;
                await operations.Copy([complete], destination, Approve)!;
                operations.Changed -= Observe;
                if (operations.Results is not [{ Reason: "TransferDone" }] ||
                    progress.Count == 0 || progress[0].Total is not null ||
                    progress.FirstOrDefault(item => item.Total.HasValue) != (0L, 100L) || progress[^1] != (100L, 100L))
                    throw new InvalidOperationException("A complete copy did not disclose the handle size or track each short read.");
                if (!operations.CanUndo) throw new InvalidOperationException("The completed copy did not record Undo.");
                var skipped = Task.FromResult(new ClipboardEntry[] { new(shortFile, null, "SftpSourceChanged") });
                await operations.Paste(skipped, destination, false, destination.Remote is not null, "copy", Approve, _ => { })!;
                if (!operations.CanUndo || operations.Results is not [{ Reason: "SftpSourceChanged" }])
                    throw new InvalidOperationException("A Paste with no changes discarded Undo.");
                await operations.Copy([shortFile], destination, Approve)!;
                TransferPath unchanged = files.Child(destination, "short.bin");
                TransferAttributes? unchangedAttributes = await files.StatAsync(unchanged, token);
                if (operations.Results is not [{ Reason: "SftpSourceChanged" }] ||
                    unchangedAttributes is null ||
                    !(await files.FingerprintAsync(unchanged, unchangedAttributes, token)).SequenceEqual(SHA256.HashData(original)) ||
                    (await files.ListAsync(destination, token)).Any(item => item.Label.EndsWith(".part", StringComparison.Ordinal)))
                    throw new InvalidOperationException("A prematurely ended copy published its file or left a temporary file.");
            }

            var lateProgress = new List<(long Bytes, long? Total)>();
            void ObserveLate(FileOperationUpdate update)
            {
                if (update is FileOperationUpdate.Progress item) lateProgress.Add((item.Bytes, item.Total));
            }
            operations.Changed += ObserveLate;
            await operations.Copy([items.Single(item => item.Name == "late.bin")], local, Approve)!;
            operations.Changed -= ObserveLate;
            if (operations.Results is not [{ Reason: "TransferDone" }] ||
                lateProgress.Count == 0 || lateProgress[0].Total is not null ||
                lateProgress.FirstOrDefault(item => item.Total.HasValue) != (0L, 100L) || lateProgress[^1] != (100L, 100L))
                throw new InvalidOperationException("A copy did not reuse the size learned at the end of its history read.");

            if (!File.ReadAllBytes(Path.Combine(localDestination, "complete.bin")).SequenceEqual(expected) ||
                !(await files.FingerprintAsync(files.Child(copies, "complete.bin"), complete.Attributes, token)).SequenceEqual(SHA256.HashData(expected)))
                throw new InvalidOperationException("The completed copies had different bytes.");

            foreach (string name in new[] { "complete", "late", "unknown" })
            {
                TransferItem file = items.Single(item => item.Name == name + ".bin");
                var hash = await TransferSnapshot.CaptureAsync(files, file.Path, file.Attributes, token);
                if (hash.Fingerprint is null || !hash.Fingerprint.SequenceEqual(SHA256.HashData(expected)))
                    throw new InvalidOperationException($"The history hash did not read the complete {name} file.");
            }
            foreach (string name in new[] { "short", "late-short", "extra", "conflict" })
            {
                TransferItem file = items.Single(item => item.Name == name + ".bin");
                try
                {
                    await TransferSnapshot.CaptureAsync(files, file.Path, file.Attributes, token);
                    throw new InvalidOperationException($"The history hash accepted the invalid size of the {name} file.");
                }
                catch (SftpException error) when (error.Failure == SftpFailure.SourceChanged) { }
            }
            if ((await client.StatAsync("/fixture-complete-read-eofs"u8.ToArray(), token))?.Size != 5)
                throw new InvalidOperationException("A complete read skipped explicit EOF.");

            TransferPath source = await files.ResolveAsync(false, localSource, null, token);
            TransferPath refused = await files.ResolveAsync(true, "refuse-create", home, token);
            await operations.Copy(await files.ListAsync(source, token), refused, Approve)!;
            if (operations.Results is not [{ Reason: "SftpPermission" }] || operations.UnresolvedForClose().Length != 0)
                throw new InvalidOperationException("An explicit OPEN refusal became an unresolved creation.");

            TransferPath lostCleanup = await files.ResolveAsync(true, "lost-cleanup", home, token);
            string cleanupStatus = await operations.Copy(await files.ListAsync(source, token), lostCleanup, Approve)!;
            if (cleanupStatus != "SftpUnknownOutcome" || operations.Results is not
                [{ Reason: "SftpPermission", Path: "/home/lost-cleanup/report.csv" }, { Reason: "TransferTemporaryRemains", Path: var temporary }] ||
                !temporary.StartsWith("/home/lost-cleanup/.tabtty-", StringComparison.Ordinal) || operations.CanRetry)
                throw new InvalidOperationException("An unresolved cleanup hid the explicit write refusal.");
        }

        await CheckLostReplyAsync("lost-create", "TransferTemporaryCreationUnknown");
        await CheckLostReplyAsync("lost-rename", "SftpUnknownOutcome");
        await CheckBrowseReopenAsync();
        await CheckDelayedProgressAsync();

        using var inspection = await session.OpenFileTransferAsync(token);
        if (await inspection.StatAsync("/home/lost-create/report.csv"u8.ToArray(), token) is not null ||
            (await inspection.ListAsync("/home/lost-create"u8.ToArray(), token)).Length != 1 ||
            await inspection.StatAsync("/home/lost-rename/report.csv"u8.ToArray(), token) is null ||
            (await inspection.StatAsync("/fixture-final-renames"u8.ToArray(), token))?.Size != 1)
            throw new InvalidOperationException("An unresolved creation was cleaned up or mistaken for a final commit.");

        async Task CheckDelayedProgressAsync()
        {
            var window = new FileTransferWindow(session, new FileOperationOwnership());
            using var limit = CancellationTokenSource.CreateLinkedTokenSource(token);
            limit.CancelAfter(TimeSpan.FromSeconds(2));
            try
            {
                const BindingFlags members = BindingFlags.Instance | BindingFlags.NonPublic;
                var report = typeof(FileTransferWindow).GetMethod("OperationChanged", members)!;
                var status = (TextBlock)typeof(FileTransferWindow).GetField("status", members)!.GetValue(window)!;
                const string path = "slow.txt";
                report.Invoke(window, [new FileOperationUpdate.Progress(path, 0, null)]);
                report.Invoke(window, [new FileOperationUpdate.Progress(path, 100, null)]);
                var culture = System.Globalization.CultureInfo.CurrentCulture;
                string expectedStatus = string.Format(culture, App.Text("TransferProgressUnknownTotal"), path, 100.ToString("N0", culture));
                while (status.Text != expectedStatus) await Task.Delay(10, limit.Token);
            }
            finally { window.Close(); }
        }

        async Task CheckBrowseReopenAsync()
        {
            var owner = new FileOperationOwnership();
            var window = new FileTransferWindow(session, owner) { ShowActivated = false, ShowInTaskbar = false };
            var provider = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            const BindingFlags fields = BindingFlags.Instance | BindingFlags.NonPublic;
            int nextProbe = 0;
            window.Show();
            window.UpdateLayout();
            try
            {
                TextBox path = TransferPathEditors(window).Last();
                Button refresh = FindControls<Button>(window).Last(button => Equals(button.Content, App.Text("TransferRefresh")));
                Button parent = FindControls<Button>(window).Last(button => Equals(button.Content, App.Text("TransferParent")));
                var list = FindControls<ListView>(window).Last();
                while (!list.IsEnabled) await Task.Delay(10, token);
                await HoldChannelCloseAsync();
                refresh.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                Task reopen = CurrentReopen();
                if (reopen.IsCompleted) throw new InvalidOperationException("The peer did not defer channel retirement.");
                path.Text = "/home/copies";
                try
                {
                    await reopen.WaitAsync(TimeSpan.FromSeconds(1), token);
                    throw new InvalidOperationException("The cancelled listing opened a replacement SFTP channel.");
                }
                catch (OperationCanceledException) when (reopen.IsCanceled) { }
                await CheckPeerOpensAsync("release-close", 0);
                await CheckPeerOpensAsync("count-opens", 0);

                owner.Track(provider.Task);
                Enter(path, "/home/copies");
                while (!list.IsEnabled || list.Items.Count != 2) await Task.Delay(10, token);
                await CheckPeerOpensAsync("count-opens", 1);
                if (!owner.IsBusy || owner.TryEnter())
                    throw new InvalidOperationException("Browsing did not preserve the pending file-operation restriction.");

                await HoldChannelCloseAsync();
                path.Text = "/home";
                var previousRows = list.ItemsSource;
                refresh.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                Task pendingNavigation = CurrentReopen();
                Enter(path, "/home");
                if (pendingNavigation.IsCompleted || !ReferenceEquals(CurrentReopen(), pendingNavigation))
                    throw new InvalidOperationException("Enter replaced the pending channel deadline.");
                await CheckPeerOpensAsync("release-close", 0);
                await pendingNavigation.WaitAsync(token);
                while (ReferenceEquals(list.ItemsSource, previousRows)) await Task.Delay(10, token);
                if (!list.IsEnabled || list.Items.Count <= 2 || path.Text != "/home")
                    throw new InvalidOperationException("Enter did not navigate to the requested path.");
                await CheckPeerOpensAsync("count-opens", 1);

                foreach (bool enter in new[] { true, false })
                {
                    Enter(path, "/home/copies");
                    while (!list.IsEnabled || list.Items.Count != 2) await Task.Delay(10, token);
                    await HoldChannelCloseAsync();
                    previousRows = list.ItemsSource;
                    parent.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                    Task pendingParent = CurrentReopen();
                    if (enter) Enter(path, "/home/copies");
                    else refresh.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                    if (pendingParent.IsCompleted || !ReferenceEquals(CurrentReopen(), pendingParent))
                        throw new InvalidOperationException("An explicit browse request replaced the pending channel deadline.");
                    await CheckPeerOpensAsync("release-close", 0);
                    await pendingParent.WaitAsync(token);
                    while (ReferenceEquals(list.ItemsSource, previousRows)) await Task.Delay(10, token);
                    if (!list.IsEnabled || list.Items.Count != 2 || path.Text != "/home/copies")
                        throw new InvalidOperationException("An older parent request overrode the latest explicit browse request.");
                    await CheckPeerOpensAsync("count-opens", 1);
                }

                await HoldChannelCloseAsync();
                refresh.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                Task originalDeadline = CurrentReopen();
                refresh.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                if (!ReferenceEquals(CurrentReopen(), originalDeadline))
                    throw new InvalidOperationException("Repeated Refresh restarted the pending channel deadline.");
                try
                {
                    await originalDeadline.WaitAsync(token);
                    throw new InvalidOperationException("The unreleased channel unexpectedly reopened.");
                }
                catch (SftpException error) when (error.Failure == SftpFailure.Timeout) { }
                await CheckPeerOpensAsync("release-close", 0);
                await CheckPeerOpensAsync("count-opens", 0);

                async Task HoldChannelCloseAsync()
                {
                    var old = (SftpClient)typeof(FileTransferWindow).GetField("client", fields)!.GetValue(window)!;
                    await old.StatAsync("/fixture-delay-close"u8.ToArray(), token);
                    old.Dispose();
                }

                Task CurrentReopen() => (Task)typeof(FileTransferWindow).GetField("reopenChannel", fields)!.GetValue(window)!;

                async Task CheckPeerOpensAsync(string action, int count)
                {
                    string probe = (++nextProbe).ToString(System.Globalization.CultureInfo.InvariantCulture);
                    string prefix = $"opens-{probe}: ";
                    await session.DeliverInputAsync(new(TerminalInputKind.Text, $"{action} {probe}"), token);
                    while (await session.ReadOutputAsync(token) is { } rows)
                    {
                        string? match = rows.Select(row => row.Trim()).FirstOrDefault(row => row.StartsWith(prefix, StringComparison.Ordinal));
                        if (match is null) continue;
                        if (match != prefix + count)
                            throw new InvalidOperationException($"Expected {count} new SFTP channel requests from the peer, got {match}.");
                        return;
                    }
                    throw new InvalidOperationException("The peer did not report its SFTP channel requests.");
                }
            }
            finally
            {
                provider.TrySetResult();
                await WaitForRetirement(owner);
                window.Close();
            }
        }

        async Task CheckLostReplyAsync(string folder, string reason)
        {
            var owner = new FileOperationOwnership();
            var window = new FileTransferWindow(session, owner) { ShowActivated = false, ShowInTaskbar = false };
            window.Show();
            window.UpdateLayout();
            var editors = TransferPathEditors(window).ToArray();
            var lists = FindControls<ListView>(window).ToArray();
            var upload = FindControls<Button>(window).Single(button => AutomationProperties.GetName(button) == App.Text("TransferUpload"));
            var refresh = FindControls<Button>(window).Where(button => Equals(button.Content, App.Text("TransferRefresh"))).ToArray();
            var create = FindControls<Button>(window).Where(button => Equals(button.Content, App.Text("TransferNewFolder"))).ToArray();
            string remotePath = "/home/" + folder;
            while (!create[1].IsEnabled) await Task.Delay(10, token);
            Enter(editors[0], localSource);
            Enter(editors[1], remotePath);
            while (!lists[0].IsEnabled || lists[0].Items.Count != 1 || !lists[1].IsEnabled) await Task.Delay(10, token);
            lists[0].SelectedIndex = 0;
            upload.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            var resultList = FindControls<ListBox>(window).Single(list => AutomationProperties.GetName(list) == App.Text("TransferResults"));
            while (!owner.NeedsRefresh || owner.IsBusy || !lists[0].IsEnabled) await Task.Delay(10, token);
            var rows = resultList.Items.OfType<FileOperationUpdate.Entry>().ToArray();
            string final = remotePath + "/report.csv";
            string temporary = reason == "TransferTemporaryCreationUnknown" ? rows.Single().TemporaryPath! : rows[0].Path;
            if (!temporary.StartsWith(remotePath + "/.tabtty-", StringComparison.Ordinal) || !temporary.EndsWith(".part", StringComparison.Ordinal) ||
                (reason == "TransferTemporaryCreationUnknown"
                    ? rows is not [{ Reason: "TransferTemporaryCreationUnknown", Path: var intended }] || intended != final
                    : rows is not [{ Reason: "TransferTemporaryRemains" }, { Reason: "SftpUnknownOutcome", Path: var committed }] || committed != final))
                throw new InvalidOperationException("The unresolved operation lost its step or full path.");

            if (reason == "SftpUnknownOutcome")
            {
                lists[0].SelectedIndex = 0;
                object localSelection = lists[0].SelectedItem;
                object localListing = lists[0].ItemsSource;
                string draft = Path.Combine(localSource, "draft");
                editors[0].Text = draft;
                refresh[1].RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
                while (!FindControls<TextBlock>(window).Any(text => text.Text == App.Text("SftpPermission")))
                    await Task.Delay(10, token);
                if (!owner.NeedsRefresh || create[1].IsEnabled)
                    throw new InvalidOperationException("A failed remote listing released mutation admission.");
                Enter(editors[1], remotePath);
                while (!create[1].IsEnabled) await Task.Delay(10, token);
                if (!ReferenceEquals(localListing, lists[0].ItemsSource) || !ReferenceEquals(localSelection, lists[0].SelectedItem) ||
                    editors[0].Text != draft || !rows.SequenceEqual(resultList.Items.OfType<FileOperationUpdate.Entry>()))
                    throw new InvalidOperationException("One-sided recovery replaced the other pane, its draft, selection or retained results.");
            }

            string? report = null;
            var acknowledge = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(50) };
            acknowledge.Tick += (_, _) =>
            {
                Window? dialog = window.OwnedWindows.Cast<Window>().FirstOrDefault(item => item.IsVisible);
                if (dialog is null) return;
                string[] fields = FindControls<DialogText>(dialog).Select(text => text.Text).ToArray();
                if (fields.Length < 2) return;
                report = string.Join("\n", fields);
                dialog.Close();
            };
            acknowledge.Start();
            try
            {
                if (!(await window.CloseWithTerminalAsync().WaitAsync(token)).Dismissed || report is null ||
                    !report.Contains($"{App.Text(reason)}  ({1:N0})", StringComparison.Ordinal) ||
                    !report.Contains(final, StringComparison.Ordinal) || !report.Contains(temporary, StringComparison.Ordinal))
                    throw new InvalidOperationException("The close report omitted the unresolved step or path.");
            }
            finally { acknowledge.Stop(); }
        }

        static void Enter(TextBox field, string path)
        {
            field.Text = path;
            field.RaiseEvent(new KeyEventArgs(Keyboard.PrimaryDevice, PresentationSource.FromVisual(field), 0, Key.Enter)
            {
                RoutedEvent = Keyboard.KeyDownEvent
            });
        }
    }
}
