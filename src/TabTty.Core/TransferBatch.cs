using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;

namespace TabTty.Core;

internal enum TransferChoice { Overwrite, Skip, Cancel }

internal sealed class TransferBatch(IFileOperationIo files, Func<string, string, IDisposable>? reserveUnresolved = null)
{
    private const int MaxDepth = 128;
    public async Task RunAsync(TransferItem[] source, TransferPath destination,
        Func<TransferItem, TransferPath, TransferAttributes, ValueTask<TransferChoice>> conflict,
        Func<TransferPath, ValueTask> warn, Action<FileOperationUpdate.Entry> result, Action<string, long, long?> progress,
        TransferRun run, CancellationToken token, IReadOnlyDictionary<TransferItem, string>? names = null,
        IReadOnlyDictionary<string, TransferSnapshot>? expected = null, IEnumerable<TransferItem>? reservedNames = null)
    {
        var discovered = new Dictionary<TransferPath, bool>(TransferPathComparer.Instance);
        var traversal = new Traversal(run, warn) { InitialChildren = discovered };
        Plan[] plan;
        try
        {
            if (reservedNames is not null && (destination.Local is not null || !run.Move))
            {
                try
                {
                    traversal.ClipboardReservations = CaptureClipboardReservations(destination, reservedNames, traversal, token);
                }
                catch (SftpException error) when (error.Failure == SftpFailure.Capacity)
                {
                    ReportClipboardCapacity(destination, run, result);
                    throw;
                }
                AttachClipboardReservations(run, traversal.ClipboardReservations);
            }
            if (source.Length == 0) return;
            plan = await PlanAsync(source, destination, 0, traversal, result, token, names, expected);
            TransferPath? warning = await CheckDestinationsBeforeChangesAsync(plan, traversal, token, result, interrupted: (item, error, retained) =>
            {
                run.Failed = true;
                traversal.MarkChildReported(item.Target);
                ReportFailure(item, traversal, result, error, retained: retained);
            });
            if (warning is not null) await traversal.Warn(warning);
        }
        catch (Exception error) when (error is OperationCanceledException or SftpException { Failure: SftpFailure.Capacity } || StopsTraversal(error))
        {
            ReportDiscovered(discovered, result);
            throw;
        }
        finally { traversal.InitialChildren = null; }
        await RunPlansAsync(plan, traversal, conflict, result, progress, run.Changes, token);
    }

    internal void RetainInterruptedDuplicateReservations(TransferPath destination, ClipboardEntry[] entries,
        IReadOnlyDictionary<TransferItem, string> names, TransferRun run, Action<FileOperationUpdate.Entry> result)
    {
        if (!run.RetryItems.Any(item => NeedsClipboardReservations(item.Plan))) return;
        var retrySources = run.RetryItems.Select(item => item.Plan.Source.Path).ToHashSet(TransferPathComparer.Instance);
        var chosenNames = new Dictionary<TransferPath, string>(TransferPathComparer.Instance);
        foreach (var (item, name) in names) chosenNames.TryAdd(item.Path, name);
        var reserved = entries.Select(entry => entry.Item).Where(item => !retrySources.Contains(item.Path))
            .Select(item => chosenNames.TryGetValue(item.Path, out string? name) ? item with { Name = name } : item);
        // Finish the bounded, path-only reservation even though the provider operation stopped.
        try
        {
            var traversal = new Traversal(run, _ => ValueTask.CompletedTask);
            AttachClipboardReservations(run, CaptureClipboardReservations(destination, reserved, traversal, CancellationToken.None));
        }
        catch (SftpException error) when (error.Failure == SftpFailure.Capacity)
        {
            ReportClipboardCapacity(destination, run, result);
        }
    }

    private ClipboardNameReservations? CaptureClipboardReservations(TransferPath destination, IEnumerable<TransferItem> reservedNames,
        Traversal traversal, CancellationToken token)
    {
        var nameKeys = new HashSet<string>(StringComparer.Ordinal);
        var checkpoint = traversal.Checkpoint;
        foreach (TransferItem item in reservedNames)
        {
            token.ThrowIfCancellationRequested();
            if (item.Name is not { } name) continue;
            try
            {
                TransferPath target = files.Child(destination, name);
                string key = DestinationNameKey(destination, name);
                bool addedLocal = destination.Local is not null && traversal.ReserveLocalName(destination, new(item, target));
                bool addedKey = !traversal.Run.Move && nameKeys.Add(key);
                if (!addedLocal && !addedKey) continue;
                ChargePlan(item.Path, target, traversal);
                if (addedKey && !ReferenceEquals(key, name))
                {
                    traversal.Bytes += key.Length * 2L;
                    CheckPlanningBudget(traversal);
                }
            }
            catch (Exception error) when (IsFileError(error) && error is not SftpException { Failure: SftpFailure.Capacity }) { }
        }
        return nameKeys.Count == 0 ? null : new(nameKeys.ToArray(), traversal.ReservedLocalNames(destination).ToArray(),
            traversal.Entries - checkpoint.Entries, traversal.Bytes - checkpoint.Bytes);
    }

    private static bool NeedsClipboardReservations(Plan plan) =>
        plan.Retry.DuplicateSuffix is not null && plan.Retry.ClipboardReservations is null;

    private static void AttachClipboardReservations(TransferRun run, ClipboardNameReservations? clipboard)
    {
        if (clipboard is null) return;
        for (int index = 0; index < run.RetryItems.Count; index++)
        {
            RetryItem failed = run.RetryItems[index];
            if (!NeedsClipboardReservations(failed.Plan)) continue;
            Plan reserved = failed.Plan with { Retry = failed.Plan.Retry with { ClipboardReservations = clipboard } };
            run.RetryItems[index] = failed with { Plan = reserved };
        }
    }

    private void ReportClipboardCapacity(TransferPath destination, TransferRun run, Action<FileOperationUpdate.Entry> result)
    {
        run.RetryItems.RemoveAll(failed => NeedsClipboardReservations(failed.Plan));
        result(new(files.Display(destination), "SftpCapacity"));
    }

    public async Task RetryAsync(IReadOnlyList<RetryItem> items,
        Func<TransferItem, TransferPath, TransferAttributes, ValueTask<TransferChoice>> conflict,
        Func<TransferPath, ValueTask> warn, Action<FileOperationUpdate.Entry> result, Action<string, long, long?> progress,
        TransferRun run, CancellationToken token)
    {
        // A rebuilt folder has a new path object, while an absent child's plan still refers to the old parent.
        var targets = items.Where(item => item.Plan.Retry.DirectoryCheck is null &&
                item.Plan.Source.Attributes.Kind is TransferKind.Directory or TransferKind.Unknown)
            .Select(item => item.Plan.Target).ToHashSet(TransferPathComparer.Instance);
        var coveredByRoot = new Dictionary<TransferPath, Dictionary<TransferPath, Plan>>(TransferPathComparer.Instance);
        var roots = new List<Plan>(items.Count);
        foreach (RetryItem item in items)
        {
            TransferPath? root = null;
            for (TransferPath? parent = item.Plan.Retry.DirectoryCheck is null ? item.Plan.Target.ParentPath : null;
                 parent is not null; parent = parent.ParentPath)
                if (targets.Contains(parent)) root = parent;
            if (root is null) roots.Add(item.Plan);
            else AddCovered(root, item.Plan);
            if (item.Plan.Retry.CoveredFailures is { } retainedFailures)
                foreach (Plan child in retainedFailures) AddCovered(root ?? item.Plan.Target, child);
        }
        Plan[] retry = roots.ToArray();
        var traversal = new Traversal(run, warn) { IsRetry = true };
        var listings = new TransferFileListings(files, retry.Select(item => item.Source.Path), run.ObserveRemoteListing);
        var rebuilt = new bool[retry.Length];
        var rebuildRemote = new bool[retry.Length];
        Plan[] prepared;
        int preparing = -1;
        try
        {
            var admitted = items.Select(item => item.Plan.Target).ToHashSet(TransferPathComparer.Instance);
            var seededReservations = new HashSet<TransferPath[]>(ReferenceEqualityComparer.Instance);
            var seededClipboardReservations = new HashSet<ClipboardNameReservations>(ReferenceEqualityComparer.Instance);
            var seededDuplicatePublications = new HashSet<DuplicatePublications>(ReferenceEqualityComparer.Instance);
            var retryPlans = items.SelectMany(item => RetryPlans(item.Plan));
            foreach (Plan plan in retryPlans) ReserveClipboardNames(plan);
            foreach (Plan plan in retryPlans) ReserveAliasPeers(plan);
            await PrepareDuplicateNamesAsync(retry, traversal, result, token);
            // A retry may finish a sibling whose name is still needed by the next attempt.
            foreach (var group in Enumerable.Range(0, retry.Length)
                .Where(index => retry[index] is { Target.Local: not null, RequireNew: false } item && item.Retry.DirectoryCheck is null)
                .GroupBy(index => TargetParent(retry[index].Target), TransferPathComparer.Instance))
            {
                TransferPath[] reservations = CollectLocalReservations(group.Key, group.Select(index => retry[index]), traversal);
                if (reservations.Length > 1)
                    foreach (int index in group)
                        retry[index] = WithAliasReservations(retry[index], reservations);
            }
            await CheckRetryDestinationNamesAsync(retry, traversal, result, token, item =>
                coveredByRoot.TryGetValue(item.Target, out var covered) ? item with
                {
                    Retry = item.Retry with
                    {
                        RetainedSizes = IndexRetryEvidence(item).Get(item.Target),
                        CoveredFailures = covered.Values.ToArray(),
                    },
                } : item);
            for (int index = 0; index < retry.Length; index++)
            {
                preparing = index;
                ClearDiscovery();
                token.ThrowIfCancellationRequested();
                Plan item = retry[index];
                if (traversal.Reported.Contains(item)) continue;
                ChargePlan(item.Source.Path, item.Target, traversal);
                ChargeNames(item, traversal, includeMembers: false);
                progress(files.Display(item.Target), 0, null);
                var checkpoint = traversal.Checkpoint;
                long? observedSize = null;
                try
                {
                    await run.VerifyRetrySourceDirectoryAsync(files, item.Source.Path, token);
                    if (item.Retry.DirectoryCheck is not null) continue;
                    TransferKind originalKind = item.Source.Attributes.Kind;
                    TransferAttributes? current = null;
                    if (originalKind is TransferKind.Directory or TransferKind.Unknown || item.Source.Path.Remote is not null)
                    {
                        current = await files.StatAsync(item.Source.Path, token) ?? throw new SftpException(SftpFailure.Missing);
                        listings.RecordAttributes(item.Source.Path, current);
                        if (current.Kind is TransferKind.File or TransferKind.Unknown) observedSize = current.Size;
                        if (item.Source.Path.Remote is not null && (current.Kind == TransferKind.Unknown || item.Retry.RequiresFreshListing))
                        {
                            TransferAttributes? listed = await listings.ReadAsync(item.Source.Path, originalKind, token, requireKind: true);
                            if (listed is null && item.Retry.RequiresFreshListing) throw new SftpException(SftpFailure.SourceChanged);
                            current = TransferSnapshot.WithListedAttributes(item.Source.Path, current, listed);
                        }
                        if (originalKind == TransferKind.Unknown && current.Kind is not (TransferKind.File or TransferKind.Directory))
                        {
                            traversal.Reported.Add(item);
                            result(new(files.Display(item.Target), "TransferSkippedType"));
                            continue;
                        }
                        if (current.Kind is not (TransferKind.File or TransferKind.Directory) ||
                            originalKind != TransferKind.Unknown && originalKind != current.Kind)
                            throw item.IsDuplicate && originalKind == TransferKind.Directory &&
                                current.Kind != TransferKind.Unknown
                                ? SftpException.PathChangeAt(item.Source.Path, PathChange.Replaced)
                                : new SftpException(SftpFailure.SourceChanged);
                        observedSize = current.Kind == TransferKind.File ? current.Size : null;
                    }
                    if (current?.Kind != TransferKind.Directory)
                    {
                        if (item.Source.Path.Remote is not null && (current?.Size is null || current.Modified is null))
                            await listings.LoadParentAsync(item.Source.Path, token);
                        retry[index] = item with
                        {
                            Source = item.Source with { Attributes = item.Source.Attributes with { Kind = TransferKind.File } },
                            Children = null,
                            Retry = item.Retry with
                            {
                                RetainedSizes = null, Deferred = false, IsRootFile = true,
                                ObservedSize = current?.Size, ObservedModified = current?.Modified,
                            },
                        };
                        continue;
                    }
                    if (item.Source.Path.Remote is not null)
                    {
                        if (current.Modified is null && (item.Expected?.Attributes.Modified ?? item.Source.Attributes.Modified) is not null)
                            await listings.LoadParentAsync(item.Source.Path, token);
                        retry[index] = item with { Source = item.Source with { Attributes = current } };
                        rebuildRemote[index] = true;
                        continue;
                    }
                    await RebuildAsync(index, item, current);
                }
                catch (Exception error) when (IsFileError(error) && error is not SftpException { Failure: SftpFailure.Capacity })
                {
                    run.RecordSourceFailure(item.Source.Path, error);
                    if (error is SftpException { Failure: SftpFailure.Missing }) listings.RecordAbsent(item.Source.Path);
                    ReportPreparationFailure(index, item, checkpoint, error, observedSize);
                    if (StopsTraversal(error)) throw;
                }
            }
            ClearDiscovery();
            preparing = retry.Length;
            // A later item can cause a listing that also describes an earlier retry target.
            for (int index = 0; index < retry.Length; index++)
            {
                Plan item = retry[index];
                if (traversal.Reported.Contains(item) || item.Source.Path.Remote is null ||
                    !(item.Retry.IsRootFile || rebuildRemote[index])) continue;
                if (listings.HasConflict(item.Source.Path))
                {
                    preparing = index;
                    ReportPreparationFailure(index, item, traversal.Checkpoint, new SftpException(SftpFailure.SourceChanged),
                        item.Retry.ObservedSize);
                    ClearDiscovery();
                    continue;
                }
                if (item.Retry.IsRootFile)
                    retry[index] = item with
                    {
                        Retry = item.Retry with
                        {
                            ObservedSize = item.Retry.ObservedSize ?? listings.ListedSize(item.Source.Path),
                            ObservedModified = item.Retry.ObservedModified ?? listings.ListedModified(item.Source.Path),
                        },
                    };
                else if (rebuildRemote[index])
                    retry[index] = item with { Source = item.Source with
                        { Attributes = TransferSnapshot.WithListedAttributes(item.Source.Path, item.Source.Attributes,
                            listings.ListedAttributes(item.Source.Path)) } };
            }
            // Consult listings shared by sibling files before traversing any remote retry folder.
            for (int index = 0; index < retry.Length; index++)
            {
                Plan item = retry[index];
                if (!rebuildRemote[index] || traversal.Reported.Contains(item)) continue;
                preparing = index;
                ClearDiscovery();
                token.ThrowIfCancellationRequested();
                progress(files.Display(item.Target), 0, null);
                var checkpoint = traversal.Checkpoint;
                try { await RebuildAsync(index, item, item.Source.Attributes); }
                catch (Exception error) when (IsFileError(error) && error is not SftpException { Failure: SftpFailure.Capacity })
                {
                    run.RecordSourceFailure(item.Source.Path, error);
                    ReportPreparationFailure(index, item, checkpoint, error);
                    if (StopsTraversal(error)) throw;
                }
            }
            preparing = retry.Length;
            ClearDiscovery();
            foreach (Plan item in retry)
                if (!traversal.Reported.Contains(item) && run.GetSourceChange(item.Source.Path) is (PathChange.Missing or PathChange.Replaced))
                {
                    run.Failed = true;
                    object? retryId = ReportFailure(item, traversal, result, new SftpException(SftpFailure.SourceChanged), item.Retry.ObservedSize);
                    if (item.Children is { } children)
                        foreach (Plan child in children) ReportTree(child, traversal, result, retryId);
                }
            prepared = retry.Where(item => !traversal.Reported.Contains(item)).ToArray();
            TransferPath? warning = await CheckDestinationsBeforeChangesAsync(prepared, traversal, token, result, progress, (item, error, retained) =>
            {
                run.Failed = true;
                ReportFailure(item, traversal, result, error, item.Retry.ObservedSize, retained: retained);
            });
            foreach (Plan item in prepared) ReportBlockedRetry(item);
            if (warning is not null && run.ChangedDestinationDirectory(warning) is null)
                await traversal.Warn(warning);

            void ReserveClipboardNames(Plan plan)
            {
                if (plan.Retry.DuplicateNames is { } duplicates && seededDuplicatePublications.Add(duplicates))
                {
                    traversal.Entries += duplicates.Names.Count;
                    traversal.Bytes += duplicates.Bytes;
                    CheckPlanningBudget(traversal);
                }
                if (plan.Retry.ClipboardReservations is { } clipboard && seededClipboardReservations.Add(clipboard))
                {
                    traversal.Entries += clipboard.Entries;
                    traversal.Bytes += clipboard.Bytes;
                    CheckPlanningBudget(traversal);
                    foreach (TransferPath target in clipboard.LocalTargets)
                        if (!admitted.Contains(target))
                            traversal.ReserveLocalName(TargetParent(target), new(plan.Source, target));
                }
            }

            void ReserveAliasPeers(Plan plan)
            {
                if (plan.Retry.AliasReservations is { } reserved && seededReservations.Add(reserved))
                    foreach (TransferPath target in reserved)
                        if (!admitted.Contains(target) && traversal.ReserveLocalName(TargetParent(target), new(plan.Source, target)))
                            ChargePlan(null, target, traversal);
            }
        }
        catch (Exception interruption) when (interruption is OperationCanceledException || StopsTraversal(interruption))
        {
            for (int index = 0; index < retry.Length; index++)
                ReportBlockedRetry(retry[index], includeChildren: rebuilt[index]);
            for (int index = 0; index < retry.Length; index++)
            {
                if (index == preparing && traversal.RetryChildren is { Rows: var discovered })
                {
                    ReportUnfinished(retry[index], traversal, result);
                    ReportDiscovered(discovered, result);
                    ReportCoveredUnfinished(retry[index], discovered);
                }
                else if (index < preparing && rebuilt[index])
                    ReportTree(retry[index], traversal, result);
                else
                {
                    ReportUnfinished(retry[index], traversal, result);
                    ReportCoveredUnfinished(retry[index]);
                }
            }
            throw;
        }
        catch (SftpException error) when (error.Failure == SftpFailure.Capacity && preparing >= 0 && preparing < retry.Length)
        {
            run.Failed = true;
            Plan failed = retry[preparing];
            result(new(files.Display(failed.Target), "SftpCapacity"));
            for (int index = 0; index < retry.Length; index++)
                if (index != preparing) ReportBlockedRetry(retry[index], includeChildren: rebuilt[index]);
            // Keep the admitted retry targets visible even if the expanded tree exceeded the planning limit.
            foreach (Plan item in retry)
                if (!ReferenceEquals(item, failed) && !traversal.Reported.Contains(item))
                    result(new(files.Display(item.Target), "TransferUnfinished"));
            for (int index = 0; index < preparing; index++)
                if (rebuilt[index] && !traversal.Reported.Contains(retry[index]) && retry[index].Children is { } children)
                    foreach (Plan child in children) ReportTree(child, traversal, result);
            if (traversal.RetryChildren is { Rows: var discovered }) ReportDiscovered(discovered, result);
            ReportCoveredUnfinished(failed, traversal.RetryChildren?.Rows);
            for (int index = preparing + 1; index < retry.Length; index++) ReportCoveredUnfinished(retry[index]);
            throw;
        }
        finally
        {
            // A consistent listing from this attempt takes precedence over older size evidence.
            for (int index = 0; index < run.RetryItems.Count; index++)
            {
                RetryItem failed = run.RetryItems[index];
                TransferPath path = failed.Plan.Source.Path;
                if (failed.Plan.Source.Attributes.Kind is (TransferKind.File or TransferKind.Unknown) && path.Remote is not null &&
                    listings.ListedSize(path) is { } size && !listings.HasConflict(path))
                    run.RetryItems[index] = failed with { Plan = failed.Plan.WithKnownSize(size) };
            }
        }
        run.IncludeRemoteSourceChangePaths = true;
        await RunPlansAsync(prepared, traversal, conflict, result, progress, run.Changes, token);

        void AddCovered(TransferPath root, Plan child)
        {
            if (!coveredByRoot.TryGetValue(root, out var children))
                coveredByRoot.Add(root, children = new Dictionary<TransferPath, Plan>(TransferPathComparer.Instance));
            children.TryAdd(child.Target, child with { Retry = child.Retry with { CoveredFailures = null } });
        }

        void ReportBlockedRetry(Plan item, object? blockedParent = null, bool includeChildren = true, bool isRoot = true)
        {
            if (!isRoot && item.Retry.Deferred || traversal.Reported.Contains(item)) return;
            traversal.DestinationFailures.TryGetValue(item, out Exception? failure);
            if (failure is null && blockedParent is null && run.DestinationAlias is not null &&
                run.ChangedDestinationDirectory(item.Target) is { } changed)
                failure = new SftpException(SftpFailure.DestinationChanged) { ObservedPath = changed };
            if (failure is not null || blockedParent is null &&
                (run.GetSourceChange(item.Target) is (PathChange.Missing or PathChange.Replaced) ||
                 run.GetSourceChange(item.Source.Path) is (PathChange.Missing or PathChange.Replaced)))
            {
                run.Failed = true;
                blockedParent = ReportFailure(item, traversal, result, failure ?? new SftpException(SftpFailure.SourceChanged),
                    item.Retry.ObservedSize, item.Retry.DirectoryCheck) ?? blockedParent;
            }
            else if (blockedParent is not null) ReportUnfinished(item, traversal, result, blockedParent);
            if (includeChildren && item.Children is { } children)
                foreach (Plan child in children) ReportBlockedRetry(child, blockedParent, isRoot: false);
        }

        void ClearDiscovery()
        {
            traversal.RetryChildren = null;
            traversal.RetryNameCheckFailure = null;
            traversal.CoveredRetryChildren = null;
            traversal.RetrySizes = null;
        }

        async Task RebuildAsync(int index, Plan item, TransferAttributes current)
        {
            traversal.RetryChildren = new();
            LoadRetryEvidence(item);
            if (item.Expected is { } expected && !TransferSnapshot.MatchesAttributes(item.Source.Path, expected.Attributes, current))
                throw new SftpException(SftpFailure.SourceChanged);
            retry[index] = await ExpandDirectoryAsync(item with { Source = item.Source with { Attributes = current } },
                0, traversal, result, token, item.Children);
            rebuilt[index] = true;
            ReportAbsentCovered(item, traversal.RetryChildren.Rows);
        }

        void LoadRetryEvidence(Plan item)
        {
            traversal.CoveredRetryChildren = coveredByRoot.GetValueOrDefault(item.Target);
            traversal.RetrySizes = IndexRetryEvidence(item);
        }

        RetryEvidenceIndex IndexRetryEvidence(Plan item)
        {
            var evidence = new RetryEvidenceIndex(item.Target);
            evidence.Load(item);
            if (coveredByRoot.TryGetValue(item.Target, out var children))
                foreach (Plan child in children.Values)
                {
                    evidence.Load(child);
                    evidence.RememberFailure(child);
                    if ((child.Source.Attributes.Size ?? child.Retry.PreviousSize) is { } size)
                        evidence.Record(child.Target, child.Source.Path, size, replace: false);
                }
            return evidence;
        }

        void ReportPreparationFailure(int index, Plan item, PlanningCheckpoint checkpoint, Exception error, long? observedSize = null)
        {
            if (traversal.RetrySizes is null && item.Source.Attributes.Kind is (TransferKind.Directory or TransferKind.Unknown))
                LoadRetryEvidence(item);
            var sizes = traversal.RetrySizes?.Get(item.Target) ?? item.Retry.RetainedSizes;
            Plan[]? covered = coveredByRoot.GetValueOrDefault(item.Target)?.Values.ToArray();
            RestorePlanningBudget(traversal, checkpoint, item.Children, sizes, covered);
            ChargeMemberNames(item.Members, traversal);
            item = retry[index] = item with { Retry = item.Retry with { RetainedSizes = sizes, CoveredFailures = covered } };
            run.Failed = true;
            object? retryId = ReportFailure(item, traversal, result, error, observedSize);
            if (!StopsTraversal(error))
            {
                if (traversal.RetryChildren is { Rows: var discovered }) ReportDiscovered(discovered, result, retryId);
                ReportCoveredUnfinished(item, traversal.RetryChildren?.Rows, retryId);
            }
        }

        void ReportCoveredUnfinished(Plan root, IReadOnlyDictionary<TransferPath, bool>? discovered = null, object? retryId = null)
        {
            if (coveredByRoot.TryGetValue(root.Target, out var children))
                foreach (Plan child in children.Values)
                    if (discovered?.ContainsKey(child.Target) != true) ReportUnfinished(child, traversal, result, retryId);
        }

        void ReportAbsentCovered(Plan root, IReadOnlyDictionary<TransferPath, bool> discovered)
        {
            if (!coveredByRoot.TryGetValue(root.Target, out var children)) return;
            var retainedTargets = new HashSet<TransferPath>(TransferPathComparer.Instance);
            foreach (Plan child in children.Values)
            {
                if (discovered.ContainsKey(child.Target)) continue;
                bool blocked = false;
                for (TransferPath? parent = child.Target.ParentPath; parent is not null && !parent.SamePath(root.Target); parent = parent.ParentPath)
                    if (discovered.GetValueOrDefault(parent)) { blocked = true; break; }
                run.Failed = true;
                if (blocked) ReportUnfinished(child, traversal, result);
                else
                {
                    RetryEvidence? evidence = traversal.RetrySizes?.Get(child.Target);
                    long? size = evidence?.Size is { } known && known.Source.SamePath(child.Source.Path) ? known.Size : null;
                    var retained = child with { Retry = child.Retry with { RetainedSizes = evidence ?? child.Retry.RetainedSizes } };
                    ChargeRetainedPlan(retained, traversal, retainedTargets);
                    ReportFailure(retained, traversal, result, new SftpException(SftpFailure.Missing), size);
                    traversal.Reported.Add(child);
                }
            }
        }
    }

