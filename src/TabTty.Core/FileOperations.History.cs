namespace TabTty.Core;

internal sealed partial class FileOperations
{
    private sealed record HistoryEntry(TransferChange[] Changes, bool Move, bool Redo);

    private HistoryEntry? history;
    private TransferRun? activeEffects;
    private DeferredCut? deferredCut;

    private sealed class DeferredCut(Task<ClipboardEntry[]> capture, long generation)
    {
        public Task<ClipboardEntry[]> Capture { get; } = capture;
        public Task<ClipboardEntry[]> Retention { get; set; } = capture;
        public ClipboardEntry[]? VerifiedEntries { get; set; }
        public ClipboardEntry[]? CapacityEntries { get; set; }
        public long ReportGeneration { get; set; } = generation;
        public long ReportedGeneration { get; set; } = -1;
    }

    public bool CanUndo => CanStart && history is { Redo: false };
    public bool CanRedo => CanStart && history is { Redo: true };

    public void ClearHistory() => history = null;

    public Task<string>? Undo(Func<TransferQuestion, ValueTask<TransferChoice>> confirm) => ReplayHistory(false, confirm);
    public Task<string>? Redo(Func<TransferQuestion, ValueTask<TransferChoice>> confirm) => ReplayHistory(true, confirm);

    private Task<string>? ReplayHistory(bool redo, Func<TransferQuestion, ValueTask<TransferChoice>> confirm)
    {
        if (history is not { } entry || entry.Redo != redo) return null;
        var run = new TransferRun(true) { Move = entry.Move, AllowReplacement = false, StopOnFailure = true };
        bool removeCopies = !redo && !entry.Move;
        TransferChange[] actions = !redo && entry.Move ? entry.Changes.Select(change => change.Reverse()).ToArray() : entry.Changes;
        return Start(async token =>
        {
            var observations = new TransferHistoryObservations(files, run.Budget);
            foreach (TransferChange change in actions)
            {
                try { observations.Track(change, removeCopies); }
                catch (SftpException error) when (error.Failure == SftpFailure.Capacity)
                {
                    AddResult(files.Display(change.Source), TransferBatch.ErrorKey(error));
                    throw;
                }
            }
            run.HistoryObservations = observations;
            await CheckHistoryBatchAsync(actions, removeCopies, run, token);
            if (removeCopies)
            {
                await UndoCopyAsync(actions, confirm, run, token);
                return;
            }
            foreach (TransferChange action in actions)
            {
                await CheckAsync(action.Source, action.Before, run, token);
                await CheckAsync(action.Target, null, run, token);
                CheckHistoryObservations(run);
                if (action.Renamed)
                {
                    try
                    {
                        await MoveWithHistoryAsync(new(action.Source, null, files.Display(action.Source), action.Before.Attributes),
                            action.Target, run, token, action.Before);
                    }
                    catch (SftpException error) when (ReferenceEquals(error, observations.Conflict))
                    {
                        AddResult(files.Display(error.ObservedPath!), TransferBatch.ErrorKey(error));
                        throw;
                    }
                }
                else
                    await batch.ReplayAsync(action, run, AddResult, Report, token);
            }
        }, transfer: actions.Any(action => !action.Renamed) && !removeCopies, effects: run, nextHistory: effects =>
            removeCopies ? entry with { Redo = true } : new(redo ? effects.Changes.ToArray() :
                effects.Changes.Select(change => change.Reverse()).ToArray(), entry.Move, Redo: !redo));
    }

