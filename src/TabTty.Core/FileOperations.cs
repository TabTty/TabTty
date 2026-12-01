using System.Collections.ObjectModel;

namespace TabTty.Core;

internal sealed record TransferItem(TransferPath Path, string? Name, string Label, TransferAttributes Attributes);

internal sealed class TransferPath
{
    public string? Local { get; }
    public byte[]? Remote { get; }
    public TransferFileIdentity? DirectoryIdentity { get; set; }
    public string? LocalObservationKey { get; set; }
    internal FileObjectIdentity? StagedIdentity { get; set; }
    internal (ulong Volume, Guid File)? StagedLocalIdentity { get; set; }
    internal long? StagedWriteLimit { get; set; }
    internal long? StagedWrittenBytes { get; set; }
    internal bool DownloadStage { get; set; }
    public TransferPath? ParentPath { get; init; }
    public TransferPath(string local) => Local = local;
    public TransferPath(byte[] remote) => Remote = remote;

    public bool SamePath(TransferPath other) => Local is { } local
        ? other.Local is { } target && string.Equals(Path.TrimEndingDirectorySeparator(local),
            Path.TrimEndingDirectorySeparator(target), StringComparison.Ordinal)
        : other.Remote is { } remote && Remote.AsSpan().SequenceEqual(remote);

    internal static bool IsRemotePathOrDescendant(ReadOnlySpan<byte> path, ReadOnlySpan<byte> directory) =>
        !directory.IsEmpty && path.StartsWith(directory) &&
        (path.Length == directory.Length || directory[^1] == '/' || path[directory.Length] == '/');
}

internal readonly record struct TransferFileIdentity(uint Volume, ulong File);

internal interface IFileOperationIo
{
    bool IsOpen { get; }
    string Display(TransferPath path);
    TransferPath Child(TransferPath directory, string name);
    TransferPath Parent(TransferPath path);
    Task<TransferItem[]> ListAsync(TransferPath directory, CancellationToken token);
    Task<TransferItem[]> ListAsync(TransferPath directory, CancellationToken token, Action<TransferPath, TransferItem[]> observeListing)
        => ListAsync(directory, token);
    Task<TransferItem[]> ListAsync(TransferPath directory, CancellationToken token, Action<TransferPath, TransferItem[]> observeListing,
        Action<TransferAttributes> observeDirectoryAttributes) => ListAsync(directory, token, observeListing);
    Task<TransferItem[]> ListPathEvidenceAsync(TransferPath directory, CancellationToken token,
        Action<TransferPath, TransferItem[]>? observeListing = null) =>
        observeListing is null ? ListAsync(directory, token) : ListAsync(directory, token, observeListing);
    async Task<string?[]> ListRemoteNamesAsync(TransferPath directory, CancellationToken token,
        Action<TransferPath, TransferItem[]> observeListing) =>
        (await TransferSnapshot.ReadObservedListingAsync(this, directory, token, observeListing)).Select(row => row.Name).ToArray();
    Task<TransferAttributes?> StatAsync(TransferPath path, CancellationToken token);
    Task<string?> GetLocalDestinationNameAsync(TransferPath path, (ulong Volume, Guid File) expected, CancellationToken token)
        => Task.FromResult<string?>(null);
    Task<string?> GetLocalDestinationShortNameAsync(TransferPath path, (ulong Volume, Guid File) expected, CancellationToken token)
        => Task.FromResult<string?>(null);
    Task<bool> IsCaseSensitiveAsync(TransferPath path, CancellationToken token);
    async Task<IEqualityComparer<string>> GetDestinationNameComparerAsync(TransferPath directory, CancellationToken token)
        => TransferBatch.DestinationNameComparer(directory, await IsCaseSensitiveAsync(directory, token));
    Task CreateAsync(TransferPath path, CancellationToken token);
    Task CreateAsync(TransferPath path, CancellationToken token, Action<TransferPath, TransferItem[]> observeListing)
        => CreateAsync(path, token);
    Task RenameAsync(TransferPath source, TransferPath target, bool replace, CancellationToken token);
    Task RenameAsync(TransferPath source, TransferPath target, bool replace, CancellationToken token,
        Action<TransferPath, TransferItem[]> observeListing)
        => RenameAsync(source, target, replace, token);
    Task PublishStagedAsync(TransferPath source, TransferPath target, bool replace,
        Action<TransferPath, TransferItem[]> observeListing, CancellationToken token)
        => RenameAsync(source, target, replace, token);
    Task<bool> TryCommitLocalAsync(TransferPath source, TransferPath target, TransferAttributes? approved, CancellationToken token);
    Task DeleteAsync(TransferPath path, TransferKind kind, CancellationToken token, TransferAttributes? expected = null);
    async Task DeleteStagedAsync(TransferPath path, StagedCleanup expected, CancellationToken token)
    {
        if (path.Remote is not null && !await expected.VerifyRemoteAsync(this, path, token)) return;
        await DeleteAsync(path, TransferKind.File, token);
    }
    Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token, bool contentVerified = false);
    Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token, bool contentVerified,
        Action<TransferPath, TransferItem[]> observeListing)
        => DeleteMovedSourceAsync(path, expected, token, contentVerified);
    Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token, bool contentVerified,
        Action<TransferPath, TransferItem[]> observeListing, Action<TransferAttributes> observeAttributes)
        => DeleteMovedSourceAsync(path, expected, token, contentVerified, observeListing);
    Task RecycleAsync(TransferPath path, CancellationToken token);
    Task<StagedCopy> StageAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
        Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence? size = null);
    Task<StagedCopy> StageAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
        Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence? size,
        Action<TransferPath, TransferItem[]> observeSourceListing, Action<TransferPath, TransferItem[]>? observeDestinationListing)
        => StageAsync(source, temporary, snapshot, progress, creation, token, size);
    Task<bool> TrySetStagedTimeAsync(TransferPath temporary, TransferAttributes staged, DateTimeOffset modified,
        Action<TransferAttributes> observeRemote, CancellationToken token) => Task.FromResult(false);
    Task<bool> TrySetStagedTimeAsync(TransferPath temporary, TransferAttributes staged, DateTimeOffset modified,
        Action<TransferAttributes> observeRemote, CancellationToken token, Action<TransferPath, TransferItem[]> observeListing)
        => TrySetStagedTimeAsync(temporary, staged, modified, observeRemote, token);
    Task<TransferAttributes?> ReadRemoteHandleAttributesAsync(TransferPath path, CancellationToken token,
        Action<TransferAttributes>? observe = null) =>
        Task.FromResult<TransferAttributes?>(null);
    Task<TransferAttributes?> ReadRemoteHandleAttributesAsync(TransferPath path, CancellationToken token,
        Action<TransferAttributes>? observe, Action<TransferPath, TransferItem[]> observeListing)
        => ReadRemoteHandleAttributesAsync(path, token, observe);
    Task RecheckAsync(TransferPath source, TransferAttributes expected, long? length, CancellationToken token,
        TransferReadEvidence? size = null);
    bool SupportsHistory => false;
    Task<byte[]> FingerprintAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        TransferReadEvidence? size = null) =>
        Task.FromException<byte[]>(new SftpException(SftpFailure.Unsupported));
    Task<byte[]> FingerprintAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        TransferReadEvidence? size, Action<TransferPath, TransferItem[]> observeListing)
        => FingerprintAsync(path, expected, token, size);
    Task<TransferPath> ResolveDirectoryAsync(TransferPath path, CancellationToken token) => Task.FromResult(path);
    Task<TransferPath> ResolveDirectoryAsync(TransferPath path, CancellationToken token, Action<TransferPath, TransferItem[]> observeListing)
        => ResolveDirectoryAsync(path, token);
}

