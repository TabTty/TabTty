using System.Collections.Concurrent;
using System.Text;

namespace TabTty.Core;

public enum SftpFailure
{
    ChannelRefused, SubsystemRefused, Version, Disconnected, Capacity, Timeout,
    InvalidReply, Missing, Permission, Unsupported, ServerError, UnknownOutcome,
    InvalidName, CannotReplace, SourceChanged, DownloadOrigin, DownloadPermissions, DestinationChanged, TemporaryMissing, TemporaryChanged,
}

internal enum PathChange { None, Changed, Replaced, Missing }

public sealed class SftpException(SftpFailure failure, Exception? inner = null) : IOException(failure.ToString(), inner)
{
    public SftpFailure Failure { get; } = failure;
    internal PathChange ObservedPathChange { get; init; }
    internal TransferPath? ObservedPath { get; init; }

    internal static SftpException PathChangeAt(TransferPath path, PathChange change, SftpFailure failure = SftpFailure.SourceChanged) =>
        new(failure) { ObservedPathChange = change, ObservedPath = path };

    internal static SftpException PathChanged(SftpFailure failure = SftpFailure.SourceChanged, Exception? inner = null) =>
        new(failure, inner) { ObservedPathChange = PathChange.Changed };

    internal static SftpException PathMissing(SftpFailure failure = SftpFailure.SourceChanged, Exception? inner = null) =>
        new(failure, inner) { ObservedPathChange = PathChange.Missing };
}

public enum TransferKind { Unknown, File, Directory, Link, Other }
public sealed record TransferAttributes(TransferKind Kind, long? Size, DateTimeOffset? Modified, DateTimeOffset? Accessed = null)
{
    internal (ulong Volume, Guid File)? LocalIdentity { get; init; }
    internal TransferAttributes AfterRemovingChildren() => this with { Size = null, Modified = null };

    internal static bool Changed(TransferAttributes before, TransferAttributes after) =>
        (before.Kind != TransferKind.Unknown && after.Kind != TransferKind.Unknown && before.Kind != after.Kind) ||
        (before.Size.HasValue && after.Size.HasValue && before.Size != after.Size) ||
        (before.Modified.HasValue && after.Modified.HasValue && before.Modified != after.Modified) ||
        (before.LocalIdentity.HasValue && before.LocalIdentity != after.LocalIdentity);


    internal static bool SameOverwriteTarget(TransferAttributes? approved, TransferAttributes? current) =>
        approved?.Kind == current?.Kind && approved?.Size == current?.Size &&
        approved?.Modified == current?.Modified && approved?.LocalIdentity == current?.LocalIdentity;
}
public sealed record SftpEntry(byte[] Name, TransferAttributes Attributes);

public sealed class SftpClient : IDisposable
{
    private const int MaxPath = 32 * 1024;
    public const int BlockSize = 32 * 1024;
    public const int MaxEntries = 50_000;
    private readonly SshSessionWire.TransferChannel channel;
    private readonly NativeSftp protocol = new();
    internal const int FileSlots = 8, ControlSlots = 2;
    private readonly RequestSlots fileRequests = new(FileSlots);
    private readonly RequestSlots controlRequests = new(ControlSlots);
    private readonly byte[] header = new byte[5];
    private readonly ConcurrentDictionary<uint, PendingRequest> pending = new();
    private readonly TaskCompletionSource<bool> version = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private byte[]? frameBody;
    private SshRemoteDeadline? versionDeadline;
    private readonly TimeSpan wait;
    private readonly TerminalEncoding codec;
    private int stopped;
    public bool CanReplace { get; private set; }
    public bool IsOpen => Volatile.Read(ref stopped) == 0 && channel.IsUsable;

    internal static ResourceReservation ReserveProviderStorage(int bytes) => SshSessionWire.ReserveTransferStorage(bytes);

    internal SftpClient(SshSessionWire.TransferChannel channel, string encoding, TimeSpan wait)
    {
        this.channel = channel;
        this.wait = wait;
        codec = new TerminalEncoding(encoding);
    }

    internal async Task InitializeAsync(SshRemoteDeadline deadline)
    {
        Volatile.Write(ref versionDeadline, deadline);
        try { await ExchangeVersionAsync(deadline.Token).ConfigureAwait(false); }
        finally { Volatile.Write(ref versionDeadline, null); }
    }

