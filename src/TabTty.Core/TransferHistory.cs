namespace TabTty.Core;

internal sealed record TransferSnapshot(TransferAttributes Attributes, byte[]? Fingerprint,
    string[]? Members = null, IReadOnlyDictionary<string, TransferSnapshot>? Children = null)
{
    public bool HasUnsupportedEntries => Attributes.Kind is not (TransferKind.File or TransferKind.Directory) ||
        Children is not null && Children.Values.Any(child => child.HasUnsupportedEntries);

    public static string NameOf(TransferPath path) => path.Local is { } local
        ? Path.GetFileName(Path.TrimEndingDirectorySeparator(local))
        : Convert.ToHexString(path.Remote.AsSpan(Array.LastIndexOf(path.Remote!, (byte)'/') + 1));

    public static async Task<TransferSnapshot> CaptureAsync(IFileOperationIo files, TransferPath path,
        TransferAttributes attributes, CancellationToken token, TransferReadEvidence? size = null,
        Action<TransferPath, TransferItem[]>? observeListing = null)
    {
        if (attributes.Kind is not (TransferKind.File or TransferKind.Directory) ||
            path.Local is not null && attributes.LocalIdentity is null)
            throw new SftpException(SftpFailure.Unsupported);
        if (attributes.Kind == TransferKind.Directory) return new(attributes, null);
        size ??= new(attributes.Size);
        byte[] fingerprint = observeListing is null ? await files.FingerprintAsync(path, attributes, token, size) :
            await files.FingerprintAsync(path, attributes, token, size, observeListing);
        return new(attributes with { Size = size.Value, Modified = attributes.Modified ?? size.Modified }, fingerprint);
    }

    public static async Task<TransferSnapshot> CaptureTreeAsync(IFileOperationIo files, TransferPath path,
        CancellationToken token, TransferSnapshotBudget budget, int depth = 0, bool allowUnsupportedChildren = false,
        TransferAttributes? listed = null, Action<TransferPath, TransferItem[]>? observeListing = null,
        Action<TransferPath, TransferAttributes>? trackEntry = null)
    {
        budget.Add(path, depth);
        TransferAttributes attributes = await files.StatAsync(path, token) ?? throw new SftpException(SftpFailure.Missing);
        if (depth == 0 && attributes.Kind == TransferKind.Unknown)
            attributes = await ResolvePathKindAsync(files, path, attributes, listed?.Kind ?? TransferKind.Unknown, token,
                observeListing is null ? null : (parent, listToken) =>
                    ReadObservedListingAsync(files, parent, listToken, observeListing, pathEvidenceOnly: true));
        attributes = WithListedAttributes(path, attributes, listed);
        trackEntry?.Invoke(path, attributes);
        if (allowUnsupportedChildren && depth != 0 && attributes.Kind is not (TransferKind.File or TransferKind.Directory))
            return new(attributes, null);
        TransferSnapshot snapshot = await CaptureAsync(files, path, attributes, token, observeListing: observeListing);
        if (attributes.Kind != TransferKind.Directory) return snapshot;
        var (entries, charge) = await ReadTreeListingAsync(files, path, budget, token, observeListing);
        try
        {
            var children = new Dictionary<string, TransferSnapshot>(StringComparer.Ordinal);
            if (trackEntry is not null)
                foreach (TransferItem child in entries) trackEntry(child.Path, child.Attributes);
            foreach (TransferItem child in entries)
                children.Add(NameOf(child.Path), await CaptureTreeAsync(files, child.Path, token, budget, depth + 1,
                    allowUnsupportedChildren, child.Attributes, observeListing, trackEntry));
            await files.RecheckAsync(path, attributes, null, token);
            return snapshot with { Members = children.Keys.ToArray(), Children = children };
        }
        finally { budget.ReleaseListing(charge); }
    }

    internal static async Task<(TransferItem[] Entries, long Charge)> ReadTreeListingAsync(
        IFileOperationIo files, TransferPath path, TransferSnapshotBudget budget, CancellationToken token,
        Action<TransferPath, TransferItem[]>? observeListing = null)
    {
        TransferItem[] rows = observeListing is null ? await files.ListAsync(path, token)
            : await ReadObservedListingAsync(files, path, token, observeListing);
        long charge = budget.ReserveListing(rows);
        try
        {
            TransferItem[] entries = MergeDirectoryListing(rows).Values.ToArray();
            return (entries, budget.RetainListing(charge, entries));
        }
        catch { budget.ReleaseListing(charge); throw; }
    }

    public async Task<TransferAttributes> VerifyAsync(IFileOperationIo files, TransferPath path, CancellationToken token,
        TransferAttributes? listed = null, TransferFileListings? listings = null, Action<TransferPath>? checkingPath = null,
        bool retainSavedAttributes = true, Action<TransferPath, TransferItem[]>? observeListing = null,
        Action<TransferPath, TransferAttributes>? verifiedPath = null)
    {
        checkingPath?.Invoke(path);
        if (listed is not null) ThrowIfPathChanged(Attributes, listed, path);
        TransferAttributes? current = await files.StatAsync(path, token);
        if (current is null) throw SftpException.PathChangeAt(path, PathChange.Missing);
        ThrowIfPathChanged(Attributes, current, path);
        if (current.Kind != Attributes.Kind && !(path.Remote is not null && current.Kind == TransferKind.Unknown))
            throw new SftpException(SftpFailure.SourceChanged);
        listings?.RecordAttributes(path, current);
        if (listings?.HasConflict(path) == true) throw new SftpException(SftpFailure.SourceChanged);
        if (listed is null && path.Remote is not null &&
            (current.Kind == TransferKind.Unknown || current.Kind == TransferKind.Directory && current.Modified is null ||
             Fingerprint is not null && (current.Size is null || current.Modified is null)))
        {
            listed = listings is null
                ? await TryReadRemoteListingAsync(files, path, Attributes.Kind, token,
                    observeListing is null ? null : ListAsync, requireKind: current.Kind == TransferKind.Unknown)
                : await listings.ReadAsync(path, Attributes.Kind, token, requireKind: current.Kind == TransferKind.Unknown);
            if (listed is not null) ThrowIfPathChanged(Attributes, listed, path);
        }
        current = WithListedAttributes(path, current, listed);
        if (!MatchesAttributes(path, Attributes, current))
            throw new SftpException(SftpFailure.SourceChanged) { ObservedPathChange = ObservePathChange(Attributes, current) };
        if (Fingerprint is not null)
        {
            var read = new TransferReadEvidence(current.Size, required: Attributes.Size);
            var expected = WithRemoteFileSize(path, current, Attributes.Size) with { Modified = current.Modified ?? Attributes.Modified };
            byte[] actualFingerprint = observeListing is null ? await files.FingerprintAsync(path, expected, token, read) :
                await files.FingerprintAsync(path, expected, token, read, observeListing);
            if (!Fingerprint.AsSpan().SequenceEqual(actualFingerprint)) throw SftpException.PathChangeAt(path, PathChange.Changed);
            current = current with
            {
                Size = current.Size ?? (retainSavedAttributes ? read.Value : read.Observed ?? read.CompletedLength),
                Modified = current.Modified ?? read.Modified ?? (retainSavedAttributes ? Attributes.Modified : null),
            };
        }
        listings?.RecordAttributes(path, current);
        verifiedPath?.Invoke(path, current);
        // A batch checks shared parent evidence before walking any recorded directory.
        if (listings is null) await VerifyChildrenAsync(files, path, token, checkingPath, observeListing, verifiedPath);
        return current;

        Task<TransferItem[]> ListAsync(TransferPath parent, CancellationToken listToken)
            => ReadObservedListingAsync(files, parent, listToken, observeListing!, pathEvidenceOnly: true);
    }

    internal async Task VerifyChildrenAsync(IFileOperationIo files, TransferPath path, CancellationToken token,
        Action<TransferPath>? checkingPath, Action<TransferPath, TransferItem[]>? observeListing = null,
        Action<TransferPath, TransferAttributes>? verifiedPath = null)
    {
        if (Members is null && Children is null) return;
        checkingPath?.Invoke(path);
        var actual = VerifyDirectoryListing(path, observeListing is null ? await files.ListAsync(path, token) :
            await ReadObservedListingAsync(files, path, token, observeListing));
        // Register directories and candidates before verifying any sibling.
        if (verifiedPath is not null)
            foreach (var (name, entry) in actual)
            {
                TransferAttributes attributes = entry.Attributes;
                if (attributes.Kind == TransferKind.Unknown && Children?.GetValueOrDefault(name) is { } saved)
                    attributes = attributes with { Kind = saved.Attributes.Kind };
                verifiedPath(entry.Path, attributes);
            }
        if (Children is not null)
            foreach (var (name, child) in Children)
            {
                if (!actual.TryGetValue(name, out TransferItem? entry)) throw SftpException.PathChanged();
                await child.VerifyAsync(files, entry.Path, token, entry.Attributes, checkingPath: checkingPath,
                    observeListing: observeListing, verifiedPath: verifiedPath);
            }
    }

    internal static async Task<TransferItem[]> ReadObservedListingAsync(IFileOperationIo files, TransferPath parent,
        CancellationToken token, Action<TransferPath, TransferItem[]> observeListing, bool pathEvidenceOnly = false)
    {
        TransferItem[] rows = pathEvidenceOnly ? await files.ListPathEvidenceAsync(parent, token, observeListing)
            : await files.ListAsync(parent, token, observeListing);
        observeListing(parent, rows);
        return rows;
    }

    internal Dictionary<string, TransferItem> VerifyDirectoryListing(TransferPath path, TransferItem[] contents,
        bool requireAllMembers = true)
    {
        var entries = MergeDirectoryListing(contents);
        if (Children is not null)
            foreach (var (name, entry) in entries)
                if (Children.TryGetValue(name, out TransferSnapshot? saved))
                    ThrowIfPathChanged(saved.Attributes, entry.Attributes, entry.Path);
        if (requireAllMembers && Members is not null &&
            (Members.Length != entries.Count || Members.Any(name => !entries.ContainsKey(name))))
            throw SftpException.PathChangeAt(path, PathChange.Changed);
        return entries;
    }

    internal static Dictionary<string, TransferItem> MergeDirectoryListing(TransferItem[] contents,
        Action<TransferItem, SftpException>? reportConflict = null) =>
        MergeRows(contents, item => NameOf(item.Path), StringComparer.Ordinal, reportConflict);

    internal static Dictionary<TransferPath, TransferItem> MergeSelectedItems(TransferItem[] contents,
        Action<TransferItem, SftpException> reportConflict) =>
        MergeRows(contents, item => item.Path, TransferBatch.TransferPathComparer.Instance, reportConflict);

    private static Dictionary<TKey, TransferItem> MergeRows<TKey>(TransferItem[] contents, Func<TransferItem, TKey> keyFor,
        IEqualityComparer<TKey> comparer, Action<TransferItem, SftpException>? reportConflict) where TKey : notnull
    {
        var entries = new Dictionary<TKey, TransferItem>(comparer);
        HashSet<TKey>? conflicts = null;
        foreach (TransferItem entry in contents)
        {
            TKey key = keyFor(entry);
            if (conflicts?.Contains(key) == true || entries.TryAdd(key, entry)) continue;
            TransferItem earlier = entries[key];
            try
            {
                ThrowIfPathChanged(earlier.Attributes, entry.Attributes, entry.Path);
                if (earlier.Attributes != entry.Attributes)
                    entries[key] = earlier with { Attributes = MergeAttributes(earlier.Attributes, entry.Attributes) };
            }
            catch (SftpException error) when (reportConflict is not null)
            {
                (conflicts ??= new(comparer)).Add(key);
                entries.Remove(key);
                reportConflict(entry, error);
            }
        }
        return entries;
    }

    internal static PathChange ObservePathChange(TransferAttributes? expected, TransferAttributes? actual) =>
        (expected, actual) switch
        {
            (_, null) => PathChange.Missing,
            (null, _) => PathChange.None,
            ({ Kind: not TransferKind.Unknown } before, { Kind: not TransferKind.Unknown } after) when before.Kind != after.Kind
                => PathChange.Replaced,
            ({ LocalIdentity: { } before }, { LocalIdentity: { } after }) when before != after => PathChange.Replaced,
            _ => ConflictsWithListing(expected, actual) ? PathChange.Changed : PathChange.None,
        };

    internal static PathChange ReconcileObservedAttributes(TransferPath path, ref TransferAttributes saved, TransferAttributes actual)
    {
        PathChange change = ObservePathChange(saved, actual);
        if (change == PathChange.None && (saved.Modified is null && actual.Modified is not null ||
            saved.Kind == TransferKind.File && saved.Size is null && actual.Size is not null))
            saved = WithListedAttributes(path, saved, actual);
        return change;
    }

    internal static void ThrowIfPathChanged(TransferAttributes expected, TransferAttributes? actual, TransferPath? path = null)
    {
        PathChange change = ObservePathChange(expected, actual);
        if (change != PathChange.None)
            throw new SftpException(SftpFailure.SourceChanged) { ObservedPathChange = change, ObservedPath = path };
    }

    internal static bool MatchesAttributes(TransferPath path, TransferAttributes expected, TransferAttributes current)
    {
        if (path.Remote is not null && expected.Kind == current.Kind && current.Kind is (TransferKind.File or TransferKind.Directory))
        {
            if (ConflictsWithListing(expected, current)) return false;
            current = current with { Size = expected.Size, Modified = expected.Modified };
        }
        return TransferAttributes.SameOverwriteTarget(expected, current);
    }

    internal static TransferAttributes WithRemoteFileSize(TransferPath path, TransferAttributes current, long? known)
    {
        if (path.Remote is null || current.Kind != TransferKind.File || known is null || current.Size == known) return current;
        if (current.Size is { } observed && observed != known) throw new SftpException(SftpFailure.SourceChanged);
        return current with { Size = known };
    }

    internal static TransferAttributes WithListedAttributes(TransferPath path, TransferAttributes current, TransferAttributes? listed)
    {
        if (path.Remote is null || listed is null) return current;
        ThrowIfPathChanged(current, listed, path);
        if (current.Kind == TransferKind.Unknown) return MergeAttributes(current, listed);
        return current.Kind switch
        {
            TransferKind.File => current with { Size = current.Size ?? listed.Size, Modified = current.Modified ?? listed.Modified },
            TransferKind.Directory => current with { Modified = current.Modified ?? listed.Modified },
            _ => current,
        };
    }

    internal static bool ConflictsWithListing(TransferAttributes current, TransferAttributes listed) =>
        current.Kind != TransferKind.Unknown && listed.Kind != TransferKind.Unknown && current.Kind != listed.Kind ||
        current.Kind != TransferKind.Directory && listed.Kind != TransferKind.Directory &&
        current.Size is { } size && listed.Size is { } listedSize && size != listedSize ||
        current.Modified is { } modified && listed.Modified is { } listedModified && modified != listedModified;

    internal static Task<TransferAttributes?> TryReadRemoteFileListingAsync(IFileOperationIo files, TransferPath path,
        CancellationToken token) => TryReadRemoteFileListingAsync(files, path, token, null);

    internal static Task<TransferAttributes?> TryReadRemoteFileListingAsync(IFileOperationIo files, TransferPath path,
        CancellationToken token, Func<TransferPath, CancellationToken, Task<TransferItem[]>>? list)
        => TryReadRemoteListingAsync(files, path, TransferKind.File, token, list);

    internal static async Task<TransferAttributes> RequirePathKindAsync(IFileOperationIo files, TransferPath path,
        TransferAttributes current, TransferKind kind, CancellationToken token,
        Func<TransferPath, CancellationToken, Task<TransferItem[]>>? list = null)
    {
        current = await ResolvePathKindAsync(files, path, current, kind, token, list);
        if (current.Kind == TransferKind.Unknown || kind != TransferKind.Unknown && current.Kind != kind)
            throw new SftpException(SftpFailure.SourceChanged);
        return current;
    }

    internal static async Task<TransferAttributes> ResolvePathKindAsync(IFileOperationIo files, TransferPath path,
        TransferAttributes current, TransferKind kind, CancellationToken token,
        Func<TransferPath, CancellationToken, Task<TransferItem[]>>? list = null) =>
        path.Remote is not null && current.Kind == TransferKind.Unknown
            ? WithListedAttributes(path, current, await TryReadRemoteListingAsync(files, path, kind, token, list, requireKind: true))
            : current;

    internal static async Task<TransferAttributes?> TryReadRemoteListingAsync(IFileOperationIo files, TransferPath path,
        TransferKind kind, CancellationToken token, Func<TransferPath, CancellationToken, Task<TransferItem[]>>? list = null,
        bool requireKind = false)
    {
        if (files.Parent(path) is not { } parent) return null;
        TransferItem[]? listing = await TryListRemoteEvidenceAsync(files, parent, token, list, requireKind);
        if (listing is null) return null;
        return RequireListedKind(ReadListedAttributes(path, listing), kind, path);
    }

    internal static TransferAttributes? ReadListedAttributes(TransferPath path, TransferItem[] listing)
    {
        TransferAttributes? evidence = null;
        foreach (TransferItem entry in listing)
            if (entry.Path.SamePath(path))
            {
                if (evidence is not null) ThrowIfPathChanged(evidence, entry.Attributes, path);
                TryMergeListing(ref evidence, entry.Attributes);
            }
        return evidence;
    }

    internal static bool TryMergeListing(ref TransferAttributes? evidence, TransferAttributes incoming)
    {
        if (evidence is null) { evidence = incoming; return true; }
        if (ConflictsWithListing(evidence, incoming)) return false;
        evidence = evidence with
        {
            Kind = evidence.Kind == TransferKind.Unknown ? incoming.Kind : evidence.Kind,
            Size = evidence.Size ?? incoming.Size,
            Modified = evidence.Modified ?? incoming.Modified,
        };
        return true;
    }

    internal static TransferAttributes MergeAttributes(TransferAttributes current, TransferAttributes other)
    {
        TransferAttributes? merged = current;
        if (!TryMergeListing(ref merged, other))
            throw new SftpException(SftpFailure.SourceChanged) { ObservedPathChange = ObservePathChange(current, other) };
        return merged!;
    }

    internal static TransferAttributes MergeFinalRemovalAttributes(TransferAttributes latest, TransferAttributes earlier,
        TransferKind listedKind, TransferKind expectedKind)
    {
        if (latest.Kind == TransferKind.Unknown && listedKind != expectedKind)
            throw new SftpException(SftpFailure.SourceChanged);
        return MergeAttributes(latest, earlier);
    }

    internal static TransferAttributes RequireListedKind(TransferAttributes? attributes, TransferKind kind, TransferPath path)
    {
        if (attributes is null) throw SftpException.PathChangeAt(path, PathChange.Missing);
        if (kind != TransferKind.Unknown && attributes.Kind != kind && attributes.Kind != TransferKind.Unknown)
            throw SftpException.PathChangeAt(path, PathChange.Replaced);
        return attributes;
    }

    internal static bool IsListedFile(TransferAttributes? attributes) =>
        attributes?.Kind is TransferKind.File or TransferKind.Unknown;

    internal static async Task<TransferItem[]?> TryListRemoteEvidenceAsync(IFileOperationIo files, TransferPath directory,
        CancellationToken token, Func<TransferPath, CancellationToken, Task<TransferItem[]>>? list = null,
        bool requireKind = false)
    {
        try { return list is null ? await files.ListPathEvidenceAsync(directory, token) : await list(directory, token); }
        catch (SftpException error) when (!requireKind && IsListingUnavailable(error))
        {
            return null;
        }
    }

    internal static bool IsListingUnavailable(SftpException error) => error.Failure is SftpFailure.Permission or
        SftpFailure.Unsupported or SftpFailure.ServerError or SftpFailure.Capacity;
}