internal enum TransferQuestionKind { Overwrite, Delete, PermanentDelete, Irreversible }
internal enum FileMutation { CreateFolder, Rename, Delete }
internal enum StageCreation { Confirmed, Unconfirmed }
internal readonly record struct StagedCopy(bool MetadataWarning, long Bytes, DateTimeOffset? AppliedModified = null);
internal readonly record struct StagedCleanup(TransferAttributes Observed, long? MinimumBytes, long? MaximumBytes)
{
    public Action<TransferPath, TransferItem[]>? ObserveParentListing { get; init; }

    public StagedCleanup WithObservation(TransferAttributes actual) => this with { Observed = Check(actual) };

    public Task<bool> VerifyRemoteAsync(IFileOperationIo files, TransferPath path, CancellationToken token)
        => VerifyRemoteAsync(files, path, token, (parent, listToken) => files.ListPathEvidenceAsync(parent, listToken));

    public async Task<bool> VerifyRemoteAsync(IFileOperationIo files, TransferPath path, CancellationToken token,
        Func<TransferPath, CancellationToken, Task<TransferItem[]>> listDirectory)
    {
        if (await files.StatAsync(path, token) is not { } actual) return false;
        Check(actual);
        if (NeedsEvidence(actual))
        {
            var observe = ObserveParentListing;
            TransferAttributes? listed = await TransferSnapshot.TryReadRemoteFileListingAsync(files, path, token,
                observe is null ? listDirectory : async (parent, listToken) =>
                {
                    TransferItem[] rows = await listDirectory(parent, listToken);
                    observe(parent, rows);
                    return rows;
                });
            if (listed is null) throw new SftpException(SftpFailure.SourceChanged);
            actual = TransferSnapshot.MergeAttributes(actual, listed);
            Check(actual);
            if (await files.StatAsync(path, token) is not { } latest) return false;
            actual = TransferSnapshot.MergeFinalRemovalAttributes(latest, actual, listed.Kind, TransferKind.File);
            Check(actual);
            if (NeedsEvidence(actual)) throw new SftpException(SftpFailure.SourceChanged);
        }
        return true;
    }

    private bool NeedsEvidence(TransferAttributes actual) =>
        actual.Kind == TransferKind.Unknown ||
        actual.Size is null && (Observed.Size is not null || MinimumBytes is not null || MaximumBytes is not null) ||
        actual.Modified is null && Observed.Modified is not null;

    private TransferAttributes Check(TransferAttributes actual)
    {
        if (actual.Kind is not (TransferKind.File or TransferKind.Unknown) ||
            actual.Size is { } size && (size < MinimumBytes || size > MaximumBytes))
            throw new SftpException(SftpFailure.SourceChanged);
        return TransferSnapshot.MergeAttributes(Observed, actual);
    }
}

internal sealed class TransferReadEvidence(long? observed, long? fallback = null, long? required = null)
{
    public long? Observed { get; private set; } = observed;
    public long? ReadLimit => Observed ?? required;
    public long? Value => ReadLimit ?? fallback;
    public DateTimeOffset? Modified { get; private set; }
    public long? CompletedLength { get; private set; }
    public bool HasConflict { get; private set; }

    public void Complete(long bytes) => CompletedLength = bytes;

    public void Observe(long? size)
    {
        if (size is null) return;
        if (Observed is { } known && known != size || required is { } saved && saved != size)
        {
            HasConflict = true;
            throw SftpException.PathChanged();
        }
        Observed = size;
    }