    private async Task CheckHistoryBatchAsync(TransferChange[] changes, bool checkCopies, TransferRun run, CancellationToken token)
    {
        var directories = new HashSet<TransferPath>(TransferBatch.TransferPathComparer.Instance);
        var listings = new TransferFileListings(files, changes.SelectMany(change => new[] { change.Source, change.Target }),
            run.ObserveRemoteListing);
        foreach (TransferChange change in changes)
        {
            RegisterParent(change.Source);
            RegisterParent(change.Target);
        }
        foreach (TransferChange change in changes)
        {
            RegisterDirectory(change.Source, change.Before.Attributes);
            if (checkCopies) RegisterDirectory(change.Target, change.After.Attributes);
        }
        foreach (TransferChange change in changes)
        {
            await CheckAsync(change.Source, change.Before, run, token, listings, RegisterDirectory);
            await CheckAsync(change.Target, checkCopies ? change.After : null, run, token, listings, RegisterDirectory);
        }
        CheckHistoryObservations(run);
        if (listings.FindVerificationConflict() is { } conflict)
        {
            var error = new SftpException(conflict.Failure);
            AddResult(files.Display(conflict.Path), TransferBatch.ErrorKey(error));
            throw error;
        }
        foreach (TransferChange change in changes)
        {
            await CheckChildrenAsync(change.Source, change.Before, run, token, RegisterDirectory);
            if (checkCopies) await CheckChildrenAsync(change.Target, change.After, run, token, RegisterDirectory);
        }
        CheckHistoryObservations(run);
        foreach (TransferPath directory in directories) CheckObservedPath(directory);

        void CheckObservedPath(TransferPath path)
        {
            try { run.ThrowIfSourceChanged(path); }
            catch (SftpException error)
            {
                AddResult(files.Display(error.ObservedPath ?? path), TransferBatch.ErrorKey(error));
                throw;
            }
        }

        void RegisterParent(TransferPath path)
        {
            if (path.Remote is not null && files.Parent(path) is { Remote.Length: > 0 } parent && directories.Add(parent))
                run.TrackRemoteDirectoryChain(files, parent);
        }

        void RegisterDirectory(TransferPath path, TransferAttributes attributes)
        {
            if (run.ObserveVerifiedEntry(files, path, attributes)) directories.Add(path);
        }
    }

    private void CheckHistoryObservations(TransferRun run)
    {
        if (run.HistoryObservations?.Conflict is not { } error) return;
        AddResult(files.Display(error.ObservedPath!), TransferBatch.ErrorKey(error));
        throw error;
    }

    private async Task CheckChildrenAsync(TransferPath path, TransferSnapshot expected, TransferRun run, CancellationToken token,
        Action<TransferPath, TransferAttributes> verifiedPath)
    {
        if (expected.Members is null && expected.Children is null) return;
        await CheckHistoryPathAsync(path, run, async checkingPath =>
        {
            await expected.VerifyChildrenAsync(files, path, token, checkingPath, run.ObserveRemoteListing, verifiedPath);
            return null;
        });
    }

    private Task<TransferAttributes?> CheckAsync(TransferPath path, TransferSnapshot? expected, TransferRun run, CancellationToken token,
        TransferFileListings? listings = null, Action<TransferPath, TransferAttributes>? verifiedPath = null)
    {
        if (expected is not null && listings is null)
            return CheckHistoryPathAsync(path, pathGuard: null,
                async checkingPath => await run.VerifySourceAsync(files, expected, path, token, checkingPath));

        return CheckHistoryPathAsync(path, run, async checkingPath =>
        {
            if (expected is not null)
                return await expected.VerifyAsync(files, path, token, listings: listings, checkingPath: checkingPath,
                    observeListing: run.ObserveRemoteListing, verifiedPath: verifiedPath);
            checkingPath(path);
            if (await files.StatAsync(path, token) is not null) throw new SftpException(SftpFailure.CannotReplace);
            listings?.RecordAbsent(path);
            return null;
        });
    }

    private async Task<TransferAttributes?> CheckHistoryPathAsync(TransferPath path, TransferRun? pathGuard,
        Func<Action<TransferPath>, Task<TransferAttributes?>> check)
    {
        TransferPath checkedPath = path;
        try
        {
            return await check(child =>
            {
                checkedPath = child;
                pathGuard?.ThrowIfSourceChanged(child);
            });
        }
        catch (Exception error) when (TransferBatch.IsFileError(error))
        {
            AddResult(files.Display((error as SftpException)?.ObservedPath ?? checkedPath), TransferBatch.ErrorKey(error));
            throw;
        }
    }

