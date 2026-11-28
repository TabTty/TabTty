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
        TransferAttributes attributes, CancellationToken token, TransferReadEvidence? size = null)
    {
        if (attributes.Kind is not (TransferKind.File or TransferKind.Directory) ||
            path.Local is not null && attributes.LocalIdentity is null)
            throw new SftpException(SftpFailure.Unsupported);
        if (attributes.Kind == TransferKind.Directory) return new(attributes, null);
        size ??= new(attributes.Size);
        byte[] fingerprint = await files.FingerprintAsync(path, attributes, token, size);
        return new(attributes with { Size = size.Value, Modified = attributes.Modified ?? size.Modified }, fingerprint);
    }

    public static async Task<TransferSnapshot> CaptureTreeAsync(IFileOperationIo files, TransferPath path,
        CancellationToken token, TransferSnapshotBudget budget, int depth = 0, bool allowUnsupportedChildren = false,
        TransferAttributes? listed = null)
    {
        budget.Add(path, depth);
        TransferAttributes attributes = await files.StatAsync(path, token) ?? throw new SftpException(SftpFailure.Missing);
        attributes = WithListedAttributes(path, attributes, listed);
        if (allowUnsupportedChildren && depth != 0 && attributes.Kind is not (TransferKind.File or TransferKind.Directory))
            return new(attributes, null);
        TransferSnapshot snapshot = await CaptureAsync(files, path, attributes, token);
        if (attributes.Kind != TransferKind.Directory) return snapshot;
        var children = new Dictionary<string, TransferSnapshot>(StringComparer.Ordinal);
        foreach (TransferItem child in await files.ListAsync(path, token))
            children.Add(NameOf(child.Path), await CaptureTreeAsync(files, child.Path, token, budget, depth + 1,
                allowUnsupportedChildren, child.Attributes));
        await files.RecheckAsync(path, attributes, null, token);
        return snapshot with { Members = children.Keys.ToArray(), Children = children };
    }

    public async Task<TransferAttributes> VerifyAsync(IFileOperationIo files, TransferPath path, CancellationToken token,
        TransferAttributes? listed = null, TransferFileListings? listings = null, Action<TransferPath>? checkingPath = null,
        bool retainSavedAttributes = true)
    {
        checkingPath?.Invoke(path);
        TransferAttributes? current = await files.StatAsync(path, token);
        if (current is null || current.Kind != Attributes.Kind)
            throw new SftpException(SftpFailure.SourceChanged);
        listings?.RecordAttributes(path, current);
        if (listings?.HasConflict(path) == true) throw new SftpException(SftpFailure.SourceChanged);
        if (listed is null && path.Remote is not null &&
            (current.Kind == TransferKind.Directory && current.Modified is null ||
             Fingerprint is not null && (current.Size is null || current.Modified is null)))
            listed = listings is null
                ? await TryReadRemoteListingAsync(files, path, current.Kind, token)
                : await listings.ReadAsync(path, current.Kind, token);
        current = WithListedAttributes(path, current, listed);
        if (!MatchesAttributes(path, Attributes, current)) throw new SftpException(SftpFailure.SourceChanged);
        if (Fingerprint is not null)
        {
            var read = new TransferReadEvidence(current.Size, required: Attributes.Size);
            var expected = WithRemoteFileSize(path, current, Attributes.Size) with { Modified = current.Modified ?? Attributes.Modified };
            byte[] actualFingerprint = await files.FingerprintAsync(path, expected, token, read);
            if (!Fingerprint.AsSpan().SequenceEqual(actualFingerprint)) throw new SftpException(SftpFailure.SourceChanged);
            current = current with
            {
                Size = current.Size ?? (retainSavedAttributes ? read.Value : read.Observed),
                Modified = current.Modified ?? read.Modified ?? (retainSavedAttributes ? Attributes.Modified : null),
            };
        }
        listings?.RecordAttributes(path, current);
        // A batch checks shared parent evidence before walking any recorded directory.
        if (listings is null) await VerifyChildrenAsync(files, path, token, checkingPath);
        return current;
    }

    internal async Task VerifyChildrenAsync(IFileOperationIo files, TransferPath path, CancellationToken token,
        Action<TransferPath>? checkingPath)
    {
        if (Members is null && Children is null) return;
        checkingPath?.Invoke(path);
        var actual = (await files.ListAsync(path, token)).ToDictionary(item => NameOf(item.Path), StringComparer.Ordinal);
        if (Members is not null && (Members.Length != actual.Count || Members.Any(name => !actual.ContainsKey(name))))
            throw new SftpException(SftpFailure.SourceChanged);
        if (Children is not null)
            foreach (var (name, child) in Children)
            {
                if (!actual.TryGetValue(name, out TransferItem? entry)) throw new SftpException(SftpFailure.SourceChanged);
                await child.VerifyAsync(files, entry.Path, token, entry.Attributes, checkingPath: checkingPath);
            }
    }

    internal static bool MatchesAttributes(TransferPath path, TransferAttributes expected, TransferAttributes current)
    {
        if (path.Remote is not null && expected.Kind == current.Kind && current.Kind is (TransferKind.File or TransferKind.Directory))
        {
            if (ConflictsWithListing(expected, current)) return false;
            current = current with { Size = current.Kind == TransferKind.File ? expected.Size : current.Size, Modified = expected.Modified };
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
        if (ConflictsWithListing(current, listed)) throw new SftpException(SftpFailure.SourceChanged);
        return current.Kind switch
        {
            TransferKind.File => current with { Size = current.Size ?? listed.Size, Modified = current.Modified ?? listed.Modified },
            TransferKind.Directory => current with { Modified = current.Modified ?? listed.Modified },
            _ => current,
        };
    }

    internal static bool ConflictsWithListing(TransferAttributes current, TransferAttributes listed) =>
        current.Kind != TransferKind.Unknown && listed.Kind != TransferKind.Unknown && current.Kind != listed.Kind ||
        current.Kind == TransferKind.File && current.Size is { } size && listed.Size is { } listedSize && size != listedSize ||
        current.Kind is (TransferKind.File or TransferKind.Directory) &&
        current.Modified is { } modified && listed.Modified is { } listedModified && modified != listedModified;

    internal static Task<TransferAttributes?> TryReadRemoteFileListingAsync(IFileOperationIo files, TransferPath path,
        CancellationToken token) => TryReadRemoteListingAsync(files, path, TransferKind.File, token);

    private static async Task<TransferAttributes?> TryReadRemoteListingAsync(IFileOperationIo files, TransferPath path,
        TransferKind kind, CancellationToken token)
    {
        if (files.Parent(path) is not { } parent) return null;
        TransferItem[]? listing = await TryListRemoteEvidenceAsync(files, parent, token);
        if (listing is null) return null;
        TransferAttributes? evidence = null;
        foreach (TransferItem entry in listing)
            if (entry.Path.SamePath(path) && !TryMergeListing(ref evidence, entry.Attributes))
                throw new SftpException(SftpFailure.SourceChanged);
        return RequireListedKind(evidence, kind);
    }

    internal static bool TryMergeListing(ref TransferAttributes? evidence, TransferAttributes incoming)
    {
        if (evidence is null) { evidence = incoming; return true; }
        if (evidence.Kind != TransferKind.Unknown && incoming.Kind != TransferKind.Unknown && evidence.Kind != incoming.Kind ||
            evidence.Kind != TransferKind.Directory && incoming.Kind != TransferKind.Directory &&
                evidence.Size is { } size && incoming.Size is { } incomingSize && size != incomingSize ||
            evidence.Modified is { } time && incoming.Modified is { } incomingTime && time != incomingTime)
            return false;
        evidence = evidence with
        {
            Kind = evidence.Kind == TransferKind.Unknown ? incoming.Kind : evidence.Kind,
            Size = evidence.Size ?? incoming.Size,
            Modified = evidence.Modified ?? incoming.Modified,
        };
        return true;
    }

    internal static TransferAttributes RequireListedKind(TransferAttributes? attributes, TransferKind kind)
    {
        if (attributes is null || attributes.Kind != kind && attributes.Kind != TransferKind.Unknown)
            throw new SftpException(SftpFailure.SourceChanged);
        return attributes;
    }

    internal static bool IsListedFile(TransferAttributes? attributes) =>
        attributes?.Kind is TransferKind.File or TransferKind.Unknown;

    internal static async Task<TransferItem[]?> TryListRemoteEvidenceAsync(IFileOperationIo files, TransferPath directory,
        CancellationToken token)
    {
        try { return await files.ListAsync(directory, token); }
        catch (SftpException error) when (error.Failure is SftpFailure.Permission or SftpFailure.Unsupported or
            SftpFailure.ServerError or SftpFailure.Capacity)
        {
            return null;
        }
    }
}