    public void ObserveModified(DateTimeOffset? modified)
    {
        if (modified is null) return;
        if (Modified is { } known && known != modified) throw SftpException.PathChanged();
        Modified = modified;
    }
}
internal sealed record TransferQuestion(TransferQuestionKind Kind, TransferPath Path,
    TransferItem? Source = null, TransferAttributes? Existing = null, IReadOnlyList<TransferItem>? Selection = null,
    CancellationToken Lifetime = default, bool Permanent = false);
internal abstract record FileOperationUpdate
{
    internal sealed record Started : FileOperationUpdate;
    internal sealed record Entry(string Path, string Reason, FileMutation? Mutation = null, string? Destination = null) : FileOperationUpdate
    {
        public string DisplayPath => Destination is null ? Path : $"{Path} → {Destination}";
        internal int DetailLength => Path.Length + Reason.Length + (Destination?.Length ?? 0) + (TemporaryPath?.Length ?? 0);
        internal string? TemporaryPath { get; init; }
        internal object? RetryId { get; init; }
    }
    internal sealed record Progress(string Path, long Bytes, long? Total) : FileOperationUpdate;
}

// The owner is connection-scoped and has no reference to a transfer window.
internal sealed class FileOperationOwnership
{
    private readonly object gate = new();
    private bool active;
    private bool needsRefresh;
    private int pending;
    private long revision;
    private long refreshGeneration;
    private object? listingWindow;
    private ListingRead? localRead, remoteRead;
    public event Action? Changed;
    public bool IsBusy { get { lock (gate) return active || pending != 0; } }
    public bool NeedsRefresh { get { lock (gate) return needsRefresh; } }
    public long Revision { get { lock (gate) return revision; } }
    public bool TryEnter()
    {
        lock (gate)
        {
            if (active || pending != 0 || needsRefresh) return false;
            active = true;
            revision++;
            return true;
        }
    }
    public void Leave() { lock (gate) active = false; Changed?.Invoke(); }
    public void RequireRefresh()
    {
        lock (gate)
        {
            needsRefresh = true;
            InvalidateListings();
        }
    }
    public long? RefreshRevision
    {
        get { lock (gate) return needsRefresh && !active && pending == 0 ? refreshGeneration : null; }
    }
    public void OpenListings(object window)
    {
        lock (gate)
        {
            listingWindow = window;
            localRead = remoteRead = null;
        }
    }

    public void CloseListings(object window)
    {
        lock (gate)
        {
            if (listingWindow != window) return;
            listingWindow = null;
            localRead = remoteRead = null;
        }
    }

    public ListingRead? BeginListing(object window, bool remote)
    {
        lock (gate)
        {
            if (listingWindow != window) return null;
            var read = needsRefresh && !active && pending == 0 ? new ListingRead(remote, refreshGeneration) : null;
            if (remote) remoteRead = read;
            else localRead = read;
            return read;
        }
    }

    public void DisplayListing(object window, ListingRead? read)
    {
        lock (gate)
        {
            if (listingWindow != window || read is null || (read.Remote ? remoteRead : localRead) != read ||
                !needsRefresh || active || pending != 0) return;
            read.Displayed = true;
            if (localRead?.Displayed != true || remoteRead?.Displayed != true) return;
            needsRefresh = false;
            localRead = remoteRead = null;
        }
        Changed?.Invoke();
    }

    private void InvalidateListings()
    {
        refreshGeneration++;
        localRead = remoteRead = null;
    }

    internal sealed class ListingRead(bool remote, long revision)
    {
        public bool Remote { get; } = remote;
        public long Revision { get; } = revision;
        internal bool Displayed { get; set; }
    }
    public void Track(Task task)
    {
        lock (gate)
        {
            pending++;
            if (needsRefresh) InvalidateListings();
        }
        _ = RetireAsync(task);
    }
    private async Task RetireAsync(Task task)
    {
        try { await task.ConfigureAwait(false); }
        catch (Exception) when (task.IsFaulted || task.IsCanceled) { }
        finally
        {
            lock (gate) pending--;
            Changed?.Invoke();
        }
    }
}

internal sealed partial class FileOperations
{
    private static readonly SemaphoreSlim Batches = new(4);
    private TransferBatch? transferBatch;
    private TransferBatch batch => transferBatch ??= new(files, ReserveUnresolved);
    private sealed record RetryState(IReadOnlyList<TransferBatch.RetryItem> Items,
        (TransferPath Selected, TransferPath Resolved)? DestinationAlias,
        Dictionary<TransferPath, TransferPath>? SourceDirectoryAliases);
    private RetryState? retryState;
    private const int DetailCharacters = 2_000_000;
    internal const string Omission = "TransferResultsLimit";
    private const int DetailEntries = SftpClient.MaxEntries - 1;
    private static readonly int LongestFailureKey = "Sftp".Length + Enum.GetNames<SftpFailure>().Max(name => name.Length);
    private readonly IFileOperationIo files;
    private readonly FileOperationOwnership ownership;
    private readonly CancellationToken lifetime;
    private readonly ObservableCollection<FileOperationUpdate.Entry> current = [];
    private CancellationTokenSource? running;
    private long resultGeneration;
    private int characters;
    private bool omitted;
    private int reservedEntries;
    private int reservedCharacters;

    public bool IsRunning => running is not null;
    public bool CanStart => !lifetime.IsCancellationRequested && files.IsOpen && !ownership.IsBusy && !ownership.NeedsRefresh;
    public bool CanRetry => CanStart && retryState is not null;
    public ReadOnlyObservableCollection<FileOperationUpdate.Entry> Results { get; }
    private int DetailCount => current.Count - (omitted ? 1 : 0);

    public FileOperations(IFileOperationIo files, FileOperationOwnership ownership, CancellationToken lifetime)
    {
        this.files = files;
        this.ownership = ownership;
        this.lifetime = lifetime;
        Results = new(current);
    }