// Share parent listings within one read-only phase. Retain attributes only for requested paths.
internal sealed class TransferFileListings
{
    private readonly IFileOperationIo files;
    private readonly Dictionary<byte[], Entry> entries = new(TransferBatch.RemotePathComparer.Instance);
    private readonly Dictionary<byte[], (bool Available, SftpException? Failure, int ListedAt)> parents = new(TransferBatch.RemotePathComparer.Instance);
    private int observation;

    private sealed class Entry(TransferPath path)
    {
        public TransferPath Path { get; } = path;
        public TransferAttributes? Observed;
        public int ObservedAt;
        public TransferAttributes? Listed;
        public int KnownListedKinds;
        public bool ListedConflict;
        public bool ExpectAbsent;
        public long? ListedSize => TransferSnapshot.IsListedFile(Listed) ? Listed?.Size : null;
    }

    private readonly Action<TransferPath, TransferItem[]>? observeListing;

    public TransferFileListings(IFileOperationIo files, IEnumerable<TransferPath> requested,
        Action<TransferPath, TransferItem[]>? observeListing = null)
    {
        this.files = files;
        this.observeListing = observeListing;
        foreach (TransferPath path in requested)
            if (path.Remote is { } wire) entries.TryAdd(wire, new(path));
    }

    public void RecordAttributes(TransferPath path, TransferAttributes attributes)
        => RecordLookup(path, attributes);

