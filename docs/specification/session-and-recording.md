# Session, input, and recording contract

The [Rust session validation report](rust-session-validation.md) identifies
the candidate, measured behavior and outstanding device and release checks.

> Accepted logging update, 2026-12-10: [Text](text-log-format.md) records the
> receive stream with printable control markers. [Terminal](terminal-log-format.md)
> records unwritten normal-screen content and whole alternate-screen snapshots
> in UTF-16 LE with BOM, including enabled local echo. LF, orderly stop and
> alternate entry drain all pending normal content. Qualifying retirement and
> a count above the enabled threshold use the last window-height physical rows
> of combined scrollback and normal-screen content at the current terminal width.
> If all unwritten content lies inside this bottom-aligned viewport, emit it all.
> Otherwise emit unwritten content that retires or lies outside the viewport and
> keep unwritten survivors inside it pending. Actual pane scrolling has no effect.
> Alternate exit/stop saves the whole alternate display.
> Historical edited-row Text rules below are neither the new Text oracle nor
> automatically Terminal requirements. Both new contracts are settled but not
> implemented or validated by this documentation change.

The [connection migration](https://github.com/TabTty/TabTty/issues/294)
assigns the transport, terminal semantics and per-session operation order to
Rust. C# owns recording files and their actual I/O, user authorization,
cross-tab coordination and WPF. The Begin/Cutoff/Abort recording-interface design, including
activation failure, repeated operations, cancellation, and stale-owner rules,
is confirmed through Q5. Parser rule sharing is confirmed through Q8. The
[closure design](tab-and-window-closure.md) records accepted Q9-Q11 and Q13,
including automatic closure's alignment with explicit closure. Q12a accepts
ordinary same-target transfer completion without restarting a close confirmation;
Q12b accepts a later window-close request joining an existing tab closure and
handling the remaining tabs with required confirmation, without duplicate work
or a user retry. Q14 accepts the exceptional changed-target outcome and confirms
candidate 3's final shared understanding. All three designs are ready for
separately requested implementation; this review performed no implementation,
prototyping, or runtime validation.

Specification baseline, 2026-11-10. This document completes internal ordering
under the accepted interview decisions; it does not authorize implementation.
Read with `../drafts/connection-profiles-issue.md` and
`../drafts/receive-logging-issue.md`. Their user-visible policies remain binding.

## Ownership and lifecycle

One application coordinator owns windows, registrations, the selected vault,
and admission budgets. One session owns its immutable connection snapshot,
transport, receive sources, terminal models, input queue, and recording group.
A terminal tab represents that owner through one or more same-session panes,
under accepted Q165/Q170/Q172 (2026-11-13). Additional panes do not create new
transports, receive pipelines, input owners, or recording groups. Broadcast
input addresses a selected tab's session once, irrespective of its pane count.
Moving the tab never transfers transport or file ownership. The remaining
split-view interactions are consolidated in
[broadcast and split views](broadcast-and-split-views.md), confirmed in Q199.
The decision history is tracked in `../drafts/broadcast-and-split-issue.md`.
Every connection attempt has a unique generation. Reconnect creates a fresh
generation and terminal state and opens a new recording part when enabled.
Late results carry their original generation and can only release original resources.

An SSH session's generation also owns its on-demand
[SFTP channel](file-transfer.md#ssh-and-sftp-channel). Moving the terminal tab
preserves that channel and its transfer work. Disconnect invalidates the
generation and stops file work. Explicitly opening transfer after reconnect
uses the new generation.

The session states are PreparingProfile, PreparingLogs, Connecting,
Authenticating (SSH only), StartingTerminal (SSH only), Connected,
Disconnecting, and Disconnected. Local dialogs suspend only the applicable
deadline, not the remote peer. Cancellation invalidates the attempt before
cleanup. No transition replays input or implicitly reconnects. Telnet becomes
Connected after TCP connection, serial after successful open/configuration,
SSH after successful session-channel, PTY, and shell replies. Early SSH terminal
payload is processed while startup is pending.

Use one ordered state reducer per session, without a requirement for one OS
thread per session. Transport chunks, completed input/echo actions, resize,
recording boundaries, EOF, and close actions enter this reducer. Assign an
increasing event ordinal at admission. UI rendering consumes immutable snapshots;
receive processing never waits for a rendered frame, search, or highlighting.
Independent sessions are scheduled fairly.

### Terminal-payload transport ownership

Q4-Q6 of the
[whole-codebase architecture interview](../drafts/whole-codebase-architecture-deepening.md#2-terminal-payload-transport-ownership)
confirm named complete Start, Send prepared input, Apply committed geometry and
Disconnect operations. Bind one typed, awaited receive consumer and access to
current committed geometry before transport I/O. The transport does not construct
or depend on a concrete `TerminalSession`, and callers do not perform a public
read/acknowledge recipe. Operation names remain illustrative.

The Rust transport owns protocol framing/negotiation, startup, wire representation
of geometry, and readiness, negotiated-echo, receive-EOF and closure facts. The
application grants input permission. The Rust session orders authorized input,
received payload, recording boundaries, local echo and committed geometry.
Rust owns character encoding, VT interpretation,
terminal state, reflow and recorded content. Telnet IAC/NVT conversion is framing;
negotiated remote echo is an ordered fact combined with session local-echo policy.
SFTP and transport-specific actions retain dedicated operations. Existing
authentication, host-trust and secret owners remain unchanged.

Prepare the session and selected recordings before startup. Process legitimate
early SSH output before PTY/shell readiness, preserving source and receive order;
readiness cannot overtake preceding consumption. Startup refusal, timeout or
cancellation preserves earlier output and drains already-admitted delivery in
its original generation before the final closed fact, subject to the failure
rules below. One transport owns one startup attempt; overlapping requests join
it and failure never restarts it. Telnet and serial retain their existing
readiness definitions.

The consumer receives one ordered, nonrecursive payload/fact callback at a time.
Payload completion follows Rust processing, separately accounted recording
admission or its narrow failure, bounded admission of generated replies, and
release of the received allocation. Only then is consumption credit eligible;
copying into another pending receive queue is insufficient. It does not wait for
reply transmission, disk flush or painting. Payload memory cannot outlive the
callback without separately admitted ownership. Protocol control must progress
independently under bounded accounting for outstanding reads, advertised credit,
payload, source metadata and control work, including many tiny messages. Use
recoverable backpressure or the existing affected-session resource-failure
policy, never unbounded queues or silent loss. Hold no transport lock across
consumer code, and do not occupy the session reducer across remote-credit,
rekey, startup or I/O waits. A callback cannot await work whose completion needs
that callback or a later delivery; EOF/closed callbacks commit their ordered
facts without awaiting aggregate lifecycle completion.

Send accepts session-authorized encoded input and complete-unit boundaries.
Transport framing/segmentation does not take over encoding, paste pacing or
local echo. Results distinguish rejection, admitted but unsent work, definitely
submitted complete units and a partial/uncertain suffix. Complete-unit results
arrive promptly for echo and pacing; local submission does not prove remote
receipt, and uncertain data is never replayed. Geometry comes from the current
session commitment: PTY startup must not use a stale factory snapshot after a
long dialog. Coalesce startup changes and notify the latest permitted dimensions
without holding the reducer until readiness. Supersession, serial's lack of a
wire notification and failure remain distinguishable; notification does not
prove remote rendering.

Receive EOF finalizes only its direction once and preserves permitted reverse
input and recording-part ownership. Closure supplies the final receive cutoff
if EOF did not arrive. Cancelling observation leaves accepted work running.
Stop Paste or explicit send cancellation follows the scalar/codec-safe stopping
rule below and healthy codec/bracket cleanup without invalidating the generation. Attempt
cancellation or Disconnect invalidates the attempt, prevents new input/readiness
and joins one shutdown, cancelling unsent work. SSH permits up to two seconds of
peer-close grace: continue processing valid output until channel closure or protocol/transport
termination. The local request alone is not the receive cutoff, and late socket
bytes after protocol termination are not terminal payload.

Bounded immutable outcomes/status distinguish operation completion, pending
delivery and actual release. Issued I/O, buffers, handles and charges remain
owned until actual completion; pending delivery ownership must also settle.
Late callbacks/results stay with their original generation and cannot activate
or mutate its replacement. Consumer failure after partial application stops
ordinary delivery without replay or atomic-rollback claims. Independent status
reports the failure even if no closed callback can be accepted; preserve safe
output, report incomplete capture and settle pending ownership without false
consumption credit. Recording-only failure preserves valid terminal effects
and replies. Part preparation or first payload write failure ends the connection
under the [recording lifecycle](#recording-state-and-boundaries). Other recording
failures preserve a healthy transport. Candidate 1's recording owner independently
retains finalization, drain, continued-waiting and explicit-loss decisions;
transport release does not claim recording or retained-output release.

Inside this transport seam, the accepted
[shared SSH channel contract](transports-and-authentication.md#shared-ssh-channel-ownership)
concentrates channel state, credit, request replies and cleanup for terminal and
SFTP. Terminal startup combines protocol success with successful prior-delivery
settlement and the current unstopped generation before publishing readiness.
Protocol progress remains independent of that consumer. Channel release does
not change this section's session/Rust/recording ownership or terminal close
grace, and does not release upper-owner resources by implication.

This design is ready for separately requested implementation, under the accepted
[complete-operation contract](../drafts/whole-codebase-architecture-deepening.md#complete-operation-contract-accepted-in-q6)
and [verification plan](../drafts/whole-codebase-architecture-deepening.md#candidate-2-verification-plan).
Verify the ordinary interface with real session ordering/Rust and controlled
I/O/time adapters, retaining independent protocol vectors and real peer/device
integration. The review performed no implementation, prototyping or runtime
validation; the verification plan is required future work.

## Receive and display operations

For [Raw](https://github.com/TabTty/TabTty/issues/299), the Rust session
determines which original bytes belong to the active recording interval
in the same ordered operation that accepts the terminal payload. This happens
after protocol processing and before character decoding. Preserve SSH terminal
DATA and stderr in message order, use Telnet bytes after IAC, option and NVT
processing, and use received serial bytes directly. Authentication, protocol
messages, and SFTP channel data and stderr stay outside the terminal parser
and all session logs.

When Raw is selected, Rust delivers each eligible byte once in receive order
through the managed adapter. Include remote echo, control bytes and malformed
or incomplete sequences. Exclude local echo. Raw delivery is independent of
successful decoding, VT execution and display updates. C# accepts the supplied
bytes for the matching session generation and part without reselecting the
payload from a receive buffer. The writer preserves those bytes exactly,
without adding headers, source markers or separators.

Each SSH source owns a decoder, VT parser, charset state, last printable
character, and initial UTF-8-signature state. Telnet/serial have one source.
Retain partial units across chunks. Resolve a completed source operation before
merging it with local echo: for example REP becomes the repeated source text.
Embedded executable C0 operations receive their own execution ordinal and are
removed from the eventual completed-sequence representation.

The source-operation resolution above describes display execution, not Text
serialization. Text retains the original REP/other control and argument spelling,
before execution, clipping or alias normalization. Apply local echo to the
combined display only; do not strip it from a merged string to derive Text.
Text is a receive stream, not the edited receive-only model's row contents.

Text uses Raw's byte-level interval eligibility, including eligible suffixes of
units that began before resume. Retain source parser/decoder context through
pauses, but represent only eligible fragments. Embedded independently recorded
controls and interleaved sources preserve original order without duplicate bytes;
see [boundary rules](text-log-format.md#recording-boundaries-and-ordering).
The old whole-unit eligibility rule is not the new Text contract. Terminal's
[interval and snapshot rules](terminal-log-format.md) attach normal-screen
eligibility to the moment a display operation takes effect. Source decoding and
parsing continue through pauses. If an operation completes after resume, capture
the complete retained spelling of each grapheme it writes or updates, including
a base received while paused. Other content written only while paused remains
ineligible. An alternate snapshot after resume includes the whole current
screen, including paused edits. Exit while paused settles it without output.

## Normal Text identities and versions

> Historical contract, superseded for Text on 2026-12-10. This section, through
> the next top-level heading, preserves the old edited-row design and its review
> evidence. Do not implement it as the new Text format or silently transfer it
> to Terminal. Use [the receive-stream contract](text-log-format.md) instead.

The shared grapheme contract retains the first 256 Unicode scalars of each
stored spelling and continues processing longer graphemes. Normal-screen Text
therefore records the receive-only projection's retained edited spelling;
omitted continuations are absent. Alternate-screen Text and Terminal continue
to receive their original eligible scalar/operation streams, and Raw retains
eligible original payload bytes. One source or grid tail reaching its storage
guard must not skip another projection, recording eligibility or source break
state. REP uses its source-local retained spelling. Normal bounded omission
does not fail the session/recording or set an incomplete status; actual I/O and
resource failures retain their existing policies. See the
[shared grapheme rules](terminal-and-encodings.md).

Retained rows carry stable content anchors and soft-wrap links. Reflow changes
row layout, not content identity. Each surviving span records its text revision,
recording-interval provenance, explicit-space/tab origin, and whether that
revision has already been submitted. Metadata is charged to the session budget.
Keep this information only while its content remains retained; do not keep an
unbounded set of every line ever seen.

Received LF finalizes the eligible logical line being left, including surviving
soft-wrap continuations. An immediately preceding CR from the same receive
source gives a CRLF boundary; another operation from that source breaks that
pair, while local echo and another source cannot complete it. Chunk boundaries
do not break a pair. CR itself edits the cursor without finalizing. VT, FF,
IND, NEL, RI, cursor addressing, local wrapping, and UI scrolling add no log LF.

Serialize cells in logical content order, joining soft wraps without separators.
Keep explicit received spaces, including trailing ones; omit unused/erased tail
cells. Emit a tracked TAB only if its final span still equals ordinary eight-
column tab expansion from that serialized column and hides no surviving text.
Otherwise emit its final spaces/text. Never infer TAB from unrelated spaces.
Keep clusters whole. A genuine received empty-line boundary records its newline;
an erasure alone does not create a blank record.

After submission, mark exactly those content revisions and that boundary as
recorded. A new LF on a distinct new empty line is distinct output. Revisiting
unchanged finalized content does not resubmit its old boundary. A later actual
text edit creates an unrecorded revision; its next finalization appends the
updated surviving line, never edits a previous file region. Rewriting identical
cells without changing content does not create another text revision.

Before quota/scroll retirement, serialize eligible unrecorded spans about to
leave all retention, without LF, then mark/remove those spans. Later finalization
submits only the remaining unrecorded continuation plus its genuine boundary.
No retirement record is made merely when a row enters scrollback. Explicit
erase/delete/overwrite/insertion truncation removes unfinished content without
a pre-edit snapshot. This includes ED2/ED3 adaptations. A replacement in a
surviving already-recorded portion can produce a later revised snapshot; no
attempt is made to reconstruct a shell command or rewrite the earlier prefix.

On a non-newline flush, visit eligible dirty retained content top to bottom,
without synthetic separators or already-recorded versions. Cursor addressing
can thus produce an imperfect transcript, as accepted in Q150. A logger does
not interpret prompts, shell escapes, cursor movement, or local Enter as
command acceptance.

### Text recording when a logical line is split

An edit revises the logical output line that contains the edited text at the
time of the edit. If a later row operation breaks a soft-wrap link, each
surviving part inherits the pending revision and can be submitted independently.
An edit made after the split revises only the part containing that edit.
The split preserves any spans already submitted for the current revision.

Track the received line ending separately from the body. A part that retains
its previously finalized end in the same revision keeps the end recorded.
The new end created by a split has no recorded line ending. A non-newline flush
submits pending body bytes and leaves a new ending available for the next
received LF or CRLF. An empty row inserted between the parts is independent
of both.

If an edit made before the split is fully undone before any part of its
revision has been submitted, the matching parts regain their recorded body
coverage. Input or a newline on the independent blank does not submit the
split revision. If a part has already submitted bytes of that revision,
including at retirement, the append-only rule applies. Restoring the other
part to its earlier spelling leaves that part's updated body due. Restoring
the body leaves the first newline on the new upper end due if that end has
not yet been submitted.

A second split passes the pending revision of the part being split to
each surviving part. This also applies when the edited cell that gave
rise to the revision is now in scrollback, separated from the visible
parts by inserted rows. For example, if edited A is in scrollback and
joined BC is still due, splitting BC leaves A, B and C due. Receiving
CRLF on C then submits C and its ending, and a flush still submits A and B.
Conversely, if both bodies and the original ending were already submitted
when B and C were separated, B has a new ending and C keeps its recorded ending.

For the same source, byte order and intervening terminal operations,
dividing a receive into calls preserves the concatenated Text output
and the bytes still due at each CRLF, retirement or flush. If an
unsubmitted edit is fully undone before another edit begins, its effect
on the submitted revision ends at the undo, even when both edits arrive
in one call.

For successive erases with no intervening write, submission or layout
change, erasing the same cells together, in pieces, or repeatedly gives
the same body and ending state. Include the complete glyph when the
requested range touches either half of a wide glyph. Preserve the
surviving tab slots and explicit spaces. A surviving format mark keeps
its position relative to those bytes. By itself a zero-width mark on a
continuation does not require the erased preceding row to contribute
padding. A surviving visible glyph on that continuation can still
require spaces to preserve its column.

Associate each required gap with the surviving item whose received position
requires it. A character explicitly written at a logical column retains the
spaces needed to reach that column. A character carried through reflow does
not acquire a neighbour's temporary position merely by sharing its display
row. For example, let `K` occupy logical column 68. An explicitly positioned
`X` at column 81 retains the twelve spaces between `K` and `X`. An unpositioned
`Y` which follows `K` in the recorded body remains adjacent to `K` after a
temporary input beyond `Y` is removed. This remains true whether a reflow
boundary falls immediately before or after `K`. If the temporary input was
submitted, submit the restored body; otherwise restoration alone emits
nothing. Do not transfer the gap owned by `K` to `Y`.

The position constraint also determines where the spaces occur in the body,
not only the final column. If the recorded body is `Q    KY` and a positioned
`~` is written immediately after the displayed `Y` at column 10, the revised
body is `Q    K  Y~`, not `Q    KY  ~`. While `~` survives, retain those two
spaces before `Y` across width changes. Erasing `~` before submission restores
`Q    KY` without output; after submission, erasing it submits that restored
body. Resizing alone after either submission emits no body bytes.

The column rule does not recreate consumed tab slots. A glyph replacing a
tracked tab slot stays in the surviving tab-content sequence. For example,
replace the last of seven tab slots with `K`, then erase the other six:
the suffix is `KY`, with no tab-derived spaces. A separately positioned
`X` outside that tab still retains its own required gap. Marks and tabs
beside an unpositioned suffix do not transfer a neighbouring glyph's gap
to that suffix.

A finalized complete replacement submits only its own new revision. For
example, record `AAAABBBBCC` and its ending, edit the first A to z, and split
the three bodies. Replacing CC with vv and receiving `vv\r\n` leaves the
original comparisons of the upper and middle bodies available. Restoring
z to A then leaves no body due. The new upper and middle endings each emit
CRLF once; revisiting the recorded lower ending emits nothing. In contrast,
receiving `vC\r\n` submits one inherited C: restoring A then leaves
`AAAABBBB` due. Retiring or deleting an unrelated independent line cannot
change either decision.

Apply the complete-replacement rule to every submission trigger: a body-only
flush, LF or CRLF, and retirement from retention. Determine whether the actual
submitted range contains inherited cells, rather than treating the trigger or
the historical logical-line identifier as evidence of shared submission.
A line separated before the edit is independent of that edit even if both
lines originally came from one received logical line.

When one received LF both finalizes the departing logical line and removes a
different line from retention, submit the departing body and received ending
first, then the other line's due retirement bytes. For example, put pending
`A` and `B` on rows 2 and 3 with scroll margins 2–3. CRLF on row 3 emits
`B\r\nA`; the following two flushes emit nothing. The retirement does not add
another line ending.

Reflow that retains all content preserves the pending body spans, the origin
of spaces and the submitted state of each ending. A width round trip followed
by CRLF on the same logical end or by a flush must give the same bytes at
each operation as omitting that round trip. After a flush submits all pending
body bytes, another flush without intervening input or edits emits zero bytes.

Use a four-column normal screen with at least four rows, Text recording active
throughout and enough retention to avoid eviction. Insert one empty row at
row 2 with IL. The upper part is then on row 1 and the lower part on row 3.
The insertion emits zero bytes. Each result column starts a fresh run from
the indicated preparation. In the CRLF columns, position the cursor on the
named part. The arrow separates the bytes emitted by CRLF from those emitted
by the immediately following flush. `0` means zero bytes.

| Preparation | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| Record `AAAABBBB\r\n`, replace the first `A` with `X`, then insert the row | `XAAABBBB` | `XAAA\r\n` → `BBBB` | `BBBB\r\n` → `XAAA` |
| Record `AAAABBBB\r\n`, insert the row, then replace the first `A` with `X` | `XAAA` | `XAAA\r\n` → 0 | 0 → `XAAA` |
| Receive `AAAA`, flush `AAAA` without a newline, then receive `BBBB` with the cursor still at the pending wrap. Insert the row | `BBBB` | `\r\n` → `BBBB` | `BBBB\r\n` → 0 |

After each run, a second flush emits zero bytes. Returning to the same
unchanged part and repeating its CRLF also emits zero bytes. After a direct
flush in the first or third case, the first CRLF on either part emits only
`\r\n`. In the second case the lower part retains its recorded end, so CRLF
there still emits zero bytes.

In a separate run from each preparation, receiving `q\r\n` on the inserted
row emits exactly `q\r\n`. The following flush produces the direct-flush
value for that preparation.

## Initial recording preparation

On connect or reconnect with recording enabled, one preparation owns the
30-second budget from the first lookup of the effective log destination
through opening all selected files. Run the Windows lookups and file work
off the UI thread. If a changed drive mapping needs approval, pause the clock
while the user decides. Once issued OS work has finished, return the
application-wide file preparation slot so another tab can use it.

On approval, resume the same clock. If all four slots are busy with other
preparations, wait for an available slot within the remaining time. Recheck
the approved mapping before opening files. Waiting for a slot does not require
another approval. On expiry, report the preparation timeout in the originating
tab and leave its transport unopened. Any outstanding OS work keeps its slot
through actual completion and cleanup.

Verify with a controlled clock that a 12-second destination lookup followed by
two minutes awaiting approval leaves 18 seconds. While the decision is pending,
another preparation can use the released slot. If reacquiring a slot takes
five seconds, 13 seconds remain for rechecking and opening the files. Also hold
the slots past expiry and verify that releasing one cannot start the expired
attempt. [Preparation deadlines](../drafts/profile-file-preparation-proposals.md#q158-visible-cancellable-preparation-with-two-fixed-deadlines)

## Recording state and boundaries

The group states are Disabled, Opening, Recording, Pausing, Paused, Failed,
Finalizing, and Closed. The connection snapshot fixes the selected formats and
effective recording settings. Failure to open a part or make its first data
write for any selected format fails the connection. A later write failure
marks the whole group Failed and leaves transport available for explicit retry.
The Terminal BOM for a new or empty file is part of preparation. Failure to
write it fails the start. Writing the BOM alone does not complete the first
payload write. Failure on that payload is a start failure even if the BOM
succeeded, whether both are written together or separately. On append to a
nonempty file the first payload of the new part follows the same rule.
See the [recording rules](../drafts/receive-logging-issue.md#log-filename-template-redesign).

The log collision policy applies each time a recording part opens. All three
policies create missing files. If a selected filename exists, `error` (the
default) fails the start, `overwrite` replaces its contents, and `append`
writes the new interval's eligible output at the end. Text, Raw, and Terminal
each retain their usual encoding and add no separator between intervals. Open
all selected files before truncating or writing any. A file still held by a
writer causes a start failure under every policy.

The recording lifecycle requests each part through the same preparation
operation on initial start, resume and retry. Using the connection's recording
settings, this operation expands the name for the new part, rechecks the
destination, claims a serial when needed and opens the complete set of selected
files. On failure or cancellation before handoff, preparation closes the
handles it acquired and releases its name claim. The writer takes ownership of
the prepared files for that part only. C# assigns the part number and requests
activation after preparing all selected files. Rust orders activation and
cutoff with reception and determines eligible content for every selected
format. When Pause races EOF or close, Rust delivers each eligible tail once.
The C# writer owns queue admission, writes, drain, flush and actual release.
The interval can end while the writer still holds
its files. Wait for that release before activating a part that requires those
files. If preparation succeeds but the interval can no longer start, close
the prepared part. See [#183](https://github.com/TabTty/TabTty/issues/183).

When a part fails, the recording lifecycle identifies the connection attempt and
failed part at the time of failure. When recording resumes after that failure,
it pairs the failed part with the part that actually started. It supplies those
facts in occurrence order even if the tab reads them after another retry. The
tab owns presentation and acknowledgement under the
[recording failure report rules](notification-policy.md#recording-failure-reports).

| Boundary | Required ordering |
| --- | --- |
| Initial connection | Open all selected files successfully before starting transport; no files for Disabled |
| Pause | Place a reducer cutoff, finish eligible Text including partial bytes/prefix candidates as FRG without synthetic LF, capture Terminal pending normal content or the whole alternate screen, finish accepted work, durable-flush and close parts; reception/display continue |
| Resume/retry | Open the whole new part set, then establish a reducer-ordered interval. A start failure disconnects the session. |
| Raw cutoff and resume | End at the last eligible byte, even inside a character or control. Start with the first eligible byte of the new interval. Omit paused bytes and never replay previously delivered bytes at EOF or close. |
| Text resume, either screen | Admit newly eligible bytes immediately, including partial-unit suffixes as FRG. No mixed-line suppression, screen dump or backfill of paused bytes. |
| Terminal resume | Resume alone emits no display content. Subsequent normal-screen writes/updates make the whole updated grapheme eligible. An active alternate screen becomes wholly eligible for its next exit/stop snapshot, including paused edits. An alternate screen exited while stopped is settled and not carried forward. |
| Enter/leave alternate screen | Text records the received switch operation. Terminal entry drains all pending normal content; exit while recording snapshots the whole alternate screen before restoration. Exit while stopped settles the departing region without output. Display follows its screen-switch/reflow contract. |
| Ordinary flush | Text writes ready output and retains incomplete units/prefix candidates. Terminal writes already-produced output, without capturing display content. Neither ends the interval. |
| Receive EOF | Finalize eligible source tails exactly once under the Text boundary rules, preserving incomplete bytes as FRG; flush accepted work but retain part/session ownership until close/pause. |
| Close | Establish final receive cutoff, cancel unsent input, finalize once, then perform bounded transport and log cleanup independently. |

Text's [operation table and boundary rules](text-log-format.md) apply on both
screens. Preserve received CR and LF, and record formatting, queries and string
payloads as markers without executing them in the file. There is no alternate
Text CR-to-LF conversion. Terminal's old canonical VT operation stream is
superseded by its display-result purpose; do not implement that old stream as
the new Text or assume it satisfies the new Terminal requirement.

## Writers and failures

If the recording queue fills while a file write is outstanding, the part stops
accepting data and remains incomplete. The session stays connected. The part
still tracks the outcome of each issued write. If the first data write for any
selected format then reports an I/O failure, the part reports that start failure
to its own session, which initiates normal disconnection once. Success before
the write deadline leaves recording stopped and the session connected. A later
write failure in a format whose first write succeeded also leaves the session
connected.

For example, let Raw's first write succeed and hold Text's first write until
after the queue fills. Verify that the session still accepts input when the
queue fills. Before the write deadline, complete the held write successfully in
one case and fail it in another. Only the second case disconnects the session.
Both leave the part incomplete.

During an established connection, a ten-second write stall stops recording for
the entire part. If the writer is still waiting for a shared I/O slot and has
not issued the write to the file, the session stays connected. If the first
data write for that format has been issued and is still pending, the part
reports a recording start timeout and the session initiates normal disconnection
once. If that format already completed its first write successfully, a stalled
subsequent write leaves the connection available. The original part owns every
issued write through actual completion, including after disconnection.

At the write deadline the part stops accepting data and reports incomplete
status immediately. File cleanup can continue afterwards. If the write is
unissued, both timeout and explicit discard withdraw it. If Windows completes
an append before withdrawal takes effect, the saved prefix includes that
append, including when a reader has the original prefix mapped. If withdrawal
takes effect first, resuming the writer adds no bytes.

Verify all three cases with a controlled clock. In the slot-wait case, keep
all shared slots occupied and check that the file received no write before expiry. For
an issued first write, let it return successfully after expiry and verify that
the timeout still stands. For a subsequent write, verify that terminal input
remains available. The explicit close waiting rules below still apply.

One owner serializes each part in order. Buffers may be split into bounded I/O
chunks without becoming separate logical records. Account queued, staged,
in-flight, and failed-but-owned buffers until ownership actually ends; admission
is not a durability claim. Preserve the 8 MiB group cap, approximately one-second
batching target, ten-second no-progress failure, and five-second close choice.

On failure, stop new admissions and best-effort finish the accepted prefix.
Never replay a partly written batch into the same file or guess how much failed
I/O reached storage. Explicit retry opens a new part with new owners even if
the filename template resolves to the same closed files. Late completions
cannot affect a newer owner. Resume/retry waits or fails visibly if
old I/O consumes the cleanup allowance. Close-with-loss abandons unissued work
and requests cancellation of issued work; only actual completion releases its
buffers. Continue-waiting on close overrides automatic stall abandonment.

Q1-Q3 of the
[whole-codebase architecture interview](../drafts/whole-codebase-architecture-deepening.md#1-session-log-finalization-and-waiting-ownership)
confirm one C# recording module owning complete named operations for Pause,
receive completion, disconnect completion and explicit close, plus existing
resume/retry behavior. Rust owns content and terminal cutoffs. Closure presents
the five-second choice and forwards decisions to the same recording owner.
Callers receive bounded results/status and read-only actual-release observation,
without an operation lease or cleanup recipe. Names in the interview are
illustrative rather than finalized types.

An accepted explicit close protects its pending recording work before any
long-running drain or prompt wait; Continue waiting keeps that protection.
Only unresolved recording work triggers the log-loss choice, and the later
explicit loss action remains available. Distinguish completed save, incomplete
recording, cleanup adoption and actual release, including when transport alone
is pending. Overlapping intents share admitted work and once-only finalization;
observation cancellation does not stop owned work. EOF retains its distinct
directional meaning and part/session ownership. Existing resource admission and
cleanup adoption remain with their established owners.

This refinement is design-ready with the interview's complete-operation
verification matrix. Tests must exercise the ordinary interface using actual
Rust semantics and controlled file/time adapters, preserving real-file, WPF
and transport integration checks. The interview executed no new runtime tests
and authorizes no implementation or prototyping.

Opening a multi-format part is not a filesystem transaction. On a partial open
failure, close successful handles, report failure, and leave any created empty
files in place. Do not start transport or silently record only a subset.

### Allocating a serial for a recording part

All log collision policies allocate a fresh serial when the template includes
`<serial:start,width>`. At the verified destination, match existing filenames
using the same expanded log filename template that generates the new name. Count a serial only if
formatting its numeric value with the template reproduces the digits in the
filename. Apply Windows filename comparison to the rest of the name and check
all three recording suffixes, even when opening only one format. Start at the
configured value or one above the highest matching serial, whichever is greater.
Claim the base name for the part, recheck for competing files, and use that
claim to open all selected formats. Competing starts must obtain distinct base
names even when their selected formats do not overlap.

During both the initial directory scan and the recheck, observe cancellation
or preparation deadline expiry whenever directory enumeration returns control
and before claiming a name or opening a file. Once cancellation or expiry is
observed, stop scanning and issuing new file operations for that part, apart
from cleanup. If a directory read is pending, the UI can report cancellation
while the worker still holds its preparation slot. Release the slot when the
underlying work and its cleanup finish.

| Acceptance case | Expected result |
| --- | --- |
| With Raw and Text selected for overwrite, hold the existing Text file open for writing. Try an initial start, then repeat on resume of a separate session. | Both attempts close any handles they acquired and preserve the existing Raw bytes. The first attempt stops before transport starts. The failed resume closes the established connection. |
| Start a Text recording with `Run_<serial:0,4>` in a directory containing `Run_0007.raw.tttylog` and `Run_00042.log`. Then add `Run_9999.term.tttylog` and start another part. | The two new files are `Run_0008.log` and `Run_10000.log`. The template renders 42 as `0042`, so `00042` does not advance the sequence. All existing files retain their contents. |
| Start Raw-only and Text-only recordings concurrently with the same template in an empty directory. | Each gets its own base name. Opening Raw and Text together in a single part uses one base name for both files. |
| Cancel initial preparation during a directory read with more entries still to scan. Hold the read pending, then let it return. Repeat during the recheck after a name is claimed. | While the read is pending the preparation slot remains occupied. When control returns, the worker stops before reading another entry or opening a log. Cleanup releases any claim and the slot. Existing logs retain their contents and the cancelled attempt never starts transport. |

## Clipboard paste

Accepted whole-codebase architecture Q24-Q27, clarified on 2026-11-18, combine
original Q26's shared-budget ownership with the retained configurable 512 MiB
source maximum and confirmation above 1 KiB. The old 1 MiB encoded-payload cap
and Q28-Q29's independent aggregate policy are superseded.
These are specification decisions; candidate 6's final Q23 review was accepted
on 2026-11-18. This consolidation does not authorize implementation or runtime testing.

Capture one immutable Unicode clipboard text and the application-wide
`maxPasteTextBytes` setting when the operation starts; share the actual source
storage across targets. The default maximum is 512 MiB (536,870,912 bytes) per
paste, measured before target encoding as two bytes per UTF-16 code unit of the
actual selected text. Include unchanged CR/LF; exclude the terminating NUL,
allocation padding, metadata and other clipboard formats. Supplementary scalars
occupy two code units. Use checked length/capacity arithmetic. Text at the captured
maximum remains subject to normal validation and resource admission; larger
text is rejected whole, never normalized or trimmed to fit. There is no separate
encoded-output cap. Existing captures/previews/sends keep their captured maximum
when the saved setting changes. See [application settings](persistence-and-windows.md).

Choose the single-session or broadcast destination before requesting clipboard
data. A change of scope cannot redirect a pending paste. Discard a single-session
paste if broadcast is active when the clipboard result or confirmation arrives.

Reject malformed Unicode, literal DEL/C1 controls and C0 controls except TAB/CR/LF
without replacing or deleting them. This is Unicode validation,
not filtering of valid target-codec bytes or generated encoding controls.
Validate the entire text, strict target encoding, encoder finalization and
required framing before any payload or start marker. A failure near the end
still rejects the whole not-yet-started paste. Later clipboard changes cannot
replace the approved immutable text. Never add Enter, normalize newlines or use
the terminal's retained 256-scalar display prefix as the outgoing payload.

For otherwise valid text within the captured maximum, keyboard and context-menu
paste require exactly one confirmation when the text contains CR or LF,
including a trailing newline, or its source size is greater than 1,024 bytes.
Exactly 1,024 bytes without a newline uses the direct path. Both conditions
together still show one dialog; equality with the source maximum alone does
not require confirmation. Over-limit text is rejected rather than approved.
Use the same Send/Cancel actions, Cancel default, read-only complete-text preview,
grapheme/line counts, ending-newline indication, identifiable controls and pacing
fields; there is no persistent bypass. Bracketed mode does not bypass confirmation.
Broadcast adds the frozen target list to this one dialog. Previewing sends
nothing and does not change the clipboard.

Show TAB, CR, LF, Unicode format characters (including directional overrides)
and whitespace other than ordinary space as visible code-point markers in the
read-only preview and its accessible text. Escape a literal marker opener too,
so the user can distinguish a marker from clipboard text that spells one.
Lay out one visual line break per source CR, LF or CRLF and keep a CRLF pair on
the same preview page. For each frozen recipient, show its transport and endpoint (including the SSH
account), followed by its tab name. Escape controls and marker openers in both
fields. Provide the same destination in the target checkbox tooltip and accessible name. Sending uses the captured source text
and the frozen target identities. Unicode describes the review risks of hidden
line breaks and directional formatting in [UTS #55, §1.2](https://www.unicode.org/reports/tr55/).

Keep all text accessible through bounded read-only preview pages/ranges. A huge
line or single grapheme must not force a whole-text visual-control copy. Visible
continuation fragments use scalar boundaries, never split a surrogate pair and
remain tied to their source ranges; they do not insert text, omit input or become
the send payload. Complete analysis uses bounded continuation context and offsets,
not an array of large descriptors or a new whole-grapheme buffer. Analysis and
preflight yield in bounded work slices and remain cancellable. Clipboard-provider
rendering cannot be promised immediate cancellation; retain late resources until
actual release rather than detaching new workers on repeated cancellation.

Character and additional line delays accept integer 0-10000 ms values. Pace at
completed input graphemes/newline units, treating CRLF as one indivisible newline.
Before the next payload unit wait the character delay, plus line delay if the
previous unit was a newline. Do not add leading/final waits, waits for internal
chunk ends or generated codec/bracket bytes, or line events for display wrapping.
Show the estimated extra wait separately from transfer/remote processing time;
pacing waits remain promptly cancellable.

The shared delay pair and Remember these delays checkbox live only for the
application run, initially 0/0 ms and unchecked. Accepted Send with Remember
checked updates that pair/state; accepted Send with it unchecked uses the edited
pair for that paste and clears remembered values. Cancel or a stale answer changes
nothing. Size-confirmed newline-free text uses these same transitions and has
no line-delay events. A direct small paste uses remembered character delay if
enabled, otherwise zero, and changes no remembered values. The source-size
setting is persistent; these delays are not.

The existing application-wide 4 GiB [accounting envelope](resources-and-validation.md)
covers terminal state plus paste-owned source, common analysis/indexes, capture,
preview, target metadata and actual private work/copies, including allocation
overlap. Keep the existing 2 GiB per-session terminal-state bound. Count truly
shared storage once and real copies separately, including native/managed copies
and late resources. This is not an independent paste pool or a whole-process
working-set guarantee.

Each target's private conversion, preflight, queued/in-flight buffers and result
metadata share its existing 2 MiB/256 concurrent-unit input-work allowance with
ordinary input; keep the existing reserved codec/bracket closure treatment.
Do not charge the complete shared source/common plan again to each target's
2 MiB allowance. Its application reservation remains real ownership until actual
release; changing accounting owners must not create a gap or double charge.
Before first-send commitment, reserve the remaining bounded send/Stop/closure
peak for every target. Confirmation does not guarantee capacity or encodability;
failed preflight/reservation sends no payload/start marker. Reject/defer new work
under the existing capacity rules and original deadline, without adding a new
waiting mechanism. Release/retry partial target reservations without holding
multiple session locks in a cycle. Do not evict retained terminal output, shorten
saved retention or close an unrelated session to make room. Keep held send/closure
reservations; later work cannot consume them. No full encoded copy per target,
automatic spooling, blanket serialization of application pastes, available-memory
percentage or separate aggregate setting is added. Source and late/cancelled
resources stay charged until actual release. Resulting local-echo state and
later terminal mutations still require their existing terminal-state admission.

## Input ordering and future callers

For ordinary keys and committed text, including IME commits, the terminal
session owns encoding, ordered submission and local echo of definitely
submitted complete units. Direct keyboard input, broadcast input and AI
control share this behavior. Broadcast still captures and validates its targets.
AI control still requires a valid grant and observation at submission. Mouse
gestures and paced paste keep their existing state and lifetimes.

For direct and broadcast keyboard input, each target session encodes a
mode-dependent key when its turn arrives, using that session's current
terminal mode. If the target switches cursor-key mode while Up is waiting
behind earlier input, Up uses the new mode. Once the session hands the bytes
to the transport, they stay fixed throughout the write. At that same handoff
the session samples the local echo setting for the key or committed text.
If echo is on for `AB` and turns off while the write is pending, a result
confirming only `A` echoes `A` once. The next input uses the setting in
effect at its own handoff.

Use the same key payload and echo rules for direct and prepared input.
Numeric keypad Enter sends the profile's CR, LF or CRLF mapping and echoes
CRLF when echo is enabled. In application keypad mode, send `ESC O M`
without echo. Resolve the mode at the session's actual send turn. Preserve
the existing Enter, Backspace and Tab mappings and native special-key encoding.
See [#182](https://github.com/TabTty/TabTty/issues/182).

Use one session entry point for ordinary keyboard input from the desktop,
tests and workload measurements. It accepts committed text, Enter, Backspace,
Tab, special keys and Ctrl letters (A through Z). A successful send completes
after transport submission completes and the session applies any local echo
due. Retire the six public methods that also return screen rows. Measure send
latency through the ordinary input entry point.

The desktop reads the screen during normal rendering. Callers that need rows
request them separately with `GetOutputAsync`. The rows describe the screen at
the time of that read and can include intervening output or a later key's echo.
A capture failure is reported to the reader. The confirmed send stands and
the session never replays the key because of a failed read.

With local echo enabled, send one character and verify that submission exports
no snapshot. Refuse snapshot capacity for the following read. The send succeeds,
the read fails, and the peer receives the character once. Restore capacity and
verify that an explicit read shows one local echo.

Preflight a whole input unit using a cloned encoder state; unencodable input
does not mutate the live state or send a prefix. Serialize user input, paste,
terminal replies, and future callers through one send owner. Transport control
packets remain separate. Whole-paste preflight does not delay all echo until
paste completion: echo each definitely submitted complete scalar/indivisible
codec unit or mapped key operation as it is sent. A transmission chunk may end
inside a grapheme without completing its pacing/count unit. Echo no partial
encoded character;
partial transport failure can leave uncertain remote receipt and is never
replayed. Unsent units have no local echo. The session's accepted minimal echo
mapping remains authoritative for Enter/BS/TAB/navigation.

Paced paste uses its captured immutable text and validates the current target
encoder/configuration, authority and bracket mode at the ordered preparation
transition before first send. Reserve remaining bounded work and codec closure/
end-marker capacity before starting. Normal successful sending transmits every
input scalar, including graphemes longer than 256 scalars, through bounded chunks.
Explicit Stop acts at the next complete scalar or required larger indivisible
codec/control unit, even inside a short or long grapheme; it never splits CRLF.
Stop may leave a prefix of the final grapheme, but does not deliberately cut an
encoded character/control sequence. A healthy connection finishes necessary
codec closure and one started bracket wrapper, without LF.
Queue automatic terminal replies after this closure. Later peer mode changes
apply to the next paste. Further interactive terminal input is rejected while
paste owns sending; Cancel/Disconnect remain usable.

The Rust transmit encoder supplies source-unit positions, encoded byte
boundaries and the required codec closure for the current paste chunk. Stop
uses these boundaries after transport framing. On healthy JIS `日本語`, a stop
inside `日` completes that character, returns to ASCII and closes an open
bracketed frame. Echo reflects only `日` when enabled. Ordinary input uses
the same encoder boundary rules to select the complete confirmed prefix for
echo after a partial send, including the final JIS reset when it is required
to complete the final unit. Map progress through Alt and transport framing
including Telnet IAC expansion. Framing contributes no text to echo. Keep
whole-input preflight and bound boundary storage to the current paste chunk or
ordinary input unit. Compare large-paste peak memory and short-send allocations
with the same inputs before and after these changes.
See [#186](https://github.com/TabTty/TabTty/issues/186) and
[#187](https://github.com/TabTty/TabTty/issues/187).

For ordinary input and paste, the C# transport reports how many terminal
payload bytes it definitely submitted, using the framing applied to that
write. Keep this count separate from the delivery outcome. On a successful
ordinary write the count is the full payload length. Allocate no progress
map for that path. If an ordinary write fails partway, use the same framing
rules to translate its confirmed wire prefix. Paste retains the current
chunk's boundaries so a stop on a healthy connection can finish a started
unit. The session uses Rust's encoding boundaries to echo complete units.

For example, ISO-8859-1 input `AÿZ` is `41 FF 5A` before Telnet framing
and `41 FF FF 5A` on the wire. If the write fails after `41 FF`, one
payload byte is definite and local echo shows `A`. After `41 FF FF`, two
are definite and local echo shows `Aÿ`. A lone first half of an escaped
`FF` can reach the wire even when zero complete payload bytes are confirmed.
Preserve that uncertainty and never replay the suffix. Verify both failure
positions, and check allocations for successful short writes.

Expose these lifecycle/send/receive operations independently of WPF views.
Future observers must not consume data away from the terminal/logger or depend
on rendered frames. Preserve credential references and a replaceable naming
policy. Do not add a macro runtime, speculative API, or replay store now.

## Required verification after authorization

For Raw alone and all three formats together, compare the bytes supplied by
Rust at the adapter and the saved bytes of each part against the same independent
expectations. With UTF-8 terminal payload `41 E3` before pause, `81` during
pause and `82 FF` after resume, expect exactly `41 E3` and `82 FF` in the two
parts. Race receive with cutoff, repeat EOF and close, and check that late
results cannot enter a replacement part. With Raw disabled, expect no Raw
output at the adapter and no Raw file.

Exercise every byte split of representative UTF-8/CP932/JIS/control sequences,
interleaved stderr/local echo, CRLF across chunks, and recording cutoffs inside
each unit. Include width-edge LF, reflow with retirement, edited recorded rows,
custom TAB stops, alternate transitions, pause during file opening, EOF followed
by CLOSE, partial writes, stale completions, Stop/rekey/disconnect races, and tab
transfer while receiving. Use the independent [Text examples](text-log-format.md#exact-acceptance-examples)
and [Terminal examples](terminal-log-format.md#exact-output-acceptance-examples)
for every operation from first output through two ordinary flushes. Include
qualifying retirement and threshold captures with pending text above and inside
the bottom-aligned viewport, followed by an edit of the protected text. With
unwritten `A` above that range and `B` inside it, retirement of `A` emits only
`A`, even when a pane is scrolled up to show it. When all pending text lies
in the bottom-aligned viewport, exceeding the threshold emits it all.
Include valid input beyond the former 1 MiB cap, source-maximum and 1 KiB
confirmation boundaries, settings changes during preview,
huge-line/grapheme preview and exact send, Stop inside short/long graphemes,
both-screen Terminal recording from retained spellings, Raw/Text and outbound
text independent of display storage omission,
shared versus copied paste storage, application/target capacity pressure, reserved closure
under pressure and delayed actual release. Full broadcast preflight must reject
a final-target failure or deadline expiry without sending any start marker.
No such implementation tests have run.