    private async Task UndoCopyAsync(TransferChange[] changes, Func<TransferQuestion, ValueTask<TransferChoice>> confirm,
        TransferRun run, CancellationToken token)
    {
        bool remote = changes[0].Target.Remote is not null;
        if (remote)
        {
            TransferItem[] copies = changes.Select(CopyItem).ToArray();
            if (await AskAsync(new(TransferQuestionKind.Delete, files.Parent(copies[0].Path), Selection: copies, Permanent: true),
                confirm, token) != TransferChoice.Overwrite) throw new OperationCanceledException();
            await CheckHistoryBatchAsync(changes, checkCopies: true, run, token);
        }
        foreach (TransferChange change in changes)
        {
            await CheckAsync(change.Source, change.Before, run, token);
            await CheckAsync(change.Target, change.After, run, token);
            if (!remote)
            {
                CheckHistoryObservations(run);
                try
                {
                    run.ThrowIfSourceChanged(change.Source);
                    run.ThrowIfSourceChanged(change.Target);
                    await files.RecycleAsync(change.Target, token);
                    run.Modified = true;
                    AddResult(files.Display(change.Target), "TransferDeleted");
                    continue;
                }
                catch (IOException error) when (error is not SftpException)
                {
                    if (await AskAsync(new(TransferQuestionKind.PermanentDelete, change.Target, CopyItem(change), Permanent: true),
                        confirm, token) != TransferChoice.Overwrite) throw new OperationCanceledException();
                    await CheckAsync(change.Source, change.Before, run, token);
                    await CheckAsync(change.Target, change.After, run, token);
                }
                catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
                {
                    AddResult(new(files.Display(change.Target), "SftpUnknownOutcome", FileMutation.Delete));
                    throw;
                }
            }
            await RemoveCopyAsync(change, run, token);
        }

        TransferItem CopyItem(TransferChange change) => new(change.Target, null, files.Display(change.Target), change.After.Attributes);
    }

    private async Task RemoveCopyAsync(TransferChange change, TransferRun run, CancellationToken token)
    {
        TransferSnapshot original = change.Before with { Children = null };
        await CheckAsync(change.Source, original, run, token);
        // A parent snapshot is still exact before its children are removed.
        TransferAttributes verified = (await CheckAsync(change.Target, change.After, run, token))!;
        foreach (TransferChange child in change.Children) await RemoveCopyAsync(child, run, token);
        if (change.Children.Length != 0) await CheckAsync(change.Source, original, run, token);
        if (verified.Kind == TransferKind.Directory)
            verified = change.Children.Length == 0
                ? verified with { Modified = verified.Modified ?? change.After.Attributes.Modified }
                : verified.AfterRemovingChildren();
        try
        {
            if (verified.Kind == TransferKind.Directory &&
                (await run.ListObservedAsync(files, change.Target, token, observeDirectoryAttributes: true)).Length != 0)
                throw new SftpException(SftpFailure.SourceChanged);
            CheckRemovalPaths();
            verified = verified with { Modified = run.HistoryObservations?.ObservedModified(change.Target) ?? verified.Modified };
            await files.DeleteMovedSourceAsync(change.Target, verified, token,
                contentVerified: change.After.Fingerprint is not null, (parent, rows) =>
                {
                    run.ObserveRemoteListing(parent, rows);
                    CheckRemovalPaths();
                }, attributes => run.ObserveHistoryMutationAttributes(change.Target, attributes));
        }
        catch (Exception error) when (TransferBatch.IsFileError(error))
        {
            AddResult(error is SftpException { Failure: SftpFailure.UnknownOutcome }
                ? new(files.Display(change.Target), "SftpUnknownOutcome", FileMutation.Delete)
                : new(files.Display((error as SftpException)?.ObservedPath ?? change.Target), TransferBatch.ErrorKey(error)));
            throw;
        }
        run.Modified = true;
        run.RecordConfirmedRemoval(files, change.Target);
        AddResult(files.Display(change.Target), "TransferDeleted");

        void CheckRemovalPaths()
        {
            run.ThrowIfHistoryChanged();
            run.ThrowIfSourceChanged(change.Source);
            run.ThrowIfSourceChanged(change.Target);
        }
    }

