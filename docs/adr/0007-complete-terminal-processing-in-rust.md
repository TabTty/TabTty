---
status: accepted
---

# Keep terminal processing and retained state in Rust

The [Rust session](0006-order-session-operations-in-rust.md) uses the same
terminal engine for all supported encodings, resize and reflow, both screens,
recording and observation. A single authority for terminal semantics keeps
replies, cell positions, input modes and retained history consistent through
these operations and while a disconnected tab is still readable.

Rust integrates strict Win32 and Windows ICU conversion, interprets VT
sequences, applies display edits and produces bounded results. Admission
and execution share interpretation rules. Reserve capacity before mutation.
C# copies native views before releasing the operation and uses owned snapshots
for asynchronous readers. Neither resource pressure nor a missing DLL selects
a managed terminal engine.

The dependency exception covers Rust and its standard library. The terminal
crate uses no third-party crates. Ship the native library with its notices
and build manifest. The managed assembly embeds the build record so that
startup can verify the library digest and layout sizes before use. Report
missing or mismatched libraries explicitly.
See [native terminal operations](../specification/native-terminal-core.md)
and [recording formats](0012-record-payload-text-and-display-results.md).