    public FileOperationUpdate.Entry[] UnresolvedForClose() =>
        Results.Where(entry => IsUnresolved(entry.Reason)).ToArray();
    public event Action<FileOperationUpdate>? Changed;
    public void Cancel() => running?.Cancel();

    public Task<string>? Copy(TransferItem[] source, TransferPath target, Func<TransferQuestion, ValueTask<TransferChoice>> confirm)
        => Transfer(source, target, confirm, move: false);

    public Task<string>? Move(TransferItem[] source, TransferPath target, Func<TransferQuestion, ValueTask<TransferChoice>> confirm)
        => Transfer(source, target, confirm, move: true);

    private Task<string>? Transfer(TransferItem[] source, TransferPath target,
        Func<TransferQuestion, ValueTask<TransferChoice>> confirm, bool move)
    {
        var effects = new TransferRun(files.SupportsHistory) { Move = move };
        return Start(token => RunTransferAsync(source, target, confirm, effects, token), transfer: true, effects: effects);
    }

    private Task RunTransferAsync(TransferItem[] source, TransferPath target, Func<TransferQuestion, ValueTask<TransferChoice>> confirm,
        TransferRun effects, CancellationToken token, IReadOnlyDictionary<TransferItem, string>? names = null,
        IReadOnlyDictionary<string, TransferSnapshot>? expected = null, IEnumerable<TransferItem>? reservedNames = null) =>
        batch.RunAsync(source, target,
            (item, path, attributes) => AskAsync(new(TransferQuestionKind.Overwrite, path, item, attributes), confirm, token),
            path => WarnIrreversibleAsync(path, confirm, token), AddResult, Report, effects, token, names, expected, reservedNames);

    private static async ValueTask WarnIrreversibleAsync(TransferPath path, Func<TransferQuestion, ValueTask<TransferChoice>> confirm,
        CancellationToken token)
    {
        if (await AskAsync(new(TransferQuestionKind.Irreversible, path), confirm, token) != TransferChoice.Overwrite)
            throw new OperationCanceledException();
    }

    public Task<string>? Retry(Func<TransferQuestion, ValueTask<TransferChoice>> confirm)
    {
        if (!CanStart || retryState is not { } previous) return null;
        var effects = new TransferRun(files.SupportsHistory)
        {
            DestinationAlias = previous.DestinationAlias,
            SourceDirectoryAliases = previous.SourceDirectoryAliases,
        };
        return Start(async token =>
        {
            try
            {
                effects.TrackKnownSourceAliases(files);
                foreach (var item in previous.Items)
                    if (item.Plan.Expected is not null) effects.TrackRetrySourceDirectories(files, item.Plan.Source.Path);
                await effects.VerifyDestinationAliasAsync(files, token);
            }
            catch (OperationCanceledException)
            {
                foreach (var item in previous.Items)
                    AddResult(files.Display(item.Plan.Target), "TransferUnfinished");
                throw;
            }
            catch (Exception error) when (TransferBatch.IsFileError(error))
            {
                effects.Failed = true;
                TransferPath? selected = (error as SftpException)?.ObservedPath ?? effects.DestinationAlias?.Selected;
                var first = previous.Items[0];
                effects.RetryItems.Add(first);
                string firstTarget = files.Display(first.Plan.Target);
                AddResult(new(selected is not null ? files.Display(selected) : firstTarget, TransferBatch.ErrorKey(error),
                    Destination: selected is null || selected.SamePath(first.Plan.Target) ? null : firstTarget)
                { RetryId = first.FailureId });
                foreach (var item in previous.Items.Skip(1))
                {
                    AddResult(files.Display(item.Plan.Target), "TransferUnfinished");
                }
                if (TransferBatch.StopsTraversal(error)) throw;
                return;
            }
            await batch.RetryAsync(previous.Items,
                (item, path, attributes) => AskAsync(new(TransferQuestionKind.Overwrite, path, item, attributes), confirm, token),
                path => WarnIrreversibleAsync(path, confirm, token), AddResult, Report, effects, token);
        }, transfer: true, effects: effects, retry: previous.Items);
    }

    public Task<string>? Create(TransferPath parent, string name) => Start(async token =>
    {
        TransferPath path = files.Child(parent, name);
        try { await files.CreateAsync(path, token); }
        catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
        {
            AddResult(new(files.Display(path), "SftpUnknownOutcome", FileMutation.CreateFolder));
            throw;
        }
        activeEffects!.Modified = true;
        AddResult(files.Display(path), "TransferDone");
    });

    public Task<string>? Rename(TransferPath parent, TransferItem item, string name) =>
        Start(token => RenameItemAsync(parent, item, name, token));

    public Task<string>? MoveToFolder(TransferItem[] selection, TransferPath folder)
    {
        var effects = new TransferRun(files.SupportsHistory) { Move = true };
        return Start(async token =>
        {
            effects.TrackRemoteDirectoryChain(files, folder);
            var excluded = new List<TransferItem>();
            var items = TransferSnapshot.MergeSelectedItems(selection, (item, error) =>
            {
                excluded.Add(item);
                effects.Failed = true;
                effects.RecordSourceFailure(item.Path, error);
                AddResult(item.Label, TransferBatch.ErrorKey(error));
            });
            foreach (TransferItem item in items.Values)
                effects.TrackRemoteDirectoryCandidate(files, item.Path, item.Attributes);
            var collisions = await FindDestinationCollisionsAsync(items.Values.Concat(excluded)
                .Select(item => (item, item.Name, items.ContainsKey(item.Path))), folder, effects, token);
            await MoveWithinAsync(items.Values.Where(item => !collisions.Contains(item.Path)), folder, effects, token);
        }, effects: effects);
    }

