TabTty Rust terminal core

The Rust terminal model owns source decoding, VT execution, screen buffers,
retained history, input encoding and the effects for all three log formats.
Each input owns its decoder, VT parser and last graphic for REP. Local echo
uses UTF-8. SSH DATA and stderr have independent current character sets.
Serial and Telnet input share the current DEC character set with local echo.
Each screen has one saved cursor including the character set. The supported
legacy mappings use Win32 or Windows ICU. JIS designations and character
conversion use Windows ICU.

Rust owns the session protocols and orders operations within each session.
The application owns recording-file writes, presentation, and AI authorization
and publication. Native history supplies stable row anchors, bounded Unicode
slices, and proofs that detect changes to retained text, including edits
that restore prior text.

Resource admission

- tc_create_required and tc_preflight estimate charged capacity before model
  creation and terminal operations. The adapter reserves the estimate and sets
  the limit. Execution checks the admitted operation before making changes.
- Resize prepares one display plan including staged Terminal effects. Check
  its basis before applying it. Discarding it leaves live state unchanged.
  Text reads resolved received characters and operations before display edits.
  It needs no screen, scrollback, second interpreter or resize plan.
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

tc_part_begin starts one recording interval for all selected formats.
For an orderly cutoff with Text or Terminal, call tc_part_end_required
with the active owner and formats. On success, reserve the reported peak
capacity and call tc_part_end with abort = 0. For Raw alone, call
tc_part_end with abort = 0 directly. To discard unsubmitted recording
output after a failure, call tc_part_end with abort = 1 without a reservation.

tc_part_end checks the owner and formats before applying the request.
Both end calls return 0 for an active match, -1 for an already inactive
interval, or a positive error code for rejection. The adapter publishes
effects only when tc_part_end returns 0. An inactive end leaves terminal
modes and the layout generation unchanged.

tc_receive_plan copies Raw bytes with their part number before checking
display and Text resource limits. Local echo contributes no Raw or Text
payload. The next received character reflects the current character set.

tc_input_key determines both wire bytes and possible echo. tc_input_progress
checks ordinary input progress. For paste, tc_transmit_boundaries maps
encoded byte ends to source offsets independently of progress.

Operation numbers for tc_preflight

- 0 receive (tc_feed)
- 1 complete receive (tc_complete)
- 3 snapshot (tc_snapshot)

Receive completion leaves the recording interval active until tc_part_end.
The C# writer handles ordinary file flushes without calling the terminal.

Source numbers are 0 for DATA, 1 for stderr, and 2 for local echo. Display
feed flags use bit 0 for Terminal and bit 2 for the receive observer. Reject
bit 1 before mutating the display. In the separate part format mask, bit 0
selects Terminal, bit 1 selects Text and bit 3 selects Raw. The feed reply
queue count starts at bit 8.

A model's caller serializes operations. Effect, snapshot, and history row views
borrow native data. The adapter finishes reading or copies those views while
it owns the terminal gate. Asynchronous consumers own their copied results.
Close a model with tc_destroy and discard resize plans with tc_resize_drop.