    private async Task<Exception?> MoveWithHistoryAsync(TransferItem item, TransferPath target, TransferRun run, CancellationToken token,
        TransferSnapshot? snapshot = null)
    {
        if (run.DescribesChanges && snapshot is null)
        {
            try
            {
                snapshot = await run.CaptureSourceAsync(files, item.Path, item.Attributes, token);
            }
            catch (Exception error) when (TransferBatch.IsLocalPathMissing(error))
            { throw new SftpException(SftpFailure.Missing, error); }
            catch (Exception error) when (!run.StopOnFailure && TransferBatch.IsFileError(error) &&
                !TransferBatch.FileDisappearedOrChanged(error))
            {
                run.DisableHistory();
            }
        }
        if (snapshot is not null)
            item = item with { Attributes = await run.VerifySourceAsync(files, snapshot, item.Path, token) };
        if (files.Parent(target) is { } parent) run.ThrowIfDestinationChanged(parent);
        try { await RenameItemAsync(item, target, token); }
        catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
        {
            run.RecordCutSourceOutcome(item.Path, CutSourceOutcome.Unknown);
            throw;
        }
        run.HistoryObservations?.RecordRenamed(item.Path, target);
        run.RecordCutSourceMoved(item.Path);
        if (item.Path.Remote is not null)
            run.ForgetRemoteListingEntry(item.Path, files.Parent(item.Path));
        if (snapshot is null) return null;
        try
        {
            if (run.StopOnFailure) await CheckAsync(target, snapshot, run, token);
            else await run.VerifySourceAsync(files, snapshot, target, token);
        }
        catch (Exception error) when (!run.StopOnFailure &&
            (error is OperationCanceledException || TransferBatch.IsFileError(error)))
        {
            // The rename succeeded. Any error here belongs to history verification.
            run.DisableHistory();
            return error is OperationCanceledException || TransferBatch.StopsTraversal(error) ? error : null;
        }
        run.Changes.Add(new(item.Path, target, snapshot, snapshot, [], Renamed: true));
        return null;
    }

    public async Task<ClipboardEntry[]> CaptureClipboardAsync(TransferItem[] items, CancellationToken token)
    {
        var budget = new TransferSnapshotBudget();
        var observations = new TransferRun(false);
        var captured = new List<ClipboardEntry>(items.Length);
        var selection = TransferSnapshot.MergeSelectedItems(items, (item, error) =>
        {
            observations.RecordSourceFailure(item.Path, error);
            captured.Add(new(item, null, TransferBatch.ErrorKey(error)));
        });
        foreach (TransferItem item in selection.Values)
        {
            token.ThrowIfCancellationRequested();
            try
            {
                TransferSnapshot snapshot = await observations.CheckSourceAsync(item.Path, () =>
                    TransferSnapshot.CaptureTreeAsync(files, item.Path, token, budget,
                        allowUnsupportedChildren: true, listed: item.Attributes));
                if (TransferAttributes.Changed(item.Attributes, snapshot.Attributes)) throw new SftpException(SftpFailure.SourceChanged);
                captured.Add(new(item, snapshot));
            }
            catch (Exception error) when (TransferBatch.IsFileError(error)) { captured.Add(new(item, null, TransferBatch.ErrorKey(error))); }
        }
        return captured.Select(entry => entry.Snapshot is not null && observations.GetSourceChange(entry.Item.Path) != PathChange.None
            ? entry with { Snapshot = null, Error = "SftpSourceChanged" } : entry).ToArray();
    }