    public void RecordLookup(TransferPath path, TransferAttributes? attributes)
    {
        if (path.Remote is { } wire && entries.TryGetValue(wire, out Entry? entry))
        {
            entry.Observed = attributes;
            entry.ObservedAt = ++observation;
        }
    }

    public void RecordAbsent(TransferPath path)
    {
        if (path.Remote is { } wire && entries.TryGetValue(wire, out Entry? entry))
            entry.ExpectAbsent = true;
    }

    public long? ListedSize(TransferPath path) => entries.GetValueOrDefault(path.Remote!)?.ListedSize;
    public TransferAttributes? ListedAttributes(TransferPath path) => entries.GetValueOrDefault(path.Remote!)?.Listed;
    public bool HasListingConflict(TransferPath path) => entries.GetValueOrDefault(path.Remote!)?.ListedConflict == true;

    public PathChange ListedDirectoryChange(TransferPath path)
    {
        if (path.Remote is not { } wire || !entries.TryGetValue(wire, out Entry? entry) || entry.ObservedAt == 0 ||
            files.Parent(path)?.Remote is not { } parent || !parents.TryGetValue(parent, out var listing) || !listing.Available)
            return PathChange.None;
        int directory = KindBit(TransferKind.Directory);
        if (listing.ListedAt > entry.ObservedAt && entry.Observed?.Kind == TransferKind.Directory)
        {
            if (entry.Listed is null) return PathChange.Missing;
            if ((entry.KnownListedKinds & ~directory) != 0) return PathChange.Replaced;
        }
        if (listing.ListedAt < entry.ObservedAt && entry.KnownListedKinds == directory)
        {
            if (entry.Observed is null) return PathChange.Missing;
            if (entry.Observed.Kind is not (TransferKind.Directory or TransferKind.Unknown)) return PathChange.Replaced;
        }
        return PathChange.None;
    }
    public bool MayHaveListedKind(TransferPath path, TransferKind kind)
    {
        if (!entries.TryGetValue(path.Remote!, out Entry? entry) || entry.Listed is null) return false;
        if (entry.KnownListedKinds != 0) return (entry.KnownListedKinds & KindBit(kind)) != 0;
        return entry.Observed is not { Kind: not TransferKind.Unknown } observed || observed.Kind == kind;
    }
    public DateTimeOffset? ListedModified(TransferPath path) => entries.GetValueOrDefault(path.Remote!)?.Listed?.Modified;
    public bool HasConflict(TransferPath path) =>
        path.Remote is { } wire && entries.TryGetValue(wire, out Entry? entry) && Conflict(entry) is not null;

    public (TransferPath Path, SftpFailure Failure)? FindVerificationConflict()
    {
        foreach (Entry entry in entries.Values)
            if (Conflict(entry) is { } failure) return (entry.Path, failure);
        return null;
    }

    private SftpFailure? Conflict(Entry entry)
    {
        if (entry.ExpectAbsent) return entry.Listed is null ? null : SftpFailure.CannotReplace;
        if (entry.ListedConflict) return SftpFailure.SourceChanged;
        bool changed = entry.Listed is { } listed
        ? entry.Observed is { } observed && TransferSnapshot.ConflictsWithListing(observed, listed)
        : parents.Count != 0 && files.Parent(entry.Path)?.Remote is { } parent && parents.GetValueOrDefault(parent).Available;
        return changed ? SftpFailure.SourceChanged : null;
    }

    public async Task<TransferAttributes?> ReadAsync(TransferPath path, TransferKind kind, CancellationToken token, bool requireKind = false)
    {
        if (!entries.TryGetValue(path.Remote!, out Entry? entry) || !await LoadParentAsync(path, token, requireKind)) return null;
        if (entry.ListedConflict) throw new SftpException(SftpFailure.SourceChanged);
        return TransferSnapshot.RequireListedKind(entry.Listed, kind, path);
    }

