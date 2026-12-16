using System.IO;
using System.Security.Cryptography;
using TabTty.Core;

namespace TabTty.App;

internal sealed class TransferFiles(SftpClient initialClient, TimeSpan wait, FileOperationOwnership? ownership = null,
    nint recycleOwner = 0, Func<ReadOnlyMemory<byte>, Task>? beforeLocalWrite = null) : IFileOperationIo
{
    private SftpClient client = initialClient;
    public void UseClient(SftpClient replacement) => client = replacement;

    private static readonly SemaphoreSlim LocalCalls = new(8);
    private static readonly SemaphoreSlim LocalCommit = new(1);

    public bool IsOpen => client.IsOpen;
    public bool SupportsHistory => true;

    public Task<TransferPath> ResolveDirectoryAsync(TransferPath path, CancellationToken token) =>
        ResolveDirectoryAsync(path, token, observeListing: null);

    public async Task<TransferPath> ResolveDirectoryAsync(TransferPath path, CancellationToken token,
        Action<TransferPath, TransferItem[]>? observeListing)
    {
        if (path.Remote is not { } remote) return path;
        await RequireRemoteDirectoryAsync(path, token, observeListing: observeListing);
        try
        {
            byte[] canonical = await client.ResolveAsync(remote, token);
            if (canonical.AsSpan().SequenceEqual(remote))
            {
                TransferPath first = path;
                while (first.ParentPath is { } parent) first = parent;
                if (Array.LastIndexOf(first.Remote!, (byte)'/') <= 0) return path;
            }
            var names = new Stack<byte[]>();
            names.Push(canonical);
            while (Array.LastIndexOf(names.Peek(), (byte)'/') is > 0 and var separator)
            {
                if (names.Count >= 128) throw new SftpException(SftpFailure.Capacity);
                names.Push(names.Peek()[..separator]);
            }
            TransferPath? resolved = null;
            while (names.TryPop(out byte[]? name)) resolved = new TransferPath(name) { ParentPath = resolved };
            return resolved!;
        }
        catch (SftpException error) when (error.Failure == SftpFailure.Missing)
        {
            throw SftpException.PathChangeAt(path, PathChange.Missing, error.Failure);
        }
    }

    public string Display(TransferPath path) => path.Local is { } local
        ? PermissionDisplay.Literal(local) : client.DisplayPath(path.Remote!);

    public async Task<TransferPath> ResolveAsync(bool remote, string path, TransferPath? current, CancellationToken token)
    {
        if (!remote)
        {
            string full;
            try { full = OrdinaryWindowsPath.Resolve(path, current?.Local); }
            catch (InvalidDataException) { throw new SftpException(SftpFailure.InvalidName); }
            await LocalAsync(() => RequireDirectory(full), token);
            return new TransferPath(full);
        }
        byte[] wire = client.EncodePath(path);
        if (!path.StartsWith('/') && current?.Remote is { } basePath)
            wire = basePath.AsSpan().EndsWith("/"u8) ? [.. basePath, .. wire] : [.. basePath, (byte)'/', .. wire];
        if (wire.Length > 32 * 1024) throw new SftpException(SftpFailure.InvalidName);
        return new TransferPath(await client.ResolveAsync(wire, token));
    }

    public Task<string[]> ListDrivesAsync(CancellationToken token) => LocalAsync(Directory.GetLogicalDrives, token);

    public Task<TransferItem[]> ListAsync(TransferPath path, CancellationToken token) => ListAsync(path, token, observeListing: null);

    public Task<TransferItem[]> ListAsync(TransferPath path, CancellationToken token, Action<TransferPath, TransferItem[]>? observeListing) =>
        ListAsync(path, token, observeListing, observeDirectoryAttributes: null);

    public async Task<TransferItem[]> ListAsync(TransferPath path, CancellationToken token,
        Action<TransferPath, TransferItem[]>? observeListing, Action<TransferAttributes>? observeDirectoryAttributes)
    {
        if (path.Local is { } local)
            return await LocalAsync(() =>
            {
                using var directory = OpenDirectory(path);
                path.DirectoryIdentity ??= directory.Identity;
                var items = new List<TransferItem>();
                long bytes = 0;
                foreach (string entry in Directory.EnumerateFileSystemEntries(local))
                {
                    token.ThrowIfCancellationRequested();
                    string name = Path.GetFileName(entry);
                    string label = PermissionDisplay.Literal(name);
                    string key = directory.ChildObservationKey(name);
                    bytes += 2L * (entry.Length + name.Length + label.Length + key.Length) + 256;
                    if (items.Count == SftpClient.MaxEntries || bytes > 16 * 1024 * 1024)
                        throw new SftpException(SftpFailure.Capacity);
                    TransferAttributes? attributes = LocalStat(entry);
                    TransferFileIdentity? directoryIdentity = null;
                    if (attributes?.Kind == TransferKind.Directory)
                    {
                        try { attributes = TransferWindowsPath.Stat(entry, out directoryIdentity); }
                        catch (Exception error) when (TransferBatch.IsAccessDenied(error)) { }
                    }
                    if (attributes is not null)
                        items.Add(new TransferItem(new TransferPath(entry)
                        {
                            ParentPath = path,
                            LocalObservationKey = key,
                            DirectoryIdentity = directoryIdentity,
                        }, name, label, attributes));
                }
                return items.ToArray();
            }, token);
        await RequireRemoteDirectoryAsync(path, token, observeListing: observeListing, observeDirectoryAttributes: observeDirectoryAttributes);
        return await ListCheckedRemoteDirectoryAsync(path, token, skipUnaddressablePaths: false);
    }

    public async Task<TransferItem[]> ListPathEvidenceAsync(TransferPath directory, CancellationToken token,
        Action<TransferPath, TransferItem[]>? observeListing = null)
    {
        await RequireRemoteDirectoryAsync(directory, token, observeListing: observeListing);
        return await ListCheckedRemoteDirectoryAsync(directory, token, skipUnaddressablePaths: true);
    }

    public async Task<string?[]> ListRemoteNamesAsync(TransferPath directory, CancellationToken token,
        Action<TransferPath, TransferItem[]> observeListing)
    {
        await RequireRemoteDirectoryAsync(directory, token, observeListing: observeListing);
        var names = new List<string?>();
        TransferItem[] rows = await ListCheckedRemoteDirectoryAsync(directory, token, skipUnaddressablePaths: true, names);
        observeListing(directory, rows);
        return names.ToArray();
    }

    private async Task<TransferItem[]> ListCheckedRemoteDirectoryAsync(TransferPath path, CancellationToken token,
        bool skipUnaddressablePaths, List<string?>? names = null)
    {
        SftpEntry[] entries = await client.ListAsync(path.Remote!, token);
        var rows = new TransferItem[entries.Length];
        int rowCount = 0;
        long rowBytes = 0;
        for (int index = 0; index < entries.Length; index++)
        {
            token.ThrowIfCancellationRequested();
            var entry = entries[index];
            byte[]? child = skipUnaddressablePaths
                ? SftpClient.ChildIfPathFits(path.Remote!, entry.Name) : SftpClient.Child(path.Remote!, entry.Name);
            if (child is null && names is null) continue;
            string? name = null;
            string label;
            try { name = client.DecodeName(entry.Name); label = PermissionDisplay.Literal(name); }
            catch (SftpException error) when (error.Failure == SftpFailure.InvalidName)
            {
                label = SftpClient.DisplayBytes(entry.Name);
            }
            rowBytes += (child?.Length ?? 0) + 2L * ((name?.Length ?? 0) + label.Length) + 256;
            if (rowBytes > 16 * 1024 * 1024) throw new SftpException(SftpFailure.Capacity);
            names?.Add(name);
            if (child is not null)
                rows[rowCount++] = new TransferItem(new TransferPath(child) { ParentPath = path }, name, label, entry.Attributes);
        }
        if (rowCount != rows.Length) Array.Resize(ref rows, rowCount);
        return rows;
    }

    public TransferPath Child(TransferPath directory, string name)
    {
        if (directory.Remote is { } remote)
            return new TransferPath(SftpClient.Child(remote, client.EncodeName(name))) { ParentPath = directory };
        if (name.Length == 0 || name is "." or ".." || name[^1] is '.' or ' ' ||
            name.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0 || OrdinaryWindowsPath.IsReservedFileName(name))
            throw new SftpException(SftpFailure.InvalidName);
        string path = Path.Combine(directory.Local!, name);
        if (path.Length > 32767) throw new SftpException(SftpFailure.InvalidName);
        return new TransferPath(path) { ParentPath = directory };
    }

    public TransferPath Parent(TransferPath path)
    {
        if (path.ParentPath is { } known) return known;
        if (path.Local is { } local) return new TransferPath(Path.GetDirectoryName(local)!);
        byte[] remote = path.Remote!;
        int slash = Array.LastIndexOf(remote, (byte)'/');
        return new TransferPath(slash < 0 ? [] : remote[..Math.Max(1, slash)]);
    }

    public Task<TransferAttributes?> StatAsync(TransferPath path, CancellationToken token) => path.Local is { } local
        ? LocalAsync(() =>
        {
            string? parent = Path.GetDirectoryName(local);
            using var directory = parent is null ? null : OpenDirectory(Parent(path));
            if (directory is not null) path.LocalObservationKey ??= directory.ChildObservationKey(Path.GetFileName(local));
            return TransferWindowsPath.Stat(local, path);
        }, token) : client.StatAsync(path.Remote!, token);

    public Task<string?> GetLocalDestinationNameAsync(TransferPath path, (ulong Volume, Guid File) expected, CancellationToken token)
        => ReadLocalDestinationNameAsync(path, expected, token, shortName: false);

    public Task<string?> GetLocalDestinationShortNameAsync(TransferPath path, (ulong Volume, Guid File) expected, CancellationToken token)
        => ReadLocalDestinationNameAsync(path, expected, token, shortName: true);

    private Task<string?> ReadLocalDestinationNameAsync(TransferPath path, (ulong Volume, Guid File) expected, CancellationToken token,
        bool shortName)
        => LocalAsync(() =>
        {
            using var parent = OpenDirectory(Parent(path));
            return TransferWindowsPath.GetVerifiedDestinationName(path.Local!, expected, shortName);
        }, token);

    public Task<bool> IsCaseSensitiveAsync(TransferPath directory, CancellationToken token) => directory.Local is { } local
        ? LocalAsync(() =>
        {
            if (directory.DirectoryIdentity is null && !Directory.Exists(local)) return false;
            using var handle = OpenDirectory(directory);
            return handle.IsCaseSensitive;
        }, token) : Task.FromResult(false);

    public async Task<IEqualityComparer<string>> GetDestinationNameComparerAsync(TransferPath directory, CancellationToken token)
    {
        if (directory.Remote is not null) return TransferBatch.DestinationNameComparer(directory, caseSensitive: false);
        return await IsCaseSensitiveAsync(directory, token) ? StringComparer.Ordinal : TransferWindowsPath.CaseInsensitiveNames;
    }

    public Task CreateAsync(TransferPath path, CancellationToken token) => CreateAsync(path, token, observeListing: null);

    public async Task CreateAsync(TransferPath path, CancellationToken token, Action<TransferPath, TransferItem[]>? observeListing)
    {
        if (await StatAsync(path, token) is not null) throw new SftpException(SftpFailure.ServerError);
        if (path.Local is { } local)
            await LocalAsync(() =>
            {
                using var directory = OpenDirectory(Parent(path));
                directory.CreateDirectory(local);
                try
                {
                    using var created = OpenDirectory(path);
                    if (!PrivateWindowsFile.HasPrivateAccess(new DirectoryInfo(local)))
                        throw new SftpException(SftpFailure.DownloadPermissions);
                    path.DirectoryIdentity ??= created.Identity;
                }
                catch (Exception error) when (TransferBatch.IsFileError(error))
                {
                    throw new SftpException(SftpFailure.UnknownOutcome, error);
                }
                return true;
            }, token, mutation: true);
        else
        {
            await RequireRemoteDirectoryAsync(Parent(path), token, observeListing: observeListing);
            await client.CreateDirectoryAsync(path.Remote!, token);
        }
    }

    public Task RenameAsync(TransferPath source, TransferPath target, bool replace, CancellationToken token)
        => RenameAsync(source, target, replace, token, observeListing: null);

    public Task PublishStagedAsync(TransferPath source, TransferPath target, bool replace,
        Action<TransferPath, TransferItem[]> observeListing, CancellationToken token)
        => RenameAsync(source, target, replace, token, observeListing);

    public async Task RenameAsync(TransferPath source, TransferPath target, bool replace, CancellationToken token,
        Action<TransferPath, TransferItem[]>? observeListing)
    {
        if (source.Local is { } local)
        {
            await LocalAsync(() =>
            {
                using var destination = OpenDirectory(Parent(target));
                using var directory = OpenDirectory(Parent(source));
                if (LocalStat(local) is { Kind: TransferKind.Directory }) Directory.Move(local, target.Local!);
                else File.Move(local, target.Local!, replace);
                return true;
            }, token, mutation: true);
        }
        else
        {
            TransferPath sourceParent = Parent(source);
            TransferPath targetParent = Parent(target);
            await RequireRemoteDirectoryAsync(sourceParent, token, observeListing: observeListing);
            if (!sourceParent.Remote.AsSpan().SequenceEqual(targetParent.Remote))
                await RequireRemoteDirectoryAsync(targetParent, token, observeListing: observeListing);
            await client.RenameAsync(source.Remote!, target.Remote!, replace, token);
        }
    }

    public Task<bool> TryCommitLocalAsync(TransferPath source, TransferPath target, TransferAttributes? approved,
        CancellationToken token) => LocalAsync(() =>
    {
        using var directory = OpenPublicationDirectory(Parent(target));
        if (source.StagedIdentity is not { } identity) throw new SftpException(SftpFailure.SourceChanged);
        using var marker = source.DownloadStage ? TransferWindowsPath.OpenVerifiedDownloadMark(source.Local!, identity) : null;
        if (!TransferAttributes.SameOverwriteTarget(approved, TransferWindowsPath.Stat(target.Local!))) return false;
        if (approved is { LocalIdentity: null }) throw new SftpException(SftpFailure.CannotReplace);
        if (!FileObjectIdentity.MoveIfSame(source.Local!, identity, target.Local!, approved is not null))
            throw new SftpException(SftpFailure.SourceChanged);
        return true;
    }, token, mutation: true);

    public async Task DeleteAsync(TransferPath path, TransferKind kind, CancellationToken token, TransferAttributes? expected = null)
    {
        if (path.Local is { } local)
            await LocalAsync(() =>
            {
                using var directory = OpenDirectory(Parent(path));
                if (path.StagedIdentity is { } identity)
                {
                    if (!FileObjectIdentity.DeleteIfSame(local, identity))
                        throw new SftpException(SftpFailure.SourceChanged);
                    return true;
                }
                if (kind == TransferKind.Directory && path.DirectoryIdentity is { })
                    using (OpenDirectory(path)) { }
                FileAttributes current = File.GetAttributes(local);
                if (Kind(current) != kind) throw new SftpException(SftpFailure.ServerError);
                if (current.HasFlag(FileAttributes.Directory)) Directory.Delete(local);
                else File.Delete(local);
                return true;
            }, token, mutation: true);
        else await DeleteRemoteAsync(path, kind, expected, token);
    }

    private async Task DeleteRemoteAsync(TransferPath path, TransferKind kind, TransferAttributes? expected, CancellationToken token,
        Action<TransferPath, TransferItem[]>? observeListing = null, Action<TransferAttributes>? observeAttributes = null)
    {
        TransferAttributes? current = await ReadRemoteRemovalAttributesAsync(path, kind, expected, token, observeListing, observeAttributes);
        if (current is null || current.Kind != kind || expected is not null && TransferAttributes.Changed(expected, current))
            throw new SftpException(SftpFailure.SourceChanged)
            {
                ObservedPathChange = current is { Kind: not TransferKind.Unknown } && current.Kind != kind
                    ? PathChange.Replaced : TransferSnapshot.ObservePathChange(expected, current),
            };
        await client.RemoveAsync(path.Remote!, kind == TransferKind.Directory, token);
    }

    public Task RecycleAsync(TransferPath path, CancellationToken token) => LocalAsync(() =>
    {
        using var directory = OpenDirectory(Parent(path));
        if (path.DirectoryIdentity is { }) using (OpenDirectory(path)) { }
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var worker = new Thread(() =>
        {
            try { ProfileRecycling.RecycleItem(recycleOwner, path.Local!); done.SetResult(); }
            catch (ProfileRecycling.RecycleOutcomeException error)
            {
                done.SetException(new SftpException(SftpFailure.UnknownOutcome, error));
            }
            catch (Exception error) { done.SetException(error); }
        }) { IsBackground = true };
        worker.SetApartmentState(ApartmentState.STA);
        worker.Start();
        done.Task.GetAwaiter().GetResult();
        return true;
    }, token, mutation: true);

    public async Task DeleteStagedAsync(TransferPath path, StagedCleanup expected, CancellationToken token)
    {
        if (path.Local is not null)
        {
            await DeleteAsync(path, TransferKind.File, token);
            return;
        }
        await RequireRemoteDirectoryAsync(Parent(path), token, observeListing: expected.ObserveParentListing);
        if (await expected.VerifyRemoteAsync(this, path, token, ListForCleanupAsync))
            await client.RemoveAsync(path.Remote!, directory: false, token);

        async Task<TransferItem[]> ListForCleanupAsync(TransferPath parent, CancellationToken listToken)
        {
            await RequireRemoteDirectoryAsync(parent, listToken, observeListing: expected.ObserveParentListing);
            return await ListCheckedRemoteDirectoryAsync(parent, listToken, skipUnaddressablePaths: true);
        }
    }

    public Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        bool contentVerified = false) => DeleteMovedSourceAsync(path, expected, token, contentVerified, observeListing: null);

    public Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        bool contentVerified, Action<TransferPath, TransferItem[]>? observeListing) =>
        DeleteMovedSourceAsync(path, expected, token, contentVerified, observeListing, observeAttributes: null);

    public async Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        bool contentVerified, Action<TransferPath, TransferItem[]>? observeListing, Action<TransferAttributes>? observeAttributes)
    {
        if (path.Local is { } local)
        {
            await LocalAsync(() =>
            {
                using var directory = OpenDirectory(Parent(path));
                TransferWindowsPath.DeleteMovedSource(local, expected);
                return true;
            }, token, mutation: true);
            return;
        }
        if (expected.Kind == TransferKind.Directory)
        {
            await DeleteRemoteAsync(path, TransferKind.Directory, expected, token, observeListing, observeAttributes);
            return;
        }
        var actual = await ReadRemoteRemovalAttributesAsync(path, expected.Kind, expected, token, observeListing, observeAttributes);
        if (contentVerified && actual is { Kind: TransferKind.File })
            actual = actual with { Size = actual.Size ?? expected.Size, Modified = actual.Modified ?? expected.Modified };
        if (!TransferAttributes.SameOverwriteTarget(expected, actual))
            throw new SftpException(SftpFailure.SourceChanged)
            { ObservedPathChange = TransferSnapshot.ObservePathChange(expected, actual) };
        await client.RemoveAsync(path.Remote!, directory: false, token);
    }

    private async Task<TransferAttributes?> ReadRemoteRemovalAttributesAsync(TransferPath path, TransferKind kind,
        TransferAttributes? expected, CancellationToken token, Action<TransferPath, TransferItem[]>? observeListing,
        Action<TransferAttributes>? observeAttributes)
    {
        await RequireRemoteDirectoryAsync(Parent(path), token, observeListing: observeListing);
        TransferAttributes? current = await client.StatAsync(path.Remote!, token);
        if (current is null) return null;
        observeAttributes?.Invoke(current);
        bool requireKind = current.Kind == TransferKind.Unknown;
        if (!requireKind && (current.Kind != kind || expected is null ||
            !(kind != TransferKind.Directory && current.Size is null && expected.Size.HasValue ||
              current.Modified is null && expected.Modified.HasValue))) return current;

        TransferAttributes? listed = await TransferSnapshot.TryReadRemoteListingAsync(this, path, kind, token,
            observeListing is null ? null : ListAsync, requireKind);
        if (listed is null) return current;
        current = TransferSnapshot.MergeAttributes(current, listed);
        if (await client.StatAsync(path.Remote!, token) is not { } latest)
            throw SftpException.PathMissing();
        observeAttributes?.Invoke(latest);
        return TransferSnapshot.MergeFinalRemovalAttributes(latest, current, listed.Kind, kind);

        Task<TransferItem[]> ListAsync(TransferPath parent, CancellationToken listToken)
            => TransferSnapshot.ReadObservedListingAsync(this, parent, listToken, observeListing!, pathEvidenceOnly: true);
    }

    public Task<StagedCopy> StageAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
        Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence? size = null)
        => StageAsync(source, temporary, snapshot, progress, creation, token, size, observeSourceListing: null,
            observeDestinationListing: null);

    public async Task<StagedCopy> StageAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
        Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence? size,
        Action<TransferPath, TransferItem[]>? observeSourceListing, Action<TransferPath, TransferItem[]>? observeDestinationListing)
    {
        token.ThrowIfCancellationRequested();
        size ??= new(snapshot.Size);
        if ((source.Local is null) == (temporary.Local is null))
            return await StageSameSideAsync(source, temporary, snapshot, progress, creation, token, size, observeSourceListing,
                observeDestinationListing);
        // The provider owns its block and stream workspace until local I/O
        // and stream disposal actually return, including after channel close.
        using var storage = SftpClient.ReserveProviderStorage(2 * SftpClient.BlockSize);
        bool metadataWarning = false;
        DateTimeOffset? appliedModified = null;
        long bytes;
        byte[]? handle = null;
        FileStream? stream = null;
        try
        {
            if (source.Local is not null)
            {
                stream = await OpenTransferSourceAsync(() => OpenLocalAsync(source, FileMode.Open, token));
                if (snapshot.LocalIdentity is not null &&
                    !TransferAttributes.SameOverwriteTarget(snapshot, TransferWindowsPath.ReadAttributesFrom(stream.SafeFileHandle)))
                    throw SftpException.PathChanged();
                long expectedSize = stream.Length;
                size.Observe(expectedSize);
                await RequireRemoteStageDirectoryAsync(Parent(temporary), token, observeDestinationListing ?? observeSourceListing,
                    observeDestinationListing is null ? null : SftpFailure.DestinationChanged);
                if (snapshot.Size is null) progress(0, expectedSize);
                handle = await OpenRemoteStageAsync(temporary, creation, token);
                byte[] buffer = new byte[SftpClient.BlockSize];
                long offset = 0;
                while (true)
                {
                    int count = await LocalStreamAsync(inner => stream.ReadAsync(buffer, inner).AsTask(), token);
                    if (count == 0) break;
                    long next = NextOffset(offset, count, expectedSize);
                    await WriteRemoteStageAsync(temporary, handle, offset, buffer.AsMemory(0, count), token);
                    offset = next;
                    progress(offset, expectedSize);
                }
                if (offset != expectedSize) throw SftpException.PathChanged();
                bytes = offset;
                await RecheckAsync(source, snapshot, offset, token);
                if (snapshot.Modified is { } modified)
                {
                    appliedModified = modified;
                    // SFTP v3 has a single flag for both timestamps. Disclose only the source modification time.
                    try { await client.SetTimeAsync(handle, modified, accessed: null, token); }
                    catch (Exception error) when (error is IOException or OverflowException) { metadataWarning = true; }
                }
                byte[] completed = handle;
                handle = null;
                await client.CloseAsync(completed, CancellationToken.None);
            }
            else
            {
                await RequireRemoteDirectoryAsync(Parent(source), token, observeListing: observeSourceListing);
                handle = await OpenTransferSourceAsync(() => client.OpenAsync(source.Remote!, write: false, token));
                TransferAttributes opened = await InspectRemoteReadAsync(handle, snapshot, size, progress, token);
                stream = await OpenLocalAsync(temporary, FileMode.CreateNew, token);
                temporary.DownloadStage = true;
                creation(StageCreation.Confirmed);
                await LocalStreamAsync(inner => Task.Run(() =>
                {
                    using var directory = OpenDirectory(Parent(temporary));
                    TransferWindowsPath.MarkDownload(temporary.Local!, stream);
                    return true;
                }, inner), token);
                bytes = await ReadRemoteAsync(source, handle, snapshot, opened, (_, data) =>
                    LocalStreamAsync(async inner =>
                    {
                        if (beforeLocalWrite is not null) await beforeLocalWrite(data);
                        await stream.WriteAsync(data, inner);
                        return true;
                    }, token), size, progress, token);
                await LocalStreamAsync(async inner => { await stream.FlushAsync(inner); return true; }, token);
                if ((size.Modified ?? snapshot.Modified) is { } modified)
                {
                    appliedModified = modified;
                    try { await LocalStreamAsync(inner => Task.Run(() =>
                    {
                        File.SetLastWriteTimeUtc(stream.SafeFileHandle, modified.UtcDateTime);
                        return true;
                    }, inner), token); }
                    catch (Exception error) when (error is IOException or UnauthorizedAccessException or ArgumentOutOfRangeException)
                    { metadataWarning = true; }
                }
            }
            return new(metadataWarning, bytes, appliedModified);
        }
        finally
        {
            if (stream is not null) await stream.DisposeAsync();
            if (handle is not null) await client.TryCloseAsync(handle);
        }
    }

    private async Task<StagedCopy> StageSameSideAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
        Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence size,
        Action<TransferPath, TransferItem[]>? observeSourceListing, Action<TransferPath, TransferItem[]>? observeDestinationListing)
    {
        using var storage = SftpClient.ReserveProviderStorage(2 * SftpClient.BlockSize);
        if (source.Local is { } local)
        {
            await using var input = await OpenTransferSourceAsync(() => OpenLocalAsync(source, FileMode.Open, token));
            if (!TransferAttributes.SameOverwriteTarget(snapshot, TransferWindowsPath.ReadAttributesFrom(input.SafeFileHandle)))
                throw SftpException.PathChanged();
            await using var output = await OpenLocalAsync(temporary, FileMode.CreateNew, token);
            creation(StageCreation.Confirmed);
            var block = new byte[SftpClient.BlockSize];
            long offset = 0;
            while (true)
            {
                int count = await LocalStreamAsync(inner => input.ReadAsync(block, inner).AsTask(), token);
                if (count == 0) break;
                offset = NextOffset(offset, count, snapshot.Size);
                await LocalStreamAsync(async inner =>
                {
                    await output.WriteAsync(block.AsMemory(0, count), inner);
                    return true;
                }, token);
                progress(offset, snapshot.Size);
            }
            await RecheckAsync(source, snapshot, offset, token);
            await LocalStreamAsync(async inner => { await output.FlushAsync(inner); return true; }, token);
            bool warning = await LocalStreamAsync(inner => Task.Run(() =>
            {
                using var directory = OpenDirectory(Parent(temporary));
                TransferWindowsPath.CopyLocalZone(local, input, temporary.Local!, output);
                if (snapshot.Modified is not { } modified) return false;
                try { File.SetLastWriteTimeUtc(output.SafeFileHandle, modified.UtcDateTime); return false; }
                catch (Exception error) when (error is IOException or UnauthorizedAccessException or ArgumentOutOfRangeException)
                { return true; }
            }, inner), token);
            return new(warning, offset, snapshot.Modified);
        }

        await RequireRemoteStageDirectoryAsync(Parent(source), token, observeSourceListing,
            observeDestinationListing is null ? null : SftpFailure.SourceChanged);
        await RequireRemoteStageDirectoryAsync(Parent(temporary), token, observeDestinationListing ?? observeSourceListing,
            observeDestinationListing is null ? null : SftpFailure.DestinationChanged);
        byte[] reader = await OpenTransferSourceAsync(() => client.OpenAsync(source.Remote!, write: false, token));
        byte[]? writer = null;
        try
        {
            TransferAttributes opened = await InspectRemoteReadAsync(reader, snapshot, size, progress, token);
            writer = await OpenRemoteStageAsync(temporary, creation, token);
            long bytes = await ReadRemoteAsync(source, reader, snapshot, opened,
                (offset, block) => WriteRemoteStageAsync(temporary, writer, offset, block, token), size, progress, token);
            bool warning = false;
            DateTimeOffset? appliedModified = size.Modified ?? snapshot.Modified;
            if (appliedModified is { } modified)
            {
                try { await client.SetTimeAsync(writer, modified, accessed: null, token); }
                catch (Exception error) when (error is IOException or OverflowException) { warning = true; }
            }
            byte[] completed = writer;
            writer = null;
            await client.CloseAsync(completed, CancellationToken.None);
            return new(warning, bytes, appliedModified);
        }
        finally
        {
            if (writer is not null) await client.TryCloseAsync(writer);
            await client.TryCloseAsync(reader);
        }
    }

    public Task<bool> TrySetStagedTimeAsync(TransferPath temporary, TransferAttributes staged, DateTimeOffset modified,
        Action<TransferAttributes> observeRemote, CancellationToken token)
        => TrySetStagedTimeAsync(temporary, staged, modified, observeRemote, token, observeListing: null);

    public async Task<bool> TrySetStagedTimeAsync(TransferPath temporary, TransferAttributes staged, DateTimeOffset modified,
        Action<TransferAttributes> observeRemote, CancellationToken token, Action<TransferPath, TransferItem[]>? observeListing)
    {
        if (temporary.Local is { } local)
        {
            return await LocalAsync(() =>
            {
                using var directory = OpenPublicationDirectory(Parent(temporary));
                if (temporary.StagedIdentity is not { } identity) throw new SftpException(SftpFailure.SourceChanged);
                try { TransferWindowsPath.SetStagedTime(local, identity, staged, modified); return true; }
                catch (Exception error) when (error is not SftpException &&
                    error is (IOException or UnauthorizedAccessException or ArgumentOutOfRangeException) &&
                    !TransferBatch.FileDisappearedOrChanged(error)) { return false; }
            }, token);
        }

        await RequireRemoteDirectoryAsync(Parent(temporary), token, observeListing: observeListing);
        TransferAttributes current = await ReadStageAttributesAsync();
        CheckRemoteSource(staged, current, temporary);
        observeRemote(current);
        current = await TransferSnapshot.RequirePathKindAsync(this, temporary, current, TransferKind.File, token, ListForTimeAsync);
        CheckRemoteSource(staged, current, temporary);
        observeRemote(current);
        byte[] handle;
        try { handle = await client.OpenAsync(temporary.Remote!, write: false, token); }
        catch (SftpException error) when (error.Failure == SftpFailure.Missing)
        { throw SftpException.PathChangeAt(temporary, PathChange.Missing, SftpFailure.TemporaryMissing); }
        catch (SftpException error) when (IsMetadataRefusal(error)) { return false; }
        bool applied;
        try
        {
            try
            {
                TransferAttributes opened = await client.GetAttributesAsync(handle, token);
                CheckRemoteSource(current, opened, temporary);
                CheckRemoteSource(staged, opened, temporary);
                TransferAttributes verified = TransferSnapshot.MergeAttributes(current, opened);
                observeRemote(verified);
                TransferAttributes latest = await ReadStageAttributesAsync();
                latest = await TransferSnapshot.RequirePathKindAsync(this, temporary, latest, TransferKind.File, token, ListForTimeAsync);
                if (verified.Modified is null && latest.Modified is null)
                {
                    latest = TransferSnapshot.WithListedAttributes(temporary, latest,
                        await TransferSnapshot.TryReadRemoteFileListingAsync(this, temporary, token, ListForTimeAsync));
                }
                CheckRemoteSource(staged, latest, temporary);
                CheckRemoteSource(verified, latest, temporary);
                observeRemote(latest);
                applied = verified.Modified is not null || latest.Modified is not null;
                if (applied) await client.SetTimeAsync(handle, modified, accessed: null, token);
            }
            catch (SftpException error) when (IsMetadataRefusal(error)) { applied = false; }
            catch (OverflowException) { applied = false; }
        }
        catch
        {
            await client.TryCloseAsync(handle);
            throw;
        }
        await client.CloseAsync(handle, CancellationToken.None);
        return applied;

        async Task<TransferAttributes> ReadStageAttributesAsync()
        {
            TransferAttributes attributes = await StatAsync(temporary, token)
                ?? throw SftpException.PathChangeAt(temporary, PathChange.Missing, SftpFailure.TemporaryMissing);
            if (attributes.Kind is not (TransferKind.File or TransferKind.Unknown))
                throw SftpException.PathChangeAt(temporary, PathChange.Replaced, SftpFailure.TemporaryChanged);
            return attributes;
        }

        Task<TransferItem[]> ListForTimeAsync(TransferPath parent, CancellationToken listToken) => observeListing is null
            ? ListPathEvidenceAsync(parent, listToken)
            : TransferSnapshot.ReadObservedListingAsync(this, parent, listToken, observeListing, pathEvidenceOnly: true);

        static bool IsMetadataRefusal(SftpException error) =>
            error.Failure is SftpFailure.Permission or SftpFailure.Unsupported or SftpFailure.ServerError;
    }

    public Task<TransferAttributes?> ReadRemoteHandleAttributesAsync(TransferPath path, CancellationToken token,
        Action<TransferAttributes>? observe = null)
        => ReadRemoteHandleAttributesAsync(path, token, observe, observeListing: null);

    public async Task<TransferAttributes?> ReadRemoteHandleAttributesAsync(TransferPath path, CancellationToken token,
        Action<TransferAttributes>? observe, Action<TransferPath, TransferItem[]>? observeListing)
    {
        await RequireRemoteDirectoryAsync(Parent(path), token, observeListing: observeListing);
        byte[] handle;
        try { handle = await OpenRemoteReadPathAsync(path, token); }
        catch (SftpException error) when (CannotReadAttributes(error)) { return null; }
        TransferAttributes? attributes;
        try
        {
            try { attributes = await client.GetAttributesAsync(handle, token); }
            catch (SftpException error) when (CannotReadAttributes(error)) { attributes = null; }
            // Publish the observation even if closing this handle later fails.
            if (attributes is not null) observe?.Invoke(attributes);
        }
        catch
        {
            await client.TryCloseAsync(handle);
            throw;
        }
        await client.CloseAsync(handle, CancellationToken.None);
        return attributes;

        static bool CannotReadAttributes(SftpException error) =>
            error.Failure is SftpFailure.Permission or SftpFailure.Unsupported or SftpFailure.ServerError;
    }

    private async Task WriteRemoteStageAsync(TransferPath temporary, byte[] handle, long offset, ReadOnlyMemory<byte> block,
        CancellationToken token)
    {
        temporary.StagedWriteLimit = offset + block.Length;
        await client.WriteAsync(handle, offset, block, token);
        temporary.StagedWrittenBytes = offset + block.Length;
    }

    public Task<byte[]> FingerprintAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        TransferReadEvidence? size = null)
        => FingerprintAsync(path, expected, token, size, observeListing: null);

    public async Task<byte[]> FingerprintAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        TransferReadEvidence? size, Action<TransferPath, TransferItem[]>? observeListing)
    {
        using var storage = SftpClient.ReserveProviderStorage(SftpClient.BlockSize);
        using var digest = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
        long offset = 0;
        if (path.Local is not null)
        {
            await using var stream = await OpenLocalAsync(path, FileMode.Open, token);
            TransferAttributes opened = TransferWindowsPath.ReadAttributesFrom(stream.SafeFileHandle);
            if (!TransferAttributes.SameOverwriteTarget(expected, opened))
                throw new SftpException(SftpFailure.SourceChanged)
                { ObservedPathChange = TransferSnapshot.ObservePathChange(expected, opened) };
            var buffer = new byte[SftpClient.BlockSize];
            int count;
            while ((count = await LocalStreamAsync(inner => stream.ReadAsync(buffer, inner).AsTask(), token)) != 0)
            {
                offset = NextOffset(offset, count, expected.Size);
                digest.AppendData(buffer, 0, count);
            }
            await RecheckAsync(path, expected, offset, token);
        }
        else
        {
            size ??= new(expected.Size);
            await RequireRemoteDirectoryAsync(Parent(path), token, observeListing: observeListing);
            byte[] handle = await OpenRemoteReadPathAsync(path, token);
            try
            {
                TransferAttributes opened = await InspectRemoteReadAsync(handle, expected, size, null, token);
                long bytes = await ReadRemoteAsync(path, handle, expected, opened, (_, block) =>
                {
                    digest.AppendData(block);
                    return Task.CompletedTask;
                }, size, null, token);
                size.Complete(bytes);
            }
            finally { await client.TryCloseAsync(handle); }
        }
        return digest.GetHashAndReset();
    }

    private async Task<byte[]> OpenRemoteReadPathAsync(TransferPath path, CancellationToken token)
    {
        try { return await client.OpenAsync(path.Remote!, write: false, token); }
        catch (SftpException error) when (error.Failure == SftpFailure.Missing)
        {
            // Only OPEN addresses the path. Later handle errors do not prove the path went away.
            throw SftpException.PathChangeAt(path, PathChange.Missing, SftpFailure.Missing);
        }
    }

    private async Task<byte[]> OpenRemoteStageAsync(TransferPath temporary, Action<StageCreation> creation, CancellationToken token)
    {
        byte[] handle;
        try { handle = await client.OpenAsync(temporary.Remote!, write: true, token); }
        catch (SftpException error) when (error.Failure == SftpFailure.UnknownOutcome)
        {
            creation(StageCreation.Unconfirmed);
            throw;
        }
        creation(StageCreation.Confirmed);
        temporary.StagedWriteLimit = 0;
        return handle;
    }

    private static async Task<T> OpenTransferSourceAsync<T>(Func<Task<T>> open)
    {
        try { return await open(); }
        catch (Exception error) when (TransferBatch.IsKnownPathChange(error))
        {
            throw new SftpException(error is SftpException sftp ? sftp.Failure : SftpFailure.Missing, error)
            { ObservedPathChange = TransferBatch.GetPathChange(error), ObservedPath = (error as SftpException)?.ObservedPath };
        }
    }

    private static void CheckRemoteSource(TransferAttributes expected, TransferAttributes observed, TransferPath? temporary = null)
    {
        if (TransferAttributes.Changed(expected, observed))
            throw temporary is null ? SftpException.PathChanged()
                : SftpException.PathChangeAt(temporary, PathChange.Changed, SftpFailure.TemporaryChanged);
    }

    private async Task<TransferAttributes> InspectRemoteReadAsync(byte[] handle, TransferAttributes expected,
        TransferReadEvidence size, Action<long, long?>? progress, CancellationToken token)
    {
        TransferAttributes opened = await client.GetAttributesAsync(handle, token);
        long? previousSize = size.Observed;
        size.Observe(opened.Size);
        size.ObserveModified(opened.Modified);
        CheckRemoteSource(expected, opened);
        if (previousSize != size.Observed) progress?.Invoke(0, size.Observed);
        return opened;
    }

    private async Task<long> ReadRemoteAsync(TransferPath path, byte[] handle, TransferAttributes expected, TransferAttributes opened,
        Func<long, byte[], Task> consume, TransferReadEvidence size, Action<long, long?>? progress, CancellationToken token)
    {
        long offset = 0;
        while (await client.ReadAndConsumeAsync(handle, offset, SftpClient.BlockSize, ConsumeAsync, token)) { }

        async Task ConsumeAsync(byte[] block)
        {
            long next = NextOffset(offset, block.Length, size.ReadLimit, path);
            await consume(offset, block);
            offset = next;
            progress?.Invoke(offset, size.Observed);
        }
        if (size.ReadLimit is { } expectedLength && offset != expectedLength)
            throw SftpException.PathChangeAt(path, PathChange.Changed);
        TransferAttributes completed = await client.GetAttributesAsync(handle, token);
        Reconcile(completed);
        TransferAttributes final = await StatAsync(path, token) ?? throw SftpException.PathChangeAt(path, PathChange.Missing);
        Reconcile(final);
        CheckRemoteSource(completed, final);
        if (size.Value is { } total && total != offset) throw SftpException.PathChangeAt(path, PathChange.Changed);
        return offset;

        void Reconcile(TransferAttributes observed)
        {
            long? previousSize = size.Observed;
            size.Observe(observed.Size);
            size.ObserveModified(observed.Modified);
            CheckRemoteSource(expected, observed);
            CheckRemoteSource(opened, observed);
            if (size.Observed is { } total && total != offset) throw SftpException.PathChangeAt(path, PathChange.Changed);
            if (previousSize != size.Observed) progress?.Invoke(offset, size.Observed);
        }
    }

    public async Task RecheckAsync(TransferPath source, TransferAttributes expected, long? length, CancellationToken token,
        TransferReadEvidence? size = null)
    {
        TransferAttributes? actual = await StatAsync(source, token);
        size?.Observe(actual?.Size);
        size?.ObserveModified(actual?.Modified);
        if (actual is null) throw SftpException.PathMissing();
        TransferSnapshot.ThrowIfPathChanged(expected, actual);
        if (length.HasValue && (size?.Value ?? expected.Size ?? actual.Size) is { } total && length != total)
            throw SftpException.PathChanged();
        if (TransferAttributes.Changed(expected, actual))
            throw new SftpException(SftpFailure.SourceChanged);
    }

    internal static long NextOffset(long offset, int count, long? expectedSize, TransferPath? path = null)
    {
        if (offset > (expectedSize ?? long.MaxValue) - count)
            throw new SftpException(SftpFailure.SourceChanged)
            { ObservedPathChange = expectedSize.HasValue ? PathChange.Changed : PathChange.None, ObservedPath = path };
        return offset + count;
    }

    private async Task RequireRemoteStageDirectoryAsync(TransferPath directory, CancellationToken token,
        Action<TransferPath, TransferItem[]>? observeListing, SftpFailure? directoryFailure)
    {
        try { await RequireRemoteDirectoryAsync(directory, token, observeListing: observeListing); }
        catch (SftpException error) when (directoryFailure is { } reason && error.Failure != reason &&
            error is { Failure: SftpFailure.InvalidName or SftpFailure.Missing or SftpFailure.SourceChanged,
                ObservedPath: { Remote: { } ancestor } changed, ObservedPathChange: PathChange.Missing or PathChange.Replaced } &&
            TransferPath.IsRemotePathOrDescendant(directory.Remote!, ancestor))
        {
            throw SftpException.PathChangeAt(changed, error.ObservedPathChange, reason);
        }
    }

    private async Task RequireRemoteDirectoryAsync(TransferPath directory, CancellationToken token, int fallbackDepth = 0,
        Action<TransferPath, TransferItem[]>? observeListing = null, Action<TransferAttributes>? observeDirectoryAttributes = null)
    {
        var chain = new Stack<TransferPath>();
        for (TransferPath? current = directory; current is not null; current = current.ParentPath) chain.Push(current);
        TransferPath? verified = null;
        while (chain.TryPop(out TransferPath? current))
        {
            TransferAttributes? attributes = await client.StatAsync(current.Remote!, token);
            if (attributes is { Kind: TransferKind.Unknown })
            {
                TransferPath parent = Parent(current);
                if (parent.Remote is not { Length: > 0 } || parent.SamePath(current))
                    throw new SftpException(SftpFailure.InvalidName);
                if (verified is null || !verified.SamePath(parent))
                {
                    if (fallbackDepth >= 128) throw new SftpException(SftpFailure.Capacity);
                    await RequireRemoteDirectoryAsync(parent, token, fallbackDepth + 1, observeListing);
                }
                attributes = await TransferSnapshot.RequirePathKindAsync(this, current, attributes, TransferKind.Directory, token,
                    ListAndObserveAsync);
            }
            if (attributes?.Kind != TransferKind.Directory)
            {
                if (attributes is null) throw SftpException.PathChangeAt(current, PathChange.Missing, SftpFailure.InvalidName);
                if (attributes.Kind != TransferKind.Unknown)
                    throw SftpException.PathChangeAt(current, PathChange.Replaced, SftpFailure.InvalidName);
                throw new SftpException(SftpFailure.InvalidName);
            }
            if (observeDirectoryAttributes is not null && current.SamePath(directory))
                observeDirectoryAttributes(attributes);
            verified = current;
        }

        async Task<TransferItem[]> ListAndObserveAsync(TransferPath parent, CancellationToken listToken)
        {
            TransferItem[] rows = await ListCheckedRemoteDirectoryAsync(parent, listToken, skipUnaddressablePaths: true);
            observeListing?.Invoke(parent, rows);
            return rows;
        }
    }

    private static TransferKind Kind(FileAttributes attributes) => attributes.HasFlag(FileAttributes.ReparsePoint)
        ? TransferKind.Link : attributes.HasFlag(FileAttributes.Directory) ? TransferKind.Directory : TransferKind.File;

    private static TransferAttributes? LocalStat(string path)
    {
        FileAttributes attributes;
        try { attributes = File.GetAttributes(path); }
        catch (Exception error) when (error is FileNotFoundException or DirectoryNotFoundException) { return null; }
        TransferKind kind = Kind(attributes);
        if (kind == TransferKind.Link) return new(kind, null, null);
        FileSystemInfo info = kind == TransferKind.Directory ? new DirectoryInfo(path) : new FileInfo(path);
        return new(kind, info is FileInfo file ? file.Length : null, info.LastWriteTimeUtc);
    }

    private static bool RequireDirectory(string path)
    {
        using var directory = new TransferWindowsPath(path);
        return true;
    }

    private TransferWindowsPath OpenDirectory(TransferPath directory)
    {
        var opened = new TransferWindowsPath(directory.Local!);
        try
        {
            directory.LocalObservationKey ??= opened.ObservationKey;
            for (TransferPath? current = directory; current is not null; current = current.ParentPath)
            {
                if (current.DirectoryIdentity is not { } expected) continue;
                using var ancestor = current == directory ? null : new TransferWindowsPath(current.Local!);
                current.LocalObservationKey ??= (ancestor ?? opened).ObservationKey;
                if ((ancestor ?? opened).Identity != expected) throw SftpException.PathChangeAt(current, PathChange.Replaced);
            }
            return opened;
        }
        catch { opened.Dispose(); throw; }
    }

    private TransferWindowsPath OpenPublicationDirectory(TransferPath directory)
    {
        try { return OpenDirectory(directory); }
        catch (Exception error) when (TransferBatch.GetPathChange(error) is PathChange.Missing or PathChange.Replaced)
        {
            throw new SftpException(SftpFailure.DestinationChanged, error)
            {
                ObservedPath = (error as SftpException)?.ObservedPath ?? directory,
                ObservedPathChange = TransferBatch.GetPathChange(error),
            };
        }
    }

    private async Task<FileStream> OpenLocalAsync(TransferPath path, FileMode mode, CancellationToken token)
    {
        return await LocalAsync(() =>
        {
            TransferPath parent = Parent(path);
            using var directory = mode == FileMode.CreateNew ? OpenPublicationDirectory(parent) : OpenDirectory(parent);
            if (mode == FileMode.Open)
            {
                try { return TransferWindowsPath.OpenRead(path.Local!); }
                catch (Exception error) when (TransferBatch.IsLocalPathMissing(error))
                {
                    throw new SftpException(SftpFailure.Missing, error)
                    { ObservedPath = path, ObservedPathChange = PathChange.Missing };
                }
            }
            var stream = TransferWindowsPath.CreateDownload(path.Local!);
            try
            {
                path.StagedIdentity = FileObjectIdentity.Read(stream.SafeFileHandle);
                path.StagedLocalIdentity = TransferWindowsPath.ReadAttributesFrom(stream.SafeFileHandle).LocalIdentity;
                return stream;
            }
            catch { stream.Dispose(); throw; }
        }, token, discard: stream =>
        {
            stream.Dispose();
            if (path.StagedIdentity is { } identity)
            {
                using var directory = OpenDirectory(Parent(path));
                FileObjectIdentity.DeleteIfSame(path.Local!, identity);
            }
        });
    }

    private async Task<T> LocalStreamAsync<T>(Func<CancellationToken, Task<T>> call, CancellationToken token)
    {
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(wait);
        await LocalCalls.WaitAsync(deadline.Token);
        try { return await call(deadline.Token); }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { throw new SftpException(SftpFailure.Timeout); }
        finally { LocalCalls.Release(); }
    }

    private async Task<T> LocalAsync<T>(Func<T> call, CancellationToken token, bool mutation = false, Action<T>? discard = null)
    {
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(wait);
        CancellationToken bounded = deadline.Token;
        int issued = 0;
        Task<T> operation = Task.Run(async () =>
        {
            if (mutation) await LocalCommit.WaitAsync(bounded);
            try
            {
                await LocalCalls.WaitAsync(bounded);
                try
                {
                    Interlocked.Exchange(ref issued, 1);
                    bounded.ThrowIfCancellationRequested();
                    return call();
                }
                finally { LocalCalls.Release(); }
            }
            finally { if (mutation) LocalCommit.Release(); }
        });
        try { return await operation.WaitAsync(deadline.Token); }
        catch (OperationCanceledException) when (!operation.IsCompletedSuccessfully)
        {
            Task cleanup = ObserveAsync(operation, discard);
            ownership?.Track(cleanup);
            if (mutation && Volatile.Read(ref issued) != 0 && !operation.IsCanceled)
                throw new SftpException(SftpFailure.UnknownOutcome);
            if (!token.IsCancellationRequested) throw new SftpException(SftpFailure.Timeout);
            throw;
        }
    }

    private static async Task ObserveAsync<T>(Task<T> operation, Action<T>? discard)
    {
        try { T value = await operation; discard?.Invoke(value); }
        catch (Exception) { }
    }
}