    private static IEnumerable<Plan> RetryPlans(Plan plan)
    {
        yield return plan;
        if (plan.Retry.CoveredFailures is not { } children) yield break;
        foreach (Plan child in children)
            foreach (Plan covered in RetryPlans(child))
                yield return covered;
    }

    private void ReportDiscovered(IReadOnlyDictionary<TransferPath, bool> discovered, Action<FileOperationUpdate.Entry> result,
        object? retryId = null)
    {
        foreach (var (path, reported) in discovered)
            if (!reported) result(new(files.Display(path), "TransferUnfinished") { RetryId = retryId });
    }

    private async Task PrepareDuplicateNamesAsync(Plan[] retry, Traversal traversal, Action<FileOperationUpdate.Entry> result,
        CancellationToken token)
    {
        if (!retry.Any(item => item.Retry.DuplicateSuffix is not null)) return;
        Exception? rejectedInventory = null;
        foreach (var group in Enumerable.Range(0, retry.Length)
            .GroupBy(index => TargetParent(retry[index].Target), TransferPathComparer.Instance))
        {
            int[] duplicates = group.Where(index => retry[index].Retry.DuplicateSuffix is not null).ToArray();
            if (duplicates.Length == 0) continue;
            token.ThrowIfCancellationRequested();
            HashSet<string> used;
            try
            {
                var peers = group.Select(index => retry[index]);
                var published = peers.Select(item => item.Retry.DuplicateNames).OfType<DuplicatePublications>()
                    .Distinct<DuplicatePublications>(ReferenceEqualityComparer.Instance).SelectMany(group => group.Names);
                var reserved = peers.Where(item => item.Retry.DuplicateSuffix is null)
                    .Select(item => item.NameKey ?? item.Source.Name!).Concat(published);
                used = await ReadDuplicateNamesAsync(group.Key, traversal.Run, token, reserved);
            }
            catch (Exception error) when (IsFileError(error))
            {
                traversal.Run.Failed = true;
                Exception failure = DuplicateDestinationFailure(group.Key, error);
                foreach (int index in duplicates) ReportFailure(retry[index], traversal, result, failure);
                if (StopsTraversal(error)) throw;
                if (IsRejectedDuplicateName(failure)) rejectedInventory ??= failure;
                continue;
            }
            foreach (int index in duplicates)
            {
                Plan item = retry[index];
                token.ThrowIfCancellationRequested();
                try
                {
                    string name = await FindDuplicateNameAsync(item.Source, group.Key, item.Retry.DuplicateSuffix!, used,
                        traversal.Run, token);
                    retry[index] = item with
                    {
                        Target = files.Child(group.Key, name),
                        NameKey = DestinationNameKey(group.Key, name),
                    };
                }
                catch (Exception error) when (IsFileError(error))
                {
                    traversal.Run.Failed = true;
                    Exception failure = DuplicateDestinationFailure(group.Key, error);
                    if (IsRejectedDuplicateName(failure))
                    {
                        traversal.Reported.Add(item);
                        result(new(item.Source.Label, DestinationNameErrorKey(failure)));
                    }
                    else
                    {
                        ReportFailure(item, traversal, result, failure);
                        if (StopsTraversal(error)) throw;
                    }
                }
            }
            if (traversal.Run.ChangedDestinationDirectory(group.Key) is { } changed)
            {
                var failure = new SftpException(SftpFailure.DestinationChanged) { ObservedPath = changed };
                foreach (int index in duplicates) ReportFailure(retry[index], traversal, result, failure);
            }
        }
        if (rejectedInventory is not null && retry.All(traversal.Reported.Contains))
            System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(rejectedInventory);

        Exception DuplicateDestinationFailure(TransferPath directory, Exception error) =>
            !StopsTraversal(error) && traversal.Run.ChangedDestinationDirectory(directory) is { } changed
                ? new SftpException(SftpFailure.DestinationChanged, error) { ObservedPath = changed }
                : error;
    }

    private async Task CheckRetryDestinationNamesAsync(Plan[] plans, Traversal traversal,
        Action<FileOperationUpdate.Entry> result, CancellationToken token, Func<Plan, Plan> retainCoveredEvidence)
    {
        foreach (var siblings in plans.Where(item => item.Retry.DirectoryCheck is null)
            .GroupBy(item => TargetParent(item.Target), TransferPathComparer.Instance))
        {
            ClipboardNameReservations[] clipboard = siblings.Select(item => item.Retry.ClipboardReservations)
                .OfType<ClipboardNameReservations>().Distinct<ClipboardNameReservations>(ReferenceEqualityComparer.Instance).ToArray();
            var aliases = traversal.ReservedLocalNames(siblings.Key);
            if ((siblings.Count() < 2 && clipboard.Length == 0 && !aliases.Any()) || siblings.All(traversal.Reported.Contains)) continue;
            IEqualityComparer<string> comparer;
            try
            {
                comparer = await traversal.Run.GetDestinationNameComparerAsync(files, siblings.Key, token);
            }
            catch (Exception error) when (IsNameComparisonFailure(error))
            {
                traversal.Run.Failed = true;
                foreach (Plan item in siblings)
                {
                    if (traversal.Reported.Contains(item)) continue;
                    ReportFailure(item, traversal, result, error, item.Retry.ObservedSize, retained: retainCoveredEvidence(item));
                }
                if (StopsTraversal(error)) throw;
                continue;
            }
            var reserved = clipboard.SelectMany(group => group.Keys)
                .Concat(aliases.Select(path => Path.GetFileName(path.Local!))).ToHashSet(comparer);
            foreach (var group in siblings.GroupBy(item => item.NameKey ?? item.Source.Name!, comparer))
            {
                if (group.Count() < 2 && !reserved.Contains(group.Key)) continue;
                traversal.Run.Failed = true;
                foreach (Plan item in group)
                {
                    if (traversal.Reported.Add(item)) result(new(files.Display(item.Target), "TransferCollision"));
                }
            }
        }
    }

    public Task ReplayAsync(TransferChange change, TransferRun run, Action<FileOperationUpdate.Entry> result,
        Action<string, long, long?> progress, CancellationToken token) =>
        RunPlansAsync([ReplayPlan(change)], new Traversal(run, _ => ValueTask.CompletedTask),
            (_, _, _) => ValueTask.FromResult(TransferChoice.Cancel), result, progress, run.Changes, token);

    private Plan ReplayPlan(TransferChange change, TransferPath? parent = null)
    {
        parent ??= files.Parent(change.Target);
        // A replay creates new objects at these names, including new directory identities.
        TransferPath target = change.Target.Local is { } local
            ? new TransferPath(local) { ParentPath = parent }
            : new TransferPath(change.Target.Remote!) { ParentPath = parent };
        return new(new TransferItem(change.Source, null, "", change.Before.Attributes with { Size = null }), target,
            change.Before.Attributes.Kind == TransferKind.Directory ? change.Children.Select(child => ReplayPlan(child, target)).ToArray() : null,
            change.Before.Members, RequireNew: true, Expected: change.Before);
    }

