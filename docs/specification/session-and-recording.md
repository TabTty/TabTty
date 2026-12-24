# Session, input, and recording contract

[日本語](session-and-recording-ja-jp.md) · [Session validation](rust-session-validation.md)

The [Rust session](../adr/0006-order-session-operations-in-rust.md) orders
transport events, input, terminal operations and recording boundaries. C#
owns the profile snapshot, permissions, recording files, cross-tab coordination
and presentation. [Tab and window closure](tab-and-window-closure.md) coordinates
the lifetime of these resources.

## Recording formats

A profile selects any subset of the three formats. All are off by default.
A connection started without recording cannot enable it midway. A recording
part covers the same interval for every selected file.

| Format | Contents | Encoding and filename | Enabled local echo |
| --- | --- | --- | --- |
| [Raw](#receive-and-display-operations) | Original terminal payload in receive order | Unmodified bytes, `.raw.tttylog` | Excluded |
| [Text](text-log-format.md) | Received characters, literal TAB/CR/LF and printable operation markers | [Log file encoding](#log-file-encoding), `.log` | Excluded |
| [Terminal](terminal-log-format.md) | Surviving unwritten normal-screen content and whole alternate-screen snapshots | [Log file encoding](#log-file-encoding), `.term.tttylog` | Included |

[ADR 0012](../adr/0012-record-payload-text-and-display-results.md) explains
the three sources. Remote echo is received payload. Manual input displayed
locally or echoed by the peer can expose secrets in the corresponding logs.
Application diagnostics, authentication exchanges and SFTP data are outside
the terminal payload.

## Log file encoding

Text and Terminal share the [profile's `logging.encoding`](persistence-and-windows.md#connection-profile-fields).
Connect and reconnect capture it for the whole attempt. Resume and retry use
that value even if the profile has since changed. Application settings and
macro arguments cannot override it. Receive and transmit encodings are
independent. Raw bypasses conversion, BOM handling and append inspection.

| Setting | File body | New, empty or truncated file |
| --- | --- | --- |
| `utf-16le` (default) | UTF-16 little-endian | Write `FF FE` once, even if no body follows |
| `utf-8` | UTF-8 | Add no BOM |

Rust supplies both bodies in UTF-16 LE without a preamble. The C# adapter
copies them into owned chunks on Unicode scalar boundaries. The asynchronous
writer takes those chunks from the queue and either writes the original bytes
or strictly encodes them as UTF-8. It preserves all content, including U+FEFF,
combining sequences, TAB, CR and LF. It performs no normalization, newline
conversion, replacement or omission. Malformed internal UTF-16 fails the
recording group under the [writer rules](#writers-and-failures). Recovery of
malformed *received* bytes belongs to the terminal and [Text](text-log-format.md).

### Appending to an existing log

On every `append`, preparation opens all selected files with other writers
excluded. Every Text and Terminal target requires read and write access,
including new and empty files. Raw requires only write access. Check each
nonempty Text and Terminal file through the handle retained for writing
before any file receives a BOM or payload. Inspect the length and at most
the first four and last four bytes, recognizing the longest matching
signature first.

| Selected encoding | Required checks |
| --- | --- |
| UTF-16 LE | Require `FF FE` and an even byte length. A BOM alone is valid. Otherwise the last code unit must be a non-surrogate or a low surrogate immediately preceded by a high surrogate. |
| UTF-8 | Require complete, strictly valid first and last scalars. Accept ASCII and preserve an existing `EF BB BF`. |

Reject UTF-32 signatures (`FF FE 00 00` and `00 00 FE FF`), UTF-16 BE
(`FE FF`) and signatures incompatible with the selected encoding. Check
only the scalar at each required boundary. A four-byte sample may cut
through a neighboring character. A leading `EF BB BF` can itself represent
U+FEFF in the content. Append preserves all existing bytes and adds no BOM,
separator or newline to a nonempty file.

These checks detect a change between TabTty's encodings and an incomplete
last character. They do not identify arbitrary external encodings, validate
the entire file or check for a complete Text marker. There is no automatic
repair, conversion of existing bytes, change of encoding or filename fallback.

An incompatible signature, invalid boundary or read error fails
preparation for the entire part. Close every file without changing existing
contents. Newly created empty files may remain. Identify the file and
selected encoding, distinguish a read error from a mismatch or incomplete
character, and suggest checking access, choosing the matching encoding or
using another filename. Initial connection and reconnect fail before
transport startup. Failure on resume or retry disconnects the session,
including when a previous partial write left a fixed filename unusable.

## Ownership and lifecycle

One application coordinator owns windows, registrations, the selected vault,
and admission budgets. One session owns its immutable connection snapshot,
transport, receive sources, terminal state, input queue, and recording group.
A terminal tab represents that owner through one or more same-session panes.
Additional panes do not create new
transports, receive pipelines, input owners, or recording groups. Broadcast
input addresses a selected tab's session once, irrespective of its pane count.
Moving the tab preserves transport and file ownership. See
[broadcast and split views](broadcast-and-split-views.md).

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

Start, send prepared input, apply committed geometry and disconnect each
have a single entry point. Bind the receive consumer and current geometry
before transport I/O. Await each delivery without exposing the transport's
acknowledgement steps to the caller.

The Rust transport owns protocol framing/negotiation, startup, wire representation
of geometry, and readiness, negotiated-echo, receive-EOF and closure facts. The
application grants input permission. The Rust session orders authorized input,
received payload, recording boundaries, local echo and committed geometry.
Rust owns character encoding, VT interpretation,
terminal state, reflow and recorded content. Telnet IAC/NVT conversion is framing;
negotiated remote echo is an ordered fact combined with session local-echo policy.
SFTP and transport-specific actions have dedicated operations. The application
owns [credential and host-trust decisions](transports-and-authentication.md).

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
failures preserve a healthy transport. The recording owner independently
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

Verify session ordering with controlled I/O and clocks, independent protocol
vectors, real peers and physical devices. See [session validation](rust-session-validation.md).

## Receive and display operations

The Rust session determines byte eligibility for Raw and Text when it
accepts the terminal payload, after protocol processing and before character
decoding. Preserve SSH terminal DATA and stderr in message order,
use Telnet bytes after IAC, option and NVT
processing, and use received serial bytes directly. Authentication, protocol
messages, and SFTP channel data and stderr stay outside the terminal parser
and all session logs.

When Raw is selected, Rust delivers each eligible byte once in receive order
through the managed adapter before admitting Text and display work.
Include remote echo, control bytes and malformed or incomplete sequences.
Exclude local echo. Raw delivery is independent of
successful decoding, VT execution and display updates. C# accepts the supplied
bytes for the matching session generation and part without reselecting the
payload from a receive buffer. The writer preserves those bytes exactly,
without adding headers, source markers or separators.

Each input keeps its own codec state, VT parser and last graphic for REP.
Each receive source tracks its own initial UTF-8 signature. Partial units
survive chunk boundaries. SSH DATA and stderr have separate current G0/G1
designations and selections. On Telnet and serial, reception and enabled
local echo share those designations and the active selection.
See [terminal character sets and saved cursors](terminal-and-encodings.md#terminal-character-sets-and-saved-cursors).

Rust resolves each ordinary received character under the active character set
and converts it to UTF-16 once. Text and the display share the resulting
units before display edits and storage limits. Terminal uses retained units.
Local echo adds no bytes or markers to Raw or Text. A character set change
from local echo can affect the next received character in both Text and the
display. Interpretation continues while recording is paused.

Text preserves the received spelling of operations and arguments before
execution, clipping or normalization. For example, `ESC [ 0 0 5 b` gives the single
marker `!![[REP:005]]!!`. Each executable embedded C0 operation has its own
execution ordinal and is excluded from the enclosing sequence's marker.
The [Text boundary rules](text-log-format.md#recording-boundaries-and-ordering)
preserve byte order across interleaved sources and record only eligible
fragments of units that span intervals.

[Terminal](terminal-log-format.md) captures retained display content.
Normal-screen eligibility depends on when a display operation takes effect.
For operations completed after resume, capture the complete retained
spelling of each grapheme written or updated, including
a base received while paused. Other content written only while paused remains
ineligible. An alternate snapshot after resume includes the whole current
screen, including paused edits. Exit while paused settles it without output.

### Display capture

On the normal screen, LF, orderly stop and alternate-screen entry drain all
eligible unwritten content. When unwritten content leaves retention or the
unwritten-cell count exceeds the configured positive threshold, use the
bottom window of the shared grid. If all pending content is inside it, drain
all of it. Otherwise emit pending portions outside the window and any retiring
portions, keeping the surviving inside portions pending. Scrolling a pane
never changes this reference. The threshold defaults to 10,240 cells and
zero disables that trigger. See [capture boundaries](terminal-log-format.md#normal-screen-capture-boundaries-and-scope).

If UTF-8 `C3` arrives while paused and `A9 0A` arrives after resume,
Raw gets `A9 0A` and Text gets `!![[FRG:hex=A9]]!!` followed by LF. On an
empty normal screen Terminal gets `é` and LF (body `E9 00 0A 00` in UTF-16 LE
or `C3 A9 0A` in UTF-8). The source decoder retains the leading byte across pause.

## Initial recording preparation

On connect or reconnect with recording enabled, one preparation owns the
30-second budget from the first lookup of the effective log destination
through opening all selected files, checking append targets and writing
required BOMs. Run the Windows lookups and file work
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
attempt. See [preparation deadlines](file-preparation.md).

## Recording state and boundaries

The group states are Disabled, Opening, Recording, Pausing, Paused, Failed,
Finalizing, and Closed. The connection snapshot fixes the selected formats and
effective recording settings. Failure to open a part or make its first data
write for any selected format fails the connection. A later write failure
marks the whole group Failed and leaves transport available for explicit retry.
Each required Text or Terminal BOM is part of preparation. Failure to
write it fails the start. Writing the BOM alone does not complete the first
payload write. Failure on that payload is a start failure even if the BOM
succeeded. The same rule applies to the first payload of a part appended
to a nonempty file.
See the [recording rules](../drafts/receive-logging-issue.md#log-filename-templates).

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
activation after preparing all selected files.

Rust validates and admits [recording interval operations](native-terminal-core.md#recording-operation-interface)
in session order alongside reception. Each event applies at most one interval
transition across all selected formats. Rust determines eligible content and
delivers each eligible tail once even when Pause races EOF or close. C# checks the
connection generation, group state and part ownership and uses Rust's
interval outcome without repeating the terminal checks.

The C# writer owns queue admission, writes, drain, flush and actual release.
The interval can end while the writer still holds
its files. Wait for that release before activating a part that requires those
files. If preparation succeeds but the interval can no longer start, close
the prepared part.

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

The [Text operation table](text-log-format.md) applies on both screens.
Preserve received CR and LF. Represent formatting, queries and string
payloads as printable markers.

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

One owner serializes each part in order. The [recording buffer rules](resources-and-validation.md#recording-buffers)
distinguish queued bytes from the number written to each file.
Buffers may be split into bounded I/O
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

One C# recording owner coordinates Pause, Resume, Retry, receive completion,
disconnect and explicit close. Rust supplies the ordered cutoff and contents.
The close coordinator forwards the user's wait or loss decision to that
recording owner. Callers can observe completion and actual release separately.

An accepted explicit close protects its pending recording work before any
long-running drain or prompt wait; Continue waiting keeps that protection.
Only unresolved recording work triggers the log-loss choice, and the later
explicit loss action remains available. Distinguish completed save, incomplete
recording, cleanup adoption and actual release, including when transport alone
is pending. Overlapping intents share admitted work and once-only finalization;
observation cancellation does not stop owned work. EOF retains its distinct
directional meaning and part/session ownership. Existing resource admission and
cleanup adoption remain with their established owners.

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

## Input ordering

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

Use one session entry point for ordinary keyboard input from the desktop,
tests and workload measurements. It accepts committed text, Enter, Backspace,
Tab, special keys and Ctrl letters (A through Z). A successful send completes
after transport submission completes and the session applies any local echo
due. Measure send latency at this entry point, independently of snapshot
capture.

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

Apply the [native transmit limits](native-terminal-core.md) to each encoded
chunk. For ordinary input, encoder preflight raises `ArgumentException`
when it detects a size limit violation. An earlier reservation for UTF-8
local echo can exhaust the session budget and raise `ResourceLimitException`
before the encoder runs.
C# maps status 2 from `tc_transmit_boundaries`, `tc_transmit_closure`,
`tc_input_text` and `tc_input_progress` to a size or capacity
`InvalidDataException` without incrementing `UnsupportedErrors`. This rule
applies only to these four calls. UTF-8 and legacy encoder output buffers
retain the shared error handling. Preserve whole-paste admission and session budgets.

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
across equivalent workloads.

For ordinary input and paste, the transport reports how many terminal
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

Session operations are independent of WPF. Receive observers see ordered
output without consuming it away from the terminal or recorder and without
waiting for a rendered frame. See [macro integration](../drafts/future-macro-design.md).

## Verification

Check the profile with `logging.encoding` omitted and with each allowed
value. Reject `null`, `""`, `"UTF-8"`, `"shift_jis"` and a number even
with all formats off. Disable Text and Terminal, save, then re-enable one
and verify that the selection survives. Check both UI languages. Change
the stored value while paused. Resume and retry keep the captured value.
Reconnect reads the edited value, including for a fixed append target.

Apply these [append checks](#appending-to-an-existing-log) independently
to Text and Terminal. Include a valid sibling and a missing file. On
rejection, check every existing byte and verify no BOM or payload is added.

| File bytes before append | UTF-16 LE | UTF-8 |
| --- | --- | --- |
| New or empty, write access only | Reject | Reject |
| New or empty, read and write access | Prepare `FF FE` | Leave empty until first payload |
| `FF FE` or `FF FE 3D D8 00 DE` | Append | Reject |
| `41`, `EF BB BF` or `F0 9F 98 80` | Reject | Append |
| `FF FE 42`, `FF FE 3D D8` or `FF FE 00 DE` | Reject | Reject |
| `41 E3 81`, `FE FF`, `FF FE 00 00` or `00 00 FE FF` | Reject | Reject |

For each log file encoding, compare native bodies and file bytes separately
against independent expectations. Raw must match at both boundaries with
Raw alone and with all three formats. With UTF-8 terminal payload `41 E3`
before pause, `81` during pause and `82 FF` after resume, expect exactly
`41 E3` and `82 FF` in the two Raw parts. Race receive with cutoff,
repeat EOF and close, and check that late results cannot enter a replacement
part. With Raw disabled, expect no Raw
output at the adapter and no Raw file.

On a blank normal screen with local echo enabled on Telnet or serial,
receive `ESC ( 0`, echo `q`, then receive `q`. Verify Raw `1B 28 30 71`,
Text `!![[ESC:"(0"]]!!─` and display `──`. With no intervening capture,
an orderly stop writes `──` to Terminal (body `00 25 00 25` in UTF-16 LE
or `E2 94 80 E2 94 80` in UTF-8).

Repeat from a fresh screen for each of these cases.

- Receive `ESC (`, echo `X`, receive `0q`. Expect `X─` on screen and
  `!![[ESC:"(0"]]!!─` in Text. Echo cannot complete the pending designation.
- Receive `a`, echo `X`, receive `CSI 2 b`. Expect `aXaa` on screen and
  `a!![[REP:2]]!!` in Text. Echo cannot replace the peer's last graphic.
- Receive `ESC ( 0`, echo `ESC ( B`, receive `q`. Expect `q` on screen and
  `!![[ESC:"(0"]]!!q` in Text. Raw still contains `1B 28 30 71`.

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
Include valid input larger than 1 MiB, source-maximum and 1 KiB
confirmation boundaries, settings changes during preview,
huge-line/grapheme preview and exact send, Stop inside short/long graphemes,
both-screen Terminal recording from retained spellings, Raw/Text and outbound
text independent of display storage omission,
shared versus copied paste storage, application/target capacity pressure, reserved closure
under pressure and delayed actual release. Full broadcast preflight must reject
a final-target failure or deadline expiry without sending any start marker.