    private async Task<HashSet<TransferPath>> FindDestinationCollisionsAsync(
        IEnumerable<(TransferItem Item, string? Name, bool Eligible)> entries,
        TransferPath folder, TransferRun run, CancellationToken token, HashSet<TransferPath>? rejected = null)
    {
        var names = new List<(TransferItem Item, string Name, bool Eligible)>();
        var blocked = rejected ?? new(TransferBatch.TransferPathComparer.Instance);
        foreach (var (item, name, eligible) in entries)
        {
            token.ThrowIfCancellationRequested();
            try
            {
                if (name is null) throw new SftpException(SftpFailure.InvalidName);
                files.Child(folder, name);
                if (folder.Remote is not null) TransferBatch.DestinationNameKey(folder, name);
                names.Add((item, name, eligible));
            }
            catch (Exception error) when (TransferBatch.IsFileError(error))
            {
                if (!eligible) continue;
                Reject(item, TransferBatch.DestinationNameErrorKey(error));
            }
        }
        if (names.Count < 2) return blocked;
        IEqualityComparer<string> comparer;
        try { comparer = await run.GetDestinationNameComparerAsync(files, folder, token); }
        catch (Exception error) when (TransferBatch.IsFileError(error))
        {
            if (run.GetSourceChange(folder, out TransferPath? observed) is PathChange.Missing or PathChange.Replaced)
            {
                var changed = observed ?? (error as SftpException)?.ObservedPath ?? folder;
                AddResult(files.Display(changed), "SftpDestinationChanged");
                foreach (var entry in names)
                    if (entry.Eligible) Reject(entry.Item, "TransferUnfinished");
                return blocked;
            }
            foreach (var entry in names)
                if (entry.Eligible) Reject(entry.Item, TransferBatch.ErrorKey(error));
            throw;
        }
        foreach (var group in names.GroupBy(entry => entry.Name, comparer))
            if (group.Skip(1).Any())
                foreach (var entry in group)
                    if (entry.Eligible) Reject(entry.Item, "TransferCollision");
        return blocked;

        void Reject(TransferItem item, string reason)
        {
            blocked.Add(item.Path);
            run.Failed = true;
            AddResult(item.Label, reason);
        }
    }

    private async Task MoveWithinAsync(IEnumerable<TransferItem> selection, TransferPath folder, TransferRun effects, CancellationToken token,
        IReadOnlyDictionary<string, TransferSnapshot>? expected = null, Func<TransferItem, Task>? remoteFallback = null)
    {
        // An explicit short name must be in place before a long name can claim it as an alias.
        if (folder.Local is not null) selection = selection.OrderBy(item => TransferBatch.IsDosAliasName(item.Name) ? 0 : 1);
        using var items = selection.GetEnumerator();
        while (items.MoveNext())
        {
            TransferItem item = items.Current;
            Exception? interruption = null;
            bool copying = false;
            try
            {
                token.ThrowIfCancellationRequested();
                if ((item.Path.Local is null) != (folder.Local is null)) throw new SftpException(SftpFailure.Unsupported);
                if (item.Name is null) throw new SftpException(SftpFailure.InvalidName);
                effects.ThrowIfDestinationChanged(folder);
                TransferPath target = files.Child(folder, item.Name);
                TransferSnapshot? snapshot = expected?.GetValueOrDefault(TransferSnapshot.NameOf(item.Path));
                try { interruption = await MoveWithHistoryAsync(item, target, effects, token, snapshot); }
                catch (SftpException error) when (remoteFallback is not null && item.Path.Remote is not null &&
                    snapshot is not null && effects.GetCutSourceOutcome(item.Path) != CutSourceOutcome.Moved &&
                    error.Failure is SftpFailure.Unsupported or SftpFailure.ServerError)
                {
                    if (await effects.ObservePathAsync(target, () => files.StatAsync(target, token)) is not null) throw;
                    await effects.VerifySourceAsync(files, snapshot, item.Path, token);
                    copying = true;
                    await remoteFallback(item);
                }
            }
            catch (OperationCanceledException)
            {
                if (!copying) AddResult(files.Display(item.Path), "TransferUnfinished");
                ReportRemaining();
                throw;
            }
            catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
            {
                ReportRemaining();
                throw;
            }
            catch (Exception error) when (TransferBatch.IsFileError(error) &&
                error is not SftpException { Failure: SftpFailure.UnknownOutcome or SftpFailure.Disconnected })
            {
                effects.Failed = true;
                TransferPath? observed = error is SftpException { Failure: SftpFailure.DestinationChanged } changed
                    ? changed.ObservedPath : null;
                if (!TransferBatch.StopsTraversal(error))
                    observed ??= effects.ChangedDestinationDirectory(folder);
                if (observed is not null)
                {
                    AddResult(files.Display(observed), "SftpDestinationChanged");
                    AddResult(files.Display(item.Path), "TransferUnfinished");
                    ReportRemaining();
                    return;
                }
                AddResult(item.Label, TransferBatch.ErrorKey(error));
            }
            if (interruption is not null)
            {
                ReportRemaining();
                System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(interruption);
            }
        }

        void ReportRemaining()
        {
            while (items.MoveNext())
                AddResult(files.Display(items.Current.Path), "TransferUnfinished");
        }
    }

    private Task RenameItemAsync(TransferPath parent, TransferItem item, string name, CancellationToken token)
        => RenameItemAsync(item, files.Child(parent, name), token);