    private async Task<TransferPath?> CheckDestinationsBeforeChangesAsync(Plan[] plan, Traversal traversal, CancellationToken token,
        Action<FileOperationUpdate.Entry> result,
        Action<string, long, long?>? progress = null, Action<Plan, Exception, Plan?>? interrupted = null)
    {
        bool warnAboutReplacement = files.SupportsHistory && traversal.Run.AllowReplacement;
        if (!warnAboutReplacement && !plan.Any(IsLocalDirectory)) return null;
        var listings = new TransferFileListings(files, Targets(plan).Select(item => item.Target), traversal.Run.ObserveRemoteListing);
        var targetsNeedingListing = new List<Plan>();
        var possibleCollisions = new List<Plan>();
        var localIdentities = new Dictionary<TransferPath, Dictionary<(ulong Volume, Guid File), Plan>>(TransferPathComparer.Instance);
        var sharedLocalIdentities = new Dictionary<Plan, ((ulong Volume, Guid File) Identity, List<Plan> Plans)>(ReferenceEqualityComparer.Instance);
        var localAliases = new HashSet<Plan>(ReferenceEqualityComparer.Instance);
        var inaccessible = new Dictionary<TransferPath, List<Plan>>(TransferPathComparer.Instance);
        var failedLocalStats = new HashSet<TransferPath>(TransferPathComparer.Instance);
        var reservationsByParent = new Dictionary<TransferPath, TransferPath[]>(TransferPathComparer.Instance);
        ILookup<TransferPath, Plan>? reservationPeers = null;
        try
        {
            await FindCollisionsAsync(plan);
            await FindLocalAliasesAsync();
        }
        finally
        {
            if (localAliases.Count != 0)
            {
                ReportLocalAliases(plan);
                var blocked = localAliases.Select(item => item.Target).ToHashSet(TransferPathComparer.Instance);
                traversal.Run.RetryItems.RemoveAll(failed =>
                {
                    for (TransferPath? path = failed.Plan.Target; path is not null; path = path.ParentPath)
                        if (blocked.Contains(path)) return true;
                    return false;
                });
            }
        }
        foreach (Plan item in Targets(plan))
        {
            if (item.Source.Attributes.Kind != TransferKind.Directory) continue;
            PathChange change = listings.ListedDirectoryChange(item.Target);
            if (change != PathChange.None) traversal.Run.InvalidateSource(item.Target, change);
        }
        foreach (Plan item in targetsNeedingListing)
        {
            if (listings.ListedAttributes(item.Target) is not { } listed) continue;
            if (!listings.MayHaveListedKind(item.Target, item.Source.Attributes.Kind)) continue;
            possibleCollisions.Add(item);
            if (listed.Kind == item.Source.Attributes.Kind && !listings.HasListingConflict(item.Target))
            {
                traversal.Approved[item.Target] = listed;
                if (listed.Kind == TransferKind.Directory)
                    traversal.Run.RecordRemoteDirectory(item.Target, files.Parent(item.Target));
            }
        }
        return warnAboutReplacement ? possibleCollisions.FirstOrDefault(item => !traversal.Reported.Contains(item) &&
            traversal.Run.ChangedDestinationDirectory(item.Target) is null)?.Target : null;

        async Task FindCollisionsAsync(Plan[] children)
        {
            foreach (Plan item in PlansWithWrites(children))
            {
                if (traversal.Reported.Contains(item) || !warnAboutReplacement && !IsLocalDirectory(item)) continue;
                token.ThrowIfCancellationRequested();
                progress?.Invoke(files.Display(item.Target), 0, null);
                TransferAttributes? observed = null;
                TransferAttributes? target;
                try
                {
                    observed = await files.StatAsync(item.Target, token);
                    if (item.RequireNew) continue;
                    listings.RecordLookup(item.Target, observed);
                    target = await CompleteTargetAttributesAsync(item.Target, observed, token, listings: listings);
                }
                catch (Exception error) when (IsFileError(error))
                {
                    if (error is SftpException { ObservedPath: not null } observedFailure)
                    {
                        traversal.Run.RecordSourceFailure(item.Target, error);
                        if (GetPathChange(error) is PathChange.Missing or PathChange.Replaced)
                        {
                            SftpException? destinationFailure = traversal.IsRetry && observed is { Kind: TransferKind.File or TransferKind.Unknown }
                                ? DestinationDirectoryFailure(traversal.Run, files.Parent(item.Target), observedFailure) : null;
                            traversal.DestinationFailures.TryAdd(item, destinationFailure ?? error);
                        }
                    }
                    if (StopsTraversal(error))
                    {
                        Plan? retained = item.Target.Local is not null && !item.RequireNew
                            ? RetainLocalReservations(item) : null;
                        interrupted?.Invoke(item, error, retained);
                        throw;
                    }
                    if (item.Target.Local is not null && !item.RequireNew)
                    {
                        traversal.Run.Failed = true;
                        ReportFailure(item, traversal, result, error, item.Retry.ObservedSize,
                            retained: RetainLocalReservations(item));
                        MarkSubtreeReported(item);
                        failedLocalStats.Add(item.Target);
                        ReserveUnverifiedName(files.Parent(item.Target), item, error);
                        continue;
                    }
                    if (observed?.Kind == item.Source.Attributes.Kind)
                        possibleCollisions.Add(item);
                    if (!item.RequireNew && item.Target.Remote is not null)
                        targetsNeedingListing.Add(item);
                    continue;
                }
                if (item.Target.Local is not null && target?.LocalIdentity is { } identity)
                    RecordLocalIdentity(item, files.Parent(item.Target), identity);
                if (target is null || target.Kind != item.Source.Attributes.Kind)
                {
                    if (item.Target.Remote is not null) targetsNeedingListing.Add(item);
                    continue;
                }
                if (warnAboutReplacement) traversal.Approved[item.Target] = target;
                if (target.Kind == TransferKind.Directory)
                    traversal.Run.RecordRemoteDirectory(item.Target, files.Parent(item.Target));
                possibleCollisions.Add(item);
                if (item.Children is { } nested) await FindCollisionsAsync(nested);
            }
        }

        void RecordLocalIdentity(Plan item, TransferPath parent, (ulong Volume, Guid File) identity)
        {
            if (!localIdentities.TryGetValue(parent, out var siblings))
                localIdentities.Add(parent, siblings = []);
            if (siblings.TryAdd(identity, item)) return;
            Plan first = siblings[identity];
            if (first.Target.SamePath(item.Target)) return;
            if (!sharedLocalIdentities.TryGetValue(first, out var group))
                sharedLocalIdentities.Add(first, group = (identity, [first]));
            group.Plans.Add(item);
        }

        async Task FindLocalAliasesAsync()
        {
            // A planning error does not release an existing destination name for a sibling to use.
            foreach (Plan failed in traversal.FailedLocalTargets.Values)
            {
                if (failedLocalStats.Contains(failed.Target)) continue;
                TransferPath parent = files.Parent(failed.Target);
                if (!localIdentities.TryGetValue(parent, out var siblings)) continue;
                try
                {
                    if (await files.StatAsync(failed.Target, token) is { LocalIdentity: { } identity } &&
                        siblings.ContainsKey(identity))
                        RecordLocalIdentity(failed, parent, identity);
                }
                catch (Exception error) when (IsFileError(error) && !StopsTraversal(error) &&
                    error is not SftpException { Failure: SftpFailure.Capacity })
                {
                    traversal.Run.RecordSourceFailure(failed.Target, error);
                    ReserveUnverifiedName(parent, failed, error);
                }
            }
            foreach (var (identity, group) in sharedLocalIdentities.Values)
            {
                var resolved = new Dictionary<string, Plan>(StringComparer.Ordinal);
                foreach (Plan item in group)
                {
                    string? name;
                    try { name = await files.GetLocalDestinationNameAsync(item.Target, identity, token); }
                    catch (Exception error) when (IsFileError(error))
                    {
                        traversal.Run.RecordSourceFailure(item.Target, error);
                        if (StopsTraversal(error))
                        {
                            if (!traversal.FailedLocalTargets.ContainsKey(item.Target))
                                interrupted?.Invoke(item, error, RetainLocalReservations(item));
                            throw;
                        }
                        name = null;
                    }
                    if (string.IsNullOrEmpty(name))
                    {
                        localAliases.UnionWith(group);
                        break;
                    }
                    if (!resolved.TryAdd(name, item))
                    {
                        localAliases.Add(resolved[name]);
                        localAliases.Add(item);
                    }
                }
            }
            foreach (var (parent, unavailable) in inaccessible)
            {
                if (!localIdentities.ContainsKey(parent)) continue;
                IEqualityComparer<string> comparer;
                try { comparer = await files.GetDestinationNameComparerAsync(parent, token); }
                catch (Exception error) when (IsFileError(error) &&
                    error is not SftpException { Failure: SftpFailure.Capacity })
                {
                    traversal.Run.RecordSourceFailure(parent, error);
                    Plan[] candidates = LocalCandidates(parent).Select(candidate => candidate.Item).ToArray();
                    // All these candidates receive a retry plan. Reserve only the other names in their group.
                    var retryTargets = candidates.Select(item => item.Target).ToHashSet(TransferPathComparer.Instance);
                    TransferPath[] reservations = LocalReservations(parent).Where(path => !retryTargets.Contains(path)).ToArray();
                    foreach (Plan item in candidates)
                    {
                        traversal.Run.Failed = true;
                        ReportFailure(item, traversal, result, error, item.Retry.ObservedSize,
                            retained: WithAliasReservations(item, reservations));
                        MarkSubtreeReported(item);
                    }
                    if (StopsTraversal(error)) throw;
                    continue;
                }
                var reservedNames = unavailable.ToLookup(item => Path.GetFileName(item.Target.Local!), comparer);
                bool hasReservedShortName = unavailable.Any(IsLocalDosAlias);
                foreach (var (identity, item) in LocalCandidates(parent))
                {
                    string? name = null;
                    string? shortName = null;
                    try
                    {
                        name = await files.GetLocalDestinationNameAsync(item.Target, identity, token);
                        if (name is not null && !reservedNames.Contains(name))
                            shortName = await files.GetLocalDestinationShortNameAsync(item.Target, identity, token);
                    }
                    catch (Exception error) when (IsFileError(error))
                    {
                        traversal.Run.RecordSourceFailure(item.Target, error);
                        if (StopsTraversal(error))
                        {
                            interrupted?.Invoke(item, error, RetainLocalReservations(item));
                            throw;
                        }
                    }
                    if (name is not null && reservedNames.Contains(name))
                    {
                        localAliases.Add(item);
                        localAliases.UnionWith(reservedNames[name]);
                    }
                    else if (shortName is not null && reservedNames.Contains(shortName))
                    {
                        localAliases.Add(item);
                        localAliases.UnionWith(reservedNames[shortName]);
                    }
                    else if ((name is null && IsLocalDosAlias(item)) ||
                        shortName is null && hasReservedShortName)
                    {
                        localAliases.Add(item);
                        localAliases.UnionWith(unavailable);
                    }
                }
            }
        }

        Plan RetainLocalReservations(Plan item) =>
            WithAliasReservations(item, LocalReservations(TargetParent(item.Target)));

        TransferPath[] LocalReservations(TransferPath parent)
        {
            if (!reservationsByParent.TryGetValue(parent, out TransferPath[]? reserved))
            {
                reservationPeers ??= Targets(plan).Concat(traversal.FailedLocalTargets.Values)
                    .Where(peer => !peer.RequireNew && peer.Target.Local is not null)
                    .ToLookup(peer => TargetParent(peer.Target), TransferPathComparer.Instance);
                reserved = reservationPeers[parent].Select(peer => peer.Target)
                    .Distinct(TransferPathComparer.Instance).ToArray();
                reservationsByParent.Add(parent, reserved);
            }
            return reserved;
        }

        void ReserveUnverifiedName(TransferPath parent, Plan item, Exception error)
        {
            if (GetPathChange(error) == PathChange.Missing) return;
            if (!inaccessible.TryGetValue(parent, out var names))
                inaccessible.Add(parent, names = []);
            names.Add(item);
        }

        IEnumerable<((ulong Volume, Guid File) Identity, Plan Item)> LocalCandidates(TransferPath parent)
        {
            foreach (var (identity, first) in localIdentities[parent])
            {
                var candidates = sharedLocalIdentities.TryGetValue(first, out var group) ? group.Plans : [first];
                foreach (Plan item in candidates)
                    if (!localAliases.Contains(item) && !traversal.FailedLocalTargets.ContainsKey(item.Target))
                        yield return (identity, item);
            }
        }

        void ReportLocalAliases(Plan[] items)
        {
            foreach (Plan item in items)
            {
                if (localAliases.Contains(item))
                {
                    traversal.Run.Failed = true;
                    if (!traversal.Reported.Contains(item))
                        result(new(files.Display(item.Target), "TransferCollision"));
                    MarkSubtreeReported(item);
                }
                else if (item.Children is { } children) ReportLocalAliases(children);
            }
        }

        void MarkSubtreeReported(Plan item)
        {
            traversal.Reported.Add(item);
            traversal.MarkChildReported(item.Target);
            if (item.Children is { } children)
                foreach (Plan child in children) MarkSubtreeReported(child);
        }

        static bool IsLocalDirectory(Plan item)
            => item.Target.Local is not null && item.Source.Attributes.Kind == TransferKind.Directory;

        static IEnumerable<Plan> Targets(Plan[] items)
        {
            foreach (Plan item in PlansWithWrites(items))
            {
                if (item.RequireNew) continue;
                yield return item;
                if (item.Children is { } children)
                    foreach (Plan child in Targets(children)) yield return child;
            }
        }

        static IEnumerable<Plan> PlansWithWrites(Plan[] items) =>
            items.Where(item => !item.Retry.Deferred && item.Retry.DirectoryCheck is null);
    }

    private async Task<Plan[]> PlanAsync(TransferItem[] items, TransferPath target, int depth, Traversal traversal,
        Action<FileOperationUpdate.Entry> result, CancellationToken token, IReadOnlyDictionary<TransferItem, string>? names = null,
        IReadOnlyDictionary<string, TransferSnapshot>? expected = null, IReadOnlyDictionary<string, Plan>? previous = null,
        Dictionary<TransferPath, (TransferItem Item, SftpException Error)>? conflicts = null, bool duplicateContents = false)
    {
        if (depth > MaxDepth || items.Length > SftpClient.MaxEntries - traversal.Entries)
        {
            if (items.Length != 0) result(new("", FileOperations.Omission));
            throw new SftpException(SftpFailure.Capacity);
        }
        if (depth == 0)
            items = TransferSnapshot.MergeSelectedItems(items, (item, error) =>
            {
                (conflicts ??= new(TransferPathComparer.Instance)).Add(item.Path, (item, error));
            }).Values.ToArray();
        // Excluded rows still reserve their names in the collision check.
        if (conflicts is not null) items = [.. items, .. conflicts.Values.Select(conflict => conflict.Item)];
        var paths = new List<Plan>();
        for (int index = 0; index < items.Length; index++)
        {
            TransferItem item = items[index];
            TransferPath? path = null;
            try
            {
                ChargePlan(item.Path, null, traversal);
                bool conflicting = conflicts?.ContainsKey(item.Path) == true;
                if (!conflicting && item.Attributes.Kind is (TransferKind.Link or TransferKind.Other))
                {
                    if (traversal.RetryChildren is not null && item.Name is { } name)
                    {
                        try { traversal.MarkChildReported(files.Child(target, name)); }
                        catch (Exception error) when (IsFileError(error)) { }
                    }
                    result(new(item.Label, "TransferSkippedType"));
                    continue;
                }
                if (item.Name is null) throw new SftpException(SftpFailure.InvalidName);
                string? duplicate = names?.GetValueOrDefault(item);
                string destinationName = duplicate ?? item.Name;
                path = files.Child(target, destinationName);
                traversal.Bytes += PathBytes(path);
                CheckPlanningBudget(traversal);
                var planned = new Plan(item, path, RequireNew: duplicate is not null,
                    Expected: expected?.GetValueOrDefault(TransferSnapshot.NameOf(item.Path)), NameKey: DestinationNameKey(target, destinationName),
                    Retry: new()
                    {
                        DuplicateSuffix = duplicate is not null ? traversal.Run.DuplicateSuffix : null,
                        DuplicateNames = duplicate is not null ? traversal.Run.DuplicateNames : null,
                    }) { IsDuplicate = duplicate is not null || duplicateContents };
                ChargeNames(planned, traversal);
                paths.Add(planned);
                traversal.RetryChildren?.Discover(path);
                traversal.InitialChildren?.TryAdd(path, false);
                // Later siblings already have listing evidence even if an earlier attribute request stops traversal.
                if (!conflicting && item.Attributes.Kind is (TransferKind.File or TransferKind.Unknown))
                    traversal.RememberRetrySize(path, item.Path, item.Attributes.Size);
            }
            catch (SftpException error) when (error.Failure == SftpFailure.Capacity)
            {
                if (traversal.InitialChildren is not null)
                {
                    traversal.InitialCapacityReported = true;
                    result(new(path is null ? item.Label : files.Display(path), ErrorKey(error)));
                }
                if (index + 1 < items.Length || traversal.RetryChildren is not null) result(new("", FileOperations.Omission));
                throw;
            }
            catch (Exception error) when (IsFileError(error))
            {
                traversal.Run.Failed = true;
                result(new(item.Label, DestinationNameErrorKey(error)));
            }
        }

        ClipboardNameReservations? clipboard = depth == 0 ? traversal.ClipboardReservations : null;
        if (!traversal.Run.Move)
        {
            // Keep the sibling names available even if source inspection stops before destination preflight.
            TransferPath[] reservations = target.Local is null ? [] : CollectLocalReservations(target, paths, traversal);
            if (reservations.Length > 1 || clipboard is not null)
                for (int index = 0; index < paths.Count; index++)
                {
                    Plan item = paths[index];
                    paths[index] = item with { Retry = item.Retry with
                    {
                        AliasReservations = !item.RequireNew && reservations.Length > 1 ? reservations : null,
                        ClipboardReservations = clipboard,
                    } };
                }
        }
        foreach (Plan item in paths)
            traversal.Run.TrackRemoteDirectoryCandidate(files, item.Source.Path, item.Source.Attributes);
        token.ThrowIfCancellationRequested();
        var plan = new List<Plan>();
        IEqualityComparer<string> comparer;
        try { comparer = await traversal.Run.GetDestinationNameComparerAsync(files, target, token); }
        catch (Exception error) when (IsNameComparisonFailure(error))
        {
            if (traversal.IsRetry)
            {
                traversal.RetryNameCheckFailure = (error, (error as SftpException)?.ObservedPath ?? target);
                throw;
            }
            traversal.Run.Failed = true;
            foreach (Plan item in paths)
            {
                traversal.MarkChildReported(item.Target);
                ReportFailure(item, traversal, result, error);
            }
            throw;
        }
        var reserved = clipboard?.Keys.ToHashSet(comparer);
        foreach (IGrouping<string, Plan> group in paths.GroupBy(path => path.NameKey!, comparer))
        {
            Plan[] siblings = group.ToArray();
            if (siblings.Length > 1 || reserved?.Contains(group.Key) == true)
            {
                traversal.Run.Failed = true;
                foreach (Plan sibling in siblings)
                {
                    traversal.MarkChildReported(sibling.Target);
                    if (conflicts?.TryGetValue(sibling.Source.Path, out var failed) == true)
                    {
                        traversal.Run.RecordSourceFailure(sibling.Source.Path, failed.Error);
                        result(new(files.Display(sibling.Target), ErrorKey(failed.Error)));
                    }
                    else result(new(sibling.Source.Label, "TransferCollision"));
                }
                continue;
            }
            Plan item = siblings[0];
            Plan? earlier = previous?.GetValueOrDefault(TransferSnapshot.NameOf(item.Source.Path));
            Plan? covered = traversal.CoveredRetryChildren?.GetValueOrDefault(item.Target);
            if (covered is not null && !covered.Source.Path.SamePath(item.Source.Path)) covered = null;
            RetrySize? saved = traversal.RetrySizes?.Get(item.Target)?.Size;
            if (saved is not null && !saved.Source.SamePath(item.Source.Path)) saved = null;
            Plan[]? earlierChildren = covered?.Children ?? earlier?.Children;
            item = item with
            {
                Retry = item.Retry with
                {
                    PreviousSize = saved?.Size ?? covered?.Source.Attributes.Size ?? covered?.Retry.PreviousSize ??
                        earlier?.Source.Attributes.Size ?? earlier?.Retry.PreviousSize,
                },
            };
            if (conflicts?.TryGetValue(item.Source.Path, out var failedRow) == true)
            {
                traversal.Run.Failed = true;
                traversal.MarkChildReported(item.Target);
                traversal.Run.RecordSourceFailure(item.Source.Path, failedRow.Error);
                Plan retry = item with
                {
                    Source = item.Source with { Attributes = new(TransferKind.Unknown, null, null) },
                    Retry = item.Retry with { RequiresFreshListing = true },
                };
                ReportFailure(retry, traversal, result, failedRow.Error);
                continue;
            }
            var checkpoint = traversal.Checkpoint;
            int discoveryStart = traversal.RetryChildren?.Count ?? 0;
            if (depth == 0 && traversal.InitialChildren is not null) traversal.RetrySizes = null;
            long? observedSize = null;
            try
            {
                token.ThrowIfCancellationRequested();
                TransferKind plannedKind = item.Source.Attributes.Kind;
                TransferAttributes current = await ReadSourceAttributesAsync(item, traversal.Run, token, observed =>
                {
                    if (observed.Kind is (TransferKind.Unknown or TransferKind.File) && plannedKind is (TransferKind.Unknown or TransferKind.File))
                        observedSize = observed.Size;
                });
                if (item.Source.Attributes.Kind != TransferKind.Unknown && current.Kind != item.Source.Attributes.Kind)
                    throw new SftpException(SftpFailure.SourceChanged);
                if (current.Kind is not (TransferKind.File or TransferKind.Directory))
                {
                    traversal.MarkChildReported(item.Target);
                    result(new(item.Source.Label, "TransferSkippedType"));
                    continue;
                }
                if (current.Kind == TransferKind.File) observedSize = current.Size;
                if (item.Source.Path.Remote is not null && (item.Expected is null || depth > 0))
                {
                    traversal.Run.ObserveSourceAttributes(item.Source.Path, current, item.Source.Attributes);
                    current = TransferSnapshot.WithListedAttributes(item.Source.Path, current, item.Source.Attributes);
                }
                if (current.Kind == TransferKind.File) observedSize = current.Size;
                if (item.Expected is { } snapshot && !TransferSnapshot.MatchesAttributes(item.Source.Path, snapshot.Attributes, current))
                    throw new SftpException(SftpFailure.SourceChanged);
                if (traversal.Run.Move && item.Expected is null && !StillMatchesListing(item.Source.Attributes, current))
                    throw new SftpException(SftpFailure.SourceChanged);
                if (current.Kind == TransferKind.File) traversal.RememberRetrySize(item.Target, item.Source.Path, current.Size);
                item = item with { Source = item.Source with { Attributes = current } };
                if (current.Kind == TransferKind.Directory)
                {
                    if (depth == 0 && traversal.InitialChildren is not null) traversal.RetrySizes = new(item.Target);
                    item = await ExpandDirectoryAsync(item, depth, traversal, result, token, earlierChildren);
                }
                plan.Add(item);
            }
            catch (SftpException error) when (error.Failure == SftpFailure.Capacity)
            {
                if (traversal.InitialChildren is not null && !traversal.InitialCapacityReported)
                {
                    traversal.InitialCapacityReported = true;
                    traversal.MarkChildReported(item.Target);
                    result(new(files.Display(item.Target), ErrorKey(error)));
                }
                throw;
            }
            catch (Exception error) when (IsFileError(error) && traversal.HandlesPlanningFailure(item.Target, error))
            {
                traversal.MarkChildReported(item.Target);
                traversal.Run.Failed = true;
                RetryEvidence? sizes = traversal.RetrySizes?.Get(item.Target);
                Plan[]? heldChildren = null;
                if (traversal.RetryChildren is not null || sizes is not null)
                {
                    if (traversal.RetryChildren is { Rows: var children } && sizes is not null)
                    {
                        heldChildren = traversal.RetrySizes!.DescendantFailures(sizes)
                            .Where(child => !children.GetValueOrDefault(child.Target)).ToArray();
                        if (heldChildren.Length == 0) heldChildren = null;
                    }
                    RestorePlanningBudget(traversal, checkpoint, earlierChildren, sizes, heldChildren);
                    item = item with
                    {
                        Children = earlierChildren,
                        Retry = item.Retry with { RetainedSizes = sizes, CoveredFailures = heldChildren, Deferred = true },
                    };
                    if (traversal.RetryChildren is not null) plan.Add(item);
                }
                object? retryId = ReportFailure(item, traversal, result, error, observedSize);
                if (heldChildren is not null)
                    foreach (Plan child in heldChildren)
                    {
                        ReportUnfinished(child, traversal, result, retryId);
                        traversal.MarkChildReported(child.Target);
                    }
                if (traversal.RetryNameCheckFailure is { } failure && ReferenceEquals(failure.Error, error))
                {
                    traversal.RetryNameCheckFailure = null;
                    foreach (TransferPath child in traversal.RetryChildren!.UnreportedAfter(discoveryStart))
                    {
                        traversal.MarkChildReported(child);
                        result(new(files.Display(child), "TransferUnfinished") { RetryId = retryId });
                    }
                }
                if (StopsTraversal(error)) throw;
            }
        }
        return plan.ToArray();
    }

