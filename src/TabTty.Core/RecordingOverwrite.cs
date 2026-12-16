namespace TabTty.Core;

// The original handles retain exclusive write access until commit or rollback.
// Keep the copies beside the logs and bounded in memory, even for large files.
internal sealed class RecordingOverwrite(FileStream[] originals) : IDisposable
{
    private readonly FileStream?[] copies = new FileStream?[originals.Length];
    private readonly byte[] buffer = new byte[64 * 1024];
    private int prepared;
    private bool committed;

    internal void Preserve(int index, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        var original = originals[index];
        if (original.Length != 0)
        {
            string directory = Path.GetDirectoryName(original.Name)!;
            var copy = new FileStream(Path.Combine(directory, Path.GetRandomFileName()),
                FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None, 1,
                FileOptions.DeleteOnClose | FileOptions.SequentialScan);
            copies[index] = copy;
            Copy(original, copy, token);
            original.Position = 0;
        }
        prepared++;
    }

    internal void Commit() => committed = true;

    private void Copy(FileStream source, FileStream destination, CancellationToken token)
    {
        source.Position = 0;
        destination.Position = 0;
        while (true)
        {
            token.ThrowIfCancellationRequested();
            int count = source.Read(buffer);
            if (count == 0) break;
            destination.Write(buffer.AsSpan(0, count));
        }
        destination.Flush();
    }

    public void Dispose()
    {
        // An interrupted initialization must not cancel restoration. Attempt
        // every affected file even if one destination becomes unavailable.
        IOException? failure = null;
        for (int i = 0; i < originals.Length; i++)
        {
            try
            {
                using var copy = copies[i];
                if (committed || i >= prepared) continue;
                var original = originals[i];
                if (copy is not null) Copy(copy, original, CancellationToken.None);
                original.SetLength(copy?.Length ?? 0);
                original.Flush(true);
            }
            catch (IOException error) { failure ??= error; }
        }
        Array.Clear(buffer);
        if (failure is not null) throw failure;
    }
}