    private async Task RenameItemAsync(TransferItem item, TransferPath target, CancellationToken token)
    {
        TransferRun run = activeEffects!;
        TransferPath directory = files.Parent(target);
        run.ThrowIfSourceChanged(item.Path);
        run.ThrowIfDestinationChanged(directory);
        TransferAttributes? existing;
        try { existing = await run.ObservePathAsync(target, () => files.StatAsync(target, token)); }
        catch (Exception error) when (TransferBatch.IsKnownPathChange(error))
        {
            run.ThrowIfDestinationChanged(directory);
            throw;
        }
        if (existing is not null)
            throw new SftpException(SftpFailure.ServerError);
        if (await run.StatSourceAsync(files, item.Path, token, item.Attributes) is not { } current)
            throw SftpException.PathMissing();
        if (TransferAttributes.Changed(item.Attributes, current))
            throw new SftpException(SftpFailure.SourceChanged);
        run.ThrowIfDestinationChanged(directory);
        run.ThrowIfHistoryChanged();
        try
        {
            await files.RenameAsync(item.Path, target, replace: false, token, (parent, rows) =>
            {
                run.ObserveBeforeHistoryMutation(parent, rows);
                run.ThrowIfSourceChanged(item.Path);
                run.ThrowIfDestinationChanged(directory);
            });
        }
        catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
        {
            AddResult(new(files.Display(item.Path), "SftpUnknownOutcome", FileMutation.Rename, files.Display(target)));
            throw;
        }
        catch (Exception error) when (TransferBatch.IsKnownPathChange(error))
        {
            if (error is SftpException { ObservedPathChange: not PathChange.None } confirmed)
            {
                run.RecordSourceFailure(item.Path, confirmed);
                if (run.Move && run.GetSourceChange(item.Path) is not (PathChange.Missing or PathChange.Replaced))
                    run.ThrowIfDestinationChanged(directory);
            }
            else if (run.Move && !token.IsCancellationRequested)
            {
                // A rename's missing status can refer to either side of the operation.
                try { await run.StatSourceAsync(files, item.Path, token, item.Attributes); }
                catch (Exception recheckError) when (recheckError is OperationCanceledException || TransferBatch.IsFileError(recheckError)) { }
            }
            throw;
        }
        run.Modified = true;
        AddResult(files.Display(target), "TransferDone");
    }

    public Task<string>? Delete(TransferPath parent, TransferItem[] items,
        Func<TransferQuestion, ValueTask<TransferChoice>> confirm, bool permanent = false) => Start(async token =>
    {
        TransferItem[] selection = TransferSnapshot.MergeSelectedItems(items,
            (item, error) => AddResult(files.Display(item.Path), TransferBatch.ErrorKey(error))).Values.ToArray();
        if (selection.Length == 0) return;
        bool direct = permanent || parent.Remote is not null;
        if (direct)
        {
            TransferRun run = activeEffects!;
            var verified = new List<TransferItem>(selection.Length);
            foreach (TransferItem item in selection)
            {
                token.ThrowIfCancellationRequested();
                try
                {
                    TransferAttributes? actual = await run.StatSourceAsync(files, item.Path, token, item.Attributes);
                    if (actual is null || TransferAttributes.Changed(item.Attributes, actual))
                        throw new SftpException(SftpFailure.SourceChanged);
                    if (item.Path.Remote is not null) actual = TransferSnapshot.MergeAttributes(actual, item.Attributes);
                    if (actual.Kind == TransferKind.Unknown)
                        actual = await TransferSnapshot.RequirePathKindAsync(files, item.Path, actual, TransferKind.Unknown, token);
                    verified.Add(item with { Attributes = actual });
                }
                catch (Exception error) when (TransferBatch.IsFileError(error))
                {
                    run.RecordSourceFailure(item.Path, error);
                    AddResult(item.Label, TransferBatch.ErrorKey(error));
                }
            }
            selection = verified.ToArray();
            if (selection.Length == 0) return;
        }
        if (await AskAsync(new(TransferQuestionKind.Delete, parent, Selection: Array.AsReadOnly(selection), Permanent: direct), confirm, token)
            != TransferChoice.Overwrite) throw new OperationCanceledException();
        await DeleteTreeAsync(direct, selection, confirm, token);
    });

    private Task<string>? Start(Func<CancellationToken, Task> execute, bool transfer = false, TransferRun? effects = null,
        Func<TransferRun, HistoryEntry>? nextHistory = null, IReadOnlyList<TransferBatch.RetryItem>? retry = null)
    {
        if (!CanStart || !ownership.TryEnter()) return null;
        if (transfer && !Batches.Wait(0))
        {
            ownership.Leave();
            return Task.FromResult("SftpCapacity");
        }
        var source = CancellationTokenSource.CreateLinkedTokenSource(lifetime);
        var run = effects ?? new TransferRun(false);
        activeEffects = run;
        running = source;
        resultGeneration++;
        retryState = null;
        return RunAsync();

        async Task<string> RunAsync()
        {
            bool finished = false;
            try
            {
                if (retry is null)
                {
                    characters = 0;
                    omitted = false;
                    current.Clear();
                }
                else
                {
                    var failures = retry.Select(item => item.FailureId).ToHashSet();
                    for (int index = DetailCount - 1; index >= 0; index--)
                    {
                        if (current[index].RetryId is not { } id || !failures.Contains(id)) continue;
                        characters -= current[index].DetailLength;
                        current.RemoveAt(index);
                    }
                }
                Changed?.Invoke(new FileOperationUpdate.Started());
                await execute(source.Token);
                finished = true;
                return "TransferFinished";
            }
            catch (OperationCanceledException) { return "TransferCancelled"; }
            catch (Exception error) when (TransferBatch.IsFileError(error))
            {
                if (error is SftpException { Failure: SftpFailure.UnknownOutcome })
                {
                    run.Uncertain = true;
                    ownership.RequireRefresh();
                }
                return TransferBatch.ErrorKey(error);
            }
            finally
            {
                if (lifetime.IsCancellationRequested) history = null;
                else if (run.Modified || run.Uncertain)
                    history = finished && !run.Failed && !run.Uncertain && run.DescribesChanges &&
                        (run.Changes.Count != 0 || nextHistory is not null)
                        ? nextHistory?.Invoke(run) ?? new(run.Changes.ToArray(), run.Move, Redo: false) : null;
                if (run.Modified && run.HistoryUnavailable && !lifetime.IsCancellationRequested)
                    AddResult("", "TransferHistoryUnavailable");
                retryState = run.RetryItems.Count == 0 ? null : new(run.RetryItems, run.DestinationAlias, run.SourceDirectoryAliases);
                activeEffects = null;
                running = null;
                source.Dispose();
                if (transfer) Batches.Release();
                ownership.Leave();
            }
        }
    }