// Share parent listings within one read-only phase. Retain attributes only for requested paths.
internal sealed class TransferFileListings
{
    private readonly IFileOperationIo files;
    private readonly Dictionary<byte[], Entry> entries = new(TransferBatch.RemotePathComparer.Instance);
    private readonly Dictionary<byte[], bool> parents = new(TransferBatch.RemotePathComparer.Instance);

    private sealed class Entry(TransferPath path)
    {
        public TransferPath Path { get; } = path;
        public TransferAttributes? Observed;
        public TransferAttributes? Listed;
        public bool ListedConflict;
        public bool ExpectAbsent;
        public long? ListedSize => TransferSnapshot.IsListedFile(Listed) ? Listed?.Size : null;
    }

    public TransferFileListings(IFileOperationIo files, IEnumerable<TransferPath> requested)
    {
        this.files = files;
        foreach (TransferPath path in requested)
            if (path.Remote is { } wire) entries.TryAdd(wire, new(path));
    }

    public void RecordAttributes(TransferPath path, TransferAttributes attributes)
    {
        if (path.Remote is { } wire && entries.TryGetValue(wire, out Entry? entry))
            entry.Observed = attributes;
    }

    public void RecordAbsent(TransferPath path)
    {
        if (path.Remote is { } wire && entries.TryGetValue(wire, out Entry? entry))
            entry.ExpectAbsent = true;
    }