    public Task<string>? Paste(Task<ClipboardEntry[]> capture, TransferPath target, bool cut, bool sameSide, string copySuffix,
        Func<TransferQuestion, ValueTask<TransferChoice>> confirm, Action<ClipboardEntry[]> retainCut)
    {
        var run = new TransferRun(files.SupportsHistory)
        {
            Move = cut,
            AllowReplacement = !cut || !sameSide,
            DuplicateSuffix = sameSide && !cut ? copySuffix : null,
        };
        return Start(async token =>
        {
            long generation = resultGeneration;
            DeferredCut? previous = cut && ReferenceEquals(deferredCut?.Capture, capture) ? deferredCut : null;
            Task<ClipboardEntry[]> pending = previous?.Retention ?? capture;
            if (previous is null) deferredCut = null;
            ClipboardEntry[]? entries = null;
            TransferPath? destination = null;
            var accepted = new List<TransferItem>();
            HashSet<TransferPath>? rejectedByName = null;
            var names = new Dictionary<TransferItem, string>();
            var expected = new Dictionary<string, TransferSnapshot>(StringComparer.Ordinal);
            HashSet<TransferPath>? duplicateSourceDirectories = null;
            HashSet<string>? usedNames = null;
            SftpException? duplicateInventoryCapacity = null;
            int entryIndex = 0;
            bool collectingItems = true;
            bool processingItems = false;
            Exception? interruption = null;
            try
            {
                entries = await pending.WaitAsync(token);
                run.TrackClipboardSources(files, entries, cut);
                foreach (ClipboardEntry entry in entries)
                    if (entry.Snapshot is { Attributes: var attributes })
                        run.TrackRemoteDirectoryCandidate(files, entry.Item.Path, attributes);
                run.TrackRemoteDirectoryChain(files, target);
                try { destination = await run.ResolveDirectoryAsync(files, target, token); }
                catch (SftpException error) when (error.ObservedPath is not null)
                {
                    run.ThrowIfDestinationChanged(target);
                    throw;
                }
                if (target.Remote is not null)
                    run.DestinationAlias = (target, destination);
                run.TrackRemoteDirectoryChain(files, destination);
                for (; entryIndex < entries.Length; entryIndex++)
                {
                    ClipboardEntry entry = entries[entryIndex];
                    token.ThrowIfCancellationRequested();
                    try
                    {
                        if (entry.Snapshot is null)
                        {
                            AddResult(entry.Item.Label, entry.Error ?? "SftpSourceChanged");
                            continue;
                        }
                        await run.VerifySourceAsync(files, entry.Snapshot, entry.Item.Path, token);
                        TransferItem item = entry.Item with { Attributes = entry.Snapshot.Attributes };
                        if (item.Name is null) throw new SftpException(SftpFailure.InvalidName);
                        if (sameSide && item.Attributes.Kind == TransferKind.Directory &&
                            await IsDirectoryWithinAsync(item.Path, destination, run, token))
                            throw new SftpException(SftpFailure.InvalidName);
                        if (sameSide && files.Parent(item.Path) is { } sourceDirectory &&
                            await IsSameDirectoryAsync(sourceDirectory, destination, run, token))
                        {
                            if (cut)
                            {
                                AddResult(item.Label, "TransferSkipped");
                                continue;
                            }
                            (duplicateSourceDirectories ??= new(TransferBatch.TransferPathComparer.Instance)).Add(sourceDirectory);
                            if (duplicateInventoryCapacity is not null)
                            {
                                ReportDuplicateFailure(duplicateInventoryCapacity);
                                continue;
                            }
                            try
                            {
                                usedNames ??= await batch.ReadDuplicateNamesAsync(destination, run, token);
                                names.Add(item, await batch.FindDuplicateNameAsync(item, destination, copySuffix, usedNames, run, token));
                            }
                            catch (Exception error) when (TransferBatch.IsFileError(error))
                            {
                                if (usedNames is null && error is SftpException { Failure: SftpFailure.Capacity } capacity)
                                    duplicateInventoryCapacity = capacity;
                                if (run.ChangedDestinationDirectory(destination) is not null)
                                {
                                    ReportDuplicateFailure(new SftpException(SftpFailure.DestinationChanged));
                                    entryIndex++;
                                    run.ThrowIfDestinationChanged(destination);
                                }
                                ReportDuplicateFailure(error);
                                if (StopAfter(error)) break;
                                continue;
                            }

                            void ReportDuplicateFailure(Exception error) =>
                                batch.ReportDuplicateNameFailure(item, destination, entry.Snapshot, copySuffix, run, AddResult, error);
                        }
                        expected.Add(TransferSnapshot.NameOf(item.Path), entry.Snapshot);
                        accepted.Add(item);
                    }
                    catch (Exception error) when (TransferBatch.IsFileError(error) &&
                        error is not SftpException { Failure: SftpFailure.DestinationChanged })
                    {
                        if (!TransferBatch.StopsTraversal(error))
                            run.ThrowIfDestinationChanged(destination);
                        AddResult(entry.Item.Label, TransferBatch.ErrorKey(error));
                        if (StopAfter(error)) break;
                    }
                }
                if (interruption is not null)
                    System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(interruption);
                run.ThrowIfDestinationChanged(destination);
                collectingItems = false;

                accepted.RemoveAll(item =>
                {
                    if (cut ? run.GetCutSourceOutcome(item.Path) != CutSourceOutcome.Invalidated :
                        run.GetSourceChange(item.Path) is not (PathChange.Missing or PathChange.Replaced)) return false;
                    AddResult(item.Label, "SftpSourceChanged");
                    expected.Remove(TransferSnapshot.NameOf(item.Path));
                    return true;
                });
                if (cut && accepted.Count != 0)
                {
                    var destinations = accepted.ToDictionary(item => item.Path, item => names.GetValueOrDefault(item) ?? item.Name,
                        TransferBatch.TransferPathComparer.Instance);
                    rejectedByName = new(TransferBatch.TransferPathComparer.Instance);
                    await FindDestinationCollisionsAsync(entries.Select(entry =>
                        (entry.Item, destinations.GetValueOrDefault(entry.Item.Path) ?? entry.Item.Name,
                            destinations.ContainsKey(entry.Item.Path))), destination, run, token, rejectedByName);
                    accepted.RemoveAll(item =>
                    {
                        if (!rejectedByName.Contains(item.Path)) return false;
                        expected.Remove(TransferSnapshot.NameOf(item.Path));
                        return true;
                    });
                }
                if (accepted.Count == 0 && run.RetryItems.Count == 0) return;
                bool rename = false;
                while (cut && sameSide && accepted.Count != 0 && !expected.Values.Any(snapshot => snapshot.HasUnsupportedEntries))
                {
                    bool Blocked(TransferPath path) => run.GetSourceChange(path) is PathChange.Missing or PathChange.Replaced;
                    try
                    {
                        rename = await CanRenameAsync(accepted[0].Path, destination, run, token);
                        break;
                    }
                    catch (Exception error) when (TransferBatch.IsFileError(error) &&
                        (run.ChangedDestinationDirectory(destination) is not null || Blocked(accepted[0].Path) ||
                         TransferBatch.IsAccessDenied(error)))
                    {
                        run.Failed = true;
                        run.ThrowIfDestinationChanged(destination);
                        TransferPath checkedSource = accepted[0].Path;
                        accepted.RemoveAll(item =>
                        {
                            if (!Blocked(item.Path) && !item.Path.SamePath(checkedSource)) return false;
                            AddResult(item.Label, TransferBatch.ErrorKey(error));
                            expected.Remove(TransferSnapshot.NameOf(item.Path));
                            return true;
                        });
                    }
                }
                if (accepted.Count == 0 && run.RetryItems.Count == 0) return;
                processingItems = true;
                if (rename)
                    await MoveWithinAsync(accepted, destination, run, token, expected,
                        item => RunTransferAsync([item], destination, confirm, run, token, expected: expected));
                else
                {
                    var included = accepted.Select(item => item.Path).ToHashSet(TransferBatch.TransferPathComparer.Instance);
                    included.UnionWith(run.RetryItems.Select(item => item.Plan.Source.Path));
                    await RunTransferAsync(accepted.ToArray(), destination, confirm, run, token, names, expected,
                        entries.Where(entry => !included.Contains(entry.Item.Path)).Select(entry => entry.Item));
                }
            }
            catch (SftpException error) when (error is { Failure: SftpFailure.DestinationChanged, ObservedPath: { } observed })
            {
                run.Failed = true;
                AddResult(files.Display(observed), TransferBatch.ErrorKey(error));
                if (cut && sameSide && entries is not null)
                    ReportPendingCutItems(entries);
                else if (!cut && sameSide && collectingItems && entries is not null)
                {
                    TransferPath duplicateTarget = destination ?? target;
                    foreach (TransferItem item in accepted)
                        ReportUnfinished(item, expected[TransferSnapshot.NameOf(item.Path)], duplicateTarget);
                    for (int index = entryIndex; index < entries.Length; index++)
                    {
                        ClipboardEntry remaining = entries[index];
                        if (remaining.Snapshot is { } saved)
                            ReportUnfinished(remaining.Item with { Attributes = saved.Attributes }, saved, duplicateTarget);
                        else
                            AddResult(remaining.Item.Label, remaining.Error ?? "SftpSourceChanged");
                    }
                    batch.RetainInterruptedDuplicateReservations(duplicateTarget, entries, names, run, AddResult);
                }
            }
            catch (Exception error) when (cut && entries is not null && !processingItems &&
                (error is OperationCanceledException || TransferBatch.StopsTraversal(error)))
            {
                ReportPendingCutItems(entries);
                throw;
            }
            catch (Exception error) when (!cut && entries is not null &&
                (error is OperationCanceledException || TransferBatch.StopsTraversal(error)))
            {
                if (collectingItems)
                {
                    foreach (TransferItem item in accepted) AddResult(item.Label, "TransferUnfinished");
                    for (int index = entryIndex; index < entries.Length; index++)
                        AddResult(entries[index].Item.Label, "TransferUnfinished");
                }
                if (destination is not null) batch.RetainInterruptedDuplicateReservations(destination, entries, names, run, AddResult);
                throw;
            }
            finally
            {
                if (cut && !lifetime.IsCancellationRequested)
                {
                    if (entries is not null) await RetainVerifiedCutAsync(entries);
                    else if (token.IsCancellationRequested)
                    {
                        if (previous is null)
                        {
                            var waiting = new DeferredCut(capture, generation);
                            deferredCut = waiting;
                            waiting.Retention = RetainCutAfterCaptureAsync(waiting);
                        }
                        else
                        {
                            previous.ReportGeneration = generation;
                            ReportDeferredCut(previous);
                        }
                    }
                }
            }

            bool StopAfter(Exception error)
            {
                if (!TransferBatch.StopsTraversal(error)) return false;
                interruption = error;
                entryIndex++;
                return true;
            }

            void ReportPendingCutItems(ClipboardEntry[] selected)
            {
                foreach (TransferItem item in accepted)
                    if (rejectedByName?.Contains(item.Path) != true)
                        AddResult(files.Display(item.Path), "TransferUnfinished");
                if (!collectingItems) return;
                for (int index = entryIndex; index < selected.Length; index++)
                {
                    ClipboardEntry remaining = selected[index];
                    AddResult(files.Display(remaining.Item.Path), remaining.Snapshot is not null
                        ? "TransferUnfinished" : remaining.Error ?? "SftpSourceChanged");
                }
            }

            void ReportUnfinished(TransferItem item, TransferSnapshot snapshot, TransferPath duplicateTarget)
            {
                if (names.ContainsKey(item) || files.Parent(item.Path) is { } parent &&
                    (parent.SamePath(target) || parent.SamePath(duplicateTarget) || duplicateSourceDirectories?.Contains(parent) == true ||
                        parent.LocalObservationKey is { } key && key == duplicateTarget.LocalObservationKey))
                    batch.ReportUnfinishedDuplicate(item, duplicateTarget, snapshot, copySuffix, run, AddResult);
                else
                    AddResult(item.Label, "TransferUnfinished");
            }

            async Task<ClipboardEntry[]> RetainCutAfterCaptureAsync(DeferredCut waiting)
            {
                try
                {
                    ClipboardEntry[] captured = await capture.WaitAsync(lifetime);
                    if (lifetime.IsCancellationRequested) return [];
                    try { run.TrackClipboardSources(files, captured, cut: true); }
                    catch (SftpException error) when (error.Failure == SftpFailure.Capacity)
                    {
                        // No verification I/O has run. Keep the usable snapshots for a later Paste.
                        waiting.CapacityEntries = captured;
                        ClipboardEntry[] remaining = captured;
                        if (captured.Any(entry => entry.Snapshot is null))
                        {
                            remaining = captured.Where(entry => entry.Snapshot is not null).ToArray();
                            retainCut(remaining);
                        }
                        ReportDeferredCut(waiting);
                        return remaining;
                    }
                    return await RetainVerifiedCutAsync(captured, waiting);
                }
                catch (Exception error) when (error is OperationCanceledException || TransferBatch.IsFileError(error)) { return []; }
            }

            void ReportDeferredCut(DeferredCut waiting)
            {
                long latest = waiting.ReportGeneration;
                if (latest == waiting.ReportedGeneration ||
                    latest != resultGeneration || lifetime.IsCancellationRequested) return;
                if (waiting.VerifiedEntries is { } remaining)
                {
                    waiting.ReportedGeneration = latest;
                    ReportRetainedSources(remaining, latest);
                }
                else if (waiting.CapacityEntries is { } capacity)
                {
                    waiting.ReportedGeneration = latest;
                    foreach (ClipboardEntry entry in capacity)
                        AddResult(files.Display(entry.Item.Path), entry.Error ?? "SftpCapacity");
                }
            }

            async Task<ClipboardEntry[]> RetainVerifiedCutAsync(ClipboardEntry[] captured, DeferredCut? waiting = null)
            {
                var verified = new List<ClipboardEntry>();
                foreach (ClipboardEntry entry in captured)
                {
                    if (entry.Snapshot is null || run.GetCutSourceOutcome(entry.Item.Path) != CutSourceOutcome.Pending) continue;
                    try
                    {
                        await run.VerifySourceAsync(files, entry.Snapshot, entry.Item.Path, lifetime);
                        verified.Add(entry);
                    }
                    catch (Exception error) when (TransferBatch.IsFileError(error)) { }
                }
                ClipboardEntry[] remaining = verified.Where(entry => run.GetCutSourceOutcome(entry.Item.Path) == CutSourceOutcome.Pending).ToArray();
                if (lifetime.IsCancellationRequested) return [];
                if (waiting is not null)
                {
                    waiting.VerifiedEntries = remaining;
                    ReportDeferredCut(waiting);
                }
                else
                {
                    if (previous is not null && ReferenceEquals(previous, deferredCut))
                    {
                        previous.VerifiedEntries = remaining;
                        previous.CapacityEntries = null;
                        previous.Retention = Task.FromResult(remaining);
                    }
                    ReportRetainedSources(remaining, generation);
                }
                retainCut(remaining);
                return remaining;
            }

            void ReportRetainedSources(ClipboardEntry[] remaining, long reportGeneration)
            {
                if (lifetime.IsCancellationRequested || reportGeneration != resultGeneration) return;
                foreach (ClipboardEntry entry in remaining)
                    AddResult(files.Display(entry.Item.Path), "TransferMoveSourceRetained");
            }
        }, transfer: true, effects: run);
    }