    private static void ChargePlan(TransferPath? source, TransferPath? target, Traversal traversal)
    {
        traversal.Bytes += PathBytes(source) + PathBytes(target) + 256;
        traversal.Entries++;
        CheckPlanningBudget(traversal);
    }

    private TransferPath TargetParent(TransferPath target) => target.ParentPath ?? files.Parent(target);

    private static TransferPath[] CollectLocalReservations(TransferPath parent, IEnumerable<Plan> siblings, Traversal traversal) =>
        siblings.Where(item => !item.RequireNew).Select(item => item.Target).Concat(traversal.ReservedLocalNames(parent))
            .Distinct(TransferPathComparer.Instance).ToArray();

    private static Plan WithAliasReservations(Plan item, TransferPath[] reservations) =>
        item with { Retry = item.Retry with { AliasReservations = reservations } };

    private static long PathBytes(TransferPath? path) =>
        path?.Remote?.LongLength ?? ((path?.Local?.Length ?? 0) + (path?.LocalObservationKey?.Length ?? 0)) * 2L;

    private static void CheckPlanningBudget(Traversal traversal)
    {
        if (traversal.Entries > SftpClient.MaxEntries || traversal.Bytes > 16 * 1024 * 1024)
            throw new SftpException(SftpFailure.Capacity);
    }

    private static void ChargeNames(Plan item, Traversal traversal, bool includeMembers = true)
    {
        string? name = item.Source.Name;
        traversal.Bytes += NameBytes(name);
        if (!ReferenceEquals(name, item.Source.Label)) traversal.Bytes += NameBytes(item.Source.Label);
        if (!ReferenceEquals(name, item.NameKey) && !ReferenceEquals(item.Source.Label, item.NameKey))
            traversal.Bytes += NameBytes(item.NameKey);
        if (includeMembers) ChargeMemberNames(item.Members, traversal);
        CheckPlanningBudget(traversal);
    }

    private static void ChargeMemberNames(string[]? members, Traversal traversal)
    {
        if (members is null) return;
        foreach (string member in members) ChargeMemberName(member, traversal);
    }

    private static void ChargeMemberName(string member, Traversal traversal)
    {
        traversal.Bytes += IntPtr.Size + NameBytes(member);
        CheckPlanningBudget(traversal);
    }

    private static long NameBytes(string? name) => (name?.Length ?? 0) * 2L;

    private void ChargeRetainedPlan(Plan item, Traversal traversal, HashSet<TransferPath> charged)
    {
        if (charged.Add(item.Target))
        {
            ChargePlan(item.Source.Path, item.Target, traversal);
            ChargeNames(item, traversal);
        }
        ChargeRetainedChildren(item.Children, item.Retry.RetainedSizes, traversal, charged, item.Retry.CoveredFailures);
    }

    private void ChargeRetainedChildren(Plan[]? children, RetryEvidence? sizes, Traversal traversal, HashSet<TransferPath> charged,
        Plan[]? coveredFailures = null)
    {
        if (children is not null)
            foreach (Plan child in children) ChargeRetainedPlan(child, traversal, charged);
        if (coveredFailures is not null)
            foreach (Plan child in coveredFailures) ChargeRetainedPlan(child, traversal, charged);
        if (sizes is not null)
            foreach (var (target, size) in sizes.Descendants())
                if (charged.Add(target)) ChargePlan(size?.Source, target, traversal);
    }

    private void RestorePlanningBudget(Traversal traversal, PlanningCheckpoint checkpoint, Plan[]? retained,
        RetryEvidence? sizes = null, Plan[]? coveredFailures = null)
    {
        (traversal.Entries, traversal.Bytes) = (checkpoint.Entries, checkpoint.Bytes);
        if (retained is null && sizes is null && coveredFailures is null && checkpoint.RetryItems == traversal.Run.RetryItems.Count) return;
        var charged = new HashSet<TransferPath>(TransferPathComparer.Instance);
        ChargeRetainedChildren(retained, sizes, traversal, charged, coveredFailures);
        for (int index = checkpoint.RetryItems; index < traversal.Run.RetryItems.Count; index++)
            ChargeRetainedPlan(traversal.Run.RetryItems[index].Plan, traversal, charged);
    }

    private async Task<Plan> ExpandDirectoryAsync(Plan item, int depth, Traversal traversal,
        Action<FileOperationUpdate.Entry> result, CancellationToken token, Plan[]? previous = null)
    {
        TransferItem[] children = await traversal.Run.CheckSourceAsync(item.Source.Path,
            () => traversal.Run.ListObservedAsync(files, item.Source.Path, token));
        Dictionary<TransferPath, (TransferItem Item, SftpException Error)>? conflicts = null;
        bool saveMembers = files.SupportsHistory || item.Expected?.Members is not null;
        if (children.Length > SftpClient.MaxEntries - traversal.Entries)
        {
            if (children.Length != 0) result(new("", FileOperations.Omission));
            throw new SftpException(SftpFailure.Capacity);
        }
        try
        {
            var indexed = item.Expected is { } snapshot ? snapshot.VerifyDirectoryListing(item.Source.Path, children) :
                TransferSnapshot.MergeDirectoryListing(children, traversal.Run.Move || traversal.Run.StopOnFailure ? null : ReportConflict);
            children = indexed.Values.ToArray();
        }
        catch (SftpException error)
        {
            traversal.Run.RecordSourceFailure(item.Source.Path, error);
            throw;
        }
        string[]? members = null;
        if (saveMembers)
        {
            members = new string[children.Length];
            for (int index = 0; index < children.Length; index++)
            {
                members[index] = TransferSnapshot.NameOf(children[index].Path);
                try { ChargeMemberName(members[index], traversal); }
                catch (SftpException error) when (error.Failure == SftpFailure.Capacity)
                {
                    result(new("", FileOperations.Omission));
                    throw;
                }
            }
        }
        var previousByName = previous?.ToDictionary(child => TransferSnapshot.NameOf(child.Source.Path), StringComparer.Ordinal);
        return item with { Retry = item.Retry with { Deferred = false, RetainedSizes = null, CoveredFailures = null }, Children = await PlanAsync(children, item.Target, depth + 1, traversal, result, token,
            expected: item.Expected?.Children, previous: previousByName, conflicts: conflicts, duplicateContents: item.IsDuplicate), Members = members };

        void ReportConflict(TransferItem child, SftpException error)
        {
            (conflicts ??= new(TransferPathComparer.Instance)).Add(child.Path, (child, error));
        }
    }

    private async Task<bool> RunPlansAsync(Plan[] plan, Traversal traversal,
        Func<TransferItem, TransferPath, TransferAttributes, ValueTask<TransferChoice>> conflict,
        Action<FileOperationUpdate.Entry> result, Action<string, long, long?> progress, List<TransferChange> changes, CancellationToken token)
    {
        if (plan.Any(IsLocalDosAlias))
            plan = plan.OrderBy(item => IsLocalDosAlias(item) ? 0 : 1).ToArray();
        bool moved = false;
        for (int index = 0; index < plan.Length; index++)
        {
            Plan item = plan[index];
            if (item.Retry.Deferred || traversal.Reported.Contains(item)) continue;
            bool interruptedByChild = false;
            bool reportRetainedSource = false;
            bool directoryCreated = false;
            Exception? moveFailure = null;
            DirectoryVerification? directoryCheck = item.Retry.DirectoryCheck;
            var readSize = new TransferReadEvidence(null,
                item.Retry.IsRootFile ? item.Source.Attributes.Size ?? item.Retry.PreviousSize : item.Retry.PreviousSize,
                required: item.Expected?.Attributes.Size);
            try
            {
                token.ThrowIfCancellationRequested();
                if (traversal.DestinationFailures.TryGetValue(item, out Exception? destinationFailure))
                {
                    reportRetainedSource = traversal.Run.Move;
                    System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(destinationFailure);
                }
                if (traversal.Run.DestinationAlias is not null)
                    traversal.Run.ThrowIfDestinationChanged(item.Target);
                if (item.Source.Attributes.Kind == TransferKind.File)
                    readSize.Observe(item.Retry.IsRootFile ? item.Retry.ObservedSize : item.Source.Attributes.Size);
                long? plannedSize = readSize.Observed;
                string label = files.Display(item.Target);
                progress(label, 0, plannedSize);
                if (directoryCheck is not null)
                {
                    TransferAttributes? source = await traversal.Run.CheckSourceAsync(item.Source.Path, () =>
                        ReadPathAttributesAsync(item.Source.Path, token, readDirectoryTime: directoryCheck.Source.Modified is not null));
                    traversal.Run.ObserveSourceAttributes(item.Source.Path, directoryCheck.Source, source);
                    if (source is null) throw new SftpException(SftpFailure.Missing);
                    if (!TransferSnapshot.MatchesAttributes(item.Source.Path, directoryCheck.Source, source))
                        throw new SftpException(SftpFailure.SourceChanged);
                    await VerifyTargetDirectoryAsync(item.Target, directoryCheck, traversal.Run, token);
                    ReportDirectoryDone(item);
                    continue;
                }
                TransferAttributes current = await ReadSourceAttributesAsync(item, traversal.Run, token, observed =>
                {
                    if (item.Source.Path.Remote is not null && observed.Kind == TransferKind.Unknown &&
                        item.Source.Attributes.Kind == TransferKind.File) readSize.Observe(observed.Size);
                });
                if (current.Kind == TransferKind.File && item.Source.Attributes.Kind == TransferKind.File)
                {
                    if (!item.Retry.IsRootFile && item.Source.Attributes.LocalIdentity is { } identity && current.LocalIdentity != identity)
                        throw new SftpException(SftpFailure.SourceChanged);
                    readSize.Observe(current.Size);
                    if (readSize.Observed != plannedSize) progress(label, 0, readSize.Observed);
                }
                DateTimeOffset? plannedTime = item.Retry.IsRootFile ? item.Retry.ObservedModified : item.Source.Attributes.Modified;
                if (plannedTime is { } knownTime && current.Modified is { } actualTime && knownTime != actualTime)
                    throw new SftpException(SftpFailure.SourceChanged);
                current = current with { Modified = current.Modified ?? plannedTime };
                if (item.Source.Attributes.Kind != current.Kind ||
                    (traversal.Run.Move || item.Expected is not null) &&
                    !TransferSnapshot.MatchesAttributes(item.Source.Path, item.Expected?.Attributes ?? item.Source.Attributes, current))
                    throw new SftpException(SftpFailure.SourceChanged);
                CopyCommit? commit;
                var children = new List<TransferChange>();
                bool removedChildren = false;
                reportRetainedSource = traversal.Run.Move;
                TransferPath targetDirectory = files.Parent(item.Target);
                if (traversal.Run.Move) traversal.Run.TrackRemoteDirectoryChain(files, targetDirectory);
                traversal.Run.ThrowIfDestinationChanged(targetDirectory);
                if (current.Kind == TransferKind.Directory)
                {
                    traversal.Run.ThrowIfDestinationChanged(item.Target);
                    TransferAttributes? target = traversal.Approved.GetValueOrDefault(item.Target) is { Kind: TransferKind.Directory } verified
                        ? await traversal.Run.CheckDirectoryAsync(item.Target, () => ReadPathAttributesAsync(item.Target, token,
                            destinationRun: traversal.Run), verified)
                        : await traversal.Run.ObservePathAsync(item.Target, () => ReadPathAttributesAsync(item.Target, token,
                            destinationRun: traversal.Run));
                    CheckMutationPaths(item, targetDirectory, traversal.Run);
                    if (target is null)
                    {
                        try
                        {
                            await traversal.Run.ObservePathAsync(item.Target, () => files.CreateAsync(item.Target, token,
                                (parent, rows) =>
                                {
                                    traversal.Run.ObserveRemoteListing(parent, rows);
                                    CheckMutationPaths(item, targetDirectory, traversal.Run);
                                }));
                        }
                        catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
                        {
                            RecordDuplicatePublication(item);
                            throw;
                        }
                        traversal.Run.HistoryObservations?.RecordPublished(item.Target);
                        directoryCreated = true;
                        RecordDuplicatePublication(item);
                        traversal.Run.Modified = true;
                    }
                    else
                    {
                        if (target.Kind != TransferKind.Directory) throw new SftpException(SftpFailure.InvalidName);
                        traversal.Run.ThrowIfLocalDestinationUsed(target);
                        await ApproveReplacementAsync(item, target, traversal);
                        traversal.Run.DescribesChanges = false;
                    }
                    TransferAttributes? created = target;
                    if (created is null && (traversal.Run.Move || traversal.Run.DescribesChanges))
                        created = await ReadCreatedTargetDirectoryAsync(item.Target, traversal.Run, token,
                            readDirectoryTime: traversal.Run.DescribesChanges);
                    if (created is not null)
                    {
                        traversal.Run.RecordRemoteDirectory(item.Target, targetDirectory);
                        if (created.LocalIdentity is { } localIdentity) traversal.Run.RecordLocalDestination(localIdentity);
                    }
                    TransferSnapshot? before = await SnapshotAsync(item.Source.Path, current, traversal, token);
                    try
                    {
                        removedChildren = await RunPlansAsync(item.Children!, traversal, conflict, result, progress, children, token);
                    }
                    catch (Exception error) when (error is OperationCanceledException || IsFileError(error))
                    {
                        // The directory's own creation or merge succeeded before its children were processed.
                        interruptedByChild = true;
                        ReportDirectoryDone(item);
                        if (traversal.Run.Move && error is SftpException { Failure: SftpFailure.UnknownOutcome })
                            traversal.Run.RecordCutSourceOutcome(item.Source.Path, CutSourceOutcome.Unknown);
                        throw;
                    }
                    TransferSnapshot? after = null;
                    if (before is not null && created is not null && traversal.Run.DescribesChanges)
                    {
                        directoryCheck = new(current, created, item.Children!.Length == 0);
                        TransferAttributes finalized = await VerifyTargetDirectoryAsync(item.Target, directoryCheck, traversal.Run, token);
                        after = await SnapshotAsync(item.Target, finalized, traversal, token);
                        before = AddChildren(before, children, source: true, item.Members);
                        if (after is not null) after = AddChildren(after, children, source: false, null);
                    }
                    if (traversal.Run.DescribesChanges && after is null) traversal.Run.DisableHistory();
                    commit = new CopyCommit(created, before, after, current);
                    ReportDirectoryDone(item);
                }
                else
                {
                    commit = await CopyAsync(item, current, readSize,
                        traversal, conflict, result, progress, token);
                    if (commit is not null) RecordDuplicatePublication(item);
                    traversal.Reported.Add(item);
                }
                if (traversal.Run.Move)
                {
                    reportRetainedSource = false;
                    if (await FinishMoveAsync(item, commit, removedChildren, traversal.Run, result, token)) moved = true;
                    else if (commit is not null)
                    {
                        traversal.Run.Failed = true;
                        if (traversal.Run.StopOnFailure) throw new SftpException(SftpFailure.SourceChanged);
                    }
                }
                if (commit is { Before: { } savedSource, After: { } savedTarget } && traversal.Run.DescribesChanges)
                    changes.Add(new TransferChange(item.Source.Path, item.Target, savedSource, savedTarget, children.ToArray()));
            }
            catch (OperationCanceledException)
            {
                foreach (Plan remaining in plan[index..]) ReportTree(remaining, traversal, result);
                throw;
            }
            catch (Exception error) when (IsFileError(error))
            {
                traversal.Run.Failed = true;
                if (!interruptedByChild && error is SftpException { Failure: SftpFailure.UnknownOutcome })
                {
                    traversal.Run.Uncertain = true;
                    traversal.Run.RecordCutSourceOutcome(item.Source.Path, CutSourceOutcome.Unknown);
                }
                Plan? retained = directoryCreated && item.Retry.DuplicateSuffix is not null
                    ? item with { Retry = item.Retry with { DuplicateSuffix = null } } : null;
                object? retryId = !interruptedByChild
                    ? ReportFailure(item, traversal, result, error, readSize.HasConflict ? null : readSize.Value, directoryCheck, retained)
                    : null;
                moveFailure = error;
                if (item.Source.Attributes.Kind == TransferKind.File && error is SftpException { Failure: SftpFailure.UnknownOutcome })
                    reportRetainedSource = false;
                if (item.Children is { } children)
                    foreach (Plan child in children)
                        ReportTree(child, traversal, result, traversal.IsRetry && directoryCheck is null ? retryId : null);
                if (traversal.Run.StopOnFailure || StopsTraversal(error))
                {
                    foreach (Plan remaining in plan[(index + 1)..]) ReportTree(remaining, traversal, result);
                    throw;
                }
            }
            finally
            {
                if (reportRetainedSource)
                    await ReportRetainedSourceAsync(traversal.Run, item.Source.Path, item.Source.Attributes, result, token, moveFailure);
            }
        }
        return moved;

        void ReportDirectoryDone(Plan item)
        {
            result(new(files.Display(item.Target), "TransferDone"));
            traversal.Reported.Add(item);
        }
    }

