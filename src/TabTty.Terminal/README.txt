TabTty Rust terminal core

The Rust terminal model owns source decoding, VT execution, screen buffers,
retained history, input encoding and the effects for all three log formats.
DATA and stderr have separate decoder and parser state. Local echo uses UTF-8.
The supported legacy mappings use Win32 or Windows ICU. JIS designations and
character conversion use Windows ICU.

Rust owns the session protocols and orders operations within each session.
The application owns recording-file writes, presentation, and AI authorization
and publication. Native history supplies stable row anchors, bounded Unicode
slices, and proofs that detect changes to retained text, including edits
that restore prior text.

Resource admission

- tc_create_required and tc_preflight estimate charged capacity before model
  creation and terminal operations. The adapter reserves the estimate and sets
  the limit. Execution checks the admitted operation before making changes.
- Resize builds a private plan. The adapter prepares both the displayed and
  receive-only plans before applying either geometry change when Text recording
  is configured.
- An over-limit recording effect reports refusal separately from terminal
  updates and replies. The recording owner ends the affected part.
- Snapshot estimates include the immutable copy and the allowance for expanded
  UI cells. History text is copied only for the admitted slice.
- After each operation, the adapter reconciles its charge to tc_quota_bytes.
  Whole-process memory is measured separately from the terminal quota.

C ABI

The library is tabtty_terminal.dll with the cdecl calling convention.
See src/ for exports and repr(C) layouts and eng/TerminalBundle.props for the
required files. TabTty.Core.dll embeds the terminal build record. The loader
checks the structure sizes and SHA-256 of the app-local DLL before loading it.
The application checks the pairing at startup. All Rust imports share the
verified handle.

tc_part_begin and tc_part_end coordinate the display and receive-only
models. The end request identifies the part that owns the recording.
tc_receive_plan copies Raw bytes with their part number before checking
display and Text resource limits. Local echo does not enter Raw recording.

Operation numbers for tc_preflight

- 0 receive
- 1 complete receive
- 2 flush Text recording
- 3 snapshot

Source numbers are 0 for DATA, 1 for stderr, and 2 for local echo. Feed flags
use bits 0 and 1 for Terminal and Text recording and bit 2 for the receive
observer. Part operations use bit 0 for Terminal, bit 3 for Raw and a separate
receive-only model for Text. The feed reply queue count starts at bit 8.

A model's caller serializes operations. Effect, snapshot, and history row views
borrow native data. The adapter finishes reading or copies those views while
it owns the terminal gate. Asynchronous consumers own their copied results.
Close a model with tc_destroy and discard resize plans with tc_resize_drop.