    private async Task<bool> CanRenameAsync(TransferPath source, TransferPath target, TransferRun run, CancellationToken token)
    {
        if (source.Remote is not null) return true;
        if ((await run.StatSourceAsync(files, files.Parent(source), token))?.LocalIdentity is { } from &&
            (await run.CheckDirectoryAsync(target, () => files.StatAsync(target, token))).LocalIdentity is { } to)
            return from.Volume == to.Volume;
        return string.Equals(Path.GetPathRoot(source.Local), Path.GetPathRoot(target.Local), StringComparison.OrdinalIgnoreCase);
    }

    private async Task<bool> IsSameDirectoryAsync(TransferPath source, TransferPath target, TransferRun run, CancellationToken token)
    {
        run.ThrowIfDestinationChanged(target);
        if (source.Remote is not null)
        {
            TransferPath resolved = await run.ResolveSourceDirectoryAsync(files, source, token);
            run.ThrowIfDestinationChanged(target);
            return resolved.SamePath(target);
        }
        return (await run.StatSourceAsync(files, source, token))?.LocalIdentity is { } identity &&
            (await run.CheckDirectoryAsync(target, () => files.StatAsync(target, token))).LocalIdentity == identity || source.SamePath(target);
    }

    private async Task<bool> IsDirectoryWithinAsync(TransferPath source, TransferPath target, TransferRun run, CancellationToken token)
    {
        if (source.Remote is not null)
        {
            byte[] root = (await run.ResolveSourceDirectoryAsync(files, source, token)).Remote!;
            run.ThrowIfDestinationChanged(target);
            byte[] candidate = target.Remote!;
            return TransferPath.IsRemotePathOrDescendant(candidate, root);
        }
        var identity = (await run.StatSourceAsync(files, source, token))?.LocalIdentity;
        for (TransferPath? path = target; path is not null;)
        {
            if (source.SamePath(path) || identity is not null &&
                (await run.CheckDirectoryAsync(path, () => files.StatAsync(path, token))).LocalIdentity == identity) return true;
            path = path.ParentPath ?? (Path.GetDirectoryName(Path.TrimEndingDirectorySeparator(path.Local!)) is { } parent
                ? new TransferPath(parent) : null);
        }
        return false;
    }

}
