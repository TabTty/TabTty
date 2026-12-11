using System.Net;
using System.Net.Sockets;
using System.Threading.Tasks.Sources;
using TabTty.Core;

internal static partial class ArchitectureOwnershipContracts
{
    private static async Task InitialRecordingBudgetAsync(bool expireInQueue)
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var clock = new PreparationClock();
        using var directory = new TemporaryDirectory();
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        var profile = ConnectionProfile.CreateTelnet("Budget", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
            recordTerminal: true);
        string path = Path.Combine(directory.Path, "budget.ttty");
        var slots = ApplicationResources.FilePreparations;
        var prompt = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var approve = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var queued = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        int held = 0, rechecks = 0;
        try
        {
            for (; held < 3; held++) await slots.WaitAsync(guard.Token);
            var connect = TerminalSession.ConnectReviewedAsync(path, profile, null, guard.Token,
                prepareRecording: Prepare, preparationClock: clock);
            await prompt.Task.WaitAsync(guard.Token);
            clock.Advance(120);
            await new RecordingPreparation(guard.Token, clock).RunAsync(_ => "another tab");
            await slots.WaitAsync(guard.Token);
            held++;
            approve.SetResult();
            await queued.Task.WaitAsync(guard.Token);
            if (clock.LastDelay != TimeSpan.FromSeconds(18))
                throw new InvalidOperationException("Time spent on the decision consumed the lookup budget.");
            clock.Advance(expireInQueue ? 18 : 5);
            if (expireInQueue)
            {
                try { await connect; throw new InvalidOperationException("Expired preparation connected."); }
                catch (RecordingStartException e) when (e.Message == RecordingPreparation.TimedOut) { }
            }
            slots.Release();
            held--;
            if (expireInQueue)
            {
                if (rechecks != 0 || listener.Pending() || Directory.GetFiles(directory.Path, "*", SearchOption.AllDirectories).Length != 0)
                    throw new InvalidOperationException("Slot release activated an expired attempt.");
            }
            else
            {
                await using var session = await connect.WaitAsync(guard.Token);
                using var peer = await listener.AcceptTcpClientAsync(guard.Token);
                var file = Directory.GetFiles(directory.Path, "*.term.tttylog", SearchOption.AllDirectories).Single();
                using var stream = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
                if (clock.LastDelay != TimeSpan.FromSeconds(13) || rechecks != 1 ||
                    stream.Length != 2 || stream.ReadByte() != 255 || stream.ReadByte() != 254)
                    throw new InvalidOperationException("Reacquisition or BOM preparation escaped the residual budget.");
            }
        }
        finally
        {
            approve.TrySetResult();
            if (held > 0) slots.Release(held);
        }