    public long? ListedSize(TransferPath path) => entries.GetValueOrDefault(path.Remote!)?.ListedSize;
    public TransferAttributes? ListedAttributes(TransferPath path) => entries.GetValueOrDefault(path.Remote!)?.Listed;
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
        : parents.Count != 0 && files.Parent(entry.Path)?.Remote is { } parent && parents.GetValueOrDefault(parent);
        return changed ? SftpFailure.SourceChanged : null;
    }

    public async Task<TransferAttributes?> ReadAsync(TransferPath path, TransferKind kind, CancellationToken token)
    {
        if (!entries.TryGetValue(path.Remote!, out Entry? entry) || !await LoadParentAsync(path, token)) return null;
        if (entry.ListedConflict) throw new SftpException(SftpFailure.SourceChanged);
        return TransferSnapshot.RequireListedKind(entry.Listed, kind);
    }

    public async Task<bool> LoadParentAsync(TransferPath path, CancellationToken token)
    {
        if (files.Parent(path) is not { Remote: { } wire } parent) return false;
        if (!parents.TryGetValue(wire, out bool available))
        {
            TransferItem[]? listing = await TransferSnapshot.TryListRemoteEvidenceAsync(files, parent, token);
            parents.Add(wire, available = listing is not null);
            if (listing is not null)
                foreach (TransferItem entry in listing)
                    if (entry.Path.Remote is { } listed && entries.TryGetValue(listed, out Entry? requested) &&
                        !requested.ListedConflict && !TransferSnapshot.TryMergeListing(ref requested.Listed, entry.Attributes))
                        requested.ListedConflict = true;
        }
        return available;
    }
}

internal sealed class TransferSnapshotBudget
{
    private long bytes;
    private int entries;

    public void Add(TransferPath path, int depth = 0)
    {
        bytes += (path.Local?.Length * 2L ?? path.Remote!.Length * 2L) + 256;
        if (++entries > SftpClient.MaxEntries || depth > 128 || bytes > 8 * 1024 * 1024)
            throw new SftpException(SftpFailure.Capacity);
    }
}

internal sealed record TransferChange(TransferPath Source, TransferPath Target, TransferSnapshot Before,
    TransferSnapshot After, TransferChange[] Children, bool Renamed = false)
{
    public TransferChange Reverse() => new(Target, Source, After, Before, Children.Select(child => child.Reverse()).ToArray(), Renamed);
}

internal sealed class TransferRun(bool describesChanges)
{
    public List<TransferChange> Changes { get; } = [];
    public List<TransferBatch.RetryItem> RetryItems { get; } = [];
    public bool Modified { get; set; }
    public bool Failed { get; set; }
    public bool Uncertain { get; set; }
    public bool DescribesChanges { get; set; } = describesChanges;
    public bool HistoryUnavailable { get; set; }
    public bool AllowReplacement { get; init; } = true;
    public bool StopOnFailure { get; init; }
    public bool Move { get; set; }
    public HashSet<TransferPath> UnknownSources { get; } = [];
    public TransferSnapshotBudget Budget { get; } = new();
}

internal sealed record ClipboardEntry(TransferItem Item, TransferSnapshot? Snapshot, string? Error = null);
