using System.Runtime.InteropServices;
using System.Text;

namespace TabTty.Core;

internal sealed partial class SshSessionWire
{
    // Keep the wire adapter identifiers in sync with ssh_auth.rs.
    internal enum AuthMessage { RoundLimit = -3, InvalidPartial = -2, None = 0, Password = 1, PublicKey = 2, Interactive = 3, Service = 4, Answers = 5, SignedKey = 6, SigningInput = 7, SignedRequest = 8, LoadKey = 9, Success = 10, Exhausted = 11 }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_auth_encode")]
    private static extern unsafe int Encode(AuthMessage method, byte* fields, nuint length, byte* packet, nuint capacity);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_auth_decode_reply")]
    private static extern unsafe int Decode(in AuthDriver state, byte* packet, nuint length,
        byte* algorithm, nuint algorithmLength, byte* key, nuint keyLength, int* info);

    private enum AuthEvent
    {
        Start = 0, Partial = -1, KeyReady = -2, Unavailable = -3, Skip = -4,
        ServiceAccepted = 6, Failure = 51, Success = 52, MethodSpecific = 60
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct AuthDriver
    {
        internal SshAuthProgress.State Counters;
        internal int Started, Action, Offered, Skipped, Unavailable, Keys, PasswordRequests, Index, Alternative, PadCredentials;
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_auth_step")]
    private static extern AuthMessage AdvanceAuthentication(ref AuthDriver state, AuthEvent input, int value,
        [In] AuthMessage[] order, nuint count);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_auth_credential_size")]
    private static extern int CredentialSize(in AuthDriver state, [In] int[] lengths, nuint count);

    private static int CheckCredentialSize(in AuthDriver state, int[] lengths) =>
        CredentialSize(in state, lengths, (nuint)lengths.Length) switch
        {
            -2 => throw SessionProtocolErrors.Invalid(SessionProtocolError.SshPasswordLimit),
            -3 => throw SessionProtocolErrors.Invalid(SessionProtocolError.SshInteractiveAnswerLimit),
            < 0 => throw SessionProtocolErrors.Invalid(SessionProtocolError.SshAuthenticationReply),
            int size => size
        };

    private async Task AuthenticateNativeAsync(ConnectionProfile profile, AuthMessage[] order,
        string? unavailableReason, CancellationToken token)
    {
        AuthDriver state = default;
        AuthEvent input = AuthEvent.Start;
        int value = 0;
        string username = profile.SshUsername;
        SshPrivateKey? key = null;
        string[]? algorithms = null;
        string? signature = null;
        SshChallenge? challenge = null;
        try
        {
            while (true)
            {
                token.ThrowIfCancellationRequested();
                var action = AdvanceAuthentication(ref state, input, value, order, (nuint)order.Length);
                if (state.Counters.KeyUsed != 0 && key is not null)
                {
                    key.Dispose();
                    key = null;
                }
                try
                {
                    switch (action)
                    {
                        case AuthMessage.Success: return;
                        case AuthMessage.Exhausted:
                            if (unavailableReason is not null) throw new SshCredentialFailureException(unavailableReason);
                            throw SessionProtocolErrors.Connection(state.Counters.ChangeRequired != 0
                                ? SessionProtocolError.SshPasswordChange : SessionProtocolError.SshAuthenticationFailed);
                        case AuthMessage.Service:
                            await StartAuthenticationAsync(state, token).ConfigureAwait(false);
                            input = AuthEvent.ServiceAccepted;
                            continue;
                        case AuthMessage.LoadKey:
                            key = await LoadAuthenticationKeyAsync(profile, state.Alternative != 0, token).ConfigureAwait(false);
                            algorithms = extensions.Candidates(key.Algorithm);
                            value = algorithms.Length;
                            input = AuthEvent.KeyReady;
                            continue;
                        case AuthMessage.Password:
                            await SubmitPasswordAsync(profile, state, token).ConfigureAwait(false);
                            break;
                        case AuthMessage.PublicKey:
                            signature = algorithms![state.Index];
                            using (var probe = AuthenticationRequest(action, username, signature: signature, key: key!.PublicBlob))
                                await SendAuthenticationAsync(probe.Memory, state, token).ConfigureAwait(false);
                            break;
                        case AuthMessage.SignedKey:
                            using (var request = SignAuthentication(username, signature!, key!))
                                await SendAuthenticationAsync(request.Memory, state, token).ConfigureAwait(false);
                            break;
                        case AuthMessage.Answers:
                            await RespondToChallengeAsync(state, challenge!, token).ConfigureAwait(false);
                            break;
                        case AuthMessage.Interactive:
                        case AuthMessage.None:
                            using (var request = AuthenticationRequest(action, username))
                                await SendAuthenticationAsync(request.Memory, state, token).ConfigureAwait(false);
                            break;
                        case AuthMessage.InvalidPartial: throw SessionProtocolErrors.Invalid(SessionProtocolError.SshPartialProgression);
                        case AuthMessage.RoundLimit: throw SessionProtocolErrors.Connection(SessionProtocolError.SshInteractiveRoundLimit);
                        default: throw SessionProtocolErrors.Invalid(SessionProtocolError.SshAuthenticationReply);
                    }
                }
                catch (SshMethodUnavailableException error) when (action is AuthMessage.Password or AuthMessage.LoadKey)
                {
                    input = error.ForAttempt ? AuthEvent.Unavailable : AuthEvent.Skip;
                    if (error.Reason is { } reason && reason != unavailableReason)
                    {
                        unavailableReason = reason;
                        interaction.CredentialNotice?.Invoke(reason);
                    }
                    continue;
                }

                byte[] packet = await ReadProtocolAsync(token, authenticate: true).ConfigureAwait(false);
                var reply = ReadAuthentication(packet, state, signature, key?.PublicBlob);
                if (action == AuthMessage.Password && reply.Type == AuthEvent.MethodSpecific) Message(reply.Notice.Span);
                challenge = reply.Challenge;
                input = reply.Partial ? AuthEvent.Partial : reply.Type;
                value = reply.Value;
            }
        }
        finally { key?.Dispose(); }
    }

    private async Task StartAuthenticationAsync(AuthDriver state, CancellationToken token)
    {
        using var deadline = new SshRemoteDeadline(token, wait);
        using (var service = AuthenticationRequest(AuthMessage.Service))
            await SendAuthenticationAsync(service.Memory, state, deadline.Token).ConfigureAwait(false);
        ReadAuthentication(await ReadProtocolAsync(deadline.Token, authenticate: false, deadline).ConfigureAwait(false),
            state);
    }

    private async Task<SshPrivateKey> LoadAuthenticationKeyAsync(ConnectionProfile profile, bool alternative, CancellationToken token)
    {
        using VaultSecret material = await AwaitCredentialAsync<VaultSecret>(ct => interaction.RequestPrivateKey!(
            new SshPrivateKeyRequest(destination, profile.SshUsername, profile.SshPrivateKey, alternative), ct),
            static value => value.Dispose(), token).ConfigureAwait(false);
        return SshPrivateKey.FromPkcs8(material.Bytes.Span);
    }

    private async Task SubmitPasswordAsync(ConnectionProfile profile, AuthDriver state, CancellationToken token)
    {
        int attempt = state.Index;
        var request = new SshPasswordRequest(destination, profile.SshUsername, attempt == 1 ? profile.SshPassword : null, attempt);
        using VaultSecret secret = await AwaitCredentialAsync<VaultSecret>(ct => interaction.RequestPassword(request, ct),
            static value => value.Dispose(), token).ConfigureAwait(false);
        CheckCredentialSize(in state, [secret.Bytes.Length]);
        using var password = AuthenticationRequest(AuthMessage.Password, profile.SshUsername, secret.Bytes.Span);
        secret.Dispose();
        await SendAuthenticationAsync(password.Memory, state, token).ConfigureAwait(false);
    }

    private static unsafe SshWriter EncodeAuth(AuthMessage method, SshWriter fields)
    {
        int capacity = fields.Span.Length + 128;
        var packet = new SshWriter(capacity);
        var output = packet.GetOutput(capacity);
        int length;
        fixed (byte* input = fields.Span, destination = output)
            length = Encode(method, input, (nuint)fields.Span.Length, destination, (nuint)capacity);
        if (length <= 0 || length > capacity)
        {
            output.Clear();
            throw new InvalidDataException("Invalid SSH authentication fields.");
        }
        packet.CommitOutput(length);
        return packet;
    }

    private SshWriter SignAuthentication(string username, string algorithm, SshPrivateKey key)
    {
        using var fields = new SshWriter();
        fields.Text(username);
        fields.Text(algorithm);
        fields.String(key.PublicBlob);
        using var signingFields = new SshWriter();
        signingFields.String(exchange.SessionId.Span);
        signingFields.Raw(fields.Span);
        using var input = EncodeAuth(AuthMessage.SigningInput, signingFields);
        fields.String(key.Sign(algorithm, input.Span));
        return EncodeAuth(AuthMessage.SignedRequest, fields);
    }

    private SshWriter AuthenticationRequest(AuthMessage method, string username = "", ReadOnlySpan<byte> secret = default,
        string? signature = null, byte[]? key = null)
    {
        var request = new SshWriter(Encoding.UTF8.GetByteCount(username) + secret.Length + 128);
        using (request)
        {
            if (method != AuthMessage.Service) request.Text(username);
            if (method == AuthMessage.Password) request.String(secret);
            if (method == AuthMessage.PublicKey)
            {
                request.Text(signature!);
                request.String(key);
            }
            return EncodeAuth(method, request);
        }
    }

    private sealed record AuthReply(AuthEvent Type, bool Partial = false,
        SshChallenge? Challenge = null, ReadOnlyMemory<byte> Notice = default, int Value = 0);

    private unsafe AuthReply ReadAuthentication(byte[] packet, in AuthDriver state,
        string? signature = null, byte[]? key = null)
    {
        // Two metadata words and up to 34 (offset, length, echo) entries
        // for the name, instruction and all prompts in a single round.
        int[] info = new int[2 + 34 * 3];
        int status;
        var method = (AuthMessage)state.Action;
        byte[]? algorithm = method == AuthMessage.PublicKey && signature is not null ? Encoding.ASCII.GetBytes(signature) : null;
        fixed (int* values = info)
        fixed (byte* data = packet)
        fixed (byte* name = algorithm)
        fixed (byte* blob = key)
            status = Decode(in state, data, (nuint)packet.Length,
                name, (nuint)(algorithm?.Length ?? 0), blob, (nuint)(key?.Length ?? 0), values);
        var kind = status switch
        {
            -2 => throw SessionProtocolErrors.Invalid(SessionProtocolError.SshPartialProgression),
            < 0 => throw SessionProtocolErrors.Invalid(SessionProtocolError.SshAuthenticationReply),
            _ => (AuthEvent)status
        };
        ReadOnlyMemory<byte> Field(int index) => packet.AsMemory(info[2 + index * 3], info[3 + index * 3]);
        string Prompt(int index) => InertText(VaultContainer.StrictUtf8.GetString(Field(index).Span));
        if (kind == AuthEvent.Failure) return new(kind, Partial: info[1] != 0, Value: info[0]);
        if (kind is AuthEvent.ServiceAccepted or AuthEvent.Success) return new(kind);
        if (kind != AuthEvent.MethodSpecific) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshAuthenticationReply);
        if (method == AuthMessage.Password) return new(kind, Notice: Field(0));
        if (method == AuthMessage.PublicKey) return new(kind);
        var prompts = new SshPrompt[info[0]];
        for (int i = 0; i < prompts.Length; i++)
            prompts[i] = new SshPrompt(Prompt(i + 2), info[4 + (i + 2) * 3] != 0);
        return new(kind, Challenge: new SshChallenge(destination, Prompt(0), Prompt(1), prompts), Value: info[0]);
    }
}
