using TabTty.Core;

internal static class SessionOrderContracts
{
    private enum Turn { Input, Reply, DeferredReply, Telnet }

    internal static async Task CheckAsync()
    {
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var gate = new SessionOrderGate();
        await gate.WaitAsync();
        gate.BeginReceive();
        using var cancel = new CancellationTokenSource();
        var cancelled = gate.WaitAsync(cancel.Token);
        var first = gate.WaitAsync();
        var last = gate.WaitAsync();
        // All four slots are full. The second query must still precede both inputs.
        var reply = gate.WaitAsync(reply: true, deferred: true);
        var second = gate.WaitAsync(reply: true);
        gate.EndReceive();
        cancel.Cancel();
        try { await cancelled.WaitAsync(timeout.Token); throw new IOException("Cancelled input ran."); }
        catch (OperationCanceledException) when (cancelled.IsCanceled) { }
        foreach (var (task, ordinal) in new[] { (reply, 2UL), (second, 6UL), (first, 4UL), (last, 5UL) })
        {
            if (task.IsCompleted || gate.TryWait(default)) throw new IOException("Overlapping grants.");
            gate.Release();
            await task.WaitAsync(timeout.Token);
            if (gate.CurrentOrdinal != ordinal) throw new IOException("Reordered reply or input.");
        }
        gate.Release();
        await CheckPasteEndingDuringReceiveAsync(timeout.Token);
        foreach (var kind in Enum.GetValues<Turn>())
            await CheckRegistrationFailureAsync(kind, timeout.Token);
    }

    private static async Task CheckPasteEndingDuringReceiveAsync(CancellationToken token)
    {
        var gate = new SessionOrderGate();
        await gate.WaitAsync();
        gate.BeginReceive();
        var input = gate.WaitAsync();
        var deferred = gate.WaitAsync(reply: true, deferred: true);
        gate.Release(); // The paste ends before the next query in the same receive batch.
        await deferred.WaitAsync(token);
        if (gate.CurrentOrdinal != 2 || input.IsCompleted)
            throw new IOException("The deferred reply lost its receive reservation.");
        var next = gate.WaitAsync(reply: true);
        gate.EndReceive();
        if (next.IsCompleted || input.IsCompleted)
            throw new IOException("A writer ran before the deferred reply finished.");
        gate.Release();
        await next.WaitAsync(token);
        if (gate.CurrentOrdinal != 4 || input.IsCompleted)
            throw new IOException("New input overtook the replacement reservation.");
        gate.Release();
        await input.WaitAsync(token);
        if (gate.CurrentOrdinal != 3) throw new IOException("The queued input lost its place.");
        gate.Release();
    }

    private static async Task CheckRegistrationFailureAsync(Turn kind, CancellationToken token)
    {
        var failure = new IOException("Notification allocation failed.");
        var fail = true;
        var gate = new SessionOrderGate(() => fail ? throw failure :
            new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously));
        using var telnet = new TelnetProtocol("xterm", 80, 24);
        await gate.WaitAsync();
        bool reply = kind is Turn.Reply or Turn.DeferredReply;
        if (reply) gate.BeginReceive();
        try
        {
            _ = kind == Turn.Telnet ? gate.TelnetTurn(telnet, false, token, out _) :
                gate.WaitAsync(token, reply, deferred: kind == Turn.DeferredReply);
            throw new IOException("Expected a registration failure.");
        }
        catch (IOException error) when (ReferenceEquals(error, failure)) { }
        finally { if (reply) gate.EndReceive(); }
        fail = false;
        var next = gate.WaitAsync(token);
        gate.Release();
        await next.WaitAsync(token);
        gate.Release();
        if (!gate.TryWait(token)) throw new IOException($"Stranded {kind} reservation.");
        gate.Release();
    }
}
