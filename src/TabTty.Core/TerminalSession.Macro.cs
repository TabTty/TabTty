using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;

namespace TabTty.Core;

internal sealed class MacroSendDeferredException() : TransportAdmissionRejectedException("Macro send preparation was suspended.");

public sealed partial class TerminalSession
{
    internal bool IsMacroOwned => macro?.IsActive == true;
    private bool HasExternalMacro => macro is { IsPostConnection: false };

    internal Task<bool> SendMacroTextAsync(string text, bool appendEnter, bool markReceiveBoundary, MacroRun owner, CancellationToken token) =>
        SendMacroAsync(text.AsMemory(), appendEnter, false, markReceiveBoundary, owner, token, default);

    internal async Task<bool> SendMacroPasswordAsync(VaultSecret password, bool appendEnter, CancellationToken preparation,
        MacroRun owner, CancellationToken token)
    {
        char[] characters;
        try
        {
            characters = new char[StrictUtf8.GetCharCount(password.Bytes.Span)];
            StrictUtf8.GetChars(password.Bytes.Span, characters);
        }
        catch (DecoderFallbackException) { throw new MacroError(MacroErrorCode.Encoding); }
        try { return await SendMacroAsync(characters, appendEnter, true, false, owner, token, preparation).ConfigureAwait(false); }
        finally { Array.Clear(characters); }
    }

    private async Task<bool> SendMacroAsync(ReadOnlyMemory<char> text, bool appendEnter, bool secret, bool markReceiveBoundary,
        MacroRun owner, CancellationToken token, CancellationToken preparation)
    {
        if (!ReferenceEquals(macro, owner)) throw new MacroError(MacroErrorCode.OperationUnavailable);
        string ending = !appendEnter ? "" : Encoding.ASCII.GetString(
            NativeTerminalCore.InputKey(new(TerminalInputKind.Enter), profile.Enter, profile.Backspace, false, false).Payload);
        using var transient = owner.ReserveTransient((text.Length + ending.Length) * 2L + 64);
        char[] characters = new char[text.Length + ending.Length];
        text.Span.CopyTo(characters); ending.AsSpan().CopyTo(characters.AsSpan(text.Length));
        bool mayHaveSent = false;
        MacroReceiveCutoff? receiveBoundary = null;
        try
        {
            using var unit = inputUnits.Reserve(1);
            using var payloadMemory = inputBytes.Reserve(1024 * 1024 + 64 * 1024);
            Task preflightWait = state.WaitAsync(preparation.CanBeCanceled ? preparation : token);
            if (!preflightWait.IsCompleted) InputSendQueued?.Invoke();
            await preflightWait.ConfigureAwait(false);
            try
            {
                if (disconnected || pasteActive) throw new MacroError(MacroErrorCode.OperationUnavailable);
                byte[] preflight = transmitter.Encode(characters, profile.TransmitSevenBitKana);
                CryptographicOperations.ZeroMemory(preflight);
            }
            finally { state.Release(); }

            for (int offset = 0; offset < characters.Length;)
            {
                token.ThrowIfCancellationRequested();
                int count = Math.Min(1024, characters.Length - offset);
                if (offset + count < characters.Length && char.IsHighSurrogate(characters[offset + count - 1])) count--;
                if (offset + count < characters.Length && characters[offset + count - 1] == '\r' &&
                    characters[offset + count] == '\n') count--;
                using var deadline = PasteWriteDeadline(CancellationToken.None);
                byte[]? chunk = null;
                bool ordered = false;
                try
                {
                    ValueTask<int> submission;
                    TerminalEncoding.PasteBoundaries boundaries;
                    EncodedEchoProgress? echo;
                    Func<int, byte[]>? closeCodec;
                    bool first = offset == 0;
                    CancellationToken admission = first && preparation.CanBeCanceled ? preparation : token;
                    using var waiting = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token, admission);
                    Task turn = manualInputOrder.WaitAsync(waiting.Token);
                    if (!turn.IsCompleted) InputSendQueued?.Invoke();
                    await turn.ConfigureAwait(false);
                    ordered = true;
                    await state.WaitAsync(waiting.Token).ConfigureAwait(false);
                    try
                    {
                        token.ThrowIfCancellationRequested();
                        if (disconnected) throw new TransportClosedException();
                        var source = characters.AsMemory(offset, count);
                        chunk = transmitter.Encode(source.Span, profile.TransmitSevenBitKana);
                        (boundaries, closeCodec, echo) = MapEncodedChunk(source, chunk, !secret && LocalEcho);
                        submission = transport.WriteBoundedPayloadAsync(chunk, boundaries.Bytes, deadline.Token, new(token),
                            closeCodec, onFirstSubmission: () =>
                        {
                            var cutoff = owner.CommitSend(preparation, markReceiveBoundary, first);
                            if (first) receiveBoundary = cutoff;
                        }, secret: secret, beforeFirstSubmission: admission, onQueued: InputSendQueued,
                            onConfirmed: echo is null ? null : echo.AdvanceAsync);
                    }
                    finally { state.Release(); }

                    PasteWriteException? failure = null;
                    int submitted;
                    try { submitted = await submission.ConfigureAwait(false); }
                    catch (PasteWriteException error) when (error.Submission is TransportSubmission.Uncertain or TransportSubmission.Partial)
                    { failure = error; submitted = error.DefiniteBytes; }
                    mayHaveSent |= submitted > 0 || failure is not null;
                    if (failure is not null)
                    {
                        // Hold the input turn through recovery, even when Stop has cancelled the macro.
                        var result = new TransportSendResult(failure.Submission, submitted, failure.InnerException,
                            PendingBytes: failure.PendingBytes);
                        await RestoreInputPrefixAsync(result, chunk, characters.AsMemory(offset, count)).ConfigureAwait(false);
                    }
                    if (echo is not null) await echo.AdvanceAsync(submitted).ConfigureAwait(false);
                    if (failure is not null) throw new MacroTermination("UncertainDelivery");
                    if (submitted != chunk.Length)
                    {
                        admission.ThrowIfCancellationRequested();
                        throw new MacroError(MacroErrorCode.OperationUnavailable);
                    }
                }
                finally
                {
                    if (ordered) manualInputOrder.Release();
                    if (chunk is not null) CryptographicOperations.ZeroMemory(chunk);
                }
                offset += count;
            }
            if (characters.Length == 0)
                receiveBoundary = owner.CommitSend(preparation, markReceiveBoundary, first: true);
            if (receiveBoundary is { } boundary) owner.CommitReceiveBoundary(boundary);
            return true;
        }
        catch (MacroSendDeferredException)
        {
            token.ThrowIfCancellationRequested();
            return false;
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested && preparation.IsCancellationRequested) { return false; }
        catch (EncoderFallbackException) when (!mayHaveSent) { throw new MacroError(MacroErrorCode.Encoding); }
        catch (ResourceLimitException) when (!mayHaveSent) { throw new MacroError(MacroErrorCode.OperationUnavailable); }
        catch (ArgumentException) when (!mayHaveSent) { throw new MacroError(MacroErrorCode.PayloadLimit); }
        catch (Exception error) when (error is IOException or SocketException or CryptographicException or ArgumentException or InvalidOperationException ||
            error is OperationCanceledException && !token.IsCancellationRequested)
        {
            if (mayHaveSent) throw new MacroTermination("UncertainDelivery");
            throw new MacroError(MacroErrorCode.OperationUnavailable);
        }
        finally { Array.Clear(characters); }
    }
}
