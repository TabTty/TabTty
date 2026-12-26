# Rust terminal core

[日本語](native-terminal-core-ja-jp.md) · [Session ownership](../adr/0006-order-session-operations-in-rust.md) · [Terminal state](../adr/0007-complete-terminal-processing-in-rust.md) · [Recording](../adr/0012-record-payload-text-and-display-results.md)

## Scope and ownership

The Rust session orders terminal operations from connection setup to the
final receive cutoff. The terminal model remains available for browsing in
a retained disconnected tab. C# owns authorization, file operations and
presentation. Its adapters pass the results to the originating session.

The [codec reference](../drafts/terminal-codec-consultation.md) records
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

The [terminal and encoding](terminal-and-encodings.md),
[session and recording](session-and-recording.md) and
[history observation](ai-history-observation.md) contracts define the
supported controls, encodings and observations.

| Responsibility | Owner |
| --- | --- |
| All 47 receive/transmit encodings, per-source decoding, exact-send and malformed-unit behavior | Rust terminal module calling the approved converters |
| VT parsing, charset/rendition/modes, normal/alternate screens, Unicode clusters/width, retained rows, reflow and anchor/revision metadata | Rust terminal module |
| Terminal-dependent key/mouse encoding, replies, strict input preflight, codec closure and local-echo effects | Rust terminal module |
| Raw byte selection and ordered delivery of the original terminal payload for each recording interval | Rust session |
| Receive-only Text markers and characters, Terminal capture of display results, bounded UTF-16 LE output for both formats and interval/fragment state | Rust terminal module |
| Bounded screen/history capture, literal history search, checkpoints and content/retention validation | Rust terminal module |
| Saved profile, input permissions, broadcast recipients and cross-tab coordination | C# application |
| Per-attempt transport, generation isolation, ordered input and replies, receive, geometry, recording boundaries, EOF and disconnect | Rust session |
| Selected formats, recording groups and parts, file preparation, bounded writer admission, log file encoding, disk writes, flush and actual file release | C# recording modules |
| AI counterpart permissions, external handles/expiry, JSON/frame sizing, ordered publication | C# AI collaboration module |
| WPF windows/panes, fonts/rendering, IME and native mouse capture, UIA presentation, visual highlighting and view navigation | C# presentation modules |

The Rust session orders terminal events and owns the authoritative state for
the lifetime of the terminal. C# may hold owned immutable snapshots and presentation
caches; it does not maintain a mutable C# terminal replica or call managed
codecs/parsers to complete a Rust terminal operation.

### One terminal model per session

One model owns both screens and the normal screen's scrollback. During
execution the interpreter resolves each printable character once. Text
takes eligible received characters before display edits and serializes
received operations in arrival order. It retains byte provenance, incomplete
units and literal marker prefixes as needed for [Text output](text-log-format.md).
It has no separate decoder, VT parser, character set, grid or row index.

Only display execution edits rows and generates replies. Terminal captures
surviving display content, including enabled local echo. The grid tracks
unwritten content, TAB spans and wrapping. History retains anchors and
revision evidence independently. Neither LF nor a flush reconstructs Text
from rows, so reflow needs no Text offsets or row comparisons.

The session applies each receive, resize and receive-EOF event once. Enabling
Text leaves the display, cursor and terminal replies unchanged.

A resize prepares one private plan for the display, including any staged
Terminal output and written-state changes. The adapter reserves the peak
charge once, validates the plan against the current model before applying
it and reconciles actual ownership after application or disposal. Cancellation
or a stale plan leaves the display and recording effects uncommitted.
Text needs no resize operation.

EOF finalizes reception, not retained display/history ownership. Disconnect
and tab movement preserve the applicable Rust state until its actual owner
releases it; reconnect creates a new session generation.

### UTF-16 for Text and display

During Execute, the interpreter applies the active terminal character set
and encodes each resolved ordinary received scalar in UTF-16 once. The
same one or two code units are available to Text and the display before
edits or storage limits apply. Each stores its own eligible content.
For example, DEC special graphics maps `q` to U+2500, so both use `2500`.
A supplementary scalar produces one surrogate pair shared by both.

