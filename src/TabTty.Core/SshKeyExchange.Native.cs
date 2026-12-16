using System.Runtime.InteropServices;
using System.Security.Cryptography;

namespace TabTty.Core;

internal sealed partial class SshKeyExchange
{
    // ABI 25. The Rust exchange owns ordering, strict KEX, the guessed
    // packet and the two independent NEWKEYS boundaries. The adapter
    // acknowledges each requested action only after it has succeeded.
    [StructLayout(LayoutKind.Sequential)]
    private struct ExchangeFlow
    {
        public ExchangeAction Action;
        public uint Expected;
        public ExchangeFlags Flags;
        public uint Remaining;
    }

    [Flags]
    private enum ExchangeFlags : uint { Strict = 1, DiscardGuess = 2, Initial = 4, InFlight = 8 }
    private enum ExchangeAction
    {
        NegotiationFailed = -1, ProofFailed = -2, SendInit = 1, Read, Negotiate,
        SendPublic, Verify, SendNewKeys, InstallTransmit, InstallReceive, Dispatch, Done
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_kex_step")]
    private static extern ExchangeAction Advance(ref ExchangeFlow flow, uint message, uint length,
        uint receivedSequence, ExchangeFlags flags);

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_kex_message")]
    private static extern unsafe int EncodeExchange(ExchangeAction action, ExchangeFlags flags,
        byte* cookie, byte* input, nuint length, byte* output, nuint capacity);

    private SshWriter BuildInit(bool initial)
    {
        Span<byte> cookie = stackalloc byte[16];
        OpenSsl.Fill(cookie);
        return ExchangeMessage(ExchangeAction.SendInit, System.Text.Encoding.ASCII.GetBytes(string.Join(',', hostSignatures)),
            initial ? ExchangeFlags.Initial : 0, cookie);
    }

    private static unsafe SshWriter ExchangeMessage(ExchangeAction action, ReadOnlySpan<byte> input = default,
        ExchangeFlags flags = 0, ReadOnlySpan<byte> cookie = default)
    {
        if (!cookie.IsEmpty && cookie.Length != 16) throw new ArgumentException(nameof(cookie));
        int capacity = checked(input.Length + (action == ExchangeAction.SendInit ? 1024 : 16));
        var packet = new SshWriter(capacity);
        fixed (byte* random = cookie)
        fixed (byte* bytes = input)
        fixed (byte* output = packet.GetOutput(capacity))
        {
            int length = EncodeExchange(action, flags, random, bytes, (nuint)input.Length, output, (nuint)capacity);
            return packet.CommitMessage(length, capacity, SessionProtocolError.SshNegotiation);
        }
    }

    public async Task<SshHostKey> ExchangeAsync(CancellationToken token, byte[]? first = null,
        Func<byte[], CancellationToken, ValueTask>? processInFlight = null, Task<byte[]>? pendingRead = null)
    {
        bool initial = sessionId is null;
        var flags = initial ? ExchangeFlags.Initial : strict ? ExchangeFlags.Strict : 0;
        if (processInFlight is not null) flags |= ExchangeFlags.InFlight;
        var flow = new ExchangeFlow();
        using var clientInit = BuildInit(initial);
        using var transmit = new SshTrafficKeys();
        using var receive = new SshTrafficKeys();
        SshAgreement? agreement = null;
        Negotiation choice = null!;
        byte[] serverInit = [], hostBlob = [], exchangeHash = [], packet = [];
        uint length = 0;
        try
        {
            while (true)
            {
                token.ThrowIfCancellationRequested();
                var action = Advance(ref flow, length == 0 ? 0u : packet[0], length, packets.ReceivedSequence, flags);
                flags = 0;
                length = 0;
                switch (action)
                {
                    case ExchangeAction.SendInit:
                        await packets.SendAsync(clientInit.Memory, token).ConfigureAwait(false);
                        break;
                    case ExchangeAction.Read:
                        // A discarded guess or dispatched packet must not span the next read.
                        packet = [];
                        packet = first ?? (pendingRead is null
                            ? await packets.ReadAsync(token).ConfigureAwait(false)
                            : await pendingRead.WaitAsync(token).ConfigureAwait(false));
                        first = null;
                        pendingRead = null;
                        length = (uint)packet.Length;
                        break;
                    case ExchangeAction.Dispatch:
                        await processInFlight!(packet, token).ConfigureAwait(false);
                        break;
                    case ExchangeAction.Negotiate:
                        serverInit = packet;
                        choice = NativeSshNegotiation.Choose(clientInit.Span, serverInit);
                        if (choice.Strict) flags |= ExchangeFlags.Strict;
                        if (choice.DiscardGuess) flags |= ExchangeFlags.DiscardGuess;
                        break;
                    case ExchangeAction.SendPublic:
                        strict = flow.Flags.HasFlag(ExchangeFlags.Strict);
                        agreement = new SshAgreement(choice.Exchange);
                        using (var request = ExchangeMessage(action, agreement.PublicKey))
                            await packets.SendAsync(request.Memory, token).ConfigureAwait(false);
                        break;
                    case ExchangeAction.Verify:
                        (hostBlob, exchangeHash) = NativeSshExchange.Complete(agreement!, choice.Host, serverVersion!,
                            clientInit.Span, serverInit, sessionId, packet, transmit, receive);
                        serverInit = [];
                        packet = [];
                        sessionId ??= exchangeHash.ToArray();
                        break;
                    case ExchangeAction.SendNewKeys:
                        using (var newKeys = ExchangeMessage(action))
                            await packets.SendAsync(newKeys.Memory, token).ConfigureAwait(false);
                        break;
                    case ExchangeAction.InstallTransmit:
                        transmit.Install(packets, true, strict, choice.Outgoing, choice.OutgoingMac);
                        break;
                    case ExchangeAction.InstallReceive:
                        receive.Install(packets, false, strict, choice.Incoming, choice.IncomingMac);
                        break;
                    case ExchangeAction.Done:
                        return FinishExchange(choice, hostBlob);
                    case ExchangeAction.NegotiationFailed:
                        throw SessionProtocolErrors.Invalid(SessionProtocolError.SshNegotiation);
                    default:
                        throw SessionProtocolErrors.Invalid(SessionProtocolError.SshExchangeProof);
                }
            }
        }
        catch (InvalidDataException error) when (SessionProtocolErrors.Code(error) is null)
        {
            throw SessionProtocolErrors.Invalid(SessionProtocolError.SshExchangeProof, error);
        }
        finally
        {
            agreement?.Dispose();
            CryptographicOperations.ZeroMemory(exchangeHash);
        }
    }
}