    public async Task<bool> LoadParentAsync(TransferPath path, CancellationToken token, bool requireKind = false)
    {
        if (files.Parent(path) is not { Remote: { } wire } parent) return false;
        if (!parents.TryGetValue(wire, out var cached))
        {
            TransferItem[]? listing = null;
            try
            {
                listing = await TransferSnapshot.TryListRemoteEvidenceAsync(files, parent, token,
                    observeListing is null ? null : ListAsync, requireKind: true);
            }
            catch (SftpException error) when (TransferSnapshot.IsListingUnavailable(error)) { cached.Failure = error; }
            cached.Available = listing is not null;
            if (cached.Available) cached.ListedAt = ++observation;
            parents.Add(wire, cached);
            if (listing is not null)
                foreach (TransferItem entry in listing)
                    if (entry.Path.Remote is { } listed && entries.TryGetValue(listed, out Entry? requested))
                    {
                        if (entry.Attributes.Kind != TransferKind.Unknown)
                            requested.KnownListedKinds |= KindBit(entry.Attributes.Kind);
                        if (!requested.ListedConflict && !TransferSnapshot.TryMergeListing(ref requested.Listed, entry.Attributes))
                            requested.ListedConflict = true;
                    }
        }
        if (requireKind && cached.Failure is { } failure) throw failure;
        return cached.Available;

        Task<TransferItem[]> ListAsync(TransferPath directory, CancellationToken listToken)
            => TransferSnapshot.ReadObservedListingAsync(files, directory, listToken, observeListing!, pathEvidenceOnly: true);
    }

    private static int KindBit(TransferKind kind) => 1 << (int)kind;
}

internal sealed class TransferSnapshotBudget(long metadataLimit = 8 * 1024 * 1024)
{
    private const long WindowBytes = 32L * 1024 * 1024;
    private long bytes;
    private long listingBytes;
    private long historyIndexBytes;
    private int entries;

    public void Add(TransferPath path, int depth = 0) =>
        Add((path.Local is { } local ? 2L * (local.Length + (path.LocalObservationKey?.Length ?? 0)) :
            path.Remote!.Length * 2L) + 256, depth);

    public void Add(long charge, int depth)
    {
        bytes += charge;
        if (++entries > SftpClient.MaxEntries || depth > 128 || bytes > metadataLimit ||
            bytes + listingBytes + historyIndexBytes > WindowBytes)
            throw new SftpException(SftpFailure.Capacity);
    }

    public long ReserveListing(TransferItem[] rows)
    {
        long charge = ListingSize(rows), index = 128;
        foreach (TransferItem row in rows)
        {
            int nameBytes = row.Path.Remote is { } remote
                ? 4 * (remote.Length - Array.LastIndexOf(remote, (byte)'/') - 1)
                : 2 * Path.GetFileName(row.Path.Local.AsSpan()).Length;
            index += nameBytes + 64L;
        }
        if (bytes + listingBytes + historyIndexBytes + charge + index > WindowBytes) throw new SftpException(SftpFailure.Capacity);
        listingBytes += charge;
        return charge;
    }

    public long RetainListing(long reserved, TransferItem[] rows)
    {
        long retained = ListingSize(rows);
        listingBytes += retained - reserved;
        return retained;
    }

    public void ReleaseListing(long charge) => listingBytes -= charge;

    public void ReserveHistoryIndex(long charge)
    {
        if (bytes + listingBytes + historyIndexBytes + charge > WindowBytes) throw new SftpException(SftpFailure.Capacity);
        historyIndexBytes += charge;
    }

    public void CheckNameInventory(string?[] names)
    {
        long charge = 128;
        foreach (string? name in names) charge += 2L * (name?.Length ?? 0) + 64;
        if (bytes + listingBytes + historyIndexBytes + charge > WindowBytes) throw new SftpException(SftpFailure.Capacity);
    }

    private static long ListingSize(TransferItem[] rows)
    {
        long size = 128;
        foreach (TransferItem row in rows)
            size += (row.Path.Remote?.Length ?? 2L * (row.Path.Local!.Length + (row.Path.LocalObservationKey?.Length ?? 0))) +
                2L * ((row.Name?.Length ?? 0) + row.Label.Length) + 384;
        return size;
    }
}

internal sealed record TransferChange(TransferPath Source, TransferPath Target, TransferSnapshot Before,
    TransferSnapshot After, TransferChange[] Children, bool Renamed = false)
{
    public TransferChange Reverse() => new(Target, Source, After, Before, Children.Select(child => child.Reverse()).ToArray(), Renamed);
}

internal sealed class TransferHistoryObservations(IFileOperationIo files, TransferSnapshotBudget budget)
{
    private sealed class ExpectedEntry(TransferSnapshot? snapshot)
    {
        public TransferAttributes? Attributes { get; set; } = snapshot?.Attributes;
        public HashSet<string>? Members { get; } = snapshot?.Members?.ToHashSet(StringComparer.Ordinal);
    }

    private readonly Dictionary<TransferPath, ExpectedEntry> entries = new(TransferBatch.TransferPathComparer.Instance);
    private readonly Dictionary<TransferPath, HashSet<TransferPath>> children = new(TransferBatch.TransferPathComparer.Instance);
    public SftpException? Conflict { get; private set; }

    public void Track(TransferChange change, bool removeCopies)
    {
        if (change.Renamed)
        {
            TrackRenamedTree(change.Source, change.Before, expectPresent: true);
            TrackRenamedTree(change.Target, change.After, expectPresent: false);
            return;
        }
        TrackEntry(change.Source, change.Before);
        TrackEntry(change.Target, removeCopies ? change.After : null);
        foreach (TransferChange child in change.Children) Track(child, removeCopies);
    }

    private void TrackRenamedTree(TransferPath path, TransferSnapshot snapshot, bool expectPresent)
    {
        if (path.Remote is not { } remote) return;
        TrackEntry(path, expectPresent ? snapshot : null);
        if (snapshot.Children is not { } descendants) return;
        foreach (var (name, child) in descendants)
        {
            // Reserve the new path and wire buffer before allocating either.
            budget.ReserveHistoryIndex(remote.Length + name.Length / 2L + 65);
            TrackRenamedTree(new TransferPath(SftpClient.Child(remote, Convert.FromHexString(name))) { ParentPath = path },
                child, expectPresent);
        }
    }

    private void TrackEntry(TransferPath path, TransferSnapshot? snapshot)
    {
        if (path.Remote is null || files.Parent(path) is not { } parent || entries.ContainsKey(path)) return;
        budget.ReserveHistoryIndex(256 + 64L * (snapshot?.Members?.Length ?? 0));
        entries.Add(path, new(snapshot));
        if (!children.TryGetValue(parent, out var members))
            children.Add(parent, members = new(TransferBatch.TransferPathComparer.Instance));
        members.Add(path);
    }

    public void ObserveAttributes(TransferPath path, TransferAttributes actual)
    {
        if (Conflict is not null || !entries.TryGetValue(path, out var expected)) return;
        if (expected.Attributes is not { } saved)
        {
            Conflict = new(SftpFailure.CannotReplace) { ObservedPath = path };
            return;
        }
        PathChange change = TransferSnapshot.ReconcileObservedAttributes(path, ref saved, actual);
        if (change != PathChange.None)
            RecordChange(path, change);
        else expected.Attributes = saved;
    }

    public void ObserveListing(TransferPath directory, TransferItem[] rows)
    {
        if (Conflict is not null) return;
        var missing = children.TryGetValue(directory, out var registered)
            ? new HashSet<TransferPath>(registered, TransferBatch.TransferPathComparer.Instance) : null;
        var members = entries.GetValueOrDefault(directory)?.Members;
        HashSet<string>? seen = members is null ? null : new(StringComparer.Ordinal);
        foreach (TransferItem row in rows)
        {
            missing?.Remove(row.Path);
            ObserveAttributes(row.Path, row.Attributes);
            if (Conflict is not null) return;
            if (members is not null)
            {
                string name = TransferSnapshot.NameOf(row.Path);
                if (!members.Contains(name))
                {
                    RecordChange(directory, PathChange.Changed);
                    return;
                }
                seen!.Add(name);
            }
        }
        if (missing is not null)
            foreach (TransferPath path in missing)
                if (entries[path].Attributes is not null)
                {
                    RecordChange(path, PathChange.Missing);
                    return;
                }
        if (members is not null && seen!.Count != members.Count) RecordChange(directory, PathChange.Changed);
    }

