---
status: accepted
---

# Order each terminal session's operations in Rust

One Rust session orders terminal payload, authorized input, generated replies,
local echo, geometry and recording boundaries. It also owns the protocol state
for SSH, Telnet and serial connections. Keeping these decisions together makes
a negotiation change take effect at the correct byte and gives each recording
part a precise cutoff even when a character spans two parts.

The C# application resolves profiles, obtains permission and credentials,
coordinates tabs, and owns the recording files and WPF presentation. Its
adapters submit operations and deliver results for the originating connection
attempt. A late completion cannot enter a reconnected session. A slow file
write or repaint does not own the order of terminal operations.

See [session ownership and lifecycle](../specification/session-and-recording.md#ownership-and-lifecycle),
[terminal state](0007-complete-terminal-processing-in-rust.md) and
[recording formats](0012-record-payload-text-and-display-results.md).
