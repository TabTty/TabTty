# Complete Rust terminal module design

> Recording semantics update, 2026-12-10: the [Text receive-log
> contract](text-log-format.md) supersedes edited-row Text/whole-unit logging
> eligibility assumptions in this design. Preserve source spellings before
> display normalization; Text is not serialized from edited screen rows.
> ADR 0007's Rust semantics / C# file-lifecycle allocation is unchanged.
> The [Terminal contract](terminal-log-format.md) now defines incremental normal
> content and final alternate-screen snapshots. This is documentation only,
> not implementation or validation of either new recording format.

Architecture direction accepted on 2026-11-16 in
[ADR 0007](../adr/0007-complete-terminal-processing-in-rust.md).
The [implementation status](implementation-status.md) records the implemented
ownership boundary and the validation results. The recording-interface design is
confirmed through Q5. Q6-Q8 confirm shared interpretation rules with separate
admission and execution walks and their verification contract. The
[closure design](tab-and-window-closure.md) records Q9's ownership scope,
amended Q10's common transfer-window closure policy for explicit, bulk, and
automatic tab removal, Q11's named complete operations, and Q13's failure
results and ownership after a caller stops waiting. Accepted Q12a preserves an
open close confirmation when an ordinary transfer completes for the same target.
Accepted Q12b lets a later window-close request join an existing tab closure and
handle the other tabs with any required confirmation, without duplicate work or
requiring the user to retry. Q14 in the
[architecture interview](../drafts/terminal-architecture-deepening.md) accepts
the exceptional changed-target outcome and confirms candidate 3's final shared
understanding. All three designs are ready for separately requested implementation.

On 2026-11-18, Q20-Q22 and Q24-Q27 of the separate
[whole-codebase interview](../drafts/whole-codebase-architecture-deepening.md)
accepted the shared-grapheme ownership/interface, pinned emoji recognition,
bounded stored spelling and revised paste policies. The user's restored Q26
original shared-budget policy supersedes the later independent Q28-Q29 branch
for accounting only. The configurable 512 MiB default source cap and
confirmation for CR/LF or source size above 1 KiB remain accepted.
The accepted decisions are consolidated below.
Candidate 6's final Q23 review was accepted on 2026-11-18. This records specification work,
not implementation or runtime verification of those amendments.

## Scope and ownership