    public void RecordChange(TransferPath path, PathChange change) =>
        Conflict ??= SftpException.PathChangeAt(path, change);

    public DateTimeOffset? ObservedModified(TransferPath path) => entries.GetValueOrDefault(path)?.Attributes?.Modified;

    public void RecordPublished(TransferPath path)
    {
        if (!entries.Remove(path) || files.Parent(path) is not { } parent) return;
        if (children.TryGetValue(parent, out var registered)) registered.Remove(path);
    }

    public void RecordRemoved(TransferPath path)
    {
        RecordPublished(path);
        if (path.Remote is null || files.Parent(path) is not { } parent) return;
        if (entries.GetValueOrDefault(parent) is { Attributes: { } saved } directory)
        {
            directory.Members?.Remove(TransferSnapshot.NameOf(path));
            // The removal can change the parent's timestamp. Start again with the next observation.
            directory.Attributes = saved with { Modified = null };
        }
    }

    public void RecordRenamed(TransferPath source, TransferPath target)
    {
        RecordRemoved(source);
        RecordPublished(target);
        ForgetDescendants(source);
        ForgetDescendants(target);
    }

    private void ForgetDescendants(TransferPath path)
    {
        if (!children.Remove(path, out var descendants)) return;
        foreach (TransferPath descendant in descendants)
        {
            entries.Remove(descendant);
            ForgetDescendants(descendant);
        }
    }
}

internal enum CutSourceOutcome { Pending, Invalidated, Moved, Unknown }

internal sealed class TransferRun(bool describesChanges)
{
    private const int SourceDirectoryResolutionBytes = 96;
    private readonly Dictionary<TransferPath, CutSourceOutcome> cutSources = new(TransferBatch.TransferPathComparer.Instance);
    private Dictionary<TransferPath, PathChange>? invalidatedSources;
    private Dictionary<TransferPath, Dictionary<TransferPath, TransferKind>>? remoteListingExpectations;
    private Dictionary<TransferPath, TransferAttributes>? remoteCutAttributes;
    private HashSet<TransferPath>? trackedRemoteChains;
    public TransferHistoryObservations? HistoryObservations { get; set; }
    public (TransferPath Selected, TransferPath Resolved)? DestinationAlias { get; set; }
    public Dictionary<TransferPath, TransferPath>? SourceDirectoryAliases { get; set; }
    private HashSet<TransferPath>? canonicalSourceDirectories;
    private HashSet<TransferPath>? verifiedRetrySourceDirectories;
    private HashSet<(ulong Volume, Guid File)>? usedLocalDestinations;
    private Dictionary<string, (TransferPath Path, PathChange Change)>? invalidatedLocalKeys;
    private Dictionary<string, TransferPath>? cutLocalKeys;
    public List<TransferChange> Changes { get; } = [];
    public List<TransferBatch.RetryItem> RetryItems { get; } = [];
    public bool Modified { get; set; }
    public bool Failed { get; set; }
    public bool Uncertain { get; set; }
    public bool DescribesChanges { get; set; } = describesChanges;
    public bool HistoryUnavailable { get; private set; }

    public void DisableHistory()
    {
        DescribesChanges = false;
        HistoryUnavailable = true;
    }
    public bool AllowReplacement { get; init; } = true;
    public string? DuplicateSuffix { get; init; }
    private TransferBatch.DuplicatePublications? duplicatePublications;
    public TransferBatch.DuplicatePublications DuplicateNames => duplicatePublications ??= new();
    public bool StopOnFailure { get; init; }
    public bool IncludeRemoteSourceChangePaths { get; set; }
    public bool Move { get; set; }
    public TransferSnapshotBudget Budget { get; } = new();

    public void TrackClipboardSources(IFileOperationIo files, IEnumerable<ClipboardEntry> entries, bool cut)
    {
        foreach (ClipboardEntry entry in entries)
        {
            TransferPath path = entry.Item.Path;
            if (cut)
            {
                cutSources.TryAdd(path, CutSourceOutcome.Pending);
                if (path.LocalObservationKey is { } key) (cutLocalKeys ??= new(StringComparer.Ordinal)).TryAdd(key, path);
            }
            if (path.Remote is not null && entry.Snapshot is { Attributes: var attributes } &&
                ReadTrackedRemoteParent(files, path, out bool parentBufferReserved) is { } parent)
            {
                TrackRemoteDirectoryChain(files, parent, parentBufferReserved);
                if (cut && attributes.Kind is TransferKind.File or TransferKind.Directory)
                {
                    TrackRemoteListingEntry(path, parent, attributes.Kind);
                    (remoteCutAttributes ??= new(TransferBatch.TransferPathComparer.Instance)).TryAdd(path, attributes);
                }
            }
        }
    }

    public void TrackRetrySourceDirectories(IFileOperationIo files, TransferPath path)
    {
        if (path.Remote is not null &&
            ReadTrackedRemoteParent(files, path, out bool parentBufferReserved) is { } parent)
            TrackRemoteDirectoryChain(files, parent, parentBufferReserved);
    }

    public void TrackKnownSourceAliases(IFileOperationIo files)
    {
        if (SourceDirectoryAliases is null) return;
        foreach (var (selected, resolved) in SourceDirectoryAliases)
        {
            Budget.ReserveHistoryIndex(SourceDirectoryResolutionBytes);
            TrackRemoteDirectoryChain(files, selected);
            TrackRemoteDirectoryChain(files, resolved);
            RememberCanonicalSourceDirectoryAndAncestors(resolved);
        }
    }

    public CutSourceOutcome GetCutSourceOutcome(TransferPath path)
    {
        CutSourceOutcome outcome = cutSources.GetValueOrDefault(path);
        return outcome == CutSourceOutcome.Pending && GetSourceChange(path) != PathChange.None ? CutSourceOutcome.Invalidated : outcome;
    }
    public bool TracksCutSource(TransferPath path) => cutSources.ContainsKey(path);

    public async Task<TransferAttributes?> StatSourceAsync(IFileOperationIo files, TransferPath path, CancellationToken token,
        TransferAttributes? expected = null)
    {
        TransferAttributes? current = await CheckSourceAsync(path, () => files.StatAsync(path, token));
        ThrowIfSourceChanged(path);
        ObserveSourceAttributes(path, expected, current);
        if (current is not null)
        {
            ObserveHistoryMutationAttributes(path, current);
            current = WithObservedModified(path, current);
        }
        return current;
    }

    public void ObserveSourceAttributes(TransferPath path, TransferAttributes? expected, TransferAttributes? actual) =>
        InvalidateSource(path, TransferSnapshot.ObservePathChange(expected, actual));

    public Task<TransferSnapshot> CaptureSourceAsync(IFileOperationIo files, TransferPath path,
        TransferAttributes listed, CancellationToken token) =>
        CheckSourceAsync(path, async () =>
        {
            var directories = new HashSet<TransferPath>(TransferBatch.TransferPathComparer.Instance);
            TransferSnapshot snapshot;
            try
            {
                snapshot = await TransferSnapshot.CaptureTreeAsync(files, path, token, Budget, listed: listed,
                    observeListing: ObserveRemoteListing, trackEntry: (entry, attributes) =>
                    {
                        if (TrackRemoteDirectoryCandidate(files, entry, attributes)) directories.Add(entry);
                    });
            }
            catch (Exception error) when (TransferBatch.IsFileError(error))
            {
                CheckCapturedDirectories();
                throw;
            }
            CheckCapturedDirectories();
            return snapshot;

            void CheckCapturedDirectories()
            {
                token.ThrowIfCancellationRequested();
                foreach (TransferPath directory in directories) ThrowIfSourceChanged(directory);
            }
        });

