using System.IO;

namespace TabTty.Core;

internal enum TransferChoice { Overwrite, Skip, Cancel }

internal sealed class TransferBatch(IFileOperationIo files, Func<string, string, IDisposable>? reserveUnresolved = null)
{
    private const int MaxDepth = 128;
    public async Task RunAsync(TransferItem[] source, TransferPath destination,
        Func<TransferItem, TransferPath, TransferAttributes, ValueTask<TransferChoice>> conflict,
        Func<TransferPath, ValueTask> warn, Action<FileOperationUpdate.Entry> result, Action<string, long, long?> progress,
        TransferRun run, CancellationToken token, IReadOnlyDictionary<TransferItem, string>? names = null,
        IReadOnlyDictionary<string, TransferSnapshot>? expected = null)
    {
        var discovered = new Dictionary<TransferPath, bool>(TransferPathComparer.Instance);
        var traversal = new Traversal(run, warn) { InitialChildren = discovered };
        Plan[] plan;
        try
        {
            plan = await PlanAsync(source, destination, 0, traversal, result, token, names, expected);
            await WarnBeforeChangesAsync(plan, traversal, token, interrupted: (item, error) =>
            {
                run.Failed = true;
                traversal.MarkChildReported(item.Target);
                ReportFailure(item, traversal, result, error);
            });
        }
        catch (Exception error) when (error is OperationCanceledException or SftpException { Failure: SftpFailure.Capacity } || StopsTraversal(error))
        {
            ReportDiscovered(discovered, result);
            throw;
        }
        finally { traversal.InitialChildren = null; }
        await RunPlansAsync(plan, traversal, conflict, result, progress, run.Changes, token);
    }