    private async Task ExchangeVersionAsync(CancellationToken token)
    {
        var init = new NativeSftpRequest(SftpCommand.Init);
        await channel.WriteAsync(init, 0, init.Prepare().Length, token,
            committed: offset => protocol.Committed(0, offset)).ConfigureAwait(false);
        CanReplace = await version.Task.WaitAsync(token).ConfigureAwait(false);
    }

    public string DecodeName(ReadOnlySpan<byte> name)
    {
        try { return codec.DecodeFileName(name); }
        catch (DecoderFallbackException error) { throw new SftpException(SftpFailure.InvalidName, error); }
    }

    public string DisplayPath(byte[] path) => string.Join('/', Split(path).Select(component =>
    {
        try { return DisplayName(component); }
        catch (SftpException error) when (error.Failure == SftpFailure.InvalidName) { return DisplayBytes(component); }
    }));

    public string DisplayName(byte[] name) => PermissionDisplay.Literal(DecodeName(name));

    internal static string DisplayBytes(byte[] bytes) => $"<bytes:{Convert.ToHexString(bytes)}>";

    public byte[] EncodePath(string path)
    {
        using var encoded = new MemoryStream();
        bool first = true;
        foreach (string component in path.Split('/'))
        {
            if (!first) encoded.WriteByte((byte)'/');
            first = false;
            if (component.Length != 0) encoded.Write(EncodeComponent(component, navigation: true));
            if (encoded.Length > MaxPath) throw new SftpException(SftpFailure.InvalidName);
        }
        return encoded.ToArray();
    }

    public byte[] EncodeName(string name) => EncodeComponent(name, navigation: false);

    private byte[] EncodeComponent(string name, bool navigation)
    {
        try
        {
            if (name.Length > MaxPath) throw new SftpException(SftpFailure.InvalidName);
            byte[] bytes = codec.Encode(name);
            if (!ValidComponent(bytes, navigation) || DecodeName(bytes) != name)
                throw new SftpException(SftpFailure.InvalidName);
            return bytes;
        }
        catch (EncoderFallbackException error) { throw new SftpException(SftpFailure.InvalidName, error); }
    }

    private static IEnumerable<byte[]> Split(byte[] path)
    {
        int begin = 0;
        for (int index = 0; index <= path.Length; index++)
        {
            if (index != path.Length && path[index] != (byte)'/') continue;
            yield return path[begin..index];
            begin = index + 1;
        }
    }

    public static byte[] Child(byte[] directory, byte[] name) =>
        ChildIfPathFits(directory, name) ?? throw new SftpException(SftpFailure.InvalidName);

    internal static byte[]? ChildIfPathFits(byte[] directory, byte[] name)
    {
        if (!ValidComponent(name, navigation: false)) throw new SftpException(SftpFailure.InvalidName);
        int separator = directory.Length != 0 && directory[^1] != (byte)'/' ? 1 : 0;
        if (directory.Length + name.Length + separator > MaxPath) return null;
        var path = new byte[directory.Length + name.Length + separator];
        directory.CopyTo(path, 0);
        if (separator != 0) path[directory.Length] = (byte)'/';
        name.CopyTo(path, directory.Length + separator);
        return path;
    }

    private static bool ValidComponent(ReadOnlySpan<byte> name, bool navigation) =>
        !name.IsEmpty && name.Length <= MaxPath && name.IndexOfAny((byte)0, (byte)'/') < 0 &&
        (navigation || (!name.SequenceEqual("."u8) && !name.SequenceEqual(".."u8)));

    public async Task<byte[]> ResolveAsync(byte[] path, CancellationToken token)
    {
        SftpEntry[] result = await RequestAsync(new(SftpCommand.Resolve, path), token, NativeSftpReply.Names).ConfigureAwait(false);
        return result[0].Name;
    }

    public async Task<TransferAttributes?> StatAsync(byte[] path, CancellationToken token)
    {
        try
        {
            return await RequestAsync(new(SftpCommand.Stat, path), token, NativeSftpReply.Attributes).ConfigureAwait(false);
        }
        catch (SftpException error) when (error.Failure == SftpFailure.Missing) { return null; }
    }