    private static async ValueTask<TransferChoice> AskAsync(TransferQuestion question,
        Func<TransferQuestion, ValueTask<TransferChoice>> confirm, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        Task<TransferChoice> answer = confirm(question with { Lifetime = token }).AsTask();
        try
        {
            TransferChoice choice = await answer.WaitAsync(token);
            token.ThrowIfCancellationRequested();
            return choice;
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested)
        {
            _ = answer.ContinueWith(static task => _ = task.Exception, CancellationToken.None,
                TaskContinuationOptions.OnlyOnFaulted | TaskContinuationOptions.ExecuteSynchronously, TaskScheduler.Default);
            throw;
        }
    }

    private void AddResult(string path, string key) => AddResult(new(path, key));

    private void AddResult(FileOperationUpdate.Entry entry)
    {
        if (entry.Reason == Omission) { MarkOmitted(); return; }
        bool priority = IsUnresolved(entry.Reason);
        int size = entry.DetailLength;
        if (priority) MakeRoom(1, size);
        if (DetailCount + reservedEntries >= DetailEntries ||
            size > DetailCharacters - Omission.Length - characters - reservedCharacters)
        {
            MarkOmitted();
            return;
        }
        characters += size;
        current.Insert(DetailCount, entry);
        Changed?.Invoke(entry);
    }

    private static bool IsUnresolved(string key) =>
        key is "TransferTemporaryRemains" or "TransferTemporaryCreationUnknown" or "SftpUnknownOutcome";

    private void MarkOmitted()
    {
        if (omitted) return;
        omitted = true;
        var notice = new FileOperationUpdate.Entry("", Omission);
        current.Add(notice);
        Changed?.Invoke(notice);
    }

    private void MakeRoom(int entries, int size)
    {
        int index = DetailCount - 1;
        while (DetailCount + entries > DetailEntries || characters + size > DetailCharacters - Omission.Length)
        {
            while (index >= 0 && IsUnresolved(current[index].Reason)) index--;
            if (index < 0) break;
            var entry = current[index];
            characters -= entry.DetailLength;
            current.RemoveAt(index--);
            MarkOmitted();
        }
    }

    private IDisposable ReserveUnresolved(string temporary, string destination)
    {
        const int entries = 2;
        int size = 2 * (temporary.Length + destination.Length) +
            Math.Max("TransferTemporaryCreationUnknown".Length, "TransferTemporaryRemains".Length + LongestFailureKey);
        MakeRoom(entries, size);
        if (DetailCount + entries > DetailEntries || characters + size > DetailCharacters - Omission.Length)
            throw new SftpException(SftpFailure.Capacity);
        reservedEntries += entries;
        reservedCharacters += size;
        return new DetailReservation(() => { reservedEntries -= entries; reservedCharacters -= size; });
    }

    private sealed class DetailReservation(Action release) : IDisposable
    {
        private Action? retire = release;
        public void Dispose() => Interlocked.Exchange(ref retire, null)?.Invoke();
    }

    private void Report(string path, long bytes, long? total) =>
        Changed?.Invoke(new FileOperationUpdate.Progress(path, bytes, total));