This count starts at the resolved scalar in the live operation. It excludes
source decoding, including any UTF-16 used by Win32 or ICU, and the isolated
[Estimate walk](#shared-admission-and-execution-walks). Estimate publishes
no text. Generating marker syntax and converting the file body are separate
from encoding a received scalar. The file encoding has no effect on either walk.

Each consumer applies its own eligibility rules. Enabled local echo goes to
the display alone. An eligible continuation beyond the display's
[stored prefix](terminal-and-encodings.md#bounded-stored-spelling-and-complete-stream-segmentation)
still goes to Text. Controls, escaped literal prefixes and malformed or
partial input follow the [Text rules](text-log-format.md). The hex in
`BAD` and `FRG` describes the original eligible bytes. REP reuses the saved
graphic for display and contributes one received operation to Text.

Extending a grapheme reuses the stored UTF-16 prefix and adds the new
units. Width and placement can change. Neither extension, reflow nor
Terminal capture re-encodes the retained scalars. Copying existing units to
new cells or an output buffer preserves their order without normalization.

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

Use the same rows for native snapshot admission, managed copy sizing and
export. On the normal screen include scrollback and the active rows. On the
alternate screen include only its active rows. An empty snapshot has no row
cost. Keep all hidden storage charged, including parked screens and retained
history. AI history reads still use the normal screen and its scrollback.

In each exported `RowView`, `display_only` is 1 for the trailing rows
included solely for page paint and 0 for the text prefix. Recompute
the prefix length from each snapshot even when reusing cached cells.
A received line break can make an unchanged blank row part of the text.

An intact trailing TAB need not add spaces to display text. Once a wrap
exposes a tab's spaces, keep them selectable when the fragments rejoin.
This includes a tab split across rows and a tab ending at or before the
wrap whose following text was erased. Terminal still records the intact TAB.

If retention removes the beginning of the first logical line, report the
removed display length in UTF-16 units in `SnapshotView.retired_display_units`
and in terminal columns in `SnapshotView.retired_display_columns`. Otherwise
report zero for both. Use columns to map surviving cells when an edit changes
the retired text's UTF-16 length before the next snapshot.
For example, retiring `A` and two spaces from an expanded TAB advances the
display position by three even when `RowView.logical_offset` advances by
only one history unit.

`SnapshotView.retired_trailing_marks` counts consecutive zero-width format
marks at the end of that removed display prefix, including marks on the
second cell of its last wide glyph. Return zero if there is no such run.
Of these marks, `SnapshotView.retired_cell_marks` counts only those at
the boundary column, excluding marks inside the glyph. Use this subset
when mapping an ordinal within a single cell.
Receiving another mark at the surviving boundary cannot preserve a
selection of a retired mark.

Before changing the width, `tc_reflow_origins` reports where each retained
continuation starts in its normal-screen logical line, including when that
screen is parked. When a hard break replaces a wrap, include the former
continuation at column zero of its new line. This includes breaks caused
by line insertion, deletion and partial scrolling. A surviving continuation
has an entry even if intervening rows disappeared. A removed continuation
has no entry and cannot transfer its selection to a replacement row.
Each 40-byte entry contains
five signed 64-bit integers in order — the physical row ID, the preceding
display column count, the preceding run length of format marks, the count
from that run belonging to the boundary cell and the current logical line ID.
Include any retired prefix. Use the cell count when mapping a mark at the
start of a continuation.
Query the entry count with zero capacity, then copy into caller-owned storage.
Neither call exports a display snapshot or invalidates a prepared resize.
Publish the mapping to holders of the old layout when the normal page
actually reflows. Bit 0 of `Effects.reserved0` reports that event, even if
the same input parks the page again. While the alternate screen is active,
hold one pending mapping across width changes. Discard it if the width
returns to the parked page's width without a normal reflow.

`tc_reflow_changes` uses the same count and copy convention. It reports edits
since the last normal-screen reflow in row order. Track boundaries that
were continuations at that reflow, including those now separated by a
hard break. A new wrap leaves earlier positions unchanged.
Each 64-byte entry holds eight signed 64-bit values — the original logical line ID,
the original continuation column and preceding mark count, the changes in
those two counts, the original mark count at the boundary cell alone,
the change in that cell's count and the destination logical line ID before
applying joins. Use the cell counts for endpoints anchored
to individual marks and the full run counts for text boundaries.
The destination and column adjustment apply until the next reported boundary
on the original line, or its end. Report a change of logical line even when
the column stays the same. A destination of zero marks a removed continuation
in `tc_reflow_changes`. Report the next surviving continuation of that line
even if its position is unchanged. Invalidate the entire selection if any
selected cell was removed, even when both endpoints survive and the same
text is retyped. Do not join the surviving endpoints around replacement
text in a retained UI Automation range. Collapse an evicted range to a
surviving boundary within the same terminal model.

Input IDs are local to a terminal model. When a pane switches
to a [new terminal session](terminal-and-encodings.md#presentation-and-accessibility),
no input from the old model survives, even if the IDs match.

When an edit removes the start of a held range, prefer the current end of
the last surviving input before that start. For example, on separate lines
write `BB`, `CC`, `DD`, `EE` and `FF`. Hold a range from the start of `CC`
through the end of `FF` and delete only the `CC` row. Collapse the range
immediately after `BB`. Using the surviving end after `FF` would skip `DD`
and `EE` when reading forward.

If the starting line is deleted, search earlier lines for surviving input,
excluding the original hard breaks. This also applies when the range
starts on a hard break removed by the line deletion. For example,
write `AA`, `BB`, `CC` and `DD` on separate lines and hold a range on `CC`.
In one display update, overwrite `BB` with `XX` and delete the `CC` row.
Collapse immediately after `AA`, before its line break.

If an edit leaves the original logical line in place, search only that
line, including across soft wraps. At four columns,
overwriting E and F in `ABCDEFG` with X and Y collapses a range on F
immediately after D, at UTF-16 offset 4.

Use the preceding glyph's current stored end even if it acquired combining
marks. After `ZBC`, a carriage return and `A`, retain a range on B. Receive
U+0301 and X together. The range collapses after A and its accent at UTF-16
offset 2. This rule applies to collapse only.

A variation selector can widen that glyph and move it across a soft wrap
without a resize. On either screen at four columns, write `XYZ❤B`, move to
row 1 column 4 and write ❤ again. Hold a range on B and receive U+FE0F.
The widened ❤️ replaces B on row 2. Collapse after ❤️ at UTF-16 offset 5.

If the search finds no input, use the surviving boundary nearest to the
mapped start, choosing the earlier boundary in a tie. Inside a stored
grapheme, measure the distance to each end in UTF-16 units. For example,
write `P`, CRLF and `AB`. Hold B and overwrite `AB` with 😀. The second
line survives and both ends of 😀 are equally close. Collapse at the
start of that line, after the break and before 😀.

When collapsing to the preceding input, skip layout gaps even if some or
all of their columns remain visible. On either screen, write A in column 1
and B in column 4, leaving columns 2 and 3 empty. Hold a range on B and
write 😀 in column 3. In `A 😀`, the range collapses immediately after A
at UTF-16 offset 1. If column 2 contained a received space instead, the
same display text has a surviving input there. Collapse after that space
at offset 2.

Each received glyph, zero-width format mark and individual tab column has
a nonzero 64-bit identity within its terminal. Keep these identities when
shifting cells or reflowing text. Tab fragments retain the identities of
their original columns. Replacing erased or deleted input allocates new
identities even if the text is identical. Match the displayed text and
the ordered identities of the selected elements. If an edit moves the
selection, locate the original endpoints by identity and verify the entire
range. Track each part of a split selection through later edits separately.
An input ID can survive the addition of a combining mark. Invalidate the
selection if the stored grapheme changes, including when its old end now
falls inside the extended grapheme. A UI Automation search may already
have matched only part of a grapheme. Preserve its exact UTF-16 offsets
within that grapheme while the entire stored grapheme stays unchanged.
Track a selected hard break between
the final fragment of the outgoing line and the next line, including
after an empty outgoing line joins its predecessor.

If a later deletion covers the old position, check whether the selected
input moved out of that interval before the deletion. For an endpoint
in a layout gap, preserve its distance to the nearest selected input on
the same logical line. Include zero IDs in the comparison so layout gaps
and received spaces keep their order.

`CellView.glyph_id` at byte offset 32 identifies a received glyph. It is
zero on cells without an independent glyph. `FormatView.element_id` identifies
the individual mark. During snapshot copying, `tc_snapshot_element_ids`
takes the handle, zero-based row index, caller-owned array of 64-bit IDs
and exact entry count. The array follows the row's stored positions, or
its UTF-16 units for rows without positions. An unoccupied layout gap has
ID zero. An invalid row or count returns status 1. Copy before mutating
the terminal or releasing the snapshot view.

At a split, map the surviving suffix relative to
the new line head. An exclusive end just before the split stays on the prefix.
If a later fragment moves left across deleted cells in the same line,
its new start limits the surviving prefix. Keep an exclusive end at that
limit and invalidate ranges that selected the removed cells.
The mark adjustment applies only at the boundary. Reading a snapshot does
not reset these changes. Apply successive adjustments in layout order even
when the intermediate snapshots were never displayed.

Bit 1 of `Effects.reserved0` reports that the alternate screen was clipped
to a narrower width during the operation. Keep it set even if the same
input returns to the normal screen. Track the narrowest width applied to
the alternate screen between snapshots. Clipped cells remain removed after
expansion and rewriting. A restored tab suffix receives new column IDs.
Cells that survived the cut keep their IDs even if an edit later moves
them past the former margin. Use the surviving row's clipped end for a range
removed at the right edge. Discard a wide glyph that straddles the cut
and retain any surviving format marks at the boundary.

In the 96-byte `RowView`, the signed 64-bit `entry_revision` follows
`display_revision`. Identify a hard break by the next row's ID and
entry revision. When a wrap replaces the break, update the revision
even if a later LF restores a break between the same rows before the
next snapshot. Advancing across an existing hard break preserves it.
Reflow keeps the incoming line head and its revision together.

The 32-bit counts
`position_count`, `text_length` and `cell_text_length` precede the 16-bit
`cell_count` and the byte flags `soft_wrap` and `display_only`. The next two
16-bit fields are `split_cut` and `display_wrap_columns`. For each alternate
row, `split_cut` reports the narrowest
width that bisected a glyph since the row was last exported, or zero if
none did. Retain the split by row ID across undisplayed snapshots. When
the narrowest applied width equals the split width, the surviving glyphs
end one column earlier. A zero-width mark at the cut can still survive.

The final two 16-bit fields in `RowView` are `clip_columns` and
`clip_text_end`. Report the narrowest alternate-screen cut since the row
was exported and the exclusive display column of the visible text at that
cut. Use the latest cut at equal widths. Both fields are zero without a cut.
For a clipped range, resolve `clip_text_end` to the UTF-16 boundary after
all surviving marks at that column that were present at the cut. Stop
before marks added there later, even without an intervening export or
display. For example, hold E in `ABCDE`, clip to two columns, widen to
eight and add U+FEFF at column 3. Resume at UTF-16 offset 2, before the
new mark. If one U+FEFF was already between B and C at the cut, resume
at offset 3, between the two marks.

The reported column already accounts for a split glyph. For example,
clipping `AB界X` to three columns with
U+FEFF on the second cell of `界` leaves `AB`, a space and U+FEFF. A range
on `X` collapses at UTF-16 offset 4. Keep the clipped end even if later
input exposes more columns. An intact trailing tab can stop contributing spaces when
the following glyph is clipped. Received spaces remain visible.

Before export, `tc_snapshot_copy_required` includes the complete clip
charge. For a pending cut, `tc_snapshot_clip_plan` takes the handle, a
caller-owned array of zero-based 16-bit row indices, its capacity, and
outputs for the count, narrowest width, last 64-bit element ID issued at
that cut and retained bytes. At equal widths use the latest cut's ID.
Charge this ID once per cut, regardless of the row count. Zero capacity
queries the plan without copying indices. A nonzero capacity below the
count returns status 1. A normal screen or no cut yields four zeros.
Use the listed rows and transfer the reported bytes from the reservation
to the snapshot. A cut with no listed rows retains only the width record
and element ID and requires no dictionary. A refused export leaves the
plan intact.

For a nonempty row list, call `tc_snapshot_clip_glyphs` with the handle,
a caller-owned array of 64-bit IDs and the exact exported row count. Each
entry identifies the rightmost glyph from the previous alternate export
that survived the cut, or zero if none did. Copy it before the next mutation
or snapshot. A reader may have skipped that export. For each nonzero entry,
`tc_snapshot_clip_runs` takes the handle, zero-based row, caller-owned
buffer, capacity in pairs and an output count. Each 16-byte pair of 64-bit IDs
describes an inclusive run of candidates, lowest ID first. Zero capacity
queries the count. Runs start at the rightmost survivor and proceed left,
keeping only IDs smaller than every ID to their right. IDs increase with
input, so the first run reaching the displayed row's highest ID identifies
the rightmost surviving glyph from that display. For example, replacing
B and D in `ABCDE` with X and Y before clipping to four columns leaves C
as an original successor of B. The range on B collapses after A even when
an intervening snapshot of `AXCYE` was never displayed.
An invalid count or a normal screen returns status 1. Cell shifts preserve
input order. If the missing glyph itself or a later original glyph survived
the cut, a separate edit removed it. Collapse its range at the end of the
preceding fragment when available, following that fragment if it moved.
For example, insert a space before `ABCDE`, overwrite B with X and clip to
four columns. In ` AXC`, the range on B collapses after A at offset 2.
Clipping `ABCDE` to two columns, widening and then overwriting B with X
leaves `AX`. The range on B collapses after A at offset 1.

If the immediate predecessor also disappeared, follow the nearest earlier
surviving fragment. Inserting three spaces before `ABCDE`, overwriting B
and C with X and Y and clipping to seven columns leaves `   AXYD`. The
range on C collapses after A at offset 4.

Use the IDs of surviving format marks and tab columns to identify original
successors too. In `AB` followed by U+FEFF, overwriting B with X and
clipping to two columns leaves the original mark. The range on B collapses
after A. A mark inside a wide glyph can survive a cut through that glyph.
It does not count as a successor of the glyph.

When a held range disappears on the alternate screen, use the final
display and the available cut records to distinguish edits from clipping.
If these leave the cause unclear, give the final display priority over
undisplayed snapshots. For example, hold B in `ABCDE`, overwrite B with X,
clip to three columns and export `AXC` without displaying it. Clip again
and display `AX` at two columns. The range may collapse after X, skipping
X when reading forward.

If the cause remains indistinguishable, reading may skip or repeat text.
This can also happen when a format mark or tab is erased, or when ❤ widens
to ❤️ in combination with an insertion and a resize.

For a single cut, start with `ABCDE` and either overwrite B with X or insert
X before B. Clip to two columns. Both yield `AX` with only A surviving
from the original row. Collapse a range on B at offset 1 for the overwrite
and offset 2 for the insertion. Only if the available snapshots and cut
records cannot distinguish the two may both collapse at offset 2.
Displaying the edited row before the cut distinguishes the two.

For two cuts, hold a range on B in `ABCDE` on an eight-column alternate
screen. Narrow to two columns, widen to eight, insert `XZ` before B
(`CSI 2 G`, `CSI 2 @`, `XZ`) and narrow to three columns. The second cut
removes B. Collapse at the end of `AXZ` (offset 3) when the cause is
identifiable. This includes exporting the two-column snapshot even if it
was never displayed. Only if no intermediate snapshot was taken and the
cut records cannot distinguish this loss from an overwrite may the range
instead collapse just after A (offset 1).

Charge clip entries only for exported alternate rows requiring
them. A parked screen adds no clip entries to a normal snapshot.

`tc_reflow_joins` returns the same entries as `tc_reflow_origins` restricted
to surviving rows that became continuations when a hard break was replaced
by a wrap since the last normal reflow. The physical row ID identifies the
former line head. Map its surviving cells into the reported logical line
at the reported position. First apply wrap adjustments within the former
line, then add its new origin. The origin already includes edits to the prefix.
Apply each join once, including when the intermediate layout was never shown.
The join leaves the preceding line's selected cells in place.

When a wide glyph wraps before the margin and is later replaced by narrow
cells, reflow identifies the start of that continuation with
`CellOrigin::WideWrapStart` (4 in the origin byte of `CellView`). Preserve
this position in managed snapshots so a change inside the continuation
can be distinguished from a write into the preceding row's last cell.

At 80 columns, 5 rows and a 4,000-row retention limit, receive `ab` and CRLF
zero, 100 or 2,000 times, then `CSI ? 47 h` and `X`. Each snapshot exports
one row containing `X` with the same additional reservation above its own
retained charge. All three fit with 200,000 bytes available. Refuse an
insufficient reservation before changing the snapshot state and allow a retry.

Cover the peak live allocation during export, including any overlap between
old and new buffers during growth. On either screen, place 128 U+FEFF marks
at each of 256 consecutive columns. The row contains 32,768 marks and 255
intervening blanks. Check all 33,023 text positions and measure peak storage
separately from the charge retained after the snapshot.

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

## Terminal operations

Receive and transmit use the session's selected encodings. Each SSH source
keeps separate incomplete units and JIS state. A width change reflows the
active normal screen. While the alternate screen is active, resize clips
its rows and leaves the normal screen parked. On return, reflow normal
content only if the final width differs from the width at entry. Preserve
row anchors, wide clusters and recording state through reflow.
Switching screens, attaching an observer
or pausing recording leaves the Rust session in place.

Creation and resize accept 2–1,024 columns and 1–512 rows. Creation rejects
a height above the retained row limit. Resize uses the lesser of the requested
height and that limit for both the estimate and the prepared plan. The
creation estimate includes the receive decoder's workspace. An allowance
below the estimate leaves the caller without a terminal handle.

Consume unsupported well-formed controls according to the terminal contract.
The [resource policy](resources-and-validation.md) defines the scope of each
failure. Report missing or incompatible terminal binaries explicitly.

## Ordering, effects, and the interface

Keep one ordered mutation stream per session, including receive, accepted
input/echo, resize, recording transitions, EOF, and close. The Rust session
selects Raw bytes after protocol filtering and before decoding, as specified
in the [receive contract](session-and-recording.md#receive-and-display-operations).
SSH/SFTP protocol bytes remain
outside terminal parsing and session logs. File writers, network waits, WPF
dispatch, and JSON serialization stay outside terminal mutation work.

The adapter exposes terminal operations with bounded, owned results.
Parsing, mutable rows, recording state and validation metadata stay private.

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

### Key input and transmit progress

Rust assigns session tickets and reserves the next receive position directly
after a deferred reply. C# supplies queue storage and registers notifications.
If registration fails, cancel that ticket before releasing the lock.
`tc_order_cancel` returns the 64-bit successor ticket to notify when a grant
raced cancellation, or zero when no notification is due.

If a Telnet negotiation reply cannot be queued or its notification cannot
be registered, stop new submissions before releasing the protocol lock.
With a held writer and an incoming DO BINARY, a queued CR follows WILL
BINARY on success. On registration failure, no CR can reach the wire
while the receiver finalizes the failed delivery.

`tc_encode_utf8` and `tc_encode_legacy` validate UTF-16 and measure the full
encoded input, including the final JIS shift, within the 1 MiB output limit.
After successful measurement, `required` gives the exact byte count. A null
destination measures only (status 0). A shorter buffer remains untouched
(status 2). A sufficient buffer receives all the bytes (status 0). If
measurement fails, callers cannot rely on `required`.

[`tc_input_key`](../../src/TabTty.Terminal/src/input.rs) determines the wire
bytes and possible local echo together from the terminal modes. For ordinary
input, `tc_input_progress` uses confirmed and outstanding bytes to determine
the next safe boundary, confirmed echo, and whether the encoder can be reused
or needs closure. Uncertain progress never authorizes echo or a resend.

For paste, `tc_transmit_boundaries` maps encoded byte ends to source offsets.
Zero capacity selects measurement. With nonzero capacity, both boundary
array pointers are required. Check them before the transmit length limits.
After the lengths pass, a nonzero capacity smaller than the UTF-16 source
length returns status 1. These rejections leave both arrays and `written`
unchanged.

The map is independent of submission progress. Its interface has neither a
`confirmed` input nor a `source_prefix` result. At a stop, the caller uses
the map and actual progress to find the complete source prefix. Both paths
use the same Rust transmit-unit rules, including JIS closure at a safe boundary.
`tc_transmit_closure` requires a non-null output pointer even at zero
capacity. A null pointer returns status 1. Zero capacity provides no
measurement mode. With valid inputs and a non-null pointer, if reset bytes
are still needed, zero capacity returns status 2 and leaves the output
buffer and `written` unchanged. If no reset bytes remain, the call succeeds
(status 0) and sets `written` to zero.

At a complete transmit unit the same walk also gives the cumulative
UTF-8 echo length. A joined CRLF is one unit. The Alt prefix contributes to
wire progress only.

Each transmit call accepts up to 1,048,576 UTF-16 units and 1,048,576
encoded payload bytes, including any final JIS shift and excluding the Alt
ESC. First check required pointers, the consistency of the flags defined
for each call, and progress invariants (status 1). `tc_input_text` accepts
only 0 or 1 for Alt. `tc_input_progress` rejects undefined flag bits.
`tc_transmit_boundaries` and `tc_transmit_closure` ignore bits they do not use.
Then reject excessive declared source or payload lengths with
status 2 before touching any output. After those length checks,
`tc_input_text` rejects an echo capacity above 3,145,728 bytes with status 1,
also without touching any output. Only then check the encoding and content.
Where a code page is checked, an unsupported page alone returns 1. The size
limit also applies when encoding reveals the actual length. For JIS closure,
count the submitted payload plus only the remaining bytes of the final
shift. If the sum exceeds the limit, return 2 without writing the suffix
or its length. Keep the measurement and short-buffer rules above.

For `tc_transmit_boundaries`, `tc_transmit_closure`, `tc_input_text` and
`tc_input_progress`, C# maps status 2 to a size or capacity
`InvalidDataException` without increasing `UnsupportedErrors`. This includes
insufficient closure space. In `tc_input_text`, an echo capacity within
the allowed range that differs from the required UTF-8 output length
also returns 2. During partial transmission,
`tc_input_progress` returns 1 for inconsistent progress if the confirmed
echo exceeds its nonzero declared length. Encoding preflight reports
oversize input as `ArgumentException` when it detects the excess. These per-call
limits leave the local echo budget, session reservations and overall paste
limit unchanged. A larger valid paste is sent in chunks.

## Shared grapheme operations

Use one Rust rule authority for joining, cell width, drawing-aid eligibility and
scalar/grapheme/UTF-16/UTF-8 measures under the
[pinned terminal policy](terminal-and-encodings.md#pinned-emoji-recognition).
C# retains authority, broadcast coordination and recording-file I/O.
Rust orders each target's authorized submissions. WPF shapes and draws the
result using the cell widths and cluster boundaries supplied by Rust.

The adapter supplies immutable unit plans. Paste analysis works without
a live terminal model, but still belongs to an admitted input/preview operation
with charged storage. The ordinary caller requests complete analysis, sending
or observation; it does not drive a scalar loop, cursor protocol, internal page
iterator or a native-reservation recipe. The managed adapter hides those steps.

Paste preview and sending use the same Rust scan of up to 1,024 UTF-16 units.
Each page ends on a scalar boundary and keeps CRLF together. For example,
1,023 ASCII letters followed by CRLF leave both control characters for the
next page. The scan counts completed graphemes and line breaks and carries an
unfinished grapheme into the next page. Preview also validates UTF-16 and
allowed controls. The C# adapter checks for cancellation between pages and
before publishing the result. Each target checks the complete input against
its transmit encoding before sending. Pacing can end a page early only after
a complete grapheme.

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
sublimit and local-echo state admission apply. Stop acts at the next
complete scalar or required larger indivisible codec/control unit, even inside
a grapheme, while keeping CRLF indivisible. Internal chunk completion is neither
a completed grapheme count nor an additional pacing delay.

Track the source spelling for REP, editable tails in the display grid and
Text serialization state independently. Each stored cluster spelling retains
its first 256 scalars, while bounded break state advances over all eligible
input, including omitted continuations. Width/drawing-aid facts use the retained prefix. One owner's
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

Use the pinned GraphemeBreakTest corpus and independent width, placement
and content expectations through the ordinary interface. Cover every byte, scalar and page
split, invalid final input, source/projection isolation, authoritative observation
lifetime, 255/256/257 and much longer continuations, exact outbound input and Stop.
Include heart + VS16 + 254 acute accents + VS15: omitted scalar 257 cannot shrink
stored width; with 253 accents the retained VS15 at 256 does shrink it. Include
woman + 254 acute accents + ZWJ + laptop + grinning face: the omitted laptop must
advance break state so grinning face begins a new stored span.

## Shared interpretation rules

Concentrate source-side incremental receive decoding, BOM/charset handling,
VT framing, parameter interpretation, completed-unit classification, parser
limits, and continuation rules in one Rust module. Admission and execution
use the same definitions rather than separate support lists or independently
implemented decoder/parser state machines. Cover all contracted encodings
and controls defined by the terminal contract.

Each input owns its decoder, incomplete VT sequences and last printable
character for REP. SSH DATA and stderr keep separate current character sets.
On serial and Telnet connections, reception and accepted local echo share
G0, G1 and the active selection. Estimate uses isolated state and applies the
same [character set and saved cursor transitions](terminal-and-encodings.md#terminal-character-sets-and-saved-cursors)
as Execute, including resets and screen changes. Preserve chunk versus EOF
behavior and byte eligibility for incomplete units, including independently
executed embedded C0 controls.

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

Each walk classifies a complete CSI once. Text uses the received spelling
and command identity, even when a parameter rules out the display action.
For example, `CSI 003 C` moves three columns and records `!![[CUF:003]]!!`,
while `CSI 9 J` records `!![[ED:9]]!!` without erasing the screen. The
interpreter distinguishes an omitted field from zero and numeric overflow.
It preserves colon groups within semicolon-separated SGR arguments and
applies movement limits only when interpreting an edit.

### Shared admission and execution walks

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
or conservative upper bounds where sufficient. Estimates must not
miss cluster, mode/reset, or recording-provenance consequences. A whole-screen
clone is not assumed; preview memory is accounted before growth.

Keep input and the relevant source/configuration/projection/recording/geometry,
pending-effect, and capacity basis valid through execution. If hidden phases
allow relevant changes, validate again before mutation; discard stale work and
re-prepare. Any private cache validates exact input and the current allowance,
including the active geometry and recording state. Invalidation may require
another walk.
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
Recording-only refusal preserves valid terminal
updates and unrelated effects. Preview never changes live recording eligibility.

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
transport startup. Part preparation (including any required file BOM) or first
payload write failure fails the connection. Later write failures leave a
healthy transport usable. See the [recording lifecycle](session-and-recording.md)
and [terminal-state failure policy](resources-and-validation.md).
If preparation succeeds for only some formats, the new
interval remains inactive for every selected format. The recording module owns
that group outcome and actual file cleanup; the terminal module cleans up its
attachment and eligibility state without caller-managed repair. The recording
owner handles the applicable connection outcome. Previously written bytes
remain in the file.

### Recording operation interface

[TerminalRecordings](../../src/TabTty.Core/TerminalRecordings.cs) uses the
[native interface](../../src/TabTty.Terminal/src/lib.rs) on the session's
terminal model. Rust validates the part identity, selected formats and
allowed transition together before changing the interval. Each format
derives eligibility from that interval. `tc_receive_plan` delivers Raw bytes
with their part number before display and Text admission. Local echo
produces no Raw bytes or Text markers. Select Text at Begin. Setting the
Text bit (value 2) on a direct display feed fails before mutation.

Every operation that returns recording data, including resize, EOF and
cutoff, uses the same native representation. `Effects.text` and
`Effects.terminal` contain well-formed UTF-16 LE without an added BOM or
terminator. A content U+FEFF remains data even in the first position.
`Effects.text_length` and `Effects.terminal_length` count **bytes**.
`RowView.text_length` counts UTF-16 code units.

The [output limits](resources-and-validation.md) apply separately to each
result, 512 KiB for Text and 256 KiB for Terminal. Admission and cutoff
estimates cover UTF-16 bytes including marker expansion, pending fragments
and the overlap between native buffers and managed copies. The adapter
checks the lengths against these limits before reading the buffers.
It copies each output into owned chunks of at most 4,096 bytes, each ending
on a scalar boundary. An odd length or unpaired surrogate is a recording
failure. No replacement character is substituted.

The C# asynchronous writer writes these chunks directly for UTF-16 LE and
converts them to UTF-8 only for that file setting. The
[log file encoding](session-and-recording.md#log-file-encoding) governs
file preparation and writing. Raw bypasses both encodings.

For otherwise valid input above 1 MiB, `tc_receive_plan`, `tc_preflight`
and `tc_feed` return resource limit (2). Oversize input produces no Raw
bytes. An in-range payload accepted for Raw retains those bytes even if
display admission subsequently fails.

The active part owns the selection for all three formats. Raw alone is
an active part with no pending cutoff output. Each source tracks whether
a pending control sequence was split and which bytes belong to the current
part. A recording boundary, source switch or interruption can split a CSI.
Only an intact sequence produces a complete Text marker. Emit `FRG` for
eligible pieces of a split sequence, excluding bytes received during a
pause. For an incomplete character, the decoder counts the leading bytes
excluded from the next part. The cutoff argument remains part of the ABI.
An ordinary file flush belongs to the C# writer. It writes already-produced
bytes without calling the terminal, consuming a partial unit or capturing
the display. Only a matching part can request a cutoff estimate.

| Operation | Native entry | Effect |
| --- | --- | --- |
| Begin | `tc_part_begin` | Check the selected formats and activate one interval after preparing all files. |
| Cutoff preflight | `tc_part_end_required` | Check the active owner and formats before estimating the peak capacity for pending Text and Terminal output. |
| Cutoff | `tc_part_end` with `abort = 0` | Deliver eligible tails once and end the interval. The writer drains, flushes and closes the files. |
| Abort | `tc_part_end` with `abort = 1` | Discard unsubmitted recording state after a failure. Preserve terminal updates and replies. |

The adapter reserves the estimated capacity before an orderly cutoff with
Text or Terminal. Raw alone and Abort skip this reservation. `tc_part_end`
checks the owner and formats at execution, including after preflight.

| Result | `tc_part_end_required` | `tc_part_end` |
| --- | --- | --- |
| `0` | The active part matches. Return the required peak in bytes, or zero for Raw alone. | The end was applied. The adapter consumes the returned effects and reports `RecordingEnd.Applied`. |
| `-1` | No part is active. Return zero required bytes. | No part is active. The adapter reports `RecordingEnd.Inactive` and skips effect delivery. |
| Positive | Reject the estimate and return zero required bytes. | Reject the end. A stale owner or mismatched format selection leaves the active part intact. |

The adapter also returns `RecordingEnd.Inactive` when preflight reports
`-1`. It propagates rejections as exceptions. Only an applied end can update
the adapter's cached modes or layout generation.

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
supplies the actual bytes and part identity. The adapter manages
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

The following rules apply to each transition.

- Outcomes distinguish applied, already inactive/no change, and rejected
  operations, and report resulting terminal-side recording activity, terminal
  usability, and any failure reason. Native activity covers every selected
  format, including Raw. C# reports the group outcome and actual file completion.
- Begin while already active is rejected before mutation, preserving the
  existing interval and pending recording state. C# handles an already-recording public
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

[Macro receive observers](../drafts/future-macro-design.md) consume decoded
received characters in order before DEC graphics substitution. A received
`q` still matches `q` when the display shows `─`.

For each non-UTF-8 [SFTP filename component](file-transfer.md#paths-names-and-trees),
`tc_decode_legacy_component` starts a fresh decoder and checks the end of the
component before returning any UTF-16 text. An incomplete JIS designation such
as `ESC (` rejects the entire name. Terminal controls such as `ESC ( 0 q` stay
literal. The caller retains the original bytes for remote operations.

## Windows x64 terminal distribution

Keep one list of required terminal files in the repository. The native build
uses it to determine when its output is complete. MSBuild uses it for incremental
outputs, copying files to build and publish directories, and checking the bundle
before publication. The release script uses the same list to check the actual
files in the publish directory before creating the ZIP. The bundle requires six files.

- `tabtty_terminal.dll` and its build record, `terminal-build.json`
- `Rust-LICENSE-MIT.txt`, `Rust-LICENSE-APACHE.txt`, and `Rust-COPYRIGHT.txt`
- `Unicode-Data-LICENSE.txt`

For the Windows x64 application ZIP and the VSIX analysis server, read
`terminal-build.json` from the corresponding Release publish
directory. Require `target` to equal `x86_64-pc-windows-msvc`, `configuration`
to equal `Release`, and `librarySha256` to match the SHA-256 computed from the
DLL in that directory. Report missing files by name. Missing files, unreadable
records, missing required fields and mismatches prevent packaging.
Developers can also build the application in Debug mode.

Before MSBuild embeds the build record in `TabTty.Core.dll`, it verifies the
DLL digest and the exact set of paths and SHA-256 values for `Cargo.toml`,
`Cargo.lock` and the files under the crate's `src/`. This check also applies
to incremental builds and `SkipTerminalCoreBuild=true`. Build record keys
are case-sensitive and duplicate keys are invalid. The publisher verifies
the DLL hash against both the external and embedded records. At application
startup the native loader checks structure sizes and compares the app-local
DLL with the embedded SHA-256. Keep the DLL open for reading through the
load and share the verified handle across all Rust imports. Substituting a DLL
and a matching external record must still fail. Check the pairing in fresh
processes using `TabTty.Core.Tests.dll --native-bundle`. Run
[the prebuilt bundle checks](../../eng/Test-TerminalBundle.ps1) with
`-Directory artifacts/terminal-win-x64/Release` after a Release build to
verify stale inputs, incorrect field names and duplicate keys are rejected.

## Verification

Use the production interface with controlled I/O and publication adapters as
well as real file, transport, WPF and UIA checks. Test snapshots, retained
history, recording effects and subsequent input. Compare Text receive
markers and Terminal display captures against their independent format examples,
including fragmented UTF-8, interleaved SSH stderr and REP. Check parser recovery
after CSI and OSC limit rejection and surviving grapheme and UTF-16 offsets
after scrollback retirement. Preserve ABI and preparation-invalidation tests.

For [shared UTF-16 production](#utf-16-for-text-and-display), count how many
times Execute encodes each resolved ordinary scalar. Check both file
encodings. All byte counts below refer to native output.

- Receive `A界😀e` and then U+0301 on a blank row with Text and Terminal
  enabled. Expect five scalar encodings and six UTF-16 code units. Text
  produces 12 bytes in all. Reflow without retiring content and stop.
  Terminal produces the same 12 bytes with no further scalar encodings.
  Repeat with recording off and each other combination of formats. The
  count stays at five and the display stays identical.
- With Text and Terminal enabled, receive `e` followed by 256 combining
  U+0301 marks and stop. Expect 257 scalar encodings, 514 Text bytes and
  512 Terminal bytes. Check the last mark in Text even though the display
  omits it.
- End a part after `ESC ]` and 90,000 ASCII `a` characters without an OSC
  terminator. The single `FRG` occupies 360,040 native Text bytes. A rejected
  cutoff reservation delivers nothing. A successful retry delivers it once.
- For both Text and Terminal, place a supplementary scalar after 2,047 ASCII
  characters. Check that a 4,096-byte chunk boundary leaves the surrogate
  pair intact. Reject odd byte counts, unpaired surrogates and lengths above
  each buffer's limit. Verify that valid terminal updates and replies survive.

| Verification group | Required observations |
| --- | --- |
| Windows x64 terminal distribution | Remove each required file in turn from a prepared bundle and verify the publish precheck names it. Repeat in the publish directory before archiving. A complete Release bundle passes. A Debug DLL with its matching Debug record, a record for a different target, and a DLL hash mismatch each prevent ZIP creation. |
| Terminal ownership | All supported operations and encodings use Rust throughout the session, including failure and pressure paths. |
| Encoding and input | All 47 identities, chunk splits/malformed input, independent sources, Windows/ICU mappings, strict rejected sends, terminal keys/mouse, paste closure and accepted local echo |
| Input interface | Verify that neither the DLL nor the managed imports expose `tc_encode_key` or `tc_transmit_cutoff`. Check that the `TerminalKeys` forwarding class has no remaining callers or definition. Numeric keypad Enter sends the configured newline and echoes CRLF when enabled. Application keypad Enter sends `ESC O M` without echo. Stop during an Alt-prefixed emoji and during JIS output. Check confirmed echo and closure. |
| Model and resize | At fixed geometry and input, compare the extra charge for Text at 100 and 100,000 retained rows. It must be independent of retention. Apply, cancel and invalidate an 8-to-4-column resize with interleaved echo. Compare Text bytes, display and cursor, one reply per cursor query and one eligible tail at EOF. |
| Recording interface | Reject display flags 2 and 3 without mutation. Repeat Cutoff and Abort for all seven nonempty format selections with no spare capacity. Verify no output and unchanged screen, application cursor keys, keypad, bracketed paste, mouse mode and layout generation. An end for part 1 must leave part 3 active. For Raw alone and all formats together, verify Raw delivery precedes display admission failure. |
| Shared interpretation | Independent expected state/replies/recording bytes; full command spelling, partial and EOF behavior, embedded controls once, parser limits and numeric overflow; no authoritative native state/effect change on admission rejection |
| Terminal state | Contracted control/mode combinations, full-screen use, reflow/retirement, alternate parked output, reset, Unicode clusters, snapshots and retained disconnected tabs |
| Recording lifecycle | All format selections, complete bytes of every part, partial units at pause/resume, literal-prefix and TAB boundaries, alternate transitions, EOF, failure/retry, repeated/invalid operations, cancellation before/after activation, stale writer failure, and valid non-recording effects despite recording rejection |
| Observation | Screen/history/search with native state, edit-then-restore, eviction, Unicode offset units, permission/cancellation/expiry and queue-rejection races |
| Ownership and overload | Pre-mutation rejection, bounded working/results memory, delayed native-result disposal, stale generation completion and actual I/O cleanup |
| Performance and presentation | Responsiveness, retention and recording during resize, alternate-screen use and observation, including WPF rendering and peak memory. |

See [session validation](rust-session-validation.md) and [application verification](implementation-status.md)
for the scope and limits of measured results.
