using System.Runtime.InteropServices;
using System.Text;

namespace TabTty.Core;

internal enum ExtensionPhase : uint { Prompt, ServiceReply, AuthenticationReply }
internal enum ControlPhase : uint { Transport, Authentication, Connected, Opening, Approval, StartupApproval }
internal enum ControlAction
{
    InvalidChannel = -2, Invalid, Pass, Ignore, Message, Disconnect, Respond, Hold, StartupClosed, Rekey, GlobalReply, Extension, PromptLimit, ApprovalLimit
}

internal static unsafe class NativeSshControl
{
    // Offsets borrow the caller's packet. Copy a reply before deferring it across a rekey.
    [StructLayout(LayoutKind.Sequential)]
    internal struct Result
    {
        private int offset, length;
        private fixed byte reply[17];

        internal readonly ReadOnlySpan<byte> Body(byte[] packet) => packet.AsSpan(offset, length);

        internal byte[] CopyReply()
        {
            fixed (byte* data = reply)
                return new ReadOnlySpan<byte>(data, 17)[..length].ToArray();
        }
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_control")]
    private static extern ControlAction Decode(byte* packet, nuint length, ControlPhase phase, out Result result);

    internal readonly record struct Decoded(ControlAction Action, Result Fields);

    internal static Decoded Read(byte[] packet, ControlPhase phase)
    {
        fixed (byte* data = packet)
        {
            var action = Decode(data, (nuint)packet.Length, phase, out var fields);
            return new(action, fields);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct ReplyBudget
    {
        private uint used, exhausted;
        internal readonly bool CanRead => exhausted == 0;
    }

    [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_can_queue_approval")]
    private static extern int CanQueueApproval(int count);

    internal static void CheckApprovalCapacity(int count)
    {
        if (CanQueueApproval(count) == 0)
            throw SessionProtocolErrors.Limit(SessionProtocolError.SshApprovalLimit);
    }

    [StructLayout(LayoutKind.Sequential)]
    internal struct Extensions
    {
        private uint stage, signatures;


        [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_signature_at")]
        private static extern int SignatureAt(in Extensions state, byte* key, nuint length, nuint index, byte* output, nuint capacity);

        [DllImport("tabtty_terminal", EntryPoint = "tc_ssh_reply")]
        private static extern ControlAction Receive(ref Extensions state, ref ReplyBudget budget,
            byte* packet, nuint length, ExtensionPhase phase, ControlPhase control, uint pending, out Result fields);

        internal Decoded Read(byte[] packet, ref ReplyBudget budget, ExtensionPhase phase, ControlPhase control, int pending = 0)
        {
            fixed (byte* data = packet)
            {
                var action = Receive(ref this, ref budget, data, (nuint)packet.Length, phase, control, (uint)pending, out var fields);
                return new(action, fields);
            }
        }

        internal readonly string[] Candidates(string algorithm)
        {
            byte[] key = Encoding.ASCII.GetBytes(algorithm);
            byte* output = stackalloc byte[64];
            List<string> names = [];
            fixed (byte* data = key)
            {
                while (true)
                {
                    int size = SignatureAt(in this, data, (nuint)key.Length, (nuint)names.Count, output, 64);
                    if (size == 0) return names.ToArray();
                    if (size is < 0 or > 64) throw SessionProtocolErrors.Invalid(SessionProtocolError.SshControlMessage);
                    names.Add(Encoding.ASCII.GetString(output, size));
                }
            }
        }
    }
}