    public Task<TransferAttributes> VerifySourceAsync(IFileOperationIo files, TransferSnapshot snapshot, TransferPath path,
        CancellationToken token, Action<TransferPath>? checkingPath = null, Action<TransferPath, TransferItem[]>? observeListing = null) =>
        CheckSourceAsync(path, async () =>
        {
            if (remoteCutAttributes?.TryGetValue(path, out var saved) == true)
            {
                TransferAttributes attributes = snapshot.Attributes;
                PathChange change = TransferSnapshot.ReconcileObservedAttributes(path, ref attributes, saved);
                if (change != PathChange.None) throw SftpException.PathChangeAt(path, change);
                snapshot = snapshot with { Attributes = attributes };
            }
            var directories = new HashSet<TransferPath>(TransferBatch.TransferPathComparer.Instance);
            TransferAttributes verified = await snapshot.VerifyAsync(files, path, token, checkingPath: CheckPath,
                observeListing: observeListing ?? ObserveRemoteListing, verifiedPath: RegisterDirectory);
            CheckPath(path);
            foreach (TransferPath directory in directories) CheckPath(directory);
            return verified;

            void CheckPath(TransferPath checkedPath)
            {
                checkingPath?.Invoke(checkedPath);
                ThrowIfSourceChanged(checkedPath);
            }

            void RegisterDirectory(TransferPath verifiedPath, TransferAttributes attributes)
            {
                if (ObserveVerifiedEntry(files, verifiedPath, attributes)) directories.Add(verifiedPath);
            }
        });

    public Task CheckSourceAsync(TransferPath path, Func<Task> check) =>
        CheckSourceAsync(path, async () => { await check(); return true; });

    public Task<T> CheckSourceAsync<T>(TransferPath path, Func<Task<T>> check)
    {
        return ObservePathAsync(path, () =>
        {
            ThrowIfSourceChanged(path);
            return check();
        });
    }

    public Task ObservePathAsync(TransferPath path, Func<Task> check) =>
        ObservePathAsync(path, async () => { await check(); return true; });

    public Task<IEqualityComparer<string>> GetDestinationNameComparerAsync(
        IFileOperationIo files, TransferPath directory, CancellationToken token) =>
        ObservePathAsync(directory, () => files.GetDestinationNameComparerAsync(directory, token));

    public Task<TransferPath> ResolveDirectoryAsync(IFileOperationIo files, TransferPath path, CancellationToken token) =>
        CheckSourceAsync(path, async () =>
        {
            TransferPath resolved = await files.ResolveDirectoryAsync(path, token, ObserveRemoteListing);
            VerifyDirectoryResolution(path, resolved);
            ThrowIfDirectoryChanged(path);
            ThrowIfDirectoryChanged(resolved);
            return resolved;
        });

    private void VerifyDirectoryResolution(TransferPath path, TransferPath resolved)
    {
        TransferPath? destination = null;
        if (DestinationAlias is { } alias)
        {
            if (path.SamePath(alias.Selected))
                destination = alias.Resolved;
            else if (path.Remote is { } prefix && alias.Resolved.Remote is { } target &&
                TransferPath.IsRemotePathOrDescendant(target, prefix))
                destination = path;
            if (!alias.Selected.SamePath(alias.Resolved) && alias.Selected.Remote is { } selected &&
                resolved.Remote is { } canonical && TransferPath.IsRemotePathOrDescendant(canonical, selected))
                RejectResolution(alias.Selected, SftpFailure.DestinationChanged);
        }
        TransferPath? expected = destination ?? SourceDirectoryAliases?.GetValueOrDefault(path) ??
            (canonicalSourceDirectories?.Contains(path) == true ? path : null);
        if (expected is not null && !resolved.SamePath(expected))
            RejectResolution(path, destination is null ? SftpFailure.SourceChanged : SftpFailure.DestinationChanged);
        if (SourceDirectoryAliases is { } aliases)
        {
            TransferPath? previousAlias = aliases.TryGetValue(resolved, out var previous) && !resolved.SamePath(previous)
                ? resolved : VisitAncestors(resolved, aliases, static (selected, canonical) => !selected.SamePath(canonical));
            if (previousAlias is not null)
            {
                InvalidateSource(path, PathChange.Replaced);
                RejectResolution(previousAlias, SftpFailure.SourceChanged);
            }
        }

        void RejectResolution(TransferPath changed, SftpFailure failure)
        {
            InvalidateSource(changed, PathChange.Replaced);
            throw SftpException.PathChangeAt(changed, PathChange.Replaced, failure);
        }
    }

    public async Task<TransferPath> ResolveSourceDirectoryAsync(IFileOperationIo files, TransferPath path, CancellationToken token)
    {
        TransferPath resolved;
        try { resolved = await ResolveDirectoryAsync(files, path, token); }
        catch (SftpException error) when (error.Failure is (SftpFailure.InvalidName or SftpFailure.Missing) &&
            TransferBatch.IsKnownPathChange(error))
        {
            ThrowIfSourceChanged(path, includeObservedPath: true);
            throw;
        }
        if (SourceDirectoryAliases?.ContainsKey(path) != true)
        {
            Budget.ReserveHistoryIndex(SourceDirectoryResolutionBytes);
            // A path resolving to itself is also a baseline for later resolutions.
            TransferPath canonical = path;
            if (!resolved.SamePath(path))
            {
                canonical = new TransferPath(resolved.Remote!);
                TrackRemoteDirectoryChain(files, canonical);
                if (trackedRemoteChains?.TryGetValue(canonical, out var tracked) == true) canonical = tracked;
            }
            RememberCanonicalSourceDirectoryAndAncestors(canonical);
            (SourceDirectoryAliases ??= new(TransferBatch.TransferPathComparer.Instance)).Add(path, canonical);
        }
        return resolved;
    }

    private void RememberCanonicalSourceDirectoryAndAncestors(TransferPath directory)
    {
        if (directory.Remote is not { Length: > 0 } remote) return;
        var canonical = canonicalSourceDirectories ??= new(TransferBatch.TransferPathComparer.Instance);
        var lookup = canonical.GetAlternateLookup<ReadOnlySpan<byte>>();
        for (int length = remote.Length; length != 0; length = RemoteParentLength(remote.AsSpan(0, length)))
        {
            ReadOnlySpan<byte> prefix = remote.AsSpan(0, length);
            if (lookup.Contains(prefix)) break;
            TransferPath? tracked = length == remote.Length ? directory :
                trackedRemoteChains?.GetAlternateLookup<ReadOnlySpan<byte>>().TryGetValue(prefix, out var parent) == true ? parent : null;
            Budget.ReserveHistoryIndex(48L + (tracked is null ? length + 64L : 0));
            canonical.Add(tracked ?? new TransferPath(prefix.ToArray()));
        }
    }

    public async Task VerifyRetrySourceDirectoryAsync(IFileOperationIo files, TransferPath path, CancellationToken token)
    {
        if (path.Remote is not { } wire || SourceDirectoryAliases is not { } aliases) return;
        ThrowIfSourceChanged(path, includeObservedPath: true);
        var lookup = aliases.GetAlternateLookup<ReadOnlySpan<byte>>();
        for (int length = wire.Length; length != 0; length = RemoteParentLength(wire.AsSpan(0, length)))
        {
            if (!lookup.TryGetValue(wire.AsSpan(0, length), out TransferPath? selected, out _) ||
                verifiedRetrySourceDirectories?.Contains(selected) == true) continue;
            await ResolveSourceDirectoryAsync(files, selected, token);
            Budget.ReserveHistoryIndex(48);
            (verifiedRetrySourceDirectories ??= new(TransferBatch.TransferPathComparer.Instance)).Add(selected);
        }
        ThrowIfSourceChanged(path, includeObservedPath: true);
    }

    public async Task<T> ObservePathAsync<T>(TransferPath path, Func<Task<T>> check)
    {
        try { return await check(); }
        catch (Exception error) when (TransferBatch.IsKnownPathChange(error))
        {
            RecordSourceFailure(path, error);
            throw;
        }
    }

    public void ThrowIfSourceChanged(TransferPath path, bool includeObservedPath = false)
    {
        PathChange change = GetSourceChange(path, out TransferPath? observedPath);
        if (change is PathChange.Missing or PathChange.Replaced ||
            (StopOnFailure || cutSources.Count != 0) && change == PathChange.Changed)
            throw new SftpException(SftpFailure.SourceChanged)
                { ObservedPath = includeObservedPath || (StopOnFailure || IncludeRemoteSourceChangePaths) && path.Remote is not null
                    ? observedPath : null };
    }

    public void ThrowIfDirectoryChanged(TransferPath path)
    {
        if (GetSourceChange(path, out TransferPath? observedPath) is PathChange.Missing or PathChange.Replaced)
            throw new SftpException(SftpFailure.SourceChanged) { ObservedPath = observedPath ?? path };
    }