    private static void RecordDuplicatePublication(Plan item)
    {
        if (item.NameKey is { } name) item.Retry.DuplicateNames?.Record(name);
    }

    private static bool IsLocalDosAlias(Plan item)
        => item.Target.Local is { } local && IsDosAliasName(Path.GetFileName(local));

    internal static bool IsDosAliasName(string? name)
    {
        if (name is null) return false;
        int dot = name.IndexOf('.');
        if (dot >= 0 && (name.Length - dot > 4 || name.LastIndexOf('.') != dot)) return false;
        ReadOnlySpan<char> stem = dot < 0 ? name.AsSpan() : name.AsSpan(0, dot);
        int tilde = stem.LastIndexOf('~');
        return stem.Length <= 8 && tilde > 0 && tilde + 1 < stem.Length &&
            stem[(tilde + 1)..].IndexOfAnyExceptInRange('0', '9') < 0;
    }

    private async Task<TransferAttributes> ReadSourceAttributesAsync(Plan item, TransferRun run, CancellationToken token,
        Action<TransferAttributes> observeStat)
    {
        TransferPath path = item.Source.Path;
        TransferAttributes expected = item.Expected?.Attributes ?? item.Source.Attributes;
        TransferAttributes current = await run.StatSourceAsync(files, path, token, expected)
            ?? throw new SftpException(SftpFailure.Missing);
        observeStat(current);
        if (path.Remote is not null && current.Kind == TransferKind.Unknown)
        {
            current = await run.CheckSourceAsync(path, () => TransferSnapshot.ResolvePathKindAsync(files, path, current,
                item.Source.Attributes.Kind, token, (parent, listToken) => run.ListPathEvidenceAsync(files, parent, listToken)));
            run.ObserveSourceAttributes(path, expected, current);
        }
        run.TrackRemoteDirectoryCandidate(files, path, current);
        return current;
    }

    private async Task<TransferAttributes?> ReadPathAttributesAsync(TransferPath path, CancellationToken token, bool readDirectoryTime = false,
        TransferRun? destinationRun = null)
        => await CompleteTargetAttributesAsync(path, await files.StatAsync(path, token), token, readDirectoryTime,
            list: destinationRun is null ? null : (parent, listToken) => destinationRun.ListPathEvidenceAsync(files, parent, listToken));

    private async Task<TransferAttributes?> CompleteTargetAttributesAsync(TransferPath path, TransferAttributes? attributes,
        CancellationToken token, bool readDirectoryTime = false, TransferFileListings? listings = null,
        Func<TransferPath, CancellationToken, Task<TransferItem[]>>? list = null)
    {
        if (path.Remote is null || attributes is null) return attributes;
        bool requireKind = attributes.Kind == TransferKind.Unknown;
        if (requireKind || attributes is { Kind: TransferKind.File } && (attributes.Size is null || attributes.Modified is null) ||
            (readDirectoryTime && attributes is { Kind: TransferKind.Directory, Modified: null }))
        {
            TransferAttributes? listed = listings is null
                ? await TransferSnapshot.TryReadRemoteListingAsync(files, path, attributes.Kind, token, list, requireKind)
                : await listings.ReadAsync(path, attributes.Kind, token, requireKind);
            attributes = TransferSnapshot.WithListedAttributes(path, attributes, listed);
        }
        if (attributes.Kind == TransferKind.Unknown) throw new SftpException(SftpFailure.SourceChanged);
        return attributes;
    }

    private async Task<TransferAttributes> VerifyTargetDirectoryAsync(TransferPath path, DirectoryVerification check, TransferRun run,
        CancellationToken token)
    {
        TransferAttributes finalized = await ReadCreatedTargetDirectoryAsync(path, run, token, readDirectoryTime: true, check.Created);
        if (check.Empty && check.Created.Modified is { } createdTime)
        {
            if (finalized.Modified is { } finalTime && finalTime != createdTime)
                throw SftpException.PathChangeAt(path, PathChange.Changed, SftpFailure.DestinationChanged);
            finalized = finalized with { Modified = createdTime };
        }
        return finalized;
    }

    private async Task<TransferAttributes> ReadCreatedTargetDirectoryAsync(TransferPath path, TransferRun run,
        CancellationToken token, bool readDirectoryTime, TransferAttributes? expected = null)
    {
        try
        {
            return await run.CheckDirectoryAsync(path, () =>
                ReadPathAttributesAsync(path, token, readDirectoryTime, destinationRun: run), expected);
        }
        catch (SftpException error) when (error.Failure == SftpFailure.SourceChanged &&
            (error.ObservedPathChange != PathChange.None || error.ObservedPath is not null))
        {
            throw SftpException.PathChangeAt(error.ObservedPath ?? path, error.ObservedPathChange, SftpFailure.DestinationChanged);
        }
    }

    private object? ReportFailure(Plan item, Traversal traversal, Action<FileOperationUpdate.Entry> result, Exception error,
        long? readSize = null, DirectoryVerification? directoryCheck = null, Plan? retained = null)
    {
        if (!traversal.Reported.Add(item)) return null;
        if (!item.RequireNew && directoryCheck is null && item.Retry.DirectoryCheck is null && item.Target.Local is not null)
            traversal.FailedLocalTargets.TryAdd(item.Target, item);
        Plan retrySource = retained ?? item;
        Plan retry = directoryCheck is not null
            ? item with { Children = null, Members = null, Retry = new(DirectoryCheck: directoryCheck) }
            : readSize is { } size ? retrySource.WithKnownSize(size) : retrySource;
        if (traversal.IsRetry && error is SftpException
            { Failure: SftpFailure.SourceChanged or SftpFailure.InvalidName or SftpFailure.Missing } sourceFailure)
        {
            TransferPath? changedSource = sourceFailure.Failure == SftpFailure.SourceChanged ? sourceFailure.ObservedPath : null;
            if (item.IsDuplicate && traversal.Run.GetSourceChange(item.Source.Path, out var invalidated) is
                PathChange.Missing or PathChange.Replaced)
                changedSource = invalidated ?? changedSource;
            else if (item.IsDuplicate &&
                DestinationDirectoryFailure(traversal.Run, TargetParent(item.Target), sourceFailure) is
                    { ObservedPath: { } changedDestination } destinationFailure)
                return AddFailure(files.Display(changedDestination), retry, traversal.Run, result, destinationFailure,
                    files.Display(item.Target));
            if (changedSource is not null &&
                (!changedSource.SamePath(item.Source.Path) || item.IsDuplicate && item.Source.Attributes.Kind == TransferKind.Directory))
                return AddRetryResult(files.Display(changedSource), retry, traversal.Run, result, "SftpSourceChanged",
                    destination: files.Display(item.Target));
        }
        TransferPath path = error is SftpException { ObservedPath: { } observed } sftp &&
            (sftp.Failure is SftpFailure.DestinationChanged or SftpFailure.TemporaryMissing or SftpFailure.TemporaryChanged ||
                traversal.Run.StopOnFailure ||
                ReferenceEquals(error, traversal.Run.HistoryObservations?.Conflict))
            ? observed : item.Target;
        string? destination = error is SftpException { Failure: SftpFailure.TemporaryMissing or SftpFailure.TemporaryChanged } ||
            error is SftpException { Failure: SftpFailure.DestinationChanged } && !path.SamePath(item.Target)
            ? files.Display(item.Target) : null;
        return AddFailure(files.Display(path), retry, traversal.Run, result, error, destination);
    }

    private static object? AddFailure(string label, Plan retry, TransferRun run,
        Action<FileOperationUpdate.Entry> result, Exception error, string? destination = null) =>
        AddRetryResult(label, retry, run, result, ErrorKey(error),
            allowRetry: error is not SftpException { Failure: SftpFailure.UnknownOutcome }, destination: destination);

    private static object? AddRetryResult(string label, Plan retry, TransferRun run,
        Action<FileOperationUpdate.Entry> result, string reason, bool allowRetry = true, string? destination = null)
    {
        var failure = new FileOperationUpdate.Entry(label, reason, Destination: destination);
        if (allowRetry && !run.Move && !run.StopOnFailure)
        {
            object id = new();
            run.RetryItems.Add(new(retry, id));
            failure = failure with { RetryId = id };
        }
        result(failure);
        return failure.RetryId;
    }

    internal void ReportDuplicateNameFailure(TransferItem item, TransferPath directory, TransferSnapshot expected, string suffix,
        TransferRun run, Action<FileOperationUpdate.Entry> result, Exception error)
    {
        run.Failed = true;
        if (IsRejectedDuplicateName(error))
        {
            result(new(item.Label, DestinationNameErrorKey(error)));
            return;
        }
        AddFailure(item.Label, DuplicateRetry(item, directory, expected, suffix, run), run, result, error);
    }

    internal void ReportUnfinishedDuplicate(TransferItem item, TransferPath directory, TransferSnapshot expected, string suffix,
        TransferRun run, Action<FileOperationUpdate.Entry> result)
    {
        Plan retry;
        try { retry = DuplicateRetry(item, directory, expected, suffix, run); }
        catch (Exception error) when (IsFileError(error))
        {
            result(new(item.Label, DestinationNameErrorKey(error)));
            return;
        }
        AddRetryResult(item.Label, retry, run, result, "TransferUnfinished");
    }

    private Plan DuplicateRetry(TransferItem item, TransferPath directory, TransferSnapshot expected, string suffix, TransferRun run) =>
        new(item, files.Child(directory, item.Name ?? throw new SftpException(SftpFailure.InvalidName)), RequireNew: true, Expected: expected,
            Retry: new() { DuplicateSuffix = suffix, DuplicateNames = run.DuplicateNames }) { IsDuplicate = true };

    internal async Task<HashSet<string>> ReadDuplicateNamesAsync(TransferPath directory, TransferRun run, CancellationToken token,
        IEnumerable<string>? reserved = null)
    {
        run.ThrowIfDestinationChanged(directory);
        var comparer = await run.GetDestinationNameComparerAsync(files, directory, token);
        var used = new HashSet<string>(reserved ?? [], comparer);
        if (directory.Remote is null) return used;

        string?[] names = await run.CheckSourceAsync(directory, () =>
            files.ListRemoteNamesAsync(directory, token, run.ObserveRemoteListing));
        run.ThrowIfDestinationChanged(directory);
        run.Budget.CheckNameInventory(names);
        foreach (string? name in names)
        {
            token.ThrowIfCancellationRequested();
            if (name is not null) used.Add(name);
        }
        return used;
    }

    internal async Task<string> FindDuplicateNameAsync(TransferItem item, TransferPath directory, string suffix,
        HashSet<string> used, TransferRun run, CancellationToken token)
    {
        string original = item.Name!;
        int dot = item.Attributes.Kind == TransferKind.File ? original.LastIndexOf('.') : -1;
        string stem = dot > 0 ? original[..dot] : original;
        string extension = dot > 0 ? original[dot..] : "";
        for (int number = 1; number <= SftpClient.MaxEntries; number++)
        {
            string sequence = number == 1 ? "" : " (" + number.ToString(CultureInfo.InvariantCulture) + ")";
            string name = stem + suffix + sequence + extension;
            TransferPath path = files.Child(directory, name);
            run.ThrowIfDestinationChanged(directory);
            if (used.Contains(name) || await run.ObservePathAsync(path, () => files.StatAsync(path, token)) is not null) continue;
            if (directory.Remote is not null)
                await run.ResolveDirectoryAsync(files, directory, token);
            used.Add(name);
            return name;
        }
        throw new SftpException(SftpFailure.Capacity);
    }

