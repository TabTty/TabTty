---
status: accepted
---

# Keep terminal processing and retained state in Rust

The [Rust session](0006-order-session-operations-in-rust.md) uses the same
terminal engine for all supported encodings, resize and reflow, both screens,
recording and observation. A single authority for terminal semantics keeps
replies, cell positions, input modes and retained history consistent through
these operations and while a disconnected tab is still readable.

One live terminal model per session resolves each ordinary received character
and encodes it in UTF-16 once. Text and the display use the same units before
screen edits or storage limits. This keeps line drawing consistent through local
echo, screen changes and recording pauses. Each screen owns one saved cursor,
including the character set, so a save on the alternate screen cannot
overwrite the normal screen's save. The [character set rules](../specification/terminal-and-encodings.md#terminal-character-sets-and-saved-cursors)
distinguish that saved value from each input's current state. Admission can
simulate the same transitions in isolation without changing the live model.
See the [basis for saving and restoring character sets](../research/terminal-character-sets.md).

Rust integrates strict Win32 and Windows ICU conversion, interprets VT
sequences, applies display edits and produces bounded results. Admission
and execution share interpretation rules. Reserve capacity before mutation.
C# copies native views before releasing the operation and uses owned snapshots
for asynchronous readers. Its [recording writer](0012-record-payload-text-and-display-results.md)
applies the file encoding after the terminal has determined the content.
Neither resource pressure nor a missing DLL selects
a managed terminal engine.

The dependency exception covers Rust and its standard library. The terminal
crate uses no third-party crates. Ship the native library with its notices
and build manifest. The managed assembly embeds the build record so that
startup can verify the library digest and layout sizes before use. Report
missing or mismatched libraries explicitly.
See [native terminal operations](../specification/native-terminal-core.md)
and [recording formats](0012-record-payload-text-and-display-results.md).