    public TransferPath? ChangedDestinationDirectory(TransferPath directory)
    {
        if (DestinationAlias is { } alias && !alias.Selected.SamePath(alias.Resolved) &&
            GetSourceChange(alias.Selected, out TransferPath? observedAlias) is PathChange.Missing or PathChange.Replaced)
            return observedAlias ?? alias.Selected;
        return GetSourceChange(directory, out TransferPath? observed) is PathChange.Missing or PathChange.Replaced
            ? observed ?? directory : null;
    }

    public void ThrowIfDestinationChanged(TransferPath directory)
    {
        if (ChangedDestinationDirectory(directory) is { } observed)
            throw new SftpException(SftpFailure.DestinationChanged) { ObservedPath = observed };
    }

    public async Task VerifyDestinationAliasAsync(IFileOperationIo files, CancellationToken token)
    {
        if (DestinationAlias is not { } alias) return;
        TrackRemoteDirectoryChain(files, alias.Selected);
        TrackRemoteDirectoryChain(files, alias.Resolved);
        try { await ResolveDirectoryAsync(files, alias.Selected, token); }
        catch (Exception error) when (TransferBatch.IsFileError(error))
        {
            ThrowIfDestinationChanged(alias.Resolved);
            throw;
        }
    }

    public void RecordRemoteDirectory(TransferPath directory, TransferPath parent) =>
        TrackRemoteListingEntry(directory, parent, TransferKind.Directory);

    private void TrackRemoteListingEntry(TransferPath path, TransferPath parent, TransferKind kind)
    {
        if (path.Remote is null) return;
        remoteListingExpectations ??= new(TransferBatch.TransferPathComparer.Instance);
        if (!remoteListingExpectations.TryGetValue(parent, out var children))
            remoteListingExpectations.Add(parent, children = new(TransferBatch.TransferPathComparer.Instance));
        if (kind == TransferKind.Unknown) children.TryAdd(path, kind);
        else children[path] = kind;
    }

    public bool TrackRemoteDirectoryCandidate(IFileOperationIo files, TransferPath path, TransferAttributes attributes)
    {
        if (path.Remote is null || attributes.Kind is not (TransferKind.Directory or TransferKind.Unknown) ||
            files.Parent(path) is not { } parent)
            return false;
        TrackRemoteListingEntry(path, parent, attributes.Kind);
        return true;
    }

    public bool ObserveVerifiedEntry(IFileOperationIo files, TransferPath path, TransferAttributes attributes)
    {
        HistoryObservations?.ObserveAttributes(path, attributes);
        ObserveCutAttributes(path, attributes);
        return TrackRemoteDirectoryCandidate(files, path, attributes);
    }

    public void ThrowIfHistoryChanged()
    {
        if (HistoryObservations?.Conflict is { } error) throw error;
    }

    public void ObserveBeforeHistoryMutation(TransferPath parent, TransferItem[] rows)
    {
        ObserveRemoteListing(parent, rows);
        ThrowIfHistoryChanged();
    }

    public void ObserveHistoryMutationAttributes(TransferPath path, TransferAttributes attributes)
    {
        HistoryObservations?.ObserveAttributes(path, attributes);
        if (ObserveCutAttributes(path, attributes)) ThrowIfSourceChanged(path);
        ThrowIfHistoryChanged();
    }

    private bool ObserveCutAttributes(TransferPath path, TransferAttributes actual)
    {
        if (remoteCutAttributes is not { } cut || !cut.TryGetValue(path, out var saved)) return false;
        PathChange change = TransferSnapshot.ReconcileObservedAttributes(path, ref saved, actual);
        if (change != PathChange.None) InvalidateSource(path, change);
        else cut[path] = saved;
        return true;
    }

    public TransferAttributes WithObservedModified(TransferPath path, TransferAttributes attributes)
    {
        if (attributes.Modified is not null) return attributes;
        DateTimeOffset? modified = HistoryObservations?.ObservedModified(path) ?? remoteCutAttributes?.GetValueOrDefault(path)?.Modified;
        return modified is null ? attributes : attributes with { Modified = modified };
    }

    public void RecordConfirmedRemoval(IFileOperationIo files, TransferPath path)
    {
        if (path.Remote is null) return;
        HistoryObservations?.RecordRemoved(path);
        if (files.Parent(path) is { } parent)
        {
            ForgetRemoteListingEntry(path, parent);
            if (remoteCutAttributes?.TryGetValue(parent, out var saved) == true)
                remoteCutAttributes[parent] = saved with { Modified = null };
        }
    }

    public void TrackRemoteDirectoryChain(IFileOperationIo files, TransferPath path) =>
        TrackRemoteDirectoryChain(files, path, pathBufferReserved: false);

    private void TrackRemoteDirectoryChain(IFileOperationIo files, TransferPath path, bool pathBufferReserved)
    {
        List<TransferPath>? added = null;
        while (path.Remote is { Length: > 0 } remote && !remote.AsSpan().SequenceEqual("/"u8))
        {
            if (trackedRemoteChains?.Contains(path) == true) break;
            Budget.ReserveHistoryIndex(256L + (pathBufferReserved ? 0 : remote.Length));
            TransferPath? parent = ReadTrackedRemoteParent(files, path, out pathBufferReserved);
            if (parent?.Remote is not { Length: > 0 } || parent.SamePath(path)) break;
            RecordRemoteDirectory(path, parent);
            (added ??= []).Add(path);
            path = parent;
        }
        if (added is not null)
            (trackedRemoteChains ??= new(TransferBatch.TransferPathComparer.Instance)).UnionWith(added);
    }

    private TransferPath? ReadTrackedRemoteParent(IFileOperationIo files, TransferPath path, out bool bufferReserved)
    {
        int length = path.ParentPath is null && path.Remote is { } remote ? RemoteParentLength(remote) : 0;
        bufferReserved = length > 0;
        if (bufferReserved)
            Budget.ReserveHistoryIndex(length + 64L);
        return files.Parent(path);
    }

    public void ForgetRemoteListingEntry(TransferPath path, TransferPath parent)
    {
        if (remoteListingExpectations?.TryGetValue(parent, out var children) == true) children.Remove(path);
        trackedRemoteChains?.Remove(path);
        remoteCutAttributes?.Remove(path);
    }

    public void RecordLocalDestination((ulong Volume, Guid File) identity) => (usedLocalDestinations ??= []).Add(identity);

    public void ThrowIfLocalDestinationUsed(TransferAttributes? attributes)
    {
        if (attributes?.LocalIdentity is { } identity && usedLocalDestinations?.Contains(identity) == true)
            throw new SftpException(SftpFailure.CannotReplace);
    }

    public async Task<TransferItem[]> ListObservedAsync(IFileOperationIo files, TransferPath parent, CancellationToken token,
        bool observeDirectoryAttributes = false, Action<TransferPath, TransferItem[]>? observeListing = null)
    {
        var observe = observeListing ?? ObserveRemoteListing;
        if (!observeDirectoryAttributes || parent.Remote is null)
            return await TransferSnapshot.ReadObservedListingAsync(files, parent, token, observe);
        TransferItem[] rows = await files.ListAsync(parent, token, observe,
            attributes => ObserveHistoryMutationAttributes(parent, attributes));
        observe(parent, rows);
        return rows;
    }

    public Task<TransferItem[]> ListPathEvidenceAsync(IFileOperationIo files, TransferPath parent, CancellationToken token) =>
        TransferSnapshot.ReadObservedListingAsync(files, parent, token, ObserveRemoteListing, pathEvidenceOnly: true);