The table gives the target allocation for the
[connection migration](https://github.com/TabTty/TabTty/issues/294).
Descriptions below of C# submitting terminal events in session order document
the earlier terminal-only integration. In the target design the Rust session
orders those events, including the cutoff for each recording interval.

The [codec decision record](../drafts/terminal-codec-consultation.md) records
47 supported encodings. Use Win32 strict conversion and Windows ICU for the
designated identities. Windows ICU supplies the Japanese JIS shift sequences
and repertoires. Rust owns integration, source separation, VT framing,
resource admission, exact-send validation, and result delivery.

For EUC-JP and ISO-8859-10/11/14 receive conversion, the Rust receive module
opens an ICU converter on first use within each walk of a source's input
batch. Estimate and Execute each reuse their converter for the rest of that
walk and release it when the walk ends. If a character spans batches, the
receiver retains the pending bytes and their byte-level recording eligibility.
For JIS, each source keeps its stateful converter across batches to
preserve character-set designations. Estimate uses an independent copy of
the source state, and Execute starts from that source's live state.

Malformed input follows the receive encoding's recovery rules. For example,
EUC-JP `8F A1 0A` produces one U+FFFD followed by one line feed, and reception
continues. If ICU initialization fails during terminal reception, report a
converter failure and end only the affected session. Retain the available
output and mark the capture incomplete. For example, receiving valid EUC-JP
`A4 A2` (`あ`) while ICU cannot be initialized must not produce U+FFFD.

If initialization fails during Estimate, the rejected batch leaves live Rust
terminal state unchanged and publishes no terminal effects. If it fails during
Execute after admission, stop at the point of failure. Earlier changes from
that execution have no rollback guarantee, and the batch is never replayed.

Complete the existing [terminal and encoding](terminal-and-encodings.md),
[session and recording](session-and-recording.md), and
[history observation](ai-history-observation.md) contracts in Rust. Their
accepted behavior remains authoritative. Complete coverage means those
contracts, including their deliberate exclusions, rather than every xterm/VT
extension. The SSH allocation in ADR 0001 and the tab identity in ADR 0002 remain.

| Responsibility | Owner in the target design |
| --- | --- |
| All 47 receive/transmit encodings, independent source state, exact-send and malformed-unit behavior | Rust terminal module calling the approved converters |
| VT parsing, charset/rendition/modes, normal/alternate screens, Unicode clusters/width, retained rows, reflow and anchor/revision metadata | Rust terminal module |
| Terminal-dependent key/mouse encoding, replies, strict input preflight, codec closure and local-echo effects | Rust terminal module |
| Raw byte selection and ordered delivery of the original terminal payload for each recording interval | Rust session |
| Receive-only Text conversion, combined display and Terminal capture, bounded output bytes and interval/fragment state | Rust terminal module |
| Bounded screen/history capture, literal history search, checkpoints and content/retention validation | Rust terminal module |
| Saved profile, input permissions, broadcast recipients and cross-tab coordination | C# application |
| Per-attempt transport, generation isolation, ordered input and replies, receive, geometry, recording boundaries, EOF and disconnect | Rust session |
| Selected formats, recording groups and parts, file preparation, bounded writer admission for all formats, disk writes, flush and actual file release | C# recording modules |
| AI counterpart permissions, external handles/expiry, JSON/frame sizing, ordered publication | Existing C# AI collaboration module |
| WPF windows/panes, fonts/rendering, IME and native mouse capture, UIA presentation, visual highlighting and view navigation | Existing C# presentation modules |

The Rust session orders terminal events and owns the authoritative state for
the lifetime of the terminal. C# may hold owned immutable snapshots and presentation
caches; it does not maintain a mutable C# terminal replica or call managed
codecs/parsers to complete a Rust terminal operation.

When Text is selected, Rust converts eligible received bytes in arrival order.
Terminal captures eligible retained display content, including enabled local
echo. Both use the same source decoding and VT interpretation rules.

The Rust session applies each receive, resize and receive-EOF event once.
Rust updates the display and delivers eligible recording output under the
selected format contracts. Only the display generates replies. Apply these three
operations together when moving coordination into Rust. Verify that a cursor
position query produces one reply and that EOF flushes an eligible Text tail
once. Enabling Text must preserve the same display and cursor as disabling it.

EOF finalizes reception, not retained display/history ownership. Disconnect
and tab movement preserve the applicable Rust state until its actual owner
releases it; reconnect creates a new session generation.

### Moving rows into and out of scrollback

The normal screen selects which terminal rows move into scrollback and which
return to the screen. Scrollback updates its byte count, unwritten Terminal cells,
cell capacity and history index as its rows change. For example, shrinking a
four-row screen to two rows moves the top two rows into scrollback. Growing it
back immediately restores those same rows with their original identities.

When scrolling or reflow causes a qualifying retirement, the Rust model stages
the Terminal bytes and corresponding written state before releasing the content.
Use the [normal-screen capture scope](terminal-log-format.md) for the trigger.
Rows moved into scrollback remain retained. A rejected resize commits neither
staged bytes nor changes to written state. Text records the received stream
independently of row movement.

When only the height of the normal screen changes, preserve the prepared index
coverage of rows that stay in scrollback. Limit index maintenance to the rows
that move and the index entries affected by that move. For example, with
100,000 retained rows already indexed, reducing the height from 40 to 39 rows
at the same width moves one row into scrollback. The next history read or
search can use the existing index for the unchanged rows.

### Reading a terminal row

The Rust row module owns the order of stored text, blank cells and zero-width
format characters, together with their display columns, widths and surviving
tab spans. Display text, position mapping and history range verification read
the row in that order. Each consumer takes the facts it needs. History
verification can stop at the end of the requested range. Simple rows with
one display column per UTF-16 unit can keep their positions implicit.

For default tab stops, display text for a row starting with `A`, TAB and `界`
has seven spaces between the characters. Terminal preserves the intact TAB
and reads `界` once as a two-cell character. Text records the received TAB
regardless of subsequent edits to its display span.

When a snapshot needs a changed row, derive its display text and any required
position mapping in one traversal of the stored cells. Decide whether explicit
positions are needed during that traversal. For `ABC`, UTF-16 offsets already
give the display columns. In `A界B`, the same traversal places `B` at UTF-16
offset 2 and display column 3, both zero-based.

### Positions within a wrapped logical output line

Use one Rust rule to derive the next row's logical line ID and starting
positions during receive, reflow, history indexing and display snapshot
preparation. A soft wrap carries the ID forward. Advance the UTF-16 offset by
the preceding row's retained UTF-16 length and the stored-character offset by
its stored character count. A hard line break starts a new logical line with
both offsets at zero. When the start of a normal-screen logical line leaves
history, preserve the ID and offsets of the earliest surviving row. Each
caller obtains only the positions it needs. In particular, display snapshots
use the ID and UTF-16 offset without an additional scan to count characters.

At four columns, feed `e` + U+0301 followed by `ABCD`. The row starting with
`D` belongs to the same logical line and starts at UTF-16 offset 5 and
stored-character offset 4. Check the position of `D` after reflow and after
the first physical row leaves history. After an explicit CRLF the next line
has a new ID and starts at zero in both units.

## Coverage that replaces managed execution

| Current managed route | Required native behavior |
| --- | --- |
| Legacy encoding at model creation | Every supported encoding starts in Rust, including independent DATA/stderr partials, JIS/kana states and strict transmit preflight |
| Resize after reception | Reflow normal/parked output with retained row/logical anchors, recording provenance, wide clusters and retirement semantics intact |
| Alternate screen and additional controls | Implement the complete contracted screen/mode/control behavior, including per-source REP, scrolling regions, tabs, save/restore, reset, replies and input modes |
| Recording start/pause/resume/retry/EOF | Apply eligible interval transitions and native recording-position continuity without replacing the terminal model |
| AI screen/history access | Produce bounded immutable observations and opaque validation metadata directly from the authoritative Rust model |
| Observer attachment | Expose ordered bounded results without selecting another terminal implementation; preserve future macro constraints |
| Snapshot/effect size or quota pressure | Apply bounded native preparation and the existing explicit resource policy; resource pressure never selects C# |
| Missing/mismatched native binary or diagnostic managed selection | Report packaging failure; production has no managed-terminal mode |

Unknown well-framed controls outside the product contract are consumed/ignored
as specified. A control that the contract supports but Rust has not implemented
is a replacement-readiness defect, not a new product exclusion or a reason to
hand off. Do not silently reduce encodings, retained content, logging formats,
source independence, or observation features to meet this design.

## Ordering, effects, and the interface

Keep one ordered mutation stream per session, including receive, accepted
input/echo, resize, recording transitions, EOF, and close. The Rust session
selects Raw bytes after protocol filtering and before decoding, as specified
in the [receive contract](session-and-recording.md#receive-and-display-operations).
SSH/SFTP protocol bytes remain
outside terminal parsing and session logs. File writers, network waits, WPF
dispatch, and JSON serialization stay outside terminal mutation work.

The ordinary interface carries terminal intentions and returns bounded owned
results. Its implementation hides parsing, projection state, position tracking,
and consistency metadata. It must not expose a callback-wiring recipe, mutable
rows, or a caller-controlled Rust/C# choice. Accepted Q4 selects the named
recording operations below. Native ABI layout and implementation-specific
ownership types remain implementation design details.

Native admission validates the complete requested operation and reserves its
bounded peak state/effect charge before mutation. Bounded batching must keep
the existing scheduler fairness and cancellation opportunities. A rejected
input does not advance live encoder state or emit a prefix. Transport submission
results determine when encoder progress and local echo are committed under the
existing input contract; speculative echo and automatic resend remain excluded.

Snapshots, observation pages, and queued recording effects cannot borrow native
memory across mutation or disposal. Use explicit owned immutable results and
account for native state, copies, in-flight output, and cleanup until their
actual release. Admission is not disk durability or remote receipt. Late
results belong to their original session/recording generation.

Define cells, Unicode scalars, grapheme offsets, UTF-16 offsets and UTF-8 byte
counts separately at the seam. Preserve their existing meanings rather than
using one integer offset interchangeably. C# display/layout and UIA adapters
consume these results without reconstructing mutable terminal state.

## Shared grapheme operations

Use one Rust rule authority for joining, cell width, drawing-aid eligibility and
scalar/grapheme/UTF-16/UTF-8 measures under the
[pinned terminal policy](terminal-and-encodings.md#pinned-emoji-recognition).
C# retains authority, broadcast coordination and recording-file I/O.
Rust orders each target's authorized submissions. WPF retains shaping and presentation. Neither runtime Unicode
categories in C# nor font shaping decide terminal semantics. No managed fallback,
swappable Unicode provider or new third-party crate is introduced.

Q21 selects named complete operations with owned immutable unit plans at the
existing terminal/input/observation seam. Complete paste analysis works without
a live terminal model, but still belongs to an admitted input/preview operation
with charged storage. The ordinary caller requests complete analysis, sending
or observation; it does not drive a scalar loop, cursor protocol, internal page
iterator or a native-reservation recipe. The managed adapter hides those steps.
This supplies depth through complete obligations, locality for shared rules and
leverage across existing consumers rather than a second public Unicode workflow.

Use the same bounded Rust scan for paste confirmation with or without
cancellation. In one pass over each page, validate UTF-16 and allowed controls,
count completed graphemes and line breaks, and carry the context into the next
page. The C# adapter checks for cancellation between pages and before publishing
the completed result. This removes the second pass over the same page for line
counts and validation. Each target still checks the complete input against its
transmit encoding before sending.

Verify that a CRLF at a page boundary counts as one line break and that an
`e` followed by combining accents spanning several pages counts as one grapheme.
A forbidden DEL on the final page rejects the entire paste. Cancellation during
analysis produces no confirmation dialog, payload, or bracketed-paste opener.

Analyze the exact complete immutable input, including its final page, before
reporting success. Malformed UTF-16 or forbidden controls reject the whole
not-yet-started operation without replacement, normalization, live encoder
progress, prefix submission or local echo. Internal page splits carry decoding
context, including a split surrogate pair; a page end is not an input end or
grapheme boundary. A large valid input grapheme is traversed using bounded
continuation state and offsets, not a temporary copy of the entire grapheme.
Compact/bounded indexing must not require a descriptor for every scalar or
grapheme. An owned input plan is not the display's 256-scalar retained prefix.

Shared segmentation/counts do not prove target encodability or input permission.
Every frozen target performs strict whole-input preflight against its current
generation, encoder, settings and mode basis, and admits its required resources
before any target sends a payload/start marker. Revalidation recognizes held
reservations without double charging them. See
[input ownership](session-and-recording.md),
[broadcast preparation](broadcast-input-operations.md) and
[paste resources](resources-and-validation.md) for shared source retention,
the configurable source-text cap (default 512 MiB of actual UTF-16 bytes),
confirmation for CR/LF or source size strictly above 1,024 bytes, the 30-second
broadcast preparation deadline and reserved cleanup rules. Charge the physically
shared source once, alongside terminal
state and actual paste work/copies in the application-wide 4 GiB envelope.
Each target uses the existing 2 MiB/256-unit input-work allowance, shared with
its other input rather than an additional paste pool; the entire shared source
is not charged again to that allowance. The per-session 2 GiB terminal-state
sublimit and local-echo state admission remain. Q27 permits Stop at the next
complete scalar or required larger indivisible codec/control unit, even inside
a grapheme, while keeping CRLF indivisible. Internal chunk completion is neither
a completed grapheme count nor an additional pacing delay.

Keep source/REP spelling, editable-grid tails and receive-log conversion state
independent. Each stored cluster spelling retains its first 256 scalars,
while bounded break state advances over all eligible input, including omitted
continuations. Width/drawing-aid facts use the retained prefix. One owner's
saturation cannot return early from an entire source operation or bypass another
projection or eligible recording stream. Estimate and Execute share definitions
but start from their own valid state. Preserve ordered intermediate width changes
through retained scalar 256; later omitted suffixes do not alter stored geometry.
Terminal captures the retained display spelling on both screens. Text converts
every eligible received scalar and operation, and Raw preserves the eligible
bytes. REP uses the retained source spelling for display execution. See the
[bounded-spelling contract](terminal-and-encodings.md#bounded-stored-spelling-and-complete-stream-segmentation).
This normal storage omission does not invoke session or recording failure.

Observations own text and authoritative stored spans from the same capture,
generation, projection and range, with explicit offset units and required
cell/drawing facts. Preserve VT-separated spans, zero-cell content, wide-cell
continuations and generated projection separators. UIA must not re-segment an
exported concatenation to reconstruct spans; WPF consumes supplied drawing-aid
facts. Ownership keeps a result readable after mutation/disposal, but does not
make it a valid basis for a later live operation. UIA's stable-anchor/eviction
collapse and AI history's authority, expiry and content/retention checks remain
distinct. Internal pages never authorize UIA `GetText` truncation or change AI
external page/result limits. If the next stored span cannot fit, return the
existing narrow resource/provider failure without false progress.

Pin Unicode 17.0.0, UAX29 r47, UAX11 r44 and Emoji 17/UTS51 r29. The build manifest
must identify the exact versioned sources and hashes for `EastAsianWidth.txt`,
`auxiliary/GraphemeBreakProperty.txt`, `DerivedCoreProperties.txt` (InCB),
`extracted/DerivedGeneralCategory.txt` (Mn/Mc/Me), `emoji/emoji-data.txt`,
`PropList.txt` (the full Variation_Selector property), `emoji-sequences.txt`,
`emoji-zwj-sequences.txt`, `emoji-variation-sequences.txt` and `emoji-test.txt`.
Record actual download paths, range expansion, property defaults, set union and
the accepted qualification/multi-scalar filtering. Provide reproducible
generation/checking, source/version/hash and data/schema compatibility checks,
and applicable Unicode license notices. Missing, corrupt or incompatible native
code/data fails packaging/initialization explicitly; session-free analysis uses
the same checks. No runtime download or OS-data substitution is permitted.

Future verification uses the official pinned GraphemeBreakTest corpus plus
independent specified width/placement/content expectations through the ordinary
interface. The former managed heuristic, generated lookup itself and a displayed
combined glyph are not independent oracles. Cover every relevant byte/scalar/page
split, invalid final input, source/projection isolation, authoritative observation
lifetime, 255/256/257 and much longer continuations, exact outbound input and Stop.
Include heart + VS16 + 254 acute accents + VS15: omitted scalar 257 cannot shrink
stored width; with 253 accents the retained VS15 at 256 does shrink it. Include
woman + 254 acute accents + ZWJ + laptop + grinning face: the omitted laptop must
advance break state so grinning face begins a new stored span. These are required
future observations, not executed conformance tests or measured performance.

## Shared interpretation rules (accepted Q6)

Concentrate source-side incremental receive decoding, BOM/charset handling,
VT framing, parameter interpretation, completed-unit classification, parser
limits, and continuation rules in one Rust module. Admission and execution
use the same definitions rather than separate support lists or independently
implemented decoder/parser state machines. Cover all contracted encodings
and controls under ADR 0007, not only the current partial implementation.

Shared rules do not merge source states or forbid isolated preview state.
Preserve DATA/stderr independence, source-local last-printable/REP meaning,
chunk versus EOF behavior, local-echo ordering, and incomplete-unit recording
provenance, including independently executed embedded C0 controls.

Resource admission and terminal execution retain distinct responsibilities.
Admission validates the complete operation and reserves bounded peak state,
working-memory, and effect charges before authoritative native mutation.
Execution applies admitted meanings to the appropriate Rust projections.
The interpretation module does not own screen/history, recording files,
session scheduling, or transport. Stateful screen effects remain execution's
responsibility; estimating their possible resource growth remains admission's.
Parsing alone does not establish that applying an operation fits the budget.

For the commands currently grouped under `Csi::Edit`, the shared interpreter
identifies the requested operation, its target and its parameters from the
complete CSI sequence. For example, `CSI 2 J` erases the active screen and
`CSI 3 J` requests scrollback erasure. Estimate uses the interpreted operation
to bound resource needs. Execute applies it to the current screen state. For
`CSI 3 L`, Execute inserts as many of the three requested lines as fit in the
scrolling region. Text retains the request as `!![[IL:3]]!!`. Terminal
reflects the actual display edit at its applicable capture boundary.

### Shared admission and execution walks (accepted Q7)

Use one private interpretation interface with Estimate and Execute consumers.
For a valid operation, first walk the input with isolated source state and a
bounded estimation workspace. Reserve the admitted peak state/effect charge,
validate the input and preparation basis, then walk the same input with the
original authoritative source state and Execute. Never begin execution from
the preview's ending state. Both consumers use the same interpretation rules;
neither reparses CSI or maintains an independent support list.

The Rust session orders each complete operation, including the terminal's
preflight, reservation and execution. C# retains global quota ownership.
No parser-state/preparation handle, command tape,
or effect-draining obligation is exposed to the ordinary caller.

Estimate emits no native effects and does not change live source, projection,
or recording state. Its state-dependent checks use the actual read-only basis
with bounded charged preview changes, shared screen-transition definitions,
or conservative upper bounds where sufficient. Do not create a second screen
engine to replace the removed second parser. Count-only estimates must not
miss cluster, mode/reset, or recording-provenance consequences. A whole-screen
clone is not assumed; preview memory is accounted before growth.

Keep input and the relevant source/configuration/projection/recording/geometry,
pending-effect, and capacity basis valid through execution. If hidden phases
allow relevant changes, validate again before mutation; discard stale work and
re-prepare. Any private cache validates exact input and the current allowance,
not just a display/content revision. The historical 1024-byte cache layout is
not required. Invalidation may add walks beyond the normal two.
Track held reservations and expected accounting changes explicitly. Revalidate
using the current operation's existing reservation without charging it twice
or invalidating preparation solely because its own reservation was granted.
Unexpected changes to the preparation basis still invalidate it.

Charge source snapshots, input ownership, preview workspace, expansion, effects,
and overlapping native/managed copies before allocation or growth. Compact
input or REP is not permission for unbounded output. Do not shorten retention,
evict history early, or publish a prefix of a rejected operation to fit.
Earlier accepted operations and Raw bytes already delivered to the writer
retain their original ownership. Repeating a preview never emits Raw bytes.

Before authoritative execution, cancellation releases private preparation
without native prefix effects. Once execution starts, cancelling a wait does
not roll it back or abandon delivery/cleanup. Unexpected execution failure
after successful admission is not an ordinary resource rejection with a
rollback guarantee; follow the affected-session policy without replay.
Recording-only refusal continues to follow Q5, preserving valid terminal
updates and unrelated effects. Preview never changes live recording eligibility.

This choice removes duplicate interpretation definitions while retaining the
admission/execution structure. It does not establish a speed or memory advantage
without measurement. Independent expected outputs and functional/overload/
performance checks remain required. Q8 of the
[architecture interview](../drafts/terminal-architecture-deepening.md) confirms
candidate 2's complete design and verification contract.
Private type layouts and native ABI details are implementation design work;
neither implementation nor prototyping is authorized.

## Recording and observation continuity

Keep the recording group's selection, start/stop requests, part ownership and
file failures in C#, under session ordering. Rust determines byte eligibility
for Raw and Text, delivers the original Raw bytes, and handles source decoding,
partial Text units, Terminal written state and screen captures.
During pause, reception and display continue. On resume,
each mode applies its eligibility and capture rules. Orderly cutoff, receive
EOF and fatal abort retain their distinct outcomes.

Recording admission or I/O failure stops the selected recording group and
preserves valid display effects. Initial preparation must succeed before
transport startup. Part preparation (including its Terminal BOM) or first
payload write failure fails the connection. Later write failures leave a
healthy transport usable. See the [recording lifecycle](session-and-recording.md)
and [terminal-state failure policy](resources-and-validation.md).
Under accepted Q3, if preparation succeeds for only some projections, the new
interval remains inactive for every selected format. The recording module owns
that group outcome and actual file cleanup; the terminal module cleans up its
attachment and eligibility state without caller-managed repair. The recording
owner handles the applicable connection outcome. Previously written bytes
remain in the file.

### Recording operation interface (accepted Q4)

The C# recording module uses three named operations through the managed terminal
adapter. The names specify terminal meanings, not a new native ABI.

| Operation | Terminal meaning | C# use |
| --- | --- | --- |
| `BeginRecording(projections)` | Begin one new eligible interval across all selected Rust projections, with internal cleanup on activation failure | Start/resume/retry after preparing every selected file and writer admission |
| `CutoffRecording()` | Submit eligible tails once and end recording eligibility using the orderly cutoff rules | Pause/finalization, followed by actual writer completion, flush, and close |
| `AbortRecording()` | End recording eligibility and discard unissued recording-only pending state without normal tail submission | Recording admission or writer failure |

The fixed connection snapshot selects the formats. Begin, Cutoff and Abort
apply to all selected formats, including Raw when it is the only selection.
C# owns the recording group state, part numbers, writer admission and retry
policy. Rust tracks interval eligibility and leaves the Opening, Pausing,
Paused and Failed states to C#. Resume and retry use the same interval rules.
Source decoding and VT interpretation continue while recording is inactive.
Neither cutoff nor abort destroys terminal state.
Receive EOF finalizes its source; it does not end the retained terminal's
lifetime or replace recording cutoff. Subsequent cutoff must not resubmit
content already finalized at EOF.

The adapter owns bounded immutable native results, their ordered delivery for
Raw, Text and Terminal, release, and recording-failure cleanup. For Raw, Rust
supplies the actual bytes. An interval ID alone leaves C# to select bytes
from the receive buffer and cannot satisfy this contract. The adapter manages
result draining, callback cleanup and interval identity internally and returns
the outcome to its caller. A stable internal output seam supplies production writer
admission or a controlled test capture/rejection adapter. Synchronous admission
failure ends group admission and terminal eligibility before the ordered
operation returns; asynchronous writer failure closes group admission at once
and orders terminal cleanup through the session.

Native cutoff completion is distinct from disk durability. The C# recording
module owns the complete file operation and waits for accepted writer work
outside the session mutation guard. It must not transfer that completion or
cleanup obligation to the UI or another recording caller.

Accepted Q5 completes this interface contract:

- Outcomes distinguish applied, already inactive/no change, and rejected
  operations, and report resulting terminal-side recording activity, terminal
  usability, and any failure reason. Native activity covers every selected
  format, including Raw. C# reports the group outcome and actual file completion.
- Begin while already active is rejected before mutation, preserving the
  existing interval and pending recording state. Q3 applies to preparation
  failure for a valid new interval. C# handles an already-recording public
  Resume as a no-op without calling Begin.
- Inactive Cutoff/Abort completes without output, interval increments, or
  decoder/parser/position changes. A connection with recording disabled cannot
  use these operations to enable formats absent from its captured settings.
- Validate session and recording owner identity in the same ordered event
  that applies a completion/failure. An old writer/opening request cannot abort
  a new interval or activate an obsolete part. Identity stays internal.
- Cancellation or invalidation before activation prevents its commit and
  leaves prepared-file cleanup with its owner. After commit, cancelling a wait
  cannot roll back the result, abandon cleanup, or imply durable storage.
  Subsequent stops follow session ordering; pause does not preempt file open.
- Begin success completes native activation and the C# group's non-failing
  publication within the same event. Cutoff success completes final terminal
  delivery/admission and eligibility closure. Successful C# Pause additionally
  requires writer completion, durable flush, and close; those failures are not
  reported as a successful Paused result.
- Recording-delivery failure preserves valid terminal updates and unrelated
  effects, including replies, from the same operation. Never replay that
  operation or drop those effects because recording failed. Internal cleanup
  retains issued resources until actual completion; unrecoverable terminal
  failure still follows the affected-session policy.

### Observation continuity

AI content/revision/retention checks use the Rust model, including edit-then-
restore detection. Final text equality alone is insufficient. AI change evidence
is independent of Text receive order and Terminal written state.
Literal search preserves the contracted Ordinal/OrdinalIgnoreCase comparison,
UTF-16 query/overlap limits, whole-cluster positions, and UTF-8 response limits.
Rust lowercase or normalization is not a substitute for those comparison rules.

Keep [ordered publication](ai-history-observation.md#publication-as-one-ordered-outcome):
terminal validation and C# authority/expiry/cancellation checks, nonblocking
queue admission, and staged-handle activation form one ordered outcome with
terminal mutation excluded. Copying or validating in Rust, releasing exclusion,
and publishing later without revalidation would break that contract. The
internal transition is bounded and synchronous; external callers do not manage
the terminal gate or raw validation callbacks. MCP/permission policy stays in C#.

Future receive observers consume ordered results independently of rendering,
without stealing data from the terminal/logger. Preserve
[future macro constraints](../drafts/future-macro-design.md); this redesign adds
no macro runtime to the initial release. Shared codec use by SFTP must retain
its existing filename rules and strictness without adding a managed codec
callback to terminal processing.

## Windows x64 terminal distribution

Keep one list of required terminal files in the repository. The native build
uses it to determine when its output is complete. MSBuild uses it for incremental
outputs, copying files to build and publish directories, and checking the bundle
before publication. The release script uses the same list to check the actual
files in the publish directory before creating the ZIP. The bundle requires six files.

- `tabtty_terminal.dll` and its build record, `terminal-build.json`
- `Rust-LICENSE-MIT.txt`, `Rust-LICENSE-APACHE.txt`, and `Rust-COPYRIGHT.txt`
- `Unicode-Data-LICENSE.txt`

For the Windows x64 Release ZIP, read `terminal-build.json` from the publish
directory. Require `target` to equal `x86_64-pc-windows-msvc`, `configuration`
to equal `Release`, and `librarySha256` to match the SHA-256 computed from the
DLL in that directory. Report a missing file by name and stop ZIP creation.
An unreadable record, absent required field, or mismatch also stops ZIP creation. Debug builds
remain available for development.

## Verification and replacement readiness

Use the production terminal interface with the real Rust implementation, plus
controlled I/O/publication adapters where effects vary. The interface is the
test surface. Existing real file, transport, WPF, UIA, and publication checks
remain necessary. Test-only C# comparisons can preserve a migration reference;
independent specified expected output also remains required.

Replace tests of the obsolete managed-handoff export with production snapshots,
history reads, recording effects and follow-up input. Check exact Text receive
markers and Terminal display captures against their independent format examples,
including fragmented UTF-8, interleaved SSH stderr and REP. Check parser recovery
after CSI and OSC limit rejection and surviving grapheme and UTF-16 offsets
after scrollback retirement. Preserve ABI and preparation-invalidation tests.
Once these checks cover the observable effects, retire the test-only exporter,
its types and buffers. Live reflow and observation keep their own data.
See [#179](https://github.com/TabTty/TabTty/issues/179).

| Verification group | Required observations |
| --- | --- |
| Windows x64 terminal distribution | Remove each required file in turn from a prepared bundle and verify the publish precheck names it. Repeat in the publish directory before archiving. A complete Release bundle passes. A Debug DLL with its matching Debug record, a record for a different target, and a DLL hash mismatch each prevent ZIP creation. |
| Native-only execution | Every supported creation/operation/encoding remains Rust; zero managed starts, handoffs, fallback calls or mutable managed replicas, including fault and pressure paths |
| Encoding and input | All 47 identities, chunk splits/malformed input, independent sources, Windows/ICU mappings, strict rejected sends, terminal keys/mouse, paste closure and accepted local echo |
| Shared interpretation | Independent expected state/replies/recording bytes; full command spelling, partial and EOF behavior, embedded controls once, parser limits and numeric overflow; no authoritative native state/effect change on admission rejection |
| Terminal state | Contracted control/mode combinations, full-screen use, reflow/retirement, alternate parked output, reset, Unicode clusters, snapshots and retained disconnected tabs |
| Recording lifecycle | All format selections, every old/new part's complete bytes, partial units at pause/resume, literal-prefix and TAB boundaries, alternate transitions, EOF, failure/retry, repeated/invalid operations, cancellation before/after activation, stale writer failure, and valid non-recording effects despite recording rejection |
| Observation | Screen/history/search with native state, edit-then-restore, eviction, Unicode offset units, permission/cancellation/expiry and queue-rejection races |
| Ownership and overload | Pre-mutation rejection, bounded working/results memory, delayed native-result disposal, stale generation completion and actual I/O cleanup |
| Performance and presentation | Existing responsiveness, retention and recording workloads, now also crossing resize/alternate-screen/recording/observation paths; real WPF frames and memory peaks |

Historical 2026-11-15 results demonstrate the partial implementation only.
Re-run the relevant acceptance workloads after the complete replacement;
neither functional parity nor Rust residency alone proves the response target
or whole-process memory outcome. Preserve failed/overload results as evidence.

After implementation is separately authorized, migrate against a frozen test
reference, complete feature/encoding coverage, run cross-feature and integration
checks, then remove production managed selection/handoff and verify packaging.
The dependency policy continues to permit Rust and its standard library under
ADR 0007; this design introduces no third-party crate. The recording-interface
design and shared-walk parser design are confirmed. Closure scope, named
complete operations, and failure/abandoned-wait rules are accepted, together with
Q12a's confirmation-progress and Q12b's joined tab/window-closure rules. Q14
accepts the exceptional changed-target outcome and completes final confirmation.
All three designs are ready for separately requested implementation. This review
performed no implementation, prototyping, or runtime validation; current source
still implements the earlier partial Rust design.