        async Task<SessionRecording> Prepare(RecordingPreparation budget)
        {
            var settings = await budget.RunAsync(_ =>
            {
                clock.Advance(12);
                return RecordingSettings.Resolve(path, profile, null);
            });
            var answered = budget.BeginDecision();
            prompt.SetResult();
            await approve.Task.WaitAsync(budget.Activation);
            answered();
            var recheck = budget.RunAsync(_ => { rechecks++; return settings.Destination.Verify(); });
            queued.SetResult();
            await recheck;
            return await budget.OpenAsync(token => SessionRecording.Open(path, profile, settings: settings, token: token));
        }
    }

    private static async Task LateRecordingPreparationAsync(bool cancel)
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var attempt = CancellationTokenSource.CreateLinkedTokenSource(guard.Token);
        var clock = new PreparationClock();
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        var profile = ConnectionProfile.CreateTelnet("BOM", "127.0.0.1", ((IPEndPoint)listener.LocalEndpoint).Port,
            recordTerminal: true);
        using var directory = new TemporaryDirectory();
        var issued = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var finish = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var closing = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var file = new PreparationFile(closing, release);
        string path = Path.Combine(directory.Path, "late.term.tttylog");
        var opening = TerminalSession.ConnectReviewedAsync(Path.Combine(directory.Path, "late.ttty"), profile, null,
            attempt.Token, preparationClock: clock, prepareRecording: budget => budget.OpenAsync(_ =>
                new SessionRecording([RecordingFormat.Terminal], clock, _ =>
        {
            using var stream = new FileStream(path, FileMode.CreateNew, FileAccess.Write);
            issued.SetResult();
            finish.Task.WaitAsync(guard.Token).GetAwaiter().GetResult();
            stream.Write([0xff, 0xfe]);
            return file;
        })));
        try
        {
            await issued.Task.WaitAsync(guard.Token);
            if (cancel) attempt.Cancel();
            else clock.Advance(30);
            try { await opening; throw new InvalidOperationException("An expired initial file was adopted."); }
            catch (OperationCanceledException) when (cancel && !guard.IsCancellationRequested) { }
            catch (RecordingStartException e) when (!cancel && e.Message == RecordingPreparation.TimedOut) { }
            finish.SetResult();
            await closing.Task.WaitAsync(guard.Token);
            if (listener.Pending() || ApplicationResources.FilePreparations.CurrentCount != 3)
                throw new InvalidOperationException("Late preparation released its slot before file cleanup.");
        }
        finally { finish.TrySetResult(); release.TrySetResult(); }
        while (ApplicationResources.FilePreparations.CurrentCount != 4) await Task.Delay(1, guard.Token);
        if (!file.Closed || listener.Pending() || !File.ReadAllBytes(path).AsSpan().SequenceEqual((byte[])[0xff, 0xfe]))
            throw new InvalidOperationException("Late BOM completion activated transport or escaped cleanup.");
    }

    private sealed class PreparationClock : TimeProvider
    {
        private long ticks;
        private readonly List<Timer> timers = [];
        internal TimeSpan LastDelay { get; private set; }
        public override long TimestampFrequency => TimeSpan.TicksPerSecond;
        public override long GetTimestamp() => Interlocked.Read(ref ticks);
        public override ITimer CreateTimer(TimerCallback callback, object? state, TimeSpan dueTime, TimeSpan period)
        {
            lock (timers)
            {
                LastDelay = dueTime;
                var timer = new Timer(this, callback, state);
                timer.Change(dueTime, period);
                return timer;
            }
        }
        internal void Advance(int seconds)
        {
            Timer[] due;
            lock (timers)
            {
                Interlocked.Add(ref ticks, TimeSpan.FromSeconds(seconds).Ticks);
                due = timers.Where(timer => timer.At <= ticks).ToArray();
                foreach (var timer in due) timers.Remove(timer);
            }
            foreach (var timer in due) timer.Fire();
        }
        private sealed class Timer(PreparationClock clock, TimerCallback callback, object? state) : ITimer
        {
            internal long At;
            internal void Fire() => callback(state);
            public bool Change(TimeSpan dueTime, TimeSpan period)
            {
                lock (clock.timers)
                {
                    clock.timers.Remove(this);
                    if (dueTime != Timeout.InfiniteTimeSpan)
                    {
                        At = clock.ticks + dueTime.Ticks;
                        clock.timers.Add(this);
                    }
                    return true;
                }
            }
            public void Dispose() { lock (clock.timers) clock.timers.Remove(this); }
            public ValueTask DisposeAsync() { Dispose(); return ValueTask.CompletedTask; }
        }
    }

    private static async Task RecordingWriteDeadlineAsync(bool waitForSlot, bool subsequent, bool holdSubmission = false)
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var clock = new RecordingClock();
        var file = new LateWrite(subsequent, holdSubmission);
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => file);
        var profile = ConnectionProfile.CreateTelnet("Deadlines", "localhost", 23, recordRaw: true);
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        await using var session = new TerminalSession(wire, profile, part, 100);
        int held = 0;
        try
        {
            if (waitForSlot)
                while (ApplicationResources.LogIo.Wait(0)) held++;
            if (subsequent)
            {
                part.Enqueue(RecordingFormat.Raw, [65]);
                part.FlushReceived();
                await file.Flushed.Task.WaitAsync(guard.Token);
            }
            part.Enqueue(RecordingFormat.Raw, [0x41]);
            part.FlushReceived();
            await (waitForSlot ? clock.Armed.Task : file.Issued.Task).WaitAsync(guard.Token);
            await Task.Run(clock.ExpireIo).WaitAsync(guard.Token);
            await part.Incomplete.WaitAsync(guard.Token);
            if (waitForSlot && file.Calls != 0 || !waitForSlot && (part.ActualRelease.IsCompleted || file.Closed))
                throw new InvalidOperationException("A write crossed the slot or release boundary at expiry.");

            if (!waitForSlot && !subsequent)
            {
                await wire.CloseStarted.Task.WaitAsync(guard.Token);
                if (session.AcceptsInput || session.RecordingStartFailure != "Recording write timed out.")
                    throw new InvalidOperationException("The first issued write did not disconnect its session.");
                using var newWire = new HeldWriteWire([]);
                newWire.ReleaseWrite.SetResult();
                var newPart = new SessionRecording([RecordingFormat.Raw], TimeProvider.System, _ => new LateWrite(false));
                await using var replacement = new TerminalSession(newWire, profile, newPart, 100);
                file.Complete.SetResult();
                await part.ActualRelease.WaitAsync(guard.Token);
                await replacement.DeliverInputAsync(new(TerminalInputKind.Text, "x"), guard.Token);
                if (wire.CloseCalls != 1 || session.AcceptsInput || !part.StartFailure || !file.Bytes.SequenceEqual(new byte[] { 0x41 }) ||
                    replacement.RecordingStatus.Disposition != RecordingDisposition.Active || newWire.CloseCalls != 0)
                    throw new InvalidOperationException("Late success changed the original timeout or its replacement.");
            }
            else
            {
                file.Complete.SetResult();
                await part.ActualRelease.WaitAsync(guard.Token);
                await session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), guard.Token);
                if (part.StartFailure || wire.CloseCalls != 0 || waitForSlot && file.Calls != 0)
                    throw new InvalidOperationException("A nonfatal timeout issued a late write or ended the session.");
            }
        }
        finally
        {
            file.Complete.TrySetResult();
            if (held > 0) ApplicationResources.LogIo.Release(held);
        }
    }

    private static async Task RecordingWriteIssueBoundaryAsync(bool beforeIssue)
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var clock = new IssueBoundaryClock(beforeIssue);
        var file = new CompletedBoundaryWrite(clock);
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => file);
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateTelnet("Write boundary", "localhost", 23, recordRaw: true);
        await using var session = new TerminalSession(wire, profile, part, 100);
        part.Enqueue(RecordingFormat.Raw, [0x41]);
        await part.FinishAsync().WaitAsync(guard.Token);
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), guard.Token);
        if (session.RecordingStartFailure is not null || wire.CloseCalls != 0 ||
            part.Failure != (beforeIssue ? SessionRecording.WriteTimedOut : null) ||
            !file.Bytes.SequenceEqual(beforeIssue ? Array.Empty<byte>() : new byte[] { 0x41 }))
            throw new InvalidOperationException("The write deadline misclassified the admission or completion boundary.");
    }

    private static async Task PausedRecordingSubmissionAsync(bool beforeIssue)
    {
        using var guard = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        using var directory = new TemporaryDirectory();
        var path = Path.Combine(directory.Path, "payload.raw");
        File.WriteAllBytes(path, []);
        var clock = new RecordingClock();
        var file = new PausedFile(path, beforeIssue);
        var part = new SessionRecording([RecordingFormat.Raw], clock, _ => file);
        using var wire = new HeldWriteWire([]);
        wire.ReleaseWrite.SetResult();
        var profile = ConnectionProfile.CreateTelnet("Paused writer", "localhost", 23, recordRaw: true);
        await using var session = new TerminalSession(wire, profile, part, 100);
        part.Enqueue(RecordingFormat.Raw, [0x41]);
        var finished = part.FinishAsync();
        try
        {
            await file.Paused.Task.WaitAsync(guard.Token);
            await Task.Run(clock.ExpireIo).WaitAsync(guard.Token);
            CheckOutcome();
        }
        finally { file.Resume.TrySetResult(); }
        await finished.WaitAsync(guard.Token);
        CheckOutcome();
        await session.DeliverInputAsync(new(TerminalInputKind.Text, "x"), guard.Token);

        void CheckOutcome()
        {
            byte[] expected = beforeIssue ? [] : [0x41];
            if (file.Calls != expected.Length || !File.ReadAllBytes(path).AsSpan().SequenceEqual(expected) ||
                part.Failure != (beforeIssue ? SessionRecording.WriteTimedOut : null) || part.StartFailure ||
                !session.AcceptsInput || wire.CloseCalls != 0)
                throw new InvalidOperationException("A deadline either side of file submission changed its outcome.");
        }
    }

    private sealed class PausedFile(string path, bool beforeIssue) : IRecordingFile
    {
        internal TaskCompletionSource Paused { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Resume { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal int Calls;

        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token)
        {
            if (beforeIssue) Pause();
            var result = write.Submit(() =>
            {
                Calls++;
                File.WriteAllBytes(path, payload.Span);
                return ValueTask.CompletedTask;
            });
            if (!beforeIssue) Pause();
            return result;
        }

        private void Pause()
        {
            Paused.SetResult();
            Resume.Task.GetAwaiter().GetResult();
        }

        public ValueTask FlushAsync(CancellationToken token) => ValueTask.CompletedTask;
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
    }

    private sealed class IssueBoundaryClock(bool expireBeforeIssue) : RecordingClock
    {
        public override long TimestampFrequency => 1;
        public override long GetTimestamp()
        {
            if (!expireBeforeIssue || !Armed.Task.IsCompleted) return 0;
            ExpireIo();
            return 10;
        }
    }

    private sealed class CompletedBoundaryWrite(RecordingClock clock) : IRecordingFile, IValueTaskSource
    {
        internal List<byte> Bytes { get; } = [];
        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token) =>
            write.Submit(() =>
            {
                Bytes.AddRange(payload.ToArray());
                return new ValueTask(this, 0);
            });
        public ValueTaskSourceStatus GetStatus(short token)
        {
            clock.ExpireIo();
            return ValueTaskSourceStatus.Succeeded;
        }
        public void GetResult(short token) { }
        public void OnCompleted(Action<object?> continuation, object? state, short token, ValueTaskSourceOnCompletedFlags flags)
            => throw new InvalidOperationException("The write has completed synchronously.");
        public ValueTask FlushAsync(CancellationToken token) => ValueTask.CompletedTask;
        public ValueTask DisposeAsync() => ValueTask.CompletedTask;
    }

    private sealed class LateWrite(bool firstSucceeds, bool holdSubmission = false) : IRecordingFile
    {
        internal TaskCompletionSource Issued { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Complete { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal TaskCompletionSource Flushed { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        internal int Calls;
        internal bool Closed;
        internal List<byte> Bytes { get; } = [];
        public ValueTask WriteAsync(RecordingWrite write, ReadOnlyMemory<byte> payload, long offset, CancellationToken token)
        {
            var result = write.Submit(async () =>
            {
                Calls++;
                if (firstSucceeds && Calls == 1) return;
                Issued.TrySetResult();
                await Complete.Task;
                if (Closed) throw new InvalidOperationException("The file closed before the write completed.");
                Bytes.AddRange(payload.ToArray());
            });
            if (!holdSubmission) return result;
            result.AsTask().GetAwaiter().GetResult();
            return ValueTask.CompletedTask;
        }
        public ValueTask FlushAsync(CancellationToken token) { Flushed.TrySetResult(); return ValueTask.CompletedTask; }
        public ValueTask DisposeAsync() { Closed = true; return ValueTask.CompletedTask; }
    }
}
