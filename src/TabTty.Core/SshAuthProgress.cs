using System.Runtime.InteropServices;
using AuthMessage = TabTty.Core.SshSessionWire.AuthMessage;

namespace TabTty.Core;

// Progress belongs to one authentication attempt and never retains credentials.
internal static class SshAuthProgress
{
    internal static AuthMessage Method(string method) => method switch
    {
        "password" => AuthMessage.Password,
        "publicKey" => AuthMessage.PublicKey,
        "keyboardInteractive" => AuthMessage.Interactive,
        _ => AuthMessage.None
    };

    [StructLayout(LayoutKind.Sequential)]
    internal struct State
    {
        public int Passwords, Probes, StageProbe, Conversations, Rounds, Stages, Signed, PasswordUsed, KeyUsed, ChangeRequired;
    }
}
