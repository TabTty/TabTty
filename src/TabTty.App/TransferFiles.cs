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

    public async Task<TransferPath> ResolveDirectoryAsync(TransferPath path, CancellationToken token)
    {
        if (path.Remote is not { } remote) return path;
        await RequireRemoteDirectoryAsync(path, token);
        return new TransferPath(await client.ResolveAsync(remote, token));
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

    public async Task<TransferItem[]> ListAsync(TransferPath path, CancellationToken token)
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
                    bytes += 2L * (entry.Length + name.Length + label.Length) + 256;
                    if (items.Count == SftpClient.MaxEntries || bytes > 16 * 1024 * 1024)
                        throw new SftpException(SftpFailure.Capacity);
                    if (LocalStat(entry) is { } attributes)
                        items.Add(new TransferItem(new TransferPath(entry) { ParentPath = path }, name, label, attributes));
                }
                return items.ToArray();
            }, token);
        await RequireRemoteDirectoryAsync(path, token);
        SftpEntry[] entries = await client.ListAsync(path.Remote!, token);
        var rows = new TransferItem[entries.Length];
        long rowBytes = 0;
        for (int index = 0; index < entries.Length; index++)
        {
            token.ThrowIfCancellationRequested();
            var entry = entries[index];
            var child = new TransferPath(SftpClient.Child(path.Remote!, entry.Name)) { ParentPath = path };
            string? name = null;
            string label;
            try { name = client.DecodeName(entry.Name); label = PermissionDisplay.Literal(name); }
            catch (SftpException error) when (error.Failure == SftpFailure.InvalidName)
            {
                label = SftpClient.DisplayBytes(entry.Name);
            }
            rowBytes += child.Remote!.Length + 2L * ((name?.Length ?? 0) + label.Length) + 256;
            if (rowBytes > 16 * 1024 * 1024) throw new SftpException(SftpFailure.Capacity);
            rows[index] = new TransferItem(child, name, label, entry.Attributes);
        }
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
            return TransferWindowsPath.Stat(local);
        }, token) : client.StatAsync(path.Remote!, token);

    public Task<bool> IsCaseSensitiveAsync(TransferPath directory, CancellationToken token) => directory.Local is { } local
        ? LocalAsync(() =>
        {
            if (!Directory.Exists(local)) return false;
            using var handle = OpenDirectory(directory);
            return handle.IsCaseSensitive;
        }, token) : Task.FromResult(false);

    public async Task CreateAsync(TransferPath path, CancellationToken token)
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
            await RequireRemoteDirectoryAsync(Parent(path), token);
            await client.CreateDirectoryAsync(path.Remote!, token);
        }
    }

    public async Task RenameAsync(TransferPath source, TransferPath target, bool replace, CancellationToken token)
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
            await RequireRemoteDirectoryAsync(sourceParent, token);
            if (!sourceParent.Remote.AsSpan().SequenceEqual(targetParent.Remote))
                await RequireRemoteDirectoryAsync(targetParent, token);
            await client.RenameAsync(source.Remote!, target.Remote!, replace, token);
        }
    }

    public Task<bool> TryCommitLocalAsync(TransferPath source, TransferPath target, TransferAttributes? approved,
        CancellationToken token) => LocalAsync(() =>
    {
        using var directory = OpenDirectory(Parent(target));
        if (source.StagedIdentity is not { } identity) throw new SftpException(SftpFailure.SourceChanged);
        using var marker = source.DownloadStage ? TransferWindowsPath.OpenVerifiedDownloadMark(source.Local!, identity) : null;
        if (!TransferAttributes.SameOverwriteTarget(approved, TransferWindowsPath.Stat(target.Local!))) return false;
        if (approved is { LocalIdentity: null }) throw new SftpException(SftpFailure.CannotReplace);
        if (!FileObjectIdentity.MoveIfSame(source.Local!, identity, target.Local!, approved is not null))
            throw new SftpException(SftpFailure.SourceChanged);
        return true;
    }, token, mutation: true);

    public async Task DeleteAsync(TransferPath path, TransferKind kind, CancellationToken token)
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
        else
        {
            await RequireRemoteDirectoryAsync(Parent(path), token);
            if ((await client.StatAsync(path.Remote!, token))?.Kind != kind)
                throw new SftpException(SftpFailure.SourceChanged);
            await client.RemoveAsync(path.Remote!, kind == TransferKind.Directory, token);
        }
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
        await RequireRemoteDirectoryAsync(Parent(path), token);
        TransferAttributes? actual = await client.StatAsync(path.Remote!, token);
        if (actual is null) return;
        if (!expected.Matches(actual)) throw new SftpException(SftpFailure.SourceChanged);
        await client.RemoveAsync(path.Remote!, directory: false, token);
    }

    public async Task DeleteMovedSourceAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        bool contentVerified = false)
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
        await RequireRemoteDirectoryAsync(Parent(path), token);
        var actual = await client.StatAsync(path.Remote!, token);
        bool directoryEntry = expected.Kind == TransferKind.Directory;
        if (!directoryEntry && actual is { Kind: TransferKind.File } &&
            (actual.Size is null && expected.Size.HasValue || actual.Modified is null && expected.Modified.HasValue))
        {
            TransferAttributes? listed = await TransferSnapshot.TryReadRemoteFileListingAsync(this, path, token);
            actual = TransferSnapshot.WithListedAttributes(path, actual, listed);
            if (contentVerified)
                actual = actual with { Size = actual.Size ?? expected.Size, Modified = actual.Modified ?? expected.Modified };
        }
        if (directoryEntry ? actual?.Kind != TransferKind.Directory : !TransferAttributes.SameOverwriteTarget(expected, actual))
            throw new SftpException(SftpFailure.SourceChanged);
        await client.RemoveAsync(path.Remote!, directoryEntry, token);
    }

    public async Task<StagedCopy> StageAsync(TransferPath source, TransferPath temporary, TransferAttributes snapshot,
        Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence? size = null)
    {
        token.ThrowIfCancellationRequested();
        size ??= new(snapshot.Size);
        if ((source.Local is null) == (temporary.Local is null))
            return await StageSameSideAsync(source, temporary, snapshot, progress, creation, token, size);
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
                stream = await OpenLocalAsync(source, FileMode.Open, token);
                if (snapshot.LocalIdentity is not null &&
                    !TransferAttributes.SameOverwriteTarget(snapshot, TransferWindowsPath.ReadAttributesFrom(stream.SafeFileHandle)))
                    throw new SftpException(SftpFailure.SourceChanged);
                long expectedSize = stream.Length;
                size.Observe(expectedSize);
                await RequireRemoteDirectoryAsync(Parent(temporary), token);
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
                if (offset != expectedSize) throw new SftpException(SftpFailure.SourceChanged);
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
                await RequireRemoteDirectoryAsync(Parent(source), token);
                handle = await client.OpenAsync(source.Remote!, write: false, token);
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
        Action<long, long?> progress, Action<StageCreation> creation, CancellationToken token, TransferReadEvidence size)
    {
        using var storage = SftpClient.ReserveProviderStorage(2 * SftpClient.BlockSize);
        if (source.Local is { } local)
        {
            await using var input = await OpenLocalAsync(source, FileMode.Open, token);
            if (!TransferAttributes.SameOverwriteTarget(snapshot, TransferWindowsPath.ReadAttributesFrom(input.SafeFileHandle)))
                throw new SftpException(SftpFailure.SourceChanged);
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

        await RequireRemoteDirectoryAsync(Parent(source), token);
        await RequireRemoteDirectoryAsync(Parent(temporary), token);
        byte[] reader = await client.OpenAsync(source.Remote!, write: false, token);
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

    public async Task<bool> TrySetStagedTimeAsync(TransferPath temporary, TransferAttributes? staged, DateTimeOffset modified,
        CancellationToken token)
    {
        if (temporary.Local is { } local)
        {
            return await LocalAsync(() =>
            {
                using var directory = OpenDirectory(Parent(temporary));
                if (temporary.StagedIdentity is not { } identity) throw new SftpException(SftpFailure.SourceChanged);
                try { TransferWindowsPath.SetStagedTime(local, identity, modified); return true; }
                catch (Exception error) when (error is not SftpException &&
                    error is IOException or UnauthorizedAccessException or ArgumentOutOfRangeException) { return false; }
            }, token);
        }

        await RequireRemoteDirectoryAsync(Parent(temporary), token);
        if (await StatAsync(temporary, token) is not { Kind: TransferKind.File } current ||
            staged is not null && Changed(staged, current))
            throw new SftpException(SftpFailure.SourceChanged);
        byte[] handle;
        try { handle = await client.OpenAsync(temporary.Remote!, write: false, token); }
        catch (SftpException error) when (IsMetadataRefusal(error)) { return false; }
        bool applied;
        try
        {
            try
            {
                TransferAttributes opened = await client.GetAttributesAsync(handle, token);
                CheckRemoteSource(current, opened);
                if (staged is not null) CheckRemoteSource(staged, opened);
                await client.SetTimeAsync(handle, modified, accessed: null, token);
                applied = true;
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

        static bool IsMetadataRefusal(SftpException error) =>
            error.Failure is SftpFailure.Permission or SftpFailure.Unsupported or SftpFailure.ServerError;
    }

    public async Task<TransferAttributes?> ReadStagedHandleAttributesAsync(TransferPath temporary, CancellationToken token)
    {
        await RequireRemoteDirectoryAsync(Parent(temporary), token);
        byte[] handle;
        try { handle = await client.OpenAsync(temporary.Remote!, write: false, token); }
        catch (SftpException error) when (error.Failure is SftpFailure.Permission or SftpFailure.Unsupported) { return null; }
        TransferAttributes? attributes;
        try { attributes = await client.GetAttributesAsync(handle, token); }
        catch (SftpException error) when (error.Failure is SftpFailure.Permission or SftpFailure.Unsupported) { attributes = null; }
        catch
        {
            await client.TryCloseAsync(handle);
            throw;
        }
        await client.CloseAsync(handle, CancellationToken.None);
        return attributes;
    }

    private async Task WriteRemoteStageAsync(TransferPath temporary, byte[] handle, long offset, ReadOnlyMemory<byte> block,
        CancellationToken token)
    {
        temporary.StagedWriteLimit = offset + block.Length;
        await client.WriteAsync(handle, offset, block, token);
        temporary.StagedWrittenBytes = offset + block.Length;
    }

    public async Task<byte[]> FingerprintAsync(TransferPath path, TransferAttributes expected, CancellationToken token,
        TransferReadEvidence? size = null)
    {
        using var storage = SftpClient.ReserveProviderStorage(SftpClient.BlockSize);
        using var digest = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
        long offset = 0;
        if (path.Local is not null)
        {
            await using var stream = await OpenLocalAsync(path, FileMode.Open, token);
            if (!TransferAttributes.SameOverwriteTarget(expected, TransferWindowsPath.ReadAttributesFrom(stream.SafeFileHandle)))
                throw new SftpException(SftpFailure.SourceChanged);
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
            await RequireRemoteDirectoryAsync(Parent(path), token);
            byte[] handle = await client.OpenAsync(path.Remote!, write: false, token);
            try
            {
                TransferAttributes opened = await InspectRemoteReadAsync(handle, expected, size, null, token);
                await ReadRemoteAsync(path, handle, expected, opened, (_, block) =>
                {
                    digest.AppendData(block);
                    return Task.CompletedTask;
                }, size, null, token);
            }
            finally { await client.TryCloseAsync(handle); }
        }
        return digest.GetHashAndReset();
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

    private static void CheckRemoteSource(TransferAttributes expected, TransferAttributes observed)
    {
        if (Changed(expected, observed)) throw new SftpException(SftpFailure.SourceChanged);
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
        while (await client.ReadAsync(handle, offset, SftpClient.BlockSize, token) is { } block)
        {
            long next = NextOffset(offset, block.Length, size.ReadLimit);
            await consume(offset, block);
            offset = next;
            progress?.Invoke(offset, size.Observed);
        }
        TransferAttributes completed = await client.GetAttributesAsync(handle, token);
        Reconcile(completed);
        TransferAttributes final = await StatAsync(path, token) ?? throw new SftpException(SftpFailure.SourceChanged);
        Reconcile(final);
        CheckRemoteSource(completed, final);
        if (size.Value is { } total && total != offset) throw new SftpException(SftpFailure.SourceChanged);
        return offset;

        void Reconcile(TransferAttributes observed)
        {
            long? previousSize = size.Observed;
            size.Observe(observed.Size);
            size.ObserveModified(observed.Modified);
            CheckRemoteSource(expected, observed);
            CheckRemoteSource(opened, observed);
            if (size.Observed is { } total && total != offset) throw new SftpException(SftpFailure.SourceChanged);
            if (previousSize != size.Observed) progress?.Invoke(offset, size.Observed);
        }
    }

    public async Task RecheckAsync(TransferPath source, TransferAttributes expected, long? length, CancellationToken token,
        TransferReadEvidence? size = null)
    {
        TransferAttributes? actual = await StatAsync(source, token);
        size?.Observe(actual?.Size);
        size?.ObserveModified(actual?.Modified);
        if (actual is null || Changed(expected, actual) ||
            (length.HasValue && (size?.Value ?? expected.Size ?? actual.Size) is { } total && length != total))
            throw new SftpException(SftpFailure.SourceChanged);
    }

    internal static long NextOffset(long offset, int count, long? expectedSize)
    {
        if (offset > (expectedSize ?? long.MaxValue) - count) throw new SftpException(SftpFailure.SourceChanged);
        return offset + count;
    }

    public static bool Changed(TransferAttributes before, TransferAttributes after) =>
        (before.Kind != TransferKind.Unknown && after.Kind != TransferKind.Unknown && before.Kind != after.Kind) ||
        (before.Size.HasValue && after.Size.HasValue && before.Size != after.Size) ||
        (before.Modified.HasValue && after.Modified.HasValue && before.Modified != after.Modified) ||
        (before.LocalIdentity.HasValue && before.LocalIdentity != after.LocalIdentity);

    private async Task RequireRemoteDirectoryAsync(TransferPath directory, CancellationToken token)
    {
        var chain = new Stack<TransferPath>();
        for (TransferPath? current = directory; current is not null; current = current.ParentPath) chain.Push(current);
        while (chain.TryPop(out TransferPath? current))
        {
            if ((await client.StatAsync(current.Remote!, token))?.Kind != TransferKind.Directory)
                throw new SftpException(SftpFailure.InvalidName);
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
            for (TransferPath? current = directory; current is not null; current = current.ParentPath)
            {
                if (current.DirectoryIdentity is not { } expected) continue;
                using var ancestor = current == directory ? null : new TransferWindowsPath(current.Local!);
                if ((ancestor ?? opened).Identity != expected) throw new SftpException(SftpFailure.SourceChanged);
            }
            return opened;
        }
        catch { opened.Dispose(); throw; }
    }

    private async Task<FileStream> OpenLocalAsync(TransferPath path, FileMode mode, CancellationToken token)
    {
        return await LocalAsync(() =>
        {
            using var directory = OpenDirectory(Parent(path));
            if (mode == FileMode.Open) return TransferWindowsPath.OpenRead(path.Local!);
            var stream = TransferWindowsPath.CreateDownload(path.Local!);
            try
            {
                path.StagedIdentity = FileObjectIdentity.Read(stream.SafeFileHandle);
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