    public async Task RetryAsync(IReadOnlyList<RetryItem> items,
        Func<TransferItem, TransferPath, TransferAttributes, ValueTask<TransferChoice>> conflict,
        Func<TransferPath, ValueTask> warn, Action<FileOperationUpdate.Entry> result, Action<string, long, long?> progress,
        TransferRun run, CancellationToken token)
    {
        // A rebuilt folder has a new path object, while an absent child's plan still refers to the old parent.
        var targets = items.Where(item => item.Plan.Source.Attributes.Kind is TransferKind.Directory or TransferKind.Unknown)
            .Select(item => item.Plan.Target).ToHashSet(TransferPathComparer.Instance);
        var coveredByRoot = new Dictionary<TransferPath, Dictionary<TransferPath, Plan>>(TransferPathComparer.Instance);
        var roots = new List<Plan>(items.Count);
        foreach (RetryItem item in items)
        {
            TransferPath? root = null;
            for (TransferPath? parent = item.Plan.Target.ParentPath; parent is not null; parent = parent.ParentPath)
                if (targets.Contains(parent)) root = parent;
            if (root is null) roots.Add(item.Plan);
            else
            {
                if (!coveredByRoot.TryGetValue(root, out var children))
                    coveredByRoot.Add(root, children = new Dictionary<TransferPath, Plan>(TransferPathComparer.Instance));
                children.TryAdd(item.Plan.Target, item.Plan);
            }
        }
        Plan[] retry = roots.ToArray();
        var traversal = new Traversal(run, warn);
        var listings = new TransferFileListings(files, retry.Select(item => item.Source.Path));
        var rebuilt = new bool[retry.Length];
        var rebuildRemote = new bool[retry.Length];
        Plan[] prepared;
        int preparing = -1;
        try
        {
            for (int index = 0; index < retry.Length; index++)
            {
                preparing = index;
                ClearDiscovery();
                token.ThrowIfCancellationRequested();
                Plan item = retry[index];
                ChargePlan(item.Source.Path, item.Target, traversal);
                ChargeNames(item, traversal, includeMembers: false);
                progress(files.Display(item.Target), 0, null);
                var checkpoint = traversal.Checkpoint;
                long? observedSize = null;
                try
                {
                    TransferKind originalKind = item.Source.Attributes.Kind;
                    TransferAttributes? current = null;
                    if (originalKind is TransferKind.Directory or TransferKind.Unknown || item.Source.Path.Remote is not null)
                    {
                        current = await files.StatAsync(item.Source.Path, token) ?? throw new SftpException(SftpFailure.Missing);
                        if (originalKind == TransferKind.Unknown && current.Kind is not (TransferKind.File or TransferKind.Directory))
                        {
                            traversal.Reported.Add(item);
                            result(new(files.Display(item.Target), "TransferSkippedType"));
                            continue;
                        }
                        if (current.Kind is not (TransferKind.File or TransferKind.Directory) ||
                            originalKind != TransferKind.Unknown && originalKind != current.Kind)
                            throw new SftpException(SftpFailure.SourceChanged);
                        listings.RecordAttributes(item.Source.Path, current);
                        if (current.Kind == TransferKind.File) observedSize = current.Size;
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
                if (traversal.Reported.Contains(item) || item.Source.Path.Remote is null) continue;
                if (listings.HasConflict(item.Source.Path))
                {
                    preparing = index;
                    ReportPreparationFailure(index, item, traversal.Checkpoint, new SftpException(SftpFailure.SourceChanged));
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
                    ReportPreparationFailure(index, item, checkpoint, error);
                    if (StopsTraversal(error)) throw;
                }
            }
            preparing = retry.Length;
            ClearDiscovery();
            prepared = retry.Where(item => !traversal.Reported.Contains(item)).ToArray();
            await WarnBeforeChangesAsync(prepared, traversal, token, progress, (item, error) =>
            {
                run.Failed = true;
                ReportFailure(item, traversal, result, error, item.Retry.ObservedSize);
            });
        }
        catch (Exception interruption) when (interruption is OperationCanceledException || StopsTraversal(interruption))
        {
            for (int index = 0; index < retry.Length; index++)
            {
                if (index == preparing && traversal.RetryChildren is { } discovered)
                {
                    ReportUnfinished(retry[index], traversal, result);
                    ReportDiscovered(discovered, result);
                    ReportCoveredUnfinished(retry[index], discovered);
                }
                else if (index < preparing && (rebuilt[index] || !rebuildRemote[index] && !traversal.Reported.Contains(retry[index])))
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
            // Keep the admitted retry targets visible even if the expanded tree exceeded the planning limit.
            foreach (Plan item in retry)
                if (!ReferenceEquals(item, failed) && !traversal.Reported.Contains(item))
                    result(new(files.Display(item.Target), "TransferUnfinished"));
            for (int index = 0; index < preparing; index++)
                if (rebuilt[index] && !traversal.Reported.Contains(retry[index]) && retry[index].Children is { } children)
                    foreach (Plan child in children) ReportTree(child, traversal, result);
            if (traversal.RetryChildren is { } discovered) ReportDiscovered(discovered, result);
            ReportCoveredUnfinished(failed, traversal.RetryChildren);
            for (int index = preparing + 1; index < retry.Length; index++) ReportCoveredUnfinished(retry[index]);
            throw;
        }
        finally
        {
            // A sibling may load the listing after a file has already failed its individual query.
            for (int index = 0; index < run.RetryItems.Count; index++)
            {
                RetryItem failed = run.RetryItems[index];
                TransferPath path = failed.Plan.Source.Path;
                if (failed.Plan.Source.Attributes.Kind is (TransferKind.File or TransferKind.Unknown) && path.Remote is not null &&
                    listings.ListedSize(path) is { } size && !listings.HasConflict(path))
                    run.RetryItems[index] = failed with { Plan = failed.Plan.WithKnownSize(size) };
            }
        }
        await RunPlansAsync(prepared, traversal, conflict, result, progress, run.Changes, token);

        void ClearDiscovery()
        {
            traversal.RetryChildren = null;
            traversal.CoveredRetryChildren = null;
            traversal.RetrySizes = null;
        }

        async Task RebuildAsync(int index, Plan item, TransferAttributes current)
        {
            traversal.RetryChildren = new(TransferPathComparer.Instance);
            LoadRetryEvidence(item);
            if (item.Expected is { } expected && !TransferSnapshot.MatchesAttributes(item.Source.Path, expected.Attributes, current))
                throw new SftpException(SftpFailure.SourceChanged);
            retry[index] = await ExpandDirectoryAsync(item with { Source = item.Source with { Attributes = current } },
                0, traversal, result, token, item.Children);
            rebuilt[index] = true;
            ReportAbsentCovered(item, traversal.RetryChildren);
        }

        void LoadRetryEvidence(Plan item)
        {
            traversal.CoveredRetryChildren = coveredByRoot.GetValueOrDefault(item.Target);
            traversal.RetrySizes = new(item.Target);
            traversal.RetrySizes.Load(item);
            if (traversal.CoveredRetryChildren is { } children)
                foreach (Plan child in children.Values)
                {
                    traversal.RetrySizes.Load(child);
                    traversal.RememberRetrySize(child.Target, child.Source.Path, child.Source.Attributes.Size ?? child.Retry.PreviousSize,
                        replace: false);
                }
        }

        void ReportPreparationFailure(int index, Plan item, PlanningCheckpoint checkpoint, Exception error, long? observedSize = null)
        {
            if (traversal.RetrySizes is null && item.Source.Attributes.Kind is (TransferKind.Directory or TransferKind.Unknown))
                LoadRetryEvidence(item);
            var sizes = traversal.RetrySizes?.Get(item.Target) ?? item.Retry.RetainedSizes;
            RestorePlanningBudget(traversal, checkpoint, item.Children, sizes);
            ChargeMemberNames(item.Members, traversal);
            item = retry[index] = item with { Retry = item.Retry with { RetainedSizes = sizes } };
            run.Failed = true;
            ReportFailure(item, traversal, result, error, observedSize);
            if (!StopsTraversal(error))
            {
                if (traversal.RetryChildren is { } discovered) ReportDiscovered(discovered, result);
                ReportCoveredUnfinished(item, traversal.RetryChildren);
            }
        }

        void ReportCoveredUnfinished(Plan root, Dictionary<TransferPath, bool>? discovered = null)
        {
            if (coveredByRoot.TryGetValue(root.Target, out var children))
                foreach (Plan child in children.Values)
                    if (discovered?.ContainsKey(child.Target) != true) ReportUnfinished(child, traversal, result);
        }

        void ReportAbsentCovered(Plan root, Dictionary<TransferPath, bool> discovered)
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

    private void ReportDiscovered(Dictionary<TransferPath, bool> discovered, Action<FileOperationUpdate.Entry> result)
    {
        foreach (var (path, reported) in discovered)
            if (!reported) result(new(files.Display(path), "TransferUnfinished"));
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

    private async Task WarnBeforeChangesAsync(Plan[] plan, Traversal traversal, CancellationToken token,
        Action<string, long, long?>? progress = null, Action<Plan, Exception>? interrupted = null)
    {
        if (!files.SupportsHistory || !traversal.Run.AllowReplacement) return;
        TransferPath? first = null;
        await FindCollisionsAsync(plan);
        if (first is not null) await traversal.Warn(first);

        async Task FindCollisionsAsync(Plan[] children)
        {
            foreach (Plan item in children)
            {
                if (item.Retry.Deferred) continue;
                token.ThrowIfCancellationRequested();
                progress?.Invoke(files.Display(item.Target), 0, null);
                TransferAttributes? target;
                try { target = await files.StatAsync(item.Target, token); }
                catch (Exception error) when (IsFileError(error))
                {
                    if (StopsTraversal(error))
                    {
                        interrupted?.Invoke(item, error);
                        throw;
                    }
                    continue;
                }
                if (item.RequireNew || target is null || target.Kind != item.Source.Attributes.Kind) continue;
                traversal.Approved[item.Target] = target;
                first ??= item.Target;
                if (item.Children is { } nested) await FindCollisionsAsync(nested);
            }
        }
    }

    private async Task<Plan[]> PlanAsync(TransferItem[] items, TransferPath target, int depth, Traversal traversal,
        Action<FileOperationUpdate.Entry> result, CancellationToken token, IReadOnlyDictionary<TransferItem, string>? names = null,
        IReadOnlyDictionary<string, TransferSnapshot>? expected = null, IReadOnlyDictionary<string, Plan>? previous = null)
    {
        if (depth > MaxDepth || items.Length > SftpClient.MaxEntries - traversal.Entries)
        {
            if (items.Length != 0) result(new("", FileOperations.Omission));
            throw new SftpException(SftpFailure.Capacity);
        }
        var paths = new List<Plan>();
        for (int index = 0; index < items.Length; index++)
        {
            TransferItem item = items[index];
            TransferPath? path = null;
            try
            {
                ChargePlan(item.Path, null, traversal);
                if (item.Attributes.Kind == TransferKind.Link)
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
                    Expected: expected?.GetValueOrDefault(TransferSnapshot.NameOf(item.Path)), NameKey: destinationName.Normalize());
                ChargeNames(planned, traversal);
                paths.Add(planned);
                traversal.RetryChildren?.TryAdd(path, false);
                traversal.InitialChildren?.TryAdd(path, false);
                // Later siblings already have listing evidence even if an earlier attribute request stops traversal.
                if (item.Attributes.Kind is TransferKind.File or TransferKind.Unknown)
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
            catch (Exception error) when (IsFileError(error)) { traversal.Run.Failed = true; result(new(item.Label, ErrorKey(error))); }
        }

        token.ThrowIfCancellationRequested();
        var plan = new List<Plan>();
        bool caseSensitive = await files.IsCaseSensitiveAsync(target, token);
        foreach (IGrouping<string, Plan> group in paths.GroupBy(path => path.Target.Local ?? path.NameKey!,
            caseSensitive ? StringComparer.Ordinal : StringComparer.OrdinalIgnoreCase))
        {
            Plan[] siblings = group.ToArray();
            if (siblings.Length > 1)
            {
                traversal.Run.Failed = true;
                foreach (Plan sibling in siblings)
                {
                    traversal.MarkChildReported(sibling.Target);
                    result(new(sibling.Source.Label, "TransferCollision"));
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
            var checkpoint = traversal.Checkpoint;
            if (depth == 0 && traversal.InitialChildren is not null) traversal.RetrySizes = null;
            try
            {
                token.ThrowIfCancellationRequested();
                TransferAttributes? current = await files.StatAsync(item.Source.Path, token);
                if (current is null) throw new SftpException(SftpFailure.Missing);
                if (item.Source.Attributes.Kind != TransferKind.Unknown && current.Kind != item.Source.Attributes.Kind)
                    throw new SftpException(SftpFailure.SourceChanged);
                if (current.Kind is not (TransferKind.File or TransferKind.Directory))
                {
                    traversal.MarkChildReported(item.Target);
                    result(new(item.Source.Label, "TransferSkippedType"));
                    continue;
                }
                if (item.Expected is null || depth > 0)
                    current = TransferSnapshot.WithListedAttributes(item.Source.Path, current, item.Source.Attributes);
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
            catch (Exception error) when (IsFileError(error))
            {
                traversal.MarkChildReported(item.Target);
                traversal.Run.Failed = true;
                RetryEvidence? sizes = traversal.RetrySizes?.Get(item.Target);
                if (traversal.RetryChildren is not null || sizes is not null)
                {
                    RestorePlanningBudget(traversal, checkpoint, earlierChildren, sizes);
                    item = item with { Children = earlierChildren, Retry = item.Retry with { RetainedSizes = sizes, Deferred = true } };
                    if (traversal.RetryChildren is not null) plan.Add(item);
                }
                ReportFailure(item, traversal, result, error);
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

    private static long PathBytes(TransferPath? path) => path?.Remote?.LongLength ?? (path?.Local?.Length ?? 0) * 2L;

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
        ChargeRetainedChildren(item.Children, item.Retry.RetainedSizes, traversal, charged);
    }

    private void ChargeRetainedChildren(Plan[]? children, RetryEvidence? sizes, Traversal traversal, HashSet<TransferPath> charged)
    {
        if (children is not null)
            foreach (Plan child in children) ChargeRetainedPlan(child, traversal, charged);
        if (sizes is not null)
            foreach (var (target, size) in sizes.Descendants())
                if (charged.Add(target)) ChargePlan(size?.Source, target, traversal);
    }

    private void RestorePlanningBudget(Traversal traversal, PlanningCheckpoint checkpoint, Plan[]? retained,
        RetryEvidence? sizes = null)
    {
        (traversal.Entries, traversal.Bytes) = (checkpoint.Entries, checkpoint.Bytes);
        if (retained is null && sizes is null && checkpoint.RetryItems == traversal.Run.RetryItems.Count) return;
        var charged = new HashSet<TransferPath>(TransferPathComparer.Instance);
        ChargeRetainedChildren(retained, sizes, traversal, charged);
        for (int index = checkpoint.RetryItems; index < traversal.Run.RetryItems.Count; index++)
            ChargeRetainedPlan(traversal.Run.RetryItems[index].Plan, traversal, charged);
    }

    private async Task<Plan> ExpandDirectoryAsync(Plan item, int depth, Traversal traversal,
        Action<FileOperationUpdate.Entry> result, CancellationToken token, Plan[]? previous = null)
    {
        TransferItem[] children = await files.ListAsync(item.Source.Path, token);
        string[]? members = null;
        if (files.SupportsHistory || item.Expected?.Members is not null)
        {
            if (children.Length > SftpClient.MaxEntries - traversal.Entries)
            {
                if (children.Length != 0) result(new("", FileOperations.Omission));
                throw new SftpException(SftpFailure.Capacity);
            }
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
        if (item.Expected?.Members is { } expectedMembers &&
            (members is null || !expectedMembers.ToHashSet(StringComparer.Ordinal).SetEquals(members)))
            throw new SftpException(SftpFailure.SourceChanged);
        var previousByName = previous?.ToDictionary(child => TransferSnapshot.NameOf(child.Source.Path), StringComparer.Ordinal);
        return item with { Retry = item.Retry with { Deferred = false, RetainedSizes = null }, Children = await PlanAsync(children, item.Target, depth + 1, traversal, result, token,
            expected: item.Expected?.Children, previous: previousByName), Members = members };
    }

    private async Task RunPlansAsync(Plan[] plan, Traversal traversal,
        Func<TransferItem, TransferPath, TransferAttributes, ValueTask<TransferChoice>> conflict,
        Action<FileOperationUpdate.Entry> result, Action<string, long, long?> progress, List<TransferChange> changes, CancellationToken token)
    {
        for (int index = 0; index < plan.Length; index++)
        {
            Plan item = plan[index];
            if (item.Retry.Deferred) continue;
            var readSize = new TransferReadEvidence(null,
                item.Retry.IsRootFile ? item.Source.Attributes.Size ?? item.Retry.PreviousSize : item.Retry.PreviousSize,
                required: item.Expected?.Attributes.Size);
            try
            {
                token.ThrowIfCancellationRequested();
                if (item.Source.Attributes.Kind == TransferKind.File)
                    readSize.Observe(item.Retry.IsRootFile ? item.Retry.ObservedSize : item.Source.Attributes.Size);
                long? plannedSize = readSize.Observed;
                string label = files.Display(item.Target);
                progress(label, 0, plannedSize);
                TransferAttributes current = await files.StatAsync(item.Source.Path, token)
                    ?? throw new SftpException(SftpFailure.Missing);
                DateTimeOffset? plannedTime = item.Retry.IsRootFile ? item.Retry.ObservedModified : item.Source.Attributes.Modified;
                if (plannedTime is { } knownTime && current.Modified is { } actualTime && knownTime != actualTime)
                    throw new SftpException(SftpFailure.SourceChanged);
                current = current with { Modified = current.Modified ?? plannedTime };
                if (item.Source.Attributes.Kind != current.Kind ||
                    (traversal.Run.Move || item.Expected is not null) &&
                    !TransferSnapshot.MatchesAttributes(item.Source.Path, item.Expected?.Attributes ?? item.Source.Attributes, current))
                    throw new SftpException(SftpFailure.SourceChanged);
                if (current.Kind == TransferKind.File)
                {
                    if (!item.Retry.IsRootFile && item.Source.Attributes.LocalIdentity is { } identity &&
                        current.LocalIdentity != identity)
                        throw new SftpException(SftpFailure.SourceChanged);
                    readSize.Observe(current.Size);
                    if (readSize.Observed != plannedSize) progress(label, 0, readSize.Observed);
                }
                CopyCommit? commit;
                var children = new List<TransferChange>();
                if (current.Kind == TransferKind.Directory)
                {
                    TransferAttributes? target = await files.StatAsync(item.Target, token);
                    if (target is null)
                    {
                        await files.CreateAsync(item.Target, token);
                        traversal.Run.Modified = true;
                    }
                    else
                    {
                        if (target.Kind != TransferKind.Directory) throw new SftpException(SftpFailure.InvalidName);
                        await ApproveReplacementAsync(item, target, traversal);
                        traversal.Run.DescribesChanges = false;
                    }
                    result(new(files.Display(item.Target), "TransferDone"));
                    traversal.Reported.Add(item);
                    TransferAttributes? created = traversal.Run.Move || traversal.Run.DescribesChanges
                        ? target ?? await files.StatAsync(item.Target, token) : null;
                    TransferSnapshot? before = await SnapshotAsync(item.Source.Path, current, traversal, token);
                    await RunPlansAsync(item.Children!, traversal, conflict, result, progress, children, token);
                    TransferSnapshot? after = null;
                    if (before is not null && created is not null && traversal.Run.DescribesChanges)
                    {
                        TransferAttributes? finalized = await files.StatAsync(item.Target, token);
                        if (finalized?.Kind != TransferKind.Directory || finalized.LocalIdentity != created.LocalIdentity)
                            throw new SftpException(SftpFailure.SourceChanged);
                        after = await SnapshotAsync(item.Target, finalized, traversal, token);
                        before = AddChildren(before, children, source: true, item.Members);
                        if (after is not null) after = AddChildren(after, children, source: false, null);
                    }
                    if (traversal.Run.DescribesChanges && after is null) DisableHistory(traversal);
                    commit = new CopyCommit(created, before, after, current);
                }
                else
                {
                    commit = await CopyAsync(item, current, readSize,
                        traversal, conflict, result, progress, token);
                    traversal.Reported.Add(item);
                }
                if (traversal.Run.Move && !await FinishMoveAsync(item, commit, result, token) && commit is not null)
                {
                    traversal.Run.Failed = true;
                    if (traversal.Run.StopOnFailure) throw new SftpException(SftpFailure.SourceChanged);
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
                if (error is SftpException { Failure: SftpFailure.UnknownOutcome })
                {
                    traversal.Run.Uncertain = true;
                    traversal.Run.UnknownSources.Add(item.Source.Path);
                }
                ReportFailure(item, traversal, result, error, readSize.HasConflict ? null : readSize.Value);
                if (item.Children is { } children)
                    foreach (Plan child in children) ReportTree(child, traversal, result);
                if (traversal.Run.StopOnFailure || StopsTraversal(error))
                {
                    foreach (Plan remaining in plan[(index + 1)..]) ReportTree(remaining, traversal, result);
                    throw;
                }
            }
        }
    }

    private void ReportFailure(Plan item, Traversal traversal, Action<FileOperationUpdate.Entry> result, Exception error,
        long? readSize = null)
    {
        if (!traversal.Reported.Add(item)) return;
        var failure = new FileOperationUpdate.Entry(files.Display(item.Target), ErrorKey(error));
        if (!traversal.Run.Move && !traversal.Run.StopOnFailure && error is not SftpException { Failure: SftpFailure.UnknownOutcome })
        {
            object id = new();
            Plan retry = readSize is { } size ? item.WithKnownSize(size) : item;
            traversal.Run.RetryItems.Add(new(retry, id));
            failure = failure with { RetryId = id };
        }
        result(failure);
    }

    private async Task<CopyCommit?> CopyAsync(Plan item, TransferAttributes current, TransferReadEvidence readSize, Traversal traversal,
        Func<TransferItem, TransferPath, TransferAttributes, ValueTask<TransferChoice>> conflict,
        Action<FileOperationUpdate.Entry> result, Action<string, long, long?> progress, CancellationToken token)
    {
        string label = files.Display(item.Target);
        TransferAttributes expected = current with { Size = readSize.Observed };
        TransferAttributes? approval = await files.StatAsync(item.Target, token);
        if (approval is not null && !await ApproveAsync(approval)) { result(new(label, "TransferSkipped")); return null; }
        TransferPath temporary = files.Child(files.Parent(item.Target), $".tabtty-{Guid.NewGuid():N}.part");
        using var detail = reserveUnresolved?.Invoke(files.Display(temporary), label);
        StageCreation? creation = null;
        Exception? copyFailure = null;
        long? stagedBytes = null;
        TransferAttributes? cleanupEvidence = null;
        bool preserveStage = false;
        try
        {
            TransferSnapshot? source = item.Expected ?? await SnapshotAsync(item.Source.Path, expected, traversal, token, readSize);
            if (readSize.Observed != expected.Size) progress(label, 0, readSize.Observed);
            expected = expected with { Size = readSize.Observed, Modified = source?.Attributes.Modified ?? expected.Modified };
            StagedCopy copy = await files.StageAsync(item.Source.Path, temporary, expected,
                (count, total) => progress(label, count, total), state => creation = state, token, readSize);
            stagedBytes = copy.Bytes;
            bool metadataWarning = copy.MetadataWarning;
            DateTimeOffset? appliedModified = copy.AppliedModified;
            TransferAttributes? staged = (!copy.MetadataWarning && traversal.Run.Move || source is not null)
                ? await ReadStageAsync() : null;
            if (appliedModified is { } initialTime && staged?.Modified is { } initialReadback &&
                initialReadback != StagedTime(initialTime))
                metadataWarning = true;
            TransferSnapshot? target;
            try
            {
                target = staged is not null && source is not null
                    ? await SnapshotAsync(temporary, staged, traversal, token, failIfMissing: true) : null;
            }
            catch (Exception error) when (StageDisappearedOrChanged(error))
            { preserveStage = true; throw; }
            if (item.Expected is { Fingerprint: not null } && target is null)
            {
                if (staged is null) throw new SftpException(SftpFailure.SourceChanged);
                try { target = await TransferSnapshot.CaptureAsync(files, temporary, staged, token); }
                catch (Exception error) when (StageDisappearedOrChanged(error))
                { preserveStage = true; throw; }
            }
            if (target?.Fingerprint is { } fingerprint && !fingerprint.AsSpan().SequenceEqual(source!.Fingerprint))
            {
                preserveStage = true;
                throw new SftpException(SftpFailure.SourceChanged);
            }
            if (!metadataWarning && appliedModified is { } expectedTime)
                metadataWarning = await HasTimeMismatchAsync(expectedTime, target?.Attributes.Modified ?? staged?.Modified);
            if (traversal.Run.DescribesChanges && target is null) DisableHistory(traversal);
            while (true)
            {
                long? previousSize = readSize.Observed;
                await files.RecheckAsync(item.Source.Path, expected, copy.Bytes, token, readSize);
                if (previousSize != readSize.Observed) progress(label, copy.Bytes, readSize.Observed);
                if (!metadataWarning && readSize.Modified is { } lateTime && lateTime != appliedModified)
                {
                    try
                    {
                        var stageBeforeTime = staged ?? new TransferAttributes(TransferKind.File, copy.Bytes, null);
                        metadataWarning = !await files.TrySetStagedTimeAsync(temporary, stageBeforeTime, lateTime, token);
                    }
                    catch (Exception error) when (StageDisappearedOrChanged(error))
                    { preserveStage = true; throw; }
                    appliedModified = lateTime;
                    if (!metadataWarning)
                    {
                        TransferAttributes latest = await ReadStageAsync(timeChanged: true);
                        DateTimeOffset intended = StagedTime(lateTime);
                        metadataWarning = await HasTimeMismatchAsync(lateTime, latest.Modified);
                        staged = latest;
                        if (target is not null)
                            target = target with { Attributes = latest with { Modified = latest.Modified ?? intended } };
                    }
                    continue;
                }
                TransferAttributes? now = await files.StatAsync(item.Target, token);
                if (now is not null && !TransferAttributes.SameOverwriteTarget(approval, now))
                {
                    if (!await ApproveAsync(now)) { result(new(label, "TransferSkipped")); return null; }
                    approval = now;
                    continue;
                }
                token.ThrowIfCancellationRequested();
                if (item.Target.Local is not null)
                {
                    if (!await files.TryCommitLocalAsync(temporary, item.Target, now, token)) continue;
                }
                else
                {
                    try { await files.RenameAsync(temporary, item.Target, now is not null, token); }
                    catch (SftpException error) when (now is null && error.Failure == SftpFailure.ServerError)
                    {
                        if (await files.StatAsync(item.Target, token) is not null) continue;
                        throw;
                    }
                }
                creation = null;
                traversal.Run.Modified = true;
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
                return new CopyCommit(metadataWarning ? null : staged, source, target, verifiedSource);
            }
        }
        catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
        {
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
            copyFailure = error;
            throw;
        }
        finally
        {
            if (creation == StageCreation.Confirmed)
            {
                detail?.Dispose();
                try
                {
                    if (await files.StatAsync(temporary, CancellationToken.None) is { } remaining)
                    {
                        long? minimum = stagedBytes ?? temporary.StagedWrittenBytes;
                        long? maximum = stagedBytes ?? temporary.StagedWriteLimit ?? readSize.ReadLimit;
                        var constraints = new StagedCleanup(cleanupEvidence ?? remaining, minimum, maximum);
                        if (!preserveStage && remaining.Kind == TransferKind.File &&
                            (temporary.Local is not null || constraints.Matches(remaining)))
                            await files.DeleteStagedAsync(temporary, constraints with { Observed = remaining }, CancellationToken.None);
                        else ReportTemporary();
                    }
                }
                catch (Exception error) when (IsFileError(error))
                {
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
            if (await files.StatAsync(temporary, token) is { } observed) return CheckStage(observed, timeChanged);
            preserveStage = true;
            throw new SftpException(SftpFailure.SourceChanged);
        }

        TransferAttributes CheckStage(TransferAttributes observed, bool timeChanged = false)
        {
            if (observed.Kind != TransferKind.File || observed.Size is { } size && size != stagedBytes ||
                cleanupEvidence?.LocalIdentity is { } id && observed.LocalIdentity != id)
            {
                preserveStage = true;
                throw new SftpException(SftpFailure.SourceChanged);
            }
            if (timeChanged || cleanupEvidence is null) cleanupEvidence = observed;
            return TransferSnapshot.WithRemoteFileSize(temporary, observed, stagedBytes);
        }

        async Task<bool> HasTimeMismatchAsync(DateTimeOffset intended, DateTimeOffset? observed)
        {
            if (observed is null && traversal.Run.Move && temporary.Remote is not null)
            {
                try
                {
                    if (await files.ReadStagedHandleAttributesAsync(temporary, token) is not { } handle) return true;
                    observed = CheckStage(handle).Modified;
                }
                catch (SftpException error) when (error.Failure == SftpFailure.Missing)
                { preserveStage = true; throw; }
            }
            return observed is { } actual && actual != StagedTime(intended);
        }

        void ReportTemporary()
        {
            traversal.Run.Uncertain = true;
            result(new(files.Display(temporary), "TransferTemporaryRemains"));
        }
    }

    private static bool StageDisappearedOrChanged(Exception error) =>
        error is SftpException { Failure: SftpFailure.SourceChanged or SftpFailure.Missing }
            or FileNotFoundException or DirectoryNotFoundException;

    private async Task<bool> FinishMoveAsync(Plan item, CopyCommit? commit, Action<FileOperationUpdate.Entry> result, CancellationToken token)
    {
        var source = item.Source;
        TransferAttributes sourceAttributes = commit?.Source ?? source.Attributes;
        string path = files.Display(source.Path);
        try
        {
            if (commit?.Staged is not { } staged || !await DestinationMatchesAsync(staged) ||
                source.Attributes.Kind == TransferKind.Directory && (await files.ListAsync(source.Path, token)).Length != 0)
            {
                result(new(path, "TransferMoveSourceRetained"));
                return false;
            }
            if (source.Attributes.Kind == TransferKind.File)
            {
                if (commit.Before is not null) sourceAttributes = await commit.Before.VerifyAsync(files, source.Path, token);
                TransferAttributes? destination = commit.After is not null
                    ? await commit.After.VerifyAsync(files, item.Target, token, retainSavedAttributes: false)
                    : await files.StatAsync(item.Target, token);
                if (destination is not { Kind: TransferKind.File }) throw new SftpException(SftpFailure.SourceChanged);
                if (commit.After is null && item.Target.Remote is not null && (destination.Size is null || destination.Modified is null))
                    destination = TransferSnapshot.WithListedAttributes(item.Target, destination,
                        await TransferSnapshot.TryReadRemoteFileListingAsync(files, item.Target, token));
                DateTimeOffset? expectedTime = sourceAttributes.Modified;
                if (expectedTime is { } time && item.Target.Remote is not null)
                    expectedTime = DateTimeOffset.FromUnixTimeSeconds(time.ToUnixTimeSeconds());
                if (sourceAttributes.Size is null || destination.Size != sourceAttributes.Size ||
                    expectedTime is null || destination.Modified != expectedTime ||
                    item.Target.Local is not null && destination.LocalIdentity != staged.LocalIdentity)
                    throw new SftpException(SftpFailure.SourceChanged);
            }
            token.ThrowIfCancellationRequested();
            await files.DeleteMovedSourceAsync(source.Path, sourceAttributes, token,
                contentVerified: commit.Before?.Fingerprint is not null);
            result(new(path, "TransferMoved"));
            return true;
        }
        catch (OperationCanceledException)
        {
            result(new(path, "TransferMoveSourceRetained"));
            throw;
        }
        catch (Exception error) when (IsFileError(error))
        {
            result(new(path, ErrorKey(error)));
            if (StopsTraversal(error))
                throw;
            result(new(path, "TransferMoveSourceRetained"));
            return false;
        }

        async Task<bool> DestinationMatchesAsync(TransferAttributes expected)
        {
            if (item.Target.Local is not null && expected.LocalIdentity is null) return false;
            if (source.Attributes.Kind == TransferKind.File &&
                (sourceAttributes.Size is null || sourceAttributes.Modified is null || expected.Size != sourceAttributes.Size)) return false;
            TransferAttributes? actual = await files.StatAsync(item.Target, token);
            return actual is not null && (source.Attributes.Kind == TransferKind.Directory
                ? actual.Kind == TransferKind.Directory && actual.LocalIdentity == expected.LocalIdentity
                : actual.Kind == TransferKind.File && TransferSnapshot.MatchesAttributes(item.Target, expected, actual));
        }
    }

    private async ValueTask ApproveReplacementAsync(Plan item, TransferAttributes existing, Traversal traversal)
    {
        if (item.RequireNew || !traversal.Run.AllowReplacement) throw new SftpException(SftpFailure.CannotReplace);
        if (!files.SupportsHistory || traversal.Approved.TryGetValue(item.Target, out var previously) &&
            TransferAttributes.SameOverwriteTarget(previously, existing)) return;
        await traversal.Warn(item.Target);
        traversal.Approved[item.Target] = existing;
    }

    private async Task<TransferSnapshot?> SnapshotAsync(TransferPath path, TransferAttributes attributes, Traversal traversal,
        CancellationToken token, TransferReadEvidence? size = null, bool failIfMissing = false)
    {
        if (!traversal.Run.DescribesChanges) return null;
        try
        {
            traversal.Run.Budget.Add(path);
            return await TransferSnapshot.CaptureAsync(files, path, attributes, token, size);
        }
        catch (Exception error) when (!traversal.Run.StopOnFailure && IsFileError(error) &&
            error is not SftpException { Failure: SftpFailure.SourceChanged } &&
            (!failIfMissing || !StageDisappearedOrChanged(error)))
        {
            DisableHistory(traversal);
            return null;
        }
    }

    private static void DisableHistory(Traversal traversal)
    {
        traversal.Run.DescribesChanges = false;
        traversal.Run.HistoryUnavailable = true;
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

    private void ReportTree(Plan plan, Traversal traversal, Action<FileOperationUpdate.Entry> result)
    {
        if (plan.Retry.Deferred) return;
        ReportUnfinished(plan, traversal, result);
        if (plan.Children is { } children)
            foreach (Plan child in children) ReportTree(child, traversal, result);
    }

    private void ReportUnfinished(Plan plan, Traversal traversal, Action<FileOperationUpdate.Entry> result)
    {
        if (traversal.Reported.Add(plan)) result(new(files.Display(plan.Target), "TransferUnfinished"));
    }

    public static bool IsFileError(Exception error) => error is IOException or UnauthorizedAccessException or
        ArgumentException or InvalidDataException or System.Net.Sockets.SocketException or TimeoutException or System.Runtime.InteropServices.COMException;

    private static bool StopsTraversal(Exception error) => error is TimeoutException or
        SftpException { Failure: SftpFailure.Disconnected or SftpFailure.Timeout or SftpFailure.InvalidReply or SftpFailure.UnknownOutcome };

    public static string ErrorKey(Exception error) => error switch
    {
        SftpException sftp => "Sftp" + sftp.Failure,
        UnauthorizedAccessException => "SftpPermission",
        TimeoutException => "SftpTimeout",
        _ => "SftpServerError",
    };

    internal sealed record RetryItem(Plan Plan, object FailureId);
    internal sealed record Plan(TransferItem Source, TransferPath Target, Plan[]? Children = null,
        string[]? Members = null, bool RequireNew = false, TransferSnapshot? Expected = null, string? NameKey = null,
        RetryState Retry = default)
    {
        public Plan WithKnownSize(long size) => this with
        {
            Source = Source with { Attributes = Source.Attributes with { Size = size } },
        };
    }

    internal readonly record struct RetryState(bool IsRootFile = false, long? ObservedSize = null, long? PreviousSize = null,
        DateTimeOffset? ObservedModified = null,
        bool Deferred = false, RetryEvidence? RetainedSizes = null);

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

        public RetryEvidence? Get(TransferPath path) => paths.GetValueOrDefault(path);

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

        public int GetHashCode(byte[] path)
        {
            var hash = new HashCode();
            hash.AddBytes(path);
            return hash.ToHashCode();
        }
    }

    private sealed class TransferPathComparer : IEqualityComparer<TransferPath>
    {
        public static TransferPathComparer Instance { get; } = new();

        public bool Equals(TransferPath? x, TransferPath? y) => ReferenceEquals(x, y) ||
            x is not null && y is not null && x.SamePath(y);

        public int GetHashCode(TransferPath path) => path.Local is { } local
            ? StringComparer.Ordinal.GetHashCode(Path.TrimEndingDirectorySeparator(local))
            : RemotePathComparer.Instance.GetHashCode(path.Remote!);
    }

    private sealed record CopyCommit(TransferAttributes? Staged, TransferSnapshot? Before, TransferSnapshot? After, TransferAttributes Source);

    private readonly record struct PlanningCheckpoint(int Entries, long Bytes, int RetryItems);

    private sealed class Traversal(TransferRun run, Func<TransferPath, ValueTask> warn)
    {
        public Dictionary<TransferPath, bool>? InitialChildren { get; set; }
        public bool InitialCapacityReported { get; set; }
        public Dictionary<TransferPath, bool>? RetryChildren { get; set; }
        public Dictionary<TransferPath, Plan>? CoveredRetryChildren { get; set; }
        public RetryEvidenceIndex? RetrySizes { get; set; }
        public void RememberRetrySize(TransferPath target, TransferPath source, long? size, bool replace = true)
        {
            if (size is { } known) RetrySizes?.Record(target, source, known, replace);
        }
        public void MarkChildReported(TransferPath path)
        {
            if (RetryChildren is { } children) children[path] = true;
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