    private async Task<CopyCommit?> CopyAsync(Plan item, TransferAttributes current, TransferReadEvidence readSize, Traversal traversal,
        Func<TransferItem, TransferPath, TransferAttributes, ValueTask<TransferChoice>> conflict,
        Action<FileOperationUpdate.Entry> result, Action<string, long, long?> progress, CancellationToken token)
    {
        string label = files.Display(item.Target);
        TransferPath targetDirectory = files.Parent(item.Target);
        TransferAttributes expected = current with { Size = readSize.Observed };
        TransferAttributes? approval = await CheckCopyDestinationAsync(() => traversal.Run.CheckSourceAsync(item.Target, () =>
            ReadPathAttributesAsync(item.Target, token, destinationRun: traversal.Run)));
        traversal.Run.ThrowIfLocalDestinationUsed(approval);
        if (approval is null) InvalidateOverwriteApproval();
        if (approval is not null && !await ApproveAsync(approval)) { result(new(label, "TransferSkipped")); return null; }
        TransferPath temporary = files.Child(targetDirectory, $".tabtty-{Guid.NewGuid():N}.part");
        bool publicationRequested = false;
        using var detail = reserveUnresolved?.Invoke(files.Display(temporary), label);
        StageCreation? creation = null;
        Exception? copyFailure = null;
        long? stagedBytes = null;
        TransferAttributes? cleanupEvidence = null;
        bool preserveStage = false;
        bool needsReapproval = false;
        TransferAttributes? changedTarget = null;
        try
        {
            TransferSnapshot? source = item.Expected ?? await traversal.Run.CheckSourceAsync(item.Source.Path, () =>
                SnapshotAsync(item.Source.Path, expected, traversal, token, readSize, failIfMissing: true,
                    observeListing: ObserveCopyListing));
            if (readSize.Observed != expected.Size) progress(label, 0, readSize.Observed);
            expected = expected with { Size = readSize.Observed, Modified = source?.Attributes.Modified ?? expected.Modified };
            StagedCopy copy;
            try
            {
                CheckMutationPaths(item, targetDirectory, traversal.Run);
                copy = await files.StageAsync(item.Source.Path, temporary, expected,
                    (count, total) => progress(label, count, total), state => creation = state, token, readSize,
                    ObserveSourceBeforeCopyMutation, traversal.IsRetry ? ObserveDestinationBeforeCopyMutation : null);
            }
            catch (SftpException error) when (error.ObservedPathChange != PathChange.None)
            {
                traversal.Run.RecordSourceFailure(item.Source.Path, error);
                throw;
            }
            catch (Exception error) when (creation is null && item.Source.Path.Local is not null && IsLocalPathMissing(error))
            {
                throw new SftpException(SftpFailure.Missing, error);
            }
            stagedBytes = copy.Bytes;
            bool metadataWarning = copy.MetadataWarning;
            DateTimeOffset? appliedModified = copy.AppliedModified;
            TransferAttributes? staged = (source is not null || !metadataWarning &&
                (traversal.Run.Move || temporary.Remote is not null && appliedModified.HasValue))
                ? await ReadStageAsync() : null;
            if (appliedModified is { } initialTime && staged?.Modified is { } initialReadback &&
                initialReadback != StagedTime(initialTime))
                metadataWarning = true;
            var stageRead = new TransferReadEvidence(staged?.Size);
            TransferSnapshot? target;
            try
            {
                target = staged is not null && source is not null
                    ? await CheckCopyDestinationAsync(() => SnapshotAsync(temporary, staged, traversal, token, stageRead, failIfMissing: true,
                        observeListing: ObserveCopyListing)) : null;
                if (item.Expected is { Fingerprint: not null } && target is null)
                {
                    if (staged is null) throw new SftpException(SftpFailure.SourceChanged);
                    target = await CheckCopyDestinationAsync(() => TransferSnapshot.CaptureAsync(files, temporary, staged, token,
                        stageRead, ObserveCopyListing));
                }
            }
            catch (Exception error) when (FileDisappearedOrChanged(error) && StageAffected(error))
            {
                if (LocalPublicationDirectoryFailure(temporary, error) is { } directoryFailure) throw directoryFailure;
                preserveStage = true;
                if (TemporaryPathFailure(error) is { } stageFailure) throw stageFailure;
                throw;
            }
            finally
            {
                // Observations from the handle still constrain cleanup if hashing never finishes.
                if (cleanupEvidence is { Modified: null } saved && stageRead.Modified is { } readTime)
                    cleanupEvidence = saved with { Modified = readTime };
            }
            if (target?.Fingerprint is { } fingerprint && !fingerprint.AsSpan().SequenceEqual(source!.Fingerprint))
            {
                preserveStage = true;
                throw new SftpException(SftpFailure.SourceChanged);
            }
            if (target is not null) staged = CheckStage(target.Attributes);
            else if (staged is not null && stageRead.Modified is { } readTime)
                staged = CheckStage(staged with { Modified = readTime });
            if (!metadataWarning && appliedModified is { } expectedTime)
                metadataWarning = await HasTimeMismatchAsync(expectedTime, target?.Attributes.Modified ?? staged?.Modified);
            if (traversal.Run.DescribesChanges && target is null) traversal.Run.DisableHistory();
            while (true)
            {
                long? previousSize = readSize.Observed;
                await traversal.Run.CheckSourceAsync(item.Source.Path, () =>
                    files.RecheckAsync(item.Source.Path, expected, copy.Bytes, token, readSize));
                if (previousSize != readSize.Observed) progress(label, copy.Bytes, readSize.Observed);
                if (!metadataWarning && readSize.Modified is { } lateTime && lateTime != appliedModified)
                {
                    try
                    {
                        var stageBeforeTime = cleanupEvidence ?? new TransferAttributes(TransferKind.File, copy.Bytes, null);
                        CheckMutationPaths(item, targetDirectory, traversal.Run);
                        metadataWarning = !await CheckCopyDestinationAsync(() => files.TrySetStagedTimeAsync(temporary, stageBeforeTime,
                            lateTime, observed => CheckStage(observed, allowUnknownKind: true), token, ObserveDestinationBeforeCopyMutation));
                    }
                    catch (Exception error) when (FileDisappearedOrChanged(error) && StageAffected(error))
                    { preserveStage = true; throw; }
                    appliedModified = lateTime;
                    if (!metadataWarning)
                    {
                        TransferAttributes latest = await ReadStageAsync(timeChanged: true);
                        metadataWarning = await HasTimeMismatchAsync(lateTime, latest.Modified);
                    }
                    continue;
                }
                CheckMutationPaths(item, targetDirectory, traversal.Run);
                if (needsReapproval)
                {
                    needsReapproval = false;
                    InvalidateOverwriteApproval();
                    if (changedTarget is { } replacement)
                    {
                        if (!await ApproveAsync(replacement)) { result(new(label, "TransferSkipped")); return null; }
                        approval = replacement;
                    }
                    changedTarget = null;
                    continue;
                }
                TransferAttributes? now;
                try
                {
                    TransferAttributes? direct = await StatPublicationPathAsync(item.Target);
                    now = await CheckCopyDestinationAsync(() => CompleteTargetAttributesAsync(item.Target, direct, token,
                        list: (parent, listToken) => TransferSnapshot.ReadObservedListingAsync(
                            files, parent, listToken, (directory, rows) => ObservePublicationListing(directory, rows, direct),
                            pathEvidenceOnly: true)));
                }
                catch (OverwriteTargetChangedException)
                {
                    continue;
                }
                traversal.Run.ThrowIfLocalDestinationUsed(now);
                if (now is not null && !MatchesOverwriteApproval(item.Target, approval, now))
                {
                    if (!await ApproveAsync(now)) { result(new(label, "TransferSkipped")); return null; }
                    approval = now;
                    continue;
                }
                if (now is null)
                    InvalidateOverwriteApproval();
                else if (item.Target.Remote is not null)
                    approval = TransferSnapshot.MergeAttributes(approval!, now);
                token.ThrowIfCancellationRequested();
                CheckMutationPaths(item, targetDirectory, traversal.Run);
                if (item.Target.Local is not null)
                {
                    publicationRequested = true;
                    if (!await CheckCopyDestinationAsync(() => files.TryCommitLocalAsync(temporary, item.Target, now, token)))
                    {
                        publicationRequested = false;
                        InvalidateOverwriteApproval();
                        continue;
                    }
                }
                else
                {
                    try
                    {
                        TransferAttributes ready = await ReadStageAsync();
                        if (appliedModified is { } intended && ready.Modified != StagedTime(intended))
                            metadataWarning = true;
                        token.ThrowIfCancellationRequested();
                        CheckMutationPaths(item, targetDirectory, traversal.Run);
                        if (needsReapproval) continue;
                        publicationRequested = true;
                        await files.PublishStagedAsync(temporary, item.Target, now is not null,
                            (parent, rows) => ObservePublicationListing(parent, rows), token);
                    }
                    catch (OverwriteTargetChangedException)
                    {
                        publicationRequested = false;
                        continue;
                    }
                    catch (SftpException error) when (now is null && error.Failure == SftpFailure.ServerError)
                    {
                        publicationRequested = false;
                        if (await CheckCopyDestinationAsync(() => files.StatAsync(item.Target, token)) is not null) continue;
                        throw;
                    }
                    catch (SftpException error)
                    {
                        if (ObserveCopyDestinationFailure(error) is { } failure) throw failure;
                        throw;
                    }
                }
                creation = null;
                traversal.Run.HistoryObservations?.RecordPublished(item.Target);
                traversal.Run.Modified = true;
                if ((temporary.StagedLocalIdentity ?? cleanupEvidence?.LocalIdentity) is { } publishedIdentity)
                    traversal.Run.RecordLocalDestination(publishedIdentity);
                if (now is not null) traversal.Run.DescribesChanges = false;
                detail?.Dispose();
                result(new(label, metadataWarning ? "TransferMetadataWarning" : "TransferDone"));
                TransferAttributes verifiedSource = expected with
                {
                    Size = readSize.Value ?? copy.Bytes,
                    Modified = readSize.Modified ?? expected.Modified,
                };
                if (source is not null)
                    source = source with { Attributes = verifiedSource };
                if (target is not null && cleanupEvidence is { } published)
                    target = target with { Attributes = published };
                return new CopyCommit(metadataWarning ? null : cleanupEvidence, source, target, verifiedSource);
            }
        }
        catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
        {
            if (publicationRequested) RecordDuplicatePublication(item);
            detail?.Dispose();
            if (creation == StageCreation.Unconfirmed)
            {
                traversal.Reported.Add(item);
                result(new(label, "TransferTemporaryCreationUnknown") { TemporaryPath = files.Display(temporary) });
            }
            else if (creation == StageCreation.Confirmed) ReportTemporary();
            creation = null;
            throw;
        }
        catch (Exception error) when (error is OperationCanceledException || IsFileError(error))
        {
            // The owned stage is gone. A later entry at this name must be left alone.
            if (error is SftpException { Failure: SftpFailure.TemporaryMissing, ObservedPathChange: PathChange.Missing,
                ObservedPath: { } missing } && missing.SamePath(temporary))
                creation = null;
            copyFailure = error;
            if (error is SftpException { ObservedPath: not null } observed)
            {
                TransferRun run = traversal.Run;
                run.RecordSourceFailure(item.Source.Path, observed);
                if (traversal.IsRetry && !item.IsDuplicate &&
                    run.GetSourceChange(item.Source.Path) is not (PathChange.Missing or PathChange.Replaced) &&
                    DestinationDirectoryFailure(run, targetDirectory, observed) is { } failure)
                {
                    copyFailure = failure;
                    throw failure;
                }
            }
            throw;
        }
        finally
        {
            if (creation == StageCreation.Confirmed)
            {
                detail?.Dispose();
                try
                {
                    if (traversal.Run.GetSourceChange(temporary) is PathChange.Missing or PathChange.Replaced)
                        ReportTemporary();
                    else if (await files.StatAsync(temporary, CancellationToken.None) is { } remaining)
                    {
                        long? minimum = stagedBytes ?? temporary.StagedWrittenBytes;
                        long? maximum = stagedBytes ?? temporary.StagedWriteLimit ?? readSize.ReadLimit;
                        if (preserveStage || temporary.Local is not null && remaining.Kind != TransferKind.File) ReportTemporary();
                        else
                        {
                            var constraints = new StagedCleanup(cleanupEvidence ?? remaining, minimum, maximum);
                            if (temporary.Remote is not null)
                                constraints = constraints.WithObservation(remaining) with
                                { ObserveParentListing = traversal.Run.ObserveRemoteListing };
                            await files.DeleteStagedAsync(temporary, constraints, CancellationToken.None);
                        }
                    }
                }
                catch (Exception error) when (IsFileError(error))
                {
                    traversal.Run.RecordSourceFailure(temporary, error);
                    if (error is SftpException { Failure: SftpFailure.UnknownOutcome })
                    {
                        traversal.Reported.Add(item);
                        if (copyFailure is not null)
                            result(new(label, copyFailure is OperationCanceledException ? "TransferUnfinished" : ErrorKey(copyFailure)));
                        ReportTemporary();
                        throw;
                    }
                    ReportTemporary();
                }
            }
        }

        void InvalidateOverwriteApproval()
        {
            approval = null;
            traversal.Approved.Remove(item.Target);
        }

        void ObserveCopyListing(TransferPath parent, TransferItem[] rows) => ObserveCopyListingWithTarget(parent, rows, null);

        void ObserveCopyListingWithTarget(TransferPath parent, TransferItem[] rows, TransferAttributes? directTarget)
        {
            traversal.Run.ObserveRemoteListing(parent, rows);
            if (item.Target.Remote is null || !parent.SamePath(targetDirectory)) return;

            // An overwrite approval cannot resolve an inconsistent observation of the staged file.
            if (stagedBytes.HasValue)
            {
                try
                {
                    if (TransferSnapshot.ReadListedAttributes(temporary, rows) is not { } listedStage)
                    {
                        throw StageMissing();
                    }
                    CheckStage(listedStage, allowUnknownKind: true);
                }
                catch (SftpException error) when (FileDisappearedOrChanged(error))
                {
                    preserveStage = true;
                    if (error.Failure == SftpFailure.SourceChanged && error.ObservedPath?.SamePath(temporary) == true)
                        throw SftpException.PathChangeAt(temporary, error.ObservedPathChange, SftpFailure.TemporaryChanged);
                    throw;
                }
            }
            if (approval is not { } approved) return;
            TransferAttributes? listedTarget;
            try { listedTarget = TransferSnapshot.ReadListedAttributes(item.Target, rows); }
            catch (SftpException error) when (FileDisappearedOrChanged(error))
            {
                throw SftpException.PathChangeAt(item.Target, error.ObservedPathChange, SftpFailure.DestinationChanged);
            }
            if (listedTarget is not null && directTarget is not null)
                TransferSnapshot.TryMergeListing(ref listedTarget, directTarget);
            if (listedTarget is not null && (needsReapproval ? changedTarget : approved) is { } baseline &&
                TransferSnapshot.ReconcileObservedAttributes(item.Target, ref baseline, listedTarget) == PathChange.None)
            {
                if (needsReapproval) changedTarget = baseline;
                else approval = baseline;
                return;
            }
            needsReapproval = true;
            changedTarget = listedTarget is { Kind: TransferKind.Unknown }
                ? listedTarget with { Kind = approved.Kind } : listedTarget;
        }

        void ObserveSourceBeforeCopyMutation(TransferPath parent, TransferItem[] rows)
        {
            ObserveCopyListing(parent, rows);
            CheckMutationPaths(item, targetDirectory, traversal.Run);
        }

        void ObserveDestinationBeforeCopyMutation(TransferPath parent, TransferItem[] rows)
        {
            ObserveCopyListing(parent, rows);
            CheckMutationPaths(item, targetDirectory, traversal.Run, destinationFirst: traversal.IsRetry);
        }

        void ObservePublicationListing(TransferPath parent, TransferItem[] rows, TransferAttributes? directTarget = null)
        {
            ObserveCopyListingWithTarget(parent, rows, directTarget);
            CheckMutationPaths(item, targetDirectory, traversal.Run, destinationFirst: traversal.IsRetry);
            if (needsReapproval) throw new OverwriteTargetChangedException();
        }

        bool StageAffected(Exception error)
        {
            if (error is not SftpException { ObservedPath: { } changed } sftp ||
                sftp.Failure != SftpFailure.DestinationChanged &&
                !ReferenceEquals(error, traversal.Run.HistoryObservations?.Conflict)) return true;
            if (temporary.SamePath(changed)) return true;
            return temporary.Remote is { } path && changed.Remote is { } ancestor &&
                TransferPath.IsRemotePathOrDescendant(path, ancestor);
        }

        async ValueTask<bool> ApproveAsync(TransferAttributes existing)
        {
            if (existing.Kind != TransferKind.File) throw new SftpException(SftpFailure.InvalidName);
            await ApproveReplacementAsync(item, existing, traversal);
            TransferAttributes sourceAttributes = current with { Size = readSize.Observed, Modified = readSize.Modified ?? current.Modified };
            TransferChoice choice = await conflict(item.Source with { Attributes = sourceAttributes }, item.Target, existing);
            token.ThrowIfCancellationRequested();
            if (choice == TransferChoice.Cancel) throw new OperationCanceledException();
            return choice == TransferChoice.Overwrite;
        }

        DateTimeOffset StagedTime(DateTimeOffset time) => temporary.Remote is null ? time :
            DateTimeOffset.FromUnixTimeSeconds(time.ToUnixTimeSeconds());

        async Task<TransferAttributes> ReadStageAsync(bool timeChanged = false)
        {
            try
            {
                if (await StatPublicationPathAsync(temporary) is not { } observed)
                    throw StageMissing();
                if (temporary.Remote is null || observed.Kind != TransferKind.Unknown)
                    return CheckStage(observed, timeChanged);

                CheckStage(observed, timeChanged, allowUnknownKind: true);
                return CheckStage(await TransferSnapshot.RequirePathKindAsync(files, temporary, observed, TransferKind.File, token,
                    ListStagedParentAsync));
            }
            catch (Exception error) when (FileDisappearedOrChanged(error) && StageAffected(error))
            { preserveStage = true; throw; }
        }

        async Task<TransferAttributes?> StatPublicationPathAsync(TransferPath path)
        {
            try { return await CheckCopyDestinationAsync(() => files.StatAsync(path, token)); }
            catch (SftpException error) when (LocalPublicationDirectoryFailure(path, error) is { } failure)
            {
                throw failure;
            }
        }

        async Task<T> CheckCopyDestinationAsync<T>(Func<Task<T>> check)
        {
            try { return await check(); }
            catch (SftpException error)
            {
                if (ObserveCopyDestinationFailure(error) is { } failure) throw failure;
                throw;
            }
        }

        SftpException? ObserveCopyDestinationFailure(SftpException error)
        {
            if (!traversal.IsRetry || error is not { ObservedPath: not null,
                ObservedPathChange: PathChange.Missing or PathChange.Replaced }) return null;
            traversal.Run.RecordSourceFailure(item.Target, error);
            return DestinationDirectoryFailure(traversal.Run, targetDirectory, error);
        }

        // Windows checks the parent chain before consulting the staged or final entry.
        static SftpException? LocalPublicationDirectoryFailure(TransferPath path, Exception error) =>
            path.Local is not null &&
            error is SftpException { ObservedPath: { Local: not null } changed,
                ObservedPathChange: PathChange.Missing or PathChange.Replaced } observed && !changed.SamePath(path)
                ? SftpException.PathChangeAt(changed, observed.ObservedPathChange, SftpFailure.DestinationChanged)
                : null;

        TransferAttributes CheckStage(TransferAttributes observed, bool timeChanged = false, bool allowUnknownKind = false)
        {
            TransferAttributes? previous = timeChanged && cleanupEvidence is { } saved
                ? saved with { Modified = null } : cleanupEvidence;
            TransferAttributes? reconciled = observed;
            if (observed.Kind != TransferKind.File && !(allowUnknownKind && observed.Kind == TransferKind.Unknown) ||
                observed.Size is { } size && size != stagedBytes ||
                previous?.LocalIdentity is { } id && observed.LocalIdentity != id ||
                previous is not null && !TransferSnapshot.TryMergeListing(ref reconciled, previous))
            {
                preserveStage = true;
                throw SftpException.PathChangeAt(temporary, PathChange.Changed, SftpFailure.TemporaryChanged);
            }
            cleanupEvidence = TransferSnapshot.WithRemoteFileSize(temporary, reconciled!, stagedBytes);
            return cleanupEvidence;
        }

        SftpException StageMissing() =>
            SftpException.PathChangeAt(temporary, PathChange.Missing, SftpFailure.TemporaryMissing);

        SftpException? TemporaryPathFailure(Exception error) =>
            error is SftpException { Failure: SftpFailure.SourceChanged or SftpFailure.Missing,
                ObservedPathChange: not PathChange.None } observed &&
            (observed.ObservedPath is null || observed.ObservedPath.SamePath(temporary))
                ? SftpException.PathChangeAt(temporary, observed.ObservedPathChange,
                    observed.ObservedPathChange == PathChange.Missing ? SftpFailure.TemporaryMissing : SftpFailure.TemporaryChanged)
                : null;

        async Task<bool> HasTimeMismatchAsync(DateTimeOffset intended, DateTimeOffset? observed)
        {
            if (observed is null && temporary.Remote is not null)
            {
                try
                {
                    await CheckCopyDestinationAsync(() => files.ReadRemoteHandleAttributesAsync(temporary, token, ObserveStageHandle,
                        ObserveCopyListing));
                    observed = cleanupEvidence?.Modified;
                    if (observed is null && await TransferSnapshot.TryReadRemoteFileListingAsync(files, temporary, token,
                        ListStagedParentAsync) is { } listed)
                        observed = CheckStage(listed, allowUnknownKind: true).Modified;
                }
                catch (Exception error) when (FileDisappearedOrChanged(error) && StageAffected(error))
                {
                    preserveStage = true;
                    if (TemporaryPathFailure(error) is { } stageFailure) throw stageFailure;
                    throw;
                }
            }
            return observed is { } actual && actual != StagedTime(intended);
        }

        void ObserveStageHandle(TransferAttributes handle)
        {
            CheckStage(handle, allowUnknownKind: cleanupEvidence is { Kind: TransferKind.File });
        }

        Task<TransferItem[]> ListStagedParentAsync(TransferPath parent, CancellationToken listToken)
            => CheckCopyDestinationAsync(() => TransferSnapshot.ReadObservedListingAsync(files, parent, listToken, ObserveCopyListing,
                pathEvidenceOnly: true));

        void ReportTemporary()
        {
            traversal.Run.Uncertain = true;
            result(new(files.Display(temporary), "TransferTemporaryRemains", Destination: label));
        }
    }