    private async Task DeleteTreeAsync(bool permanent, TransferItem[] items, Func<TransferQuestion, ValueTask<TransferChoice>> confirm, CancellationToken token)
    {
        var plans = new List<Deletion>();
        TransferRun run = activeEffects!;
        var budget = new TransferSnapshotBudget(metadataLimit: 16 * 1024 * 1024);
        foreach (TransferItem item in items)
        {
            token.ThrowIfCancellationRequested();
            try { plans.Add(await BuildAsync(item, 0)); }
            catch (Exception error) when (TransferBatch.IsFileError(error))
            {
                run.RecordSourceFailure(item.Path, error);
                AddResult(error is SftpException { ObservedPath: { } observed } ? files.Display(observed) : item.Label,
                    TransferBatch.ErrorKey(error));
            }
        }
        int index = 0;
        try
        {
            for (; index < plans.Count; index++)
            {
                token.ThrowIfCancellationRequested();
                Deletion plan = plans[index];
                if (!permanent)
                {
                    try
                    {
                        await run.CheckSourceAsync(plan.Item.Path, () => files.RecheckAsync(plan.Item.Path, plan.Item.Attributes, null, token));
                    }
                    catch (Exception error) when (TransferBatch.IsFileError(error))
                    {
                        plan.Reported = true;
                        AddResult(plan.Item.Label, TransferBatch.ErrorKey(error));
                        continue;
                    }
                    try
                    {
                        await run.CheckSourceAsync(plan.Item.Path, () => files.RecycleAsync(plan.Item.Path, token));
                        activeEffects!.Modified = true;
                        plan.Reported = true;
                        AddResult(plan.Item.Label, "TransferDeleted");
                        continue;
                    }
                    catch (IOException error) when (error is not SftpException && !TransferBatch.IsKnownPathChange(error))
                    {
                        if (await AskAsync(new(TransferQuestionKind.PermanentDelete, plan.Item.Path, plan.Item), confirm, token) != TransferChoice.Overwrite)
                        { ReportUnfinished(plan); continue; }
                    }
                    catch (Exception error) when (TransferBatch.IsFileError(error))
                    {
                        plan.Reported = true;
                        if (error is SftpException { Failure: SftpFailure.UnknownOutcome })
                        {
                            AddResult(new(files.Display(plan.Item.Path), "SftpUnknownOutcome", FileMutation.Delete));
                            throw;
                        }
                        AddResult(plan.Item.Label, TransferBatch.ErrorKey(error));
                        continue;
                    }
                }
                await RemoveAsync(plan);
            }
        }
        catch (Exception error) when (error is OperationCanceledException or SftpException { Failure: SftpFailure.UnknownOutcome or SftpFailure.Disconnected })
        {
            foreach (Deletion remaining in plans.Skip(index)) ReportUnfinished(remaining);
            throw;
        }

        async Task<Deletion> BuildAsync(TransferItem item, int depth)
        {
            token.ThrowIfCancellationRequested();
            run.ThrowIfSourceChanged(item.Path);
            budget.Add(files.Display(item.Path).Length * 2L + 192, depth);
            TransferAttributes attributes = await run.StatSourceAsync(files, item.Path, token, item.Attributes) ??
                throw SftpException.PathChangeAt(item.Path, PathChange.Missing, SftpFailure.Missing);
            if (item.Path.Remote is not null && attributes.Kind == TransferKind.Unknown)
                attributes = await TransferSnapshot.RequirePathKindAsync(files, item.Path, attributes, item.Attributes.Kind, token);
            if (attributes.Kind is TransferKind.Unknown or TransferKind.Other) throw new SftpException(SftpFailure.InvalidName);
            if (TransferAttributes.Changed(item.Attributes, attributes))
                throw new SftpException(SftpFailure.SourceChanged);
            attributes = TransferSnapshot.MergeAttributes(attributes, item.Attributes);
            var children = new List<Deletion>();
            if (attributes.Kind == TransferKind.Directory)
            {
                var (entries, charge) = await run.CheckSourceAsync(item.Path, () =>
                    TransferSnapshot.ReadTreeListingAsync(files, item.Path, budget, token));
                try
                {
                    foreach (TransferItem child in entries)
                        children.Add(await run.CheckSourceAsync(child.Path, () => BuildAsync(child, depth + 1)));
                }
                finally { budget.ReleaseListing(charge); }
            }
            return new Deletion(item with { Attributes = attributes }, children);
        }

        async Task<bool> RemoveAsync(Deletion entry)
        {
            try
            {
                token.ThrowIfCancellationRequested();
                TransferKind expected = entry.Item.Attributes.Kind;
                TransferAttributes? current = await run.StatSourceAsync(files, entry.Item.Path, token, entry.Item.Attributes);
                if (entry.Item.Path.Remote is not null && current is { Kind: TransferKind.Unknown })
                    current = await TransferSnapshot.RequirePathKindAsync(files, entry.Item.Path, current, expected, token);
                if (current is null || current.Kind != expected || TransferAttributes.Changed(entry.Item.Attributes, current))
                    throw new SftpException(SftpFailure.SourceChanged);
                for (int child = 0; child < entry.Children.Count; child++)
                {
                    if (await RemoveAsync(entry.Children[child])) continue;
                    foreach (Deletion remaining in entry.Children.Skip(child + 1)) ReportUnfinished(remaining);
                    entry.Reported = true;
                    AddResult(files.Display(entry.Item.Path), "TransferUnfinished");
                    return false;
                }
                token.ThrowIfCancellationRequested();
                run.ThrowIfSourceChanged(entry.Item.Path);
                try
                {
                    TransferAttributes approved = entry.Children.Count != 0
                        ? entry.Item.Attributes.AfterRemovingChildren()
                        : TransferSnapshot.MergeAttributes(current, entry.Item.Attributes);
                    if ((expected is TransferKind.File or TransferKind.Directory) && approved.LocalIdentity is not null)
                        await files.DeleteMovedSourceAsync(entry.Item.Path, approved, token);
                    else
                        await files.DeleteAsync(entry.Item.Path, expected, token, approved);
                }
                catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
                {
                    entry.Reported = true;
                    AddResult(new(files.Display(entry.Item.Path), "SftpUnknownOutcome", FileMutation.Delete));
                    throw;
                }
                activeEffects!.Modified = true;
                entry.Reported = true;
                AddResult(files.Display(entry.Item.Path), "TransferDeleted");
                return true;
            }
            catch (Exception error) when (error is not SftpException { Failure: SftpFailure.UnknownOutcome } &&
                TransferBatch.IsFileError(error))
            {
                run.RecordSourceFailure(entry.Item.Path, error);
                entry.Reported = true;
                AddResult(files.Display(entry.Item.Path), TransferBatch.ErrorKey(error));
                if (error is SftpException { Failure: SftpFailure.Disconnected }) throw;
                return false;
            }
        }

        void ReportUnfinished(Deletion entry)
        {
            if (!entry.Reported)
            {
                entry.Reported = true;
                AddResult(files.Display(entry.Item.Path), "TransferUnfinished");
            }
            foreach (Deletion child in entry.Children) ReportUnfinished(child);
        }
    }


    private sealed record Deletion(TransferItem Item, List<Deletion> Children) { public bool Reported; }
}