    public async Task<SftpEntry[]> ListAsync(byte[] path, CancellationToken token)
    {
        byte[] handle;
        try { handle = await RequestAsync(new(SftpCommand.OpenDirectory, path), token).ConfigureAwait(false); }
        catch (SftpException error) when (error.Failure == SftpFailure.Missing)
        {
            throw SftpException.PathChangeAt(new TransferPath(path), PathChange.Missing, error.Failure);
        }
        var entries = new List<SftpEntry>();
        int receivedEntries = 0;
        long bytes = 0;
        try
        {
            while (true)
            {
                var page = await RequestAsync(new(SftpCommand.ReadDirectory, handle), token, NativeSftpReply.Names).ConfigureAwait(false);
                if (page is null) break;
                receivedEntries += page.Length;
                if (receivedEntries > MaxEntries) throw new SftpException(SftpFailure.Capacity);
                foreach (SftpEntry entry in page)
                {
                    if (entry.Name.AsSpan().SequenceEqual("."u8) || entry.Name.AsSpan().SequenceEqual(".."u8)) continue;
                    bytes += entry.Name.Length + 128;
                    if (bytes > 16 * 1024 * 1024)
                        throw new SftpException(SftpFailure.Capacity);
                    entries.Add(entry);
                }
            }
        }
        finally { await TryCloseAsync(handle).ConfigureAwait(false); }
        return entries.ToArray();
    }

    public Task<byte[]> OpenAsync(byte[] path, bool write, CancellationToken token) =>
        RequestAsync(new(write ? SftpCommand.CreateFile : SftpCommand.OpenRead, path), token);

    public Task<TransferAttributes> GetAttributesAsync(byte[] handle, CancellationToken token) =>
        RequestAsync(new(SftpCommand.GetAttributes, handle), token, NativeSftpReply.Attributes);

    public async Task<byte[]?> ReadAsync(byte[] handle, long offset, int count, CancellationToken token)
    {
        return await RequestAsync(new(SftpCommand.Read, handle, Offset: offset, Count: count), token)
            .ConfigureAwait(false);
    }

    internal async Task<bool> ReadAndConsumeAsync(byte[] handle, long offset, int count, Func<byte[], Task> consume,
        CancellationToken token)
    {
        // Keep storage alive across the handoff, but return request credit
        // before the consumer can issue a WRITE on this same channel.
        token.ThrowIfCancellationRequested();
        channel.RetainResponse(consumer: true);
        try
        {
            if (await ReadAsync(handle, offset, count, token) is not { } block) return false;
            await consume(block);
            return true;
        }
        finally { channel.ReleaseStorage(consumer: true); }
    }

    public Task WriteAsync(byte[] handle, long offset, ReadOnlyMemory<byte> data, CancellationToken token) =>
        ValidateAndRequestAsync(new(SftpCommand.Write, handle, data, Offset: offset), token);

    public Task SetTimeAsync(byte[] handle, DateTimeOffset modified, DateTimeOffset? accessed, CancellationToken token) =>
        RequestAsync(new(SftpCommand.SetTime, handle, Modified: modified.ToUnixTimeSeconds(),
            Accessed: accessed?.ToUnixTimeSeconds()), token);

    public Task CloseAsync(byte[] handle, CancellationToken token) =>
        RequestAsync(new(SftpCommand.Close, handle), token);

    public async Task TryCloseAsync(byte[] handle)
    {
        try { await CloseAsync(handle, CancellationToken.None).ConfigureAwait(false); }
        catch (IOException) { }
    }

    public Task CreateDirectoryAsync(byte[] path, CancellationToken token) =>
        RequestAsync(new(SftpCommand.CreateDirectory, path), token);

    public Task RemoveAsync(byte[] path, bool directory, CancellationToken token) =>
        RequestAsync(new(directory ? SftpCommand.RemoveDirectory : SftpCommand.RemoveFile, path), token);

    public Task RenameAsync(byte[] from, byte[] to, bool replace, CancellationToken token) =>
        ValidateAndRequestAsync(new(replace ? SftpCommand.Replace : SftpCommand.Rename, from, to, CanReplace: CanReplace), token);