    private static void CheckMutationPaths(Plan item, TransferPath destinationDirectory, TransferRun run, bool destinationFirst = false)
    {
        run.ThrowIfHistoryChanged();
        if (destinationFirst) run.ThrowIfDestinationChanged(destinationDirectory);
        run.ThrowIfSourceChanged(item.Source.Path);
        if (!destinationFirst) run.ThrowIfDestinationChanged(destinationDirectory);
    }

    private static SftpException? DestinationDirectoryFailure(TransferRun run, TransferPath directory, SftpException error) =>
        error is { Failure: SftpFailure.SourceChanged or SftpFailure.InvalidName or SftpFailure.Missing,
            ObservedPath: { } path, ObservedPathChange: PathChange.Missing or PathChange.Replaced } &&
        run.ChangedDestinationDirectory(directory) is { } changed && changed.SamePath(path)
            ? SftpException.PathChangeAt(changed, error.ObservedPathChange, SftpFailure.DestinationChanged) : null;

    private sealed class OverwriteTargetChangedException : Exception { }

    internal static bool FileDisappearedOrChanged(Exception error) =>
        error is SftpException { Failure: SftpFailure.SourceChanged } || IsKnownPathChange(error);

    internal static PathChange GetPathChange(Exception error) => error switch
    {
        SftpException { ObservedPathChange: not PathChange.None } observed => observed.ObservedPathChange,
        SftpException { Failure: SftpFailure.Missing } => PathChange.Missing,
        _ => IsLocalPathMissing(error) ? PathChange.Missing : PathChange.None,
    };

    internal static bool IsKnownPathChange(Exception error) => GetPathChange(error) != PathChange.None;

    internal static bool IsLocalPathMissing(Exception error) => error is FileNotFoundException or DirectoryNotFoundException
        or IOException { InnerException: System.ComponentModel.Win32Exception { NativeErrorCode: 2 or 3 } };

    internal static bool IsAccessDenied(Exception error) => error is UnauthorizedAccessException
        or SftpException { Failure: SftpFailure.Permission }
        or IOException { InnerException: System.ComponentModel.Win32Exception { NativeErrorCode: 5 } }
        || error.HResult == unchecked((int)0x80070005);

    private async Task<bool> FinishMoveAsync(Plan item, CopyCommit? commit, bool removedChildren, TransferRun run,
        Action<FileOperationUpdate.Entry> result, CancellationToken token)
    {
        var source = item.Source;
        TransferAttributes sourceAttributes = commit?.Source ?? source.Attributes;
        string path = files.Display(source.Path);
        TransferPath destinationDirectory = files.Parent(item.Target);
        bool deletingSource = false;
        bool checkingDestination = false;
        SftpException? destinationFailure = null;
        TransferAttributes? verifiedDestination = null;
        try
        {
            if (commit?.Staged is not { } staged)
            {
                await ReportRetainedSourceAsync(run, source.Path, sourceAttributes, result, token);
                return false;
            }
            // A directory's publication timestamp can change while its own children are copied.
            verifiedDestination = staged.Kind == TransferKind.Directory
                ? staged with { Modified = commit.After?.Attributes.Modified ?? (item.Children!.Length == 0 ? staged.Modified : null) }
                : staged;
            if (source.Attributes.Kind == TransferKind.Directory && !await SourceDirectoryIsEmptyAsync())
            {
                await ReportRetainedSourceAsync(run, source.Path, sourceAttributes, result, token);
                return false;
            }
            checkingDestination = true;
            CheckMoveDestination();
            if (await ReadMatchingDestinationAsync(staged) is not { } initial)
            {
                await ReportRetainedSourceAsync(run, source.Path, sourceAttributes, result, token);
                return false;
            }
            ObserveDestinationAttributes(initial);
            if (source.Attributes.Kind == TransferKind.File)
            {
                checkingDestination = false;
                if (commit.Before is not null)
                    sourceAttributes = await run.VerifySourceAsync(files, commit.Before, source.Path, token, observeListing: ObserveMoveListing);
                checkingDestination = true;
                TransferAttributes? listed = null;
                if (item.Target.Remote is not null)
                {
                    listed = await TransferSnapshot.TryReadRemoteListingAsync(files, item.Target, TransferKind.File,
                        token, ListDestinationAsync, requireKind: true)
                        ?? throw new SftpException(SftpFailure.SourceChanged);
                    // Retain earlier metadata without treating the first LSTAT as a kind reported by the listing.
                    listed = TransferSnapshot.WithListedAttributes(item.Target, initial, listed) with { Kind = listed.Kind };
                }
                TransferAttributes? destination = commit.After is not null
                    ? await commit.After.VerifyAsync(files, item.Target, token, listed, retainSavedAttributes: false,
                        observeListing: ObserveMoveListing)
                    : await files.StatAsync(item.Target, token);
                if (destination is not null && commit.After is null && item.Target.Remote is not null)
                    destination = TransferSnapshot.WithListedAttributes(item.Target, destination, listed);
                if (destination is not { Kind: TransferKind.File })
                    throw DestinationFailure(item.Target, TransferSnapshot.ObservePathChange(verifiedDestination, destination));
                if (commit.After is null && item.Target.Remote is not null)
                {
                    if (destination.Size is null || destination.Modified is null)
                        destination = TransferSnapshot.WithListedAttributes(item.Target, destination,
                            await files.ReadRemoteHandleAttributesAsync(item.Target, token, observe: null,
                                ObserveMoveListing));
                }
                DateTimeOffset? expectedTime = sourceAttributes.Modified;
                if (expectedTime is { } time && item.Target.Remote is not null)
                    expectedTime = DateTimeOffset.FromUnixTimeSeconds(time.ToUnixTimeSeconds());
                if (sourceAttributes.Size is null || expectedTime is null)
                    throw new SftpException(SftpFailure.SourceChanged);
                if (destination.Size != sourceAttributes.Size || destination.Modified != expectedTime ||
                    !TransferSnapshot.MatchesAttributes(item.Target, staged, destination) ||
                    item.Target.Local is not null && destination.LocalIdentity != staged.LocalIdentity)
                    throw DestinationFailure(item.Target, TransferSnapshot.ObservePathChange(verifiedDestination, destination));
                ObserveDestinationAttributes(destination);
            }
            CheckMoveDestination();
            checkingDestination = false;
            run.ThrowIfSourceChanged(source.Path);
            run.ThrowIfHistoryChanged();
            token.ThrowIfCancellationRequested();
            deletingSource = true;
            TransferAttributes removal = removedChildren ? sourceAttributes.AfterRemovingChildren() : sourceAttributes;
            removal = run.WithObservedModified(source.Path, removal);
            await files.DeleteMovedSourceAsync(source.Path, removal, token,
                contentVerified: commit.Before?.Fingerprint is not null, (parent, rows) =>
                {
                    ObserveMoveListing(parent, rows);
                    run.ThrowIfHistoryChanged();
                    run.ThrowIfSourceChanged(source.Path);
                }, attributes =>
                {
                    run.ObserveHistoryMutationAttributes(source.Path, attributes);
                    CheckMoveDestination();
                });
            run.RecordConfirmedRemoval(files, source.Path);
            run.RecordCutSourceMoved(source.Path);
            result(new(path, "TransferMoved"));
            return true;
        }
        catch (OperationCanceledException)
        {
            await ReportRetainedSourceAsync(run, source.Path, sourceAttributes, result, token);
            throw;
        }
        catch (Exception error) when (IsFileError(error))
        {
            if (error is SftpException { ObservedPath: { } conflictedPath } &&
                ReferenceEquals(error, run.HistoryObservations?.Conflict))
            {
                result(new(files.Display(conflictedPath), ErrorKey(error)));
                await ReportRetainedSourceAsync(run, source.Path, sourceAttributes, result, token, error);
                throw;
            }
            // The provider raises UnknownOutcome when it cannot tell whether an issued deletion took effect.
            bool unknown = error is SftpException { Failure: SftpFailure.UnknownOutcome };
            TransferPath? observedPath = (error as SftpException)?.ObservedPath;
            string failedPath = observedPath is not null ? files.Display(observedPath) : checkingDestination ? files.Display(item.Target) : path;
            bool destinationChanged = ReferenceEquals(error, destinationFailure) ||
                checkingDestination && error is SftpException { Failure: SftpFailure.SourceChanged, ObservedPathChange: not PathChange.None };
            result(new(failedPath, destinationChanged ? "SftpDestinationChanged" : ErrorKey(error),
                unknown && deletingSource ? FileMutation.Delete : null));
            if (deletingSource || checkingDestination && error is SftpException { ObservedPath: not null })
                run.RecordSourceFailure(source.Path, error);
            if (!unknown)
                await ReportRetainedSourceAsync(run, source.Path, sourceAttributes, result, token, error);
            if (StopsTraversal(error)) throw;
            return false;
        }

        Task<bool> SourceDirectoryIsEmptyAsync() => run.CheckSourceAsync(source.Path, async () =>
        {
            TransferItem[] contents = await run.ListObservedAsync(files, source.Path, token,
                observeDirectoryAttributes: run.HistoryObservations is not null || run.TracksCutSource(source.Path),
                observeListing: ObserveMoveListing);
            item.Expected?.VerifyDirectoryListing(source.Path, contents, requireAllMembers: !removedChildren);
            return contents.Length == 0;
        });

        void CheckMoveDestination()
        {
            try
            {
                run.ThrowIfDestinationChanged(destinationDirectory);
                if (source.Attributes.Kind == TransferKind.Directory) run.ThrowIfDestinationChanged(item.Target);
            }
            catch (SftpException error) when (error.Failure == SftpFailure.DestinationChanged)
            {
                destinationFailure = error;
                throw;
            }
        }

        SftpException DestinationFailure(TransferPath affected, PathChange change) =>
            destinationFailure = SftpException.PathChangeAt(affected, change);

        void ObserveMoveListing(TransferPath parent, TransferItem[] rows)
        {
            run.ObserveRemoteListing(parent, rows);
            CheckMoveDestination();
            if (item.Target.Remote is null || !parent.SamePath(destinationDirectory)) return;

            TransferAttributes? listed;
            try { listed = TransferSnapshot.ReadListedAttributes(item.Target, rows); }
            catch (SftpException error) when (FileDisappearedOrChanged(error))
            {
                throw DestinationFailure(item.Target, error.ObservedPathChange);
            }
            if (listed is null) throw DestinationFailure(item.Target, PathChange.Missing);
            ObserveDestinationAttributes(listed);
        }

        void ObserveDestinationAttributes(TransferAttributes actual)
        {
            if (item.Target.Remote is null || verifiedDestination is not { } saved) return;
            PathChange change = TransferSnapshot.ReconcileObservedAttributes(item.Target, ref saved, actual);
            if (change != PathChange.None) throw DestinationFailure(item.Target, change);
            verifiedDestination = saved;
        }

        Task<TransferItem[]> ListDestinationAsync(TransferPath parent, CancellationToken listToken)
            => TransferSnapshot.ReadObservedListingAsync(files, parent, listToken, ObserveMoveListing, pathEvidenceOnly: true);

        async Task<TransferAttributes?> ReadMatchingDestinationAsync(TransferAttributes expected)
        {
            if (item.Target.Local is not null && expected.LocalIdentity is null) return null;
            if (item.Target.Local is not null && source.Attributes.Kind == TransferKind.File &&
                (sourceAttributes.Size is null || sourceAttributes.Modified is null || expected.Size != sourceAttributes.Size)) return null;
            if (source.Attributes.Kind == TransferKind.Directory)
            {
                TransferAttributes directory = await run.CheckDirectoryAsync(item.Target, async () =>
                    await CompleteTargetAttributesAsync(item.Target, await files.StatAsync(item.Target, token), token,
                        readDirectoryTime: true, list: ListDestinationAsync), expected);
                DateTimeOffset? verifiedTime = verifiedDestination?.Modified;
                if (verifiedTime is not null && directory.Modified != verifiedTime)
                    throw DestinationFailure(item.Target, directory.Modified is null ? PathChange.None : PathChange.Changed);
                return directory;
            }
            TransferAttributes? actual = await files.StatAsync(item.Target, token);
            if (item.Target.Remote is not null)
            {
                PathChange change = TransferSnapshot.ObservePathChange(expected, actual);
                if (change != PathChange.None)
                {
                    await TransferSnapshot.TryReadRemoteFileListingAsync(files, item.Target, token, ListDestinationAsync);
                    throw DestinationFailure(item.Target, change);
                }
                return actual;
            }
            return actual is { Kind: TransferKind.File } && TransferSnapshot.MatchesAttributes(item.Target, expected, actual) ? actual : null;
        }
    }

    private async Task ReportRetainedSourceAsync(TransferRun run, TransferPath path, TransferAttributes expected,
        Action<FileOperationUpdate.Entry> result, CancellationToken token, Exception? error = null)
    {
        // A cut entry is reported and kept by the same snapshot check after Paste.
        if (run.TracksCutSource(path)) return;
        PathChange sourceChange = run.GetSourceChange(path);
        if (sourceChange is PathChange.Missing or PathChange.Replaced ||
            expected.Kind == TransferKind.File && sourceChange == PathChange.Changed) return;
        if (error is not null && FileDisappearedOrChanged(error))
        {
            if (token.IsCancellationRequested) return;
            try
            {
                TransferAttributes? current = await ReadPathAttributesAsync(path, token);
                if (current is null) return;
                if (expected.Kind == TransferKind.Directory)
                    expected = expected with { Size = current.Size, Modified = current.Modified };
                if (!TransferSnapshot.MatchesAttributes(path, expected, current)) return;
            }
            catch (Exception recheckError) when (recheckError is OperationCanceledException || IsFileError(recheckError)) { return; }
        }
        result(new(files.Display(path), "TransferMoveSourceRetained"));
    }