    public void ObserveRemoteListing(TransferPath parent, TransferItem[] rows)
    {
        HistoryObservations?.ObserveListing(parent, rows);
        if (remoteListingExpectations?.TryGetValue(parent, out var expected) == true && expected.Count != 0)
        {
            // A candidate with an omitted kind starts being monitored when a listing confirms it.
            // Consider every row before handling duplicate names with conflicting kinds.
            if (expected.ContainsValue(TransferKind.Unknown))
                foreach (TransferItem row in rows)
                    if (row.Attributes.Kind == TransferKind.Directory &&
                        expected.TryGetValue(row.Path, out var candidate) && candidate == TransferKind.Unknown)
                        expected[row.Path] = TransferKind.Directory;
            var absent = new HashSet<TransferPath>(expected.Where(entry => entry.Value != TransferKind.Unknown).Select(entry => entry.Key),
                TransferBatch.TransferPathComparer.Instance);
            foreach (TransferItem row in rows)
            {
                if (!expected.TryGetValue(row.Path, out var kind) || kind == TransferKind.Unknown) continue;
                absent.Remove(row.Path);
                if (!ObserveCutAttributes(row.Path, row.Attributes) &&
                    row.Attributes.Kind != kind && row.Attributes.Kind != TransferKind.Unknown)
                    RecordListingChange(row.Path, PathChange.Replaced);
            }
            foreach (TransferPath missing in absent) RecordListingChange(missing, PathChange.Missing);
        }

        void RecordListingChange(TransferPath path, PathChange change)
        {
            InvalidateSource(path, change);
            HistoryObservations?.RecordChange(path, change);
        }
    }

    public async Task<TransferAttributes> CheckDirectoryAsync(TransferPath path, Func<Task<TransferAttributes?>> check,
        TransferAttributes? expected = null)
    {
        ThrowIfDirectoryChanged(path);
        TransferAttributes? current = await ObservePathAsync(path, check);
        ThrowIfDirectoryChanged(path);
        if (current?.Kind == TransferKind.Unknown || expected?.LocalIdentity is not null && current is { LocalIdentity: null })
            throw new SftpException(SftpFailure.SourceChanged);
        if (current is null || current.Kind != TransferKind.Directory ||
            expected?.LocalIdentity is { } identity && identity != current.LocalIdentity)
        {
            PathChange change = current is null ? PathChange.Missing : PathChange.Replaced;
            InvalidateSource(path, change);
            throw SftpException.PathChangeAt(path, change);
        }
        return current;
    }

    public void RecordSourceFailure(TransferPath path, Exception error) =>
        InvalidateSource((error as SftpException)?.ObservedPath ?? path, TransferBatch.GetPathChange(error));

    public PathChange GetSourceChange(TransferPath path) => GetSourceChange(path, out _);

    public PathChange GetSourceChange(TransferPath path, out TransferPath? observedPath)
    {
        observedPath = null;
        if (invalidatedSources is null) return PathChange.None;
        PathChange direct = invalidatedSources.GetValueOrDefault(path);
        if (path.LocalObservationKey is { } key && invalidatedLocalKeys is { } localKeys)
        {
            if (VisitLocalAncestors(key, localKeys, static (_, entry) => entry.Change is PathChange.Missing or PathChange.Replaced)
                is { Path: { } changed })
            {
                observedPath = changed;
                return PathChange.Missing;
            }
            if (localKeys.TryGetValue(key, out var entry) && entry.Change >= direct)
                (observedPath, direct) = entry;
        }
        else if (path.Local is not null && invalidatedLocalKeys is { } knownKeys)
        {
            for (TransferPath? parent = path.ParentPath; parent is not null; parent = parent.ParentPath)
            {
                if (parent.LocalObservationKey is not { } parentKey) continue;
                var entry = knownKeys.GetValueOrDefault(parentKey);
                if (entry.Change is not (PathChange.Missing or PathChange.Replaced))
                    entry = VisitLocalAncestors(parentKey, knownKeys, static (_, observed) =>
                        observed.Change is PathChange.Missing or PathChange.Replaced);
                if (entry.Path is not { } changed) continue;
                observedPath = changed;
                return PathChange.Missing;
            }
        }
        TransferPath? ancestor = VisitAncestors(path, invalidatedSources,
            static (_, change) => change is PathChange.Missing or PathChange.Replaced);
        if (ancestor is null && path.Remote is not null && SourceDirectoryAliases is { } aliases)
        {
            if (aliases.TryGetValue(path, out TransferPath? canonical)) ancestor = ChangedCanonicalDirectory(canonical);
            if (ancestor is null)
            {
                TransferPath? changed = null;
                VisitAncestors(path, aliases, (_, canonicalParent) => (changed = ChangedCanonicalDirectory(canonicalParent)) is not null);
                ancestor = changed;
            }
        }
        observedPath = ancestor ?? observedPath ?? (direct != PathChange.None ? path : null);
        return ancestor is not null ? PathChange.Missing : direct;

        TransferPath? ChangedCanonicalDirectory(TransferPath canonical) =>
            invalidatedSources.GetValueOrDefault(canonical) is PathChange.Missing or PathChange.Replaced ? canonical :
            VisitAncestors(canonical, invalidatedSources, static (_, change) => change is PathChange.Missing or PathChange.Replaced);
    }

    public void InvalidateSource(TransferPath path, PathChange change)
    {
        if (change == PathChange.None) return;
        invalidatedSources ??= new(TransferBatch.TransferPathComparer.Instance);
        if (change > invalidatedSources.GetValueOrDefault(path)) invalidatedSources[path] = change;
        if (path.LocalObservationKey is { } key)
        {
            invalidatedLocalKeys ??= new(StringComparer.Ordinal);
            if (change > invalidatedLocalKeys.GetValueOrDefault(key).Change) invalidatedLocalKeys[key] = (path, change);
            if (cutLocalKeys?.TryGetValue(key, out TransferPath? selected) == true)
                RecordCutSourceOutcome(selected, CutSourceOutcome.Invalidated);
        }
        InvalidateCutAncestors(path);
        RecordCutSourceOutcome(path, CutSourceOutcome.Invalidated);
    }

    public void RecordCutSourceMoved(TransferPath path)
    {
        RecordCutSourceOutcome(path, CutSourceOutcome.Moved);
        InvalidateCutAncestors(path);
    }

    private void InvalidateCutAncestors(TransferPath path)
    {
        if (cutSources.Count == 0) return;
        if (path.LocalObservationKey is { } key && cutLocalKeys is { } localKeys)
            VisitLocalAncestors(key, localKeys, (_, ancestor) =>
            {
                RecordCutSourceOutcome(ancestor, CutSourceOutcome.Invalidated);
                return false;
            });
        VisitAncestors(path, cutSources, (parent, _) =>
        {
            RecordCutSourceOutcome(parent, CutSourceOutcome.Invalidated);
            return false;
        });
    }

    private static T? VisitLocalAncestors<T>(string key, Dictionary<string, T> entries, Func<string, T, bool> visit)
    {
        for (string? parent = Path.GetDirectoryName(Path.TrimEndingDirectorySeparator(key));
             !string.IsNullOrEmpty(parent); parent = Path.GetDirectoryName(parent))
            if (entries.TryGetValue(parent, out T? value) && visit(parent, value)) return value;
        return default;
    }

    private static TransferPath? VisitAncestors<T>(TransferPath path, Dictionary<TransferPath, T> entries, Func<TransferPath, T, bool> visit)
    {
        if (path.Remote is { } remote)
        {
            var lookup = entries.GetAlternateLookup<ReadOnlySpan<byte>>();
            ReadOnlySpan<byte> prefix = remote.AsSpan();
            while (RemoteParentLength(prefix) is int length && length != 0)
            {
                prefix = prefix[..length];
                if (lookup.TryGetValue(prefix, out TransferPath? ancestor, out T? value) && visit(ancestor, value)) return ancestor;
            }
            return null;
        }
        for (string? parent = Path.GetDirectoryName(Path.TrimEndingDirectorySeparator(path.Local!));
             !string.IsNullOrEmpty(parent); parent = Path.GetDirectoryName(parent))
        {
            var ancestor = new TransferPath(parent);
            if (entries.TryGetValue(ancestor, out T? value) && visit(ancestor, value)) return ancestor;
        }
        return null;
    }

    private static int RemoteParentLength(ReadOnlySpan<byte> path)
    {
        int slash = path.Length > 1 ? path.LastIndexOf((byte)'/') : -1;
        return slash < 0 ? 0 : Math.Max(1, slash);
    }

    public void RecordCutSourceOutcome(TransferPath path, CutSourceOutcome outcome)
    {
        if (!cutSources.TryGetValue(path, out CutSourceOutcome previous)) return;
        if (previous == CutSourceOutcome.Pending ||
            previous == CutSourceOutcome.Invalidated && outcome is CutSourceOutcome.Moved or CutSourceOutcome.Unknown)
            cutSources[path] = outcome;
    }
}

internal sealed record ClipboardEntry(TransferItem Item, TransferSnapshot? Snapshot, string? Error = null);