    // Write and rename expose invalid arguments and unsupported replacement synchronously.
    private Task<byte[]> ValidateAndRequestAsync(NativeSftpRequest spec, CancellationToken token) =>
        RequestAsync(spec, token, spec.Prepare());

    private Task<byte[]> RequestAsync(NativeSftpRequest spec, CancellationToken token, NativeSftpRequest.Prepared? prepared = null) =>
        RequestAsync(spec, token, NativeSftpReply.Bytes, prepared);

    private async Task<T> RequestAsync<T>(NativeSftpRequest requestSpec, CancellationToken token,
        Func<byte[], T> project, NativeSftpRequest.Prepared? prepared = null) where T : class
    {
        var (readLimit, fileData, mutation, length) = prepared ?? requestSpec.Prepare();
        var slots = fileData ? fileRequests : controlRequests;
        await slots.WaitAsync(token).ConfigureAwait(false);
        uint id = 0;
        bool retained = false;
        try
        {
            if (!IsOpen) throw new SftpException(SftpFailure.Disconnected);
            using var deadline = channel.RequestDeadline(wait);
            using var sendToken = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token, token);
            var requestState = new PendingRequest(deadline);
            channel.RetainResponse();
            retained = true;
            id = protocol.Register(requestSpec.Command, readLimit);
            if (!pending.TryAdd(id, requestState)) throw InvalidReply();
            byte[] frame = await ExchangeAsync(id, requestSpec, length, requestState, mutation, deadline, sendToken.Token)
                .ConfigureAwait(false);
            return requestState.Result switch
            {
                NativeSftp.Result.Ok or NativeSftp.Result.Eof => null!,
                NativeSftp.Result.Handle or NativeSftp.Result.Payload => project(frame),
                NativeSftp.Result.Missing => throw new SftpException(SftpFailure.Missing),
                NativeSftp.Result.Denied => throw new SftpException(SftpFailure.Permission),
                NativeSftp.Result.Unsupported => throw new SftpException(SftpFailure.Unsupported),
                NativeSftp.Result.Error => throw new SftpException(SftpFailure.ServerError),
                _ => throw InvalidReply()
            };
        }
        catch (InvalidDataException error)
        {
            Dispose();
            throw new SftpException(SftpFailure.InvalidReply, error);
        }
        catch (SftpException error) when (error.Failure == SftpFailure.InvalidReply)
        {
            Dispose();
            throw;
        }
        finally
        {
            if (id != 0) protocol.Remove(id);
            pending.TryRemove(id, out _);
            if (retained) channel.ReleaseStorage();
            slots.Release();
        }
    }

    private async Task<byte[]> ExchangeAsync(uint id, NativeSftpRequest spec, int length, PendingRequest pendingRequest,
        bool mutation, SshRemoteDeadline deadline, CancellationToken admission)
    {
        var send = new SshSendProgress(checked(length + 4));
        Task<byte[]> reply = pendingRequest.Reply.Task;
        Exception? failure = null;
        bool drained = false;
        try
        {
            await channel.WriteAsync(spec, id, length, admission, send, offset => protocol.Committed(id, offset),
                () => pendingRequest.Progress(wait)).ConfigureAwait(false);
        }
        catch (Exception error) when (error is IOException or InvalidDataException or OperationCanceledException
            or ObjectDisposedException or System.Net.Sockets.SocketException or System.Security.Cryptography.CryptographicException)
        {
            failure = error;
        }

        while (true)
        {
            switch (NativeSftp.Decide(send, mutation, failure is not null, reply.IsCompletedSuccessfully, drained))
            {
                case NativeSftp.Decision.Wait:
                    // Stop cancels admission only. An issued request still owns its reply.
                    deadline.Restart(wait);
                    try { return await reply.WaitAsync(deadline.Token).ConfigureAwait(false); }
                    catch (Exception error) when (error is IOException or OperationCanceledException)
                    {
                        failure = error;
                        continue;
                    }
                case NativeSftp.Decision.Drain:
                    // Closing wakes the parser. Keep the request registered while
                    // it processes earlier DATA, even on failure of the last write.
                    Dispose();
                    await channel.DrainAcceptedInputAsync().ConfigureAwait(false);
                    drained = true;
                    continue;
                case NativeSftp.Decision.Resolved:
                    return await reply.ConfigureAwait(false);
                case NativeSftp.Decision.Unknown:
                    throw new SftpException(SftpFailure.UnknownOutcome, failure);
                case NativeSftp.Decision.Close:
                    Dispose();
                    break;
                case NativeSftp.Decision.Unissued:
                    break;
                default:
                    throw InvalidReply();
            }
            if (failure is OperationCanceledException && deadline.IsCancellationRequested)
                throw new SftpException(SftpFailure.Timeout, failure);
            if (failure is null or SshFrameSubmissionUncertainException)
                throw new SftpException(SftpFailure.Disconnected, failure);
            System.Runtime.ExceptionServices.ExceptionDispatchInfo.Throw(failure);
        }
    }

    // The channel's ordered delivery worker is the only caller. A callback
    // adopts its bytes immediately and never waits for another packet or I/O.
    internal ValueTask ConsumeAsync(ReadOnlyMemory<byte> data)
    {
        ConsumeFrames(data.Span);
        return ValueTask.CompletedTask;
    }

    private void VersionProgress()
    {
        try { Volatile.Read(ref versionDeadline)?.Restart(wait); }
        catch (ObjectDisposedException) { }
    }

    private void ConsumeFrames(ReadOnlySpan<byte> bytes)
    {
        while (!bytes.IsEmpty)
        {
            var step = protocol.Consume(bytes);
            var part = bytes[..step.Consumed];
            bytes = bytes[step.Consumed..];
            PendingRequest? request = null;
            if (step.Id != 0)
            {
                if (!pending.TryGetValue(step.Id, out request)) throw InvalidReply();
                request.Progress(wait);
            }
            else if (!version.Task.IsCompleted) VersionProgress();
            if (step.Size == 0) continue;
            // A size alone does not identify a request. Wait for Rust to
            // validate the type and full ID against the admitted reply budget.
            if (step.Offset + part.Length < header.Length)
            {
                part.CopyTo(header.AsSpan(step.Offset));
                continue;
            }
            if (frameBody is null)
            {
                frameBody = new byte[step.Size];
                header.AsSpan(0, step.Offset).CopyTo(frameBody);
            }
            part.CopyTo(frameBody.AsSpan(step.Offset));
            if (step.Complete == 0) continue;
            var result = protocol.Complete(frameBody);
            if (request is not null) request.Result = result;
            DeliverFrame(request, frameBody, result == NativeSftp.Result.Replace);
        }
    }

    private void DeliverFrame(PendingRequest? request, byte[] body, bool canReplace)
    {
        // A disconnected transfer window can outlive the channel's buffer reservation.
        frameBody = null;
        bool delivered = request is null
            ? version.TrySetResult(canReplace)
            : request.Reply.TrySetResult(body);
        if (!delivered) throw InvalidReply();
    }

    internal void CompleteInput(SftpException failure)
    {
        frameBody = null;
        Dispose();
        if (version.TrySetException(failure)) _ = version.Task.Exception;
        foreach (PendingRequest request in pending.Values)
            if (request.Reply.TrySetException(failure)) _ = request.Reply.Task.Exception;
    }

    private SftpException InvalidReply()
    {
        Dispose();
        return new SftpException(SftpFailure.InvalidReply);
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref stopped, 1) != 0) return;
        channel.Close();
    }

    // Allow one additional batch to wait locally. File traffic cannot use
    // browse/control admission. Only active requests own a remote deadline.
    private sealed class RequestSlots(int limit)
    {
        private readonly SemaphoreSlim active = new(limit, limit);
        private readonly SemaphoreSlim waiting = new(limit, limit);

        internal async ValueTask WaitAsync(CancellationToken token)
        {
            if (active.Wait(0, token)) return;
            if (!waiting.Wait(0, token)) throw new SftpException(SftpFailure.Capacity);
            try { await active.WaitAsync(token).ConfigureAwait(false); }
            finally { waiting.Release(); }
        }

        internal void Release() => active.Release();
    }

    private sealed class PendingRequest(SshRemoteDeadline deadline)
    {
        public TaskCompletionSource<byte[]> Reply { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal NativeSftp.Result Result { get; set; }
        public void Progress(TimeSpan wait)
        {
            try { deadline.Restart(wait); }
            catch (ObjectDisposedException) { }
        }
    }
}