    private async ValueTask ApproveReplacementAsync(Plan item, TransferAttributes existing, Traversal traversal)
    {
        if (item.RequireNew || !traversal.Run.AllowReplacement) throw new SftpException(SftpFailure.CannotReplace);
        if (!files.SupportsHistory || traversal.Approved.TryGetValue(item.Target, out var previously) &&
            MatchesOverwriteApproval(item.Target, previously, existing)) return;
        await traversal.Warn(item.Target);
        traversal.Approved[item.Target] = existing;
    }

    private static bool MatchesOverwriteApproval(TransferPath path, TransferAttributes? approved, TransferAttributes actual) =>
        path.Remote is null ? TransferAttributes.SameOverwriteTarget(approved, actual) :
        approved is not null && approved.Kind == actual.Kind && !TransferAttributes.Changed(approved, actual);

    private async Task<TransferSnapshot?> SnapshotAsync(TransferPath path, TransferAttributes attributes, Traversal traversal,
        CancellationToken token, TransferReadEvidence? size = null, bool failIfMissing = false,
        Action<TransferPath, TransferItem[]>? observeListing = null)
    {
        if (!traversal.Run.DescribesChanges) return null;
        try
        {
            traversal.Run.Budget.Add(path);
            return await TransferSnapshot.CaptureAsync(files, path, attributes, token, size,
                observeListing ?? traversal.Run.ObserveRemoteListing);
        }
        catch (Exception error) when (failIfMissing && IsLocalPathMissing(error))
        {
            throw new SftpException(SftpFailure.Missing, error);
        }
        catch (Exception error) when (!traversal.Run.StopOnFailure && IsFileError(error) &&
            error is not SftpException { Failure: SftpFailure.SourceChanged } &&
            (!failIfMissing || !FileDisappearedOrChanged(error)))
        {
            traversal.Run.DisableHistory();
            return null;
        }
    }

    private static TransferSnapshot AddChildren(TransferSnapshot snapshot, List<TransferChange> children, bool source, string[]? members)
    {
        var entries = children.ToDictionary(child => TransferSnapshot.NameOf(source ? child.Source : child.Target),
            child => source ? child.Before : child.After, StringComparer.Ordinal);
        return snapshot with { Members = members ?? entries.Keys.ToArray(), Children = entries };
    }

    private static bool StillMatchesListing(TransferAttributes listed, TransferAttributes current) =>
        (listed.Size is null || listed.Size == current.Size) &&
        (listed.Modified is null || listed.Modified == current.Modified) &&
        (listed.LocalIdentity is null || listed.LocalIdentity == current.LocalIdentity);

    private void ReportTree(Plan plan, Traversal traversal, Action<FileOperationUpdate.Entry> result, object? retryId = null)
    {
        if (plan.Retry.Deferred) return;
        ReportUnfinished(plan, traversal, result, retryId);
        if (plan.Children is { } children)
            foreach (Plan child in children) ReportTree(child, traversal, result, retryId);
    }

    private void ReportUnfinished(Plan plan, Traversal traversal, Action<FileOperationUpdate.Entry> result, object? retryId = null)
    {
        if (traversal.Reported.Add(plan)) result(new(files.Display(plan.Target), "TransferUnfinished") { RetryId = retryId });
    }

    internal static string DestinationNameErrorKey(Exception error)
        => error is ArgumentException ? "SftpInvalidName" : ErrorKey(error);

    internal static IEqualityComparer<string> DestinationNameComparer(TransferPath directory, bool caseSensitive)
    {
        if (directory.Local is not null) return caseSensitive ? StringComparer.Ordinal : StringComparer.OrdinalIgnoreCase;
        // Keep the original names in groups and reservations. Expanded forms live only
        // for one comparison, even when the folder has many long names.
        return EqualityComparer<string>.Create(
            (left, right) => string.Equals(left, right, StringComparison.Ordinal) ||
                left is not null && right is not null && string.Equals(DestinationNameKey(directory, left, caseSensitive),
                    DestinationNameKey(directory, right, caseSensitive), StringComparison.Ordinal),
            name => DestinationNameKey(directory, name, caseSensitive).GetHashCode(StringComparison.Ordinal));
    }

    internal static string DestinationNameKey(TransferPath directory, string name, bool caseSensitive = true)
    {
        if (directory.Remote is null) return name;
        if (caseSensitive) return NormalizeRemoteName(name, System.Text.NormalizationForm.FormC);
        // Unknown remote collation may ignore characters such as zero-width joiners.
        string folded = FoldRemoteName(name);
        // HFS+ folds Asomtavruli to Mkhedruli. Unicode instead folds it to Nuskhuri.
        // Compare the resulting Nuskhuri and Mkhedruli ranges together.
        if (folded.AsSpan().IndexOfAnyInRange('\u2D00', '\u2D25') < 0) return folded;
        return string.Create(folded.Length, folded, static (key, value) =>
        {
            for (int index = 0; index < key.Length; index++)
            {
                char character = value[index];
                key[index] = character is >= '\u2D00' and <= '\u2D25'
                    ? (char)(character - '\u2D00' + '\u10D0') : character;
            }
        });
    }

    private static unsafe string FoldRemoteName(string name)
    {
        const int bufferOverflow = 15;
        Span<char> buffer = stackalloc char[128];
        int error = 0;
        nint normalizer = unorm2_getNFKCCasefoldInstance(&error);
        if (error > 0 || normalizer == 0) throw new SftpException(SftpFailure.InvalidName);
        int length;
        fixed (char* input = name, output = buffer)
            length = unorm2_normalize(normalizer, input, name.Length, output, buffer.Length, &error);
        if (error <= 0) return new string(buffer[..length]);
        if (error != bufferOverflow) throw new SftpException(SftpFailure.InvalidName);
        return string.Create(length, (name, normalizer), static (key, state) =>
        {
            int status = 0;
            int written;
            fixed (char* input = state.name, output = key)
                written = unorm2_normalize(state.normalizer, input, state.name.Length, output, key.Length, &status);
            if (status > 0 || written != key.Length) throw new SftpException(SftpFailure.InvalidName);
        });
    }

    [DllImport("icu.dll", ExactSpelling = true, CallingConvention = CallingConvention.Cdecl)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    private static extern unsafe nint unorm2_getNFKCCasefoldInstance(int* error);

    [DllImport("icu.dll", ExactSpelling = true, CallingConvention = CallingConvention.Cdecl)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    private static extern unsafe int unorm2_normalize(nint normalizer, char* input, int length, char* output, int capacity, int* error);

    private static string NormalizeRemoteName(string name, System.Text.NormalizationForm form)
    {
        try { return name.Normalize(form); }
        catch (ArgumentException)
        {
            // Windows normalization rejects some Unicode noncharacters. They have no
            // normalization mappings and cannot combine with adjacent characters.
            var normalized = new System.Text.StringBuilder(name.Length);
            int start = 0;
            int offset = 0;
            foreach (var rune in name.EnumerateRunes())
            {
                int end = offset + rune.Utf16SequenceLength;
                if (rune.Value is >= 0xfdd0 and <= 0xfdef || (rune.Value & 0xffff) >= 0xfffe)
                {
                    normalized.Append(name[start..offset].Normalize(form)).Append(name.AsSpan(offset, end - offset));
                    start = end;
                }
                offset = end;
            }
            if (start == 0) throw;
            return normalized.Append(name[start..].Normalize(form)).ToString();
        }
    }

    public static bool IsFileError(Exception error) => error is IOException or UnauthorizedAccessException or
        ArgumentException or InvalidDataException or System.Net.Sockets.SocketException or TimeoutException or System.Runtime.InteropServices.COMException;

    internal static bool IsNameComparisonFailure(Exception error) =>
        IsFileError(error) && (IsKnownPathChange(error) ||
            error is not SftpException { Failure: SftpFailure.Capacity or SftpFailure.InvalidName });

    private static bool IsRejectedDuplicateName(Exception error) =>
        !IsKnownPathChange(error) && error is (ArgumentException or
            SftpException { Failure: SftpFailure.InvalidName or SftpFailure.Capacity });

    internal static bool StopsTraversal(Exception error) => error is TimeoutException or
        SftpException { Failure: SftpFailure.Disconnected or SftpFailure.Timeout or SftpFailure.InvalidReply or SftpFailure.UnknownOutcome };

    public static string ErrorKey(Exception error) => error switch
    {
        SftpException sftp => "Sftp" + sftp.Failure,
        _ when IsAccessDenied(error) => "SftpPermission",
        TimeoutException => "SftpTimeout",
        _ => "SftpServerError",
    };

    internal sealed record RetryItem(Plan Plan, object FailureId);
    internal sealed record Plan(TransferItem Source, TransferPath Target, Plan[]? Children = null,
        string[]? Members = null, bool RequireNew = false, TransferSnapshot? Expected = null, string? NameKey = null,
        RetryState Retry = default)
    {
        public bool IsDuplicate { get; init; }

        public Plan WithKnownSize(long size) => this with
        {
            Source = Source with { Attributes = Source.Attributes with { Size = size } },
        };
    }

    internal readonly record struct RetryState(bool IsRootFile = false, long? ObservedSize = null, long? PreviousSize = null,
        DateTimeOffset? ObservedModified = null,
        bool Deferred = false, RetryEvidence? RetainedSizes = null, DirectoryVerification? DirectoryCheck = null,
        bool RequiresFreshListing = false)
    {
        public Plan[]? CoveredFailures { get; init; }
        public TransferPath[]? AliasReservations { get; init; }
        public ClipboardNameReservations? ClipboardReservations { get; init; }
        public string? DuplicateSuffix { get; init; }
        public DuplicatePublications? DuplicateNames { get; init; }
    }

    internal sealed class DuplicatePublications
    {
        private readonly HashSet<string> names = new(StringComparer.Ordinal);
        public IReadOnlyCollection<string> Names => names;
        public long Bytes { get; private set; }

        public void Record(string name)
        {
            if (names.Add(name)) Bytes += 64 + name.Length * 2L;
        }
    }

    internal sealed record ClipboardNameReservations(string[] Keys, TransferPath[] LocalTargets, int Entries, long Bytes);

    internal sealed record DirectoryVerification(TransferAttributes Source, TransferAttributes Created, bool Empty);

    internal sealed record RetrySize(TransferPath Source, long Size);

    internal sealed class RetryEvidence
    {
        public RetrySize? Size;
        public Dictionary<TransferPath, RetryEvidence>? Children;

        public IEnumerable<(TransferPath Target, RetrySize? Size)> Descendants()
        {
            if (Children is null) yield break;
            foreach (var (path, child) in Children)
            {
                yield return (path, child.Size);
                foreach (var descendant in child.Descendants()) yield return descendant;
            }
        }
    }

    private sealed class RetryEvidenceIndex(TransferPath root)
    {
        // Deferred folders keep their subtree without copying evidence from sibling folders.
        private readonly Dictionary<TransferPath, RetryEvidence> paths = new(TransferPathComparer.Instance);
        private readonly Dictionary<RetryEvidence, Plan> previousFailures = [];

        public RetryEvidence? Get(TransferPath path) => paths.GetValueOrDefault(path);

        public void RememberFailure(Plan plan) => previousFailures[FindOrCreate(plan.Target)] = plan;

        public IEnumerable<Plan> DescendantFailures(RetryEvidence evidence)
        {
            if (evidence.Children is null || previousFailures.Count == 0) yield break;
            foreach (RetryEvidence child in evidence.Children.Values)
            {
                if (previousFailures.TryGetValue(child, out Plan? failure)) yield return failure;
                foreach (Plan descendant in DescendantFailures(child)) yield return descendant;
            }
        }

        private RetryEvidence FindOrCreate(TransferPath path)
        {
            if (paths.TryGetValue(path, out RetryEvidence? evidence)) return evidence;
            evidence = new();
            paths.Add(path, evidence);
            if (!path.SamePath(root))
            {
                RetryEvidence parent = FindOrCreate(path.ParentPath!);
                (parent.Children ??= new(TransferPathComparer.Instance)).Add(path, evidence);
            }
            return evidence;
        }

        public void Load(Plan item)
        {
            if (item.Retry.RetainedSizes is { } retained)
                foreach (var (path, size) in retained.Descendants())
                    if (size is not null) Record(path, size.Source, size.Size, replace: false);
            if (item.Children is { } children)
                foreach (Plan child in children) Load(child);
        }

        public void Record(TransferPath path, TransferPath source, long size, bool replace)
        {
            RetryEvidence evidence = FindOrCreate(path);
            if (replace || evidence.Size is null || !evidence.Size.Source.SamePath(source)) evidence.Size = new(source, size);
        }
    }

    internal sealed class RemotePathComparer : IEqualityComparer<byte[]>
    {
        public static RemotePathComparer Instance { get; } = new();

        public bool Equals(byte[]? x, byte[]? y) => ReferenceEquals(x, y) ||
            x is not null && y is not null && x.AsSpan().SequenceEqual(y);

        public int GetHashCode(byte[] path) => GetHashCode(path.AsSpan());

        public int GetHashCode(ReadOnlySpan<byte> path)
        {
            var hash = new HashCode();
            hash.AddBytes(path);
            return hash.ToHashCode();
        }
    }

    internal sealed class TransferPathComparer : IEqualityComparer<TransferPath>, IAlternateEqualityComparer<ReadOnlySpan<byte>, TransferPath>
    {
        public static TransferPathComparer Instance { get; } = new();

        public bool Equals(TransferPath? x, TransferPath? y) => ReferenceEquals(x, y) ||
            x is not null && y is not null && x.SamePath(y);

        public int GetHashCode(TransferPath path) => path.Local is { } local
            ? StringComparer.Ordinal.GetHashCode(Path.TrimEndingDirectorySeparator(local))
            : RemotePathComparer.Instance.GetHashCode(path.Remote!);

        public bool Equals(ReadOnlySpan<byte> remote, TransferPath path) =>
            path.Remote is { } wire && remote.SequenceEqual(wire);

        public int GetHashCode(ReadOnlySpan<byte> remote) => RemotePathComparer.Instance.GetHashCode(remote);

        public TransferPath Create(ReadOnlySpan<byte> remote) => new(remote.ToArray());
    }

    private sealed record CopyCommit(TransferAttributes? Staged, TransferSnapshot? Before, TransferSnapshot? After, TransferAttributes Source);

    private readonly record struct PlanningCheckpoint(int Entries, long Bytes, int RetryItems);

    private sealed class RetryDiscovery
    {
        private readonly Dictionary<TransferPath, bool> rows = new(TransferPathComparer.Instance);
        private readonly List<TransferPath> order = [];
        public IReadOnlyDictionary<TransferPath, bool> Rows => rows;
        public int Count => order.Count;

        public void Discover(TransferPath path)
        {
            if (rows.TryAdd(path, false)) order.Add(path);
        }

        public void MarkReported(TransferPath path) => rows[path] = true;

        public IEnumerable<TransferPath> UnreportedAfter(int start)
        {
            for (int index = start; index < order.Count; index++)
                if (!rows[order[index]]) yield return order[index];
        }
    }

    private sealed class Traversal(TransferRun run, Func<TransferPath, ValueTask> warn)
    {
        private readonly Dictionary<TransferPath, List<TransferPath>> reservedNames = new(TransferPathComparer.Instance);
        public bool IsRetry { get; init; }
        public ClipboardNameReservations? ClipboardReservations { get; set; }
        public Dictionary<Plan, Exception> DestinationFailures { get; } = new(ReferenceEqualityComparer.Instance);
        public Dictionary<TransferPath, Plan> FailedLocalTargets { get; } = new(TransferPathComparer.Instance);
        public bool ReserveLocalName(TransferPath parent, Plan item)
        {
            if (!FailedLocalTargets.TryAdd(item.Target, item)) return false;
            if (!reservedNames.TryGetValue(parent, out var names)) reservedNames.Add(parent, names = []);
            names.Add(item.Target);
            return true;
        }
        public IEnumerable<TransferPath> ReservedLocalNames(TransferPath parent) => reservedNames.GetValueOrDefault(parent) ?? [];
        public Dictionary<TransferPath, bool>? InitialChildren { get; set; }
        public bool InitialCapacityReported { get; set; }
        public RetryDiscovery? RetryChildren { get; set; }
        public (Exception Error, TransferPath Path)? RetryNameCheckFailure { get; set; }
        public bool HandlesPlanningFailure(TransferPath target, Exception error)
        {
            if (RetryNameCheckFailure is not { } failure || !ReferenceEquals(failure.Error, error)) return true;
            return target.SamePath(failure.Path) || target.LocalObservationKey is { } key && key == failure.Path.LocalObservationKey;
        }
        public Dictionary<TransferPath, Plan>? CoveredRetryChildren { get; set; }
        public RetryEvidenceIndex? RetrySizes { get; set; }
        public void RememberRetrySize(TransferPath target, TransferPath source, long? size, bool replace = true)
        {
            if (size is { } known) RetrySizes?.Record(target, source, known, replace);
        }
        public void MarkChildReported(TransferPath path)
        {
            RetryChildren?.MarkReported(path);
            if (InitialChildren is { } initial) initial[path] = true;
        }
        public TransferRun Run { get; } = run;
        public Func<TransferPath, ValueTask> Warn { get; } = warn;
        public readonly Dictionary<TransferPath, TransferAttributes> Approved = [];
        public readonly HashSet<Plan> Reported = new(ReferenceEqualityComparer.Instance);
        public int Entries;
        public long Bytes;
        public PlanningCheckpoint Checkpoint => new(Entries, Bytes, Run.RetryItems.Count);
    }
}
