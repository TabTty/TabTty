namespace TabTty.Core;

// Keep the exception type for stream consumers and attach a stable code for localization.
internal enum SessionProtocolError
{
    TerminalReplyLimit,
    TerminalReplyTimeout,
    SshAuthenticationReply,
    SshInteractiveRoundLimit,
    SshPasswordLimit,
    SshInteractiveAnswerLimit,
    SshPartialProgression,
    SshRemoteDisconnect,
    SshChannelFrame,
    SshControlMessage,
    TelnetMetadataLimit,
    TelnetControlLimit,
    TelnetCommand,
    TelnetIncomplete,
    TelnetSubnegotiation,
    TelnetTooLong,
    SshPasswordChange,
    SshAuthenticationFailed,
    SshExchangeProof,
    SshInvalidIdentification,
    SshPacketProtection,
    SshPacketFraming,
    SshNoKeyExchange,
    SshNoHostSignature,
    SshNoOutgoingCipher,
    SshNoIncomingCipher,
    SshNoOutgoingMac,
    SshNoIncomingMac,
    SshNoOutgoingCompression,
    SshNoIncomingCompression,
    SshNegotiation,
    SshChannelWindow,
    SshChannelClosed,
    SshStartupRefused,
    SshLivenessFailed,
    SshApprovalLimit,
    SshControlLimit,
    SshAuthenticationInputEncoding,
    TerminalInputEncoding,
}

internal static class SessionProtocolErrors
{
    private static readonly Dictionary<SessionProtocolError, string> Descriptions = new()
    {
        [SessionProtocolError.TerminalReplyTimeout] = "The terminal reply timed out.",
        [SessionProtocolError.TerminalReplyLimit] = "Terminal reply queue exceeds its size limit.",
        [SessionProtocolError.TerminalInputEncoding] = "The input text cannot be sent using the selected encoding.",
        [SessionProtocolError.SshAuthenticationReply] = "Invalid SSH authentication reply.",
        [SessionProtocolError.SshAuthenticationInputEncoding] = "The SSH authentication input contains invalid characters.",
        [SessionProtocolError.SshPasswordLimit] = "The SSH password exceeds its size limit.",
        [SessionProtocolError.SshInteractiveAnswerLimit] = "SSH keyboard-interactive response exceeds its size limit.",
        [SessionProtocolError.SshInteractiveRoundLimit] = "SSH keyboard-interactive exceeded its round limit.",
        [SessionProtocolError.SshPartialProgression] = "Invalid SSH partial authentication progression.",
        [SessionProtocolError.SshRemoteDisconnect] = "The SSH server disconnected.",
        [SessionProtocolError.SshControlMessage] = "Invalid SSH control message.",
        [SessionProtocolError.SshChannelFrame] = "Invalid SSH channel frame.",
        [SessionProtocolError.TelnetMetadataLimit] = "The Telnet receive metadata budget was exhausted.",
        [SessionProtocolError.TelnetControlLimit] = "The Telnet control reply budget was exhausted.",
        [SessionProtocolError.TelnetCommand] = "Malformed Telnet command.",
        [SessionProtocolError.TelnetIncomplete] = "Incomplete Telnet command.",
        [SessionProtocolError.TelnetSubnegotiation] = "Malformed Telnet subnegotiation.",
        [SessionProtocolError.TelnetTooLong] = "Telnet subnegotiation exceeds its size limit.",
        [SessionProtocolError.SshPasswordChange] = "The SSH server requires a password change.",
        [SessionProtocolError.SshAuthenticationFailed] = "SSH authentication failed or requires an unavailable method.",
        [SessionProtocolError.SshExchangeProof] = "Invalid SSH key exchange reply or host signature.",
        [SessionProtocolError.SshInvalidIdentification] = "Unsupported SSH identification.",
        [SessionProtocolError.SshPacketProtection] = "SSH packet protection failed.",
        [SessionProtocolError.SshPacketFraming] = "Invalid SSH packet framing.",
        [SessionProtocolError.SshNoKeyExchange] = "No compatible SSH key exchange algorithm.",
        [SessionProtocolError.SshNoHostSignature] = "No compatible SSH host signature algorithm.",
        [SessionProtocolError.SshNoOutgoingCipher] = "No compatible SSH outgoing cipher algorithm.",
        [SessionProtocolError.SshNoIncomingCipher] = "No compatible SSH incoming cipher algorithm.",
        [SessionProtocolError.SshNoOutgoingMac] = "No compatible SSH outgoing MAC algorithm.",
        [SessionProtocolError.SshNoIncomingMac] = "No compatible SSH incoming MAC algorithm.",
        [SessionProtocolError.SshNoOutgoingCompression] = "No compatible SSH outgoing compression algorithm.",
        [SessionProtocolError.SshNoIncomingCompression] = "No compatible SSH incoming compression algorithm.",
        [SessionProtocolError.SshNegotiation] = "Invalid SSH algorithm negotiation.",
        [SessionProtocolError.SshChannelWindow] = "Invalid SSH channel window or packet limit.",
        [SessionProtocolError.SshChannelClosed] = "The SSH channel is closed.",
        [SessionProtocolError.SshStartupRefused] = "The SSH server refused terminal startup.",
        [SessionProtocolError.SshControlLimit] = "The SSH control message limit was reached.",
        [SessionProtocolError.SshApprovalLimit] = "Too many SSH host keys are awaiting approval.",
        [SessionProtocolError.SshLivenessFailed] = "The SSH server did not respond to liveness checks.",
    };

    internal static ResourceLimitException Limit(SessionProtocolError code) =>
        Classify(new ResourceLimitException(Descriptions[code]), code);

    internal static InvalidDataException Invalid(SessionProtocolError code, Exception? cause = null) =>
        Classify(new InvalidDataException(Descriptions[code], cause), code);

    internal static IOException Connection(SessionProtocolError code) =>
        Classify(new IOException(Descriptions[code]), code);

    internal static System.Text.EncoderFallbackException EncodingFailure(SessionProtocolError code) =>
        Classify(new System.Text.EncoderFallbackException(Descriptions[code]), code);

    internal static System.Security.Cryptography.CryptographicException ProtectionFailure(Exception? cause = null) =>
        Classify(new System.Security.Cryptography.CryptographicException(Descriptions[SessionProtocolError.SshPacketProtection], cause),
            SessionProtocolError.SshPacketProtection);

    private static T Classify<T>(T error, SessionProtocolError code) where T : Exception
    {
        error.Data[typeof(SessionProtocolError)] = code;
        return error;
    }

    internal static SessionProtocolError? Code(Exception error) =>
        error.Data[typeof(SessionProtocolError)] is SessionProtocolError code ? code : null;
}
