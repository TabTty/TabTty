# TabTty test boundaries

Exercise the operations used by application callers. Use independent bytes,
snapshots and file observations as expected results. Keep focused checks
separate from the [formal workloads](resources-and-validation.md).

## S1. Terminal output

[TerminalOutput](../../src/TabTty.Core/TerminalOutput.cs) receives terminal
payload bytes and their source. For example, receive `E3 81` and then `82`
from one UTF-8 source. The first snapshot is empty and the second contains
exactly `あ`. Check separate source state, graphemes, cell widths, VT changes
and scrollback at the same boundary. Check protocol framing, recording files
and WPF drawing separately.

Run the Core executable with `--native-bundle-probe` in a fresh process.
A matching library must open a terminal. A missing or mismatched library
must fail even if the external manifest matches the substituted library.
This tests the application and native pairing. The package checker separately
verifies all files, and UI tests check localized error presentation.

## Application requests and failures

The App tests forward the requests parsed from the command line. Check
argument order, paths, edit intent and rejection of malformed messages at
the sender and receiver boundary. Real pipe peer checks require separate
processes. Use `--macro-launch` for launch review and `--session-error-localization`
for typed protocol and recording failures in both languages.

Use the [Windows build](implementation-readiness.md#build-on-windows) and
[session commands](rust-session-validation.md) to select a focused scenario.
A failed check returns a nonzero exit code.
