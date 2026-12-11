# Confirmed normal-screen Text editing decisions

> Specification status, 2026-12-10: the accepted [Text receive-log format](../specification/text-log-format.md) replaces edited-row Text semantics. Reviews and DLL counts below remain historical evidence, not new-format acceptance results or automatic Terminal requirements. See the [reviewer handoff](text-log-format-reviewer-handoff.md) and the now-settled [Terminal contract](../specification/terminal-log-format.md): incremental unwritten normal content, final alternate-screen snapshots, no whole-line revision comparison. No implementation of either new format is authorized.

> Consolidated on 2026-11-10: [implementation readiness and completed contracts](../specification/implementation-readiness.md). Accepted product decisions below remain binding; historical lists of unfinished technical design are superseded by those contracts. Implementation and runtime verification have not begun.

Status: Q149-Q151 accepted on 2026-11-09, with Q150 confirmed after clarification
of normal-screen cursor movement and complex Bash editing. Originally prepared 2026-11-08
after Q146-Q148 acceptance. Specification only; no implementation, prototype,
runtime test, or performance measurement is authorized.

Read with `connection-profiles-issue.md`, `receive-logging-issue.md`, Q106 in
`resize-and-vault-proposals.md`, and `retention-and-log-io-proposals.md`.
These choices concern the receive-only normal-screen Text projection. Raw byte
fidelity, Terminal operation recording, and alternate-screen sanitized streaming
are unchanged. Examples assume recording is active and all described content
is eligible; interval eligibility never follows merely from being on screen.

## Q149: Apply destructive edits without first saving the removed text (accepted)

Apply overwrite, erase, character/line deletion, and insertion
truncation to unfinished Text state without a pre-edit snapshot. A remote erase
or delete is an edit, not a received newline or an instruction to archive the
text it removes. Preserve any surviving meaningful text and layout spacing under
the existing TAB/space rules. Unused or erased trailing cells do not become
explicit received spaces.

For example, received `draft`, CR, erase-to-end-of-line, `done`, CRLF records
`done\r\n`, not `draftdone\r\n`. If unfinished `draft` is completely erased and
the session then closes, no `draft` is recorded. A genuine LF/CRLF after erasure
can still finalize an empty line; erasure alone does not generate a blank record.

Already written log contents remain append-only. Clearing a screen or saved
history cannot erase the file, begin a new part, or add a clear-screen marker.
If a previously recorded row is revised and later finalized, preserve Q57's
changed-version rule; do not append snapshots of each intermediate edit.
Retain the distinction between deleting/erasing content and retiring output
because of a capacity limit. Q106/Q146's pre-retirement flush remains accepted.

This applies only to content the supported control actually removes. Do not
erase scrollback merely because a screen-only erase was received. Exact control
variants, reset semantics, and remote saved-history-clear support belong to the
terminal capability contract; this question does not silently select them.

## Q150: Cursor positioning is not line finalization (accepted)

Moving or restoring the cursor, changing margins, or changing attributes does
not finalize Text or manufacture a newline. Keep unfinished
contents editable at their retained locations. At a received LF/CRLF, finalize
the eligible logical output line being left, including its surviving soft-wrap
continuations; do not finalize every row crossed by earlier cursor movements.
Preserve the received boundary form and the existing recorded-prefix/revision
rules. Positioning alone does not establish a soft-wrap relationship.

Append records in finalization-event order, not a guessed order of remote writes
or an attempt to reorder the existing log into screen order. If row 1 contains
unfinished `A`, cursor positioning writes `B` on row 2, and row 2 receives CRLF,
`B\r\n` is recorded first. `A` remains pending until its own valid finalization
or an eligible flush/retirement boundary. The log cannot later insert `A` ahead
of the already recorded `B`.

At pause, receive EOF, disconnect, orderly close, or normal-to-alternate switch,
flush the remaining eligible, changed/unrecorded contents in retained buffer
order (oldest/top to newest/bottom), independent of viewport scrolling and the
cursor's final position. Keep joined soft-wrap continuations together and omit
already recorded unchanged ranges. Do not dump untouched blank rows or the full
screen. Later close after EOF must not duplicate the flush.

Preserve the accepted no-added-newline tail rule. Consequently, `A` at row 1 and
`B` at row 2 created only by cursor positioning, with no received newline, can
become `AB` at a final flush. Do not insert blank lines for skipped screen rows,
screen-position labels, or invisible separators. A finalized `B\r\n` followed
by the still-pending `A` at disconnect instead yields `B\r\nA`.
This limitation concerns cursor-addressed normal-screen programs; ordinary
received newlines and local-soft-wrap suppression retain their accepted behavior.
Text is not a spatial screen dump or a guarantee to reconstruct the display.

The user's final answer accepts imperfect Text results during complex editing,
including shell commands containing backslash-escaped newlines. Continue using
received LF/CRLF as the logging boundary without special-case interpretation of
cursor positioning. Do not parse shell grammar, recognize command acceptance,
delay records until a guessed prompt, or infer backslash continuation to repair
the transcript. Cursor/edit controls still affect the receive-only terminal
projection; this does not change Text into a concatenated stripped input stream.
Keep existing CR/BS/erase handling, soft-wrap suppression, genuine CRLF/LF
preservation, recording eligibility, and append-only revision rules.

Q57 already requires comparison with the same retained output's recorded version,
not global string deduplication. Scrolling/reflow preserves surviving identity;
separate newly produced rows with the same text remain separate output. Color,
selection, search, and highlight-only changes are not Text revisions. Exact
logical-line splitting/merging and partially recorded prefix cases remain a
technical provenance contract, not permission to equate rows by text alone.

### Explanation requested on 2026-11-09

The cursor here is the terminal's output insertion position, controlled by the
remote application's received instructions. It is not the user's mouse pointer.
An explicit position instruction can place the next character at row 2, column 1
without sending a line-feed character. The examples start with an empty normal
screen, sufficient width/height, no local echo, and active eligible recording.
They describe accepted Text results, not measured application behavior.

| Received event | Normal screen | Text state |
| --- | --- | --- |
| Printable `A` at row 1, column 1 | Row 1: `A` | `A` is pending; nothing finalized |
| Set cursor to row 2, column 1; printable `B` | Row 1: `A`; row 2: `B` | Both remain pending |
| Receive CRLF after `B` | Row 1: `A`; row 2: `B`; cursor on row 3 | Append `B\r\n`; `A` remains pending |
| Disconnect | Same retained text | Append remaining `A`; total `B\r\nA` |

If the third step is omitted and the connection instead ends immediately after
`B`, the final flush appends `A` then `B` without an invented separator:
`AB`. If the peer instead sends ordinary `A\r\nB\r\n`, both lines are finalized
in sequence and the result is `A\r\nB\r\n`.

These surprising results are a consequence of combining per-line newline
finalization, append-only storage, and no synthetic tail separators. They are
not an unavoidable terminal limitation. The user subsequently accepted this
tradeoff and explicitly allowed imperfect complex-edit transcripts. No attempt
to infer the remote shell's semantic command boundaries is required.

### Applicability outside the alternate screen (2026-11-09)

The user asked whether ordinary Bash use actually exhibits these operations.
Cursor movement and alternate-buffer selection are independent controls;
normal-screen programs can position the cursor without switching buffers.
This establishes possibility, not how often a particular application does it.

The reviewed GNU Readline source uses terminal cursor-up controls in
`_rl_move_vert` when editing/redrawing input spanning screen rows. Downward
movement in that function instead emits LF and CR. `_rl_update_final` moves to
the bottom display row and normally emits CRLF. Thus normal-screen input editing
does involve vertical movement, but it does not establish the Q150 `B\r\nA`
outcome in ordinary Bash use. That example is hypothetical, not a measured trace.

Design implication: received LF alone is not proof that the user accepted a
command, since redisplay can emit LF too. Preserve the distinction between a
logging boundary and shell input acceptance. The user's subsequent Q150 answer
accepts this limitation without adding shell-specific repair. Later validation
must still check the agreed terminal editing/wrapping/newline behavior; permission
for imperfect transcripts is not permission for incorrect display semantics.
No runtime test was performed.

- [Microsoft cursor positioning and separate alternate-buffer selection](https://learn.microsoft.com/en-us/windows/console/console-virtual-terminal-sequences)
- [Bash command-line editing](https://www.gnu.org/software/bash/manual/html_node/Command-Line-Editing.html)
- [GNU Readline redisplay source, reviewed blob 803d4cebadba81cf1c792da1bf6a6c726497c83f](https://gnu.googlesource.com/binutils-gdb/+/master/readline/readline/display.c)

## Q151: Preserve eligible text displaced out of retention by scrolling (accepted)

Treat received output scrolling as movement of existing output.
If a row enters retained scrollback, do not record it merely for leaving the
active screen. If scrolling actually removes it from all retained Text state,
submit its eligible, changed/unrecorded contents immediately before removal,
without adding a newline. This extends the accepted quota-retirement rule to
output discarded at a scrolling-region edge or by reverse scrolling.

Apply this to actual scroll operations, including scrolling caused by supported
index/reverse-index operations. Keep explicit erase/delete and insertion
truncation under Q149's edit policy. Distinguish operations by terminal semantics,
not by guessing whether the remote application is a shell, editor, or progress
display. A margin change or a cursor movement that does not actually scroll
does not invoke this rule.

For multiple rows displaced by one operation, use their pre-operation retained
order from top to bottom, preserving surviving soft-wrap order and already
recorded ranges. A genuine LF/CRLF that also scrolls must not record the same
content twice or gain a second line ending. Scroll controls alone are not LF.
Blank rows created by scrolling do not produce log records until eligible
received content or a genuine newline provides something to record.

For example, an unfinished `status` row leaving a partial scrolling region with
no retained-history destination is saved as `status`, without LF. Deleting the
same unfinished row explicitly follows Q149 and does not save its removed text.
This means repeated scroll-driven updates can leave intermediate values in Text;
ordinary same-row CR/erase progress editing still retains only its final value.

User viewport scrolling, hiding a tab, moving a window, and browsing history are
not received output scrolling and never trigger this policy. Paused/excluded
content is not made eligible; a writer unable to admit the retirement snapshot
reports the accepted logging failure rather than silently claiming it was saved.

## Q57 and Q150 clarification for logical-line splits

The three operation orders and their expected Text bytes were accepted on
2026-12-05 for [#271](https://github.com/TabTty/TabTty/issues/271). The
[normal-screen Text contract](../specification/session-and-recording.md#text-recording-when-a-logical-line-is-split)
defines their required behavior. The examples and additional regression checks
below give the context from the [review](https://github.com/TabTty/TabTty/issues/271#issuecomment-7437435433).

### Body revisions and received line endings

- An actual text edit creates a revision of the logical output line that
  contains the edit at that point in the receive stream. If a later operation
  cuts a soft-wrap link, carry the pending revision to every surviving part of
  that line. Each part can subsequently be submitted independently. An edit
  made after the cut belongs to the logical line containing the edited cells.
- A cut alone keeps unchanged content and any already submitted spans of the
  current revision recorded. An open line whose prefix was flushed can be
  split without reopening that prefix. A blank introduced by a row edit or
  scroll starts independently of its neighbors. A received soft wrap can
  establish a subsequent continuation. Another independently recorded line
  keeps its own coverage when a cut occurs next to it.
- A previously recorded LF or CRLF follows the surviving end of the revision
  it finalized. A cut before that end creates no received line ending. It leaves
  the new end of the upper part without a submitted newline. A genuine LF or
  CRLF on that part can then submit its boundary once. An unchanged part that
  retains its finalized end stays finalized. A pending revision can receive
  and submit a new boundary after its body has been flushed.
- If a temporary edit is fully undone before any part of its revision has
  been submitted, compare each surviving part with the corresponding saved
  content. Matching parts regain their recorded coverage. If the edit already
  produced log bytes, subsequent changes are subject to the append-only
  revision rule. Explicit deletion removes discarded content under Q149.
  Scroll or quota retirement submits only eligible pending content that
  actually leaves retention under Q106 and Q151.

### Expected bytes by operation order

Use four columns with room for at least four rows and enough retention to
avoid eviction. Insert one empty row at the original second row using IL,
leaving the original lower fragment in row 3. The split itself emits zero
bytes in each example. A CRLF column represents a separate run that positions
the cursor on the named fragment and receives CRLF. The value after `+` is
the output of a flush immediately after that CRLF. The direct flush column
starts from the same prepared state, with no intervening CRLF.

| Preparation | Direct flush | CRLF on upper part + flush | CRLF on lower part + flush |
| --- | --- | --- | --- |
| Record `AAAABBBB\r\n`, replace the first `A` with `X`, then insert the empty row | `XAAABBBB` | `XAAA\r\n` + `BBBB` | `BBBB\r\n` + `XAAA` |
| Record `AAAABBBB\r\n`, insert the empty row, then replace the first `A` with `X` | `XAAA` | `XAAA\r\n` + 0 bytes | 0 bytes + `XAAA` |
| Receive `AAAA`, flush `AAAA` without a newline, then receive `BBBB` at the same cursor position to trigger the pending wrap. Insert the empty row | `BBBB` | `\r\n` + `BBBB` | `BBBB\r\n` + 0 bytes |

In each run, a second flush emits zero bytes. Revisit the fragment that
received CRLF and verify that another CRLF emits zero bytes. After a direct
flush of the first or third example, the first CRLF on each fragment emits
only `\r\n`, and a second CRLF on each emits zero bytes. In the second
example the lower fragment's original boundary is already recorded. Its
CRLF is silent even after a direct flush.

Also test an unchanged split of finalized `AAAABBBB\r\n`. The direct flush
is silent, the first CRLF on the upper part emits `\r\n`, and CRLF on the
unchanged lower part is silent. After each of the three preparations, writing
`q\r\n` on the inserted blank emits exactly `q\r\n`. The following flush
matches the direct flush column for that preparation. Repeat the examples
with LF and expect `\n` in place of each newly emitted `\r\n`. For received
CRLF, vary the receive boundary between CR and LF. For the row insertion,
vary the receive boundary within the IL sequence. Feed and flush through the
public ABI and assert the output of each operation separately.

As a control, edit the original line to `XAAABBBB`, flush that entire
revision before inserting the empty row, and verify that the next flush is
silent. Either fragment can receive its first new CRLF and emit only `\r\n`.

### Regression checks for #271

Start with the three operation orders in the [accepted split contract](../specification/session-and-recording.md#text-recording-when-a-logical-line-is-split).
Exercise all nine cells through the public ABI. Also check a second flush,
an unchanged CRLF revisit, and `q\r\n` on the inserted blank. Keep separate
track of which body spans of the current revision have been submitted and
which received line ending has been submitted. A pending body split between
two rows can be submitted one part at a time. A gap between those parts has
its own line ending.

For each new regression, identify the accepted rule that determines the
expected bytes. State which body revision and which ending have already
been submitted, the first operation that differs, and its expected and
observed bytes. Include a control that varies the relevant operation alone.
If the accepted rules allow two outcomes, record the open choice before
treating either outcome as a defect.

Use the setups and numbering from the [review of `7754C40F`](https://github.com/TabTty/TabTty/issues/271#issuecomment-7437435433).
The outputs below start after the indicated preparation. Each direct flush
and each CRLF comparison starts from a fresh prepared model. Counts are
bytes at width 80 with 24 visible rows and a 100-row retention limit. In
the scroll cases, A, B, C and D denote 80 copies of that letter. A′ and C′
denote the corresponding block with its first byte replaced by `!`.
Every second flush is empty.

#### Scroll retirement, line endings and erased cells

Fix the bookkeeping at the point where the edit occurs and carry it through
row movement. In cases 1 and 4, the edit occurs while ABCD is still one
logical line, and the revised line has not yet been submitted when IL splits
it. Retiring one fragment submits that fragment. The other surviving spans
of that revision stay pending, including B in case 1 and D in case 4. Inspect
`cut_scroll_link`, `submit_text_range`, `record_line_feed` and `Row::recording_end`
in [model.rs](../../src/TabTty.Terminal/src/model.rs).

| Case | Operation and required Text output | Independent check |
| --- | --- | --- |
| 1 | Edit A, insert a row at row 4 and set margins 2–3. One `CSI T` retires C (80). Reset the margins and flush A′+B+D (240). | CRLF at row 3 submits B+CRLF (82), then flush submits A′+D (160). With two single `CSI T` commands, the first retires C and the second retires B, including when both commands share a receive. |
| 4 | Edit C, insert a row at row 3 and set margins 2–4. `CSI 2 S` retires B (80). Two single `CSI S` commands retire B, then an empty row (80, 0). Both leave A+C′+D for flush (240). | Reset the margins and send CRLF at row 5. It submits D+CRLF (82), then flush submits A+C′ (160). Compare the individual commands in one receive and in separate receives. For a bulk operation with multiple nonempty retirements, Q151 specifies their pre-operation top-to-bottom order. |
| 5 | Start with AB, edit A, insert twice at row 2, scroll down once within margins 1–2 and reset the margins. On the independent blank at row 3, `q\r\n` submits exactly 3 bytes. The following flush submits A′+B (160). | A bare CRLF on that blank submits 2 bytes. Revisit it without editing and CRLF submits 0. The pending neighbors still flush once. |
| 6 | Start with ABC, edit A, insert at row 2, scroll up once within margins 2–3 and reset the margins. Erase the last B with ECH. Direct flush submits A′ + 79 Bs + C (239). DCH at the start of the B row gives the same result. | CRLF at row 2 submits 79 Bs + CRLF (81). Flush then submits A′+C (160). With a received ASCII space in the last B cell, the counts are 240 on direct flush, or 82 at CRLF followed by 160. |

Case 6 corrects the earlier review’s 161-byte expectation for row-2 CRLF.
In this setup A, B and C survive on separate hard-ended rows. Scrolling B
back next to A does not introduce a soft wrap. Only the B row owns that
CRLF. The erased cell and an explicitly received space must remain
distinguishable both before and after retirement.

#### Width changes with retained content

Preserve submitted spans, received endings and the origin of spaces when
projecting rows during reflow. Inspect `copy_row`, `carry_recording` and
`finish` in [reflow.rs](../../src/TabTty.Terminal/src/reflow.rs). Compare
against the same edits on the same content with only the indicated resize
or round trip omitted. Use the review’s full setup for each case, including
its earlier resizes. In that setup `FF` means two ASCII letters, and the
LF sent on the newly inserted blank at (2,1) emits one LF. Each resize
compared in the table is silent and retains all
the content. The counts refer to the following operations. `S` denotes
one ASCII space.

| Case | Edit and resize order | Expected direct flush | CRLF on row 2, then flush |
| --- | --- | --- | --- |
| 2 | Resize 80→79→80, then erase `!` at (2,1) with ECH. | 78 × S + `Z` (79) | Same body + CRLF (81), then 0 |
| 3 | Resize 82→81→82, then delete row 1 with DL. | `F` + 80 × S + `Q` + 77 × S + `X` (160) | Same body + CRLF (162), then 0 |
| 7 | Delete `Z` at (1,1) with DCH, then narrow 80→40. | 81 × S + `Q` + 77 × S + `X` (160) | Same body + CRLF (162), then 0 |
| 8 | Erase from (2,1) to the end of the line with EL, then narrow 82→80. | `F` + 82 × S (83) | Same body + CRLF (85), then 0 |

Check the output of each receive, resize and flush separately. Check public
history for the surviving text, allowing its physical rows to change on a
one-way resize. Include a separate case that actually exceeds the retention
limit. That resize submits only the eligible retiring prefix, and the
surviving suffix remains due. Repeat cases 1, 4 and 5 from width 3, and
cases 2, 3, 6, 7 and 8 from width 4.

#### Two-row partial scroll performance

Update the break flags for the affected edges and inserted rows without
revisiting the entire adjacent run of already marked gaps on each scroll.
Use the review’s four-column, 512-row fixture with a 50,000-row retention
limit. Compare short history and approximately 32,768 inserted blank rows
in history. Set margins 1–2 and feed 120 single `CSI S` commands in one
360-byte receive. Repeat on a fresh model with `CSI T`. Assert zero bytes
during the batch and `!AAABBBB` on the final flush for both directions.
Count row visits through lookups and iterators around that batch and check
that work no longer scales with the unrelated history of gaps.

Report uninstrumented Windows x64 Release timings separately. The medians
on `7754C40F` were 239.882 ms up and 242.764 ms down, versus 0.154 ms and
0.265 ms on `2A3B9AC4`. These are reproduction measurements. Recheck the
512-row `tc_preflight` workload as well as the Rust Release tests, Core suite
and App `--native-utf8-baseline` against the same candidate DLL.

#### Undo and reflow cases from the review of `15BF6252`

For the first three cases, record `AAAABBBB\r\n` at width 4, change the
first A to X and insert a blank at row 2. Use a fresh model for each run.
The split leaves the upper body on row 1, the independent blank on row 2
and the lower body on row 3. The table gives required Text output.

| After preparation | Required output by operation |
| --- | --- |
| Write `q` on row 2, restore X to A on row 1, then flush twice. | Both writes are silent. The flushes emit `q`, then 0. Reversing the writes gives the same result. A bare CRLF on the blank in place of `q` emits only `\r\n`; after restoration both flushes are silent. |
| Write `q` on row 2, restore X to A, then erase row 2 with EL2. Receive CRLF on the upper part. | The writes and erasure are silent. The upper CRLF emits `\r\n` and the next flush emits 0. Inserting a silent flush immediately before CRLF preserves both results. |
| Receive CRLF on the lower part, restore X to A, then flush twice. | The lower CRLF emits `BBBB\r\n`. Restoration is silent. The flushes emit `AAAA`, then 0. In a separate run, scroll down once within margins 2–3 to retire the lower part in place of CRLF. Retirement emits `BBBB` and the same two flushes follow restoration. |

For the following width changes, use 24 visible rows and a retention limit of
100 rows. Every resize shown retains all content and emits zero bytes.
Coordinates are one-based (row, column). `S` denotes one ASCII space.

| Preparation and width changes | Required output by operation |
| --- | --- |
| Use the width-80 case 3 preparation through the LF on row 1, before its comparison resize or DL. Overwrite at (1,82) with `ZZ`, then resize 82→83→82. | Direct flush emits `ZZ` + 80 × S + `Q` (83 bytes), then 0. In a fresh run, CRLF on row 2 emits that body and CRLF (85 bytes), then flush emits 0. Omitting the round trip gives the same results. |
| At width 4, record `AAAABBBB\r\n`, erase row 1 from column 1 with EL, insert a blank at row 2 and narrow to width 2. | Flush emits `BBBB`, then 0. Writing one received space on row 2 before the resize changes the first flush to one S + `BBBB`. Repeat at widths 80→40 with 80 As and 80 Bs. |
| At width 4, receive `\r\nBBBB`, widen to 6, insert a row at (2,1), receive LF at (2,1), write `Q ` at (2,6), and return to width 4. Delete row 2, write `!` at (1,3) and resize 4→9→4. | Three consecutive flushes emit two spaces + `!BB`, then 0, then 0. Omitting the final round trip gives the same sequence. Repeat from width 80 with 80 Bs, column 82 for `Q `, column 79 for `!` and a final 80→161→80 round trip. |

#### Retained content and independent edits after a split

The review of `CA85740D` exercises the same accepted split contract at
widths 4 and 80 in cases 1–8. In those examples, start at width 4 with 24 visible
rows, a retention limit of 100 and one active Text recording interval.
Coordinates are one-based. Each alternative starts a fresh run. Compare
each receive, resize and flush separately. A width round trip here retains
all content. A full-screen scroll in case 6 moves content into scrollback.
Only the partial scroll in case 8 removes its indicated row from retention.

| Case | State and operation | Required Text bytes and controlling rule |
| --- | --- | --- |
| 1 | Record `AAAABBBB\r\n`, erase the upper row with EL at (1,1), insert an empty row at row 2, then widen 4→6. Receive CRLF on row 1. | Resize emits 0. CRLF emits `\r\n`. The next two flushes emit `BBBB`, then 0. Submitting the erased upper part's ending leaves the lower body pending. |
| 2 | After the same erase and insertion, receive `QQQ\r\n` on row 2. Narrow 4→2 and return to 4. | Row 2 submits `QQQ\r\n` once. Either width change is silent. Flush at width 2 or after returning to 4 emits only `BBBB`, then 0. All fragments of the inserted row retain their own submitted coverage. |
| 3 | Record `AAAA\r\nBBBB\r\n`, then `C`, cursor right two columns, and `X\r\n`. Write `AB` at (1,4) and `BC` at (2,4), delete row 2 and widen to 6. Write two ASCII letters `FF` at (1,6), insert row 2, erase one character with ECH at (1,6), then resize 6→8→6. | Row-3 CRLF emits `C FX\r\n`. The next two flushes emit `AAAAC`, then 0. The round trip preserves both the serialized space and the pending body outside the finalized span. |
| 4 | Use the preceding review's right-edge `ZZ` preparation at width 4, so the current width is 6. Insert a row at row 3 and resize 6→3→6. | Flush emits `ZZ` + four spaces + `Q`, then 0. The recorded `C` next to the overwritten span stays recorded when a blank is inserted elsewhere. |
| 5 | Use the preceding review's `!BB` preparation through the `!` overwrite at width 4. Widen to 5 and flush. Resize 5→2→5 and flush again. | The first flush submits two spaces + `!BB`. Both subsequent flushes emit 0. Reflow preserves that submission even when the physical row shows a gap. |
| 6 | Record `AAAABBBB\r\n`, change the first B to X, insert row 2 and write `q` there. Scroll the full screen up one row, then restore X to B on the new row 2. | Scroll and restoration are silent. Flush emits `q`, then 0. On a fresh run, CRLF on the restored B row is silent and flush emits `q`. Entering scrollback preserves recorded body and ending ownership. |
| 7 | Record `AAAABBBB\r\n`, change the first A to X, insert row 2, change the first B to Y on row 3, then restore X to A on row 1. | Flush emits `YBBB`, then 0. Alternatively, upper CRLF emits `\r\n`, then flush emits `YBBB`. The independent edit to B leaves the matching upper body recorded and its new ending unsubmitted. |
| 8 | From the same edit-before-insertion setup as case 7, write `q` on row 2. Set margins 2–3, scroll up once to retire only that row, reset the margins, and restore X to A on row 1. | The scroll submits `q` once. After restoration, two flushes are silent. CRLF on the surviving B row is also silent. Submission of the independent row leaves the pre-split revision eligible for undo. |
| 9 | Start at width 3, height 10. Receive `ABC`. Enter and leave the alternate screen (DEC private mode 1049). Receive `FG`, delete two rows at the cursor (DL), position at (1,1) and receive CRLF. Widen to 7, receive `Q`, then write `ZZ` at (1,7). Compare a flush at width 7, after widening to 8, and after widening to 8 and returning to 7. | The screen switch submits `ABC` and the received CRLF emits `\r\n`. All three final runs submit `ABC` + three spaces + `ZZ`, then 0. The earlier flush and newline leave the later edited body's coverage intact during reflow. |

For cases 1–5, run the corresponding control with the specified comparison
resize omitted. For cases 6–8, move restoration before the full-screen
scroll, the independent B edit or the retirement, respectively. The final
pending bytes must agree. In case 8, compare with retiring the B fragment
itself in the preceding review: that retirement submits part of the
pre-split revision, so restoring A then leaves `AAAA` due.

#### Intermediate widths, inserted rows and undo

The following cases apply the accepted normal-screen Text rules to the
review of `815BB7F9`. Each case uses a fresh model at width 4, height 24,
with 100 rows of retention and Text recording enabled throughout. All twelve
also reproduce at starting width 80. Counts below are for width 4. An arrow
separates successive operations. `0` means zero bytes.

| Applicable rule | Consequence for a later CRLF, retirement or flush |
| --- | --- |
| A resize that retains all content preserves body coverage, space origin and ending ownership at each intermediate width. | Check output at the narrower width as well as after returning. Editing a finalized row makes its revised body due, including a received trailing space. A previously flushed open prefix still has its recorded coverage. Erased tail cells contribute no spaces. |
| An inserted row can receive its own body, acquire a soft wrap into another inserted row, and be submitted in parts. | Its CRLF submits that logical line once. A partial scroll submits only its retiring bytes. Neither event submits a pending neighboring body or reopens a previously submitted one. |
| Undo compares the surviving parts of the revision edited before the split. A temporary edit after the split can be undone independently. | If the original change remains, a matching sibling still owes its inherited body. If the original change was fully undone before submission, all matching siblings regain their prior coverage; an independent later edit remains due. |
| A non-newline flush visits all pending retained body bytes. | After a complete flush, another flush without input emits zero bytes. An empty first flush cannot leave a byte for the next flush to discover. |

**Preparations.** For cases 1–4, record `AAAABBBB\r\n`, erase from (1,1)
with EL, then insert one row at row 2 with IL. The B body is on row 3.
For cases 5–7, record the same original, change the first A to X, insert
**two** rows at row 2 with CSI 2 L, and receive `QQQQq` at (2,1). It wraps
across the two inserted rows. The B body remains on row 4. Reset margins
after each partial scroll. Cases 10–12 use the full right-edge preparations
in [review 103](https://github.com/TabTty/TabTty/issues/271#issuecomment-7438416416).

| Case | Operation after preparation | Required Text output | Observed on `815BB7F9` |
| --- | --- | --- | --- |
| 1 | Write `R` at (1,1), narrow 4→3, flush. | `RBBBB` | Two spaces appear between R and B. At 80→79, 78 spaces appear. |
| 2 | Submit `QQQ\r\n` on row 2, write one space at (2,4), narrow 4→3, flush. | `QQQ BBBB` | One space + `BBBB`; all three Qs are missing. In the 80-column case, 79 Qs are missing. |
| 3 | Submit `Q\r\n` on row 2, then CRLF on row 3, then flush. | `Q\r\n` → `BBBB\r\n` → 0 | The last flush emits `Q`. With a direct flush in place of row-3 CRLF, only `BBBB` is due and is correctly emitted. |
| 4 | Submit `Q\r\n` on row 2, insert one character at (2,1) with ICH, resize 4→3→4, send CRLF on row 1 and flush. | `\r\n` → one space + `QBBBB` | `\r\n` → one space + `Q`. A direct flush after the same resizing still includes the four Bs. |
| 5 | Resize 4→6→4. Receive CRLF on row 3, then flush twice. | `QQQQq\r\n` → `XAAABBBB` → 0 | `QQQQq\r\n` → `XAAAQQQQq` → 0. Omitting the round trip gives the required output. |
| 6 | Set margins 2–3 and scroll down once (SD), retiring the final `q`. Reset margins and flush. | Retirement `q` → flush `XAAAQQQQBBBB` | Retirement `q` → flush `XAAAQQQQ`. The surviving B row loses its pending body. |
| 7 | Set margins 2–3 and scroll up once (SU), retiring the four Qs. Reset margins, restore X to A, then flush twice. | Retirement `QQQQ`; after undo, flush `q` → 0 | Flush `AAAAqBBBB` → 0. The retired bytes belonged to the inserted line. |
| 8 | Record `AAAABBBB\r\n`, change the first A to X and insert one row at row 2. On row 3 change the first B to Y and back to B before any submission. | Flush `XAAABBBB` → 0. Alternatively, row-3 CRLF emits `BBBB\r\n` and flush emits `XAAA`. | Direct flush drops `BBBB`. In the alternative run, row-3 CRLF emits 0. Omitting the two writes on row 3 passes. |
| 9 | Record `AAAABBBBCCCC\r\n`, change the first A to X, then insert one row at row 3 and one at row 2. Write Y over the first B on row 3, then restore X to A on row 1. | Flush `YBBB` → 0. Alternatively, CRLF on unchanged row 5 emits 0 and flush emits `YBBB`. | Direct flush gives `YBBBCCCC`. The alternative emits `CCCC\r\n` on row 5. Reversing the two post-split edits passes. |
| 10 | Use review 103 case 3 through ECH. Resize 6→5→6, then send CRLF on row 3 and flush. | `C FX\r\n` → `AAAAC` | `CFX\r\n` → 0. The same candidate passes 6→8→6. |
| 11 | Start from the same ECH, narrow only to 5, send CRLF on row 3, and flush twice without further input. | `C FX\r\n` → `AAAAC` → 0 | `C FX\r\n` → 0 → `C`. The addressed row still shows `FX`. Repeat at 82→81. |
| 12 | Use review 103 case 4 through the `ZZ` overwrite and row-3 IL. Narrow 6→3, then flush twice. | `ZZ` + four spaces + `Q` (7 bytes) → 0 | A recorded `C` is prepended (8 bytes). At 82→41 the counts are 83 versus 84. The same candidate passes after returning to the original width. |

To check the cost of undo, finalize a wrapped run of As on a 4×24 screen,
leaving 128, 8,192 or 32,768 rows in history. Overwrite at (17,1) with X,
insert a row at row 20, write Y at (22,1) and X at (18,1). In one
1,024-byte receive, alternate 64 times between writing A and writing X at
(18,1), addressing the cell before every write. Compare history visits
and Release `tc_feed` time at each history length. Keep the byte checks
for the silent batch, the full final flush and the empty second flush.
Editing this visible cell repeatedly should not repeatedly traverse the
unchanged archived prefix to find a separate visible edit.

#### Removing inserted rows and undoing successive revisions

Review candidate `2728941F` with normal-screen Text recording enabled,
24 visible rows and 100 rows of retention. Each test starts a fresh model.
Positions are one-based. The examples use four columns; all eleven also
reproduce from width 80. An arrow separates bytes from successive operations.
All comparison resizes retain the content and emit zero bytes.

| Applicable rule | What the next operation must preserve |
| --- | --- |
| A partial scroll submits only the eligible bytes leaving retention. Explicit line deletion discards the removed rows. | Removing only inserted rows leaves both original fragments' pending bodies and ending states intact. For upward scrolling, one two-row scroll and two one-row scrolls retire the same bytes in the same order. |
| Each edit revises the logical line that contains it at that moment. Each subsequent split has its own history. | An edit to B while B and C are joined makes both B and C due after they split. The same edit made after that split makes only B due. Undoing an earlier edit to A preserves either outcome. |
| Undo depends on which revision actually supplied bytes. A separate later edit can survive the undo. | If the lower body is entirely replaced after the split, submitting the replacement does not submit any bytes of the original split revision. If unchanged Bs of that revision are submitted instead, the restored upper body is due. Moving an independent pending edit into scrollback preserves its scope. |
| Reflow preserves pending body spans, serialized spaces and received endings at intermediate and final widths. | Compare resize-before-CRLF with CRLF-before-resize. In the latter, the submitted row stays recorded and the untouched pending body still flushes exactly once. |

| Case | Preparation and trigger | Required output | Observed on `2728941F` |
| --- | --- | --- | --- |
| 1 | Record `AAAABBBB\r\n`. Change the first A to X and insert two rows at row 2. Write `QQQQq` at (2,1) across both inserted rows. Set margins 2–3, scroll up two rows in one command (CSI 2 S), reset margins, then flush twice. | Scroll `QQQQq` → flush `XAAABBBB` → 0. Two single upward scrolls emit `QQQQ` and `q`, with the same final flush. | The bulk scroll emits `QQQQq`, but flush gives `XAAA`. Both forms leave `BBBB` visible on row 4. The candidate passes with two single scrolls. |
| 2 | From the same edit and insertion, leave the two inserted rows empty. Set margins 2–3, delete both at (2,1) with DL, reset margins and flush. | Deletion 0 → flush `XAAABBBB`. Alternatively, row-4 CRLF emits `BBBB\r\n`, then flush emits `XAAA`. | Direct flush gives `XAAA`; in the alternative, row-4 CRLF emits 0. Scrolling the same empty rows out produces the required flush. |
| 3 | Record `AAAABBBBCCCC\r\n`. Change A to X at (1,1), insert row 2, change B to Y at (3,1), then insert row 4. Restore X to A. | Flush `YBBBCCCC`. Alternatively, row-5 CRLF emits `CCCC\r\n` → flush `YBBB`. B and C were joined when B changed. | Direct flush gives `YBBB`. Row-5 CRLF emits 0. Moving the B edit **after** the second insertion correctly leaves only `YBBB` due. |
| 4 | Record `AAAABBBB\r\n`, change the first A to X, insert row 2, write Y at (1,2), then restore X at (1,1) to A. | Flush `AYAA`. Alternatively, row-3 CRLF emits 0 → flush `AYAA`. The surviving column-2 edit occurred after the split. | Flush gives `AYAABBBB`; row-3 CRLF emits `BBBB\r\n`. Restoring X before writing Y passes. |
| 5 | Use the same A→X and insertion. Replace all four Bs at (3,1) with `YYYY`, submit row 3, then restore X to A and flush. Submit in separate runs by CRLF, or by one downward scroll in margins 2–3 followed by a margin reset. | CRLF emits `YYYY\r\n`, or retirement emits `YYYY`. In either case restoration and both subsequent flushes emit 0. Without the replacement the original `BBBB` **does** commit the split revision, so flush then owes `AAAA`. | Both replacement runs emit `AAAA` on flush. Restoring X before submitting the Ys passes. |
| 6 | Record `AAAABBBBCCCC\r\n`, change the first C to X, insert row 3, change the first A to Y, scroll the full screen up one row, then restore X to C at the new (3,1). | Flush `YAAABBBB`. Alternatively, row-3 CRLF emits 0 → flush `YAAABBBB`. The archived A edit still belongs to the joined A/B body. | Direct flush also emits `CCCC`; row-3 CRLF wrongly emits `CCCC\r\n`. Restoring X after writing Y but immediately before the scroll passes. |
| 7 | From the right-edge ECH preparation below, resize 6→4→6, send CRLF on row 3, then flush. | `C FX\r\n` → `AAAAC` → 0. | `CFX\r\n` → 0. Direct finalization and 6→5→6 pass. |
| 8 | From the same ECH, send row-3 CRLF **before** resizing. It emits `C FX\r\n`. Then resize 6→4→6 and flush. Also test the separate one-way resize 6→5. | The pending body is `AAAAC` → 0 at either geometry. | Flush gives `CFX` after the round trip and 0 at width 5. Omitting the resize gives `AAAAC`. |
| 9 | From the same right-edge preparation, replace its last ECH with `XY` at (1,6). Resize 6→11→6, then flush. | `CXYFX` → 0. | `AAAACXYFX` → 0. A direct flush, including at width 11 before returning, omits the recorded As correctly. |
| 10 | From the right-edge ZZ preparation below, narrow 6→4 and flush before returning. | `ZZ` + four spaces + `Q` (7 bytes) → 0. | The recorded `C` is prepended (8 bytes). Returning to width 6 before flushing passes. |
| 11 | Record `AAAABBBB\r\n`, erase from (1,1) with EL, insert row 2, write `XY` at (1,4), resize 4→3→4, then receive CRLF on row 1 and flush. | Three spaces + `XY\r\n` → `BBBB` → 0. | The CRLF is correct, but flush emits 0. Omitting the resize or flushing directly after it retains the Bs. |

**Right-edge preparations for cases 7–10.** From width 4 receive
`AAAA\r\nBBBB\r\n`, then `C`, move right two columns, and receive
`X\r\n`. Write `AB` at (1,4) and `BC` at (2,4), delete row 2 and
widen to 6. For ECH, write two ASCII letters `FF` at (1,6), insert row 2,
then erase one character at (1,6). For ZZ, insert row 2, receive LF at
(2,1), write `Q ` at (2,6), write `FF` at (1,6), receive LF at (1,1)
and write `ZZ` at (1,6). Case 10 narrows immediately after this overwrite.
At starting width 80, use 80 As and 80 Bs, move right 78 after C,
and use columns 80 and 82 for 4 and 6. In case 9, the wider width is 163.

**Related performance check.** Finalize a wrapped run of As as in the undo
benchmark above. In one cycle, write X at (17,1), send IND (ESC D) at
(20,1), write Y at (17,1), then write `AA` starting in the last column of
row 20 to wrap again. Warm up with two cycles, then send eight cycles in
one receive. In a fresh control run, restore A in place of Y each time.
Measure `tc_feed` separately from setup and the final flush. All cycles
are silent; when Y remains, the final flush submits the original line
with that A replaced by Y. When A was restored, the flush is empty.
The second flush is empty in both runs. Compare the work at short and
long history lengths without changing the expected bytes.

#### Partial restoration, complete replacements and reflow after row edits

The following examples apply the accepted split and reflow rules to Windows
x64 Release `B6E3F377`. Each starts a fresh normal-screen Text recording at
width 4 with 24 visible rows and 100 rows of retention. All cases also
reproduce from width 80 with correspondingly sized letter runs. Positions
are one-based. A row insertion inserts one empty row at the indicated row.
The arrow separates successive operations. `0` means zero bytes. In each
flush example a second flush must be empty.

| Surrounding rule | Consequence for CRLF and flush |
| --- | --- |
| A pre-split edit revises the whole logical line. Restoration requires every outstanding change in that revision to be undone. | Restoring one cell or one fragment leaves all inherited bodies pending if another pre-split change survives. Compare the complete grapheme and its occupied columns. An untouched wide or combining cluster does not itself keep a revision pending. |
| An edit between two splits belongs to the fragments joined at the moment of the edit. | Restoring that edit reveals any earlier revision still due. Restoring the earlier edit preserves every fragment of the surviving later revision. A cut in another fragment cannot expand that scope. |
| A later replacement can supply the entire flushed, finalized or retired body. | Submitting only replacement bytes leaves the other fragment eligible for undo. Submitting even one surviving inherited body cell commits the earlier revision. Apply the same rule to an upper or lower replacement and to a change in cell or byte count. |
| Reflow preserves pending body coverage, space origin and the owning line ending at every retained width. | The addressed line's body precedes its received ending in the same operation. The following flush visits only the remaining pending bodies. Check a direct flush, a flush at the intermediate width, and a flush after returning. |

| Case | Preparation and trigger | Required bytes | Observed on `B6E3F377` |
| --- | --- | --- | --- |
| 1 | Record `AAAABBBB\r\n`, overwrite at (1,1) with `X界`, insert row 2, restore only X to A, then send CRLF on row 3 and flush. | `BBBB\r\n` → `A界A`. The wide edit still occupies two columns. | `0` → `A界A`. The previous DLL and the same-width `XYY` control preserve the Bs. |
| 2 | Record `AAAABBBB\r\n`, edit A→X and B→Y on their respective rows, then insert row 2. Restore Y→B on row 3 and flush. Alternatively restore only X→A on row 1. | `XAAABBBB` when restoring B, or `AAAAYBBB` when restoring A. In the first run, row-3 CRLF before flush gives `BBBB\r\n` → `XAAA`. | Direct flush gives `XAAA` or `YBBB`, respectively. Row-3 CRLF emits 0. Both directions worked on the previous DLL. |
| 3 | Record `AAAABBBBCCCC\r\n`, edit A→X, insert row 2, edit B→Y on row 3, insert row 4, then restore Y→B on row 3. | Flush `XAAABBBBCCCC`. Alternatively row-5 CRLF gives `CCCC\r\n` → `XAAABBBB`. | Flush gives `XAAA`. Row-5 CRLF emits 0. The previous DLL and the control omitting the temporary B edit preserve all three fragments. |
| 4 | Record `AAAABBBBCCCCDDDD\r\n`, change C→X, insert row 3, change D→Y on row 5, then insert row 2 between A and B. Restore X→C on row 5 and flush. | `CCCCYDDD`. The D edit happened when C and D were joined. | `AAAABBBBCCCCYDDD`. The previous DLL and the control omitting the second insertion give the required bytes. |
| 5 | Record `AAAABBBBCCCC\r\n`. Change A→X and insert row 2. Change C→Y on row 4, insert row 4, and restore X→A. In a separate run put the first insertion at row 3, edit B→Y on row 2, then insert row 2 and restore A. | Direct flush gives `BBBBYCCC` in the first run and `AAAAYBBB` in the second. | `YCCC` and `YBBBCCCC`. The previous DLL also omitted the sibling, giving `YCCC` and `YBBB`. |
| 6 | Record `A界ABBBB\r\n`, change the first A→X, insert row 2, change column 4 on row 1 to Y, and restore X→A. Send CRLF on row 3, then flush. | `0` → `A界Y`. The only surviving edit happened after the split. | `BBBB\r\n` → `A界Y` on both DLLs. Restoring A before writing Y passes. An untouched combining cluster gives the same duplicate. |
| 7 | Record `AAAABBBB\r\n`, change B→X, insert row 2, replace all four upper As with Ys, submit the upper row, then restore X→B on row 3 and flush. Repeat with roles reversed and a lower replacement of `山YY`. | Upper CRLF `YYYY\r\n`, or one upward scroll within margins 1–2 `YYYY`, then 0 on flush. Lower CRLF `山YY\r\n`, then 0. | Both DLLs add `BBBB` after the upper replacement or `AAAA` after the wide lower replacement. Leaving one original cell in the replacement genuinely commits the earlier revision. |
| 8 | From the preceding review's right-edge ECH preparation, delete one character at (1,1) with DCH, narrow 6→5, then flush. | `AAACFX` at width 5. | `AAAC FX` on both DLLs. Direct flush and 6→5→6 give the required body. |
| 9 | From the preceding review's right-edge XY preparation, receive LF at (3,6). It submits `CXYFX\n`. Erase from the start of row 2 through column 1 (CSI 1 K), narrow 6→2 and flush. | `CXFX` both at width 2 and after returning to 6. | Both DLLs emit 0 at both geometries. Direct flush at width 6 correctly emits `CXFX`. |
| 10 | Record `AAAABBBB\r\n`, erase from (1,1) to the end of the line, insert row 2, and write `XY` at (1,4). Insert one character at (1,2), delete row 3, resize 4→3→4, send CRLF at (2,1), then flush. | The pending `Y` must precede CRLF. The candidate's direct control emits `Y\r\n` → 0. | `\r\n` → `Y`. The previous DLL kept Y before CRLF in both geometries, with four preceding spaces. Omitting either the character insertion or the line deletion preserves the order. |

**Performance control.** Repeat the preceding eight-cycle IND workload after
replacing the first archived A with the single-column character é. The
visible edit and the amount of new input are identical. Check that the
initial submission, the silent receive, the final edited body and the empty
second flush still match byte for byte. Compare 128 with 32,768 history rows
at width 4 and 128 with 3,000 at width 80. Report the receive time separately
from setup and output serialization.

#### Moved cells, successive splits and finalization after reflow

These cases apply the accepted normal-screen Text rules to `06CA146B`.
Use 24 visible rows, retention for 100 rows and one active recording interval.
Each example starts at width 4. Run direct flush and CRLF alternatives from
fresh models. Coordinates are one-based. Arrows separate the output of
successive operations. `0` means zero bytes. All examples also reproduce
from width 80. Every comparison resize and every second flush is silent.

| Surrounding rule | Consequence for CRLF and flush |
| --- | --- |
| A character insertion or deletion can move an inherited cell. Erasing it and entering the same character creates new text. | Submitting shifted original cells commits their inherited revision. Submitting an entirely new body leaves restoration of the opposite part available, including when a character occupies its former column or the replaced part once contained an edit. Retirement follows the same body rule. |
| Each edit inherits the logical line that existed at the time of that edit. | Two edits to different columns of one physical row can affect different sets of fragments. Undoing the earlier edit leaves every fragment of the surviving later revision due. Reflow must preserve that distinction until the undo. |
| Retained-width changes preserve pending body spans, their spacing and the owner of each end. | Flushing at an intermediate width emits the entire pending body. On a width round trip the addressed line supplies the body before its CRLF. The next flush emits only the still-pending content of other lines. |

| Case | Preparation and trigger | Required bytes | Observed on `06CA146B` |
| --- | --- | --- | --- |
| 1 | Record `ABCDPQRS\r\n`, change P→X on row 2, insert row 2, then delete the first character on row 1 (DCH). Send upper CRLF, restore X→P on row 3 and flush. | `BCD\r\n` → `PQRS`. Inserting one character instead (ICH) gives ` ABC\r\n` → `PQRS`. Retiring the upper row with SU in margins 1–2 submits the same body without CRLF. | The initial body is correct, then flush emits 0 for both DCH and ICH. The previous DLL preserves `PQRS`. Deleting the last character instead also preserves `PQRS`. |
| 2 | From the same split, erase all of row 1 (EL2), write `YYYD`, send upper CRLF, restore X→P and flush. In a separate run omit EL2 and write only `YYY` over the first three cells. | Both send `YYYD\r\n`. After EL2 the flush is 0. With the original D still present the flush is `PQRS`. | Both DLLs emit `PQRS` in both runs. The same distinction applies at retirement and when the two rows exchange roles. |
| 3 | Record `ABCDPQRS\r\n`. Change A→X and P→Z before inserting row 2. Replace the whole lower body with `YYYY`, finalize it, then restore X→A and flush. | `YYYY\r\n` → 0. All the submitted body bytes came from the replacement. | `YYYY\r\n` → `ABCD`. The previous DLL passes for the lower replacement. Restoring Z→P immediately before overwriting the lower row also passes. |
| 4 | Record `AAAABBBBCCCC\r\n`. Change (1,1) A→X, insert row 3, change (1,2) A→Y, insert row 2 and restore X→A. | Direct flush `AYAABBBB`. Alternatively row-3 CRLF `BBBB\r\n` → flush `AYAA`. A and B were joined when Y was written. | Both DLLs give `AYAA` directly or `\r\n` → `AYAA`. Moving the Y edit after the second insertion leaves only `AYAA` due. |
| 5 | Record `AAAABBBBCCCCDDDD\r\n`, change C→X, insert row 3, change D→Y on row 5, then insert row 2. Resize 4→3→4 before restoring X→C on row 5. | Direct flush `CCCCYDDD`. Alternatively row-1 CRLF `\r\n` → flush `CCCCYDDD`. | Direct flush `AAAABBBBCCCCYDDD`, or `AAAA\r\n` → `BBBBCCCCYDDD`. Both DLLs duplicate the As and Bs after this round trip. The candidate passes with no resize, with 4→2→4, or with the undo performed before resizing. |
| 6 | From the right-edge ECH preparation below, apply DCH at (1,1), resize 6→4→6, send CRLF on row 3 and flush. | `C  FX\r\n` (two spaces) → `AAAC`. | `CFX\r\n` → `AAA`. The direct control and the previous DLL on the round trip preserve both spaces and the final C. |
| 7 | From the right-edge XY preparation below, send LF at (3,6), which emits `CXYFX\n`. Overwrite C at (1,5) with `!` and narrow 6→2, then flush. | `!XYFX`. | Both DLLs give `!XFX`. Y is retained onscreen. Both direct flush and a flush after returning to width 6 include it. At starting width 80, narrow 82→2 with sufficient retention. |
| 8 | Record `AAAABBBB\r\n`, erase to end of line at (1,1), insert row 2, write `XY` at (1,4) and insert a character at (1,2). Send CRLF at (2,2), write `Z` at (4,1), resize 4→2→4 and send row-3 CRLF, then flush. | The first CRLF emits four spaces and `Y\r\n`. The row-3 CRLF emits `BBBB\r\n` → flush `Z`. | Both DLLs emit `Z\r\n` → `BBBB` on the last two operations. Without Z they emit `\r\n` → `BBBB`. The no-resize control preserves the correct ordering for both. |

**Right-edge preparations for cases 6 and 7.** At width 4 receive
`AAAA\r\nBBBB\r\n`, then `C`, move right two columns and receive `X\r\n`.
Write `AB` at (1,4) and `BC` at (2,4), delete row 2, widen to 6, write
`FF` at (1,6), then insert row 2. For case 6, erase one character with
ECH at (1,6). For case 7, write `XY` at (1,6). For the width-80 control
use 80 As and Bs, move right 78 columns, and use columns 80 and 82 in place
of 4 and 6. Case 6 makes an 82→80→82 round trip.

**IND performance control.** Use the preceding eight-cycle IND benchmark
with an ASCII history prefix. In the initial text, replace the A cells
starting at column 2 of the row that will be visible as row 13 with a
received HT, keeping all later text at its original columns. The tab is
untouched during the cycles. Check all bytes of the initial and final
submissions, the silent receive and the empty second flush. Compare short
and long history with both an archived tab and a visible tab.

#### Unchanged grapheme redraw, erased rows and CRLF after reflow

These cases apply the accepted normal-screen Text rules to `D7D89646`.
Positions are one-based. Use a fresh recording with 24 visible rows and
enough history for all the content. Examples below start at width 4, and all
five also reproduce from width 80. Each arrow separates output from distinct
operations. `0` means zero bytes. The restore itself, each tested resize and
the second flush are silent.

| Situation | Required effect on the next CRLF and flush |
| --- | --- |
| The receiver redraws an inherited grapheme at the same position with exactly its previous scalars and width. | The grapheme still belongs to the inherited revision. Submitting it commits that revision, including when the base and combining mark arrive in separate receives. Explicitly erasing the grapheme before redrawing it makes the new text independently owned. |
| All inherited text in the fragment being finalized has been erased or replaced. | A genuine CRLF on its new end submits the replacement body, if any, and its own ending. The opposite fragment can still be restored without replay. Apply this rule across a soft wrap even when one physical row of the replacement is empty. |
| A resize retains all text, including intervening spaces and other dirty rows. | Every intermediate width must preserve which body and ending belong together. At the original width, CRLF on a given row and the following flush must agree with the no-resize control byte for byte. |

| Case | Preparation and trigger | Required output | Observed |
| --- | --- | --- | --- |
| 1 | Record `BBBD́AAAA\r\n`, where `D́` is U+0044 U+0301. Change the first A to X, insert row 2 and overwrite the three Bs with Ys. Redraw the same `D́` at (1,4). Send CRLF on row 1, restore X→A on row 3 and flush. | `YYYD́\r\n` → `AAAA`. Leaving the cluster untouched gives the same result. Explicit erasure before redrawing it gives `YYYD́\r\n` → 0. | Candidate `YYYD́\r\n` → 0 even for the identical redraw. The previous DLL correctly emits `AAAA` for that redraw. The new omission also occurs with two receive calls, with a variation selector or a ZWJ emoji, and on partial-scroll retirement. |
| 2 | Record `ABCDPQRS\r\n`, change P→X on row 2, insert row 2 and erase all of row 1 with EL2. Send upper CRLF, restore X→P on row 3 and flush. | `\r\n` → 0. The ending is new and the upper body is empty. | Both DLLs emit `\r\n` → `PQRS`. Restoring P immediately before the CRLF gives `\r\n` → 0. Writing one explicit space to the erased row before CRLF gives ` \r\n` → 0. |
| 3 | Record `AAAABBBBCCCC\r\n`, change the first C to X, insert row 3, overwrite row 1 with `YYYY` and erase row 2 with EL2. Receive CRLF on row 2, restore X→C on row 4 and flush. | `YYYY\r\n` → 0. All submitted body bytes came from the replacement on row 1. | Both DLLs give `YYYY\r\n` → `CCCC`. Filling the erased row with one explicit space yields `YYYY \r\n` → 0. Keeping the original Bs genuinely commits the earlier revision and yields `YYYYBBBB\r\n` → `CCCC`. |
| 4 | Repeat the preceding review's case 6, including ECH at (1,6) and DCH at (1,1). Change only the intermediate width to 5 or 7. Return to width 6, receive CRLF on row 3 and flush. | `C  FX\r\n` (two spaces) → `AAAC`. | Both DLLs give `CFX\r\n` → `AAA`. The candidate passes with no resize and with 6→4→6. From width 80, the failures are 82→81→82 and 82→83→82. |
| 5 | Record `AAAABBBB\r\n`, erase to the end of row 1 at (1,1), insert row 2, write `XY` at (1,4), then insert one character at (1,2). Send CRLF at (2,2), write `Z` at (4,1) and `!` at (1,1), resize 4→2→4 and receive CRLF on row 3. | Row-3 CRLF `BBBB\r\n` → flush `!YZ`. | Both DLLs give `Z\r\n` → `!YBBBB`. Omitting the resize passes. Omitting only `!` also passes on the candidate. From width 80, use 80 As and Bs, start `XY` in column 80 and resize 80→40→80. |

**IND performance control.** In the preceding eight-cycle workload, move the
untouched HT from visible row 13, column 2 to row 17, column 2. The cycle
edits only column 1 of that row. Keep the occupied columns and the expected
tab spelling for each width. Verify the initial and final bytes, the silent
timed receives and the empty second flush. Compare the time at 128 and 32,768
history rows at width 4, and at 128 and 3,000 history rows at width 80.

#### Editing after reflow, partial retirement and grapheme redraw before undo

Use a fresh normal-screen Text recording with 24 rows and enough scrollback
to retain everything except the explicit partial-scroll retirement in case 4.
These are public-ABI examples for Windows x64 `4651902A`. Positions are
one-based. The table gives width-4 output. All five conditions also reproduce
at width 80. An arrow separates successive output operations, and `0` means
zero bytes. All comparison resizes and second flushes emit zero bytes.

| Surrounding rule | Consequence for the next CRLF or flush |
| --- | --- |
| Reflow preserves the recorded coverage of content that has not changed and the origin of spacing within a line. | A subsequent erase, character deletion or character insertion must produce the same bytes as performing that edit at the original width without a round trip. An edited body may legitimately contain Y, but a finalized Y and unused wrap padding must not reappear on their own. |
| A received ending belongs to the row's logical line even when a different row has been erased. | A row-3 CRLF must submit row 3's pending body and its ending. The next flush may submit an independent pending row. |
| Retirement submits only the actual surviving bytes about to leave retention. | Retiring a fully replaced physical row from a longer fragment commits only the later replacement. An unretired original row cannot commit an earlier revision. One inherited cell in the retired row, or retirement of an inherited second row, does commit that revision. |
| An identical redraw preserves the edit already represented by the complete grapheme. | A temporary base scalar during repaint can match an older snapshot while the complete grapheme still differs. Completing the identical redraw preserves the pending bodies of all fragments of the edited line. A genuine restoration to the base alone can cancel the original edit. |

**Shared preparation for cases 1–3.** Record `AAAABBBB\r\n`, erase to the
end of row 1 at (1,1), insert one row at (2,1), write `XY` at (1,4) and
insert one character at (1,2). Receive CRLF at (2,2), which emits four
spaces followed by `Y\r\n`. Write `Z` at (4,1). Cases 1 and 2 then write
`!` at (1,1). Case 3 sends ECH at that cell instead. From width 80 use
80 As and 80 Bs, write `XY` at column 80, and use 80→40→80 for the round
trip. Run each final operation from its own fresh model.

| Case | Trigger | Required bytes | Observed on `4651902A` |
| --- | --- | --- | --- |
| 1 | Resize 4→2→4. Erase from the start through (1,2) with EL1 and flush. In another run delete the character at (1,1) with DCH instead. | Flush `BBBBZ` in both runs. | EL1 produces one space + `YBBBBZ`. DCH produces four spaces + `YBBBBZ`. Both no-resize controls and the previous DLL `D7D89646` on the same round trip give `BBBBZ`. |
| 2 | Resize 4→2→4. Insert one character at (1,1) with ICH, send row-1 CRLF, then flush. | One leading space + `!Y\r\n` → `BBBBZ`. | One leading space + `!` + two extra spaces + `Y\r\n` → `BBBBZ`. Both the direct control and the previous DLL preserve the correct spacing. At width 80, 78 extra spaces appear between ! and Y. |
| 3 | After ECH at (1,1), resize 4→2→4, send row-3 CRLF and flush. | `BBBB\r\n` → `Z`. | `Z\r\n` → `BBBB` on both DLLs. Omitting the resize gives the required order. Replacing ECH with `!` passes on the candidate. |
| 4 | Record `AAAABBBBCCCC\r\n`, change the first C to X at (3,1), insert row 3, and overwrite all four As on row 1 with Ys. Set margins 1–2, scroll up once, reset the margins, then restore X→C on row 4. Send row-4 CRLF and flush. | Retirement `YYYY` → CRLF 0 → flush `BBBB`. Alternatively, a direct flush after restoration emits only `BBBB`. | Retirement `YYYY` → `CCCC\r\n` → `BBBB` on both DLLs. A direct flush gives `BBBBCCCC`. Restoring C immediately before retirement passes. If one original A survives, retirement `YYYA` → `CCCC\r\n` → `BBBB` is correct. Retiring both Y and B rows instead gives `YYYYBBBB` → `CCCC\r\n` → 0. |
| 5 | Record `BBBDAAAA\r\n`, replace the D with `D́` (U+0044 U+0301) at (1,4), and insert row 2. Redraw the identical `D́` at (1,4). Send row-3 CRLF and flush. | `AAAA\r\n` → `BBBD́`. Alternatively, direct flush `BBBD́AAAA`. | Both DLLs give 0 → `BBBD́`, or just `BBBD́` on direct flush. Omitting the redraw gives the required bytes. Restoring just D and then sending the same CRLF correctly gives 0 → 0. Both one- and two-receive redraws reproduce. |

**IND performance control.** Repeat the eight-cycle IND workload with an
initially recorded HT in row 17 starting at column 2. Before the warm-up on
the 80-column screen, overwrite the tab with seven literal spaces exactly
once. Do not change the occupied columns. Compare histories of 128, 1,024
and 3,000 rows. Check that the initial submission retains the HT, setup
and timed receives emit nothing, the final body contains the changed first
column and the seven spaces, and the second flush is empty. Keep an
identical-HT redraw as the control.

#### Receive boundaries, partial retirement and reflow after a character edit

These examples apply the [Text recording contract](../specification/session-and-recording.md#text-recording-when-a-logical-line-is-split)
to Windows x64 Release `D31AF8D4`. Use fresh normal-screen Text recordings,
24 rows, width 4 and enough scrollback. Positions are one-based. Each control
starts from the same preparation. An arrow separates output operations. `0`
means zero bytes and `␠` denotes one ASCII space. At width 80, extend each
full-width letter run to 80 cells. All six cases reproduce at both widths.

| Case | Surrounding rule and operation | Required bytes | Observed bytes |
| --- | --- | --- | --- |
| 1. Restoring a grapheme | Record `BBBDAAAA\r\n`, change D at (1,4) to D + U+0301, insert row 2, then restore D alone. In a separate receive, send CRLF on row 1. Alternatively write Q on the inserted row and flush. Restoring the body leaves the new upper end due and the independent edit owns only Q. | Upper CRLF then flush gives `\r\n` → `0`. Writing Q then flushing gives `0` → `Q`. | Upper CRLF then flush gives `0` → `0`. Writing Q then flushing gives `0` → `BBBDQAAAA`. Combining the restoration and the next operation in one receive gives the required bytes. CRLF on the previously finalized lower end emits `0` in either partition. |
| 2. A surviving prefix of the edited fragment | Record `AAAABBBBCCCC\r\n`, change the first A to X, insert row 2, erase row 4 with EL2, then scroll down once in margins 3–4. Reset margins, restore X to A on row 1 and receive CRLF there. Erasing the tail revises the lower fragment. Its surviving B row remains due. | Retirement, upper CRLF and flush give `0` → `\r\n` → `BBBB`. | `0` → `\r\n` → `0`. Restoring A before retirement gives the required bytes. Filling row 4 with Ys instead of erasing it changes the retirement to `YYYY` and still loses the pending Bs. |
| 3. Two retirements with inherited cells | Record `AAAABBBBCCCC\r\n`, change the first C to X, insert row 3, and replace row 1 with `YYYY`. Scroll up twice in margins 1–2, one row per operation. Reset margins, restore X to C on row 4, then receive CRLF there. The second retirement submits inherited Bs and commits the revision. | The two retirements, row-4 CRLF and flush give `YYYY` → `BBBB` → `CCCC\r\n` → `0`. | `YYYY` → `BBBB` → `0` → `0`. A single two-row scroll gives the required `YYYYBBBB` → `CCCC\r\n` → `0`. If the Bs were also replaced with Zs before scrolling, both scroll forms correctly leave row-4 CRLF silent. |
| 4. Two retirements including an independent gap | Use case 3 but insert at row 2. Retire rows 1 and 2 with one two-row scroll in margins 1–2. Only the replacement and the independent inserted row leave retention. Restoring C can still recover the recorded lower body and ending. | Retirement, row-4 CRLF and flush give `YYYY` → `0` → `0`. | `YYYY` → `BBBBCCCC\r\n` → `0`. Scrolling one row twice gives the required result. Writing Q in the gap changes only the required retirement to `YYYYQ`. |
| 5. A tab shortened by DCH | Use the reflow preparation below. Receive HT at (1,1), resize 4→2→4, delete one character at (1,1) with DCH, then receive CRLF on row 1. The tab's surviving span determines the number of recorded spaces. | CRLF then flush gives `␠␠Y\r\n` → `BBBBZ`. | `␠␠␠Y\r\n` → `BBBBZ`. At width 80 the required count is 7 spaces and the observed count is 8. Omitting the resize gives the required bytes. |
| 6. The row addressed after reflow | Use the same preparation, adding Q as described below. Resize 4→2→4 and receive CRLF on row 3. The retained B row owns that ending and the independent Z remains due. | Row-3 CRLF then flush gives `BBBB\r\n` → `Z`. | `Z\r\n` → `BBBB`. Omitting the resize, omitting Q, or placing Q at column 4 gives the required bytes. |

**Reflow preparation for cases 5 and 6.** Record `AAAABBBB\r\n`. Erase to
the end from (1,1), insert one row at (2,1), write XY starting in the last
column of row 1, and insert one character at (1,2). For case 6 only, write
Q in the penultimate column of row 1. Receive CRLF at (2,2) and write Z at
(4,1). The preparation CRLF emits four spaces and `Y\r\n` in case 5 and
`␠␠Q␠Y\r\n` in case 6. Geometry changes and every second flush emit zero
bytes. A round trip through width 5 gives the same failures. At width 80
both 80→40→80 and 80→81→80 reproduce.

**Version controls.** Case 1, the missing Bs in case 2 and the missing Cs
in case 3 are regressions against `4651902A`. In case 2, replacing the
middle of a longer fragment also loses the prefix. Start with four runs
A/B/C/D, edit D before inserting at row 4, replace row 2 with Ys, and
retire the replacement with a one-row upward scroll in margins 2–3.
After restoring D on row 5, its CRLF is silent. The next flush gives
`CCCC` where `AAAACCCC` is due. An undo before retirement preserves both
surviving runs. Cases 4–6 also fail on the previous DLL. In case 5 the
previous DLL emits four spaces at width 4 and 80 spaces at width 80.

#### Recording after a width round trip or two partial scrolls

Review 111 compares Windows x64 Release `3A383ACC` with `D31AF8D4`. Each
case uses a fresh normal-screen Text recording with 24 rows. Positions are
one-based. The examples below give width-4 bytes. All eight conditions also
reproduce at width 80. `0` means zero bytes, `␠` denotes an ASCII space
and an arrow separates the output of successive operations.

**Setups for reproducing the findings**

- **Reflow (1, 2, 7, 8).** Record `AAAABBBB\r\n`, erase from (1,1) to
  end of line, insert row 2, write XY starting in the last column of row 1
  and insert a character at (1,2). Write the HT or Q specified below.
  Receive CRLF at (2,2), then write Z at (4,1). In case 8 insert one
  additional character at (1,2) before resizing. Resize 4→2→4 or 4→5→4,
  then perform the final DCH or ECH. At width 80 use 80 As and Bs and
  resize 80→40→80 or 80→81→80. The retained display rows match the
  no-resize control.
- **Downward retirement (3).** Record `AAAABBBBCCCCDDDD\r\n`, change
  the first D to X, insert row 2 and replace row 4 (the Cs) with Ys.
  Scroll down one row twice in margins 3–4, reset the margins and restore
  D at (5,1). The scrolls emit `YYYY` and then the inherited `BBBB`.
  The display retains A on row 1 and D on row 5. In a separate run,
  replace the Bs on row 3 with Zs before either scroll.
- **Upward retirement (4, 5).** For case 4 record `AAAABBBBCCCC\r\n`,
  change the first A to X, insert row 2 and replace the Bs on row 3 with
  Ys. Scroll up one row twice in margins 2–3, reset the margins and
  restore A on row 1. For case 5 record four runs A/B/C/D, change the
  first D to X, insert row 4 and replace the As on row 1 with Ys. Scroll
  up one row twice in margins 1–2, reset the margins and restore D on row 5.
- **Grapheme restoration (6).** Record `BBBDAAAA\r\n`, change D to
  D + U+0301 at (1,4), insert row 2 and restore D alone. Before any
  further input, resize through half width or one column wider and back.

**Review results**

| Case | Final operation | Required bytes | Observed on `3A383ACC` | Previous version or other control |
| --- | --- | --- | --- | --- |
| 1. HT before the preparation CRLF | Receive HT three columns before the right edge (column 1 at width 4, 77 at width 80). After reflow use DCH there, then row-1 CRLF and two flushes. | `␠␠Y\r\n` → `BBBBZ` → `0` | `0` → `BBBBZ` → `␠␠`. A third flush emits `0`. At width 80 the second flush emits 78 spaces. | Previous DLL and both no-resize controls pass. |
| 2. Shift Q left | Place Q at (1,2). After reflow use DCH at (1,1), then row-1 CRLF and flush. | `QY\r\n` → `BBBBZ` | `Q␠Y\r\n` → `BBBBZ` | Previous DLL and both no-resize controls pass. |
| 3. Address the upper end after downward retirement | After Y and inherited B leave, receive CRLF on row 1 and flush. Also check the case with both departing rows fully replaced. | With inherited B, `AAAA\r\n` → `DDDD`. With two replacements, `\r\n` → `DDDD`. | `DDDD\r\n` → `0` in both runs. With inherited B a direct flush also drops A, emitting only `DDDD`. | With inherited B the previous DLL and one two-row scroll on the candidate pass. With two replacements, restoring D before the scrolls passes. The previous DLL emits the correct upper ending in this variant but drops the subsequent D body. |
| 4. The inserted blank leaves before a replacement | After the two upward scrolls emit `0` → `YYYY`, receive upper CRLF and flush. The remaining Cs belong to the later edit of the lower fragment. | `\r\n` → `CCCC` | `\r\n` → `0` | Both DLLs reproduce. Candidate with one two-row scroll, or restoration before the scrolls, passes. |
| 5. A third physical row survives in the upper fragment | After the two upward scrolls emit `YYYY` → `BBBB`, receive CRLF on row 5 and flush. Inherited B was submitted while C and D remained. | `DDDD\r\n` → `CCCC` | `0` → `CCCC` | Both DLLs reproduce. A single two-row scroll passes. |
| 6. Width changes immediately after restoring D | In fresh runs, receive upper CRLF or write Q in the independent inserted row and flush. | Upper CRLF → flush gives `\r\n` → `0`. Writing Q → flush gives `0` → `Q`. | `0` → `0` and `0` → `BBBDQAAAA`, respectively. | Both DLLs reproduce. Candidate passes if the resize precedes restoration or a silent cursor-position command completes the restoration before reflow. |
| 7. Erase Q | Place Q in the penultimate column. After reflow use ECH there, then row-1 CRLF and flush. | `Y\r\n` → `BBBBZ` | `␠␠␠Y\r\n` → `BBBBZ` (79 leading spaces at width 80). | Both DLLs reproduce. Both no-resize controls pass. |
| 8. Undo a shift of Q | Place Q in the penultimate column and perform the extra ICH described above. After reflow use DCH at (1,1) to put Q back, then row-1 CRLF and flush. | `0` → `BBBBZ` | `␠␠Q␠Y\r\n` → `BBBBZ`. This repeats the upper record already written during setup. | Both DLLs reproduce. Both no-resize controls pass. |

**Expected-output matrix**

Each column starts from a fresh run. For the reflow cases, the upper and
lower CRLF targets are rows 1 and 3. For retirement, they are rows 1 and 5
in case 3, rows 1 and 4 in case 4, and rows 3 and 5 in case 5. For the
grapheme they are rows 1 and 3. Outputs after a CRLF include the following
flush. Every subsequent flush without further input must emit zero bytes.

| State immediately before the next operation | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 1. Shortened tab leaves two spaces before Y | `␠␠YBBBBZ` | `␠␠Y\r\n` → `BBBBZ` | `BBBB\r\n` → `␠␠YZ` |
| 2. Q shifts against Y | `QYBBBBZ` | `QY\r\n` → `BBBBZ` | `BBBB\r\n` → `QYZ` |
| 3. Downward scroll submits an inherited B row | `AAAADDDD` | `AAAA\r\n` → `DDDD` | `DDDD\r\n` → `AAAA` |
| 3. Downward scroll submits two fully replaced rows of the lower fragment | `DDDD` | `\r\n` → `DDDD` | `DDDD\r\n` → `0` |
| 4. Upward scroll submits an independent blank and the replacement from the lower fragment | `CCCC` | `\r\n` → `CCCC` | `CCCC\r\n` → `0` |
| 5. Upward scroll submits inherited B while C and D survive | `CCCCDDDD` | `CCCC\r\n` → `DDDD` | `DDDD\r\n` → `CCCC` |
| 6. The original D is restored before any part of its revision is submitted | `0` | `\r\n` → `0` | `0` → `0` |
| 6 control. The edited D + U+0301 is redrawn identically | `BBBD́AAAA` | `BBBD́\r\n` → `AAAA` | `AAAA\r\n` → `BBBD́` |
| 7. Q is erased and Y remains | `YBBBBZ` | `Y\r\n` → `BBBBZ` | `BBBB\r\n` → `YZ` |
| 8. Q and its original recorded ending are restored | `BBBBZ` | `0` → `BBBBZ` | `BBBB\r\n` → `Z` |

#### Partial scroll direction, archived restoration and replacement of a wide cell

Review 112 compares Windows x64 Release `2AFC702D` with `3A383ACC`.
Use fresh normal-screen Text recordings, 24 rows and enough scrollback to
retain resized content. The tables give bytes at width 4. Each condition
also reproduces at width 80. Positions are one-based, `0` means zero
bytes, `␠` denotes an ASCII space and an arrow separates successive
outputs. A new CRLF on an empty inserted row owns its own ending.

**Preparations.** In cases 1–5 record the full-width letter runs listed
below as one wrapped line followed by CRLF. Change the first cell of the
specified run to X before inserting the blank row or rows. Apply the
replacements after insertion. Set the indicated inclusive scroll margins,
perform the scrolls, reset the margins and restore X to the original
letter on its surviving row. Upper and lower identify the CRLF targets
used in the matrix.

| Case | Recorded runs and edit before insertion | Insertion and subsequent edits | Scroll and restore | Upper / lower |
| --- | --- | --- | --- | --- |
| 1 | A/B/C/D, edit D | Insert row 2. Replace B on row 3 with Zs and C on row 4 with Ys. | Scroll up one row twice in 3–4. Restore D on row 5. | 1 / 5 |
| 2 | A/B/C, edit C | Insert row 2. Replace B on row 3 with Ys. | Scroll up two rows at once in 2–3. Restore C on row 4. | 1 / 4 |
| 3 | A/B/C/D, edit A | Insert two rows at row 2. Replace B on row 4 with Ys. Change only the first C on row 5 to lowercase y. | Scroll up one row three times in 3–5. Restore A on row 1. | 1 / 6 |
| 4 | A/B/C, edit C | Insert row 2. Replace A on row 1 with Ys. | Scroll up one row three times in 1–3. Restore C on row 4. | 1 (new blank) / 4 |
| 5 | A/B/C, edit C | Insert row 3. Replace B on row 2 with Ys. | Scroll down one row twice in 1–2. Restore C on row 4. | 1 (new blank) / 4 |

For **case 6**, record `BBBDAAAA\r\n`, change the D at (1,4) to
D + U+0301, insert row 2 and restore D alone. Decrease the height from 24
to 23, receive CUP (1,1) while D is in scrollback, then restore height 24.
The upper and lower ends are rows 1 and 3. A half-width round trip with
CUP at the narrow width also reproduces when the D row enters scrollback.

For **case 7**, record `AAAABBBB\r\n`, erase from (1,1) to the end of
line, insert row 2, write XY starting at (1,4), and insert one character
at (1,2). Write the two-column character 界 at (1,2), receive CRLF at
(2,2) and write Z at (4,1). Resize through half width or one column wider
and back. Overwrite the leading cell of 界 at (1,2) with Q or one literal
space. The upper and lower ends are rows 1 and 3. At width 80 begin XY
in column 80 and keep 界 and its replacement in column 2.

**Review results**

| Case | Operation | Required bytes | Observed on `2AFC702D` | Comparison |
| --- | --- | --- | --- | --- |
| 1. Two fully replaced rows | Retire Z and Y, restore D, receive lower CRLF and flush. | `ZZZZ` → `YYYY` → `DDDD\r\n` → `0` | `ZZZZ` → `YYYY` → `0` → `0` | Previous DLL passes. One upward two-row scroll or two downward one-row scrolls preserves D on the candidate. |
| 2. An inserted blank and the replacement in the lower fragment | Retire both rows at once, restore C, receive lower CRLF and flush. | `YYYY` → `CCCC\r\n` → `0` | `YYYY` → `0` → `0` | The previous DLL passes the two-row upward scroll. Restoring C before retirement also passes. A two-row downward scroll on the candidate loses C. Two single downward scrolls preserve C but incorrectly emit it on upper CRLF on both DLLs. |
| 3. Only part of the departing C row was replaced | After retirement yields `0` → `YYYY` → `yCCC`, restore A, receive upper CRLF and flush. | `AAAA\r\n` → `DDDD` | `\r\n` → `DDDD` | The previous DLL emits `AAAA\r\n` → `0`. The loss of A is new. One three-row upward scroll and three single downward scrolls give the correct surviving bodies. |
| 4. An inherited row leaves after an independent blank | Observe all three upward retirements, then lower CRLF and flush. | `YYYY` → `0` → `BBBB` → `CCCC\r\n` → `0` | `YYYY` → `0` → `0` → `0` → `0` | Both DLLs lose the B row at retirement and the C row at finalization. A single three-row scroll yields `YYYYBBBB` and retains C. |
| 5. An inherited row has already been written | After the single downward scrolls yield `YYYY` → `AAAA`, restore C and receive lower CRLF. | `CCCC\r\n` → flush `0` | `0` → flush `0` | Both DLLs reproduce. A two-row downward scroll emits `AAAAYYYY` in display order and preserves the lower revision. |
| 6. Restoration is interrupted while the source row is archived | Receive upper CRLF and flush. In a fresh run, write Q on the inserted row and flush. | `\r\n` → `0`, or `0` → `Q` | `0` → `0`, or `0` → `BBBDQAAAA` | The supplementary height-only case from review 111 still fails on both DLLs. The candidate passes the original round trip without intervening CUP, and passes with CUP when the source stays visible. |
| 7. Overwriting the leading half of a wide character | Receive upper CRLF after overwriting 界 with Q. Repeat with one received space. | `␠QY\r\n` or `␠␠Y\r\n`, then `BBBBZ` | `␠Q␠Y\r\n` or `␠␠␠Y\r\n`, then `BBBBZ` | Both DLLs add one space at the old trailing cell after reflow. Omitting the resize gives the required bytes, with the same 24 display rows. |

**Expected-output matrix**

Each cell starts a fresh run after the specified preparation. In cases 1
and 2, the later replacement shortened the lower fragment and its surviving
body is still due. In cases 3–5, retiring inherited cells commits the
pre-split revision. Reversing scroll direction may change the order in
which rows leave, but the bytes actually retired determine which bodies
remain due. Every second flush without intervening input emits zero bytes.

| State before submission | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 1. Replacements have left and lower D remains | `DDDD` | `\r\n` → `DDDD` | `DDDD\r\n` → `0` |
| 2. The independent blank and the fully replaced B have left | `CCCC` | `\r\n` → `CCCC` | `CCCC\r\n` → `0` |
| 3. Surviving C cells in `yCCC` were recorded at retirement | `AAAADDDD` | `AAAA\r\n` → `DDDD` | `DDDD\r\n` → `AAAA` |
| 4–5. An inherited row left, row 1 is blank and C remains | `CCCC` | `\r\n` → `CCCC` | `CCCC\r\n` → `0` |
| 6. Restored D, including a temporary stay in scrollback | `0` | `\r\n` → `0` | `0` → `0` |
| 6 control. Repaint the complete edited D + U+0301 | `BBBD́AAAA` | `BBBD́\r\n` → `AAAA` | `AAAA\r\n` → `BBBD́` |
| 7. Q replaces 界 at its leading cell | `␠QYBBBBZ` | `␠QY\r\n` → `BBBBZ` | `BBBB\r\n` → `␠QYZ` |
| 7. A received space replaces 界 at its leading cell | `␠␠YBBBBZ` | `␠␠Y\r\n` → `BBBBZ` | `BBBB\r\n` → `␠␠YZ` |

For case 6, writing Q on the independent inserted row emits zero bytes.
The next flush must emit `Q` after restoring D, or `BBBD́QAAAA` after
redrawing the full edited grapheme. For case 7, prepare the two cells
with ASCII X and a received space in place of 界. Replacing X with Q then
correctly leaves that space in the upper record, `␠Q␠Y\r\n`. Writing Q
over the trailing half of 界 instead gives `␠␠QY\r\n`.

#### Which surviving fragment owns an edit or a received ending

Review 113 compares Windows x64 Release `DA8A8F82` with `2AFC702D`.
All seven review 112 cases pass. Use fresh normal-screen Text recordings
with 24 rows and sufficient scrollback. Each letter run fills one original
row. Examples give width-4 bytes unless a width is specified. `0` means
zero bytes, `␠` means one ASCII space and arrows separate operations.

**Partial-scroll preparations.** Record the indicated runs as one wrapped
line followed by CRLF. Change the first cell of the named run to X, insert
one row with IL, then apply the listed replacements. Set the inclusive
scroll margins, perform one-row scrolls unless a count is specified,
reset the margins and restore X to its original letter. The restored
letter and both CRLF targets use the final screen coordinates.

| Case | Original runs and first edit | Insertion and later replacement | Scroll and restore | Upper / lower |
| --- | --- | --- | --- | --- |
| 1a | A/B, edit B | Insert row 2 and replace A on row 1 with Ys. | Scroll down twice in 1–2. Restore B on row 3. | 1 (new blank) / 3 |
| 1b | A/B/C, edit C | Insert row 3 and replace B on row 2 with Ys. | Scroll down twice in 2–3. Restore C on row 4. | 1 / 4 |
| 2 | A/B/C/D, edit C | Insert row 2 and replace B on row 3 with Ys. | Scroll down twice in 2–3. Restore C on row 4. C and D still share a soft wrap. | 1 / 5 |
| 3a | A/B/C/D, edit D | Insert row 2. Replace A on row 1 with Zs and B on row 3 with Ys. | Scroll up three times in 1–3. Restore D on row 5. | 1 (new blank) / 5 |
| 3b | A/B/C/D, edit D | Insert row 3. Replace B on row 2 with Zs and C on row 4 with Ys. | Scroll up three rows at once in 2–4. Restore D on row 5. | 1 / 5 |
| 4 | A/B/C/D, edit D | Insert row 3. Replace C on row 4 with Ys, leaving B intact. | Scroll down three times in 2–4. Restore D on row 5. | 1 / 5 |

**Archive and reflow preparations**

- **5.** Record `BBBDAAAA\r\n`, change D at (1,4) to D + U+0301,
  insert row 2 and restore D alone. Reduce the height from 24 to 23.
  While D is archived, the inserted blank is at (1,1) and the lower
  A fragment starts at (2,1). Run the next recording operation before
  restoring height 24. A half-width resize that archives D also reproduces.
- **6.** Use the preceding review's wide-character preparation through
  the write of Z, with 界 at (1,2), upper Y on the wrap and B on row 3.
  Insert one extra character at (1,2), round-trip the width through half
  width or one column wider, then write 界 again at (1,2). A second
  reproduction widens by one, overwrites 界 with Q and then with 界 again
  while wide, and restores the width. Each ends with the same display as
  the recorded original.
- **7.** In that same preparation, initially write narrow Q at (1,2).
  After writing Z, receive HT at (1,2) at the original width. Widen by
  one column, write 界 at (1,3) while wide, then return to the original
  width. Compare the same writes at a constant width.

**Review results**

| Case | Operation and required output | Candidate output | Control and version comparison |
| --- | --- | --- | --- |
| 1. Upper replacement reopens the recorded lower end | In 1a, retirement gives `0` → `YYYY`. After restoring B, lower CRLF → flush must give `0` → `0`. In 1b the upper prefix A remains due, so direct flush must give `AAAA`. | 1a emits `BBBB\r\n` → `0`. 1b flushes `CCCC`, omitting A and replaying C. | Previous DLL passes 1a and omits both runs in 1b. One counted two-row scroll passes both cases. In 1a, leaving one original A makes retirement `YYYA` and correctly makes `BBBB\r\n` due. |
| 2. Restoring the first of two surviving physical rows | After retirement produces `YYYY` → `0`, lower CRLF → flush must give `CCCCDDDD\r\n` → `0`. | `DDDD\r\n` → `0`. Direct flush also loses C. | On the previous DLL the same serial downward scroll preserves C on lower CRLF and direct flush, though upper CRLF wrongly takes the lower body. Both versions already lose C with an upward scroll. Restoring C before retirement passes on the candidate. |
| 3. Replacements on both sides of the inserted blank | In 3a, after serial retirement `ZZZZ` → `0` → `YYYY`, direct flush must give `CCCCDDDD`. In 3b the earlier edits shortened both fragments, so direct flush must give `AAAADDDD`. | 3a gives `0`. 3b gives only `AAAA`. | Both DLLs reproduce. A counted upward scroll passes 3a. Three single downward scrolls pass 3b. Restoring D before the scrolls passes both. |
| 4. An inherited B row leaves last | The three retirements must emit `YYYY` → `0` → `BBBB`. Upper CRLF → flush must then give `AAAA\r\n` → `DDDD`. | Retirement gives `YYYY` → `0` → `0`. Upper CRLF → flush gives `DDDD\r\n` → `0` even though row 1 still displays A. | The previous DLL also drops B and emits `\r\n` → `DDDD` on upper CRLF and flush. Routing D to the upper ending is new. One counted downward scroll retires `BBBBYYYY` in display order and preserves both surviving ends. |
| 5. Submission while the restored D is archived | In separate runs, write Q on the inserted row and flush, or write Z over the first lower A and flush. Required bodies are `Q` and `ZAAA`. If a lower CRLF submits `ZAAA\r\n` first, the next flush must be empty. | Flush gives `BBBDQAAAA` or `BBBDZAAA`. After the lower CRLF, flush gives `BBBD`. | Both DLLs reproduce at widths 4 and 80. The candidate passes if the original geometry is restored before submission. Cursor positioning alone followed by flush while archived correctly emits zero bytes. |
| 6. A wide-cell edit is fully undone | After writing 界 again, the unchanged upper CRLF must emit `0`, followed by flush `BBBBZ`. | `␠界␠Y\r\n` → `BBBBZ` after ICH and reflow. At width 80, widening first and undoing Q while wide inserts 77 spaces between 界 and Y in the duplicate record. | Both DLLs reproduce at widths 4 and 80. Both no-resize controls and doing the two overwrites after returning to the original width preserve coverage. |
| 7. Wide-cell overwrite within the span of a received HT | At width 80 the upper record must be `␠Q界` followed by four spaces and `Y\r\n`. | Both DLLs put 76 spaces between 界 and Y. The displayed rows match. | Omitting HT or keeping width 80 passes. The same operations at width 4 correctly give `␠Q界Y\r\n` on both DLLs. |

**Expected-output matrix**

Each column starts a fresh run. Upper and lower mean the rows in the
preparation table, or rows 1 and 3 after restoring the geometry in cases
5–7. Case 5 also gives the bytes due while the source is still archived.
At width 80 in case 7, `U` is `␠Q界`, four ASCII spaces and `Y`,
and `B₈₀` is 80 Bs. A second flush without new input is empty.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 1a. All departed upper cells were replaced | `0` | `\r\n` → `0` | `0` → `0` |
| 1a control. One inherited A was submitted | `BBBB` | `\r\n` → `BBBB` | `BBBB\r\n` → `0` |
| 1b. A remains after the upper replacement leaves | `AAAA` | `AAAA\r\n` → `0` | `0` → `AAAA` |
| 2, 3a. The independently shortened lower body spans C/D | `CCCCDDDD` | `\r\n` → `CCCCDDDD` | `CCCCDDDD\r\n` → `0` |
| 3b, 4. Both surviving bodies A and D are due | `AAAADDDD` | `AAAA\r\n` → `DDDD` | `DDDD\r\n` → `AAAA` |
| 5. D restored and Q written to the independent blank | `Q` | `\r\n` → `Q` | `0` → `Q` |
| 5. D restored and lower A changed to Z | `ZAAA` | `\r\n` → `ZAAA` | `ZAAA\r\n` → `0` |
| 5. The revised lower body and its CRLF were already submitted | `0` | `\r\n` → `0` | `0` → `0` |
| 6. The recorded wide glyph and its ending were restored | `BBBBZ` | `0` → `BBBBZ` | `BBBB\r\n` → `Z` |
| 7. Four spaces remain after 界 at width 80 | `U` + `B₈₀` + `Z` | `U` + `\r\n` → `B₈₀` + `Z` | `B₈₀` + `\r\n` → `U` + `Z` |

#### Text output after successive scrolls, archived edits and cell erasure

Review 114 compares Windows x64 Release `A3FABF12` with `DA8A8F82`.
All seven Review 113 reproductions pass on the candidate. The cases below
use a fresh normal screen, Text recording, 24 initial rows, sufficient
history and widths 4 and 80. Examples show four-column output unless
specified. `0` denotes zero bytes, `␠` a received or serialized ASCII space.
An arrow separates successive operations. SU scrolls up and SD scrolls down.

**Reproductions and results**

| P2 | Preparation and operation | Candidate output and version comparison |
| --- | --- | --- |
| 1. Lower replacements leave in successive upward scrolls | Record `AAAABBBBCCCCDDDD\r\n`, change the first D on row 4 to X, insert row 2 and replace all of B on row 3 with Ys. On row 4 replace all of C with Zs (1a) or only its first cell with y (1b). Scroll up one row three times in margins 2–4, reset the margins and restore D on row 5. | Retirement is correct, `0` → `YYYY` → `ZZZZ` or `yCCC`. Direct flush then emits `0` in both cases. The prior DLL and one counted SU on the candidate give `DDDD` in 1a and `AAAADDDD` in 1b. The inherited Cs in `yCCC` commit the pre-split edit, making A due as well. |
| 2. Replacements on opposite sides of a blank leave in a downward scroll | Record the same four runs, change the first D to X, insert row 3, replace B on row 2 with Zs and C on row 4 with Ys. Scroll down three rows in margins 2–4, reset the margins and restore D on row 5. | Three single SDs retire `YYYY` → `0` → `ZZZZ`. Flush then emits only `AAAA`. The prior DLL gives `AAAADDDD` and both addressed ends work. One counted SD on the candidate retires `ZZZZYYYY` in display order and flushes both bodies, but CRLF on **either** end emits `AAAADDDD\r\n` and leaves nothing to flush. The prior counted SD already lost D. Three single SUs on the candidate preserve both ends. |
| 3. A restored grapheme and the inserted blank are both in history | Record `BBBDAAAA\r\n`. Write D + U+0301 at (1,4), insert row 2 and write D alone at (1,4). Reduce height from 24 to 22, then put Z over the first visible A at (1,1). | Both DLLs flush `BBBDZAAA` instead of `ZAAA`. Lower CRLF correctly emits `ZAAA\r\n`, but the following flush repeats `BBBD`. Returning to height 24 before the first submission passes. The candidate also passes at height 23 with just D's row in history. |
| 4. The upper edit is still pending while the visible lower edit is undone | Record the same two runs, change D to X, insert row 2 and reduce height from 24 to 23. Change the first visible lower A on row 2 to Z and back to A. Leave X unchanged. | Both DLLs flush only `BBBX`, and lower CRLF emits zero bytes. With constant height they flush `BBBXAAAA` and the lower CRLF emits `AAAA\r\n`. Returning to height 24 after undoing Z still leaves A missing. |
| 5. A wide character is restored while the screen is wider | Use the cell preparation below with 界. Insert another character at (1,2) with ICH, widen by one, write 界 at (1,2) and restore the width. | Both DLLs resubmit a finalized upper record. The candidate gives `␠界␠Y\r\n` instead of `0`. Writing 界 **after** returning to the original width passes on the candidate. A genuine edit also exposes the stray space on both DLLs. Start with 界 + U+0301, insert at (1,2), halve and restore the width, then write 界. The required upper body is `␠界Y` and the actual body is `␠界␠Y`. |
| 6. ECH erases a received space next to Q | Use the cell preparation with Q followed by one received space. Widen by one, erase one character at (1,3) with ECH and restore the width. | Both DLLs lose the updated upper body. Upper CRLF emits `0` instead of `␠QY\r\n`. Starting with QR instead leaves an extra space in that record. The constant-width controls for both spellings emit `␠QY\r\n`. |
| 7. ECH erases the last cell crossed by a received HT | Use the cell preparation with Q. After Z, receive HT at (1,2), widen by one, use ECH at (1,8) for width 80 or (1,3) for width 4, then restore the width. | Both DLLs leave six spaces between Q and Y at width 80. The constant-width control emits five. At width 4 both resubmit `␠Q␠Y\r\n` on upper CRLF instead of `0`. Omitting HT passes at both widths. |

For cases 5–7, record a full row of As followed by a full row of Bs and
CRLF. Erase row 1 from column 1 through its end, insert row 2, write XY
starting at the last column on row 1, then insert one character at (1,2)
with ICH. At (1,2) write the indicated initial spelling. Receive CRLF at
(2,2) and write Z at (4,1). The upper and lower endings are on rows 1 and
3. All 24 final display rows for each example match its constant-width
control. At width 80 in cases 3–4, place D or X in column 80 and use a
full lower row of As.

**Expected-output matrix**

Each column starts from the same preparation in a fresh session. For
cases 3–4 only the upper CRLF column restores height 24 first so that
the upper end can be addressed. In cases 1–2 the upper/lower ends are
rows 1/5. `B` in cases 5–7 means one full row of Bs. `U` in case 7 at
width 80 means one space, Q, five spaces and Y. Concatenation adds no
bytes between terms. A further flush in every column emits zero bytes.

| State at first submission after the preparation | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 1a. Both replacements left, the shortened D is due | `DDDD` | `\r\n` → `DDDD` | `DDDD\r\n` → `0` |
| 1b. Inherited Cs left, or 2. Both fragments were independently shortened | `AAAADDDD` | `AAAA\r\n` → `DDDD` | `DDDD\r\n` → `AAAA` |
| 3. The restored D already has body coverage | `ZAAA` | `\r\n` → `ZAAA` | `ZAAA\r\n` → `0` |
| 4. X and the revision inherited by the lower As are pending | `BBBXAAAA` | `BBBX\r\n` → `AAAA` | `AAAA\r\n` → `BBBX` |
| 5. The original wide glyph and its ending were restored, or 7 at width 4 | `B` + `Z` | `0` → `B` + `Z` | `B` + `\r\n` → `Z` |
| 5. Removing the combining mark genuinely changed the glyph | `␠界Y` + `B` + `Z` | `␠界Y\r\n` → `B` + `Z` | `B` + `\r\n` → `␠界YZ` |
| 6. The received space was erased | `␠QY` + `B` + `Z` | `␠QY\r\n` → `B` + `Z` | `B` + `\r\n` → `␠QYZ` |
| 7 at width 80. Five expanded HT spaces remain | `U` + `B` + `Z` | `U` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `U` + `Z` |

#### Recording between scrolls and across archived wrap continuations

Review 115 compares Windows x64 Release `D2750187` with `A3FABF12`. The
seven Review 114 reproductions pass at widths 4 and 80. The following
cases use normal-screen Text recording and enough scrollback to retain
the specified history. The byte examples use four columns and 24 initial
rows unless specified. `0` means zero bytes and `␠` means an ASCII space.

**Findings**

| P2 | Reproduction | Result and control |
| --- | --- | --- |
| 1. Visible edits search archived split boundaries on each restoration | Keep an 80-column, 24-row screen and a 100,000-row history limit. Record 79 Bs, D and 80 As followed by CRLF. Change D to X. At row 2 insert 20 lines and scroll the entire screen up by 20, repeating to accumulate inserted rows in history. Scroll by 21 on the last pass to expose A on row 1. Time one receive of 64 pairs of `CUP(1,1) Z` and `CUP(1,1) A` (896 bytes, within the managed 1,024-byte batch). | Candidate native receive medians over seven trials were 0.50, 4.91, 24.81, 166.64 and 258.63 ms at 480, 4,800, 24,000, 62,400 and 96,000 inserted rows. The old DLL took 0.28 ms at 96,000. The candidate correctly flushes both 80-byte bodies once. The old DLL misses the lower body. |
| 2. Undo of D between single scrolls drops one pending body | Use the four-run preparation below, with the temporary edit on D. Scroll once in margins 2–4, restore D on row 5, then scroll twice more in the same direction. | At width 4 the candidate flushes only `AAAA` after upward scrolls and only `DDDD` after downward scrolls. Both shortened bodies are due. Restoring D before all three scrolls or after them passes on the candidate. The prior DLL gives only A in the upward case and zero bytes in the downward case. |
| 3. Undo of A after both replacements leave drops pending bodies | Use the same preparation with the temporary edit on A. Restore A on row 1 after three single scrolls. | Both DLLs flush zero bytes after upward scrolls and only `DDDD` after downward scrolls. Restoring A before scrolling passes on both. In the failing upward case the retirements correctly emit `ZZZZ`, `0`, `YYYY` and rows 1 and 5 still display A and D. |
| 4. Two fully replaced upper rows reopen the finalized lower end | Record `AAAABBBBCCCC\r\n`, change the first C to X, insert row 3, then replace rows 1 and 2 with Zs and Ys. Scroll down one row twice in margins 1–2, then restore C on row 4. | Both DLLs correctly retire `YYYY` then `ZZZZ`, but flush `CCCC` again. Lower CRLF emits `CCCC\r\n` instead of `0`. One counted downward scroll preserves coverage. Leaving a single original A in the retiring Z row makes `CCCC\r\n` genuinely due. |
| 5. A restored source has another archived row before the split | Record `BBBDKKKKAAAA\r\n`, change D to D + U+0301, insert row 3, then restore D. Shrink height 24→22 and change the first visible lower A on row 2 to Z. | Both DLLs flush `BBBDKKKKZAAA`; only `ZAAA` is due. Lower CRLF correctly emits `ZAAA\r\n`, then flush repeats `BBBDKKKK`. Growing from 22 to 23 before the lower edit passes on the candidate. |
| 6. The edited source and the archived split boundary are on different rows | Record the same three runs, change D to X, insert row 3, leave X in place and shrink 24→22. On visible row 2 change A to Z and back to A. | Both DLLs flush only `BBBXKKKK` and lower CRLF emits `0`. The inherited `AAAA` revision remains due. Returning to 24 rows after the undo still loses it. The candidate passes when the lower edit is made at height 23. |
| 7. Erasing a shifted received space suppresses an updated upper record | Start with the cell preparation from Review 114, using a single received ASCII space at (1,2) as the initial spelling. After Z, insert a character at (1,2) so the space moves to column 3. Widen by one column, erase that space with ECH at (1,3), then restore the width. | Upper CRLF emits zero bytes instead of `Y\r\n`. The old DLL emits `␠␠␠Y\r\n`; the loss of Y and its ending is new. Erasing before widening or after restoring the width passes on both DLLs. |
| 8. Erasing the trailing cell of a wide glyph retains padding | Use the same cell preparation with 界. After Z, widen by one column, use ECH at (1,3) on the trailing cell of 界, then restore the width. | The candidate emits `␠Y\r\n` on upper CRLF, the prior DLL emits `␠␠␠Y\r\n` and the constant-width control emits `Y\r\n`. The final 24 display rows agree. |

For cases 2–3, record `AAAABBBBCCCCDDDD\r\n`, change the first D or A
to X, insert one blank at row 3, replace B on row 2 with Zs and C on row 4
with Ys. Rows 1 and 5 survive throughout. Each replacement edits its own
fragment after the split, so restoring the earlier X leaves both shortened
bodies due. In case 4 only the upper side was edited after the split and
every cell it retired was a replacement. Restoring X therefore recovers
the recorded coverage of the lower C body and its original ending.

**Expected-output matrix**

Each column starts a fresh session. Direct flush and lower CRLF in
cases 5–6 occur at height 22; the upper CRLF is addressed to row 2
after returning to height 24. In cases 7–8, `B` is one full row of Bs,
and the upper and lower endings are on rows 1 and 3. A second flush
without intervening input always emits zero bytes.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 2–3. Both shortened bodies still have unrecorded text | `AAAADDDD` | `AAAA\r\n` → `DDDD` | `DDDD\r\n` → `AAAA` |
| 4. Every departed cell was replaced; lower C and its ending remain recorded | `0` | `\r\n` → `0` | `0` → `0` |
| 4 control. One original A was submitted before restoring C | `CCCC` | `\r\n` → `CCCC` | `CCCC\r\n` → `0` |
| 5. D was restored; only the lower Z is a new edit | `ZAAA` | `\r\n` → `ZAAA` | `ZAAA\r\n` → `0` |
| 6. X and the lower revision inherited at the split remain pending | `BBBXKKKKAAAA` | `BBBXKKKK\r\n` → `AAAA` | `AAAA\r\n` → `BBBXKKKK` |
| 7–8. Erasure leaves Y as the upper body | `Y` + `B` + `Z` | `Y\r\n` → `B` + `Z` | `B` + `\r\n` → `YZ` |

In case 1 the measured receive emits zero bytes. The first flush must
emit 79 Bs, X and 80 As in that order (160 bytes), and the next flush
must emit zero bytes. The timing covers native receive only.

#### Height-only resize, undo during scroll, and restoration after reflow

Review 116 compares Windows x64 Release `95775E8E` with `D2750187`.
All eight [Review 115 reproductions](https://github.com/TabTty/TabTty/issues/271#issuecomment-7450064655)
pass on the candidate under their original conditions. The matrix below applies
the accepted Text rules to adjacent cases. Each submission column starts a fresh
session. `0` means zero bytes, `␠` one ASCII space, and `w` the original
width. Unless indicated, examples show width 4 and also reproduce with each
full row extended to width 80.

**Review findings**

| ID | Condition | Observed result |
| --- | --- | --- |
| 1 · P1 | In an ordinary Telnet session with recording off, receive `A\r\n` 23 times at 80×24, then resize to 80×8. | New regression. `TerminalSession.ResizeAsync` throws `InvalidDataException` during charge reconciliation. At the public ABI with a 1,000-row limit, the primary model reports 441,176 bytes required, then charges 441,448 after success. The receive-only model reports 441,366 then 441,638. The old DLL and a blank screen pass. |
| 2 · P2 | Charge the new archived recording-end index when its first key is inserted and when its last key is removed. | `History` charges four machine words per live key. On the release toolchain a counting allocator measured 104 bytes for a one-key `BTreeSet<usize>` against 32 charged, and 104 retained after removing that key against zero charged. This measures the index allocation in isolation. |
| 3 · P2 | Record `AAAABBBBCCCC\r\n`, change the first A to X, insert row 3 and overwrite row 2 with Zs. In margins 2–3, scroll down once, restore A on row 1, then scroll down once more. | New regression. The two scrolls emit zero bytes and `ZZZZ`. A direct flush then repeats the untouched lower body, giving `AAAACCCC`. The old DLL emits only `AAAA`. |
| 4 · P2 | Vary when A is restored and how many rows remain wrapped. (a) Extend case 3 with a fourth run D, scroll two rows in one SU or SD and then restore A. (b) Also replace C on row 4 with Ys, scroll up once in margins 2–4, restore A, then scroll up twice more. (c) Instead insert row 4, overwrite C on row 3 with Zs, scroll up twice in margins 3–4 and restore A. | In (a) direct flush loses `AAAA`. In (b) it emits `AAAA` and loses `DDDD`. In (c) it emits only `BBBB` from the surviving wrapped `AAAABBBB`. The prior DLL also loses pending text. |
| 5 · P2 | Record `AAAABBBBCCCC\r\n`, change the first C to X, insert row 3, overwrite rows 1 and 2 with Zs and Ys, then scroll down three times in margins 1–3 and restore C on row 4. | Both DLLs correctly retire zero bytes, `YYYY`, then `ZZZZ`, but a direct flush repeats `CCCC`. One counted three-row SD preserves the covered lower body. |
| 6 · P2 | Record `BBBDAAAA\r\n`, change D to D + U+0301, then insert row 2. In one receive overwrite the accented D with Z and repaint D + U+0301 at the same position. | On both DLLs direct flush loses the lower `AAAA`, and lower CRLF emits zero bytes. The original pre-split edit still exists. Omitting Z or using ASCII X for the edited spelling passes. |
| 7 · P2 | Start with D + U+0301 already recorded in case 6. Change it to D + U+0308, insert row 2, write bare D over the edited cluster, shrink height 24→22, then receive U+0301 without moving the cursor. Change the first visible lower A to Z. | Both DLLs repeat the upper `BBBD́` on direct flush and after lower CRLF. Receiving the acute accent before shrinking, or growing back before the lower edit, passes. |
| 8 · P2 | Use the cell preparation below with 界 at (1,2). Widen by one, erase its trailing cell at (1,3), repaint the original 界 before any submission and return to the original width. The repaint may also occur after returning. | New regression. Upper CRLF emits `␠界Y\r\n`. The prior DLL emits zero bytes. Restoring a shifted received ASCII space or Q also reopens the upper record. |
| 9 · P2 | In the same preparation put Q at (1,w). Widen by one, erase Q at its original column, then return to width w. | Both DLLs emit w extra spaces before Y. Erasing before widening produces `Y\r\n` on upper CRLF. |
| 10 · P2 | Put 界R at (1,1), widen by one, overwrite 界 with Q on row 1 and return. Also test 80×24→40×28→80×24, with the same overwrite while narrow. | Both DLLs move the required space between Q and R. At width 4, widening gives `QR␠Y`. After the 80-column narrowing case, CRLF on display row 3 (Bs) records `Z\r\n` from the following row. The final display rows match the constant-width control. |

For cases 8–10, record a full row of As followed by a full row of Bs and CRLF.
Erase row 1 from column 1 to its end, insert row 2, write XY starting at
(1,w), insert one character at (1,2) with ICH, then write the indicated
initial spelling. Receive CRLF at (2,2) and write Z at (4,1). For the
shifted-space variant of case 8, insert one character at (1,2) after Z,
erase the shifted space while wider, and repaint the space at (1,2).

**Expected-output matrix**

Here `U` means `BBBD` followed by U+0301, `B` means one full row of Bs,
and `V` means `Q␠RY`. A plus sign means byte concatenation. Reset scroll
margins before addressing the surviving rows. In case 7, submit the upper
CRLF after growing back to height 24. For cases 8–10 the upper and lower
CRLF target display rows 1 and 3. A second flush without input emits zero bytes.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 3, 4a. Only shortened A remains due | `AAAA` | `AAAA\r\n` → `0` | `0` → `AAAA` |
| 4b. Both sides were independently shortened | `AAAADDDD` | `AAAA\r\n` → `DDDD` | `DDDD\r\n` → `AAAA` |
| 4c. Shortened upper body still spans A and B | `AAAABBBB` | `AAAABBBB\r\n` → `0` | `0` → `AAAABBBB` |
| 5. Every retired upper cell was replaced, lower C is covered | `0` | `\r\n` → `0` | `0` → `0` |
| 6. Edited upper spelling survives, lower inherited revision is pending | `U` + `AAAA` | `U` + `\r\n` → `AAAA` | `AAAA\r\n` → `U` |
| 7. Archived source was restored, only lower Z is new | `ZAAA` | `\r\n` → `ZAAA` | `ZAAA\r\n` → `0` |
| 8. Upper body and ending restored before submission | `B` + `Z` | `0` → `B` + `Z` | `B` + `\r\n` → `Z` |
| 9. Only Y survives the upper erasure | `Y` + `B` + `Z` | `Y\r\n` → `B` + `Z` | `B` + `\r\n` → `YZ` |
| 10. The unmodified R stays at column 3, display row 3 still holds B | `V` + `B` + `Z` | `V` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `V` + `Z` |

For cases 1–2, reserve capacity for newly archived recording ends before
moving rows and account for the retained index allocation through its lifetime.
After a successful resize each model's charge must fit its admitted amount.
Preserve the fast archived-boundary lookup. At 96,000 archived gap rows the
seven-trial median for the Review 115 receive was 437.79 ms on the old DLL
and 0.439 ms on the candidate. Each first flush emitted 160 bytes and each
second flush emitted zero bytes.

#### Height reduction with revised rows, partial scrolls, and reflow across occupied cells

Review 117 compares Windows x64 Release `0F8B3ECB` with `95775E8E`.
The candidate passes all ten original [Review 116 cases](https://github.com/TabTty/TabTty/issues/271#issuecomment-7450611702).
In particular, shrinking the recording-disabled session succeeds and the
recording-end index charge now equals its allocation at creation, through
insertion and removal, and until drop. Each finding below reproduces on both DLLs.

**Review findings**

| ID | Reproduction | Observed result |
| --- | --- | --- |
| 1 · P1 | Enable file-backed Text recording in an 80×24 Telnet session with a 1,000-row limit. Receive `A\r\n` 23 times, write X at column 1 of rows 1 through 16, then call `ResizeAsync(80, 8)`. | The receive-only model reserves 449,558 bytes and charges 449,606 after success. The managed call throws `InvalidDataException` during reconciliation. Repainting 15 rows passes. The session still displays later input. |
| 2 · P2 | (a) Record `AAAABBBBCCCCDDDD\r\n`, change the first A to X, insert row 4 and replace C on row 3 with Zs. In margins 3–4 scroll down twice, then restore A. (b) Start with the same four runs and initial X, insert row 3, overwrite B on row 2 with Zs and C on row 4 with Ys. In margins 2–4 use a single three-row SU or SD and restore A. | Direct flush loses the first surviving run in both cases, giving `BBBB` in (a) and `DDDD` in (b). In (a) two single SUs pass on the candidate. In (b) three single SUs followed by the restore pass on both DLLs. |
| 3 · P2 | (a) Record `AAAABBBBCCCC\r\n`, change the first A to X, insert two rows at row 2 and replace B on row 4 with Zs. In margins 2–4 scroll up once, restore A, then scroll up twice more. (b) Use four runs through D, change the first A to X, insert row 4, overwrite B and C on rows 2–3 with Zs and Ys. In margins 2–4 scroll down twice, restore A, then scroll down once more. | In (a) the scrolls emit zero, zero and Zs, but direct flush loses `CCCC`. In (b) the scrolls emit zero, Ys and Zs, but direct flush gives covered `DDDD` in place of pending `AAAA`. |
| 4 · P2 | Record `AAAABBBBCCCC\r\n`, change the first C to a literal plus, insert row 2, overwrite B on row 3 with Zs and scroll two rows in margins 2–3. Leave the plus in place. | SU and SD, counted or single, correctly retire Zs. Direct flush gives `+CCC` and loses `AAAA`. Upper CRLF also loses A. Omitting the replacement preserves A. |
| 5 · P2 | Record `AAAABBBBCCCC\r\n`, change the first C to X, insert row 3 and erase rows 1 and 2 with EL2. In margins 1–2 scroll both rows with one SU or SD, then restore C on row 4. | The scroll itself writes a full row of spaces. Repainting only Q on the erased first row writes Q followed by width minus one spaces. An explicitly received space should also count once. Two single SDs on the all-erased case correctly emit zero bytes. |
| 6 · P2 | Record `BBBD́AAAA\r\n`, change the acute accent on D to a diaeresis, insert row 2, change the first lower A to Z, then write bare D over the upper cluster. Shrink 24→21 rows so both parts and the inserted row are archived. Receive U+0301 without moving the cursor and flush at height 21. | Both DLLs give `BBBD́ZAAA`. Only `ZAAA` is due. Sending U+0301 before the shrink passes. Growing back before the first submission also passes. Putting the restored spelling on the lower side instead repeats it after the edited upper body. |
| 7 · P2 | In the cell preparation below put QR starting at column n. Narrow to n columns and 28 rows, erase Q at (1,n), then restore the dimensions. | All final display rows agree with the constant-width control, but Text emits `RY` with all n spaces before R missing. If the character after Q is a received space, Text emits one space before Y where n+1 are due. |
| 8 · P2 | In the same preparation put Q at column 2. After Z, insert n−1 characters at (1,2) with ICH. Narrow to n×28, write a single ASCII space at (1,1), then restore. | The upper edited body disappears from direct flush. CRLF on display row 3 (Bs) emits `Z\r\n` from row 4. When Q is initially at column n+1 and the extra ICH is omitted, upper CRLF instead duplicates the covered body. Constant-width and unedited round trips retain the correct display-to-recording positions. |
| 9 · P2 | At width 80 place 界 at (1,2). After Z, receive HT at (1,2), widen to 81, overwrite 界 with Q at (1,2) and return to 80. | Text emits five spaces between Q and Y. The tab stop and constant-width control require six. Overwriting before widening or after returning gives six. |
| 10 · P2 | In the same preparation receive HT at column w−2. After Z, insert one character there, widen by one, erase two cells at (1,w−1) with ECH and restore the width. | Text adds w spaces before Y. A one-cell ECH at (1,w) instead leaves the upper body covered, but an upper CRLF still emits those spaces and Y. Omitting the shift passes. |

For cases 2–6 the examples show width 4. They also reproduce with full-width
runs at width 80. Reset the margins before the submission columns. In case 5
the specification applies at retirement too. The scroll must emit zero bytes
for an entirely erased fragment, one Q for a received Q and one ASCII space
for a single received space.

For cases 7–10, record one row of As followed by one row of Bs and CRLF.
Erase row 1, insert row 2, write XY starting at the last column of row 1,
insert one character at (1,2) with ICH and write the indicated initial
spelling or HT. Send CRLF at (2,2), write Z at (4,1) and perform the
case-specific edits. The original width w is 4 or 80 and the intermediate
narrow width n is 3 or 40, respectively. Upper and lower submissions target
display rows 1 and 3 after returning to the original geometry.

**Expected-output matrix**

Each column starts a fresh session. `0` means zero bytes. In cases 7–10
`B` is a full row of Bs and `Z` is the one received Z. For those cases
let `U` be the upper body defined in the state column. A plus between code
spans means concatenation. In case 6, the direct flush occurs at height 21
and the addressed CRLF occurs after growing back to 24. In every case a
second flush without intervening input emits zero bytes.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 2a. The upper body still spans A and B | `AAAABBBB` | `AAAABBBB\r\n` → `0` | `0` → `AAAABBBB` |
| 2b. Both sides were independently shortened | `AAAADDDD` | `AAAA\r\n` → `DDDD` | `DDDD\r\n` → `AAAA` |
| 3a. Only shortened lower C is due | `CCCC` | `\r\n` → `CCCC` | `CCCC\r\n` → `0` |
| 3b. Only shortened upper A is due | `AAAA` | `AAAA\r\n` → `0` | `0` → `AAAA` |
| 4. Original pre-split edit remains on C | `AAAA+CCC` | `AAAA\r\n` → `+CCC` | `+CCC\r\n` → `AAAA` |
| 5. Empty upper row, restored lower body and ending | `0` | `\r\n` → `0` | `0` → `0` |
| 6. Upper restored in history, remaining lower edit is Z | `ZAAA` | `\r\n` → `ZAAA` | `ZAAA\r\n` → `0` |
| 7. U = n spaces followed by RY | `U` + `B` + `Z` | `U` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `U` + `Z` |
| 8. U = n spaces followed by QY after shifting Q | `U` + `B` + `Z` | `U` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `U` + `Z` |
| 9. U = one space, Q, six spaces and Y | `U` + `B` + `Z` | `U` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `U` + `Z` |
| 10. U = Y after both shifted tab cells are erased | `Y` + `B` + `Z` | `Y\r\n` → `B` + `Z` | `B` + `\r\n` → `YZ` |
| 8 without the shift, or 10 with one-cell ECH. Upper record is covered | `B` + `Z` | `0` → `B` + `Z` | `B` + `\r\n` → `Z` |

For case 1, include the peak allocation for archived revised-row positions
in the height-only resize estimate. Test both models with recording enabled,
including a success at the reported requirement and a denial before mutation
below the required budget. Retain the recording-disabled control and exact
charge for the recording-end index.

#### Covered fragments, retired rows and padding after a width round trip

Review 118 compares Windows x64 Release `4BA8D800` with `0F8B3ECB`.
All ten original [Review 117 cases](https://github.com/TabTty/TabTty/issues/271#issuecomment-7453192552)
pass on the candidate. In particular, the file-backed Text session now
successfully resizes from 80×24 to 80×8 after 16 revised rows. Its receive-only
model reserves 449,854 bytes and charges 449,606 after commit. The same
managed call throws on the previous DLL.

**Resource accounting**

| ID | Lifecycle | Result |
| --- | --- | --- |
| S1 · P2 | At 80×24 with Text recording and a 1,000-row limit, receive `A\r\n` 23 times. Replace the first row’s A with X and resize to 80×8. Keep the prepared resize alive through apply. | Across both models the candidate reserved 536 bytes of growth. A Release build of the same source with a forwarding counting allocator measured 480 additional live bytes after prepare, 584 after apply and 104 after dropping the plan. The peak is 48 bytes above the reservation. Two or three revised rows reserve 552, 32 short. The zero-, four- and sixteen-edit controls cover the measured allocations. The prior DLL reserves 480 bytes of growth in the one-edit case. |
| S2 · P2 | Inspect retained revised-row positions after the same successful resize and plan disposal. | The revised-row index still owns 104 additional bytes while the candidate reports an increase of 96. The pinned Rust 1.63 Windows x64 deque allocates eight machine-word slots while reporting seven usable slots. The boxed index itself uses 40 bytes. The prior DLL also reports an increase of 96. |

The one-edit shortfall is observable while the plan is live. Ordinary managed
resize succeeds for that fixture. Cover the minimum initial deque allocation
in `Scrollback::revision_growth` and its full backing storage in
`Scrollback::owned_bytes`. Validate peak and retained charges separately.

**Text findings**

| ID | Reproduction | Observed result |
| --- | --- | --- |
| 1 · P2 | Use the cell preparation below, putting Q alone at (1,w). Widen by one column and return to w without editing. Erase Q at (1,w) with ECH, then submit. | New regression. The candidate prefixes Y with w spaces. The prior DLL, omitting the resize, or erasing while wider gives only Y. Putting Q at the narrow edge (1,n) and erasing it while narrow adds n spaces instead. |
| 2 · P2 | Receive HT at (1,n−1) during the same preparation. Narrow to n×28 and erase both cells at (1,n−1) with ECH(2), then restore the dimensions. | New regression. The candidate drops Y entirely, including the upper ending. The old DLL and the constant-width control give `Y\r\n` on upper CRLF. Erasing only (1,n) instead should preserve n−1 spaces and Y. The candidate also drops that body. |
| 3 · P2 | Record `AAAABBBBCCCD́\r\n`, change D's acute accent to a diaeresis, then insert empty rows at positions 2 and 4. Change the first A to Z. Write bare D at (5,w), shrink height 24→19 and receive U+0301 to restore the original cluster. | At height 19 direct flush gives `ZAAABBBB` on the candidate and also repeats the restored bottom body on the prior DLL. After growing back to 24, only the candidate still repeats B. CRLF on middle row 3 now gives `BBBB\r\n` instead of a bare CRLF. Sending the acute accent before shrinking passes. |
| 4 · P2 | Record `AAAABBBD́CCCC\r\n`, change D's acute accent to a diaeresis, insert row 3, change the first A to Z, then write bare D at (2,w). Shrink height 24→22, receive U+0301 and keep that height. | Both DLLs reopen the untouched lower C row. Direct flush gives `ZAAABBBD́CCCC`. Lower CRLF gives `CCCC\r\n` although the lower ending and body are covered. The independent Z is on an earlier row of the same upper fragment. Restoring the accent before shrinking or growing back before the first submission passes. |
| 5 · P2 | Record `AAAABBBBCCCC\r\n`, change the first C to X, insert row 3 and erase both upper rows with EL2. Scroll up one row twice in margins 1–2 and restore C on row 4. | On both DLLs the first SU emits w ASCII spaces and the second emits zero bytes. Both retirements should emit zero. A single two-row SU on the candidate, or two single SDs, passes. |
| 6 · P2 | Record `AAAABBBBCCCC\r\n`, change the first C to a literal plus, insert two blank rows at row 2 and replace B on row 4 with Zs. In margins 2–4 scroll up one row three times. Leave the plus in place. | Both DLLs correctly retire zero, zero and Zs, then lose the upper A. Direct flush gives `+CCC`. A single three-row SU on the candidate preserves `AAAA+CCC`. |
| 7 · P2 | Record `AAAABBBBCCCCDDDD\r\n`, change the first D to a plus, insert row 3, then replace B on row 2 with Zs and C on row 4 with Ys. In margins 2–4 scroll down two rows then one row, then restore D on row 5. | Both DLLs retire Ys and then Zs, but lose D on the next submission. Scrolling one row then two rows gives the same retirement bytes and preserves both pending bodies. |
| 8 · P2 | Record the same four runs, change the first A to a plus, insert row 4, replace B and C on rows 2–3 with Zs and Ys. In margins 2–4 scroll up once, restore A on row 1, then scroll up twice. | Both DLLs correctly retire Zs, Ys and zero bytes, then give zero bytes on direct flush. A is still due. Restoring A after all three scrolls passes. |
| 9 · P2 | With the cell preparation below, place 界R at (1,n−1), narrow to n×28, overwrite 界 with Q at (1,n−1), then restore the dimensions. | Both DLLs lose the space between Q and R, and CRLF on display row 3 records `Z\r\n` from row 4. The constant-width control preserves the space and records the Bs on row 3. The final display rows and wrap flags agree. |

Examples of full runs show width 4. The findings also reproduce at width 80.
For the cell cases (1, 2 and 9), start with a full row of As followed by a
full row of Bs and CRLF. Erase row 1, insert row 2, write XY starting at
(1,w), insert one character at (1,2) with ICH, and write the indicated
spelling or HT. Send CRLF at (2,2) and write Z at (4,1). Then apply the
case-specific operations. Original width w is 4 or 80. Intermediate narrow
width n is 3 or 40. The upper and lower submissions target display rows 1
and 3 after returning to the original width.

**Expected-output matrix**

Each column starts in a fresh session and includes the bytes for that
operation. `0` means zero bytes and `B` in the cell cases means a full
row of Bs. A plus *between* code spans denotes concatenation. All second
flushes without input emit zero bytes. Reset margins before addressing the
surviving rows. In case 3 target rows 1, 3 and 5 after growing back to 24.
Direct flush gives the same expected bytes at 19 and 24. In case 4, submit
the lower CRLF on visible row 2 at height 22 and the upper CRLF on row 2
after growing back to 24.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 1, 2. Removing the last Q or both tab cells leaves only Y | `Y` + `B` + `Z` | `Y\r\n` → `B` + `Z` | `B` + `\r\n` → `YZ` |
| 2, one-cell erasure. U = n−1 spaces followed by Y | `U` + `B` + `Z` | `U` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `U` + `Z` |
| 3. Only upper Z is new, middle has a new end, lower retains its original end | `ZAAA` | `ZAAA\r\n` → `0` | `0` → `ZAAA` |
| 4. U = `ZAAABBBD́`, lower C is covered | `U` | `U` + `\r\n` → `0` | `0` → `U` |
| 5. The upper rows retired with no text, lower C was restored | `0` | `\r\n` → `0` | `0` → `0` |
| 6. The edit on C still applies to both surviving fragments | `AAAA+CCC` | `AAAA\r\n` → `+CCC` | `+CCC\r\n` → `AAAA` |
| 7. Both shortened bodies remain due | `AAAADDDD` | `AAAA\r\n` → `DDDD` | `DDDD\r\n` → `AAAA` |
| 8. Only shortened upper A remains due | `AAAA` | `AAAA\r\n` → `0` | `0` → `AAAA` |
| 9. U = n−2 spaces followed by Q, one space, R and Y | `U` + `B` + `Z` | `U` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `U` + `Z` |

In case 3 the middle CRLF must emit `\r\n` then flush `ZAAA`. In case 5
the zero-byte retirement applies to each SU before any final flush.

#### Edits between splits, row addressing after DCH, and tab erasure

Review 119 compares Windows x64 Release `9BA54C23` with `4BA8D800`.
The candidate passes the nine original Text cases in [Review 118](https://github.com/TabTty/TabTty/issues/271#issuecomment-7453540427).
The comparisons below use the public ABI at widths 4 and 80. Every submission
column starts with a fresh session. Earlier submission bytes, including those
emitted by a scroll, were checked separately.

**Resource accounting**

The two original revised-row index cases pass. For one to three revised
rows with Text recording enabled, the two models now reserve 584 bytes of
additional space. A Release build of the candidate with a forwarding counting
allocator measured 480 additional live bytes after prepare, a peak of 584 at
apply and 104 after dropping the plan. The reported increase in retained charge
was also 104 bytes.

| ID | Condition | Observed result |
| --- | --- | --- |
| S1 · P2 | Disable Text recording so only the display model exists. Resize an empty 80×24 model with 1,000 retained rows to 80×8 and back. | Each official DLL quotes 240 bytes of additional space, but the live prepared plan occupies 480 bytes even with a null receive-only handle. The counting allocator on the candidate measured 480 additional bytes at prepare and apply, zero after disposal. Reserve for the actual plan representation on the single-model path. |
| S2 · P2 | Create a single 2×24 UTF-8 model with 1,000 retained rows and read its owned bytes and quota. Repeat at 80×24. | At 2×24, the candidate owns 319,192 allocated bytes, reports 318,616 owned and charges 318,680. The owned count omits 576 bytes and the charge falls 512 bytes below allocation. At 80×24 the reported owned count is also 576 bytes low. The two row deques each have an extra 288-byte backing slot on the pinned Rust 1.63 toolchain. Both official DLLs report identical owned bytes and quota in these controls. |

S1 applies during the operation. S2 applies to retained storage after creation.
The S2 allocation figures are requested Rust heap bytes measured on the
instrumented build. The quota also contains other provisions and has a
different value from the owned byte count.

**Text findings**

| ID | Reproduction | Candidate result and comparison |
| --- | --- | --- |
| 1 · P2 | With the cell preparation below, place Q at (1,n). At n×28 delete Q at (1,n) with DCH, then restore the original dimensions. | New regression. Direct flush and upper CRLF are correct. CRLF on display row 3, which still shows Bs, records `Z\r\n` and the following flush emits Y and the Bs. The previous DLL records the Bs and flushes `YZ`. |
| 2 · P2 | Receive HT at (1,n−1). After Z, insert one character at (1,2) with ICH. While narrow, erase the single cell at (1,n) with ECH. | New regression. Upper CRLF gives one space followed by `Y\r\n`. The old DLL preserves n+1 spaces before Y. The same difference occurs in direct flush and in the pending upper body after lower CRLF. |
| 3 · P2 | At (1,n−1) receive HT immediately followed by Q. While narrow, erase two cells starting at (1,n−1) with ECH(2). | New regression. The upper record is already covered. The candidate resubmits `QY\r\n` on upper CRLF. The old DLL emits zero bytes. Erasing just (1,n) also reopens the upper record. The result reproduces at 80→40 and at 80→79. |
| 4 · P2 | Record `AAAABBBBCCCD́\r\n`, change D's acute accent to a diaeresis, then insert a row at row 3. Change the first A to Z **before** inserting another row at row 2. Write bare D at (5,w), shrink 24→19 and receive U+0301. Direct-flush at height 19. | New regression. The edit to A occurred while A and B shared one line, so both remain due. The candidate also repeats the restored bottom, giving `ZAAABBBBCCCD́` instead of the previous DLL's `ZAAABBBB`. With an additional run of Ds wrapping below the cluster, CRLF on that still-visible last row also resubmits the covered lower body. Sending the accent before shrinking, or growing back before flushing, passes. |
| 5 · P2 | Record `AAAD́BBBBCCCC\r\n`, change D's acute accent to a diaeresis, insert row 2, change the first B on row 3 to Z, then insert row 4. Write bare D at (1,w), shrink 24→23 and receive U+0301. | Both DLLs repeat the restored upper body `AAAD́`. Direct flush should give `ZBBBCCCC`. Middle or lower CRLF correctly submits that part but the following flush also repeats the covered upper body. |
| 6 · P2 | Record `AAAABBBBCCCCDDDD\r\n`, change the first D to a literal plus, insert row 2, and replace all of B on row 3 with Zs. Scroll two rows in margins 2–3 and reset the margins. | Both DLLs retire Zs correctly, then lose upper A. Direct flush gives `CCCC+DDD`. The lower end on row 5 gives `CCCC+DDD\r\n` but its following flush gives zero. Both scroll directions reproduce this, counted or one row at a time. Replacing just one B passes in the counted SU control. |
| 7 · P2 | Record the same four runs. Change the first A to a plus, insert row 4 and replace rows 2 and 3 with Zs and Ys. In margins 2–4 restore A **before any scroll**. Scroll down one row three times and reset the margins. | On both DLLs the scrolls emit zero, Ys, then Zs, but direct flush repeats covered D and gives `AAAADDDD`. A single three-row SD or a single SD followed by a two-row SD correctly leaves only `AAAA` pending. |
| 8 · P2 | In the cell preparation place QR starting at (1,n−1). Erase just R at (1,n) while narrow, then restore the dimensions. | Both DLLs insert one space between Q and Y. The constant-width control keeps their adjacency. The layout spaces before Q remain due on both paths. |

For the cell cases (1–3 and 8), let w be the original width 4 or 80 and n
the narrow width 3 or 40, respectively. Record a full row of As followed by
a full row of Bs and CRLF. Erase row 1 from column 1 to its end, insert row
2, write XY starting at (1,w), and insert one character at (1,2). Write the
indicated spelling or HT, receive CRLF at (2,2) and write Z at (4,1).
Perform any indicated post-Z edit, narrow to n×28, perform the named deletion
or erasure and restore w×24. Each final display and its wrap flags agree with
the constant-width control. Making the same edit before narrowing or after
returning passes on both DLLs.

**Expected-output matrix**

`0` means zero bytes. A plus sign between code spans means concatenation.
In cell cases, `B` is one full row of Bs and `Z` is one received Z.
In case 4, grow back to 24 before addressing rows 1, 3 and 5. In case 5,
grow back to 24 for the upper end and address the surviving middle and lower
ends at height 23. The second flush without intervening input is empty.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| 1. Erasure by DCH leaves Y, row 3 still holds B | `Y` + `B` + `Z` | `Y\r\n` → `B` + `Z` | `B` + `\r\n` → `YZ` |
| 2. U = n+1 ASCII spaces followed by Y | `U` + `B` + `Z` | `U` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `U` + `Z` |
| 3. Upper body and ending remain covered | `B` + `Z` | `0` → `B` + `Z` | `B` + `\r\n` → `Z` |
| 4. Upper ZAAA and middle BBBB inherit the second edit | `ZAAABBBB` | `ZAAA\r\n` → `BBBB` | `0` → `ZAAABBBB` |
| 5. Middle ZBBB and lower CCCC inherit the second edit | `ZBBBCCCC` | `\r\n` → `ZBBBCCCC` | `CCCC\r\n` → `ZBBB` |
| 6. The original edit is still present in the lower body L = `CCCC+DDD` | `AAAA` + `L` | `AAAA\r\n` → `L` | `L` + `\r\n` → `AAAA` |
| 7. Only shortened upper A is due | `AAAA` | `AAAA\r\n` → `0` | `0` → `AAAA` |
| 8. U = n−2 ASCII spaces followed by QY | `U` + `B` + `Z` | `U` + `\r\n` → `B` + `Z` | `B` + `\r\n` → `U` + `Z` |

For the middle end in case 4, CRLF emits `BBBB\r\n` and the following
flush emits `ZAAA`. In case 5 the middle CRLF emits `ZBBB\r\n` and flush
emits `CCCC`. These two cases follow the same rule. An edit between splits
is inherited by the parts that still shared its logical line at that time.

#### Review 120 — Erasing across a wrap and submitting surviving revisions

Windows x64 Release `96AA73CB` passes the eight original Text cases from
[Review 119](https://github.com/TabTty/TabTty/issues/271#issuecomment-7453898245).
The nine cells in the parent issue's accepted split-line matrix also pass,
including repeated CRLF on the same part and input on the independent blank.
The findings below compare the public ABI with Release `9BA54C23`.

**Text findings**

For T1–T3 use a normal screen of width w and height 24 with enough retention.
Coordinates are (row, column), starting at 1. Receive a full row of As, a full
row of Bs and CRLF. Erase row 1 from column 1 to its end, insert row 2, write
XY starting at (1,w) and insert one character at (1,2). At (1,n−1) receive
the indicated text or tab. Receive CRLF at (2,2), then Z at (4,1). Apply
the specified post-Z edit, narrow to n×28 and return to w×24. B denotes one
full row of Bs. The final display text and wrap flags match the constant-width
control in every cell case. T1 and T2 reproduce at 4→3 and 80→40, and T3 at
4→3 and 80→79. Each targeted CRLF addresses the same final display row as its
control.

| ID | Reproduction | Actual output |
| --- | --- | --- |
| T1 · P2, candidate | Receive PQR. While narrow, erase Q at (1,n) with ECH. | The upper body loses the interior space between P and R. Both the final display and the old DLL keep this space. |
| T2a · P2, candidate | Receive QR. After Z, delete one character at (1,1). While narrow, erase R at (1,n−1) with ECH. | Row 3 shows Bs. Its CRLF records `Z\r\n`, then flush returns the upper body and Bs. The previous DLL records Bs and leaves the upper body and Z pending. |
| T2b · P2, both | Receive QR. After Z, keep the wide row intact. While narrow, delete R at (1,n) with DCH. | The same wrong-row submission as T2a. In both variants direct flush and upper CRLF are correct. |
| T3 · P2, both | Use n=w−1. Receive HT, insert one character at (1,2) after Z, complete the width round trip, then erase (1,w) with ECH. | Upper CRLF repeats w spaces and `Y\r\n`, which the earlier CRLF already submitted. Direct flush repeats that body too. Erasing before the round trip gives the expected matrix. |
| T4 · P2, candidate | Record `AAAABBBBCCCCDDDD\r\n`, replace the first D with a literal plus, insert row 2 and replace B on row 3 with Zs. Scroll two rows up in margins 2–3. After the Zs retire, restore D on row 5. | Direct flush gives `AAAACCCCDDDD`. The shortened lower part is due, but upper A recovered its coverage. Undo before scrolling passes. Undo after scrolling passes on the old DLL. |
| T5 · P2, candidate | Record `AAAABBBBCCCCDDDDEEEE\r\n`, replace the first A with a literal plus and insert row 5. Replace C and D on rows 3 and 4 with Zs and Ys. Scroll down one row three times within margins 3–5 and reset the margins. Keep the plus. | Scrolls correctly emit zero, Ys and Zs. Direct flush gives only `+AAABBBB`; all three submission paths lose E. A single three-row SD preserves E, as does the old DLL for three single SDs. |
| T6 · P2, both | Record `AAAD́BBBBCCCC\r\n`. Change the acute on D to a diaeresis, insert row 3, change the first A to Z and insert row 2. Write bare D at (1,w), shrink height 24→23 and receive U+0301. | Direct flush repeats the covered C row after `ZAAD́BBBB`. Lower CRLF also resubmits C. Completing the accent before resizing or restoring height 24 before flushing gives the expected bytes. |
| T7 · P2, both | Record `AAAABBBBCCCCDDDD\r\n`, replace the first A with a literal plus, insert row 4 and replace B and C on rows 2 and 3 with Zs and Ys. In margins 2–4 scroll down one row three times. Restore A after the scrolls. | The scrolls emit zero, Ys and Zs. Direct flush gives `AAAADDDD`. The D fragment retains its recorded body and ending. Restoring A after a counted three-row SD gives just `AAAA`. |

**Expected-output matrix**

Start each submission column from a fresh preparation. The arrow separates
the addressed CRLF output from the following flush. `0` means zero bytes,
and · joins byte strings. For T1, U is n−2 spaces followed by `P RY`.
For T2a and T2b, U is respectively n−3 or n−2 spaces followed by `QY`.
T4–T7 show the four-column spellings and also reproduce with 80-column runs.

| Condition | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| T1, T2a, T2b | U · B · `Z` | U · `\r\n` → B · `Z` | B · `\r\n` → U · `Z` |
| T3. Upper body and ending already submitted | B · `Z` | `0` → B · `Z` | B · `\r\n` → `Z` |
| T4. D restored after retirement | `CCCCDDDD` | `\r\n` → `CCCCDDDD` | `CCCCDDDD\r\n` → `0` |
| T5. Upper edit still present | `+AAABBBBEEEE` | `+AAABBBB\r\n` → `EEEE` | `EEEE\r\n` → `+AAABBBB` |
| T6. Upper and middle inherited the Z edit | `ZAAD́BBBB` | `ZAAD́\r\n` → `BBBB` | `0` → `ZAAD́BBBB` |
| T7. A restored after three single scrolls | `AAAA` | `AAAA\r\n` → `0` | `0` → `AAAA` |

In T6, address the middle end on row 2 at height 23. It emits `BBBB\r\n`
and flush emits `ZAAD́`. Address the lower end on row 4 at height 23.
Restore height 24 to address the upper end on row 1. In T4 and T7 the
addressed rows are 1 and 5. In T5 they are 2 and 6. Repeated flush is empty.

**Resource accounting**

The original single-model resize now quotes and allocates 248 bytes. At 2×24
with 1,000 retained rows, the owned count of 319,192 bytes now equals the live
allocation. One ring-buffer boundary remains. On an empty 80×24 single model,
resize to 2×24 and dispose the prepared plan. The candidate retains 17,944
bytes, reports 17,656 owned and charges 17,720. On fresh 2×1 creation it
retains 310,552, reports 310,264 and charges 310,328. Both cases omit one
288-byte row slot. The pinned Rust 1.63 deque with one usable slot allocates
two. Verify both entry points against the allocated storage. Destroying the
model releases all measured bytes on both official DLLs.

#### Review 121 — Restoring edited cells and surviving scroll fragments

Windows x64 Release `10EF48B7` passes all eight Text conditions from
[Review 120](https://github.com/TabTty/TabTty/issues/271#issuecomment-7454542539).
The following checks compare the candidate and `96AA73CB` using the public ABI.
T1–T4 regress on the candidate. T5–T8c reproduce on both builds.

**Review results**

For T1–T3 and T5 use the Review 120 cell preparation. Start at w×24, record
the A and B rows, erase the first row, insert row 2, write XY at (1,w) and
insert one character at (1,2). Receive the specified input at its stated
position, receive CRLF at (2,2) and write Z at (4,1). Apply the stated
post-Z edit, resize to n×28 and return to w×24. Coordinates are (row,column),
starting at 1. The final display text and wrap flags match the fixed-width
control. A separate control applies the erasure or deletion before resizing.
For T4 and T6–T8, A through E each stand for one full row of that letter.
The byte examples below use four columns. The scroll cases also reproduce
at 80 columns.

| ID | Reproduction | Observed effect |
| --- | --- | --- |
| T1 · P2 | Set n=w−1. Receive PQR at (1,w−3). After Z insert a cell at (1,w−2). After returning to width w, erase one cell at (1,w). | Candidate inserts a space before Y. With four columns the body is `P Q Y` instead of `P QY`. Erasing the last two cells at (1,w−1) produces `P   Y` instead of `PY`. Both controls and the old DLL pass at 4→3 and 80→79. |
| T2 · P2 | Set n=w−1. Receive HT followed by a literal ASCII space at (1,n−1). After Z complete the round trip, then erase one cell at (1,w). | Candidate drops the revised upper body and its newline. Upper CRLF emits zero. Adding Q after the literal space also loses the revised Q. Both controls and the old DLL retain the body at 4→3 and 80→79. |
| T3 · P2 | Receive `Q界` at (1,n−2). While narrow, erase one cell at (1,n−1), the lead cell of 界. | Candidate records two spaces between Q and Y. Erasing two cells at the same address removes the same glyph and passes. The fixed-width controls and old DLL pass for one cell at 4→3 and 80→40. |
| T4 · P2 | Record `AAAABBBBCCCCDDDD\r\n`. Replace the first D and then the first C with literal plus signs. Insert row 2, replace B on row 3 with Zs, scroll two rows in margins 2–3, reset margins and restore just D on row 5. | After `ZZZZ` retires, C still contains its edit. Candidate omits all of A, giving `+CCCDDDD`. Old DLL keeps A. Keeping both plus signs passes on both DLLs. Both SU and SD reproduce the omission. |
| T5 · P2 | Receive QR at (1,n−1). After Z delete one cell at (1,1). While narrow, delete one cell at (1,n−1) with DCH. | Display row 3 contains Bs. Its CRLF records `Z\r\n` and flush leaves U followed by B. The fixed-width control records B and leaves U followed by Z. Direct flush and upper CRLF pass. Reproduces at 4→3 and 80→40. |
| T6 · P2 | Record A/B/C/D and CRLF, replace the first D with a plus, insert row 3, overwrite C on row 4 with Zs, scroll two rows in margins 3–4 and reset the margins. | Zs retire correctly. Direct flush loses the entire A/B upper fragment, giving only `+DDD`. Both directions and counted or separate scrolls reproduce it. An upper fragment of one physical row passes. |
| T7 · P2 | Use Review 120 T4. After the Zs retire, restore D, then shrink height 24→23. Direct-flush at height 23. | Both DLLs repeat covered A, giving `AAAACCCCDDDD`. Lower CRLF emits the correct lower body, but the following flush repeats A. The candidate passes with height fixed at 24. |
| T8a · P2 | Use Review 120 T7. After the three individual SDs, restore A, then shrink height 24→23. | Both DLLs repeat D on direct flush and on lower CRLF. Candidate passes with height fixed at 24. |
| T8b · P2 | Use the same three SDs and keep height 24. Begin with A followed by U+0301 in the first cell, replace it with A followed by U+0308 before the split, then restore the original acute after the scrolls. | Both DLLs repeat D when the restored upper body is `ÁAAA`. This occurs when A and U+0301 arrive together at the original height. |
| T8c · P2 | Use Review 120 T7 at height 24, this time replacing the first D with a plus before insertion. Restore D on row 5 after three individual SDs. | Both DLLs repeat D even though restoring its original text leaves only the shortened A body due. A single three-row SD passes. |

For T7, start with A/B/C/D and CRLF, edit D, insert row 2, replace B on
row 3, then SU(2) in margins 2–3 and reset the margins. For T8, start with
A/B/C/D and CRLF, make the indicated edit, insert row 4, replace B and C on
rows 2 and 3 with Zs and Ys, then SD(1) three times in margins 2–4 and reset
the margins. The three scrolls return zero bytes, Ys, then Zs.

**Expected-output matrix**

Each column starts from a fresh copy of the prepared session. The arrow
separates CRLF output from the following flush. A second flush emits zero
bytes. B is a full row of Bs, · concatenates bytes, and `0` means zero bytes.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| T1. U = w−4 spaces followed by `P QY` | U · B · `Z` | U · `\r\n` → B · `Z` | B · `\r\n` → U · `Z` |
| T2. U = w−1 spaces followed by `Y` | U · B · `Z` | U · `\r\n` → B · `Z` | B · `\r\n` → U · `Z` |
| T3 and T5. U = n−3 spaces followed by `QY` | U · B · `Z` | U · `\r\n` → B · `Z` | B · `\r\n` → U · `Z` |
| T4. C retains a pre-split edit | `AAAA+CCCDDDD` | `AAAA\r\n` → `+CCCDDDD` | `+CCCDDDD\r\n` → `AAAA` |
| T6. Upper A/B retain the pre-split D edit | `AAAABBBB+DDD` | `AAAABBBB\r\n` → `+DDD` | `+DDD\r\n` → `AAAABBBB` |
| T7. D restored, A archived | `CCCCDDDD` | `\r\n` → `CCCCDDDD` | `CCCCDDDD\r\n` → `0` |
| T8a and T8c. Shortened A is due | `AAAA` | `AAAA\r\n` → `0` | `0` → `AAAA` |
| T8b. Shortened A retains its accent | `ÁAAA` | `ÁAAA\r\n` → `0` | `0` → `ÁAAA` |

For T7 and T8a, address the lower end on row 4 at height 23. To address the
upper end, grow back to 24 and use row 1. Use rows 1 and 5 for T4, T8b and
T8c, and rows 2 and 5 for T6. A resize by itself emits zero bytes.

**Resource verification**

The Review 120 one-slot ring-buffer case passes. In a 2×1 model with
1,000 retained rows, both the actual heap allocation and the owned byte count
are 310,552. After changing an empty 80×24 model to 2×24 both are 17,944.
The quota in these two states is 310,616 and 18,008 bytes, respectively.

A separate, older accounting issue reproduces on both DLLs and on the release
from commit `9045b63`. With Text recording off, fill each row of an 80×24
normal screen with 79 characters and enter the alternate screen with DECSET
1049. The candidate reports 393,448 owned bytes and a charge of 396,008.
The 64-byte minimum per allocated cell slot calls for 457,448 charged bytes.
The parked normal screen still owns its 1,920 cell slots, and the charge misses
the additional 32 bytes per slot, for a total of 61,440 bytes. DECSET 47 gives
the same result. The rule and the capacity it covers are documented in
[Resource accounting, acceptance, and delivery gates](../specification/resources-and-validation.md).

#### Review 122 — Restoring multiple edits and editing a continuation

Windows x64 Release `F13D5384` passes all ten Text conditions in
[Review 121](https://github.com/TabTty/TabTty/issues/271#issuecomment-7455441715).
The public ABI comparisons below use `10EF48B7` as the previous version.
T1–T3 regress on the candidate. Both DLLs exhibit T4–T10, including the
two variants each of T5 and T8. Each scroll case reproduces at widths 4 and
80, with the examples below giving four-column spellings.

**Scroll and restoration findings**

Start on a normal screen of height 24 with Text enabled and sufficient
retention. Record the indicated full rows as one wrapped line with a single
CRLF at the end. A named edit changes the first cell of the specified row.
An overwrite with Zs or Ys fills the physical row. Reset the scroll margins
before addressing the surviving ends.

| ID | Preparation and operation | Observed result |
| --- | --- | --- |
| T1 · P2 | Record A/B/C/D. Change D and then C to plus signs, insert row 2 and replace B on row 3 with Zs. Scroll two rows up in margins 2–3. After the Zs retire, restore both D and C. | Candidate replays A and flushes `AAAACCCCDDDD`. The old DLL gives `CCCCDDDD`. Either undo order and either scroll direction reproduce this. Restoring both before the scroll passes. |
| T2 · P2 | Record A/B/C/D. Change A to a plus, insert row 3, change D on row 5 to a question mark and replace C on row 4 with Zs. In margins 3–4, scroll up one row twice. Restore A. | Candidate replays the upper A/B body and flushes `AAAABBBB?DDD`. The independent lower edit leaves only `?DDD` due. The old DLL passes. A single two-row SU passes on both DLLs. |
| T3 · P2 | Start as in T1. After the scroll, restore C only and keep the plus on D. Reduce height 24→19, placing all five rows in history, and flush immediately. | Candidate drops A and gives `CCCC+DDD`. The old DLL gives `AAAACCCC+DDD`. At height 20, where D stays visible, both pass. Growing back before addressing either end also passes. |
| T4 · P2 | Record A/B/C/D. Change D to a plus, insert row 2 and overwrite B and C on rows 3 and 4 with Zs and Ys. In margins 2–4, scroll three rows with one SU(3). | The scroll correctly emits `ZZZZYYYY`, but the following flush loses A and gives `+DDD`. Three single SUs preserve A on both DLLs. A counted SD also loses A. |
| T5a · P2 | Record A/B/C/D/E. Change E to a plus, insert row 4 and overwrite B and C on rows 2 and 3 with Zs and Ys. Scroll down one row three times in margins 2–4, then restore E on row 6. | Direct flush repeats the covered D/E body and gives `AAAADDDDEEEE`. A single SD(3) produces the expected `AAAA`. |
| T5b · P2 | Repeat T5a with four runs A/B/C/D and edit D. Restore D after overwriting B/C but before any of the three single SDs. | Both DLLs repeat `DDDD`. On the candidate, moving the undo to after those three SDs passes, as in Review 121 T8c. A single SD(3) passes with the earlier undo. |

**Cell editing findings**

Begin with the Review 120 cell preparation. At w×24 record A/B and CRLF,
erase the first row, insert row 2, write XY starting at (1,w) and insert one
cell at (1,2). Receive the specified input, send CRLF at (2,2) and write Z at
(4,1). Apply the specified post-Z edit and resize to n×28, then back to w×24.
Coordinates are one-based (row,column). The fixed-width and edit-before-resize
controls give the expected bytes. All final retained display rows and wrap
flags agree with the fixed-width control.

| ID | Preparation and operation | Observed result |
| --- | --- | --- |
| T6 · P2 | Receive `Q界` at (1,n−2). While narrow, erase to end of row with EL(0) at (1,n−1), the lead of 界. | The two erased slots occupy the rest of the narrow row. Text inserts two spaces between Q and Y. ECH(2) at the same address passes. Tested at 4→3 and 80→40. |
| T7 · P2 | Receive Q at (1,1) and insert one cell at (1,1) while narrow. | Direct flush and upper CRLF pass. Display row 3 holds Bs, but CRLF there records `Z\r\n`, and flush emits the upper body and Bs. Tested at 4→3 and 80→40. |
| T8a/b · P2 | Use n=w−1. Receive HT at (1,n−1). After Z insert cells at (1,2), then complete the width round trip. In T8a use ICH(1) and erase the final two cells with ECH(2). In T8b use ICH(2) and erase the last cell with ECH(1). | Only Y is due on the upper part. T8a prefixes Y with w spaces. T8b drops Y and its newline. Tested at 4→3 and 80→79. |
| T9 · P2 | Use n=w−1. Receive 界 at (1,w−1). After the width round trip, overwrite the lead cell with one received ASCII space. | Text emits w spaces before Y, one too many. Overwriting the same position with T passes. Tested at 4→3 and 80→79. |
| T10 · P2 | Receive Q at (1,1). While narrow, write T at (2,1), the logical column n+1. | Text emits `QTY` and loses the n−1 interior spaces between Q and T. The fixed-width control targets (1,n+1). Tested at 4→3 and 80→40. |

**Expected-output matrix**

Use a fresh session for each column. The arrow separates the addressed CRLF
from its following flush. A second flush is empty. For T1–T5 the upper and
lower ends are rows 1 and 5 except in T2 (2 and 5) and T5a (1 and 6).
For T3, grow back to 24 before addressing an end. Direct flush stays at 19.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| T1. Both pre-split edits restored | `CCCCDDDD` | `\r\n` → `CCCCDDDD` | `CCCCDDDD\r\n` → `0` |
| T2. Only the post-split D edit remains | `?DDD` | `\r\n` → `?DDD` | `?DDD\r\n` → `0` |
| T3. D edit still active in history | `AAAACCCC+DDD` | `AAAA\r\n` → `CCCC+DDD` | `CCCC+DDD\r\n` → `AAAA` |
| T4. D edit still active after a counted scroll | `AAAA+DDD` | `AAAA\r\n` → `+DDD` | `+DDD\r\n` → `AAAA` |
| T5a/b. Only the shortened upper body remains due | `AAAA` | `AAAA\r\n` → `0` | `0` → `AAAA` |
| T6–T10. Upper body U, a full row B, then Z | U · B · `Z` | U · `\r\n` → B · `Z` | B · `\r\n` → U · `Z` |

In T6, U is n−3 spaces followed by `QY`. In T7 it is one space followed by
`QY`. In both T8 cases it is `Y`. In T9 it is w−1 spaces followed by `Y`.
In T10 it is Q, n−1 spaces, then TY. The lower cell-edit CRLF targets the B
row at row 3. The preceding edits and resizes submit zero bytes after Z.

**Receive time with unrelated revised rows in history**

Restoring a visible split edit now visits every indexed revised row in
scrollback to find fragments that inherited that edit. The visit begins at
`history.next_revision_row(0)` in `Model::settle_inherited_scroll_revisions`.
For the measurement, start at 80×24 with a 100,000-row limit. Record 23
one-character lines per page, change those characters from A to B and scroll
each page into history. The timed receive performs twelve independent edits
on fresh visible lines, splitting and restoring each one. No restored edit
refers to the archived lines. The batch produces the same recording bytes
on both builds. A final flush returns one B per revised archived line, and
the next flush returns zero.

| Unrelated revised rows | Previous median | Candidate median |
| ---: | ---: | ---: |
| 0 | 2.42 ms | 2.53 ms |
| 4,600 | 2.34 ms | 5.57 ms |
| 23,000 | 2.46 ms | 21.79 ms |
| 92,000 | 2.13 ms | 87.02 ms |

These are public-ABI receive times over seven alternating runs per DLL
after the build finished. The timed section excludes history preparation and
flushing. Limit the search to fragments that can inherit from the restored
edit and keep the T1–T3 byte checks when verifying the fix.

#### Review 123 — Restoring split edits across scroll and reflow

Windows x64 Release `321227DF` passed all 138 public-ABI paths for the 12 Text
conditions in [Review 122](https://github.com/TabTty/TabTty/issues/271#issuecomment-7455712902).
The following nine conditions reproduce at widths 4 and 80. T1 and T2 pass on
the previous DLL `F13D5384`. T3–T9 reproduce on both DLLs.

**Reproduction and observed output**

For scroll cases, record the named full-width runs as one wrapped line with
one CRLF. Use the normal screen at height 24. Edits and undos target the first
cell unless a column is given. Z and Y overwrites in scroll cases fill the
physical row. For cell cases, use the common preparation in Review 122. The
initial CRLF at (2,2) submits the edited upper spelling through Y. Write Z at
(4,1), apply any post-Z edit, then resize to n×28 and return to w×24. All
coordinates are one-based. A batch of scrolls uses the indicated margins and
resets them before the final addressed submission.

| ID | Operation | Observed output and passing control |
| --- | --- | --- |
| T1 · P2 | Record A/B/C/D/E. Edit A and D to `+`, insert row 2, overwrite rows 3/4 with Z/Y and restore D on row 5. In margins 2–4, scroll up one row three times, then restore A on row 1. | The scrolls correctly emit zero, Zs, then Ys. Direct flush repeats A before D/E. Upper CRLF repeats A, and a lower CRLF leaves A for flush. Both undos before the scrolls or both after pass on the candidate. |
| T2 · P2 | In the cell preparation receive Q at (1,1). Use n=max(3,w/2). While narrow, write T at (2,1) and immediately erase it there with ECH(1). | The upper body and ending were already submitted. Direct flush repeats Q, n−1 spaces and Y before B and Z. Upper CRLF repeats that body and its ending. Keeping width fixed or completing both edits before narrowing passes. |
| T3 · P2 | Use Review 122 T4 with D still edited to `+`. In margins 2–4, scroll up two rows, then one row. | The two calls retire the correct Zs and Ys, but A disappears from the direct flush and from the upper CRLF. On the candidate SU(3), SU(1)+SU(2) and three single SUs preserve A. |
| T4 · P2 | Record A/B/C/D/E, edit E to `+`, insert row 5, overwrite rows 3/4 with Z/Y. Scroll down two rows then one row in margins 3–5 and restore E on row 6. | Direct flush repeats E after A/B. Lower CRLF also repeats E and its ending. Three single SDs reproduce this. SD(1)+SD(2) and SD(3) pass. |
| T5 · P2 | Record A/B/C/D, edit D at columns 1 and w/2+1 to `+` and `!`. Insert row 2, overwrite row 3 with Zs and scroll up two rows in margins 2–3. Resize to (w/2)×28 and back to w×24, then restore both edited cells on row 5. | Direct flush repeats A before C/D. Upper CRLF repeats A. After lower CRLF, flush repeats A. At fixed width both DLLs pass. The two edits map to different physical rows while narrow. |
| T6 · P2 | Receive QR at (1,1), narrow to n=max(3,w/2) and delete Q at (1,1) with DCH(1). | Direct flush and upper CRLF pass. Row 3 displays Bs, but CRLF there submits `Z\r\n` and flush yields RY and the Bs. Deleting R at (1,2) instead passes. |
| T7 · P2 | Use n=w−1. Receive HT followed by a literal space at (1,n−1), insert a cell at (1,2) after Z, then erase the last cell with ECH(1) after returning to w. | Direct flush gives B and Z only. Upper CRLF gives zero, its first flush gives B and Z, and its second flush unexpectedly gives w−1 spaces. The third flush gives zero. Omitting the post-Z ICH passes. |
| T8 · P2 | As in T7, receive HT followed by Q. After returning to w, erase the last two cells with ECH(2). | The upper body gains w spaces before Y. Completing the erase before the resize or keeping the width fixed gives just Y. |
| T9 · P2 | Use n=w/2 and receive Q at (1,1). While narrow, write T at (2,2), logical column n+2. | Between Q and T, the log retains one space at 4→2 and zero spaces at 80→40. The expected counts are 2 and 40. Writing T at (2,1) now passes. |

**Expected-output matrix**

Each column starts in a fresh session. `N` denotes CRLF, `0` means zero bytes,
and juxtaposition denotes concatenation. A through E stand for full-width
runs of that letter. `D′` is `+` followed by w−1 Ds, `Z` in the cell cases
is one byte, and `s(k)` denotes k ASCII spaces. The second flush must give
zero in every column, including the upper-CRLF path in T7. For T1, T3, T4
and T5 the upper/lower addresses are respectively 1/6, 1/5, 2/6 and 1/5.
The cell cases address row 1 or the visible B row at row 3.

| State | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| T1. Both edits restored around the scrolls | `DE` | `N` → `DE` | `DEN` → `0` |
| T2. Upper spelling and ending restored after a temporary T | `BZ` | `0` → `BZ` | `BN` → `Z` |
| T3. The D edit remains after both scrolls | `AD′` | `AN` → `D′` | `D′N` → `A` |
| T4. E restored, A/B still due | `AB` | `ABN` → `0` | `0` → `AB` |
| T5. Both D cells restored after reflow | `CD` | `N` → `CD` | `CDN` → `0` |
| T6–T9. The changed upper spelling U, B and Z remain | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |

U is `RY` for T6, `s(w−1)Y` for T7, `Y` for T8 and `Qs(n)TY` for T9.
For all five cell cases the final display rows and their wrap flags match the
fixed-width control. The required bytes follow the recorded spelling and the
ending of the addressed line. Temporary writes can turn display padding into
interior spaces. Erasing the write and restoring the recorded spelling before
submission must restore the prior coverage as well.

**Receive cost of restoring a visible edit**

The ordinary revised-row workload from Review 122 now passes. With 92,000
unrelated revised rows at 80×24, twelve visible edits, splits and restorations
took 86.040 ms on the previous DLL and 1.961 ms on the candidate (medians
of seven alternating runs per DLL after the tests finished). A second
workload creates independent five-row groups at 4×24 with a 100,000-row
retention limit. In each group make the C and D edits from Review 122 T1,
retire the Z replacement, then move all five rows to history with SU(5)
while those edits remain active. Time twelve unrelated visible edits, splits
and restorations in one receive call. Each value is the median of three
alternating trials per DLL, each taking the median of five timed batches.

| Archived rows | Groups with an inherited edit | Previous median | Candidate median |
| ---: | ---: | ---: | ---: |
| 0 | 0 | 0.268 ms | 0.279 ms |
| 5,000 | 1,000 | 2.488 ms | 1.717 ms |
| 20,000 | 4,000 | 12.054 ms | 4.359 ms |
| 60,000 | 12,000 | 61.968 ms | 38.544 ms |
| 92,000 | 18,400 | 93.487 ms | 55.442 ms |

The timed output and both final flushes were correct. The candidate still
starts at the first indexed history row with an inherited edit and compares
owner IDs for each such row. Limit restoration work to fragments associated
with the edit being restored. Keep both plain revised lines and unrelated
inherited edits in the receive-time checks.

#### Review 124 — Undo after retirement and on a resized continuation

Windows x64 Release `CA9C9D74` passes the nine Text conditions from
[Review 123](https://github.com/TabTty/TabTty/issues/271#issuecomment-7456004449)
on all 54 public-ABI submission paths at widths 4 and 80. The nine cases
below also use both widths. T1–T4 pass on the previous DLL `321227DF`.
T5–T9 reproduce on both DLLs.

**Reproduction and observed output**

Start each scroll case at w×24 in normal-screen Text recording. Record the
named full-width letter runs as one wrapped line followed by CRLF. A named
edit or undo changes the first cell, and a Z, Y or X overwrite fills its row.
Reset the margins after scrolling and use one-based (row,column) addresses.

For cell cases, record A/B and CRLF at w×24. Erase row 1, insert row 2,
write XY beginning at (1,w), and insert a cell at (1,2). Receive the input
in the table, send CRLF at (2,2) and write a single Z at (4,1). Apply any
post-Z operation before resizing to n×28. End each case at w×24. In all four
cell cases the final display rows and wrap flags agree with the fixed-width
control. Performing the same logical edits before resizing also passes.

| ID | Operation | Observed output and passing control |
| --- | --- | --- |
| T1 · P2 | Record A/B/C/D, edit D to `+`, insert row 2 and overwrite rows 3/4 with Z/Y. In margins 2–4 issue SU(2), then SU(1). Restore D on row 5. | The two scrolls emit Z then Y, as expected. Direct flush subsequently replays A before D. Upper CRLF also replays A. SU(1)+SU(2) and SU(3) pass on the candidate. |
| T2 · P2 | Record A/B/C/D/E/F, edit E to `+`, then insert row 5. Edit F to `?` on row 7 and overwrite rows 3/4 with Z/Y. In margins 3–5 issue SD(2), then SD(1). Restore E on row 6 with the independent F edit still active. | The scrolls emit Y then Z. Direct flush and lower CRLF both drop the full E run from the edited E/F body. Omitting the pre-split E edit, using SD(1)+SD(2), or using SD(3) passes. |
| T3 · P2 | Receive Q at (1,1), use n=w/2 and write T at (2,2) while narrow. Delete it with DCH(1) at the same address and return to w. | Direct flush repeats Q, n−1 spaces and Y before B/Z. Upper CRLF repeats that body and its ending. ECH(1) and EL(0) at the same address pass. |
| T4 · P2 | As in T3, write T at (2,2). While T is present, widen to (n+1)×28. Erase it at its new address (2,1) with ECH(1) and return to w. | The same three paths replay the upper body, here with n spaces between Q and Y. ECH before the one-column expansion passes. |
| T5 · P2 | Record A/B/C/D/E, edit E to `+`, insert row 2, overwrite rows 3/4/5 with Z/Y/X. In margins 2–5 issue four single SUs and leave E edited. | The scrolls emit zero, Z, Y, X. Direct flush drops A, and upper CRLF gives only the ending. SU(4) and SU(1)+SU(3) preserve A. |
| T6 · P2 | Record A/B/C/D/E and edit A and B to `+` and `!`. Insert row 5, overwrite rows 3/4 with Z/Y, then issue SD(2)+SD(1) in margins 3–5. Widen to (w+1)×28, restore A and B on the same physical row at (1,1) and (1,w+1), then return to w. | Direct flush replays E after A/B. Lower CRLF replays E and its ending. A fixed-width undo passes on both DLLs. Undoing after returning to w also passes on the candidate. The final display and wrap flags match the fixed-width result. |
| T7 · P2 | Receive Q followed by HT at (1,w−2), insert one cell at (1,2) after Z, then resize to n=w−1 and back. Erase the last cell at (1,w) with ECH(1). | Text adds a space between Q and Y. Omitting the post-Z ICH passes. |
| T8 · P2 | Receive `Q界` at (1,1), shrink to n=max(3,w/2), and overwrite the lead of 界 at (1,2) with T. Return to w. | Text records `QT Y` where `QTY` is due. With a combining acute on both the overwritten and replacement characters, the extra space still appears after the replacement grapheme. |
| T9 · P2 | Repeat T2 with F left untouched. Restore E after SD(2)+SD(1). | Only A/B remain due. The candidate replays F and the previous DLL replays E/F. On the candidate, lower CRLF gives `FFFF\r\n` at width 4. Omitting the initial E edit and its undo passes on both DLLs. |

**Expected-output matrix**

Use a fresh session for each column. `N` denotes CRLF and `0` means zero
bytes. Each letter A–F denotes a full row of that letter. `E′` and `F′`
have first bytes `+` and `?` respectively. `Z` in cell cases is a single
byte. Juxtaposition denotes concatenation. The arrow separates the addressed
CRLF from its following flush. A second flush gives zero in every case.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. D restored after both retirements | 1/5 | `D` | `N` → `D` | `DN` → `0` |
| T2. E restored, independent F edit remains | 2/7 | `ABEF′` | `ABN` → `EF′` | `EF′N` → `AB` |
| T3/T4. Temporary continuation character removed and prior spelling restored | 1/3 | `BZ` | `0` → `BZ` | `BN` → `Z` |
| T5. E edit remains after all retirements | 1/6 | `AE′` | `AN` → `E′` | `E′N` → `A` |
| T6. A and B restored on a coalesced row | 2/6 | `AB` | `ABN` → `0` | `0` → `AB` |
| T7/T8. Changed upper spelling U, then B and Z | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T9. E restored and F untouched | 2/7 | `AB` | `ABN` → `0` | `0` → `AB` |

In T7, U is w−2 ASCII spaces followed by `QY`. In T8 it is `QTY`.
An outstanding edit on F keeps the entire E/F revision due in T2. When a
temporary T is removed in T3/T4, the upper spelling and its earlier ending
are covered again. In T7/T8 a new upper spelling is due, so an extra space is
observable on each of the three submission paths.

**Receive time when one archived row inherits many edits**

The Review 123 workload now finds only matching history rows. With 18,400
unrelated groups in 92,000 archived rows, twelve visible edits, splits and
restorations took 54.190 ms on the previous DLL and 0.424 ms on the candidate.
With 92,000 ordinary revised rows, the same batch took 2.198 and 2.226 ms.

A new P2 concerns multiple edits inherited by the *same* archived row. Use
a screen of height k+5. Receive k+2 full-width runs, cycling A through X,
as one wrapped line with a final CRLF. Change the first cell of rows 3 through
k+2 to `+`, in reverse row order. Insert row 2, overwrite row 3 with Zs,
issue SU(2) in margins 2–3, and reset the margins. Reduce the height by one
to move only the A row to history. Time a single receive that restores all k
edited cells to their original letters. Flush returns the expected remaining
runs and the following flush returns zero. Each time below is the median of
nine alternating trials per DLL.

| Width | Edits restored | Location of A | Previous median | Candidate median |
| ---: | ---: | --- | ---: | ---: |
| 80 | 254 | History | 4.387 ms | 9.912 ms |
| 4 | 498 | History | 11.671 ms | 19.709 ms |
| 80 | 498 | History | 15.376 ms | 23.473 ms |
| 80 | 498 | Screen | 13.445 ms | 10.905 ms |

When a single edit is restored, the archived row loses one owner. Updating
the history index removes every old `(owner, position)` pair for the row and
reinserts every surviving pair. Restoring k owners takes k² pair updates,
including 248,004 updates for 498 removals in the largest example. Update
only the association that changed and retain both the unrelated-history and
shared-row workloads as controls.

#### Review 125 — Restoring edits between scrolls and across a width change

Windows x64 Release `96C7E635` passes all 54 public-ABI submission paths for
the nine conditions in [Review 124](https://github.com/TabTty/TabTty/issues/271#issuecomment-7456389743).
T1–T3 below pass on the previous DLL `CA9C9D74` and fail on the candidate.
T4–T9 reproduce on both. T1–T8 reproduce at widths 4 and 80. T9 reproduces
at width 4 and has a passing 80-column control.

**Reproduction and observed output**

Use normal-screen Text recording at w×24 with sufficient history. For each
scroll case, receive the specified full-width letter runs as a single logical
line followed by CRLF. An edit or undo changes the first cell unless another
column is specified. Z/Y/X overwrites fill the named row. Addresses are
one-based. Reset the margins before the final submission. The scroll calls
themselves returned the expected replacement bytes in every case.

For the cell cases, record A/B and CRLF, erase row 1, insert row 2, write XY
beginning at (1,w) and insert a cell at (1,2). Receive the case-specific
input, send CRLF at (2,2), then write one Z at (4,1). Perform the stated
post-Z edit, resize to n×28 and return to w×24 as specified. The final
display rows and wrap flags match the fixed-width control. The same logical
edits performed before resizing also give the expected bytes.

| ID | Preparation and operation | Observed result and control |
| --- | --- | --- |
| T1 · P2 | Record A/B/C/D/E. Edit A and E to `+`, insert row 2 and overwrite rows 3/4/5 with Z/Y/X. Issue four single SUs in margins 2–5. Immediately after the second SU, restore A on row 1 and E on row 6. | The SUs emit zero, Z, Y and X. Direct flush then repeats A before E. Upper CRLF repeats A, and a lower CRLF leaves A for flush. Restoring both edits after the fourth SU passes on both DLLs. |
| T2 · P2 | Receive Q at (1,1) and use n=w/2. While narrow, write T at (2,1). Widen by one column to (n+1)×28. Erase T at its new address (1,n+1) with ECH(1), then return to w. | The candidate replays Q, n spaces and Y, although the upper spelling and ending have already been recorded. Erasing T before widening by one column passes. |
| T3 · P2 | Receive `Q界` at (1,n−1) with n=w/2. While narrow, write one literal ASCII space at (2,1), then return to w. | The upper spelling has only one space between Q and Y. Two are due after overwriting the wide character. The fixed-width spelling, the edit-before-resize spelling and the old DLL agree on both spaces. |
| T4 · P2 | Record A/B/C/D/E, edit E to `+`, insert row 3 and overwrite rows 4/5 with Z/Y. In margins 3–5 issue SU(2)+SU(1), then restore E on row 6. | Flush repeats A/B before E. Restoring E on either side of the margin reset gives the same result. SU(1)+SU(2) passes. |
| T5 · P2 | Record A/B/C, edit C to `+`, insert row 3, edit A to `?` and overwrite row 2 with Zs. Set margins 2–3, restore C on row 4, then issue two single SDs. | The scrolls emit zero then Z. Direct flush repeats C after the edited A. A lower CRLF resubmits C and its ending. A single SD(2) or omitting the initial C edit and its undo passes. |
| T6 · P2 | Record A/B/C/D/E and edit A/B/E to `+`, `!` and `?`. Insert row 5, overwrite rows 3/4 with Z/Y and issue SD(2)+SD(1) in margins 3–5. Widen to (w+1)×28, restore A and E on rows 1 and 6, return to w and restore B on row 2. | The log repeats E after A/B. The same undo order at fixed width passes on both DLLs. Restoring all three while wide passes on the candidate. The combining-mark variant below has the same output error. |
| T7 · P2 | Receive Q, HT and one literal space at (1,w−2). After Z use ICH(1) at (1,2). Set n=w−1 and erase the final cell with ECH(1) after returning to w. | The log drops all w−2 leading spaces before QY, at both widths. Erasing the last two cells instead correctly yields Y. |
| T8 · P2 | Receive 界 at (1,1) and use ICH(1) at (1,2) after Z. Narrow to n=max(3,w/2), use DCH(1) at (1,1), then return to w. | A CRLF on row 3, which displays Bs, submits `Z\r\n` and leaves Y followed by the Bs for flush. Direct flush and upper CRLF both pass. |
| T9 · P2 | At width 4, receive Q then HT at (1,1). After Z use ICH(1) at (1,2), resize 4→3→4 and use ECH(1) at (1,4). | The upper body and ending are already covered. The candidate replays Q, two spaces and Y. The previous DLL replays Q, three spaces and Y. At 80→79→80 both match the fixed-width control, whose revised upper body is Q, eight spaces and Y. |

For the T6 combining-mark variant, start with a combining acute (U+0301)
on the first B and leave E untouched throughout. Edit A and that B before
inserting row 5. After the same two SDs, widen and restore A at (1,1), then
write B at (1,w+1). Return to w *before* receiving the combining acute that
completes B. Both DLLs restore the original display and replay E. Finishing
the restored grapheme at fixed width passes. On the candidate, finishing it
before returning to w also passes.

**Expected-output matrix**

Each column starts in a fresh session. A through E denote full-width runs.
`A′` is A with its first byte replaced by `?`. `Z` in cell cases is one byte.
`N` denotes CRLF, `0` is zero bytes and juxtaposition denotes concatenation.
The arrow separates the addressed CRLF from the next flush. A second flush
returns zero in every cell.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1/T4. Only E remains due | 1/6 or 2/6, respectively | `E` | `N` → `E` | `EN` → `0` |
| T2/T9. The upper spelling and its ending are covered | 1/3 | `BZ` | `0` → `BZ` | `BN` → `Z` |
| T3/T7/T8. A revised upper spelling U, then B and Z | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T5. Only the independent A edit remains | 1/4 | `A′` | `A′N` → `0` | `0` → `A′` |
| T6. The covered E remains quiet after all edits are restored | 2/6 | `AB` | `ABN` → `0` | `0` → `AB` |

For T3, U is n−2 spaces, Q, two spaces, then Y. For T7 it is w−2 spaces
followed by QY. For T8 it is Y. T9's matrix row describes the four-column
case. In the T6 combining-mark variant the B run includes its original
combining acute. Body coverage, the recorded ending and the row addressed
by the CRLF are independently observable on these paths.

**Height-only resize and the shared-owner history index**

S1 · P2. Use the Review 124 shared-row workload with 498 active edits and a
4×503 screen. Shrink to 4×502. Only the A row enters history, bringing all
498 owner/position pairs into an empty history index. The packaged DLLs both
report 248 bytes of additional display-model headroom and 8,576 bytes for
the Text model, a combined 8,824 bytes. Preparing and applying at those
limits succeeds, and final storage grows by 8,328 bytes.

A Release test build forwards allocation requests to Rust's `System`
allocator and records requested sizes and returned addresses. On the
candidate and the previous build, a resize moved a 4,096-byte index buffer while growing it to
8,192 bytes. Counting the source and destination of that move gives 12,672
bytes of transient growth, **3,848 bytes above the combined reservation**.
The highest increase after completed allocator calls was 8,576 bytes.
The peak is calculated from the sizes and addresses of the allocator requests. The
same Text bytes and empty second flush are obtained after growing and
shrinking the screen again.

`InheritedRevisionRows::growth` estimates the final buffer while `update`
inserts each association individually. Reserve space for the incoming pairs
in one allocation or budget for the intermediate buffer during a move.
Check the peak inside apply as well as the retained allocation after apply.
This follows the [pre-mutation peak reservation requirement](../specification/native-terminal-core.md).

The Review 124 receive-time regression itself is fixed. With the 498-owner
row in history, restoring its edits in one receive took 25.087 ms on the
previous DLL and 13.629 ms on the candidate at width 4. At width 80 the
medians were 25.746 and 16.960 ms. Each comparison used five alternating
trials per DLL with exact-byte checks on both flushes.

#### Review 126 — Cell edits, restored scroll fragments and bulk history growth

Windows x64 Release `1D4C8881` passes all 60 public-ABI submission paths for
the nine Text cases and the combining-mark variant in
[Review 125](https://github.com/TabTty/TabTty/issues/271#issuecomment-7456753718).
The previous shared-owner reservation case also passes. The following Text
cases reproduce at both 4 and 80 columns. T1 and T2 pass on the previous DLL
`96C7E635`. T3–T10 and S1 reproduce on both DLLs.

**Review results**

Use normal-screen Text recording at w×24 with sufficient history. Coordinates
are one-based (row, column). A through E denote runs of w copies of the named
letter. For the cell cases T1–T5, record AB followed by CRLF, erase row 1,
insert row 2, write XY starting at (1,w) and insert one cell at (1,2).
Receive the case-specific input, send CRLF at (2,2) and write a single Z
at (4,1). Make the remaining edits and resizes described below. Intermediate
widths use 28 rows and the return to w uses 24. For T6–T10, record the named
runs as one logical line followed by CRLF. Z and Y replacements fill their
physical row. Reset the margins after the scrolls. In each case the final
display text and wrap flags match the passing control.

| ID | Operation | Observed result and control |
| --- | --- | --- |
| T1 · P2 | Receive `Q界` at (1,1). Narrow to n=max(3,w/2), replace the lead cell of 界 at (1,2) with one ASCII space, then return to w. Both cells of 界 fit on the narrow row. | The revised upper text is `Q  Y`. The fixed-width control, the edit before narrowing and the previous DLL all produce `Q Y`. |
| T2 · P2 | Receive Q at (1,1). At the same narrow width, delete one empty cell at (1,2) with DCH(1), then return to w. | The upper body `QY` becomes due again, including its ending on an upper CRLF. Deleting an actual R from QR passes. Starting with 界 and deleting the empty cell at (1,3) also replays the covered upper body, `界Y`. |
| T3 · P2 | Receive Q at (1,1). Narrow to n=w/2, write T at (2,1), widen to **w+1** and erase T at (1,n+1) with ECH(1). Return to w. | Flush repeats Q, w−1 spaces and Y. Erasing T at its narrow address before widening keeps the upper body and ending covered. |
| T4 · P2 | Receive Q at (1,1). Narrow to n=w/2, write TS at (2,1), widen to **n+1** and erase only T at (1,n+1). Return to w. | The candidate emits `QSY`, dropping all n spaces between Q and S. Erasing T before widening retains the spaces. Both releases drop the spaces, and the candidate addresses the correct B row on a lower CRLF. |
| T5 · P2 | Receive HT at (1,w−3). After Z, insert one cell at (1,2), resize w→w−1→w and erase the final two cells with ECH(2) at (1,w−1). | Both DLLs emit w spaces before Y. The fixed-width edit yields one space at width 4 and 78 spaces at width 80. Completing the edit before the round trip gives the same expected bytes. |
| T6 · P2 | Record ABC, change the first C to `+`, insert **two** rows at row 3, change the first A to `?` and fill row 2 with Z. Set margins 2–4, restore C at (5,1) and scroll down SD(1)+SD(2). | The scrolls emit zero then Z. Flush repeats C after the edited A. Using SD(3) or restoring C after the last scroll keeps C covered. |
| T7 · P2 | Record ABCD, change the first A to `+`, insert row 4, change the first B to `?` and fill row 3 with Z. Set margins 3–4, restore A at (1,1) and scroll down SD(1)+SD(1). | The scrolls emit zero then Z. Flush repeats D after the upper AB edit. SD(2) or omitting the temporary A edit and its undo keeps D covered. |
| T8 · P2 | Record ABCDE, change (5,1) to `!`, insert row 2, change (5,2) to `"` and (1,1) to `#`. Fill row 3 with Z. In margins 2–3 issue SU(1)+SU(1). Widen to w+1, restore E at (5,w), return to w, then restore D at (5,2) and A at (1,1). | The scrolls emit zero then Z. Flush repeats A before CDE. An upper CRLF repeats A as well. Restoring the same cells at fixed width submits only CDE on flush. |
| T9 · P2 | Record ABC, change (3,2) to `!`, insert row 3, change (1,3) to `"`, (4,1) to `#` and (1,2) to `$`. Fill row 2 with Z. In margins 2–3 issue SD(1)+SD(1). Narrow to w−1, restore C at (5,2) then (5,1), return to w, then restore A at (1,3) then (1,2). | The scrolls emit zero then Z. Flush loses the entire A run, and an upper CRLF records only the ending. With the same undo order at fixed width, flush records A once. |
| T10 · P2 | Record ABCDE, change (5,2) to `!`, insert row 2, change (6,1) to `"` and (5,2) to `#`. Fill rows 3/4 with Z/Y. In margins 2–4 issue SU(1)+SU(2). Widen to 2w, restore E at (5,w+1) and (5,w+2), then return to w. | The scrolls emit zero then ZY. A flush before restoring D repeats A before the still-edited D and restored E. At fixed width the same flush gives only D′E. After that flush, restoring D at (5,2) gives the expected DE on a fresh flush. |

**Expected-output matrix**

Each column starts in a fresh session. `N` denotes CRLF, `0` denotes zero
bytes and adjoining symbols are concatenated. The arrow separates the output
of the addressed CRLF from the following flush. Another flush yields zero in
all paths. A′ and B′ have `?` in their first cell. D′ has `#` in its second
cell. B is a full run and Z is a single byte in T1–T5.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. U = Q, one space, Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T2/T3. Upper body and ending covered | 1/3 | `BZ` | `0` → `BZ` | `BN` → `Z` |
| T4. U = Q, n spaces, SY | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T5. U = one space then Y at width 4, or 78 spaces then Y at width 80 | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T6. Only A′ due | 1/5 | `A′` | `A′N` → `0` | `0` → `A′` |
| T7. Only AB′ due | 2/5 | `AB′` | `AB′N` → `0` | `0` → `AB′` |
| T8. CDE due, upper ending open | 1/6 | `CDE` | `N` → `CDE` | `CDEN` → `0` |
| T9. A due, lower body and ending covered | 1/4 | `A` | `AN` → `0` | `0` → `A` |
| T10. D′E due before D is restored | 1/6 | `D′E` | `N` → `D′E` | `D′EN` → `0` |
| T10. After flushing D′E and restoring D | 1/6 | `DE` | `N` → `DE` | `DEN` → `0` |

For T1–T5, the edit covers only the cells it changes. Carry the literal
space, omitted wrap padding and tab extent independently when projecting the
row. For T6–T10, preserve the body and ending already submitted for each
surviving fragment. An undo can complete at a different width or between
two submissions. Apply the coverage at each submission, including the flush
before the last undo in T10.

**S1 · P2 — Height-only resize with many distinct edited rows**

On a 4×502 screen, record 499 copies of `A\r\n`, replace the A in each row
with B, then shrink to 4×3. Both packaged DLLs admit 248 bytes of additional
display-model storage and 4,384 bytes of Text-model storage. Reducing the
Text reservation by one byte rejects preparation. At the advertised limit,
apply succeeds, flush emits 499 Bs, and a second flush returns zero.

| Workload | Combined reservation | Previous peak | Candidate peak |
| --- | ---: | ---: | ---: |
| 499 distinct edited rows move to history | 4,632 B | 6,432 B | 6,432 B |
| Same rows without edits | 496 B | 488 B | 488 B |
| Review 125 control, one row with 498 inherited owners moves to history | 8,824 B | 12,672 B | 8,600 B |

Peaks come from matching Release builds instrumented with a forwarding
allocator. They count both live buffers when a reallocation changes address.
The ordinary revised-row index grows incrementally during apply. Its retained
growth of 4,136 bytes fits, but the 6,432-byte transient peak exceeds the
reservation by 1,800 bytes. Reserve space for the incoming revised rows
before moving the first row, or cover the intermediate reallocation peak
in the reservation. Keep the distinct-row and inherited-owner workloads as
independent checks of the [resize reservation contract](../specification/native-terminal-core.md).

#### Review 127 — Erasing wrap padding and restoring edits around scrolls

Windows x64 Release `9771CE61` passes the 66 public-ABI submission paths
from Review 126, including both submission points in T10. All six additional
paths for T2 with a wide character pass. The previous 499-row history-index
case also fits its reservation. T1 below fails on the candidate and passes on
the previous DLL `1D4C8881`. T2–T10 and S1 reproduce on both.

**Text review results**

Use a normal screen of width w (4 or 80), 24 rows, sufficient history and
one Text recording interval. Coordinates are one-based (row, column).
A through E denote runs of w identical letters. For T1–T5 use the Review
126 cell preparation. Record AB and CRLF, erase row 1, insert row 2, write
XY from (1,w) and insert a cell at (1,2). Receive the indicated input, send
CRLF at (2,2), then write one Z at (4,1). Use 28 rows at intermediate widths
and 24 on return. The final screen text and wrap flags agree with the
fixed-width control in all five cases.

| ID | Operation | Observed output and passing control |
| --- | --- | --- |
| T1 · P2 | Receive Q at (1,1), narrow to n=w/2 and write T at (2,1). Expand to w×28, erase the already-empty cell immediately after T at (1,n+2) with ECH(1), then return to w×24. | All three submissions insert n−1 extra spaces between T and Y. At width 4 the candidate gives `Q T Y`, and the previous DLL gives `Q TY`. Erasing before expanding passes on both. |
| T2 · P2 | Receive Q, narrow to n=w/2 and write TS at (2,1). Widen to n+1, erase S at (2,1) with ECH(1), and return to w. | Both DLLs emit `QTY`, losing n−1 spaces before the surviving T. Erasing S before widening retains the gap. |
| T3 · P2 | Receive 界 at (1,1), narrow to max(3,w/2), overwrite (1,1) with one ASCII space, then return to w. Both halves of the glyph fit on the narrow row. | Both DLLs emit two spaces before Y. The fixed-width edit and the edit before narrowing emit one. The corresponding edit of 界 after an initial Q passes on the candidate. |
| T4 · P2 | Receive HT at (1,w−3). After Z, insert a cell at (1,w−1), resize w→w−1→w and erase the last cell at (1,w) with ECH(1). | Both DLLs drop the revised upper body and its ending. The same final edit at fixed width records w−2 spaces followed by Y. |
| T5 · P2 | Receive Q, narrow to n=w/2, and write T followed by one literal space at (2,1). Widen to n+1, delete one cell with DCH(1) at (1,n), then return to w. | A CRLF at (3,1), on the visible B row, submits Z from row 4 and leaves B for flush. Direct flush and upper CRLF pass at width 4. At width 80 the upper spelling also contains 38 extra spaces after T. Doing the edit at fixed width gives the expected spelling and addresses B. |

For T6–T10, receive the named runs as one logical line followed by CRLF.
Z and Y replacements fill their physical rows. Each independent scroll
produces the indicated bytes. Reset margins after the stated operations.

| ID | Operation | Observed output and passing control |
| --- | --- | --- |
| T6 · P2 | Record ABCD, edit the first A to `+`, insert row 4, edit the first B to `?`, and fill row 3 with Z. In margins 3–4 issue SD(1)+SD(1), which emit zero then Z. **After** both scrolls restore A at (1,1). | Direct flush appends D to the revised AB. A CRLF on row 5 repeats D and its ending. A single SD(2) passes. On the candidate, restoring A before the scrolls also passes. |
| T7 · P2 | Record ABC. Write `+` at (3,2) and (1,2), insert row 2, put `?` at (4,3) and fill row 3 with Z. In margins 2–3 issue SU(1)+SU(1), which emit zero then Z. Restore A at (1,2). | The outstanding edit to C still applies to the original line. Both DLLs lose A on flush and emit only CRLF on row 1. SU(2), restoring A before the scrolls, or omitting A's temporary edit all retain A. |
| T8 · P2 | Record ABCDE. Write `+` at (2,2) and (5,1), insert row 5, put `?` at (2,1) and fill rows 3/4 with Z/Y. In margins 3–5 issue SD(1)+SD(2), which emit zero then ZY. Restore E at (6,1). | The outstanding edit to B also keeps E due. Both DLLs lose E on flush, and row 6 emits zero on CRLF. SD(3), restoring E before scrolling, or omitting its temporary edit all retain E. |
| T9 · P2 | Record ABCDE. Write `+` at (2,2) and (5,1), insert two rows at row 3, and fill rows 5/6 with Z/Y. In margins 3–6 issue SU(2)+SU(1), which emit zero then Z. Restore B at (2,2) and E at (7,1), then issue the final SU(1), which emits Y. | Flush repeats AB before E, and a CRLF on row 2 repeats AB with its ending. Restoring both edits before the first or after the last scroll keeps AB covered. |
| T10 · P2 | Record ABCDE. Write `!` at (5,2) and `"` at (1,2), insert row 3, put `#` at (5,2) and fill row 4 with Z. In margins 3–4 issue SU(1)+SU(1), which emit zero then Z. Reset margins, restore E at (6,2), widen to (w+2)×28 and restore A at (1,2). Submit **while still wide**, before restoring D. | Both DLLs repeat AB ahead of the revised D and restored E. The same undo order at fixed width yields just D′E. After the intermediate flush, restoring D at (5,2) and returning to w yields DE on the next flush. Checking only that last flush misses the duplicate. |

**Expected-output matrix**

Each column starts in a fresh session. N is CRLF and 0 is zero bytes. The
arrow separates the addressed CRLF from the immediately following flush.
Another flush yields zero throughout. In T1–T5, Z is one byte and B is a
full row. In T6, B′ starts with `?`. In T7, the second and third cells of
C′ are `+` and `?`. In T8, B″ starts with `?+`. In T10, D′ has `#` in its
second cell.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1/T2. U = Q, n−1 spaces, TY | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T3. U = one space followed by Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T4. U = w−2 spaces followed by Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T5. U = Q, n−2 spaces, T, one literal space, Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T6. Only AB′ due | 2/5 | `AB′` | `AB′N` → `0` | `0` → `AB′` |
| T7. A and C′ due | 1/4 | `AC′` | `AN` → `C′` | `C′N` → `A` |
| T8. AB″ and E due | 2/6 | `AB″E` | `AB″N` → `E` | `EN` → `AB″` |
| T9. E due, upper ending open | 2/7 | `E` | `N` → `E` | `EN` → `0` |
| T10. D′E due at the wider size, upper ending open | 2/6 | `D′E` | `N` → `D′E` | `D′EN` → `0` |

An erase can preserve a gap before a surviving character while leaving the
padding after that character omitted. Preserve both facts through a width
change. A CRLF selects the visible row at the time it is received. For a
split line, undoing one edit preserves the obligations of other edits that
are still active. Check the outstanding body and ending when each fragment
is submitted, including between two scrolls or before returning to the
original width.

**S1 · P2 — Height-only resize of the screen and history row buffers**

At 4×3 with a retention limit of 378, receive 126 copies of `A\r\n` with
Text recording active. Increase the height to 126. Both packaged DLLs
accept 37,112 additional bytes per model. A one-byte reduction in the Text
reservation rejects the resize, and both flushes after a successful resize
are empty. Matching Release builds with forwarding allocator instrumentation
show a peak 15,880 bytes above the combined reservation. The result repeated
three times on each build. Peaks include both buffers when a reallocation
moves and are calculated from the requested sizes and returned addresses.

| Operation | Combined reservation | Previous peak | Candidate peak |
| --- | ---: | ---: | ---: |
| Grow 4×3 to 4×126 | 74,224 B | 90,104 B | 90,104 B |
| First grow to 4×63 and return to 4×3, then grow to 4×126 | 74,224 B | 55,544 B | 55,544 B |
| At 4×129 widen the empty screen to 5×129, receive the same 126 lines, then shrink to 5×3 | 74,224 B | 87,800 B | 87,800 B |
| Review 126 S1, shrink with 499 edited rows | 4,632 B | 6,432 B | 4,448 B |

With a single display model, growing 4×3 to 4×126 reaches 54,392 bytes
against 37,112 reserved. The row buffer grows incrementally as rows move
between history and the active screen. Reserve the destination buffer once
before the transfer or account for intermediate reallocations. Verify the
peak during apply in both directions against the
[native resize reservation contract](../specification/native-terminal-core.md).

#### Review 128 — Restoring both fragments and moving an edited row through history

Windows x64 Release `E7ECD7B3` passes all 66 Review 127 Text submission
paths, including both submission points in T10. The previous screen-buffer
reservation case passes in both directions. T1–T3, T11 and S1 below pass on
the previous DLL `9771CE61` and fail on the candidate. T4–T10 reproduce on
both DLLs. All Text cases were checked at 4 and 80 columns.

**Reproduction and observations**

Use normal-screen Text recording, an initial size of w×24, sufficient
history, and one-based (row, column) coordinates. A through G denote full
rows of the named letter. A scroll preparation records those runs as one
logical line followed by CRLF. Replacement Z/Y rows fill the named row.
In the cell cases, B is a full row and Z is a single byte.

| ID | Operation | Observation and control |
| --- | --- | --- |
| T1 · P2 | Record ABC. Replace the first A and C with `+`, insert row 2, put `?` at (4,3), fill row 3 with Z and set margins 2–3. Issue SU(1)+SU(1), restore A at (1,1), restore C at (4,1), and reset margins. | The scrolls emit zero then Z. Flush repeats A before the independently edited C. An upper CRLF repeats A as well. A single SU(2) and omitting both temporary edits each give the expected bytes. |
| T2 · P2 | Record ABC. Replace the first A and C with `+`, insert row 3, put `?` at (1,3), fill row 2 with Z and set margins 2–3. Issue SD(1)+SD(1), restore C at (4,1), restore A at (1,1), and reset margins. | The scrolls emit zero then Z. Flush repeats C after the independently edited A, and a lower CRLF repeats C and its ending. A single SD(2) and omitting both temporary edits pass. |

For T3–T7, use the Review 127 cell preparation. Record AB followed by CRLF,
erase row 1, insert row 2, write XY starting at (1,w), and insert one cell
at (1,2). Receive the case-specific input, send CRLF at (2,2), then write
one Z at (4,1). Use 28 rows at intermediate widths and 24 on return.
The final display text and wrap flags match the fixed-width controls.

| ID | Operation | Observation and control |
| --- | --- | --- |
| T3 · P2 | Position at (1,1) with no additional text during preparation. After Z, narrow to w−2, write T followed by one literal space at (2,1), widen to w, delete three cells at (1,w−2) and return to w×24. | DCH(3) removes the temporary edit but reopens Y and its ending. Direct flush yields YBZ, while a CRLF on row 1 yields Y and CRLF. DCH(2) at (1,w−1) passes on both DLLs. |
| T4 · P2 | Receive Q at (1,1). Narrow to n=w/2, write T at (2,1), widen to **w+1**, erase the empty cell at (1,n+2) with ECH(1), then return to w. | Flush inserts n−1 extra spaces between T and Y. Widening to w×28 instead passes on the candidate. Both versions pass with the edit completed at fixed width before the round trip. |
| T5 · P2 | Receive Q at (1,1). Narrow to n=w/2, write TS at (2,1), widen to **n+2**, erase S at (1,n+2) with ECH(1), then return to w. | Exactly one extra space appears after T. The n−1 spaces before T are correct. Completing the edit at the initial width passes. |
| T6 · P2 | Receive HT at (1,w−3). After Z, insert a cell at (1,w−1), resize w→w−1→w and erase the final three cells with ECH(3) at (1,w−2). | The log contains w spaces followed by Y. The fixed-width edit leaves w−3 spaces before Y. The previous single-cell erase case now passes on the candidate. |
| T7 · P2 | With n=max(3,w/2), receive 界 followed by one literal space at (1,n−1). After Z, narrow to n, delete one cell at (1,n−2), then return to w. | Direct flush and upper CRLF pass. CRLF addressed to the visible B on row 3 emits Z from row 4 and leaves B for flush. The fixed-width edit addresses B. |

T8–T10 vary the **height** in three Review 127 scroll preparations. Keep the
column count constant. Resize resets the margins, so reapply them to the
same logical rows each time. Controls repeat the margin changes at a fixed
height, or complete the height round trip before the first scroll. Both
controls pass on the candidate. Restoring the original height gives the same
display text and wrap flags as the control in each case.

| ID | Operation | Observation |
| --- | --- | --- |
| T8 · P2 | Use Review 127 T6 through the Z overwrite and margins 3–4. Shrink 24→22, set margins 1–2 and issue SD(1)+SD(1). Restore height 24 and margins 3–4 before undoing A at (1,1), then reset margins. | The scrolls emit zero then Z. Flush appends the already recorded D to AB′. Row 5 CRLF also replays D. |
| T9 · P2 | Use Review 127 T7 through the Z overwrite and margins 2–3. Restore A at (1,2) **before** the first SU(1). After that scroll, shrink 24→23, set margins 1–2 and issue the second SU(1). Restore height 24 and reset margins. | The scrolls emit zero then Z. The outstanding C edit still requires A. Direct flush loses A, and an upper CRLF records only the ending. |
| T10 · P2 | Use Review 127 T8 through the Z/Y overwrites and margins 3–5. Issue SD(1), shrink 24→22, set margins 1–3 and issue SD(2). Restore E at its current (4,1), return to height 24 and reset margins. | The scrolls emit zero then ZY. The outstanding B edit still requires E. Flush loses E. A CRLF on row 6 yields zero instead of E and its ending. |
| T11 · P2 | At w×24 record ABCDEFG. Write `!` at (5,4), `"` at (2,1), insert two rows at row 5, put `#` at (2,4) and `$` at (3,1), and fill row 4 with Z. In margins 4–6 issue SD(2)+SD(1), which emit zero then Z. Reset margins, restore B at (2,1) and (2,4), widen to (w+1)×28, restore E at (7,4) and return to w×24. | The candidate appends the three covered rows EFG to AB and the edited C. A lower CRLF resubmits all three rows and their ending. The previous DLL passes with reflow, and both DLLs pass when restoring the same cells at fixed width. |

**Expected-output matrix**

Each column uses a fresh session. N is CRLF and 0 is zero bytes. Each arrow
separates the CRLF result from the following flush. A second flush yields
zero throughout. In T1/T2 the prime denotes `?` in column 3. In T8, B′
starts with `?`. In T9, the second and third cells of C′ are `+` and `?`.
In T10, B″ starts with `?+`. In T11, C″ starts with `$`.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. C′ due, upper ending open | 1/4 | `C′` | `N` → `C′` | `C′N` → `0` |
| T2. Only A′ due, lower ending covered | 1/4 | `A′` | `A′N` → `0` | `0` → `A′` |
| T3. Y and its ending covered | 1/3 | `BZ` | `0` → `BZ` | `BN` → `Z` |
| T4/T5. U = Q, n−1 spaces, TY | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T6. U = w−3 spaces followed by Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T7. U = n−3 spaces, 界, one received space, Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T8. Only AB′ due | 2/5 | `AB′` | `AB′N` → `0` | `0` → `AB′` |
| T9. A and C′ due | 1/4 | `AC′` | `AN` → `C′` | `C′N` → `A` |
| T10. AB″ and E due | 2/6 | `AB″E` | `AB″N` → `E` | `EN` → `AB″` |
| T11. U = ABC″, lower body and ending covered | 3/9 | `U` | `UN` → `0` | `0` → `U` |

After both pre-split edits are undone in T1 and T2, the remaining edit
belongs to the part that received it after the split. The new upper ending
and the previously submitted lower ending retain their individual states.
In T8–T10, moving a row into or out of scrollback preserves both the pending
edits it shares with other rows and the body and ending already submitted.

**S1 · P2 — Restoring an edited row from history exceeds the resize reservation**

Use 80×72, retention 216, and Text recording. Receive 2,800 copies of A as
one wrapped logical line followed by CRLF. For i from 0 through 32, write
`+` at (1,i+1) and insert one row at (35−i,1). Shrink the height to 71,
then grow it back to 72. Both packaged DLLs admit the grow at 248 additional
bytes per model and reject it with the Text limit one byte lower. Flush
returns 33 plus signs followed by 2,767 As on both, and the next flush is
empty.

| Workload | Combined reservation | Previous peak | Candidate peak |
| --- | ---: | ---: | ---: |
| Return the row with 33 pending edits to the screen | 496 B | 488 B | 912 B |
| Return the row with 65 pending edits to the screen | 496 B | 488 B | 1,680 B |
| Review 127 S1, grow 4×3 to 4×126 | 74,224 B | 90,104 B | 72,824 B |
| Review 127 S1, shrink 5×129 to 5×3 | 74,224 B | 87,800 B | 71,672 B |

The peaks come from matching Release builds with a forwarding allocator
and include simultaneous buffers when reallocation changes address. With
33 edits the candidate also reaches 656 bytes after completed allocations,
already above the 496-byte reservation. Returning a row to the screen calls
`settle_inherited_scroll_revisions`, which collects the active edits in a
temporary vector before finding that all remain active. Avoid allocating
for that case and cover temporary storage on the partial-restoration path
in the [pre-mutation reservation](../specification/native-terminal-core.md).

#### Review 129 — Restored edits, erased cells and scrolling through retained history

Windows x64 Release `4148087B` passes the 66 Text submission paths from
Review 128. The resize that returns a row with 33 or 65 pending edits to
the screen now peaks at 488 B within the combined 496 B reservation.
T1–T4 and S1 below are regressions from `E7ECD7B3`. T5–T8 reproduce on
both versions. Each Text result was verified through the public ABI at 4
and 80 columns.

**Reproduction and observations**

Start at w×24 with Text recording enabled on the normal screen. Coordinates
are one-based (row, column). In scroll cases, record the named runs as one
logical line followed by CRLF. Each capital letter denotes w copies of that
letter. Z and Y overwrites fill their row. In cell cases, B is a full run
and Z is one received character.

| ID | Operation | Observed result and passing control |
| --- | --- | --- |
| T1 · P2 | Record ABCD. Write `+` at (1,1), insert two rows at row 4, fill rows 2 and 3 with Z and Y, and set margins 2–5. Issue SD(1), SD(2), restore A at (1,1), issue SD(1), then reset margins. The scrolls emit zero, Y and Z. | Direct flush yields AD. D and its ending had already been submitted. A single SD(4) followed by the same restoration and a run omitting the temporary edit both yield A. |
| T2 · P2 | Record ABCDEF. Write `!` at (1,1) and `"` at (6,1), insert two rows at row 4, write `#` at (2,4) and `$` at (7,3), and fill row 3 with Z. In margins 3–5 issue SD(1) and SD(2), then reset margins. Widen to 2w×28, restore F at (6,1) and E at (5,w+3), return to w×24, then restore A at (1,1). | Flush appends the covered DEF to the independently edited upper part. Row 8 CRLF resubmits DEF and its ending. The previous DLL and the equivalent fixed-width edits preserve coverage. |

For T3–T6, record AB and CRLF, erase row 1, insert one row at row 2,
write XY starting at (1,w), and insert one cell at (1,2). Receive the
case-specific input, send CRLF at (2,2), then write Z at (4,1). Use 28
rows at intermediate widths and return to w×24. In these four cases the
final screen text and wrap flags match the fixed-width control.

| ID | Operation | Observed result and passing control |
| --- | --- | --- |
| T3 · P2 | Receive Q at (1,1) during preparation. Narrow to n=w/2, write TSU at (2,1), widen to n+2, erase S with ECH(1) at (1,n+2), then return to w. | The candidate drops the space between T and U. The previous DLL preserves it. At 4 columns U overwrote Y, while at 80 columns Y survives after U. |
| T4 · P2 | Receive Q at (1,1). Narrow to w−2, write 界 at (2,1), widen to w and erase its trailing cell with ECH(1) at (1,w). Return to w×24. | Erasing the whole temporary glyph reopens the covered Q, w−2 spaces, Y and their ending. The previous DLL and fixed-width control keep that text covered. |
| T5 · P2 | Receive Q at (1,1). Narrow to n=w/2 and write T at (2,1). Widen to w+1 before returning to w, with no further input. | Both DLLs add n−1 spaces between T and Y. Returning directly from n to w preserves the adjacent TY. |
| T6 · P2 | Let n=max(3,w/2). During preparation receive 界 followed by one literal space at (1,n−1). Narrow to n, issue DCH(2) at (1,n−2), then return to w. | Both DLLs emit only one space before Y. The equivalent deletion at fixed width leaves two spaces at w=4 and 39 at w=80. |
| T7 · P2 | Record ABCD. Write `+` at (1,2), insert a row at row 4, fill row 3 with Z, and set margins 3–4. Shrink to 23 rows, set margins 2–3, issue SD(1) twice, return to 24 rows, reapply margins 3–4, then reset margins. | The scrolls emit zero and Z. Both DLLs lose the entire pending D run. Fixed height, SD(2), and shrinking to 22 rows with margins 1–2 all preserve D. |
| T8 · P2 | Record ABCDEF. Write `!` at (2,1) and `"` at (6,2), insert two rows at row 4, write `#` at (8,4), and fill row 6 with Z. In margins 4–6 issue SU(1) and SU(2), then reset margins. Restore B at (2,1), widen to (w+1)×28, restore F at (8,1), and return to w×24. | Both DLLs repeat ABC before the pending lower part. Row 3 CRLF submits ABC plus its ending. Restoring F at (8,2) at fixed width gives the same display and wrap flags with the expected output. |

**Expected-output matrix**

Each column starts from a fresh session. N denotes CRLF and 0 denotes zero
bytes. The number pair gives the rows addressed by the two CRLF probes.
Every second flush returns zero. P is local to its row.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. A due, D and its ending covered | 1/6 | `A` | `AN` → `0` | `0` → `A` |
| T2. P = AB with # in column 4 of B | 2/8 | `P` | `PN` → `0` | `0` → `P` |
| T3. P = `Q T U` at 4 columns, or Q + 39 spaces + `T UY` at 80 | 1/3 | `PBZ` | `PN` → `BZ` | `BN` → `PZ` |
| T4. Upper body and ending covered | 1/3 | `BZ` | `0` → `BZ` | `BN` → `Z` |
| T5. P = Q + (n−1) spaces + TY | 1/3 | `PBZ` | `PN` → `BZ` | `BN` → `PZ` |
| T6. P = (n−1) spaces + Y | 1/3 | `PBZ` | `PN` → `BZ` | `BN` → `PZ` |
| T7. P = A with + in column 2, followed by B. D is due | 2/5 | `PD` | `PN` → `D` | `DN` → `P` |
| T8. P = EF with # in column 4 of F. Upper ending open | 3/8 | `P` | `N` → `P` | `PN` → `0` |

Restoring a pre-split edit releases its claim on the related fragments.
An outstanding edit made after the split keeps its own fragment due.
An outstanding pre-split edit can still require both surviving parts, even
while its row is in history. Track the ending separately from its body.
For cell edits, retain the spacing left by the actual write, erase or
delete operation across intermediate widths.

**S1 · P2 — Scrolling a two-row region scans the archived prefix twice**

Start at 4×24 with retention n+240. Record 4n copies of P followed by
`AAAABBBBCCCCDDDD` and CRLF as one logical line. Issue full-screen SU(19).
Write `+` at (1,1), insert one row at row 4, write `?` at (2,1), and fill
row 3 with Z. Set margins 3–4, shrink to height 22, set margins 1–2 and
issue SD(1) twice. The first scroll emits zero and the second emits four
Z bytes on both DLLs. Time the second scroll only.

| Archived P rows | Previous median | Candidate median |
| ---: | ---: | ---: |
| 100 | 0.051 ms | 0.143 ms |
| 5,000 | 0.069 ms | 7.652 ms |
| 45,000 | 0.064 ms | 78.908 ms |

Each median uses three alternating measurements per DLL. At 5,000 prefix
rows, instrumentation of the candidate counted 5,005 rows passed to
`inspect_recording_line` and 5,002 rows visited while gathering edit
owners in the same scroll. Limit both scans to the affected recording
state and retain the corrected output after growing back to 24 rows and
restoring A. That final flush must preserve the edited B and leave the
already submitted D covered.

#### Review 130 — Archived edits, scroll boundaries and the origin of blank cells

Windows x64 Release `6D1B41F5` passes the 48 Text submission paths in
Review 129. Its second one-row down-scroll also passes the previous
long-history timing control. T1–T4 below are regressions from `4148087B`.
T5–T8 and S1 reproduce on both versions. T6 fails at 80 columns and
passes at four. The other Text findings reproduce at both widths.

**Reproduction and observations**

Start on the normal screen at w×24 with Text recording active and
sufficient retention. Coordinates are one-based (row, column). For
T1–T3, start by recording the listed full-width runs as one logical line
followed by CRLF. A Z or Y overwrite fills its row.

| ID | Operation | Observed recording and passing control |
| --- | --- | --- |
| T1 · P2 | Record ABCD, replace the first D with `+`, insert a row at row 3 and fill row 4 with Z. Set margins 3–4, shrink to 22 rows, set margins 1–2 and issue SU(1) twice. Return to height 24, set margins 3–4, then reset margins. | The two scrolls emit zero and Z. The remaining pre-split edit still requires AB and the edited D, but the candidate drops AB entirely. An upper CRLF emits only its ending. The previous DLL and fixed-height control keep AB. |
| T2 · P2 | Record ABCD, replace the first B with `+`, insert a row at row 4 and fill row 3 with Z. Set margins 3–4, restore B at (2,1) and issue SD(1). Shrink to 22 rows, set margins 1–2, issue another SD(1), return to height 24, set margins 3–4, then reset margins. | The upper fragment is due as AB. The candidate emits only B, both on direct flush and on upper CRLF. The previous DLL and fixed-height control retain A. |
| T3 · P2 | Record ABCDE, replace the first A with `+`, insert a row at row 4 and fill rows 2 and 3 with Z and Y. In margins 2–4 issue SD(1) twice, restore A at (1,1), issue SD(1) again, then reset margins. | The scrolls emit zero, Y and Z. The candidate flushes ADE, including the previously submitted DE. Lower CRLF repeats DE and its ending. The previous DLL, a single SD(3) followed by the restoration, and omitting the temporary edit all yield only A on flush. |

In a diagnostic build, restoring the previous inspection range in
`prepare_displaced_text` fixed both T1 and T2. Restoring the previous
fallback bounds in `settle_owned_split_edit` fixed T3 independently.

For T4–T6, record AB and CRLF, erase row 1, insert one row at row 2,
write XY starting at (1,w), and insert one cell at (1,2). Receive the
specified Q or wide-character input, send CRLF at (2,2), and write a
single Z at (4,1). Use 28 rows at intermediate widths and return to
w×24 before probing. The final displayed rows and wrap flags match the
controls.

| ID | Operation | Observed recording and passing control |
| --- | --- | --- |
| T4 · P2 | Receive Q at (1,1). Narrow to n=w/2, write `T界` starting at (2,n−1), widen to w, and erase the unused cell at (1,w) with ECH(1). Return to w×24. | The candidate inserts a space between T and 界. This cell is unused because the double-width glyph wraps. The previous DLL and fixed-width edit preserve the adjacent characters. |
| T5 · P2 | Let n=max(3,w/2). Receive 界 followed by one literal space at (1,n−1). Narrow to n, issue DCH(2) **at the head of 界**, (1,n−1), then return to w. | Both versions emit one space before Y. The fixed-width edit leaves two at w=4 and 39 at w=80. The previously reviewed deletion starting one column earlier passes on the candidate. |
| T6 · P2 | Receive Q at (1,1). Narrow to n=w/2, write T at (2,1), resize to n+2 with no further input, then return to w. | At w=80 both versions insert 38 spaces between T and Y. CRLF on row 3, which displays B, emits Z and CRLF, then flush emits the malformed upper body and B. Returning directly from 40 to 80 passes. At w=4 the 2→4→4 path passes. |

**T7 · P2 — A width change before editing changes later submissions.**
Record AB and CRLF, erase row 1, insert a row at row 2 and resize
w→w+1→w, keeping height 24. The round trip emits zero. T7a–c perform
all remaining operations at the original width. Compare each variant with a
fresh run that omits the round trip. Both versions agree with the control
on the screen text, wrap flags and bytes emitted during preparation.

| Variant | Operations after the round trip | Control upper body | Observed upper body |
| --- | --- | --- | --- |
| T7a | Write XY from (1,w), send CRLF at (2,2), write Z at (4,1) and ECH(3) at (1,w−2). | Y | w extra spaces before Y |
| T7b | Write XY from (1,w), ICH(1) at (1,2), write Q at (1,1), send CRLF at (2,2), write Z at (4,1) and T at (2,1). | QT | w−1 extra spaces between Q and T |
| T7c | Use T7b through ICH(1). Let n=max(3,w/2). Receive 界 and one space at (1,n−1), send CRLF at (2,2), write Z at (4,1), then DCH(2) at (1,n−2). | n−1 spaces followed by Y | w spaces followed by Y |
| T7d | Use Review 128 T6 in full, adding only the round trip immediately after inserting row 2. This variant also includes the original later w→w−1→w resize. | w−3 spaces followed by Y | The entire upper body and ending are suppressed. |

**T8 · P2 — Restoring lower edits after narrowing loses four pending rows.**
Record ABCDEF and CRLF. Write `!` at (1,3) and `"` at (5,2), insert two
rows at row 3, write `#` at (1,2) and `$` at (8,4), and fill row 2 with
Z. In margins 2–4 issue SD(1) and SD(2), which emit zero and Z, then reset
margins. Narrow to (w−1)×28. At w=4 restore E and F at (9,1) and (11,1).
At w=80 restore them at (8,4) and (9,7). Return to w×24. Both DLLs lose
the entire CDEF suffix even though the pre-split `!` remains. Restoring E
at (7,2) and F at (8,4) at fixed width retains CDEF with identical final
screen text and wrap flags.

**Expected-output matrix**

Each result column uses a fresh session. N means CRLF, 0 means zero
bytes, and each arrow leads to the next flush. A further flush emits
zero in every case. B in the cell cases is a full-width run and Z is a
single byte.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. D′ starts with + and AB is also due | 2/5 | `ABD′` | `ABN` → `D′` | `D′N` → `AB` |
| T2. The upper AB is due and D is covered | 2/5 | `AB` | `ABN` → `0` | `0` → `AB` |
| T3. A is due and DE is covered | 1/6 | `A` | `AN` → `0` | `0` → `A` |
| T4. U = Q + (w−3) spaces + `T界` | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T5. U = (n−1) spaces + Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T6. U = Q + (n−1) spaces + TY | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T7a–d. U is the control upper body listed for that variant | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T8. U = A with # in column 2 and ! in column 3. L = CDEF | 1/8 | `UL` | `UN` → `L` | `LN` → `U` |

History and screen rows can share one pending revision. An archived row
without its own edit can still owe its body. Conversely, restoring an
edit before the last one-row scroll can leave several neighboring rows
covered. A received space, an erased cell and an unused cell before a
wide glyph have distinct recording effects. Reflow must preserve those
distinctions even when the later input arrives after the round trip.

**S1 · P2 — The first one-row scroll still scans the archived prefix.**
Use the Review 129 S1 setup and measure the two SD(1) operations
separately. The first produces zero bytes, the second produces four Z
bytes, and the final flush after restoring A preserves the edited B. Both
versions produced the expected bytes. Each entry below is the median of
five runs per DLL in alternating order.

| Archived rows | First SD, previous | First SD, candidate | Second SD, previous | Second SD, candidate |
| ---: | ---: | ---: | ---: | ---: |
| 100 | 0.187 ms | 0.177 ms | 0.141 ms | 0.049 ms |
| 5,000 | 7.723 ms | 6.715 ms | 4.692 ms | 0.067 ms |
| 45,000 | 58.868 ms | 65.624 ms | 38.106 ms | 0.067 ms |

On the first SD, the candidate's history counter recorded 823 row visits
with 100 archived rows and 40,023 with 5,000. Both displaced-row handling
and split preparation reach the full-line inspection. The regression
test resets the counter after this first SD. Measure each operation and
retain the T1 and T2 bodies when reducing these visits.

#### Review 131 — Pending fragments after restoration and recording across repeated width changes

Windows x64 Release `4D0A9BB8` passes the 66 Review 130 Text paths,
including the four T7 variants, and both individual scrolls in its
long-history control. T1 and T2 are regressions from `6D1B41F5` at both
4 and 80 columns. T3–T8 reproduce on both DLLs. T5 passes at 4 columns.

**Reproduction and observations**

Use normal-screen Text recording at w×24 with sufficient retention.
Coordinates are one-based (row, column). For T1–T3, record the named
full-width runs as one logical line followed by CRLF. Z, Y and X
overwrites in these three cases each fill their row.

| ID | Operations | Candidate output and control |
| --- | --- | --- |
| T1 · P2 | Record ABCDEF. Write `!` at (3,4) and `"` at (6,1), insert a row at row 5, write `#` at (2,3) and fill row 4 with Z. In margins 4–5 issue SD(1) twice, then reset margins. Widen to (w+3)×28. At w=4 restore F at (5,5) and C at (2,5). At w=80 use (6,81) and (2,81). Return to w×24. | The remaining edit is the post-split # in B. Direct flush nevertheless repeats EF after the edited upper body. Lower CRLF repeats EF and its ending. The previous DLL and the control restoring F at (7,1) and C at (3,4) at fixed width preserve coverage. |
| T2 · P2 | Record ABCDEF. Write `!` at (2,1) and `"` at (6,1), insert two rows at row 4, write `#` at (2,w) and fill row 3 with Z. In margins 3–5 issue SD(2) and SD(1), reset margins, and restore F at (8,1). Widen to (2w−1)×28, restore B at (2,1), then return to w×24. | The pre-split ! in B remains. The candidate drops all of DEF on direct flush and on lower CRLF. The previous DLL passes, as does restoring the second B edit at (2,w) at fixed width. An 80-column variant with # at (2,4) and restoration at (2,4) while narrowed to 40 columns loses DEF on both DLLs. |
| T3 · P2 | Record ABCDE. Replace the first A and E with `+`, insert one row at row 5 and fill rows 2, 3 and 4 with Z, Y and X. Set margins 2–5 and issue SD(1) twice. Restore E at (6,1), issue SD(2) and reset margins. The scrolls emit zero, X and ZY. | Both versions drop E although the pre-split edit on A still requires E. Restoring E after the first SD(1), issuing one SD(4) before restoring E, and omitting the temporary E edit each retain E with the same final screen. |

In a diagnostic build, disabling the new search for the end of a shortened
soft-wrapped fragment in `settle_owned_split_edit` corrected T1 at both
widths. Disabling the new early return for a restored source and a fully
replaced body corrected T2 at both widths as well. Each check varied one
condition independently.

For T4–T6 and T8, record AB and CRLF, erase row 1 and insert a row at
row 2. Write XY starting at (1,w), then ICH(1) at (1,2). Receive the
case-specific input, send CRLF at (2,2), and write one Z at (4,1). Use
28 rows at intermediate widths and return to w×24 before submission.
The final display text and wrap flags match the corresponding controls.

| ID | Operations | Candidate output and control |
| --- | --- | --- |
| T4 · P2 | Receive Q at (1,1). Narrow to n=w/2, write `T界` at (2,n−1) and return directly to w×24. | At both widths, T and 界 acquire a separating space. The equivalent fixed-width edit preserves adjacency. The Review 130 path that erases the unused wrap cell first also passes on the candidate. |
| T5 · P2 | Receive Q at (1,1). Narrow to n=w/2, write only 界 at (2,n), then return directly to w×24. | At 80 columns only 40 of the 78 required spaces before 界 remain. The four-column case retains its two spaces. |
| T6 · P2 | Let n=max(3,w/2). Receive 界 followed by two literal spaces at (1,n−2). Narrow to n, delete one cell at the head of 界 at (1,n−2), and return to w. | Direct flush and upper CRLF pass. CRLF on the B run on row 3 emits Z and CRLF, leaving B for the following flush. Fixed-width deletion submits B on row 3. |
| T7 · P2 | Repeat Review 130 T7a–d, changing only the initial round trip after inserting row 2 to w→w−1→w at height 24. | All four variants fail at both widths. T7a prefixes Y with w spaces. T7b inserts w−1 spaces into QT. T7c leaves w spaces before Y instead of n−1. T7d suppresses the whole upper body and its ending. Omitting the round trip or widening first gives the expected bytes on the candidate. |
| T8 · P2 | Receive Q at (1,1). Narrow to n=w/2, write T at (2,1), then resize to w×28, back to n×28 and finally w×24. | With no further edit, direct flush and upper CRLF are correct, but CRLF on visible row 3 submits Z and leaves B pending. Returning directly from n×28 to w×24 addresses B correctly. In a separate run, ECH(1) at (1,n+2) after the final resize also drops Y from the upper body. The direct-return control keeps Y after the same erase. |

**Expected-output matrix**

Each column starts from a fresh session. N denotes CRLF and 0 denotes
zero bytes. Each arrow leads to the next flush. Every subsequent flush
is empty. In the cell cases, B is a full-width run and Z is one byte.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. U = ABC with # in column 3 of B. EF is covered | 3/7 | `U` | `UN` → `0` | `0` → `U` |
| T2. U = AB with ! in column 1 of B. L = DEF | 2/8 | `UL` | `UN` → `L` | `LN` → `U` |
| T3. A′ begins with + and E is also due | 1/6 | `A′E` | `A′N` → `E` | `EN` → `A′` |
| T4. U = Q + (w−3) spaces + T界 | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T5. U = Q + (w−2) spaces + 界 | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T6. U = n spaces + Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T7a–d. U = Y, QT, (n−1) spaces + Y, or (w−3) spaces + Y, respectively | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T8. U = Q + (n−1) spaces + TY, with or without the last ECH | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |

In T1 all pre-split edits have been restored. In T2 and T3 one pre-split
edit is still outstanding and both surviving fragments remain due.
For cell editing, preserve the origin of spaces on every width change
and the association between the addressed display row and its logical
ending. A correct sequence of bytes on direct flush alone cannot establish
that CRLF submits the correct logical line.

**S1 · P2 — A two-row scroll can still revisit the entire archived prefix.**
Use the Review 130 S1 setup with 45,000 full P rows retained. The values
below time the scroll call alone, using five alternating runs per DLL.

| Operation | Previous median | Candidate median | Scroll output |
| --- | ---: | ---: | --- |
| Original two SD(1) calls, measured separately | 110.150 / 0.078 ms | 0.039 / 0.045 ms | Zero, then ZZZZ |
| Original setup, replace the two calls with SD(2) | 57.346 ms | 55.497 ms | ZZZZ |
| Omit the temporary overwrite of A, measure the second SD(1) | 0.097 ms | 43.462 ms | ZZZZ |

For the batched SD(2), the candidate visited 924 history rows with 100
archived P rows and 45,024 with 5,000. The batch retires both an inserted
gap and content, so the all-gap shortcut does not cover it. For the
second SD(1) without the overwrite of A, the candidate visited 617 and
30,017 history rows at those same sizes. With no earlier revision before
the split, `prepare_displaced_text` starts inspection at the archived
prefix. Preserve the corrected final flush when reducing the work. In
the latter case the candidate retains the P prefix and AAAA?BBB, while
the previous separate-scroll run emitted only ?BBB. The following flush
is empty.

#### Review 132 — Restoring a scroll endpoint and preserving wide-character positions

Windows x64 Release `27757A8E` passes the 72 principal Review 131 Text
paths and the two previously timed scroll operations. The separate
80→40-column T2 variant documented in that review still fails. The
comparison DLL for all cases below is `4D0A9BB8`.

**Reproduction and observations**

Start at w×24 on the normal screen with Text recording active and enough
retention to keep the prepared content. Coordinates are one-based (row,
column). In T1 and T2 each letter denotes a full row of that letter. Start
by recording all the named runs as one logical line followed by CRLF.

| ID | Operations | Actual result and control |
| --- | --- | --- |
| T1 · P2 | Use the Review 131 T2 80-column variant. Record ABCDEF, replace the first B with ! and first F with a double quote, insert two rows at row 4, write # at (2,4) and fill row 3 with Z. In margins 3–5 issue SD(2) and SD(1), reset the margins and restore F at (8,1). Narrow to 40×28, restore B at (2,4) and return to 80×24. | Both versions still lose all three pending runs DEF. Only the second edit in B has been undone. Restoring the same cell at fixed width gives the correct bytes and the same display. |
| T2 · P2 | Record ABCDE. Replace the first E with +, insert one row at row 4, fill rows 2 and 3 with Z and Y, and set margins 2–4. Issue SD(1) twice, restore E at (6,1), issue SD(1) again, then reset margins. The scrolls emit zero, Y and Z. | The candidate appends DE to A and submits DE plus its ending on lower CRLF. The previous DLL passes at 4 and 80 columns. Restoring E before the first scroll also passes on the candidate with identical final rows and wrap flags. In an isolated build, removing only the requirement that a restored edit start on its source row corrected the three submission paths at both widths. |

For T3, T4a, T5 and T7, prepare the same upper line as in Review 131.
Record AB and CRLF, erase row 1, insert one row at row 2, write XY
starting at (1,w), insert one cell at (1,2) and write Q at (1,1).
Send CRLF at (2,2), then write one Z at (4,1). In the cell cases, B is a
full-width run, Z is one byte and n=w/2 unless stated otherwise. Use 28
rows at intermediate widths, returning to w×24 before the probes.

| ID | Operations | Actual result and control |
| --- | --- | --- |
| T3a · P2 | Narrow to n, write 界 at (2,1), widen to n+1, narrow back to n, then return to w. | At 4 columns the candidate records `Q界Y` instead of `Q 界Y`. At 80 columns it places 38 spaces before 界 and 38 after it, instead of 39 before it and none after. CRLF on the B row submits Z on both widths. The previous DLL and the candidate without the second narrowing pass. |
| T3b | Repeat T3a and erase the trailing half of 界 with ECH(1) at (1,n+2) after returning to w. | The candidate still logs the erased glyph. The entire upper body and its ending should be covered again, with B and Z still pending. The same regression occurs with n=w−2 and ECH(1) at (1,w). |
| T4a · P2 | Narrow to n, write 界 at (2,n), return to w×24 and receive U+FEFF at (1,w−1). Resize to (w−1)×28 and back to w×24, then ECH(1) at (1,w). | The screen retains U+FEFF and 界, yet the candidate records only Q from the upper line. Lower CRLF submits Z. Omitting the last round trip retains both characters and addresses B correctly. The previous DLL retains both characters and addresses B with or without the round trip, although it includes an extra space. |
| T4b | Record AB and CRLF, erase row 1, insert row 2 and resize to w−1 and back to w at height 24. Write XY at (1,w), send CRLF at (2,2), write Z at (4,1), erase three cells at (1,w−2) and receive U+FEFF at (1,w). Resize to (w−1)×28 and back to w×24. | The candidate records U+FEFF and Y but loses all 3 or 79 leading spaces. Omitting the last round trip preserves the exact bytes. The previous DLL retains the leading spaces but adds one space after U+FEFF. Lower CRLF addresses B on the candidate. |
| T5 · P2 | Narrow to n, write 界 at (2,n), widen to n+1, then return to w×24. | The candidate inserts one extra space before 界, at both widths. At 4 columns the previous DLL preserves the expected two spaces. At 80 it has the older error of retaining only 40 of the required 78. Returning directly from n to w passes on the candidate. |
| T6 · P2 | Use the same preparation with 界 followed by one literal space at (1,n−1) in place of Q, where n=max(3,w/2). After Z, narrow to n, DCH(2) at (1,n−2), resize to n−1, then return to w. | Both versions retain only one space before Y. Returning straight from n to w after the deletion preserves two spaces at w=4 and 39 at w=80. The extra resize emits no bytes and the final screen matches. |
| T7 · P2 | Narrow to n, write T at (2,1), then resize to w, to w−1, and back to w×24. | The candidate inserts n−1 spaces between T and Y with no intervening input. The previous DLL preserves adjacent TY but submits Z on lower CRLF. Returning directly from n to w passes both checks. |

In T3 and T4a a diagnostic build that changed only the skip for an
unused rightmost cell before a wide glyph restored the expected bytes at
both widths. The matched unmodified build reproduced the failures. The
skip occurs before the cursor, format marks and submitted positions have
been mapped. T5 still fails when that skip is disabled. Limiting the
backward padding promotion to the immediately preceding row restores the
two expected spaces in T5 at four columns. At 80 columns the same change
restores only 40 of the required 78 spaces.

**Expected-output matrix**

Each column starts from a fresh session. N denotes CRLF, 0 means zero
bytes, and each arrow leads to the immediately following flush. A further
flush returns zero throughout.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. U = AB with ! at the start of B. L = DEF | 2/8 | `UL` | `UN` → `L` | `LN` → `U` |
| T2. A is due and DE is covered | 1/6 | `A` | `AN` → `0` | `0` → `A` |
| T3a. U = Q + (n−1) spaces + 界Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T3b. The temporary glyph has been erased and the upper ending is covered | 1/3 | `BZ` | `0` → `BZ` | `BN` → `Z` |
| T4a. U = Q + (w−3) spaces + U+FEFF + one space + 界 | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T4b. U = (w−1) spaces + U+FEFF + Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T5. U = Q + (w−2) spaces + 界 | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T6. U = (n−1) spaces + Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T7. U = Q + (n−1) spaces + TY | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |

T1 still has a pre-split edit in B. T2 has restored the edit, even
though it originated on the last row. For T3–T7, omitting an unused cell
from the recorded text must preserve the addresses of the surrounding
characters, format marks and line endings. In particular, erasing an
adjacent empty cell leaves a retained U+FEFF and wide glyph intact.

**S1 · P2 — Retiring a gap together with content can still traverse the archive.**
Use Review 131 S1 with 45,000 retained P rows. Each entry below is the
median of five alternating runs per DLL. The earlier batch and the second
single scroll without the temporary A edit now produce the correct bytes
in less than 0.1 ms. The adjacent workloads below still scale with the
retained prefix on both versions.

| Timed operation | Previous | Candidate | Text emitted during the timed call |
| --- | ---: | ---: | --- |
| Original SD(2) | 47.968 ms | 0.068 ms | ZZZZ |
| No temporary A edit, second SD(1) | 50.651 ms | 0.096 ms | ZZZZ |
| No temporary A edit, first SD(1) | 41.998 ms | 40.364 ms | Zero |
| No temporary A edit, replace both calls with SD(2) | 67.782 ms | 54.079 ms | ZZZZ |
| Keep the A edit, replace only the first C with Z, then SD(2) | 51.249 ms | 67.011 ms | ZCCC |

For the single-cell replacement, the candidate took 0.145 ms at 100
archived rows. Its final flush at 45,000 rows returned the P prefix and
AAAA?BBBDDDD, then zero. With no temporary A edit, the final flush
returned the prefix and AAAA?BBB, then zero. Increasing the retained
prefix from 100 to 5,000 rows increased the candidate's row visits from
416 to 20,016 on the first single scroll without the temporary A edit,
and from 721 to 35,021 on the corresponding batch. The second single
scroll visited 13 rows at both sizes. The original batch visited 24 at
both sizes.

**S2 · P2 — Rewriting one cell revisits every preceding padding-only wrap.**
At 960×24, record 960 As followed by one B and CRLF. Erase row 1,
insert row 2, write XY starting at (1,960), ICH(1) at (1,2), and write
Q at (1,1). Send CRLF at (2,2) and write Z at (4,1). Resize to 2×510,
place U at (480,1) and then time one 16 KiB input consisting of 4,096
copies of CR, T, CR, U. Placement of the first U is outside the timer.

| Row rewritten | Previous median | Candidate median |
| ---: | ---: | ---: |
| 3 | 10.61 ms | 8.96 ms |
| 480 | 9.24 ms | 49.68 ms |

Each median uses nine alternating runs. The redraw emits zero bytes.
The candidate flushes Q + 957 spaces + UYBZ, 962 bytes, followed by an
empty flush. The previous DLL loses interior spaces and produces only
seven bytes. Preserve the candidate's spelling while avoiding repeated
visits to rows whose padding has already been made interior.

#### Review 133 — Restored endpoints and a width change after a flush

Windows x64 Release `53BF0864` passes all 51 submission paths for Review
132 and the original 24 split-line acceptance paths, including repeated
CRLF and input on the inserted blank. The comparison DLL is `27757A8E`.
The following cases use one active Text interval, enough retention to
keep the input, and independent sessions for each submission path.

| ID | Reproduction | Public ABI observation |
| --- | --- | --- |
| T1 | Use Review 132 T1 at 80 columns. After restoring F at (8,1), narrow to 79×28, restore B at (2,5), then return to 80×24. | Both DLLs lose all of DEF. The original 80→40 path passes on the candidate. The same loss occurs at 4→3 when the temporary B edit was in column 2 and is restored at (2,3). |
| T2 | Use Review 132 T2 with the original E run shortened to w−1 characters. Restore E after the second single-row scroll. | Both DLLs submit DE a second time. Restoring E before the first scroll gives the expected bytes and the same final display. The failure also occurs when the final run has one character. |
| T3 | At width 4 or 80 record full runs ABCDE and CRLF. Change the first A and E to +, insert one row at row 5, fill rows 3 and 4 with Z and Y, and set margins 3–5. Scroll down one row twice, restore E at (6,1), scroll down once more and reset margins. | The scrolls emit zero, Y and Z. The candidate drops E and its ending although the edit in A still applies. The previous DLL passes all three paths. Moving the restoration before the first scroll also passes on the candidate. |
| T4 | Use Review 132 T7 at 4 columns or T3a at 80. After the correct direct flush, resize to (w+1)×28 and back to w×24 without input. | The next flush resubmits the upper body. At 4 it emits `Q T Y`. At 80 it emits Q, 39 spaces, 界, 38 spaces and Y. On upper CRLF it also appends CRLF to that body. On lower CRLF it emits just CRLF and leaves the duplicate upper body for the flush. The previous DLL misspells the original body in these preparations but does not replay it. The candidate passes if the upper part was finalized by CRLF or the last resize pair is omitted. |
| T5 | Use Review 132 T6, with n=max(3,w/2). Delete one cell at (1,n−1) on the leading half of 界, narrow to n−1, then return to w. | Both DLLs serialize just one space before Y. Returning directly from n to w retains all three spaces at w=4 and all 40 at w=80. |
| T6 | Use the Review 132 Q preparation. Narrow to n=w/2, write T at (2,1), resize to w+1, back to n, then return to w. In a second run use 80 columns, write 界 at (2,1) at width 40, then visit widths 80, 41 and 80. | Both DLLs add n−1 spaces between T and Y, or 38 spaces between 界 and Y. Returning directly from n to w preserves adjacency. In the wide-glyph case removing only the destination-width check in the suffix projection restored all three outputs in a diagnostic build. |
| T7 | At w=80 repeat the Q preparation, narrow to 40, write T at (2,1) and U+FEFF at (2,39). Widen to 79 before returning to 80. | Both DLLs lose the 37 spaces between T and U+FEFF. Returning straight to 80 preserves those spaces and the format character. |
| T8 | Use Review 132 S1 with 100 archived P rows and the single-cell replacement ZCCC. Replace SD(2) with two SD(1) operations. Restore the A cell as in S1. | Both DLLs emit zero then ZCCC during the scrolls, and lose all 400 P bytes from the outstanding upper body. SD(2) emits ZCCC and preserves all 400 bytes for the following submission. The loss grows to 20,000 bytes with 5,000 archived rows. |
| T9 | Use the same S1 preparation with the full replacement ZZZZ. After resizing to 4×22 and setting margins 1–2, write X at (2,1) on the independent inserted row. Issue two SD(1) operations and restore A as in S1. | Both versions emit X and then ZZZZ. The candidate reopens the recorded DDDD body and its ending. The previous DLL, the candidate with SD(2), and the candidate without X all preserve the lower part's submitted state. |
| T10 | Use the Q preparation at width 4 or 80, narrow to n=w/2, write T at (2,1), write 界 at (1,n) and return to w. The wide glyph replaces T by wrapping across the right margin. | The final display has the upper part on row 1, B on row 2 and Z on row 3. CRLF on row 2 submits the upper part and CRLF on row 3 submits B. Omitting T gives the same display and direct flush on the candidate, and correctly addresses B on row 2. The previous DLL misaddresses B with either preparation. |

In T1 and T3, a diagnostic build that removed only the restriction on
which preceding rows can carry the surviving edit restored the three
expected submissions. In T2, removing only the check that the restored
endpoint fills the entire row fixed the duplicate. For T4–T7, the resize
steps emit zero bytes and the affected final display rows and wrap flags
match the direct-return control.

T8 and T9 have identical final screen text and wrap flags for all 24 rows
whether the two single scrolls arrive separately or in one receive call,
or the sender issues SD(2). In T8 a diagnostic build that retained the
original prefix when the first archived revision was found restored the
412-byte flush. In T9 suppressing only the prefix replay on the archived
edge restored the expected 408-byte flush. The two cases require
different decisions about the same archived prefix.

For T5 the check for an erased row before padding causes the remaining
space count to change on the intermediate resize. For T7 the search for
the last occupied column disregards the format mark. Including its
position in the diagnostic build preserved the 37 spaces. In T10 removing
only the early exit for an already promoted preceding row restored the
association between CRLF and the visible B row.

**Expected-output matrix**

Coordinates are one-based. N denotes CRLF and 0 means zero bytes. Each
arrow leads to the following flush. The next flush is empty in every
case. Each letter in T1–T3 denotes its run of characters. In T4–T7, B
is a full row of Bs and Z is one byte.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. U = AB with ! at the start of B, L = DEF | 2/8 | `UL` | `UN` → `L` | `LN` → `U` |
| T2. A is due, D and the shorter E are covered | 1/6 | `A` | `AN` → `0` | `0` → `A` |
| T3. U = AB with + at the start of A, L = E | 2/6 | `UL` | `UN` → `L` | `LN` → `U` |
| T4. The direct flush covered all bodies. Both independent endings remain due | 1/3 | `0` | `N` → `0` | `N` → `0` |
| T5. U = n spaces + Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T6. U = Q + (n−1) spaces + TY, or Q + 39 spaces + 界Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T7. U = Q + 39 spaces + T + 37 spaces + U+FEFF + Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T8. U = 400 Ps + AAAA?BBB, L = DDDD | 1/5 | `UL` | `UN` → `L` | `LN` → `U` |
| T9. U = 400 Ps + AAAA?BBB, DDDD is covered | 1/5 | `U` | `UN` → `0` | `0` → `U` |
| T10. U = Q + (n−2) spaces + 界Y. B is on row 2 | 1/2 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |

**S1 — A one-row change to the scroll margins revisits the archive.**
At 45,000 retained rows on the candidate, Review 132 S1 now takes
0.045 ms for the first SD(1) without the temporary A edit, 0.063 ms for
the corresponding SD(2), and 0.051 ms for SD(2) with ZCCC. Review 132
S2's 480th-row rewrite took 48.52 ms on the previous DLL and 8.50 ms
on the candidate. Both emitted zero bytes during the rewrite and the
expected 962 bytes on flush.

Using the original full replacement, changing only the scroll margins
from 1–2 to 2–3 raised the candidate's first SD(1) to 44.806 ms at
45,000 archived rows. With margins 1–3 it took 40.146 ms. These are
medians from alternating runs. The first scroll emits DDDD,
the second emits zero and the final flush contains the P prefix and
AAAA?BBBZZZZ. An instrumented candidate counted 612 to 30,012 row visits
when growing the archive from 100 to 5,000 rows with margins 2–3, and
225 to 10,025 with margins 1–3. The previous DLL also scales with the
archive in these two cases.

#### Review 134 — Archived prefixes, identical wide glyphs and gap spelling after reflow

Windows x64 Release `40E51698` passes the 57 Text submission paths for
Review 133 and the 24 paths for the original split-line acceptance
matrix, repeat CRLF and inserted blank. The previous DLL is `53BF0864`.
Coordinates below are one-based. Each result column starts from a fresh
Text recording session with sufficient retention.

| ID | Reproduction | Public ABI result |
| --- | --- | --- |
| T1 | Use Review 133 T9 with 100 archived P rows, a full ZZZZ replacement and X in the inserted row. Set margins 1–3 and issue SD(2), then restore A. | The scroll emits XDDDD on both DLLs. The candidate drops the 400 Ps from the subsequent flush. The previous DLL and two single scrolls on the candidate preserve the prefix. All final display rows and wrap flags match. A second reproduction uses margins 1–2 and the partial replacement ZCCC together with X. |
| T2 | Use Review 133 T8 with 100 archived P rows. Change A to + before insertion, then omit both the B-to-? and C-to-Z edits. Set margins 1–2, issue two SD(1) operations and restore A. | Both DLLs emit zero on both scrolls, losing CCCC when it leaves retention. The final direct flush is empty. A single SD(2) on either DLL records CCCC, then flushes the expected 412 bytes. The final screen and wrap flags agree. |
| T3 | Record full runs ABCDE and CRLF. Replace the first E with +, insert a row at row 4 and immediately restore E at (6,1). Write one Z at (2,1), fill row 3 with Y, set margins 2–4, scroll down three times and reset margins. | At width 4 the scrolls emit zero, YYYY and ZBBB. The second scroll reopens DE. Both DLLs give ADE on direct flush and submit DE plus CRLF on the lower row. Omitting the two E writes yields the same display, scroll output and wrap flags with DE correctly covered. This also reproduces at width 80. DE was already covered just after restoring E, before either later edit. |
| T4 | Use Review 133 T10 at width 4, 8 or 80. At n=w/2 write 界 at (2,1), then write the same 界 at (1,n), wrapping over the existing glyph. Return to w. | Both DLLs show B on row 2 and Z on row 3. Direct flush is correct. CRLF on row 2 submits the upper body and CRLF on row 3 submits B. Substituting 日 or T for the first 界 preserves the final display and addresses B correctly on the candidate. |
| T5 | Use the Review 133 Q preparation at width 80. Narrow to 40, write T at (2,1), receive U+FEFF at (2,39) and return to 80×24. Resize to 41×28 and back to 80×24. | Both DLLs add two spaces between the mark and Y. Direct flush before this last round trip preserves the exact text. |
| T6 | Repeat T5 with U+FEFF at (2,40). After returning to 80×24, flush the correct body and then resize to 79×28 and back to 80×24. | Both DLLs submit the upper body again with all 38 spaces between T and the mark missing. Without the round trip direct flush returns zero and each end yields only CRLF. |
| T7 | From the Q preparation at width w, narrow to n=w/2, write T at (2,1) and return to w×24. Widen one more column to w+1 before the first submission. Also test 界 instead of T at w=80. | At the original width both DLLs serialize adjacent TY or 界Y. At w+1 the upper body acquires gaps of one or 39 spaces between T and Y (4 and 80 columns), or 38 between 界 and Y (80 columns). B is visible on row 2 at this width. |
| T8 | From the same T7 preparation at w×24, flush the correct body and then resize to n×28, to (w+1)×28 and back to w×24. | The resizes emit zero but both DLLs reissue the upper body on flush, with the same extra spaces as T7. Upper CRLF submits the duplicate body and CRLF, while lower CRLF emits CRLF and leaves the duplicate for the flush. The final display and wrap flags agree with the pre-resize state. |

**Expected-output matrix**

N denotes CRLF and 0 means zero bytes. Each arrow leads to the following
flush. One further flush returns zero throughout. In the cell cases B is
a full row of Bs and Z is one byte. In T1 and T2 the 400 Ps refer to the
100-row preparation. SD(2) in T1 and the second SD(1) in T2 have their
own retirement obligations before the matrix starts.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. U = 400 Ps + AAAA?BBB, L = ZZZZ | 1/5 | `UL` | `UN` → `L` | `LN` → `U` |
| T2. U = 400 Ps + AAAABBBB, L = DDDD. CCCC has retired | 1/5 | `UL` | `UN` → `L` | `LN` → `U` |
| T3. Only the full run A is due, DE is covered | 1/6 | `A` | `AN` → `0` | `0` → `A` |
| T4. U = Q + (n−2) spaces + 界Y. B is on row 2 | 1/2 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T5. U = Q + 39 spaces + T + 37 spaces + U+FEFF + Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T6. All bodies are covered and both endings remain due | 1/3 | `0` | `N` → `0` | `N` → `0` |
| T7. U = Q + (n−1) spaces + TY or 界Y | 1/2 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T8. All bodies are covered and both endings remain due | 1/3 | `0` | `N` → `0` | `N` → `0` |

In T4, allowing the margin crossing to update the preceding wrap even
when the destination glyph has the same content revision restored the
addressed rows at all three widths in a diagnostic build. For T5 and
T6, including a promoted row containing a format mark in the suffix
projection restored all three submission paths.

For T7 and T8, the destination width can move B onto a different
physical row. Each CRLF probe uses the visible B row at the tested width.
In a diagnostic build, recognizing a flushed body in the hard-row suffix
projection preserved the empty second flush in T8. That adjustment alone
left the additional spaces in T7. Applying the projection to the promoted
suffix in both states restored the expected direct-flush bytes for both
witnesses.

**S1 — Shrinking one row before scrolling can still traverse the archive.**
Review 133 S1 is corrected. With 45,000 archived rows, the first SD(1)
went from 46.996 to 0.052 ms for margins 2–3 and from 10.014 to
0.057 ms for margins 1–3. Each emits DDDD.

Using the full ZZZZ replacement, restore margins 1–2 after shrinking
24→23 rows instead of 24→22. The two SD(1) calls emit ZZZZ and ?BBB.
On the candidate, the second call took 0.108 ms with 100 archived rows
and 43.775 ms with 45,000. With two SU(1) calls the first grew from
0.118 to 34.210 ms. Both directions end with the retained P prefix plus
AAAADDDD, followed by an empty flush. The previous DLL also scales with
the archived prefix in these cases. On an instrumented candidate the
second SD(1) visited 611 rows with 100 archived rows and 30,011 with
5,000 archived rows. The first visited 17 in both cases. For SU(1) the
first call visited 609 and 30,009 rows respectively.

#### Review 135 — Scroll counts, received tabs and clusters that widen at the right margin

Windows x64 Release `D4E38AE6` passes the 57 Review 134 Text paths
and the 24 original acceptance paths. The comparison DLL is `40E51698`.
Use 24 rows, an active Text interval and enough retention to keep the
prepared input. Coordinates below are one-based. SD scrolls the margin
region down and SU scrolls it up.

| ID | Reproduction | Observed output and controls |
| --- | --- | --- |
| T1 | Record full runs ABC and CRLF. Change the first C and first A to +, insert one row at row 3 and write one Z at (2,1). Set margins 2–3, restore C at (4,1), send SD(1) twice and reset margins. | Both scrolls together emit the revised B run. The candidate loses C and its ending although the earlier edit in A remains. The previous DLL, a single SD(2), and omitting the C edit and undo all preserve C. The final screen text and wrap flags match. |
| T2 | Record ABCD and CRLF. Change the first A to +, insert one row at row 4, fill row 3 with Y, set margins 2–4, issue SD(1) then SD(2), and reset margins. | The candidate loses the pending D body and its ending, even though D itself was never edited. The previous DLL, SD(3) on the candidate and three single scrolls all preserve D. SD(3) emits the same B and Y runs in the same order as the failing pair and gives the same final screen. |
| T3 | Record ABCDE and CRLF. Change the first E to +, insert a row at row 5 and immediately undo E at (6,1). Fill rows 3 and 4 with Y and X, set margins 2–5, issue four SD(1) calls, then reset margins. | E is covered immediately after the undo. The second scroll reopens it, so direct flush yields AE. Both DLLs emit zero, X, Y and B on the scrolls. Omitting both E writes gives exactly those retirement bytes and the same final screen, with E still covered. |
| T4 | Use the Q preparation from Review 134. Narrow from 80 to 40×28, write T at (2,1) and receive a horizontal tab at (2,20). Return to 80×24, then visit 40×28 and return before the first submission. | On the candidate the 18 spaces and literal TAB between T and Y become five spaces. The previous DLL and the candidate without the last round trip preserve the expected bytes in all three submission paths. With a clipped tab at (2,39), 38 spaces become one. |
| T5 | Repeat T4 but flush the correct body on first returning to width 80. Visit 41×28 and return to 80×24. | The candidate emits the upper body a second time. On direct flush and upper CRLF, the replay drops the 18 spaces but retains the TAB. On lower CRLF it emits CRLF, then replays the upper body with five spaces replacing the 18 spaces and TAB. The previous DLL and the no-resize control preserve body and ending coverage. |
| T6 | Use the Q preparation, narrow to n=w/2, write T at (2,1) and receive U+2764 U+FE0F at (1,n), then return to w. | At w=4, 8 and 80, both DLLs add one space before the heart and submit the upper line on CRLF at visible row 2, which contains B. As a control, wrap 界 from (1,n) first and replace it with the same heart at (2,1). The final screen and wraps match, and the control submits the correct spelling and row. |
| T7 | Use Review 133 T9 with 100 archived P rows, full ZZZZ and X in the inserted row. Immediately after the initial SU(19) and before the edit to A, change (2,1) from B to ! and back to B. With margins 1–2, use SD(2) and restore A as in the original case. | Both DLLs emit ZZZZX as expected, then reopen the covered DDDD body and ending on row 5. Two single scrolls preserve the coverage, as does SD(2) without the temporary B edit. All three final screens agree. |

**Expected-output matrix**

Each column starts from a fresh session. N is CRLF and 0 is zero bytes.
The arrow leads to the following flush, after which one more flush is
empty in every case. In T1–T3 each capital letter represents a full run
of the named character. In T4–T6 B is a full run and Z is one byte.

| State | Upper/lower row | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1. U = A with its first character changed to +, L = C | 1/4 | `UL` | `UN` → `L` | `LN` → `U` |
| T2. U = A with its first character changed to +, L = D | 1/5 | `UL` | `UN` → `L` | `LN` → `U` |
| T3. Only A is due, E and its ending are covered | 1/6 | `A` | `AN` → `0` | `0` → `A` |
| T4. U = Q + 39 spaces + T + 18 spaces + TAB + Y | 1/3 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T5. All bodies are covered and both endings remain due | 1/3 | `0` | `N` → `0` | `N` → `0` |
| T6. U = Q + (n−2) spaces + the complete heart cluster + Y | 1/2 | `UBZ` | `UN` → `BZ` | `BN` → `UZ` |
| T7. U = 400 Ps + AAAA?BBB, DDDD and its ending are covered | 1/5 | `U` | `UN` → `0` | `0` → `U` |

In T1 and T2 the candidate stops the retirement comparison before the
row it considers restored. Suppressing only that upper bound in a
diagnostic build restored the expected outputs on all three paths at
4 and 80 columns. Suppressing only the later operation that finishes
the link on the inserted row left both failures intact.

For T4 and T5, including the end of the received tab span in the
promoted-gap calculation restored all 18 tested submission paths in a
diagnostic build, covering literal and clipped tabs. T6 exercises the
width change while extending an existing cluster. The scalar write and
cluster extension use different paths to advance across the right margin.

**S1 — The first upward scroll still scans the archive.** In the
Review 134 height-23 setup, five alternating trials with independently
loaded DLLs timed each single scroll after submitting the pre-resize
edits in one receive. At 45,000 archived rows, the second SD(1) went
from 22.206 to 0.017 ms. For the first SU(1) the candidate took 0.093,
2.245 and 24.589 ms with 100, 5,000 and 45,000 archived rows, respectively.
The previous DLL took 26.761 ms at 45,000. Growing the archive from
100 to 5,000 rows increased candidate visits from 609 to 30,009 on the
first SU(1) and from 109 to 5,009 on the second. The corresponding SD
counts remained 17 and 14. SU emits ?BBB then ZZZZ. The subsequent
flush contains the P prefix plus AAAADDDD, then zero.

**S2 — Downward scrolling walks a soft-wrapped line outside the
region.** At 4×512 with recording disabled, start at (3,1) and receive
a run of K characters covering 480 rows. Set margins 1–2 and warm up
with four SD(1) operations. Time a single receive of 4,096 more SD(1)
operations. The seven-run alternating median went from 4.842 to
11.103 ms. With only four K rows it went from 5.322 to 5.478 ms.
SU(1) with the 480-row line took 4.775 and 4.712 ms respectively.
The new scan starts at row 3 before testing whether a retiring row
has any split edits. With Text recording active, the 480-row SD
batch went from 10.585 to 19.818 ms, emitted zero bytes and left all
1,920 Ks for the first flush. The following flush was empty.

The two saved r136 scroll comparison scripts bind the shared Pair class
to the DLL passed at startup. Changing the command-line argument inside
the measurement function leaves that class bound to the same DLL. The
numbers above come from loading and verifying a separate DLL handle for
each build.

#### Review 136 — Archived edits, counted scrolls and reflow between grapheme scalars

Windows x64 Release `8EC4E44D` passes the seven Review 135 Text
reproductions (48 public-ABI paths) and all 24 original acceptance
paths. The comparison DLL is `D4E38AE6`. Use one active normal-screen
Text interval and sufficient retention. Coordinates are one-based
(row, column). Unless a width is given, examples below use 4×24.

| ID | Preparation | Observed result and control |
| --- | --- | --- |
| T1 · P1 | Record AAAABBBBCCCCDDDD and CRLF. Replace the first D and first A with +. Insert one row at row 4, scroll the full screen up once, set margins 2–3, restore D at (4,1), scroll down twice by one and reset margins. | The scrolls emit zero then CCCC. The candidate loses DDDD and its ending. The previous DLL and the candidate with the temporary D edit omitted preserve both. SD(2) also loses D on the candidate. Confirmed at 4 and 80 columns. |
| T2 · P2 | Record the same four runs. Replace the first A and D with +, insert row 4, restore A and D at rows 1 and 5, then write ! at (1,3). Fill rows 2 and 3 with Z and Y. Set margins 2–4, send SD(3) and reset margins. | Both DLLs retire ZZZZYYYY, then reopen DDDD and its ending. Before SD(3), CRLF on D is already covered. On the candidate SD(2) followed by SD(1), three single scrolls, or omitting the temporary edits preserve that coverage. Confirmed at 4 and 80 columns. |
| T3 · P2 | Use Review 135 T7 with 100 archived P rows. Keep the temporary B→!→B, the edits to A and B, and the full Z replacement. Shrink the height to 23, set margins 1–3, omit the X write and issue SD(2). Return to height 24 and restore A as in T7. | Both DLLs retire ZZZZ and then reopen DDDD and its ending. Two single scrolls retire zero then ZZZZ and preserve D's coverage. Omitting B→!→B also preserves it. All three paths have the same final display rows and wraps. Confirmed at 4 and 80 columns. |
| T4 · P2 | Use Review 135 T4 at width 80. After receiving a tab at (2,20) at width 40, erase T at (2,1) with ECH(1). Return to 80×24, visit 41×28 and return to 80×24. | Both DLLs insert 16 spaces after the literal tab on the second round trip. With DCH(1) in place of ECH(1), they write 79 spaces between Q and Y instead of 62. Omitting the second trip gives the expected bytes with identical display rows and wraps. |
| T5 · P2 | From the Review 135 Q preparation at 4 columns, narrow to 2×28. Write 界 at (2,1) and U+2764 at (1,2). Resize to 3×28 and back to 2×28, receive U+FE0F, overwrite the resulting heart with T at (2,1), and return to 4×24. | Both DLLs serialize the upper part as `QT Y`. Omitting the width trip between U+2764 and U+FE0F gives `QTY` on the candidate. Overwriting a wrapped wide glyph with the heart and then T also gives `QTY`. |
| T6 · P2 | From the same Q preparation, narrow to n = w/2. Receive only U+FEFF at (2,1), then U+2764 at (1,n). Visit n+1 columns and return to n before receiving U+FE0F. Return to w×24 without overwriting the heart. | Both DLLs insert one space before U+FEFF. CRLF on row 2, which displays B, submits the upper part and leaves B for the flush. Omitting the in-cluster width trip preserves the original spelling and row assignment. Confirmed at 4, 8 and 80 columns. |

Each result column starts from a fresh prepared state. N is CRLF,
0 is zero bytes, and juxtaposition denotes concatenation. Rows are
the cursor positions for the two CRLF probes. Every repeated flush
is empty. B in T4–T6 is the full run of Bs at the starting width.

| Case and expected pending content | Rows | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1, U = +AAABBBB, D = DDDD | 1/4 | UD | UN → D | DN → U |
| T2, U = AA!A, D already finalized | 1/5 | U | UN → 0 | 0 → U |
| T3, H = 400 Ps + AAAA, M = ?BBB, D already finalized | 1/5 | HM | HN → M | 0 → HM |
| T4, U = Q + 58 spaces + TAB + Y after ECH, or Q + 62 spaces + Y after DCH | 1/3 | UBZ | UN → BZ | BN → UZ |
| T5, U = QTY | 1/2 | UBZ | UN → BZ | BN → UZ |
| T6, U = Q + (n−2) spaces + U+FEFF + U+2764 U+FE0F + Y | 1/2 | UBZ | UN → BZ | BN → UZ |

T1 requires checking whether an archived edit still owns the surviving
split before ending the comparison at the bottom margin. Removing that
early stop for archived cases in a diagnostic build restored all six
probes at 4 and 80 columns. In T2 the lower body and ending are already
covered before SD(3). In T3 retiring the independent replacement must
still allow the lower body and ending to regain coverage when A is
restored after SD(2).

In T4 the tab endpoint is considered only when an occupied cell is
found in the promoted padding. Accounting for a surviving tab even
when that search finds no cell restored all 24 diagnostic probes with
literal, clipped or shifted tabs. In T6 the preceding row's recorded
padding range at width 40 changes from 40..40 to 0..0 across the width
trip. The right-margin check then misses the column skipped when the
heart grows. The tab change in isolation leaves T6 reproducible.

**S1 · P2 — A second two-row scroll revisits the archive.** Use the
Review 135 S1 setup with 4 columns, shrink the height to 23, set
margins 2–3, and send SD(2) twice. Seven alternating trials used
separate DLL handles and timed each scroll independently. The second
scroll took 0.093, 4.032 and 25.278 ms with 100, 5,000 and 45,000
archived rows. The previous DLL took 0.019, 0.016 and 0.019 ms.
The first scroll took at most 0.052 ms on both. Both emitted ZZZZ
then zero, and the final flush returned the P prefix plus AAAA?BBB,
followed by zero. With 100 and 5,000 archived rows, an instrumented
candidate visited 14 rows on the first scroll in both cases, then 509
and 25,009 rows on the second. The second scroll rebuilt the open-line
summary from row zero and inspected and restored that prefix. A diagnostic
build that skipped finishing the inserted row's recording split link
after the first scroll reduced second-scroll visits to zero at both
archive sizes and preserved the bytes for this case. Removing only the
comparison bound left the second-scroll visits unchanged. The original
Review 135 S1 upward-scroll and S2 off-region traversal reproductions
improved on the candidate.

#### Review 137 — Counted scrolls, restored ends and surviving text at a wrap

Windows x64 Release `7EA367E9` passes all 42 public-ABI paths for
Review 136 T1–T6 and all 24 original acceptance paths. The comparison
DLL is `8EC4E44D`. Use one normal-screen Text interval with sufficient
retention. Coordinates are one-based (row, column). In the scroll
examples a letter denotes a full run at the starting width. The
examples give the bytes at width 4. All three scroll cases also
reproduce at 80 columns.

| ID | Preparation | Observed result and controls |
| --- | --- | --- |
| T1 · P1 | Record ABCD and CRLF. Change the first B to +, insert one row at row 4, and replace row 3 with Y. Issue full-screen SU(1), set margins 1–3, issue SD(2), and reset margins. | SD(2) retires YYYY. The candidate drops DDDD and its ending even though the edit to B preceded the split and remains in effect. The previous DLL and two single scrolls on the candidate retain D. The split scrolls retire zero then YYYY and leave the same display and wraps. |
| T2 · P2 | Record ABCDE and CRLF. Change the first A and E to +, insert row 5, then restore A and E at rows 1 and 6. Put ! at (1,3) and fill row 4 with Y. Issue full-screen SU(1), set margins 2–4, issue three single SD(1) operations and reset margins. | The scrolls emit zero, YYYY and CCCC. The candidate reopens the covered E body and ending. The previous DLL and omitting the temporary edits on the candidate preserve E's coverage. SD(2) then SD(1) also fails. SD(1) then SD(2), or a single SD(3), preserves coverage. |
| T3 · P2 | Use Review 136 T2 with five original runs ABCDE. Make and undo the second temporary edit on E instead of D. Keep the insertion at row 4, restore E on row 6, edit the upper part and retire Z and Y with SD(3) in margins 2–4. | Both DLLs retire ZZZZYYYY and then submit the already covered DDDDEEEE again. Omitting the temporary edits, SD(2) then SD(1), or three single scrolls preserves the lower body's coverage on the candidate. The edit on E belongs to the second physical row of the lower logical line. |
| T4 · P2 | Use the Q preparation at 4 columns, narrow to 2×28, write two spaces starting at (2,2) and receive U+2764 at (1,2). Visit width 3 and return to 2. Receive U+FE0F, issue ECH(1) at (2,1) and restore 4×24. | The candidate records Q and one space. The previous DLL and the candidate without the intermediate width trip record Q and three spaces. The displayed rows, wrap flags and CRLF targets agree. |
| T5 · P2 | From the Q preparation narrow to n = w/2. Write only U+FEFF at (2,1), visit n+1 columns and return to n, issue ECH(1) at (2,1), and restore w×24. | Both DLLs retain the erased mark and reopen the upper body and ending. Row 1 emits Q, U+FEFF, Y and CRLF. Omitting the width trip leaves that row fully covered. Confirmed at 4, 8 and 80 columns with the same display, wraps and target rows. |
| T6 · P2 | Use Review 136 T4 at 80 columns. At width 40 write T at (2,1), receive U+FEFF at (2,20), erase T with ECH(1) and return to 80. Visit 81×28 and return to 80×24. | Both DLLs add 21 spaces after U+FEFF. Without the last width trip the mark is followed immediately by Y. Row 3 displays the B run in both cases. |
| T7 · P2 | From the 4-column Q preparation, narrow to 2×28 and write 界 at (1,2). Visit width 3 and return to 2, overwrite the wide glyph with T at (2,1), then restore 4×24. | Both DLLs give `QT Y`. Omitting the last 2→3→2 trip gives `QTY`. The final display, wraps and cursor agree. |
| T8 · P2 | From the Q preparation at starting width w, narrow to n = w/2 and height 28. Write T at (2,1) and U+2764 at (1,n). Change only the height to 25, receive U+FE0F while the base is in history, restore height 28, then restore w×24. | Both DLLs add a space before the heart, and CRLF on the row displaying B submits the upper part instead. Restoring the height before U+FE0F, doing the height trip after U+FE0F, or shrinking only to 26 so the base stays on screen gives the expected bytes. The final display and wraps match at 4, 8 and 80 columns. All resizes emit zero bytes. |

Each result column starts from a fresh copy. N is CRLF, 0 is zero
bytes, and juxtaposition denotes concatenation. B in T4–T8 is the
original full run of Bs. All second flushes are empty.

| Case and expected content | CRLF rows | Direct flush | First row CRLF → flush | Second row CRLF → flush |
| --- | --- | --- | --- | --- |
| T1, A = AAAA, M = +BBB, D = DDDD | 3/4 | AMD | MN → AD | DN → AM |
| T2, U = AA!ABBBB, E already covered | 1/5 | U | UN → 0 | 0 → U |
| T3, U = AA!A, DE already covered | 1/6 | U | UN → 0 | 0 → U |
| T4, U = Q + three spaces | 1/2 | UBZ | UN → BZ | BN → UZ |
| T5, upper body and ending already covered | 1/3 | BZ | 0 → BZ | BN → Z |
| T6, U = Q + 58 spaces + U+FEFF + Y | 1/3 | UBZ | UN → BZ | BN → UZ |
| T7, U = QTY | 1/2 | UBZ | UN → BZ | BN → UZ |
| T8, U = Q + (n−2) spaces + U+2764 U+FE0F + Y | 1/2 | UBZ | UN → BZ | BN → UZ |

The rules for the scroll cases depend on the edit that is still
outstanding. Archiving the head and retiring an intervening
replacement preserve the pending D revision in T1. In T2 and T3
the pre-split edits were undone before any bytes of those revisions
were submitted. The later independent edits leave the lower body
and ending covered, including when the matching edit sits beyond
the first physical row below the margin.

In a diagnostic build for T1, disabling only the new branch that
finishes the split link when a counted scroll retires the inserted gap
restored D and its ending at both widths. Before SD(2), both release
DLLs submitted D and its ending on a direct probe of row 4.
Using the previous comparison-bound rule restored T2. Looking for
split edits throughout the lower soft-wrapped line restored T3.
Each change left the other case reproducible. Preserving the
continuation's wrapped column count restored the two received spaces
in T4. At width 8 in T5, after the 4→5→4 trip the display put the
mark back at offset zero on row 2. The Text projection left it at
offset four on row 1, beyond the erase at (2,1). Including a
stand-alone format mark in the projected padding
calculation restored T6. T8 reaches the archived-cluster extension
path when the starting cell enters history before the variation selector.

**S1 · P2 — A third one-row scroll scans the archived prefix.** Use
the Review 136 S1 setup at 4×23. The original two SD(2) operations
in margins 2–3 now visit 15 and zero history rows at either archive
size. With three SD(1) operations in the same margins the third
visits 509 rows at 100 archived rows and 25,009 at 5,000. In margins
2–4, the third of three SU(1) operations visits 711 and 35,011.
The first two scrolls are independent of archive size in each direction.

| Operation at 45,000 archived rows | Previous median | Candidate median | Bytes retired, in order |
| --- | ---: | ---: | --- |
| Third SD(1), margins 2–3 | 23.249 ms | 23.392 ms | 0, ZZZZ, 0 |
| Third SU(1), margins 2–4 | 50.199 ms | 48.705 ms | ZZZZ, 0, DDDD |

Each median uses seven alternating trials and independently loaded
DLLs. Both directions leave the P prefix plus AAAA?BBB for the first
flush and zero for the second. Skipping the call that finishes the
inserted row's recording split link on the second SD(1) in a diagnostic
build reduces the third SD(1) to zero history visits. The SU(1) scan
remains.

#### Review 138 — Editing across the history boundary and retiring a counted range

Windows x64 Release `D8E1A050` passes the 45 Review 137 Text paths
and the 24 original acceptance paths. The comparison DLL is `7EA367E9`.
Use normal-screen Text recording with sufficient retention. Coordinates
are one-based (row, column). In scroll preparations A, B, C and D
denote full runs of those characters at the starting width. Each
scroll example below reproduced at widths 4 and 80.

For the reflow cases, start at w×24. Record the A and B runs followed
by CRLF. Erase from (1,1) to the end of the row, insert one row at row
2, write XY starting at (1,w), insert one cell at (1,2), and write Q
at (1,1). Receive CRLF at (2,2), write Z at (4,1), then resize to
n×28. Restore w×24 at the end of each case. This is the Q preparation
from the earlier reviews.

| ID | Preparation | Observed result and controls |
| --- | --- | --- |
| T1 · P1, new | Record ABCD and CRLF. Change the first C and D to +, insert a row at row 4, restore D at (5,1), write ! at (1,3) and x at (4,1). Issue full-screen SU(1), set margins 2–3, issue SD(2), and reset margins. | SD(2) retires +CCCx at width 4. The candidate then drops DDDD and its ending. The earlier C edit was still in effect when its row retired. The previous DLL and two single scrolls on the candidate preserve D. |
| T2 · P1, new | Record ABCD and CRLF. Change the first B, C and D to +. Insert two rows at row 4, restore D on row 6, fill rows 2 and 3 with Z and Y, and write x on row 4. Set margins 2–5, issue SD(1), SD(2), SD(1), then reset margins. | Retirement emits zero, YYYYx and ZZZZ. The candidate drops the pending D body and ending. The previous DLL and four single scrolls on the candidate preserve them. No row was sent to history in this case. |
| T3 · P1, both | At n=w/2 in the Q preparation, issue EL(0) at (3,1). Visit width n+1 and return to n, then write T at (2,1). | The display keeps T on the upper line and all Bs on row 2. The Text projection puts T in place of the first B. At width 4 upper CRLF emits Q and CRLF, and lower CRLF emits TBBB and CRLF. Omitting the width trip gives both intended lines. Confirmed at 4, 8 and 80 columns. |
| T4 · P2, new | Record ABC and CRLF, change the first A to +, insert two rows at row 3, restore A, write ! at (1,3) and replace B with Z. Issue full-screen SU(1), set margins 1–3, issue SD(2) and SD(1), and reset margins. | The scrolls emit zero then ZZZZ. The candidate reopens CCCC and its ending. The previous DLL and omitting the temporary A edit preserve coverage. Row 1 is now an independent blank with its own first ending. |
| T5 · P2, both | Record ABCD and CRLF. Change the first A to +, insert one row at row 3, restore A, write ! at (1,3), and replace B with Z. Set margins 2–3, issue SD(2) and reset margins. | SD(2) retires ZZZZ, then both DLLs reopen the covered C and D runs and their ending. Omitting the temporary A edit, or issuing two SD(1) operations, preserves coverage. |
| T6 · P2, new | At w=4, n=2 in the Q preparation, write two spaces starting at (2,2) and 界 at (1,2). Visit width 3, return to 2 and overwrite the wide glyph with T at (2,1). | The candidate writes QT and one trailing space. The previous DLL and the candidate without the 2→3→2 trip retain both trailing spaces. |
| T7 · P2, new | At w=4, n=2, write T at (2,2) and U+2764 at (1,2). Visit width 3 and return to 2, receive U+FE0F, then issue ECH(1) at (2,1). | The candidate reopens the upper body Q + two spaces + Y and its ending. The previous DLL, the no-trip control and omitting the temporary T keep both covered. |
| T8 · P2, new | At w=5, n=2, write T at (3,1) and U+FEFF at (2,1). Restore 5×24, then visit 2×28 and return to 5×24. | The candidate drops both spaces after the mark. At w=12, n=4, with T at (3,4), U+FEFF at (2,2) and an additional 12→5→12 trip, it drops three of the six spaces after the mark. The previous DLL and both no-trip controls retain them. |
| T9 · P2, both | At w=4, n=2, write 界 at (1,2) and visit width 3 before returning to 2. Before overwriting the wide glyph with T, shrink the height from 28 to 25. The glyph is now at (1,1). Write T there, then restore height 28 and width 4. | Both DLLs write `QT Y`. On the candidate the same overwrite before the height change, or after restoring height 28, gives `QTY`. Keeping the width fixed at 2 before the height change also preserves the intended spelling. The final displayed text and wraps agree. |
| T10 · P2, both | Start with w=80, n=40. Shrink the height from 28 to 25 and receive one space at (1,40), the cell previously at (2,40). Restore height 28 and width 80. | Both DLLs write Q + 40 spaces + Y. Writing to the same cell before the height trip or after returning from it gives Q + 79 spaces + Y. Confirmed at widths 4, 8 and 80 with identical final display and wrap flags. |

Each column starts a fresh session. N denotes CRLF and 0 denotes zero
bytes. Juxtaposition denotes concatenation. B in T3 and T6–T10 is
the full original run of Bs. For the reflow cases Z is one character.
All second flushes are empty.

| Case and expected content | CRLF rows | Direct flush | First row CRLF → flush | Second row CRLF → flush |
| --- | --- | --- | --- | --- |
| T1, U = AA!ABBBB, L = DDDD | 1/4 | UL | UN → L | LN → U |
| T2, U = AAAA, L = DDDD | 1/6 | UL | UN → L | LN → U |
| T3, U = Q + (n−1) spaces + T | 1/2 | UBZ | UN → BZ | BN → UZ |
| T4, U = AA!A in history, C is covered | 1/4 | U | N → U | 0 → U |
| T5, U = AA!A, CD is covered | 1/5 | U | UN → 0 | 0 → U |
| T6, U = QT + two spaces | 1/2 | UBZ | UN → BZ | BN → UZ |
| T7, upper body and ending already covered | 1/2 | BZ | 0 → BZ | BN → Z |
| T8 at w=5, U = Q + one space + U+FEFF + two spaces + TY | 1/3 | UBZ | UN → BZ | BN → UZ |
| T9, U = QTY | 1/2 | UBZ | UN → BZ | BN → UZ |
| T10 at w=80, U = Q + 79 spaces + Y | 1/3 | UBZ | UN → BZ | BN → UZ |

T1 and T2 retain a pre-split revision through retirement. T4 and T5
have regained coverage before retirement, and the later exclamation
mark edits only the upper part. Restoring the previous archive
comparison bound recovered T1. Removing the survivor-ownership guard
recovered T2. Removing the pending-gap check recovered T4. Removing the
lower line's split-edit prerequisite recovered T5. Each of these changes
left the other three cases reproducible.

T9 and T10 place the preceding soft-wrapped row in history while its
continuation remains visible. Looking up the preceding retained row
when overwriting the trailing half of a wide glyph recovered T9.
Applying the existing padding promotion to the immediately preceding
archived row restored T10 at all three starting widths.

For T6–T8 three separate diagnostics restored the three output paths
of just one case each. T6 changed the preceding-row check made when
overwriting the wide tail, T7 restored the continuation's wrapped
column reset after the heart widened, and T8 restored the prior test
for padding containing only a format mark. T3 persisted in each build.
Before T is received in T3, the display still maps the edited cell to
the upper line, while the Text projection already maps it to B.

**S1 · P2 — Reversing scroll direction still revisits the archive.**
For the three consecutive scrolls from Review 137,
SD history visits were 2, 21, 0 and SU visits were
17, 0, 10 with both 100 and 5,000 archived rows. From the same
4×23 preparation, set margins 1–2 and issue SU(1) then SD(1).
SU retires ?BBB and SD emits zero. After the normal restoration, the
first flush returns the P prefix plus AAAAZZZZDDDD, then zero.
The candidate's SD visits increase from 106 to 5,006 when the
archive grows from 100 to 5,000 rows. It prepares fragments starting
at row zero. At 45,000 rows the median SD time in seven alternating
public-ABI trials was 4.034 ms versus 4.014 ms on the previous DLL.

**S2 · P2 — At constant height the first partial scroll also scans
the archive.** Keep the same setup at 4×24, omit the height change
and switch from margins 3–4 to 2–3. Run two single scrolls in one
direction. With 100 and 5,000 archived rows the first SD(1) visited
903 and 45,003 rows, and the first SU(1) visited 602 and 30,002.
At 45,000 rows the first SD took 21.642 ms versus 21.446 ms on the
previous DLL. The first SU took 23.189 ms versus 21.293 ms. Each
median uses seven alternating trials. SD retires ZZZZ then ?BBB,
and SU retires ?BBB then ZZZZ. Restoring A leaves the P prefix plus
AAAADDDD for the first flush and zero for the second.

#### Review 139 — Scroll retirement, received spaces and coverage after another resize

The Windows x64 Release DLL E7D8875D passes all 57 public-ABI paths
from the ten Review 138 Text cases and all 24 paths from the parent
issue's acceptance examples. The previous Release DLL is D8E1A050.
The findings below use independent sessions for direct flush and
each of the two CRLF targets. Coordinates are one-based.

| ID | Reproduction | Observation and control |
| --- | --- | --- |
| T1 · P1 | Record the A, B, C and D runs followed by CRLF. Change the first C and D to +, insert two rows at row 4 and restore D on row 6. Write ! at (2,3) and fill row 3 with Y. Archive A with full-screen SU(1). Set margins 1–4, issue SD(1), SD(2), SD(1), then reset margins. | At width 4 the three scrolls emit zero, YYYY and BB!B. Direct flush drops DDDD, and CRLF on row 5 drops its body and ending. The previous DLL and four single scrolls preserve both. Confirmed at widths 4 and 80. |
| T2 · P2 | Record A through E followed by CRLF. Change the first B to +, insert one row at row 5, restore B and overwrite it with Z. Fill rows 3 and 4 with Y and X respectively. Set margins 2–5, issue SD(2) twice, then reset margins. | The scrolls retire XXXX and ZBBBYYYY at width 4. Direct flush appends EEEE to AAAA, and CRLF on row 6 repeats EEEE and its ending. The previous DLL and omitting the temporary B edit preserve coverage. Confirmed at widths 4 and 80. |
| T3 · P2 | Record A through D followed by CRLF. Change the first B and D to +, insert a row at row 4 and restore B and D on rows 2 and 5. Fill rows 2 and 3 with Z and Y. Archive A with full-screen SU(1). Set margins 1–3, issue SD(2), SD(1), then reset margins. | The scrolls retire YYYY and ZZZZ. The candidate then repeats the covered D run on flush or CRLF. The previous DLL and three single scrolls preserve coverage. Confirmed at widths 4 and 80. |
| T4 · P2 | Use the Review 138 Q preparation at w=4, n=2. Write one space at (2,2), then 界 at (1,2). Visit width 3 and return to 2 before overwriting the wide glyph with T at (2,1). Restore 4×24. | The upper Text body becomes `QT Y`. The previous DLL and omitting the width trip give `QTY`. |
| T5 · P2 | At w=4, n=2 in the Q preparation, write T at (3,1), receive U+2764 at (1,2), then receive U+FE0F. Write one space at (2,1) and restore 4×24. | The upper body loses one of the two spaces between Q and T. Inserting a 2→3→2 trip between the two scalars preserves both spaces. The previous DLL preserves both on either path. |
| T6 · P2 | At w=8, n=3, receive U+FEFF then TAB at (3,1), write 界 at (2,1) and restore 8×24. Visit 9×28 and return. At w=12, n=4, a simpler case writes U+FEFF at (2,4) and e at (2,2), visits 13×28, returns to 4×28, then restores 12×24. | The first case loses the space before the mark and changes the literal TAB after it into two spaces. The second loses the space between e and the mark. The previous DLL and both controls omitting the trip preserve the original bytes. |
| T7 · P2, both DLLs | At n=w/2 in the Q preparation, shrink the height from 28 to 24. This archives two preceding rows. Write T at (1,1), the cell previously at (3,1), restore height 28 and then w×24. | Direct flush and upper CRLF emit QT for the upper body. Writing to the same logical cell before shrinking or after restoring preserves all w−1 intervening spaces. Confirmed at w=4, 8 and 80 with matching final display and wraps. |
| T8 · P2 | At w=4, n=2, erase from (3,1) to the end of the row, receive U+FEFF at (2,2) and restore 4×24. | The candidate writes Q immediately followed by the mark. Inserting a 2→3→2 trip between the erase and the mark preserves the one intervening Text space. The previous DLL preserves it without the trip, but with the trip it puts the mark on the B line. |
| T9 · P2 | Finish Review 138 T8 at width 5, then flush. Without editing, visit 3×28 and return to 5×24. At width 12, use 6×28 for this last trip. Repeat in a fresh session with an upper CRLF in place of the first flush. | After the first flush the candidate repeats the upper body with one space missing after U+FEFF. After the upper CRLF it reopens the covered body and ending, also omitting Y from the repeated body. Both controls without the last trip and the previous DLL keep coverage. Before any submission the extra trip also shortens the still-pending upper body by one space. |

N denotes CRLF, 0 denotes zero bytes, M denotes U+FEFF and SP denotes
one ASCII space. A, B and D denote full runs at the starting width,
and Z is the single pending character in the Q preparation. Adjacent
symbols in the output columns are concatenated. U is the upper body
specified in that row. A blank created by the scroll has its own
first ending in T1 and T3. A flush consumes the body and leaves a
pending ending available for CRLF. All second flushes are empty.

| Expected content or state | CRLF rows | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| T1, D still due | 1/5 | AD | N → AD | DN → A |
| T2, E covered | 1/6 | A | AN → 0 | 0 → A |
| T3, A in history and D covered | 1/4 | A | N → A | 0 → A |
| T4, U = QTY | 1/2 | UBZ | UN → BZ | BN → UZ |
| T5, U = Q + 2 SP + T | 1/2 | UBZ | UN → BZ | BN → UZ |
| T6, U = Q + 2 SP + 界 + SP + M + TAB + Y | 1/3 | UBZ | UN → BZ | BN → UZ |
| T6 at width 12, U = Q + 4 SP + e + SP + M + Y | 1/3 | UBZ | UN → BZ | BN → UZ |
| T7, U = Q + (w−1) SP + T | 1/3 | UBZ | UN → BZ | BN → UZ |
| T8, U = Q + SP + M | 1/2 | UBZ | UN → BZ | BN → UZ |
| T9 before submission, U is the full Review 138 T8 body | 1/3 | UBZ | UN → BZ | BN → UZ |
| T9 after upper CRLF | 1/3 | BZ | 0 → BZ | BN → Z |
| T9 after flush | 1/3 | 0 | N → 0 | N → 0 |

Restoring the previous search bound in the scroll comparison recovers
T1 and T2. T3 requires the comparison to include the covered suffix
when A is already in history. For T4, the diagnostic changed the
check for an input space underneath the wide tail. For T5 it changed
the wrap-column reset on a widening cluster. For T7, allowing gap
promotion to reach the earlier row in history recovered all three
starting widths. T8 traces to the width assigned to an erased
soft-wrapped row. Reinstating the previous test for marks in padding
recovers T6 and preserves coverage in T9, but it also brings back
the missing spaces in the original Review 138 T8 pending body.
The regression tests need to check both the pending spelling and the
coverage after submission.

**Partial scroll performance.** The two performance cases from Review
138 now have stable visit counts at 100 and 5,000 history rows. Three
adjacent cases still scale with history in both DLLs. Each row below
uses the Review 138 performance preparation, single-count scrolls and
seven alternating public-ABI trials per DLL for the timing column.
The retirements, final pending bytes and empty second flush agree in
both versions.

| ID | Geometry and measured operation | Candidate history visits at 100 → 5,000 rows | Median at 45,000 rows, previous → candidate |
| --- | --- | ---: | ---: |
| S1 · P2 | 4×24, margins 1–2, first SU. The displaced row is screen row 0 internally, and preparing it starts at the beginning of history. | 603 → 30,003 | 31.59 → 38.14 ms |
| S2 · P2 | 4×24, margins 2–3, SD after SU. Preparing the split visits the full prefix after comparing the suffix. | 101 → 5,001 | 3.41 → 3.83 ms |
| S3 · P2 | 4×23, margins 2–4, first of two SDs. Looking up the open recording line rebuilds its cached state from the beginning of history. | 117 → 5,017 | 3.34 → 3.36 ms |

#### Review 140 — Restoring a split revision and preserving gaps through reflow

Windows x64 Release DLL 604399A7 passes all 60 public-ABI paths from
Review 139 and all 24 paths from the parent issue's acceptance matrix.
The comparison DLL is E7D8875D. A through E stand for full runs at the
starting width. The cell cases below use the Review 138 Q preparation,
where B is a full run and Z is the single pending final character.
Coordinates are one-based. M denotes U+FEFF, SP one ASCII space and
N a received CRLF. Every result column starts a fresh run.

| ID | Preparation and observed result | Control |
| --- | --- | --- |
| T1 · P1, new | Record ABCD and CRLF. Change the first B and C to +, insert a row at row 4, restore B and overwrite the restored cell with Z. Fill row 3 with Y. Archive A with SU(1), set margins 1–3, issue SD(2), SD(1) and reset margins. The scrolls retire YYYY and ZBBB at width 4. Direct flush drops the pending D run and CRLF on row 4 emits zero. | The prior DLL and three single scrolls preserve D and its ending at widths 4 and 80. Disabling the row-local restored-owner shortcut recovers both. C still carried an outstanding pre-split edit when it retired. |
| T2 · P1, both | Record ABCDE and CRLF, change the first C and E to +, insert two rows at row 4 and restore E on row 7. Write ! at (2,3), fill row 3 with Y, archive A with SU(1), then issue SD(1), SD(2), SD(1) inside margins 1–4. The surviving logical part spans rows 5 and 6. Flushing returns only A, and CRLF on row 6 loses both D and E and their ending. | Four single scrolls preserve both runs. At width 80 the lower CRLF emits 162 bytes and the following flush returns the 80-byte A. Moving the restored edit to the first following row also works. Looking up the owner beyond that first row recovers the original case. |
| T3 · P2, both | Use Review 139 T2 with the temporary B edit and its restoration at (2,2). After restoring B, write 界 at (2,1), whose second cell replaces that restored column. Fill rows 3 and 4 and send the two counted scrolls as in T2 of that review. The candidate retires XXXX and 界BBYYYY at width 4, then repeats the covered E run on flush or lower CRLF. ECH(1) or ICH(1) at (2,2) also reproduces it. | Omitting the temporary B edit gives the same display and retirement and preserves E's coverage at widths 4 and 80. The affected column can be inside a write or edit range. |
| T4 · P2, new width-dependent spelling and resubmission | At w=6, n=3, write SP at (2,1) and M at (3,1), visit 7×28, return to 3×28 and restore 6×24. The three spaces between Q and M become five. In the five-column Review 139 T9, add a final 5→4→5 trip. Two spaces after M disappear. After an upper CRLF the trip reopens the upper body and ending. After a full flush the next flush repeats the upper body. At w=12 a final 12→11→12 also reproduces this. | The narrow and no-trip controls agree for the six-column case. The prior DLL retains the submitted state on the additional trip after the full T9 preparation, although its earlier pending spelling was already short. At w=8, n=4, write M at (1,2) and T at (3,1), restore the width, flush and visit 3×28 and back. The first flush contains Q, M, seven spaces and T in the upper body. The next flush repeats QMT. |
| T5 · P2, new | At w=4, n=2, apply ECH(1) at (3,1), write M at (2,1), visit width 3 and return to 2. Receive TAB at (2,1) and restore width 4. The upper body loses the single surviving space of the tab expansion. | Both paths on the previous DLL and the no-trip candidate give Q, M, SP. Removing only the special handling of columns past the mark recovers the space. |
| T6 · P2, both | At n=w/2 write 界 at (2,1). Shrink the height from 28 to 25, which moves the preceding row into history. Erase the glyph at its new (1,1) with ECH(1), restore height 28 and then the starting width. At w=80 the candidate reopens the covered upper body as Q + 39 SP + Y and reopens its ending. DCH(1) and EL(0) reproduce the same result. | Erasing the same cell before shrinking or after growing leaves the upper body and ending covered. Looking up the preceding row across the history boundary restores all three controls at widths 4, 8 and 80. |
| T7 · P2, both | At w=4, n=2, write 界 at (1,2). Visit width 3, return to 2 and erase the glyph with ECH(1) at (2,1) before restoring width 4. The upper CRLF repeats Q + 2 SP + Y and its ending. Replacing the glyph with one received space instead gives an upper body with two spaces between Q and Y. | Without the trip, erasing restores the covered upper body and ending. Receiving a space instead creates a pending upper body with one space between Q and Y. All final displayed cells and wraps match across the trip for each operation. |
| T8 · P2, new | At w=4, n=2, receive one space at (2,2), write X at (3,1) and 界 at (1,2). Visit width 3 and return to 2, overwrite the glyph with T at (2,1) and restore width 4. The upper body changes from QT + SP + X to QTX. | The previous DLL preserves the space on both paths. The candidate preserves it without the trip. Removing X gives the original Review 139 T4, which correctly emits QTY. |
| T9 · P2, new | At w=4, n=2, write X at (3,1), then U+2764 and U+FE0F at (1,2). Replace the resulting wide cluster with T at (2,1) and restore width 4. The candidate emits QT + SP + X without an intervening trip and QTX with a 2→3→2 trip after the complete cluster. | The previous DLL emits QTX on both paths. Removing only the new prior-body check restores agreement. Review 139 T5 receives a literal space as the replacement and retains both of its required spaces. |

**Decision matrix.** First identify the logical revision and all its
surviving parts. A restored cell finishes the earlier edit only when
all contributing edits are undone before any part was submitted.
Once a part of an outstanding revision is submitted, retirement
counts as a submission and restoration elsewhere cannot retract its
bytes. A later edit affects just its own part. Apply this rule to the
whole range touched by the operation, including the trailing cell of
a wide character. The same rule applies across screen and history
rows and across the entire following logical part.

Next determine the bytes of each pending part in logical order.
Preserve received spaces, interior gaps required by retained content,
the surviving expansion of a partial tab, and the position of format
marks. Exclude unused display padding. Erasure can restore a covered
revision. Receiving an actual space can create a new revision with
the same visible cells. Resizing without loss preserves the resulting
bytes, their submitted state and each received ending. Finally apply
the operation to those states. A non-newline flush consumes pending
body bytes only. CRLF consumes the targeted pending body and ending,
leaving other parts due. An independent blank owns its own ending.

| State immediately before the operation | Witness and CRLF rows | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| Another pre-split edit was still outstanding at retirement. The remaining lower part L is due, A is in history and the upper target is an independent blank. | T1, L=D, 1/4. T2, L=DE, 1/6. | AL | N → AL | LN → A |
| All earlier edits were undone before submission. A later local edit did not touch E, whose body and ending stay covered. | T3, 1/6 | A | AN → 0 | 0 → A |
| Upper body U, lower body B and tail Z are pending. Reflow preserved all three. | T4–T5, T7 with received SP and T8–T9, exact U below | UBZ | UN → BZ | BN → UZ |
| The upper body and ending are covered, either by the preceding CRLF or by restoration. Lower B and tail Z remain due. | T4 after upper CRLF, T6 after erasure (1/3), T7 after erasure (1/2) | BZ | 0 → BZ | BN → Z |
| Lower B and its ending were submitted. Upper U and tail Z remain due. | T4 after lower CRLF, 1/3 | UZ | UN → Z | 0 → UZ |
| All pending bodies were flushed. Both targeted endings are new and still due. | T4 after full flush, 1/3 | 0 | N → 0 | N → 0 |

For T4 at six columns, U is Q + 3 SP + M + Y (rows 1/3).
For the five-column T4, U is Q + SP + M + 2 SP + TY (rows 1/3).
For T5, U is Q + M + SP (rows 1/2). For T7 with a received space,
U is Q + SP + Y (rows 1/2). T8 requires QT + SP + X (rows 1/2).
For T9 the same U must be used on both paths, including before the
final width restoration. The candidate's no-trip reference is `QT X`
and the prior DLL's is `QTX`. The round-trip violation is confirmed.
The number of spaces in this specific overwrite still needs an
independent determination from the origin of the cleared cell. Each
repeat flush without further input is empty.

**Performance.** The three Review 139 partial-scroll costs no longer
grow with history in their original probes. With the same 4×24
preparation and margins 1–3, after two SU(1) operations a third SU(1)
or SD(1) starts scaling with history again. At 100 and 500 archived
rows the previous DLL visits 6 rows in either direction. The candidate
visits 108 and 508 for SU, and 109 and 509 for SD. At 45,000 retained
rows the third-operation medians change from 0.046 to 5.973 ms for SU
and from 0.043 to 6.347 ms for SD. The first SU is faster in the
candidate. Retired text and both flushes agree in every run.

A separate cost occurs when just the final column of a pre-split edit
is still outstanding. Record ABCD and CRLF, edit the first full row
to plus signs, insert a row at row 4, then restore every A except the
last. Send 128 redraws of the already matching first A in one receive.
At width 320 the median changes from 0.192 to 3.685 ms because each
redraw compares the edit's columns again up to the final mismatch.
The timings use seven alternating public-ABI trials per DLL. The
redraws leave the recording output unchanged.

One shared cost also remains in the previous S1 preparation. Leave the
first A untouched and keep the following edit. At 4×24 with margins
1–2, the first SU(1) visits 603 and 30,003 history rows with 100 and
5,000 retained rows respectively. At 45,000 rows the previous and
candidate medians are 48.708 and 50.209 ms. The loss of the bounded
path depends on whether the retiring row has a cell revision.

#### Review 141 — Retained revisions, cursor targets and space origin

The Windows x64 Release DLL D7615399 passes the 105 public-ABI paths
for Review 140 T1–T9 and all 24 original parent-issue paths. The
comparison DLL is 604399A7. The previously open spelling question for
T9 can now be resolved. Before U+FE0F widens the heart, its destination
row contains no received cells. After T replaces the complete cluster,
only T is left at the destination. The upper body is therefore QTX.
In a separate run, receiving one space under the trailing half before
the heart arrives gives QT + SP + X. The candidate preserves both
results on either width path.

In the cases below A through E denote full runs at the starting width,
M denotes U+FEFF, SP one ASCII space, and N CRLF. The cell cases use
the Review 138 Q preparation. Each final operation starts from a
fresh model. The second flush is always empty.

| ID | Reproduction | Actual result, expected result and controls |
| --- | --- | --- |
| T1 · P1, both | Record ABCD and CRLF. Change the first A and C to +, insert a row at row 4, restore A, then overwrite the first A with !. Fill rows 2 and 3 with Z and Y. Archive A with SU(1), set margins 1–3, send SD(2), SD(1), then reset margins. | The scrolls retire Y and Z, but flush omits D and CRLF on row 4 loses its body and ending. Three single scrolls keep both. Searching for the restored edit in history as well as on screen recovers all three paths at widths 4 and 80. |
| T2 · P1, both | Record ABCD and CRLF, change the first C to + and insert a row at row 4. Replace the first B with !, fill C's row with Z and write one Z on the inserted row. Archive A and B with SU(2), set margins 1–2, issue SD(2) and reset margins. | Counted and single scrolls retire the same Z bytes. The counted scroll drops the pending archived A prefix from the next flush. At width 80 direct flush is 160 bytes instead of 240. Retaining the archived prefix also when the inserted row has content recovers all paths. |
| T3 · P1, both | At w=5, n=2, write T at (3,1), restore width 5 and delete one character at (1,1). Visit width 2 and return to 5. The display still puts Y on row 2, B on row 3 and Z on row 4. | Direct flush still has the correct bytes, but CRLF on row 3 submits Z and its ending, then flush emits the upper body and B. Without the trip it submits B and its ending, then flush emits the upper body and Z. After the trip the Text snapshot puts B on row 2 and Z on row 3. At width 80 this also reproduces with M at (2,1) before the first width restoration. |
| T4 · P2, new | Use Review 140 T3 with the temporary edit at (2,2). Restore B, redraw the same B and receive U+0301, then perform the two counted scrolls. U+FE0F in place of U+0301 also reproduces it. | The candidate properly retires the complete grapheme, then repeats the covered E on flush or lower CRLF. The previous DLL and omitting the temporary edit retain coverage. Preserving completion of the earlier edit before clearing the base cell for extension recovers the three paths at widths 4 and 80. |
| T5 · P2 | Complete the five-column Review 140 T4 preparation. Flush, issue ECH(1) at (1,2) and visit 2×28 before returning to 5×24. Repeat in a fresh session with an upper CRLF instead of the first flush. | The erase alone and the trip alone preserve coverage. Together they repeat Q + M + TY after a full flush, or reopen Q + M + T and its ending after an upper CRLF. The previous DLL keeps coverage with the full preparation. With only the initial restoration to five columns both versions reproduce the defect. Reverting the test for anchors in the following row recovers the full-preparation coverage but also changes older pending spellings. |
| T6 · P2, new | At w=4, n=2, write 界 at (1,2), optionally visit width 3 and return to 2, then write T at (3,1). Erase the glyph with ECH(1) at (2,1) and restore width 4. Repeat with one received SP instead of ECH. | The upper body is Q + 2 SP + T before the final restoration on the no-trip path. The previous DLL preserves the two spaces with or without the trip. After the trip the candidate emits QT after ECH, or Q + SP + T after the literal space. Disabling either the inferred trimmed-wide flag or its wrap-width reset recovers both witnesses. |
| T7 · P2, new | At w=5, n=2, receive U+FE0F at (2,1) and M at (1,2), optionally visit width 7 and return to 2, then perform EL(1) at (2,1) and restore width 5. | The trip inserts a space between M and Y in QMY. The candidate's no-trip path, the narrow reference before final resize and both paths on the previous DLL agree on QMY. Disabling the following-row anchor check recovers it. |
| T8 · P2 | At w=8, n=4, write T at (3,1), receive TAB followed by M at (2,1), restore width 8 and visit 5×28 and back. | The narrow starting state on both DLLs and the first eight-column flush on the candidate give Q + 6 SP + M + SP + T. The second width trip loses the space after M. The previous DLL already lost that space on the first restoration. The expected TAB expansion follows the received tab span and the mark's position within the logical line. |
| T9 · P2, both | Use the Review 140 T9 setup with a two-cell 界 in place of the heart and its variation selector. The continuation has no received cell underneath its trailing half. Overwrite it with T at (2,1) with and without the 2→3→2 trip, then restore width 4. | Without the trip both DLLs give QT + SP + X. With the trip both give QTX. The empty-cell control for the widened heart and the cell snapshots establish QTX. Receiving a space underneath the glyph is the separate case in which the space survives. |

**Common decisions.** Determine the target from the cursor on the
retained display and its logical line identity. Unserialized padding
can still occupy a display column and affect which logical line a
later cursor address selects. Next determine the complete revision
at the time of the edit, across screen and scrollback. A counted
scroll can retire several spans in one operation. Mark only the bytes
of that revision that actually left retention as submitted. A covered
base scalar can be followed by a scalar that changes its grapheme.
The new edit then starts at the complete affected cluster.

Determine the spelling of the pending body from the origin of its
cells. A wide continuation with no covered input supplies no space,
whereas a real space, a surviving partial tab and an interior gap
anchored by surviving text can supply spaces. A zero-width mark fixes
an ordering position in that sequence. Recompute only what an actual
edit changed. A content-preserving reflow or an erase that leaves
the logical bytes intact preserves both body and ending coverage.
Finally submit the resulting pending body and ending independently.

| State and applicable decision | Example CRLF targets (upper/lower) | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| Pending archived prefix H and pending surviving D. The upper target is an independent blank. | T1, H is the !-edited A, 1/4. T2, H is A followed by the !-edited B, 1/3. | HD | N → HD | DN → H |
| Reflow retains pending upper U, B and tail Z. Addressing B consumes B and its ending. Use U's original spelling on either width path. | T3 and T7–T8, 1/3. T6 and T9, 1/2. | UBZ | UN → BZ | BN → UZ |
| The earlier pre-split edit was restored before submission. The later grapheme edit was local and has already retired. E and its ending remain covered. | T4, 1/6 | A | AN → 0 | 0 → A |
| A complete flush covered all bodies and left both target endings due. The subsequent erase did not revise the logical bytes. | T5 after flush, 1/3 | 0 | N → 0 | N → 0 |
| Upper CRLF covered its body and ending. The same subsequent erase leaves B and Z pending. | T5 after upper CRLF, 1/3 | BZ | 0 → BZ | BN → Z |

In T3 at width 5, U is 3 SP + TY. T6 requires Q + 2 SP + T in both
erase and received-space examples. T7 requires QMY. T8 requires Q +
6 SP + M + SP + T. T9 requires QTX with no space received underneath.
Testing only direct flush would miss T3 because its error assigns the
correct stored bytes to the wrong received ending.

In the five-column T3, deleting Q leaves four serialized columns on
the first row and five physical columns before Y. After the round trip
the Text projection fits Y onto that row, moving B and Z up one row
in the recording model. The display still starts Y on a separate row.
The five-column T5 also has a shorter witness in both versions. Use
the Q preparation at two columns, write T at (3,1) and M at (2,1),
then restore five columns and flush. Either ECH alone or the width
trip alone gives an empty next flush. Together they reopen the upper
body. In T8, tracing the 8→5 transition placed the received tab in
columns [4,7), the mark at 7 and the projected gap in [1,8). Treating
the entire span after the tab as omitted also discards the surviving
space in [7,8).

**Performance.** All three Review 140 examples improve. In the
candidate the third SU/SD at 45,000 history rows takes about 0.012 ms,
and 128 identical redraws at width 320 take 0.186 ms. The operation
used to modify a row and whether its covered text actually changes
still matter for the following cases. Times below are alternating
public-ABI medians from the previous and candidate DLL. Each comparison
checks the submitted bytes and the empty second flush.

| ID | Preparation and path | Work and timing |
| --- | --- | --- |
| S1 · P2, new | Use Review 140's 320-column restored-prefix example. Erase the final, still mismatching cell once. Without moving the cursor, send ECH(1) on that already empty cell 128 times in one receive. | Each erase rechecks all 320 columns. The candidate visits 40,960 columns and takes 8.588 ms versus 0.206 ms previously. At widths 16 and 80 the visit counts are 2,048 and 10,240. |
| S2 · P2, both | Use the partial-scroll preparation at 4×24, set margins 1–2 and issue DL(1) twice. | The second DL visits 106 and 506 history rows at archive sizes 100 and 500. At 45,000 rows the time changes from 8.867 to 8.545 ms. Both deletions emit zero bytes. |
| S3 · P2, both | Shrink to 4×23, set margins 2–4, write X at (2,1) and issue IL(1). | IL visits 409 and 2,009 history rows at archive sizes 100 and 500. At 45,000 rows the time changes from 39.350 to 29.098 ms. The insertion emits zero bytes. |

#### Review 142 — Addressed lines, retained spaces and submitted spans

Windows x64 Release D1187982 passes all 78 public-ABI paths for Review
141 T1–T9 and all 24 original #271 paths. The comparison DLL is
D7615399. The cell examples below start with the Review 138 Q
preparation. Coordinates are one-based. A letter naming a full row
denotes a run at the initial width, except that Q, T, Y and the final
Z in the Q preparation are individual characters. SP is one ASCII
space, M is U+FEFF, N is CRLF and 0 means zero bytes.

| ID | Reproduction | Expected and observed output |
| --- | --- | --- |
| T1 · P1, both DLLs | At five columns, narrow to two, write T at (3,1), restore five columns and issue ICH(1) at (1,1). Visit 2×28 and return to 5×24. | The display snapshot puts Y, B and Z on rows 2, 3 and 4. The Text snapshot has joined Y to row 1 and puts Z on row 3. CRLF on row 3 emits ZN and leaves B pending. The control emits BN and leaves Z pending. Direct flush agrees on both paths. Also reproduced at 8, 12 and 80 columns, and with a received TAB followed by DCH at eight and 80 columns. |
| T2 · P2, both | Record ABC and CRLF. Change the first A to +, insert a row at row 3, restore A, then replace its first cell with !. Fill row 2 with Z, write x on row 3, set margins 2–3, send SD(2) and reset margins. | At width four the scroll emits ZZZZx. Flush then repeats CCCC after !AAA, and CRLF on row 4 repeats CCCCN. Omitting the temporary A edit and restoration gives the same display and ZZZZx retirement, with just !AAA pending. Two separate scrolls also preserve C's coverage. Confirmed at four and 80 columns. |
| T3 · P2, both | At w=5, n=2, write T at (3,1) and M at (2,1). Restore five columns. Flush, erase the empty cell at (2,2) with ECH(1), visit 2×28 and return to five columns. Repeat with upper CRLF in place of the initial flush. | After the first flush the next flush should be empty, but emits QMTY. After the first upper CRLF, the next upper CRLF should be empty, but emits QMT and N. Omitting either the erase or the width trip preserves both forms of coverage. EL(0) on the empty suffix also reproduces it. |
| T4 · P2, both | Use T3 after its first full flush. Erase the T at (1,5), then compare flushing before and after the 5→2→5 trip. | This erase revises the upper body. Both DLLs initially give Q + SP + M + 3 SP + Y. After the trip all three spaces between M and Y disappear. The display and intervening output agree. |
| T5 · P2, new | At w=8, n=3, write T at (3,1) and at (2,1), restore eight columns, then visit seven columns and return to eight. | The upper body loses both spaces between the first and second T in Q + 2 SP + T + 2 SP + TY. With M followed by TAB at (2,1), the three spaces after M become two. The narrow reference, the control without the last trip and both previous-DLL paths agree. TAB followed by M preserves its own spelling. Reverting the extra condition for promoting a partial gap in reflow recovers both witnesses. |
| T6 · P2, new | At w=8, n=2, write 界 at (1,1), visit width seven and return to two, add U+0301 at (2,1) and restore eight columns. | Two spaces disappear immediately before 界. The expected body is Q + 3 SP + 界 + U+0301 + Y. The candidate emits one space. U+FE0F reproduces it. Leaving out the combining scalar or the trip preserves the spaces, as does the previous DLL. Disabling the whole-row padding reset for the wide wrap in a diagnostic build recovers the case. |
| T7 · P2, new | At w=5, n=2, write SP at (2,2) and T at (3,1), then issue DCH(1) at (2,2), the last column. Restore five columns. | The upper body is QTY instead of Q + 3 SP + TY. The loss is already present at two columns. At the last column ECH(1) and EL(0) produce the expected body on both DLLs. Inserting a 2→3→2 trip before DCH, or reinstating the lower bound on the shifted gap in a diagnostic build, also recovers the three spaces. CRLF still selects the correct logical line. |

**Decision matrix.** Resolve the cursor on the retained display first,
including columns omitted from the log. Identify the revision of that
logical line. A pure resize or an erase of an already empty suffix
preserves the pending body and ending. For a real edit, derive the new
body from the surviving received cells, tab spans, mark positions and
interior gaps. For a scroll, determine which parts of that revision
actually retired and which remained covered. In each case, evaluate
the addressed ending separately from its body's coverage.

The three output columns start from independent sessions in the same
state. U denotes the upper body spelled according to these rules,
B the separate B run and Z the pending tail. H is the revised A run
starting with !. Every subsequent flush in these examples emits zero
bytes.

| State before the next operation | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| U, B and Z pending. Reflow preserves the display target and all interior spaces, including those before an extended cluster or between received cells. Upper is row 1, lower is B on row 3 (T1, T5–T7). | UBZ | UN → BZ | BN → UZ |
| All bodies submitted by flush. Both addressed endings are due. Erasing an empty continuation cell leaves coverage intact (T3). | 0 | N → 0 | N → 0 |
| Upper body and ending already submitted by CRLF. B and Z remain pending. The same empty erase preserves both upper submissions (T3). | BZ | 0 → BZ | BN → Z |
| All bodies previously flushed, then a real edit revises U. Both addressed endings are due (T4). | U | UN → 0 | N → U |
| H pending on row 1. The counted scroll submitted the displaced text. The surviving C and its ending on row 4 are still covered (T2). | H | HN → 0 | 0 → H |

Two diagnostic builds distinguish neighboring failures. Preserving the
display wrap extent on ICH restores the addressed row in the
five-column T1 case. The TAB and DCH variant still selects Z. Skipping
the recording-state adjustment for an empty erase beyond the row text
restores both T3 coverage cases. The meaningful erase in T4 still
loses its three spaces after reflow.

**Work per operation.** The three Review 141 performance witnesses
improved. In seven alternating Release trials at 320 columns or 45,000
history rows, repeated ECH fell from 7.932 to 0.206 ms, the second DL
from 8.829 to 0.028 ms and IL from 54.748 to 0.037 ms. Nearby cases
still scale with the retained history or with already matching columns.
The following medians use five alternating public-ABI trials per DLL.
Candidate source counters measure row visits and column comparisons.
Both DLLs produced identical retirement bytes, pending flush bytes and
an empty second flush in each case.

For S1 and S2, record a P prefix of 4n characters followed by four
characters each of A, B, C and D and CRLF at 4×24. Issue SU(19), write
a plus sign at (1,1), insert a row at row 4, write ? at (2,1), fill row 3 with
Z and set margins 3–4. After the measured operations, restore height
24 and margins 3–4, write A at (1,1), reset margins and flush.

| ID | Measured operation | Observed work |
| --- | --- | --- |
| S1 · P2, new | Shrink to 4×22, set margins 2–3, write X at (2,1) and issue SU(1) twice. Time the second SU, which submits DDDD. | At 100 and 500 history rows the candidate visits 716 and 3,516 rows. At 45,000 rows the median changes from 0.036 to 43.780 ms. Restoring the earlier condition for replaying the retained prefix removes the full scan in a diagnostic build. |
| S2 · P2, both | Stay at 4×24, set margins 1–3, issue DL(1), then IL(1) or SD(1). Both operations submit zero bytes. | The second operation visits 506 and 2,506 rows at archive sizes 100 and 500. At 45,000 rows IL changes from 38.134 to 39.166 ms and SD from 38.624 to 35.186 ms. |
| S3 · P2, both | With the final A still outstanding in the Review 141 restored-prefix preparation, set SGR 41. Erase the last two cells with ECH(2) and issue DCH(1) on the empty final cell. Repeat DCH 128 times in one receive. Repeat the experiment with ICH. | At widths 16, 80 and 320 the candidate compares 7,680, 40,448 and 163,328 columns for either operation. At width 320 DCH takes 44.194 ms and ICH 45.387 ms. The same colored ECH compares zero columns. |

#### Review 143 — Which revision and ending a terminal operation submits

Windows x64 Release 5100F831 passes all 54 Review 142 Text paths and
all 24 original #271 paths through the public ABI. The comparison
DLL is D1187982. The resize examples use the Review 138 Q preparation
and one-based (row, column) coordinates. A through E denote full runs
at the starting width, M is U+FEFF, SP is one ASCII space and N is
CRLF. Each result column below starts from a fresh session.

| ID | Operation and controls | Effect on the Text log |
| --- | --- | --- |
| T1 · P1, both DLLs | Record ABCD and N, change the first C to +, insert two rows at row 4, fill rows 2 and 3 with Z and Y respectively, then archive A with SU(1). With margins 1–4 issue SD(1), SD(2), SD(1), then reset the margins. Compare four single scrolls. | Both paths retire Y followed by Z and leave the same display. At width four, direct flush emits AAAA instead of AAAADDDD. CRLF on row 5 emits 0 instead of DDDDN. At widths four and 80, letting the outstanding retiring edit carry its revision through to its surviving lower end restores all three paths in a diagnostic build. With a two-row D+E survivor and three inserted rows, the 80-column case loses 162 bytes on lower CRLF. |
| T2 · P1, both | At w=20, n=10, write T at (3,1), receive TAB at (2,1), restore width 20 and insert one cell at (1,2). Visit width two and return to 20. Also reproduced at widths 24, 32, 40 and 80. | The display keeps B on row 3 and Z on row 4. The Text snapshot places B on row 2 and Z on row 3. CRLF on the visible B emits ZN instead of BN and leaves B pending. The control without the trip and direct flush agree on the bytes of the upper body. Applying the same physical tab-wrap extent to insertion as deletion in a diagnostic build restores the target. |
| T3 · P2, both | Repeat Review 142 T2 with an extra D run before the original CRLF. The covered lower logical line now spans C and D. Other witnesses restore the temporary A edit in column 2 before writing ! in column 1, or archive the restored A before the counted scroll. | SD(2) correctly retires the Z run and x. It also reopens the covered lower body and ending. With the extra D run at width four, lower CRLF emits CCCCDDDDN instead of 0. The control without the temporary edit and the two single scrolls both retain coverage. At widths four and 80, matching restored columns, looking up their owner in retained history and comparing against the full surviving logical end recovers all three witnesses in a diagnostic build. |
| T4 · P2, both | At w=5, n=2, write T at (3,1) and M at (2,1). Restore width five, flush, issue DCH(1) on the empty cell at (2,2), then visit two columns and return to five. Repeat with an initial upper CRLF. | The flush case repeats QMTY. The CRLF case repeats QMT and N on upper revisit. DCH alone and reflow alone preserve coverage. A pending-body variant needs no final resize. Write T at (2,1), restore width five and delete at empty (2,5). Q + SP + TY becomes QTY. At width 80 it loses 39 spaces. Avoiding the recording-state restoration when DCH moves no content recovers these witnesses. |
| T5 · P2, both | At w=5, n=2, write T at (3,1) followed by one SP at (2,1). Restore width five, then visit width two and return. Compare before submission, after full flush, and after upper CRLF. | The narrow reference and first restoration give Q + 3 SP + TY. During the second trip this becomes Q + 2 SP + TY, even with no edit. After a full flush this duplicates the shortened body. After an upper CRLF it repeats Q + 2 SP + T and N on upper revisit. With a genuine Q→! edit after the full flush, the upper body should record ! + 3 SP + TY. |
| T6 · P2, new | At w=5, n=2, receive T at (2,1) and then at (3,1). Restore five columns and visit three columns and back. A second witness at w=8, n=3 receives T at (3,1) and SP at (2,3), visits eight columns and returns to three, then issues DCH(1) at (2,3) and restores width eight. | The first case loses the middle SP in Q + SP + T + SP + TY. In the second the candidate keeps only two of five spaces between Q and TY. ECH(1) and EL(0) at that last column preserve all five. At w=12, n=4 it keeps three of seven. The previous DLL preserves all spaces. Removing only the new tab and format-mark conditions for retaining an interior gap in reflow restores both cases. |
| T7 · P2, new | At w=8, n=2, write T at (3,1), receive TAB at (2,1) and issue DCH(1) there. Restore width eight. | The upper body has three spaces between Q and T instead of five. The previous DLL, a 2→7→2 trip immediately before DCH, and a diagnostic build without the new tab-shift branch retain all five. The recorded target and both independent endings agree. |
| T8 · P2, both, partial improvement | At w=5, n=2, write T at (3,1), write 界 at (2,1) and delete one column at the start of the two-cell glyph. Compare direct submission at width two with submission after restoring width five. | ECH(1), ECH(2), EL(0) and DCH(2) remove the same displayed glyph and retain three spaces in Q + 3 SP + TY. DCH(1) retains one space at width two on the candidate, then three after the resize. It retained zero spaces at both widths on the previous DLL. The width-dependent result is new. |
| T9 · P2, both | At w=20, n=10, write T at (3,1) and M at (2,1), then restore width 20. Flush and write one SP at (1,2) within the serialized interior spaces. Also test writing that SP before the first flush and replacing it with ! in independent sessions. | Before the first flush, receiving SP leaves the serialized body Q + 9 SP + M + 10 SP + T unchanged. After submission, the same input makes the next flush repeat an upper body missing all ten spaces after M. An additional 20→21→20 trip restores the empty flush. A genuine ! replacement preserves the ten spaces and submits the revised body. At width 80 the erroneous repeat loses 40 spaces after M. |

**Decision matrix.** First map the addressed display row to the full
retained logical line, accounting for all display columns occupied at
wraps. Next determine whether any content of its revision was submitted
before a split edit was restored. Include sources in scrollback and
survivors spanning multiple rows. A counted removal submits exactly
the pending fragments that leave retention. For a cell operation,
resolve the affected grapheme or tab span, keep explicit space origin
for subsequent edits and compare the resulting body with the submitted
body of that same revision. Geometry alone preserves the comparison.
Finally consult the addressed ending independently.

H is the pending upper or archived prefix in a scroll case, L the
surviving lower body, U the correctly spelled upper body in the Q
preparation, B the separate B run and Z its pending tail. An adjacent
letter denotes concatenation. Zero denotes zero bytes. A further flush
after each listed path is empty.

| State when the operation begins | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| A pre-split edit remained outstanding at retirement. H and L are pending. Upper addresses an independent inserted blank, lower addresses L (T1). | HL | N → HL | LN → H |
| The pre-split edit was fully restored before retirement. A later edit made H pending. Upper addresses H on row 1 and lower addresses the covered L on row 5 in the two-row survivor example (T3). | H | HN → 0 | 0 → H |
| Same restoration, but H has since entered history. Upper addresses an independent blank on row 1 and lower the covered L on row 3 (T3). | H | N → H | 0 → H |
| U, B and Z pending. An insertion changes the display wrap extent, a deletion removes a grapheme or part of a tab, or reflow changes physical rows. Preserve surviving interior spaces and resolve lower CRLF to the visible B (T2, T4–T8). | UBZ | UN → BZ | BN → UZ |
| All bodies were flushed. Empty DCH, content-preserving reflow or a received SP that keeps the same serialized body leave both addressed endings due (T4, T5, T9). | 0 | N → 0 | N → 0 |
| Upper body and ending were already submitted by CRLF. The same no-change operations leave B and Z pending (T4, T5). | BZ | 0 → BZ | BN → Z |
| A genuine replacement revises U after a full flush. Preserve the spaces outside the edit and submit that new body once (T5, T9). | U | UN → 0 | N → U |

**Work per operation.** The original Review 142 S1–S3 workloads
improved. At 45,000 history rows, medians for the second SU, DL then
IL, and DL then SD changed from 53.018, 44.843 and 39.405 ms to 0.034,
0.025 and 0.034 ms respectively in three alternating trials. At width
320 the repeated same-color DCH and ICH on the last cell changed from
51.406 and 56.528 ms to 0.169 and 0.168 ms in five alternating trials.
For the following neighboring operations, both DLLs produced the same
retirement and flush bytes, including the empty second flush. The row
and column counts come from instrumentation on the candidate source.

| ID | What is affected | Work that remains on both DLLs |
| --- | --- | --- |
| S1 · P2 | With the last two cells already erased using SGR 41, repeat DCH or ICH on the penultimate cell 128 times. Alternatively use the final cell and alternate SGR 42 and 41. | The candidate compares 7,680, 40,448 and 163,328 columns at widths 16, 80 and 320. At width 320 it takes 48.552/54.033 ms for penultimate-cell DCH/ICH and 60.194/55.524 ms when changing color. Color-changing ECH takes 0.463 ms and makes no such comparisons. Separate the visual update from comparing an unaffected Text revision. |
| S2 · P2 | Use the Review 142 history preparation at 4×23 with margins 2–3. Write X at (3,1), then SU(1) and SD(2). The latter retires one X. | SD(2) scans 407 rows with 100 history rows and 2,007 with 500. At 45,000 rows its time changes from 19.573 to 20.091 ms. The unfactored logical-line inspection traverses the retained fragments several times. |
| S3 · P2 | With the same preparation at 4×24 and margins 1–3, write X at (2,1). Compare SU–IL–SU and DL–IL–SD, all single-count. | The third operation rebuilds the archived prefix summary. Candidate row visits increase from 111 to 511 and from 114 to 514 when the archive grows from 100 to 500 rows. At 45,000 rows the candidate takes 3.850 and 3.834 ms respectively. The last operations retire XBBB and ZZZZ. |

#### Review 144 — Display targets, space origin and restored edits

Windows x64 Release CCA9140C passes the 99 public-ABI paths for Review
143 T1–T9 and the 24 original #271 paths. The comparison DLL is
5100F831. Resize examples below use the Review 138 Q preparation.
Coordinates are one-based. A through E denote full runs at the initial
width, M is U+FEFF, SP is one ASCII space and N is CRLF.

| ID | Reproduction | Actual result and independently checked expectation |
| --- | --- | --- |
| T1 · P1, new wrong target | At w=8, n=3, write T at (3,3), receive TAB at (2,1), issue DCH(1) at (2,2) and restore width eight. | The display puts B on row 3. Candidate DCH submits ZN there and leaves B for the next flush. Its upper body has five spaces between Q and T. The previous DLL at width eight and the ECH(1) and EL(0) controls on both DLLs give seven spaces and submit BN on row 3. At width three DCH gives five spaces on both DLLs. Reinstating the previous tab-shift condition restores all three width-eight outcomes. |
| T2 · P1, both | At w=5, n=2, write T at (3,2), receive TAB at (2,1), restore five columns, then issue ECH(1) at (1,1). Visit two columns and return to five. A second case at w=12, n=4 needs no TAB. Write T at (3,4), restore 12 columns, issue ICH(1) at (1,11), then visit two columns and return. | In both cases the display retains B on row 3 and Z on row 4. The Text snapshot joins the continuation onto the first row and puts Z on row 3. Direct flush agrees with the control. CRLF on B submits ZN and leaves B pending. The first case has a pending upper body of 3 SP + T. In the second the upper body and ending are already covered, and only B and Z are due. |
| T3 · P2, new | At w=80, n=40, receive SP at (2,39), 界 at (3,1), then TAB followed by M at (1,2). Issue DCH(2) at (2,39) and restore width 80. | At width 40 both DLLs serialize Q + TAB + M + 72 SP + 界. Restoration leaves only 40 spaces on the candidate. The previous DCH and both ECH(2) and EL(0) controls retain 72. All select the correct B row. At w=5, n=2 the gap shrinks from three spaces to two. Disabling the branch that preserves the anchored columns after DCH restores the expected bytes in each submission path. |
| T4 · P2, both | Record ABCD and N. Change (2,2) from B to +, insert a row at row 4, restore (2,2) to B, write Z at (2,1) and fill row 3 with Y. Set margins 2–4, send three individual SD(1) operations and reset margins. | D and its ending were already covered. At width four direct flush emits AAAADDDD instead of AAAA, and row 5 CRLF emits DDDDN instead of zero. Omitting just the temporary edit and restore gives the same display and retirement output, with D still covered. At widths four and 80, comparing the saved columns of the restored edit when a different column was subsequently overwritten recovers all three outcomes in a diagnostic build. |
| T5 · P2, both | Record ABC and N. Change (1,2) and (2,2) to +, insert a row at row 3, restore both cells, then write ! at (1,1), fill row 2 with Z and write x on row 3. Archive A with SU(1), set margins 1–2, send SD(2) and reset margins. | The scroll submits the Z run and x. Direct flush repeats C after the !-edited A, and lower CRLF on row 3 duplicates C and its ending. Without the two temporary edits, direct flush emits only the !-edited A. Upper row 1 is now an independent blank with its own ending. Confirmed at widths four and 80. |
| T6 · P2, both | At w=5, n=2, write T at (3,1) and one SP at (2,1), restore width five, then visit four columns and return. Repeat with T at (2,1) followed by T at (3,1). A related case uses TAB instead of SP and visits two columns. | The first path shortens Q + 3 SP + TY by one space. The second loses the middle space in Q + SP + T + SP + TY. Either can repeat the changed body after a full flush, or repeat the upper body and ending after an upper CRLF. Letting the next display fragment supply the right-hand text anchor recovers both. Letting a tab span supply the left endpoint recovers the TAB case. In a separate 8→9→8 example the full flush reopens but an already submitted upper ending stays covered. |
| T7 · P2, partial improvement | At w=8, n=2, write T at (3,1), receive TAB at (2,1) and issue DCH(1) at (2,1). Restore width eight, then visit five columns and return. | The candidate initially records Q + 5 SP + T, as required by Review 143 T7. The additional trip grows the pending span to seven spaces. Both the narrow reference on the candidate and its first eight-column result have five. The previous DLL gives three on both of these five-column-trip paths. When the candidate has already submitted the correct body, the trip preserves coverage. |
| T8 · P2, both on ECH and EL | At w=5, n=2, receive T followed by SP starting at (2,1) and receive SP at (3,1). Compare DCH(1), ECH(1) and EL(0) at (2,2), the final column. Visit four columns and restore five. | Directly after the edit all three operations give Q + SP + T + 2 SP + Y. Candidate DCH retains both spaces after T. ECH and EL lose one on both DLLs, as does DCH on the previous DLL. With T at (3,1) the same paths differ on the middle space in Q + SP + T + SP + TY. |

**Decision matrix.** Resolve CRLF to the logical line reached by its
display address, including columns omitted from the file. For an edit,
apply the operation to the original cell, tab or grapheme span and keep
surviving interior spaces in logical order across the physical wrap.
For retirement, determine whether the pre-split edit was restored before
submission by checking the columns it owned. A later write elsewhere,
or the presence of several restored owners, does not change the revision
of a covered survivor. Submit the addressed ending separately from the
body. A width change that retains all content preserves all three
decisions.

U denotes the correctly spelled upper body, B the separate B run and
Z its pending tail. H denotes the surviving pending A prefix. Each
column starts from a fresh session. The arrow separates the output of
CRLF from the next flush, and 0 denotes zero bytes. A further flush
after each path emits zero bytes.

| State before the next operation | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- |
| U, B and Z pending after a cell edit or a resize. Upper targets U and lower targets the displayed B (T1–T3, T6–T8). | UBZ | UN → BZ | BN → UZ |
| Upper body and ending covered, B and Z pending. Reflow preserves the addressed line as well as the coverage of the upper ending (T2, T6). | BZ | 0 → BZ | BN → Z |
| Full flush submitted all bodies but neither of the two outstanding endings. Subsequent geometry alone consumes neither ending (T6, T7). | 0 | N → 0 | N → 0 |
| Original edit restored, H pending on the upper row, lower body and its ending covered (T4). | H | HN → 0 | 0 → H |
| Same covered lower survivor. H is now in history and the upper address is an independent blank (T5). | H | N → H | 0 → H |

**Work per operation.** The three Review 143 performance cases improve.
At width 320 the 128 repeated DCH and ICH on the penultimate empty
colored cell fall from 45.736 and 47.382 ms to 0.376 and 0.453 ms.
At 45,000 history rows the counted SD falls from 71.341 to 0.037 ms.
The third SU and SD after line edits fall from 6.124 and 6.536 ms
to 0.030 and 0.037 ms in the original preparations. The cases below
compare public-ABI Release runs, with candidate instrumentation used
separately for the work counts. Both DLLs agreed on the emitted
retirement and flush bytes and the empty second flush.

| ID | Reproduction | Work and timing |
| --- | --- | --- |
| S1 · P2, new | On a four-column screen, fill a wrapped K line of n rows starting at row 3. Set margins 1–2. Repeat 256 times: write X at (1,1) and issue SD(2). There is no pre-split edit owner to match. | The candidate visits 3,072, 30,720 and 122,880 following rows with n=12, 120 and 480. It walks the entire unrelated K line on every scroll before checking for an owner. With n=480 the seven-trial median changes from 2.198 to 2.931 ms. The scrolls submit 256 Xs, followed by 1,920 Ks on flush. Counted SU and single SD controls make zero such visits. |
| S2 · P2, both | In the Review 143 S1 preparation leave the penultimate cell outstanding. Repeat a write of A followed by DCH at the final cell 128 times. | At widths 16, 80 and 320 the candidate compares 15,360, 80,896 and 326,656 columns. At width 320 the median changes from 112.969 to 120.722 ms. Rewriting the same A without deleting costs 0.474 ms and makes zero split-column comparisons. A real edit to the last cell still inspects the earlier outstanding region repeatedly. |
| S3 · P2, both | In the Review 143 S3 preparation insert a height-only 24→25→24 excursion after IL. Reapply margins 1–3 before the last operation of SU–IL–SU or DL–IL–SD. | The final SU visits 111/511 rows with 100/500 history rows and the final SD visits 116/516. Without the excursion the visits stay at nine and fourteen respectively. At 45,000 rows the candidate takes 5.928 and 4.062 ms for the last operations. The height changes themselves are each under 0.03 ms. The next operation rebuilds the invalidated archived prefix. |

#### Review 145 — Display addresses, surviving edits and retained space spans

Windows x64 Release 4D302E0D passes the 102 public-ABI paths supplied for
Review 144 and all 24 original #271 paths. The comparison is CCA9140C.
The reflow cases use the Q preparation from Review 138. Coordinates are
one-based. Capital A through D in scroll examples stand for full-width
runs. SP is one ASCII space, M is U+FEFF and N is CRLF.

| ID | Preparation | Actual output and control |
| --- | --- | --- |
| T1 · P1, new | At w=12, n=4 write 界 at (2,4), issue ICH(1) at (1,1), then resize to widths 12, 4 and 12 at heights 28, 28 and 24. | The display has B on row 2. CRLF there emits the upper line and N and leaves B for flush. Omitting the intermediate 12→4 excursion or using the old DLL selects B. Just after ICH both DLLs give SP + Q + 3 SP + 界Y, but even a single restoration to 12 drops those three spaces on the candidate. The analogous original gaps are seven at w=20, n=8 and 37 at w=80, n=38. Keeping only the logical span at reflow.rs:756 in a diagnostic build recovers the target and spelling in the 12-column case. |
| T2 · P1, new | Record ABCD and N. Change column 2 of A, B and C to +, insert a row at row 3 and restore B at (2,2). Insert a row at row 5 and restore C at (4,2). Set margins 1–3, send SD(2) and reset the margins. | Only B retires. The pre-split A edit is still pending. At width four, direct flush gives A+AA instead of A+AACCCCDDDD. CRLF on C at row 4 gives N, and CRLF on D at row 6 gives zero. The expected outputs are CCCCN and DDDDN respectively. The previous DLL and omitting the temporary B and C edits retain both bodies. The candidate loses 160 bytes at width 80. Two single SDs also reproduce it. Removing the exception for the restored retiring edit at model.rs:5751 in a diagnostic build recovers all three paths. |
| T3 · P1, new | At w=12, n=4 write M at (3,4), restore 12 and issue DCH(7) at (1,6). Visit five columns and return to 12. | Before the excursion both DLLs give U = Q + 6 SP + Y. On the candidate, direct flush after the trip gives only BZ and upper CRLF gives zero. U and its end were both due. If all bodies were flushed first, the same trip instead reopens QY. The old DLL retains U and its ending on the direct and upper paths, but its lower address on this trip independently selects Z. The no-trip control recovers every expected path. |
| T4 · P2, both | Record ABC and N. Change (3,3) to +, insert two rows at row 3, restore C at (5,3), write ! at (1,2), fill row 2 with Z and write x on both inserted rows. Set margins 2–4, send SD(1), SD(2) and reset margins. | At width four the scrolls submit x and ZZZZx. Direct flush emits A!AACCCC instead of A!AA. CRLF on the covered C emits CCCCN instead of zero. Three unit scrolls, or omitting just the temporary C edit and restore, keep C covered. Reproduces at width 80. |
| T5 · P2, both | Record ABCD and N. Change (1,2) from A to +, insert a row at row 4, restore that cell to A, then write ! there. Fill row 3 with Y. Archive A with SU(1), set margins 1–3, send three unit SD operations and reset margins. | The upper post-split change is pending in history. After retiring Y and B, direct flush emits A!AADDDD instead of A!AA and row 4 CRLF resubmits D and N. Omitting only the temporary edit and its restoration preserves D and its ending. Reproduces at widths four and 80. Accounting for the restored archived edit in a diagnostic build recovers H on the direct path, N then H on the upper blank, and zero then H on D. Leaving a different pre-split A edit outstanding correctly makes D due. |
| T6 · P2, partial repair | Complete Review 144 T1 at width eight. From that state visit two columns and return to eight. In a second case take Review 144 T7 through width nine, restore eight, then take the same extra trip. | T1 initially gives seven spaces between Q and T, then five. T7 gives five, then three. After a full flush before the extra trip, the next flush resubmits the shortened upper body. The old DLL has different initial spellings but preserves its submitted bodies during this trip. T1 already gives five spaces on both DLLs when DCH is flushed at three columns before widening. At that point ECH and EL give seven. An already submitted upper CRLF stays covered on the candidate in the two extra-trip cases. |
| T7 · P2, new | At w=8, n=4 write T at (3,1) and M at (2,1). Restore eight and flush. At (1,5) issue ICH(1) or DCH(1), then optionally visit nine columns and return. Repeat with w=80, n=40, column 41 and a visit to 81. | At eight columns ICH gives Q + 4 SP + M + T without the trip, but adds three spaces after M on the trip. DCH removes M and gives Q + 3 SP + T without the trip, but seven spaces on the trip. At 80 columns ICH adds 39 spaces after M and DCH grows 39 spaces to 79. The old DLL preserves the no-trip results. Limiting the reflow span to logical columns at reflow.rs:756 also recovers the marked ICH and DCH cases in a diagnostic build. The lower B body is already submitted in each path. Replacing M with one received space and using ECH at (1,1) also grows the body from 41 leading spaces before T to 80 at width 80. |
| T8 · P2, new DCH case | At w=12, n=4 write T at (3,2), write 界 at (2,1), then issue DCH(2) at (2,1). Visit three columns and restore 12. | The candidate writes Q + 3 SP + TY. ECH(2) reaches the same display and retains eight spaces. Both operations retain eight spaces on the old DLL. Disabling the promoted-space suffix condition at reflow.rs:828 recovers the DCH bytes on each submission path. |
| T9 · P2, new on ICH | At w=12, n=4 write T at (3,4), write M at (2,1), visit five columns, return to four and issue ICH(1) at (3,4). Restore width 12. | Immediately before restoration, both DLLs give Q + 3 SP + M + 4 SP + Y. After restoration ICH loses all four spaces after M on the candidate. On DCH at the same address both DLLs lose those spaces. The B run and Z remain separate. |
| T10 · P2, new | At w=80, n=40 receive SP at (3,1), TAB at (2,1), then DCH(39) at (2,2) through the right margin. | The candidate gives Q + 41 SP. The previous DCH and both ECH(39) and EL(0) controls give Q + 80 SP. The complete displayed cells match, both at 40 and after restoring 80. Disabling the interior-tab test at model.rs:8059 recovers the intended bytes. At w=12, n=4 the narrower DCH(3) example loses three spaces only while narrow. |
| T11 · P2, new | At w=6, n=3 receive T at (3,1), then T and SP starting at (2,1). Restore six columns. Issue DCH(2) at (1,5). | Without any further resize, the candidate gives Q + 2 SP + TT. The previous DCH and both ECH(2) and EL(0) controls retain two spaces between the Ts. Reinstating the pre-change condition for a deletion reaching the right margin at model.rs:8076 recovers those spaces. |
| T12 · P2, remaining after reflow | At w=12, n=6 write 界T starting at (2,1), T at (3,6) and U+2764 U+FE0F at (1,2). Restore 12, erase the whole first row from (1,1) with ECH(12) or EL(0), then visit two columns and return to 12. | The candidate prepends 12 spaces to Y + 4 SP + T. DCH(12) on the candidate and the old DLL after this trip give just that surviving body. Reverting the cross-fragment anchor condition at reflow.rs:625 in a diagnostic build also removes the 12 spaces. |
| T13 · P2, partial repair | At w=12, n=6 write U+2764 U+FE0F at (2,1) and 界 at (3,1). Restore 12, visit 13 and return to 12. Repeat at w=80, n=40 using width 81. | Both DLLs retain the original four spaces between the clusters at width six. The old DLL loses them on first widening. The candidate preserves them on first widening, then loses them on the extra trip even without an erase. At width 80 the gap is 38 spaces. Flushing first makes the candidate repeat a shortened 49-byte upper body after the trip, while an already submitted upper CRLF stays covered. |

**Decision matrix.** Resolve the cursor's display row and wrap to the
current logical line. For that line, project surviving cells, tabs and
format characters in order. Keep actual received spaces, including trailing ones. Track the remaining
tab span in serialized columns and emit TAB only when it still represents
that span. Keep format characters attached to their logical positions.
When erasure and deletion leave the same surviving text and spans,
their log spelling agrees. Unused margins and erased trailing cells
still occupy screen positions. A retained width or height change
preserves the same body bytes and coverage. At a split, propagate each outstanding
pre-split edit to its surviving parts. Remove its effect on coverage
only if its own columns were restored before any part of that revision
was submitted. A post-split edit belongs to its part. Use body coverage
and ending coverage independently when emitting bytes.

Each column below starts a fresh run. U is the correctly spelled upper
body, B the independent B run and Z the pending tail. H is the remaining
upper body in the scroll examples. C and D are the two lower runs when
both remain due. The arrow separates the CRLF output from the next flush.
A further flush emits zero on every path.

| State at the time of submission | Direct flush | CRLF on the upper address → flush | CRLF on the lower address → flush |
| --- | --- | --- | --- |
| U, B and Z due. Use the B row's display address even if projection changes the number of occupied columns. | UBZ | UN → BZ | BN → UZ |
| All bodies flushed, upper and B endings still due. Geometry only. | 0 | N → 0 | N → 0 |
| U and its ending submitted, B and Z still due. Geometry only. | BZ | 0 → BZ | BN → Z |
| All bodies were flushed, then an edit changed only U. B still has its first ending. | U | UN → 0 | N → U |
| A pre-split edit on A survives two splits. B has retired. H, C and D remain due, each with an available ending. | HCD | HN → CD | CN → HD on C, DN → HC on D. |
| All relevant pre-split edits were restored. H was changed after the split, and the lower original body and ending are covered. | H | HN → 0 | 0 → H |
| Same restored state, but H is now in history and the upper address is an inserted blank. | H | N → H | 0 → H |
| One earlier edit on archived H is still outstanding at the split. The other edit was restored. The upper address is an independent blank and the lower D revision is due. | HD | N → HD | DN → H |

**Work per operation.** The three Review 144 benchmarks improve on
their original inputs. Each still has a related input with work
proportional to columns or unrelated retained rows. Public-ABI timing
runs used Release DLLs. Counts below come from separate instrumented
builds of the candidate. Retirement bytes, final flush bytes and an empty
second flush agreed across DLLs on the performance cases.

| ID | Operation and changed dimension | Evidence |
| --- | --- | --- |
| S1 · P2 | At width four leave n blank rows above margins n+1 to n+2. Put K on row n+3. Write X at (n+1,1) and send SD(2), 512 times. No split edit exists. | At n=12, 120 and 480 the candidate checks 6,144, 61,440 and 245,760 preceding rows at model.rs:5729. SU(2) and SD(1) each check zero. At n=480 medians are 6.072 ms on the previous DLL and 9.077 ms on the candidate. Each submits 512 Xs and then K on flush. |
| S2 · P2 | In the Review 144 S2 preparation, alternate a mismatch between the last two columns. Write B at w, A at w−1, B at w−1 and A at w on row 1, 128 times. | The candidate checks 5,120, 21,504 and 82,944 columns at widths 16, 80 and 320. At width 320 the median improves from 110.740 to 30.474 ms, but restoring the cached mismatch still restarts the full comparison at model.rs:1975. The original fixed-mismatch case uses 1,024 comparisons at every width. |
| S3 · P2 | In Review 144 S3 use heights 24→26→24 in place of 24→25→24. | With 100/500 history rows the final SU visits 111/511 rows and SD visits 116/516. At 45,000 rows they take 6.011/6.094 ms on the candidate, compared with 0.032/0.038 ms for the one-row growth control. Shrinking first to 23 or 22 also triggers the history scan. The saved history prefix at history.rs:846 covers a single tail pop. |

#### Review 146 — Addressed endings, retired edits and width changes

Windows x64 Release 26E6E848 passed the 121 public-ABI paths for Review
145, five additional checks of its narrow and edited cases, and the 24
original #271 paths. The comparison DLL is 4D302E0D. Reflow cases use
the Review 138 Q preparation. Coordinates are one-based. In the scroll
cases A through E stand for full-width runs. SP is ASCII space, M is
U+FEFF and N is CRLF.

| ID | Reproduction | Actual result and control |
| --- | --- | --- |
| T1 · P1, new | At w=5, n=2 write 界 at (1,2) and erase the first row with ECH(2) or EL(0) at (1,1). Visit widths 5, 2 and 5 at heights 28, 28 and 24. Submit the displayed B on row 2. | Candidate CRLF emits 界YN and leaves BBBBBZ on flush. The previous DLL and restoring directly to 5×24 select BBBBBN. The same wrong target reproduces at w=80, n=40. The correct upper spelling 界Y also matches DCH at the narrow width. DCH independently has the wrong lower target on both DLLs after the trip. Disabling the new whole-line erase shortcut at model.rs:8486 restores the lower ECH/EL target. |
| T2 · P1, new | Record ABCDE and N, write + at (2,2), insert one row at row 5, write * at (1,3), and insert one row at row 4. Restore A at (1,3) and write ! at (1,2). Archive A and B with SU(2), set margins 1–2, send SD(2) and reset margins. | C retires. H is the archived A!AA and B+BB at width four. Direct flush gives H instead of HDE. D at row 3 emits just N and E at row 5 emits zero. Both were due with their endings. Omitting just the temporary * and restoration, or using the previous DLL, retains D and E. At width 80, 160 bytes go missing. Two unit SDs reproduce the result. Skipping the archived-owner shortcut at model.rs:5746 recovers all paths in a diagnostic build. |
| T3 · P1, both | Record ABCD and N, change column 2 of A and C to +, insert one row at row 3, then one at row 5. Restore C at (4,2). Set margins 1–3, send SD(3) and reset margins. | The pending A revision is submitted at retirement along with B. Both DLLs then flush zero instead of CD. CRLF on C at row 4 emits N instead of CN, and on D at row 6 it emits zero instead of DN. Omitting the temporary C edit and restore retains both bodies. Confirmed with three unit shifts and at widths four and 80. Disabling the following-row restoration decision at model.rs:5772 recovers the bodies and both endings in a diagnostic build. |
| T4 · P1, both | Record ABCDE and N. Change (4,1) in D and (5,2) in E to +, insert a row at row 4, restore D at (5,1), then insert a row at row 6. Archive A with SU(1), set margins 2–3, send two SD(1) and reset margins. | E is still edited. Both DLLs drop C when it retires and A and B from the next flush. At width four the expected retirement is CCCC and expected direct flush is AAAABBBBDDDDE+EE. Actual retirement is empty and flush gives DDDDE+EE. Omitting just the temporary D edit and restore gives all expected paths, including both remaining endings. The loss totals 240 bytes at width 80. Disabling the following-row restoration decision at model.rs:5772 recovers both retirement and survivor coverage. |
| T5 · P2, both | In Review 145 T4, move the temporary edit and restoration from C to (2,2) on B. Keep the two inserted rows, independent H edit, margins and SD(1), SD(2). | Both DLLs retire x and the Z run followed by x. At width four direct flush emits A!AACCCC instead of A!AA. C and its original ending are already covered. Omitting the temporary B edit or using three unit shifts preserves that coverage on both DLLs. Also reproduced at width 80. |
| T6 · P2, both | In Review 145 T5, additionally change (2,1) on B to Z after the split, before archiving A. | The three unit scrolls retire the Y run and the locally edited Z-prefixed B run. Both DLLs reopen D and its ending. Direct flush gives HD, upper blank CRLF gives N then HD, and D CRLF gives DN then H. Omitting just the temporary A edit and its restoration gives H, N then H, and zero then H respectively. Verified at widths four and 80. |
| T7 · P2, new | At w=12, n=6 write SP at (2,5) and restore 12. Visit three columns and return to 12, then issue EL(0) at (1,11). | An upper body and ending that were already covered become pending. Direct flush prepends Q + 10 SP + Y to BZ, and upper CRLF repeats that body and N. Without the intervening trip, and on both previous-DLL routes, direct flush gives BZ and upper CRLF gives zero. At w=80, n=40, receive SP at (2,39), visit 20 after restoring 80, then erase from (1,79). This reopens Q + 78 SP + Y. Disabling propagation of the display-only cell flag at reflow.rs:832 restores all paths in a diagnostic build. |
| T8 · P2, partial repairs | After restoring width in Review 145 T9 (either ICH or DCH), add a 12→2→12 excursion. After T10 add 80→79→80. After T13 use 80→79→80 in place of 80→81→80. | T9 loses all four spaces after M. T10 gives Q + 42 SP instead of Q + 80 SP. T13 keeps only one of 38 spaces between ❤️ and 界. In each case prior full flush makes the candidate submit the shortened upper body again, while prior upper CRLF preserves its covered ending. The previous DLL had already shortened T9 and T10 at the first restoration. Both DLLs fail the narrower T13 trip. |
| T9 · P2, new | At w=12, n=4 write T at (3,1) and SP at (2,4). Visit five columns and return to four, issue ICH(1) on that final column at (2,4), then restore 12. | Direct flush and upper CRLF give three spaces between Q and TY instead of seven. The previous DLL, the candidate without the extra 4→5→4 trip, and DCH(1), ECH(1) and EL(0) at the same final cell give seven. The displayed rows and wraps agree. The w=5, n=2 case loses two of three spaces. Disabling the display-only blank exclusion at model.rs:1827 in a diagnostic build restores the seven-space result at width 12. |
| T10 · P2, new | At w=80, n=40 receive SP at (2,40), erase the whole first row from (1,1) with ECH(40) or EL(0), then restore 80. | Upper flush and CRLF use 40 SP + Y. DCH(40) on the candidate and all three operations on the previous DLL retain 80 SP + Y. All reach the same displayed cells. The w=12, n=6 variant gives six instead of 12 spaces. Disabling the whole-line erase shortcut at model.rs:8486 recovers the intended spelling. |
| T11 · P2, both | At w=80, n=40 write T at (3,1) and 界 at (2,1), restore 80 and flush. Erase (1,1) with ECH(1), visit width 81 and return. | Both DLLs change the edited upper body from 40 SP + 界T into 40 SP + 界 + 38 SP + T. Both keep B's body covered and its first ending due. Other examples from the same preparation use M at (2,1) and a received SP at (2,1) after flushing (41 trailing spaces become one on 80→40→80), or TAB at (2,1) and T at (1,41) after flushing (39 interior spaces become nine on 80→39→80). Each no-trip control keeps the original spelling. |

**Decision matrix.** Resolve the addressed display row and its soft
continuations before projecting Text. For each live logical line,
identify the surviving cells, format characters and TAB span in order.
Physical margin cells can determine which line the cursor addresses.
Serialize the resulting body using the original space and tab information.
Operations that leave the same surviving text and spans have the same
body on each submission path.

For a split, decide which earlier edits still affect each surviving
part, even when the owner is in history or several cuts share an end.
A restored temporary edit settles its own revision. It cannot settle
another outstanding edit inherited by the same part. For each retiring
span, emit its outstanding body once and consume only that span. An
edit entirely after the cut leaves an independently recorded neighbor
and its ending covered. Then use the target's body and ending coverage
to resolve CRLF. A resize alone changes none of those decisions.

Each cell starts a fresh run from the prepared state. U, B and Z are
the upper line, the displayed B run and its independent tail in the Q
examples. In the scroll rows H, D and J denote the surviving bodies
specified in that row. N means CRLF, 0 means no bytes and the arrow
separates a CRLF from the next flush. Every second flush is empty.

| State after editing or scrolling | Retirement on the indicated scrolls | Direct flush | CRLF on the upper address → flush | CRLF on the lower address → flush |
| --- | --- | --- | --- | --- |
| U, B and Z pending. A width change retains the live addresses and the spelling of U. | 0 | UBZ | UN → BZ | BN → UZ |
| All bodies flushed, upper and B endings still due. Only geometry changes. | 0 | 0 | N → 0 | N → 0 |
| U and its original ending covered. A resize or erasure that leaves that revision intact preserves both. B and Z are pending. | 0 | BZ | 0 → BZ | BN → Z |
| After a full flush a real edit affects only U. Its revised bytes and the first B ending are due. | 0 | U | UN → 0 | N → U |
| A and B are in history (together H) with an outstanding edit from before the splits. C retires and D and E survive. Upper address is a blank. | C | HDE | N → HDE | DN → HE on D, EN → HD on E |
| Outstanding A actually retires with B. C and D still carry the inherited revision. Upper address is a blank. | edited A, then B | CD | N → CD | CN → D on C, DN → C on D |
| Outstanding edit on E survives as J. H is AB, C retires and D survives. Upper address still reaches H. | C | HDJ | HN → DJ | DN → HJ on D, JN → HD on J |
| Temporary pre-split edit restored before any part was submitted. H is the later edit on A. The lower C or D and its ending remain covered. | only the independently edited rows that retire | H | HN → 0 if H is on screen, N → H if the address is an independent blank and H is in history | 0 → H |

**Work per operation.** The original S1–S3 examples from Review 145
improve. All measurements below compare Windows Release public-ABI
operations. Visit counts come from a separately instrumented candidate.
Both DLLs produced identical retirement and flush bytes on these cases.

| ID | Adjacent condition and affected decision | Measurement |
| --- | --- | --- |
| S1 · P2 | In Review 145 S1 flush the unrelated K before the 512 repetitions. A recorded neighbor alone does not establish a split edit owner. | With 12, 120 and 480 preceding blank rows the candidate visits 7,168, 62,464 and 246,784 rows at model.rs:5736. With K still pending it visits zero. At 480 rows the candidate takes 6.929 ms with K flushed and 4.857 ms with K pending. |
| S2 · P2 | Rotate the outstanding mismatch among the last three columns in Review 145 S2. Work should follow the edited columns even as their identities change. | At widths 16, 80 and 320 the candidate makes 7,680, 32,256 and 124,416 comparisons at model.rs:1979. With two columns it makes 1,792 at each width. At 320 columns and 128 cycles the three-column median is 43.615 ms on the previous DLL and 46.845 ms on the candidate. |
| S3 · P2 | After IL visit heights 24→23→25→24, crossing the starting boundary on the return. Restore margins and perform the final scroll. | With histories of 100/500 rows the final SU visits 111/511 rows and SD 116/516. At 45,000 rows the candidate takes 7.555/7.359 ms. For 24→23→24 the same candidate visits 9/14 rows and takes 0.033/0.040 ms. See the saved boundary restoration at history.rs:872. |

#### Review 147 — Coverage after a later edit or an empty scroll

On Windows x64, Release BFA912D5 passes the 142 supplied public-ABI
paths for Review 146 and the 24 original #271 paths. The comparison
DLL is 26E6E848. For reflow cases use the Q preparation from Review
138. Coordinates are one-based. In the scroll cases A through D denote
full-width runs. SP is an ASCII space, M is U+FEFF and N is CRLF.

| ID | Preparation | Result and control |
| --- | --- | --- |
| T1 · P1, new | Record ABC and N, change (1,2) to +, insert a row at row 2, then restore (1,2) to A. Write V at (3,1) on B. Set margins 2–3, issue SD(1), then reset the margins. | Immediately before the scroll both DLLs flush the revised B run and C, or submit both together with N on C. Both retire only the revised B. The candidate then flushes zero instead of C. CRLF on C at row 4 also emits zero instead of CN. The old DLL, the candidate without the temporary A edit and restoration, and disabling the restored-coverage lookup at model.rs:5743 all keep C due. Widths four and 80 reproduce the loss. Moving the temporary edit to B column 2 causes the same loss on both DLLs. |
| T2 · P1, new at width eight | At w=8, n=3 receive TAB then M at (2,1), overwrite (2,1) with SP, restore eight and flush. The upper body submitted is Q + 4 SP + M + Y. Visit seven columns, restore eight and issue ECH(1) at (1,5). | The edit changes the upper body to Q + 3 SP + M + Y. The candidate returns zero on direct flush and only N on upper CRLF. Without the intervening width trip both DLLs submit the revised body. The old DLL does so after the trip as well. With no prior flush the candidate spells the edited body correctly on both routes. Disabling the stable-projection tail exclusion at reflow.rs:841 in a diagnostic build recovers all three paths at width eight. At w=80, n=40, visiting 79 and erasing (1,42) also loses the revised body (Q + 46 SP + M + Y), on both DLLs. |
| T3 · P1, both | At w=80, n=40 write T followed by 界 starting at (1,40). Issue DCH(1) at (1,1) or ICH(1) at (1,40). Restore 80×24 and send CRLF to row 3, which displays B. | Both DLLs submit ZN instead of BN and leave the B run pending. Direct flush still gives UBZ. The upper CRLF gives UN then BZ. Without the cell shift, the displayed B address selects B. Reproduces at w=6, n=3 as well. |
| T4 · P1, both | At w=12, n=4 receive TAB at (2,1), write 界T at (2,4) and issue EL(2) at (1,1). Visit widths 12, 4 and 12 at heights 28, 28 and 24. | The final display agrees with direct restoration to 12×24, including B on row 2. After the trip CRLF there emits the upper body (3 SP + 界TY) and N, followed by BZ on flush. With direct restoration it emits BN, followed by UZ. Both DLLs give the same result in each case. |
| T5 · P2, both | Record ABCD and N. Change (1,1) to +, insert a row at row 3, restore A, then insert a row at row 5. Write ! at (1,3) and overwrite the whole B run on row 2 with Y. In margins 2–3 issue SD(2) and reset margins. | The Y run retires. The covered C body becomes pending again. At width four direct flush gives AA!ACCCC instead of AA!A. C has a new, unsubmitted split ending. CRLF there gives CCCCN instead of N. The original D ending stays covered. Two single scrolls reproduce this at widths four and 80. Omitting the temporary A edit, or replacing just one B cell, preserves C's coverage. |
| T6 · P2, partial repair | In Review 146 T5, after SD(1), SD(2), issue one more SD(1) inside the now-empty margins 2–4 before resetting them. | The extra scroll emits no bytes, but the next flush duplicates C, and CRLF on row 5 resubmits C and its original ending. At width 80 this CRLF emits 82 bytes instead of zero. The candidate without the extra scroll, or with SU(1) in its place, gives H = A!AA at width four and keeps C covered. The previous DLL already reopens C without the extra SD. |
| T7 · P2, new | At w=12, n=4 write T at (3,1) and M at (2,1). Restore 12, visit four and return to 12, then flush. Erase the final cell at (1,12) with ECH(1) and visit four columns before returning to 12 once more. | The erase leaves the pending spelling unchanged on a fresh unsubmitted control. Immediately after the erase a second flush is empty. The candidate then resubmits Q + M + TY solely on the last width trip. The old DLL and omitting either the erase or the last trip keep the body covered. If upper CRLF had submitted the ending as well, it stays covered. Disabling the same exclusion at reflow.rs:841 recovers the empty second flush. |
| T8 · P2, new | At w=80, n=40 write 界 at (2,1) and restore 80. Visit 79 columns and return to 80, then receive M at (1,80). | The candidate omits all 37 spaces between 界 and M. Without the trip, and on both old-DLL routes, the upper line is Q + 39 SP + 界 + 37 SP + M + Y. The B run and Z remain independent. At w=12, n=4 the same test loses five spaces. Disabling the same exclusion at reflow.rs:841 retains the 37-space gap in the width-80 diagnostic. |
| T9 · P2, new | At w=80, n=40 write 界 at (2,1), restore 80 and flush. Visit 81 and return to 80, then erase row 1 with EL(2). | The candidate writes 42 SP + Y instead of Y. Both old-DLL routes and the no-trip candidate write Y. Visiting 79, using ❤️ in place of 界, and erasing from (1,1) with EL(0) or ECH(80) also reproduce it. Disabling the stable-projection tail exclusion at reflow.rs:841 restores the expected output. |
| T10 · P2, new | At w=80, n=40 receive T at (2,40) and M at (1,40). Before restoring 80, erase row 1 from (1,1) with EL(0) or ECH(40). | The upper body is 79 SP + TY, instead of 39 SP + TY. The previous DLL and the candidate with an additional 40→2→40 trip before the erase give the shorter spelling. At w=12, n=6 the difference is 11 versus five spaces. Restoring the former whole-line erase condition at model.rs:8509 recovers the expected spelling. |

**Decision matrix.** First resolve the cursor to a live logical line,
including its physical wrap columns. Preserve the origin of cells,
tabs, format characters and interior spaces so that a later edit can
be evaluated against the last submitted spelling. The decisive question
after a resize and an edit is whether that edit changes the body of the
addressed line. A previously flushed body can become due again. An
unchanged body keeps its coverage even if the geometry changed twice.

When scrolling cuts a line, keep the revision of the line as it stood
immediately before this cut. An earlier edit restored on a different
line does not settle a later edit on the line being cut. Submit only the
pending retiring span. Keep the remaining spans due independently. If
the entire line was covered, a cut can create a new ending on one
fragment while another fragment keeps its already recorded ending.
An extra scroll that displaces only blank rows submits no body and
preserves the independent survivor.

Each result column starts a fresh run. U denotes the correctly spelled
upper body, B the separate B run, Z the pending tail and H the pending
upper A fragment. R is the edited B run in T1. N is CRLF. The arrow
separates CRLF from the next flush, and a further flush is empty.

| State and condition | Retirement on this scroll | Direct flush | Upper CRLF → flush | Lower CRLF → flush |
| --- | --- | --- | --- | --- |
| U, B and Z pending. Display address selects B, including when projected cells or wide margins use a different number of columns. | 0 | UBZ | UN → BZ | BN → UZ |
| All bodies flushed, both endings due. Geometry or an erase of unused cells leaves the body identical. | 0 | 0 | N → 0 | N → 0 |
| All bodies flushed, both endings due. An edit changes only U, including the removal of a single received space. | 0 | U | UN → 0 | N → U |
| Upper body and its ending already submitted. A no-op erase and resize leave them covered. B and Z remain pending. | 0 | BZ | 0 → BZ | BN → Z |
| After the earlier temporary edit was undone, a new edit revised the joined BC line. R retires and C survives. A has an unsubmitted split ending. | R | C | N → C on A | CN → 0 on C |
| C body covered but its split ending unsubmitted, D body and original ending covered. H is due. | only the independently changed Y run | H | HN → 0 | N → H on C, 0 → H on D |
| The lower C body and original ending were already submitted. One further scroll inside the empty region leaves H due. | 0 | H | HN → 0 | 0 → H on C |

**Work per operation.** The original Review 146 performance cases
improve. Related operations still scale with the unaffected prefix,
the distance between edited columns or the size of retained history.
Visit counts below are from a separately instrumented candidate.
Byte-output and timing comparisons use Release DLLs.

| ID | Preparation | Result |
| --- | --- | --- |
| S1 · P2 | Offset the four-column Review 146 T5 preparation by n blank rows. In the shifted 2–4 margins, write X on relative row 3 and issue SD(2), 64 times. | 12, 120 and 480 blank rows give 1,344, 8,256 and 31,296 row visits. The restored-coverage lookup at model.rs:5891 includes the unrelated prefix. A 512-repetition Release control produced identical retirement and flush bytes on both DLLs. |
| S2 · P2 | In Review 146 S2 rotate a single outstanding mismatch among three columns spread across the row, keeping the number of edited columns fixed. | At widths 16, 80 and 320, 128 cycles cost 6,656, 27,136 and 103,936 comparisons. Three adjacent columns cost 2,816 at each width. At width 320 the spread-column Release median changed from 17.313 to 28.565 ms. See the expanding search at model.rs:1984. |
| S3 · P2, both | In the SU–IL–SU preparation grow height 24→26, erase the newly visible first row with EL(2), then visit 25 and return to 24. Restore margins and issue the last SU. | With 100/500 history rows that SU visits 605/3,005 rows. Omitting the erase or rewriting the same PPPP gives nine at both sizes. At 45,000 rows one Release run took 20.35/26.32 ms (previous/candidate) with the erase and 0.013/0.025 ms without it. The final SU emits XBBB in all cases. The measured height-only return stays bounded. |

#### Review 148 — Surviving revisions and the origin of erased spaces

Windows x64 Release 037326E5 passes all 100 public-ABI paths supplied
for Review 147 and the 24 original #271 paths. The comparison DLL is
BFA912D5. The following cases use independent runs for direct flush
and for each addressed CRLF. Coordinates are one-based. In the scroll
cases A, B, C and D stand for full-width runs. The explicit byte strings
in those cases use width four. Both four and 80 columns were checked.
In the reflow cases use the Review 138 Q preparation. M denotes U+FEFF,
SP one ASCII space, and N a received CRLF.

| ID | Preparation | Observed output and controls |
| --- | --- | --- |
| T1 · P1, new | Record ABCD and N. Change (2,2) to +, insert one row at row 4 and restore (2,2) to B. Write W at (1,1). In margins 1–2 scroll down two rows and reset the margins. | Both DLLs retire WAAABBBB. Before the scroll both include C in the pending revision. Afterwards the candidate drops CCCC on direct flush and emits only N on row 3. The previous DLL flushes CCCC or emits CCCCN at row 3. Omitting the temporary edit or using two single scrolls on the candidate preserves C. The single scrolls retire B before the edited A. In a second example, change (3,2) to + on ABCD, insert rows at 2 and 5, restore C at (4,2), replace the whole B row at row 3 with X, and issue SD(1) in margins 2–3. The new DLL alone drops C. Restoring the previous endpoint lookup in restored_split_coverage recovers both cases. |
| T2 · P1, partial repair | In Review 147 T1, restore the temporary A edit and replace **all** of B with V before SD(1), in margins 2–3. | Both DLLs retire VVVV. Both then flush zero or give zero on C at row 4. CCCC and its ending are due. Changing one fewer cell now passes. Omitting the temporary edit passes on both DLLs. Including the full-width replacement in the live-edit check at model.rs:5743 recovers the expected result in a diagnostic build. |
| T3 · P1, partial repair | At w=80, n=40, receive TAB then M at (2,1), overwrite (2,1) with one SP, restore 80 and flush. Visit 79 columns, restore 80, and erase columns 42 and 43 on row 1 before the next submission. | The first upper spelling has 47 spaces between Q and M. With ECH(2) the candidate correctly writes Q + 45 SP + M + Y. Two ECH(1)s left to right give 46 spaces. Right to left the candidate drops the revision entirely, including on direct flush. The previous DLL loses the revision on all three routes after the trip. Omitting the trip, or performing these erases before the first flush, preserves 45 spaces in either order. See the requirement for a fully submitted row and a wholly contained tab interval at model.rs:8551. |
| T4 · P2, partial repair | In Review 147 T6, write P at (2,1) immediately before the last SD(1). Only a blank retires. P moves to row 3 within the margins. | Both DLLs emit zero at that scroll, then flush A!AAPCCCC instead of A!AAP. On the unchanged C at row 5 both emit CCCCN instead of zero. At width 80 this duplicates 82 bytes. Omitting the scroll or the temporary edit gives the expected output. Removing the whole-region emptiness test at model.rs:5774 in a diagnostic build preserves the covered C. |
| T5 · P2, new | At w=80, n=40, receive a TAB at (2,1) and overwrite its first column with one received SP. Restore 80, then visit 81 and restore 80 again. | The candidate flushes Q + 79 SP + Y for the upper body instead of Q + 47 SP + Y. Upper CRLF shows the same 32 excess spaces. Both old routes and the candidate without the last trip keep 47. The final display and wrap flags agree. If all bodies were flushed, a further TAB at (1,1) followed by the trip causes the candidate to replay that upper body. The same TAB without the trip leaves it covered. See reflow.rs:841. |
| T6 · P2, partial repair | At w=80, n=40, write 界 at (2,40) and flush at width 40. Visit width 39 and return to 40, erase from the start of row 2 through column 39 with EL(1), then restore 80. | The flushed upper body was Q + 78 SP + 界. A pending control gives exactly that spelling after the erase with or without the trip. The already flushed candidate nevertheless issues Q + 39 SP + 界 on the trip route. Without the trip it correctly stays covered. The previous DLL replays the shorter body on both routes. At w=8, n=4 the figures are six and three spaces. |
| T7 · P2, both | At w=80, n=40, receive TAB then M at (2,1), restore 80 and flush. Erase columns 42 through 49 on row 1, including M. | Both DLLs emit Q + 40 SP + Y after a single ECH(8), or when erasing the columns individually from right to left. The pending control gives Q + one SP + Y for all three orders, and the flushed control gives that spelling when erased from left to right. At width eight, n=3, ECH(2) at (1,5) gives three spaces instead of one. B and Z remain covered. |
| T8 · P2, new | At w=12, n=4, write 界 at (2,1) and receive TAB then M at (3,3). Restore 12 and flush. Visit 13, restore 12, then erase from the start of row 1 through column 11 with EL(1). | The candidate writes M + Y. Both old routes, the candidate without the trip and the unsubmitted control preserve 11 SP before M + Y. Reverting just the row-wide tab exemption at reflow.rs:841 restores the 11 spaces and also fixes T5 in the diagnostic build. |
| T9 · P2, partial repair | At w=80, n=40, cover the first three columns of row 2 with three received spaces. Write M at (1,2). Erase all of row 1 with EL(2) and restore 80. On the comparison route, visit 79 then return to 40 immediately before EL. | The candidate's direct route yields three SP + Y. The trip route and both old routes yield 43 SP + Y. Replacing the three received spaces with SP + TT gives SP + TTY directly and 41 SP + TTY after the trip. With all bodies flushed beforehand the same difference recurs. The recommended expectation applies Review 147 T10 to these known origins: omit the cleared row's 40 columns and keep every received position on row 2. The byte difference violates the width-round-trip rule independently of this recommendation. Reverting the erased-mark condition at model.rs:8565 also makes the direct route emit the extra columns. |

In T3, repeatedly erasing **the same** column also exposes the issue.
After the trip, one ECH(1) at (1,42) gives the required 46 spaces.
Sending it twice before submission gives 47, although the second erase
hits the same blank. The unsubmitted and no-trip controls keep 46. In
T6 the new early return at model.rs:8476 covers the direct path.
Disabling it makes that path duplicate the shorter body as well.

**Decision matrix.** First identify the logical line that owned the edit
and the body revisions and endings that were pending immediately before
the cut. Submit the retiring subset. Determine the state of each survivor
from its own version and ending. Replacing the last cell of a physical
row does not create a separate logical revision for its continuation.
Only the rows actually retired can lose their independent pending bytes.

For reflow and erasure, determine the surviving received characters,
tab spans, anchored interior spaces and format marks before comparing
with the submitted body. The union of erased columns determines the
result of adjacent erases with no intervening submission. This also
applies when a range straddles a tab endpoint or removes its mark.
Moving rows and columns without retiring content preserves byte coverage.

Each output column below starts a fresh run. U is the upper body with
its surviving spaces and marks, B the lower B run and Z the pending
tail. H is the edited A fragment in T4. The arrow separates a received
CRLF from the following flush. A further flush is empty in each case.

| Condition | Retirement | Direct flush | CRLF on the named line → flush | CRLF on an independent line → flush |
| --- | --- | --- | --- | --- |
| The latest edit revised the joined line before the cut. Its C fragment survives and a new ending is due (T1). | Retiring edited spans once | C | C gives CN → 0 | D with its old ending gives 0 → C |
| The latest edit replaced the whole retiring physical row. The surviving C body and ending are due (T2). | V run | C | C gives CN → 0 | A with its new ending gives N → C |
| A blank retires, P moves within the region, and C retains its submitted version and ending (T4). | 0 | HP | C gives 0 → HP | P gives PN → H |
| U, B and Z are pending. Reflow retains their contents, or an erase leaves U with an anchored continuation (T5, T9). | 0 | UBZ | U gives UN → BZ | B gives BN → UZ |
| All bodies were flushed. An erase changes U's surviving spelling (T3, T7, T8, T9). | 0 | U | U gives UN → 0 | B gives N → U |
| All bodies were flushed. Reflow or the subsequent operation leaves the spelling unchanged, with both endings still due (T5, T6). | 0 | 0 | U gives N → 0 | B gives N → 0 |

**Work per operation.** The original Review 147 performance workloads
improved. The following variants still perform work proportional to
unrelated screen rows, columns between edits, or retained history.
Counts use an instrumented copy of the candidate. Timings use the
unmodified Windows x64 Release DLLs.

| ID | Workload | Result |
| --- | --- | --- |
| S1 · P2 | In the four-column Review 147 T5 session, retain an unrelated last screen row by writing R there. Run the two single SD operations with heights 24, 120 and 500. | The endpoint lookup at model.rs:5935 inspects 44, 236 and 996 later rows across the paired models. SD(2) inspects two at each height. The extra scanning takes place below the affected margins. |
| S2 · P2 | Rotate a single mismatch between three widely separated positions for 128 cycles, replacing 界 with 語 and restoring it. Both glyphs use two cells. | The candidate makes 4,096, 14,336 and 52,736 column comparisons at widths 16, 80 and 320. Keeping the three positions adjacent gives 2,816 at every width. At width 320 the candidate Release medians were 8.42 ms adjacent and 15.28 ms apart. The one-cell witness update at model.rs:2010 excludes these two-cell writes. The submitted body is correct and the second flush is empty. |
| S3 · P2, both | Use DL–IL–SD in the previous height test. Expand from 24 to 26 rows, clear the returned first row with EL(2), then return through heights 25 and 24 and issue SD in margins 1–3. | The last SD visits 506 or 2,506 history rows at histories of 100 or 500. Omitting EL or rewriting PPPP gives 14 visits at both sizes. At 45,000 rows the previous and candidate Release medians are 23.15 and 21.39 ms after EL, versus about 0.025 ms without it. Both DLLs retire ZZZZ and agree on the following flushes. |

The Release Rust test binary passed all 581 tests. The Core suite and
the App native UTF-8 baseline also passed. The 14 build inputs and three
bundled DLL copies matched the candidate manifest. Existing Release build
logs report zero warnings and errors for App, Core.Tests and App.Tests.
Running the 100 previous acceptance paths with each operation limited to
its public preflight estimate succeeded for 1,704 feeds and 456 resizes.

#### Review 149 — Surviving revisions, erased intervals and tab spacing

The Windows x64 Release DLL BD662FB5 passes the 108 public-ABI paths for
Review 148 and all 24 paths for the original #271 acceptance matrix. The
comparison DLL is 037326E5. Each output column below starts a fresh
session. Coordinates are one-based. In the scrolling cases each capital
denotes one full physical row of that letter unless specified otherwise.
The reflow cases use the Review 138 Q preparation at width w, narrowed
to n before the specified input. M is U+FEFF, SP is one received or
serialized ASCII space, and N is a received CRLF.

| ID | Reproduction | Expected and observed |
| --- | --- | --- |
| T1 · P1, new | At width 4 or 80, record ABCDE and N. Temporarily change (5,2) to +, insert a row at 2, restore E at (6,2), insert another row at 6 and replace row 3 with V across the full width. Scroll down twice with two separate SD(1) operations in margins 1–4, then reset the margins. | Both DLLs retire C, then V. D at row 5 is still due. The candidate flushes zero, and CRLF on D gives just N. The previous DLL flushes D or gives DN. Omitting the temporary edit also preserves D on the candidate. CRLF on row 7 gives zero on both, but only the previous DLL emits D on the subsequent flush. |
| T2 · P2, partial | Use Review 148 T4 at width 4 or 80. Immediately before setting the margins, expand by one column and restore the width. Continue the original scroll sequence, including P in the region. | With no trip, the candidate flushes the edited A fragment and P. With the trip it also repeats the whole C run. CRLF on C gives CN instead of zero. Both routes retain the same display and retire the same bytes. The previous DLL duplicates C on the trip as well. |
| T3 · P2, new on the submitted round-trip path | At w=80, n=40, receive TAB then M at (2,1) and overwrite (2,1) with one SP. Restore 80, flush, visit 79 and restore 80. Erase the whole first physical row. | ECH(80), EL(2), or 80 single ECH operations from right to left leave just Y due. From left to right the candidate prepends 41 spaces to Y. The previous DLL gives Y on all four routes. At w=8, n=3, the candidate adds four spaces. Each addressed CRLF shows the same difference. |
| T4 · P2, new | In the same w=80, n=40 setup, replace the first tab column with T, restore 80 and flush. Visit width 79 and return. Erase (1,42), then write one SP there before any submission. | The covered upper body is Q + 39 SP + T + 7 SP + M + Y. The erase alone correctly leaves six spaces after T. Restoring the seventh replays the entire original upper body. The previous DLL and a direct SP rewrite on the candidate keep it covered. At w=8, n=3 the same case occurs at column 5. |
| T5 · P2, partial | In Review 148 T6, place 界 at (2,40), flush, visit 39 and return to 40. Extend EL(1) on row 2 from column 39 to 40, then restore 80. | On both DLLs the extra column causes Q + 39 SP + 界 to be recorded again. Without the trip all bodies stay covered. The still-pending control preserves the original Q + 78 SP + 界 in both geometries. At w=8, n=4 the respective counts are three and six spaces. The submitted-blank check at model.rs:8486 compares the requested end with display_wrap_columns. |
| T6 · P2, partial, with new width dependence | At w=80, n=40 put 界 at (2,1), return to (2,1) and send TAB then M. Restore 80. Optionally visit 79 or 81 and return. Clear columns 1–79 of row 1 with EL(1) and column 80 with ECH(1), in either order. | Single EL(2) and ECH(80) leave just Y on both versions. With the two erases the pending candidate prepends 74, zero or 42 spaces for no trip, 79 or 81 respectively. The previous DLL prepends 80 for all three. Starting with a flush also exposes the no-trip failure. All three routes erase the entire physical row without an intervening submission. |
| T7 · P2, both versions | At w=80, n=40, write 界 at (1,40) so it wraps to row 2. Optionally visit 79 and return to 40. Clear the first row with EL(2) and restore 80. | Both DLLs give 界Y without the trip and prepend the cleared row's 39 spaces with the trip. This recurs for a pending body and after a prior flush. At w=8, n=4 there are three excess spaces. B is on row 2 after restoration. |
| T8 · P2, new | At w=80, n=40 write T at (2,1), readdress (2,1) and send TAB. Restore 80, visit 79 and restore 80 again. Write T at (1,80). | The previous DLL on both routes and the candidate without the trip give Q + 39 SP + T + 38 SP + TY. The candidate trip leaves seven of those 38 spaces. Receiving one SP instead of the rightmost T leaves eight of the expected 39 spaces. Both pending and previously flushed bodies reproduce the loss. |

A further boundary case for T3 uses T in the first tab column and
erases columns 43–49, including M. With the 79-column trip and the
upper body still pending, a counted erase or ascending single erases
leave one SP between T and Y. Descending single erases leave seven.
If the body is flushed before the trip, all three orders leave one.
The physically surviving tab slot at column 42 supplies that space.

The same order dependence exists on both versions without a format mark.
At w=8, n=3 receive TAB followed by T at (2,1), overwrite (2,1) with
one SP and restore 8. Erasing columns 2–5 of row 1 before submission
leaves four spaces between Q and T in ascending order, and zero in
descending order. Both routes leave the same visible cells.

T7 also reproduces with a TAB at (2,1) and U+200E at (1,40) in place
of the wide glyph. The matching no-trip reference gives nine spaces
before Y. The trip gives 40 spaces and a TAB before Y on pending direct
flush, or 48 spaces before Y if there was a flush before the trip.
Compare each route with its own reference at the same file column.

Diagnostic builds and row-state traces narrow the affected decisions.
For T1, omitting
INSERTED_LAYOUT_GAP from the traversal at model.rs:5932 restores D on
all three submission routes. For T2, after reflow the restored B edit
and C have different logical IDs, and the outgoing blank now satisfies
recording_continues, bypassing the branch at model.rs:5779. For T4,
omitting mark_shortened_submission at model.rs:8595 restores coverage
after the SP rewrite while the erase alone still submits the shortened
body. That change alone leaves T3's erase-order failure. Widening the
blank-wrap endpoint check at model.rs:8486 recovers T5. For T6, changing
individual display-only or tab-slot rules alters the excess spaces but
still leaves a difference between split and counted erases. For T7,
including the wrap before a wide glyph in the projected-padding check
at model.rs:8596 recovers 界Y on all three routes. Reverting
only the per-column tab test at reflow.rs:846 restores the 38 spaces in
T8.

**Decision matrix.** Resolve which logical revision owns each surviving
span at the cut. Track its body and its genuine ending separately.
For cell edits, apply the union of erased cells up to the next
submission, preserve the surviving characters, marks and tab slots,
then compare the resulting spelling with the covered revision. A
width round trip that retires nothing preserves these inputs. For a
tracked TAB, compare routes at the same file column.

U is the resulting upper body, B an independent lower body and Z a
pending tail. H is the edited A fragment in T2. Each arrow separates a
received CRLF from the following flush. A further flush gives zero.

| Condition | Direct flush | CRLF on the indicated line → flush | CRLF on an independent line → flush |
| --- | --- | --- | --- |
| D survives the retirement of C then V. Its body and ending are due (T1). | D | D gives DN → 0 | Finalized E gives 0 → D |
| C keeps its recorded body and ending. H and P are pending (T2). | HP | C gives 0 → HP | P gives PN → H |
| A changed upper body and B and Z are all pending (T3, T6–T8). | UBZ | U gives UN → BZ | B gives BN → UZ |
| All bodies were flushed. The edit gives a genuinely different U (T3, T6–T8). | U | U gives UN → 0 | B gives N → U |
| All bodies were flushed. An erase changes no eligible text, or an unsubmitted edit is completely undone (T4, T5). Both endings are still due. | 0 | U gives N → 0 | B gives N → 0 |

**Work per operation.** Across the sizes in Review 148, the original
workloads now take 34 row visits for S1, 3,456 column comparisons for
S2 and 17 history visits for S3 at each size. Three nearby workloads
still scale with unrelated screen rows, columns or retained history.

| ID | Comparison | Candidate result |
| --- | --- | --- |
| S1 · P2 | In Review 148 S1, insert height minus 12 rows at row 7 before the two single scrolls. Run the same insertion at row 8 as a control. | At screen heights 24, 120 and 500, the row-7 case takes 106, 682 and 2,962 row visits. The control takes 34 at every height. Retirement and both flushes agree on both DLLs. The gap traversal at model.rs:5932 and endpoint checks at model.rs:5944–5945 cross the unrelated inserted rows. |
| S2 · P2 | Rotate a mismatch between three groups of ABC. Erase three columns with ECH(3) and restore the previous ABC. Compare adjacent and widely separated groups over 128 cycles. | At widths 18, 78 and 318 this takes 11,776, 31,104 and 107,904 comparisons for separated groups, against 9,216 for adjacent groups at every width. A width-two glyph overwriting the first cell of A界 also touches three columns and shows the same scaling. The touched-range shortcut at model.rs:2012 handles at most two columns. Both public DLLs give the expected recorded bytes. |
| S3 · P2 | In Review 148 S3, after growing to 26 rows, visit width 5 and return to 4 before clearing row 1. Shrink through heights 25 and 24 and issue SD(1) in margins 1–3. | The final scroll takes 119 and 519 history visits with 100 and 500 retained rows. The no-trip control takes 17 for both. Omitting the erase still gives 116 and 516 after the width trip, against 14 in either no-trip control. Both release DLLs retire ZZZZ. The next flush agrees byte-for-byte between them and with each matching no-trip control. |

In S3, prepare_recording_split at model.rs:6079 calls open_recording_line.
On a cache miss, finish_open_recording_line scans from the start of the
retained line at history.rs:707. With 10,000 history rows and the erase,
the final SD on the candidate took 0.021 ms without the width trip and
1.41 ms with it (medians of three). The standards review identified no
documented rule violation. The two loops at model.rs:8571 and 8586
perform the same operation of marking blank cells display-only over
different ranges, a candidate for sharing.

The candidate passed all 587 Rust Release tests, the Core suite and the
App native UTF-8 baseline. The 14 build inputs, native DLL and three
bundled copies matched the manifest. Existing build logs for App,
Core.Tests and App.Tests report zero warnings and errors. Limiting each
operation to its public preflight estimate succeeded for 2,322 feed and
600 resize projection calls across the 108 previous acceptance paths.

#### Review 150 — Revision ownership and spacing after erasure

The Windows x64 Release DLL 3BF7B64A passed all 156 public-ABI paths
for Review 149 and all 24 paths for the original #271 acceptance matrix.
The comparison DLL was BD662FB5. The following neighboring cases compare
the bytes returned at each operation on fresh terminals. Coordinates are
one-based. SP is an ASCII space, M is U+FEFF and N is a received CRLF.
In the scroll cases, a capital other than P denotes a full row of that
letter unless a length is given. In T3–T8 use the Review 138 Q preparation
at width 80 narrowed to 40, except where another width is specified.
B is the independent run of B characters and Z is the pending tail.

| ID | Reproduction | Expected and observed |
| --- | --- | --- |
| T1 · P1, partial | Repeat Review 149 T1. Replace only the first character of row 3 with V. Scroll down twice with SD(1) in margins 1–4. | At width 4 both DLLs retire CCCC then VBBB. DDDD remains due at row 5, but direct flush returns zero. CRLF on D gives N alone. CRLF on finalized E gives zero followed by an empty flush. A partial replacement of width minus one also fails at widths 4 and 80. Omitting the temporary edit to E preserves D. The candidate passes the original full-row replacement. |
| T2 · P2, partial | In Review 149 T2 write P on row 3 and use SD(2) for the final scroll so P also retires. Compare with and without the preceding width-plus-one round trip. | Both runs retire x, ZZZZx and P at width 4. H = A!AA is due, and C on row 5 retains its submitted body and ending. With the trip both DLLs flush HCCCC. CRLF on C gives CCCCN then H. CRLF on H gives HN then CCCC. The no-trip outputs are H, zero then H, and HN then zero. At width 80 the full C row repeats. Adding a joined D after C repeats both runs. |
| T3 · P2, new and remaining erase-order failures | Receive TAB followed by T at (2,1), overwrite its first tab column with one received SP and restore 80. Erase columns 42–48 of row 1 once or twice before submission. Separately, extend the range through 49 and compare a counted erase with columns 42 and 43–49 erased separately. | One erase gives 47 spaces between Q and TY, two give 40. The previous DLL gives 40 in both cases. Through column 49 the counted result is Q + 40 SP + Y. Splitting left to right produces 79 spaces on the candidate and 40 on the previous version. Reversing the split gives 79 on both. Direct flush, upper CRLF and lower CRLF followed by flush expose the same body differences. |
| T4 · P2, remaining restoration case | At width 8 narrowed to 3, send TAB at (2,1), overwrite (2,1) with SP, restore 8 and flush. Overwrite columns 4–5 of row 1 with two explicit spaces. Compare with ECH(2) at column 4 followed by the same overwrite, without any intervening submission. | The covered upper spelling is Q + 4 SP + Y. Both DLLs keep it covered on the direct overwrite. Both submit Q + 7 SP + Y after the erase and overwrite. The first CRLF on the upper line should give N alone on both routes. |
| T5 · P2, new without a mark, remaining with a mark | Write T at (2,1), return to that cell, receive TAB and restore 80. Visit 81 and return to 80 before any further input. In the marked variant, receive TAB and M, restore 80, visit 79 and return, then write T at (1,80). | Without M, the candidate adds 32 spaces between the tab span and Y on a pending direct flush. The no-trip reference and the previous DLL give Q + 39 SP + T + 7 SP + Y. The candidate gives 39 spaces after T. With M and the rightmost T, both DLLs drop the 31 spaces between M and the new T. The no-trip upper body is Q + 39 SP + T + 7 SP + M + 31 SP + TY. |
| T6 · P2, new | At width 40 receive TAB at (2,1) and U+200E at (1,40). Erase row 1 before restoring 80. Compare ECH(40) with ECH(39) at column 1 and ECH(1) at column 40, in either order. | The counted erase gives 9 SP + Y. The candidate emits TAB + Y for the split while pending. After a prior flush, the split gives 8 SP + Y on direct flush or upper CRLF, and TAB + Y if the lower CRLF comes first. The previous DLL passes all three no-trip comparisons. Visiting 79 and returning to 40 before the erase also gives the expected result on the candidate. |
| T7 · P2, remaining | Put 界 at (2,39) and erase its continuation cell at (2,40) with ECH(1). Compare a 40→39→40 trip before the erase with no trip. Restore 80. | Without an intervening submission the original Q + 79 SP + Y and its ending regain coverage on the no-trip route. Both DLLs replay that body and ending after the trip. If the wide-glyph version was flushed before the trip, the updated upper body is due on both routes. The no-trip route gives Q + 39 SP + Y, the trip gives 79 spaces. |
| T8 · P2, remaining | Place 界 at (2,1) and TAB followed by M at (3,3), then restore 80. Erase the entire second row in one operation or erase columns 2–80 followed by column 1. | The single erase and the left-to-right split preserve Q + 39 SP + 界. Both DLLs give Q界 for the reversed split while pending. The first row still displays all 39 spaces. A prior flush before editing prevents this loss. |
| T9 · P1, new | At width 4, record AAAABBBBCCCCDDDD and N. Write + at (4,4), insert two rows at row 3 and write VVVV at (3,1). Visit width 5 and return to 4, scroll down once in margins 2–4, and reset the margins. | All routes retain the same screen and the scroll emits zero. Direct flush should return AAAABBBBVVVVCCCCDDD+. Only the candidate with the trip drops AAAABBBB. CRLF on A at row 1 or B at row 3 emits N alone and the following flush again omits both bodies. CRLF on V or the C/D suffix also leaves AB missing from the following flush. At width 80 both full 80-character runs are lost. |

T3 also affects a mark at the far end of an erased tab span. At (2,1)
receive TAB and M, then overwrite (2,1) with T and restore 80. A single
erase of columns 42–49 gives Q + 39 SP + TY. Erasing 43–49 first and
then 42 puts 32 extra spaces between T and Y (33 on the previous DLL).
For T5, at width 8 narrowed to 3, receive TAB and T at (2,1), overwrite
(2,1) with SP, restore 8 and erase columns 3–4. Visiting 9 and returning
adds two spaces between T and Y. Both previous-DLL routes agree. The
same effect occurs at 80 columns with 31 extra spaces. Holding the height
fixed reproduces both unmarked T5 cases. Height-only controls agree.

The T1 lookup at model.rs:5948–5951 checks for a wholly replaced prefix.
In a diagnostic build, recognizing the changed joined prefix also preserves
D after a one-character replacement. T2's retiring range at model.rs:5787
includes P, so the range-wide emptiness test fails even when the following
C is independently covered. Moving P to row 4 in the original T2 and
retaining the final SD(1) suffices to reproduce the same duplicate.
For T3, omitting just the overlapping-tab and
following-text condition at model.rs:8619 restores equality for the
repeated erase. The tab-to-mark handling at model.rs:8642–8662 accounts
for some excess columns but leaves the reverse split inconsistent.
Omitting the open-tab-tail exception at reflow.rs:853 restores both
unmarked T5 examples. Disabling the completed split-clear branch at
model.rs:8521 restores nine spaces for the T6 split. Disabling the
erase-path calls to restore_promoted_wrap_padding restores T8's 39 spaces.
For T9 the empty inserted row satisfies independent_gap at model.rs:5785
after the trip even though the surviving parts still own a pending revision.
Disabling that condition alone in a diagnostic build recovers the missing
A and B. The passing original Review 149 T2 also relies on the condition,
so the two outcomes require checking the surviving owner's revision.
These single-change experiments isolate decisions for the indicated cases.

**Decision matrix.** Determine which surviving logical part owns each
revision, including which part owned a retired span. For edits before the
next submission, compare the union of actually erased cells and the
surviving explicit characters, format marks and tab slots. Repeated erases
of the same cells leave that union unchanged. For reflow, use the same
survivors and compare serialization at the same file column. Once the
spelling is known, apply body coverage and ending coverage independently.
An earlier submission of the intermediate spelling is a separate branch.

Each column starts a fresh run. U is the upper body computed above. H is
the surviving edited A fragment in T2. Adjacent symbols denote consecutive
bytes. Each arrow separates the CRLF result from the next flush. A second
flush returned zero in every run.

| State immediately before submission | Direct flush | CRLF on the first indicated part → flush | CRLF on the other part → flush |
| --- | --- | --- | --- |
| An empty inserted row leaves the region. A, B and the remaining text R are all due. Here R = VVVVCCCCDDD+ at width 4 (T9). | ABR | A gives AN → BR | B gives BN → AR |
| C and the edited B retired. D is still due and E retains its finalized end (T1). | D | D gives DN → 0 | E gives 0 → D |
| P retired. H is due and independent C keeps its finalized end (T2). | H | H gives HN → 0 | C gives 0 → H |
| U, B and Z are pending, including after a geometry-only round trip (T3, T5, T6, T8). | UBZ | U gives UN → BZ | B gives BN → UZ |
| A prior flush covered all bodies. An edit now changes U, including removal of an already-submitted wide glyph (T6, T7). | U | U gives UN → 0 | B gives N → U |
| An unsubmitted edit restores U's previously finalized spelling and ending. B and Z are still due (T7). | BZ | U gives 0 → BZ | B gives BN → Z |
| U, B and Z were flushed. Rewriting spaces or reflowing preserves U's spelling and the upper and lower endings remain due (T4, T5). | 0 | U gives N → 0 | B gives N → 0 |

**Work per operation.** The original Review 149 S1, S2 and S3 workloads
took 36 row visits, 7,296 column comparisons and 17 history visits,
respectively, at every tested size. Four neighboring workloads expose
work proportional to cells or rows outside the change.

| ID | Operation and control | Candidate measurements |
| --- | --- | --- |
| S1 · P2, partial | In the Review 148 S1 preparation replace the single IL at row 5 with IL(height − 12) at that row. Measure the two subsequent SD(1) operations. | At heights 24, 120 and 500 the candidate takes 124, 892 and 3,932 row visits. The single-IL control takes 36 at all heights. Both DLLs retire YYYY, flush AA!AR, then give zero. Each inserted row can contribute to the gap traversal at model.rs:5951 and 5962–5963. |
| S2 · P2, partial | In the Review 149 ABC-group workload keep the first cell of the final group at Z. Change the first cell in a second and a third group to Z, restore both to A in reverse order, and repeat 128 times. Compare adjacent and separated groups. | At widths 18, 78 and 318 the separated groups take 2,944, 10,624 and 41,344 comparisons. Adjacent groups take 2,176 at all widths. At 318 the Release DLL took 22.59 ms and 11.80 ms respectively, five-trial medians. Both DLLs flush the final ZBC group and the rest of the expected bytes exactly once. The two remembered mismatch positions and the subsequent search are at model.rs:1993 and 2024. |
| S3 · P2, partial | After the DL, IL and SD preparation, shrink to 23 rows, visit width 5 and return to 4, grow to 26 rows, clear the first row and shrink through 25 and 24. Measure the next SD(1) in margins 1–3. | At 100 and 500 retained rows the final scroll takes 119 and 519 visits. Making the width trip at height 24 takes 17 at either size. Without the erase the pairs are 116 and 516 versus 14 and 14. At 10,000 retained rows the candidate took 1.244 ms versus 0.034 ms, three-trial medians. Both Release DLLs retire ZZZZ and agree on the following flush. A hard tail during history replacement leaves the preceding line uncached when later exposed (history.rs:952, 971 and 705–707). |
| S4 · P2, new erase scan | After the Review 149 T3 preflush and width trip, erase the first projected row. Then erase the same middle cell 128 times. For the control leave the rightmost cell unerased before the 128 operations. | At widths 20, 80, 320 and 640 the erased-cell predicate runs 2,688, 10,368, 41,088 and 82,048 times. The control takes 256 at each width. At 640 the Release DLL took 0.670 ms versus 0.402 ms, five-trial medians. Both DLLs flush Y and then zero. Clearing all cells once, addressing both endpoints first then working left to right, takes 205,759 checks at width 640 versus 1,917 in ascending order. Both candidate orders flush Y. See model.rs:8507–8509. |

The standards review found no documented rule violation. A possible
duplication is the full-range check in the two erase functions at
model.rs:8511 and 8668–8670. Both functions need the distinction between a
single full-row erase and the last partial erase that completes the row.

The candidate passed 592 Rust Release tests. The Core suite and the App
native UTF-8 baseline passed under the Windows user account. The native
build manifest matched all 14 source inputs, the native DLL and all three
bundled DLLs. The existing Release build logs for App, Core.Tests and
App.Tests report zero warnings and errors. Limiting each operation to its
public preflight estimate passed on the 156 paths, covering 5,512 feed
and 1,056 resize projection calls. The earlier ABI suites r126 through
r150 also passed against the same DLL.

#### Review 151 — Surviving revisions and the cells affected by an edit

The Windows x64 Release DLL `EF6A818A` passed the 127 public-ABI paths
from Review 150 and the 24 original acceptance paths for #271. The
comparison DLL was `3BF7B64A`. In the tables below, N is received CRLF,
SP is an ASCII space and M is U+FEFF. Coordinates are one-based. In the
scroll examples each capital denotes one full row of that character.

| ID | Operation | Expected and observed |
| --- | --- | --- |
| T1 · P1, remaining | At width 4, record A, B, C, D and N. Temporarily change (2,2) to +, change (3,1) to +, insert a row at 2, restore B at (3,2), insert a row at 4 and write a full X row at 3. Scroll down once in margins 2–3 and reset them. | X retires on all routes. With R = `+CCCDDDD`, direct flush should give AR. Both DLLs give R alone. A newline on A emits N alone and the following flush gives R. A newline on R leaves no A for the following flush. Omitting the temporary B edit and its restoration gives the expected outputs with the same surviving screen. Width 80 loses 80 A bytes. |
| T9 · P1, new | At width 4, record A, B, C and N. Change (3,4) to +, insert two rows at 3 and then two at 2. Write a full V row at 3. Visit width 5 and return to 4. Scroll down once in margins 2–3 and reset them. | V retires. The candidate flushes `BBBBCCC+`, omitting `AAAA`. With the same final screen, the candidate without the trip and the previous DLL on both routes flush `AAAABBBBCCC+`. |
| T10 · P1, remaining | Record A, B, C and N. Change (1,1) and (3,w) to +, insert one row at 2 and restore C at (4,w). Visit width w+1 and return, scroll down twice in one command in margins 2–3 and reset them. | Both DLLs retire B. The permanent change to A still makes the surviving C part due. With H = `+AAA` at width 4, both DLLs flush only H after the trip. Without the trip both flush HC. CRLF on C gives zero instead of CN on the trip. Width 80 also loses the full C row. |

In a second T9 case change (1,1) to + and insert two rows at 2 and
then two at 5. Write three Vs at (3,1), make the same width trip and
scroll down twice in one command in margins 1–3. At width 80, VVV
retires, but the candidate omits both the 80 Bs and the 80 Cs. CRLF
on C even suppresses its pending end. Both no-trip and previous-release
controls preserve all fragments. Disabling only the independent-gap
condition at model.rs:5802–5808 recovers the expected bytes in both
T9 examples. That change alone does not recover T1.

The other two omissions have different decision points. In T1 both
routes still flush AAAAXXXX+CCCDDDD immediately before the SD when
tested on separate sessions. Suppressing the isolated-range decision
at model.rs:7208 restores A after the SD in a diagnostic copy. In T10
the early return for restored split coverage at model.rs:5796–5797 is
sufficient to lose C. Suppressing that early return recovers C.

The following examples use the Q preparation from Review 138, starting
at 80 columns and narrowing to 40 unless indicated. The B row and Z
remain independently due until submitted. Every direct flush, upper CRLF
and lower CRLF starts from a fresh preparation.

| ID | Operation | Expected and observed upper body |
| --- | --- | --- |
| T3 · P2, new | Receive TAB then T at (2,1), write T at (2,1) and restore 80. Erase columns 41–48 of row 1 before submission. | One ECH, or erasing 41 then 42–48, gives Q + 47 SP + TY. Erasing 42–48 then 41 gives QTY on the candidate. The previous DLL preserves all 47 spaces in every order. All routes display the same characters and wraps. |
| T3, marked variant | Receive TAB, T and M at (2,1), overwrite (2,1) with SP, restore 80 and erase columns 42–49. | The 39 existing spaces and one explicit SP survive. The candidate counted erase emits 41 SP between Q and M, followed by Y. Both split orders emit 40 SP. The previous DLL emits 40 on the counted erase and 41 on the forward split. |
| T4 · P2, remaining | Start at 8 columns, narrow to 3, receive TAB at (2,1), overwrite that position with two explicit spaces, restore 8 and flush. Retype two spaces in columns 4–5 of row 1, optionally erasing column 5 first. | Retyping alone preserves coverage of Q + 4 SP + Y. Both DLLs submit Q + 7 SP + Y if column 5 was erased first. No intermediate spelling was submitted. |
| T5 · P2, new unmarked case | Write T at (2,1), return there and receive TAB. Restore 80, visit 79 and return to 80 at the same height. Write 界 at (1,80), which wraps the glyph to the next row. | The width trip reduces the gap between T and 界 from 38 SP to 7 SP only on the candidate. The leading Q + 39 SP + T is identical. The previous DLL on either route and the candidate without the trip produce all 38 spaces. A one-column V written at the same position retains the gap. With TAB followed by M, both DLLs lose 31 spaces between M and the wrapped glyph. |
| T6 · P2, remaining | Receive TAB at (2,2) and U+200E at (1,40). Erase row 1 and restore 80. | ECH(40) gives 9 SP + Y. On both DLLs, erasing 1–39 and 40 separately in either order gives 7 SP + Y. A 40→79→40 trip before the counted erase gives 41 SP + TAB + Y while pending. After a preceding flush it gives 48 SP + Y. |
| T7 · P2, partial | Put 界 at (2,39), visit 39 columns, restore 40, then erase the glyph at its head, its continuation cell or both. Restore 80. | The candidate restores the submitted body and ending only when ECH(1) addresses the continuation. Erasing the head or both cells replays Q + 79 SP + Y. After an initial flush of the wide glyph, the new body should be Q + 39 SP + Y. Erasing the head or both cells produces 79 spaces. With the width trip omitted, all three routes agree on both releases. |
| T8 · P2, remaining | Put 界 at (2,1) and TAB followed by M at (3,3), restore 80 and flush. Erase columns 1–2 of row 2. | The counted erase and the forward split give Q + 39 SP + 界 + 8 SP + M. Erasing column 2 before column 1 loses the 39 spaces on both DLLs. For the range 2–80 the counted erase preserves Q + 39 SP + 界 + Y, but erasing 2 then 3–80 loses the same 39 spaces. |

The tab and glyph cases have additional controls. In T5, writing V at
(1,80) and erasing it immediately gives 39 spaces from T to Y without
the trip and 38 on the candidate with the trip. In a second preparation
receive TAB then T at (2,1), overwrite (2,1) with one SP, restore 80
and write V at (1,78). A width-plus-one round trip before V drops all
28 spaces between T and V on both releases. In diagnostic copies,
changing the tab-tail projection condition at reflow.rs:853 recovered
the wrapped-glyph spacing on the original T5 preparation. Computing the
whole glyph footprint before the test at model.rs:8683 recovered both
body and ending coverage for T7 for all three erase ranges.

For T3 the order-dependent paths reach model.rs:8758. The marked
variant also reaches model.rs:8736. The T4 restoration goes through
model.rs:8764–8772. In T6 the leading-tab test at model.rs:8564
checks a zero-based starting column of zero. Including the tab starting
at one in a diagnostic copy restored the counted control on the tested
pending paths. In T8 the preceding row's graphic still anchors its
spaces after submission. Removing the requirement that the graphic
retain a cell revision at model.rs:8527 recovered the 39 spaces.

**Decision matrix.** Determine the surviving logical owner of each
edit and which of its spans or endings have been submitted. Expand a
cell erase to the whole glyph it touches. Compare the union of erased
cells and the surviving anchors for spaces, tabs and marks at the same
serialized column. Apply those results before choosing what a given
operation submits. Each arrow separates the immediate CRLF result from
the subsequent flush. A second flush returned zero in the tested cases.

| State at the next operation | Direct flush | First part CRLF → flush | Other part CRLF → flush |
| --- | --- | --- | --- |
| X has retired. A and the joined suffix R still own the edit to C (T1). | AR | A gives AN → R | R gives RN → A |
| B retired. The edit to A survives and still covers the split revision, even after restoring C's own spelling (T10). | HC | H gives HN → C | C gives CN → H |
| An independently inserted V row retired. A, B and the revised last row C′ all remain due (first T9 case). | ABC′ | A gives AN → BC′ | C′ gives C′N → AB |
| The revision changes A to A′ before insertion. B and C remain due when V retires (second T9 case). | A′BC | B gives BN → A′C | C gives CN → A′B |
| U, the independent B row and Z remain pending. Compute U from the surviving characters, marks and anchored columns (T3, T5, T6). | UBZ | U gives UN → BZ | B gives BN → UZ |
| All bodies were flushed and a later edit changes U. Both ends are still due (T3, T5, T6, T7, T8). | U | U gives UN → 0 | B gives N → U |
| An unsubmitted glyph edit is undone. U regains its previously finalized body and ending. B and Z remain due (T7). | BZ | U gives 0 → BZ | B gives BN → Z |
| Retyping after the earlier flush restores its spelling. Both ends are still due (T4). | 0 | U gives N → 0 | B gives N → 0 |

**Work per operation**

| ID | Measured operation | Candidate diagnostic counts |
| --- | --- | --- |
| S1 · P2 | After the large insertion from Review 150 S1, delete one row at row 6. Count visits during the two subsequent SD(1) operations. | At heights 24, 120 and 500 the counts are 116, 884 and 3,924. Without the deletion the counts are 28 throughout. An LF on row 7 in place of the deletion gives 124, 892 and 3,932. Both releases retire YYYY then flush AA!AR once. See model.rs:5736, 5915 and 5981. |
| S2 · P2, new scaling regression | Move a mismatch between two separated ABC groups. While both groups differ, change and restore the first cell of a third group between them. Run 128 cycles. | At widths 18, 78 and 318 the comparison counts are 6,272, 21,632 and 83,072. Adjacent groups give 5,120 throughout. The previous version does 3,072 comparisons at all widths and both distances. Without the temporary edit the candidate takes 1,536 throughout. Both DLLs submit the same final bytes. See model.rs:1992–2000 and 2023. |
| S3 · P2 | After the DL/IL preparation, write eight Rs at row 4 and receive CRLF. Visit width 5 and return to 4 at height 20. Continue the existing height-26, 25 and 24 sequence and measure the next SD(1). | With 100 and 500 history rows the scroll takes 119 and 519 visits. A width trip at height 21 gives 17 at either size. At 10,000 rows the candidate takes 0.950 ms versus 0.057 ms, three-trial medians. Both DLLs retire ZZZZ and agree on the full subsequent flush. See history.rs:686, 705 and 952–976. |
| S4 · P2 | After erasing the projected row, write ! at column width minus two and erase that cell again, 128 times. | At widths 20, 80, 320 and 640 the erased-cell checks are 2,432, 10,112, 40,832 and 81,792. Repeating just the erase gives zero. Both DLLs flush Y once. See model.rs:8550–8560 and 8592. |
| S5 · P2, new | After the unmarked T5 preparation and a width-plus-one round trip, write X at the last column. Alternate V and X there for 128 further writes. Count already-anchored cells revisited at model.rs:2486. | Widths 40, 80, 320 and 640 give 1,408, 3,968, 19,328 and 39,808 visits. With a graphic immediately to the left before the 128 writes, the same counter is zero throughout. Output agrees between releases in each workload, and the second flush gives zero. |

The standards review found no documented coding-rule violation. A
possible duplication is the paired reset of the inserted-gap and
erased-prefix caches at model.rs:4465, 7801 and 7943. The duplicated
whole-row erase test noted in Review 150 also remains.

The candidate passed 596 Rust Release tests, the Windows Core suite and
the App native UTF-8 baseline. ABI suites r126–r152 passed, including
the current 127 paths at their public preflight estimates (2,464 feed
and 604 resize projections). The manifest matched all 14 source inputs,
the native DLL and the three bundled copies. The supplied Release build
logs for App, Core.Tests and App.Tests reported zero warnings and errors.

#### Review 152 — Unallocated rows, retirement and erase ranges

The Windows x64 Release candidates compared here were `C2C4DFB9`
(current) and `EF6A818A` (previous). All 139 public-ABI paths for Review 151 passed.
The three previous P1 findings passed at widths 4 and 80. The following
checks compare the same final screen, including wrap links, and the
bytes submitted at each operation. Coordinates are one-based. N means
received CRLF, SP means one ASCII space and M means U+FEFF.

| ID | Condition | Result and evidence |
| --- | --- | --- |
| T11 · P1, new | A cursor move addresses a row that has never been allocated. A two-column graphic wraps from the right margin of that row. | The newly added tab anchoring indexes the current row before the normal row-creation path (model.rs:5398, 5704). On fresh 4- and 80-column screens, a diagnostic copy with a checked lookup observed an absent row in both display and recording projections. Skipping the anchor on that absent row let the glyph wrap and matched the previous Release DLL's bytes. A glyph fitting in the row and a wrap from an allocated row both passed the control. The unchecked source path panics and its ABI boundary maps a panic to status 3 (lib.rs:196–200). This check exercised the guarded diagnostic and the previous release. |
| T10 · P1, remaining after reflow | Record four full rows A, B, C, D and N. Change (1,1) and (3,w) to +. Insert two rows at 2, restore C at (5,w), insert two more at 6, visit width w+1 and return. Scroll down once in margins 2–3, then reset them. | The scroll emits zero. The expected direct flush is HBCD, where H is the edited A row. Both DLLs return only H after the trip. CRLF on joined BC gives N then H. On D it gives zero then H. The no-trip controls retain all three bodies and their endings. At width 80 this drops 240 bytes. Suppressing only the final independent-tail return at model.rs:5890 recovers the bodies. |
| T9 · P1, remaining without reflow | In Review 151 T9b, receive N at (3,1) on the independent blank immediately after the first insertion, before the second insertion. Complete the VVV write and SD(2), omitting the width trip. | The blank records N and the scroll records VVV. Both DLLs then flush only H instead of HBC. A newline on B emits N alone; a newline on C emits zero. At width 80 the loss is 160 bytes. Making the trip on the candidate recovers B and C. In a diagnostic copy, removing the restriction to projected split bodies at model.rs:6024 gives the expected bytes without reflow. |

The T10 branch also affects Review 151 T9a when B was temporarily
edited before the first insertion and restored immediately after it.
After V retires, the trip loses A. The same return loses A if one more
row is inserted at 2 just before painting X in Review 151 T1. These
controls distinguish T10 from T9's early return on a non-reflowed line.

The cell tests use the Review 138 Q preparation, usually 80 columns
narrowed to 40. B is the independent lower row and Z its pending
successor. A reported upper body is followed by B and Z on a direct
flush when they are still due.

| ID | Condition | Expected and observed upper body |
| --- | --- | --- |
| T3a · P2, new | At (2,1) receive TAB and T, write T at (2,1) and restore 80. Erase row 1 columns 42–49 in one operation, or erase 42–48 and then 49. | The counted erase and the previous release on both routes give Q + 39 SP + TY. The candidate forward split inserts 39 more spaces between T and Y. The new predicate at model.rs:8776 accounts for the difference in a diagnostic copy. |
| T3b · P2, new | At (2,1) receive TAB, T and M, overwrite (2,1) with SP, restore 80 and flush. Erase columns 41–50 in one operation, as 41 then 42–50, or in reverse. | All three routes remove the characters and mark anchoring the spaces. The previous DLL gives QY throughout. The candidate leaves 41, 72 or zero spaces between Q and Y respectively. Removing the new mark exclusion at model.rs:8840 in the diagnostic restores QY for all three orders. |
| T4 · P2, remaining | Start at width 8 and narrow to 3. Receive TAB and overwrite the same position (2,1) with SP followed by T. Restore 8 and flush. Replace row 1 columns 4–5 with two spaces. Compare with erasing column 5 first. | Direct replacement gives Q + 4 SP + Y. Both releases emit Q + 7 SP + Y after the additional single-cell erase. On the candidate, erasing both cells before rewriting them gives the correct four spaces. The submitted-wrap check at model.rs:8767 only recognizes a received space at the start of the erase. |
| T5 · P2, partial | At (2,1) receive T, return there, receive TAB and restore 80. Visit 79 and return. Write V at (1,79) and erase V before submission. | Without the trip there are 39 SP after T. Both DLLs give 38 after the trip. Moving the edit to column 48 leaves seven spaces after T instead of 39. The candidate passes the former rightmost-column case at column 80. The leading Q + 39 SP + T and trailing Y are the same. After a preflush, the column-48 no-trip control submits the revised upper body and the trip suppresses it. |
| T6 · P2, remaining | At width 40 write a single T at (2,1). Erase row 1, then restore 80. Compare ECH(40) with columns 1–39 and 40 erased separately in either order. | Both DLLs give 40 SP + TY on the counted erase and TY on both splits. Restoring 80 first and erasing the corresponding 40 cells preserves all 40 spaces in both erase orders. This requires neither a tab nor a format mark. The split-clear branch is at model.rs:8665–8668. |
| T7 · P2, partial and new marked case | Put 界 at (2,39), visit 39 and restore 40. Erase columns 38–40 at row 2, then restore 80. Also test an M at (3,1) before the trip and erase only the continuation cell. | While pending, the counted 38–40 erase replays the previously finalized Q + 79 SP + Y. Both unit-cell orders on the candidate regain coverage. After an earlier flush of 界, the no-trip upper body is Q + 39 SP + Y. The counted, ascending and descending erases after the trip produce 79, zero and 39 spaces. In the marked variant, while pending the no-trip routes and the previous DLL's continuation-cell erase give QMY. The candidate trip inserts 79 spaces before M. |

In a second T3b preparation the surviving glyph makes the expected
spacing directly visible. Receive TAB and M, overwrite their starting
position with 界, restore 80 and flush. Erasing columns 43–49 removes
the six surviving tab slots and M immediately after 界. The previous
release preserves Q + 39 SP + 界Y in every order. On the candidate,
one ECH(7) or erasing 43–48 then 49 adds 32 SP between 界 and Y.
Erasing 49 first gives the expected body.

For T7, compile-time diagnostic changes isolated two independent
conditions in model.rs:8787–8789. Looking at the glyph intersected by
the entire erase range recovered pending coverage for the counted erase.
The `next_revised` veto also applies when the next row contains a
surviving mark. Disabling only that veto recovered the
no-trip bytes for the continuation-cell erase. An intermediate J on
the following row, restored to Y before submission, also interferes
with restoration after the trip. Review 151 T8 passed on the candidate
for both erase orders, including controls with a one-column graphic, a
received space or a directionality mark in the upper fragment.

**Decision matrix.** Before wrapping, test whether the physical row
exists. An absent row has no tab cells to anchor. For a retained
line, first identify the edit and every surviving part that inherited
it. A newline on an inserted blank covers the blank's end alone.
Apply this test to ordinary and reflowed lines. For cell edits,
normalize each range to the entire glyphs it touches, identify
surviving space/tab/mark anchors, and derive the serialized body.
Compare that body and its ending with their separate submission states.
Each table column starts from a fresh preparation. A second flush
gave zero on the tested logging paths.

| State | Direct flush | First indicated CRLF → flush | Other CRLF → flush |
| --- | --- | --- | --- |
| H, joined BC and D inherit an unsubmitted edit. Only an empty row retired (T10). | HBCD | BC gives BCN → HD | D gives DN → HBC |
| The independent blank recorded N and the scroll recorded VVV. H, B and C remain due (T9). | HBC | B gives BN → HC | C gives CN → HB |
| The surviving upper body U, the independent B and the tail Z are all pending (T3a, T5, T6, marked T7). | UBZ | U gives UN → BZ | B gives BN → UZ |
| A prior flush covered the old bodies. A subsequent edit changes U. Both ends remain due (T3b, T4, T6, T7). | U | U gives UN → 0 | B gives N → U |
| The unsubmitted wide glyph is erased and the earlier finalized U and its end are restored. B and Z are pending (T7). | BZ | U gives 0 → BZ | B gives BN → Z |

**Work per operation**

| ID | Neighboring workload | Candidate measurement and control |
| --- | --- | --- |
| S1 · P2 | After the large insertion, delete one row half-way down the screen and measure the next two SD(1) operations. | Heights 24, 120 and 500 give 60, 444 and 1,964 row visits. The previous version takes 116, 884 and 3,924. Both retire YYYY and flush AA!AR once. The retained gap range covers only one side (model.rs:5967–5977). |
| S2 · P2 | Move a mismatch between the outer two of four separated ABC groups. Temporarily change and restore the two interior groups during each move. | At widths 18, 78 and 318 both versions take 7,168, 22,912 and 84,736 comparisons for 128 cycles. The candidate with just one temporary interior edit takes 3,072 throughout. See model.rs:1993–2015 and 2038. |
| S3 · P2, new | Prepend a separate finalized U line ten rows longer than the P history line in the existing S3 case. Make the width trip at height 21. | At 100 and 500 P rows, the next scroll takes 119 and 519 visits. The previous implementation takes 17 at both sizes. Making U the same length as P gives 17 on the candidate as well. Choosing the single longest summary during reflow leaves P uncached (history.rs:893, 973). |
| S4 · P2 | After a complete erase, write ! in columns 2 and w−2, then erase the cells in that order. Repeat 128 times. | Widths 20, 80, 320 and 640 give 2,048, 9,728, 40,448 and 81,408 cell checks. Reversing only the write order gives 384 at all widths. Both DLLs flush Y once (model.rs:5480–5488 and 8638–8648). |
| S6 · P2, new | Use Review 151 T9a with enough rows to retain everything. Replace the first IL(2) with IL(height minus 12). Count visits in the new live-split check during the final SD(1) in margins 2–3. | Heights 24, 120 and 500 give 36, 228 and 988 visits. Keeping IL(2) gives 16 at each height. On the candidate, all six runs retire VVVV and flush AAAABBBBCCC+ exactly once. Both scans at model.rs:6027–6033 walk through the inserted rows to find the same edit endpoints. The previous DLL omits A on these routes, so elapsed-time comparisons across releases would mix different results. |

S4 also affects the original single-cell case. Although its erased-prefix
counter shows zero, a separate counter in the subsequent
`has_text_content()` call records 2,560, 10,240, 40,960 and 81,920
cell visits over 128 cycles at widths 20, 80, 320 and 640. S5's
128-write checks stayed bounded in six neighboring patterns, including
alternating wide and narrow glyphs. All 24 combinations of pattern and
width produced the same bytes on both releases.

The standards review found no documented coding-rule violation.
One possible duplication affects correctness here. The write, erase
and recording-cache paths each compute the columns touched by a wide
glyph at model.rs:2506, 2753, 5468, 8704 and 8787. They disagree
when the erase begins before the glyph that it removes.

The candidate passed 599 Rust Release tests, the Windows Core suite
and the App native UTF-8 baseline. ABI suites r126–r153 and the
original 24 acceptance paths passed. Running the 139 latest paths at
the public preflight estimate covered 2,690 feed and 748 resize
projections. The manifest matched all 14 source inputs, the native DLL
and the three bundled copies. The supplied Release build logs for App,
Core.Tests and App.Tests reported zero warnings and errors.

#### Review 153 — Split ownership across history and equivalent cell erases

Windows x64 Release `74E96822` was compared with `C2C4DFB9`. The
previous T9 and T10 reproductions pass at widths 4 and 80. T11 now
wraps a wide character on an unallocated row at both widths. Its CRLF
emits the expected leading spaces, character and ending, then flush
emits zero. The following neighboring cases still fail on the public
ABI. Coordinates are one-based. N denotes CRLF, M denotes U+FEFF,
and SP denotes one received or serialized ASCII space. In the scroll
examples each capital letter represents a full row of that character.

| ID | Preparation and operation | Expected and observed |
| --- | --- | --- |
| T10a · P1, retained history | Use Review 152 T10. Just before the final margin scroll, issue full-screen SU(1) to move H, the edited A row, into history. Adjust the margins to 1–2 and issue SD(1). | All scrolls and resizes emit zero. Both DLLs flush HBCD without the width trip and only H with it, losing 240 bytes at width 80. On joined BC the trip gives N followed by H. On D it gives zero followed by H. The live-edit search at model.rs:6057–6066 only walks screen rows. Including history in the diagnostic search recovers HBCD. |
| T9a · P1, intervening inserted blank | Record ABC and N. Change (2,1) to +. Insert one row at 3 and one at 2. Receive N on the inserted blank at row 4. Fill B at row 3 with V, visit width w+1, return, then issue SD(1) in margins 1–3. | The blank records N and retirement records V. Both DLLs subsequently emit A instead of AC. CRLF on C gives zero instead of CN. Omitting the trip, omitting the blank's N, or overwriting only w−1 B cells preserves C. The early exit at model.rs:6049 rejects the inserted blank before it checks the live edit on its neighbor. Continuing through that blank recovers AC in the diagnostic. |
| T9b · P1, overlapping edit lifetimes | Record ABCD and N. Change (4,1) to + to form D′. Insert a row at 2, temporarily change (3,3) on B to *, insert a row at 4, then restore that B cell. Replace the entire B row with V and issue SD(1) in margins 2–3. | Before SD both DLLs show A, V and joined CD′ due. SD records V. Both then flush CD′ instead of ACD′, with or without reflow. CRLF on A gives only N and CRLF on CD′ leaves no A. Restoring B before the second insertion or omitting that temporary edit preserves A. Disabling the isolated-tail decision at model.rs:7319 in a diagnostic also preserves A. |

The cell examples use the Q preparation in Review 138 at 80→40 columns
unless another width is stated. “Preflush” means that the existing bodies
were submitted before the final edit. U is the resulting upper body.
Every comparison below retained the same displayed text and wrap links.

| ID | Neighboring operation | Expected and observed |
| --- | --- | --- |
| T3a · P2, partial tab | At (2,1) receive TAB and T, then replace the same position with T. Restore 80, flush and erase columns 43–49 of row 1. This leaves one original tab slot at column 42. | Between T and Y, the candidate emits one SP if 43–48 are erased before 49, but 39 SP for one counted erase or the reverse order. The previous release gives 39 on all three. Erasing the corresponding columns 3–9 while narrow preserves one SP on both DLLs. The remaining tab prevents the cleanup at model.rs:8901. |
| T3b · P2, tab endpoint and mark | With TAB, T and M at (2,1), replace that position with SP, restore 80 and flush. Erase row 1 columns 41–49, then 50. | Both DLLs insert 72 SP between Q and Y. On the candidate one erase over 41–50 or the reverse partition gives QY. The first piece removes the last tab slot while the mark is exactly at the excluded end. The endpoint guard at model.rs:8901 leaves the old padding until after its tab is gone. |
| T3c · P2, new on this release | Prepare as for T3b. Visit 79 or 81, return to 80, then erase only T at (1,49), keeping the adjacent M. | The candidate inserts 31 SP after M, yielding Q + 48 SP + M + 31 SP + Y. Omitting the trip or erasing T before the trip gives Q + 48 SP + M + Y. The previous release gives that body on all routes. The extra spaces occur both with and without a preflush. At width 8 narrowed to 3, the analogous case inserts two SP. Disabling only the branch that exposes the tab tail at model.rs:8882 restores both widths. |
| T4 · P2, wide continuation | At 8→3 receive TAB at (2,1), then overwrite its start with SP followed by 界. Restore 8, flush, erase column 6 on row 1, then write TT starting at column 5. | The direct replacement gives Q + 3 SP + TTY. Erasing the trailing half of 界 before replacing it makes both versions insert two extra spaces before Y. A leader-cell or two-cell erase passes on the candidate. Resolving the glyph start for the check at model.rs:8811 restores the expected bytes in a diagnostic. |
| T5a · P2, new on this release | Receive T at (2,1), receive TAB from the same position, restore 80 and flush. Write 界 at (1,48). Erase its first cell, its last cell, or both. | All three previously emitted Q + 39 SP + T + 39 SP + Y. The candidate emits only six SP after T on the first-cell and two-cell routes. Its last-cell route preserves 39. Restoring the former space-only check at model.rs:8811 in a diagnostic eliminates this difference. T4 and T5a together require both glyph extent and the source of the gap to be considered. |
| T5b · P2, counted erase after reflow | Prepare T and TAB as in T5a but omit the preflush. Visit 79, return to 80, write V at (1,48) and erase columns 48–49. | With no trip, all routes leave 39 SP between T and Y. After the trip, the candidate preserves 39 on both one-cell orders but gives seven on ECH(2). The previous DLL gives seven on all trip routes. The exposed-tab test at model.rs:8812 uses the last requested cell to decide whether the erase removed the glyph that clipped the tab. |
| T6 · P2, position of continuation | Write T at (2,2) and erase row 1 before restoring 80. Compare one full erase with 1–39 and 40 erased in either order. | Counted erase gives 41 SP + TY. Both splits give TY on both releases. Restoring 80 before erasing the same cells preserves 41 SP in all orders. The continuation test at model.rs:8689 inspects only the first cell. There is a second control with T at (2,1) and M at (1,40). Restoring width first gives 40 SP + TY in all orders, as do the narrow split erases on the candidate. Its narrow counted erase gives TY. |
| T7 · P2, empty cells before wide glyph | Write 界 at (2,39), flush, visit 39 and return to 40. Erase columns 37–40 of row 2 and restore 80. Repeat with a surviving M at (3,1) received before the flush. | Without the trip all candidate orders give Q + 39 SP + Y, or Q + 39 SP + M + Y. With the trip, a counted erase and descending order agree with that control, but erasing 37, then 38, then 39–40 loses all 39 SP. Accounting for the empty interval up to the glyph, instead of testing only the immediately adjacent cell at model.rs:8732, restores both marked and unmarked cases in a diagnostic. |

T6 also reproduces after a cleared cell is reused. With T at (2,2),
erase row 1, write 界 at (1,20), then erase both its cells before
restoring 80. Both releases lose the same 41 SP. Erasing either half
alone, clearing the whole row again, or restoring 80 before editing
that row preserves all 41 SP.

**Decision matrix.** Determine which edits still cover each retained
part, including parts in history. A restored edit releases only its
own coverage. Retirement submits the bytes leaving retention and
preserves the other parts. For cell edits, resolve every touched
glyph and the surviving received space, tab or mark at its serialized
column. Erasing adjacent empty cells, partitioning the same erase or
reflowing without loss preserves that result. Finally evaluate the
body and the ending separately. Each result column is a fresh run.

| Condition after retirement or edit | Direct flush | First indicated CRLF → flush | Other indicated CRLF → flush |
| --- | --- | --- | --- |
| H is in history. Joined BC and D still share the earlier pending revision (T10a). | HBCD | BC gives BCN → HD | D gives DN → HBC |
| The blank recorded N and V retired. The earlier revision still covers A and C (T9a). | AC | A gives AN → C | C gives CN → A |
| V retired. The temporary B edit is restored. The separate D′ edit still covers A and joined CD′ (T9b). | ACD′ | A gives AN → CD′ | CD′ gives CD′N → A |
| U, B and Z are pending, as in T5b and the pending T3c and T6 character cases. | UBZ | U gives UN → BZ | B gives BN → UZ |
| A preflush covered the former bodies. The edit changes only U and the two indicated ends are still due (T3a–T3c, T4, T5a, T7). | U | U gives UN → 0 | B gives N → U |
| Removing the temporary content before any submission restores the finalized U and its end, as in the pending T3b control. | BZ | U gives 0 → BZ | B gives BN → Z |
| Only the upper part is edited after the split. B retains its recorded body and original recorded end (parent acceptance control). | U | U gives UN → 0 | B gives 0 → U |

All second flushes in these comparisons emitted zero. The first
matrix row concerns an edit owner or endpoint already in history.
The next two rows concern edits entirely within the visible screen.

**Work per operation**

| ID | Workload | Candidate result |
| --- | --- | --- |
| S1 · P2 | In the large-insertion case, insert one row halfway down the gap and delete it again. Count the next two SD(1) operations. | Heights 24, 120 and 500 take 68, 452 and 1,972 row visits on both versions. A single central deletion now takes 28 at all three sizes. Both releases retire YYYY then flush AA!AR once. The update at model.rs:5987 retains only one surviving range. |
| S2 · P2 | Move the outer mismatch between four separated ABC groups. Temporarily edit both interior groups before restoring either. | At widths 18, 78 and 318, 128 cycles take 8,448, 24,192 and 86,016 comparisons. The previous version took 7,168, 22,912 and 84,736. Changing and restoring each interior group in turn takes 5,888 throughout on the candidate. The fixed-size mismatch list falls back to scanning at model.rs:1993–2045. |
| S3 · P2 | Before the long P line, record an unrelated U line with n+20 rows. Retain 2n+16 rows. After reflow, issue one full-screen SU to evict one U row and then expose the same P tail. | At n=100 and 500 the final SD visits 119 and 519 rows, versus 17 and 17 without the eviction. Both DLLs emit the same retirement and flush bytes. Removing the front row clears the cached boundaries for all subsequent lines at history.rs:850. |
| S4 · P2 | In a cleared row put M at column w−2, erase it, and repeat 128 times. | At widths 20, 80, 320 and 640 the erased-prefix scan visits 2,432, 10,112, 40,832 and 81,792 cells. The ordinary character control takes zero. Both DLLs flush Y once. The format path changes the row revision without updating the prefix checked at model.rs:8670. |
| S6 · P2 | In the reflowed gap workload, receive SGR 0, SGR 31 or CR before setting the scroll margins. | Heights 24, 120 and 500 take 36, 228 and 988 row visits at SD(1). Without the intervening input or with CUP or BEL, the candidate takes 12 throughout. A resize to the already-current size also invalidates the cached gap. All routes retain the same bytes. See model.rs:4497, 5250 and 6054. |

The S3 long-history controls stayed at 17 visits in seven preparations
without that eviction. The public resize estimates admitted all 64
additional history projections on each DLL. Six S5 patterns stayed
bounded at all four widths.
The standards review found no violation of a documented repository
rule. One maintenance concern has a measured consequence in S6. Gap
invalidation is spread across cursor input, resize and scroll paths.
Changes to style alone invalidate a fact about row identities.

The Windows Rust Release suite passed all 602 tests, the Core suite
passed, and the App native UTF-8 baseline passed. The earlier ABI suites
through r154, the original 24 acceptance paths and 52 additional scroll
controls passed. The latest 129 paths also ran at the public preflight
estimate across 2,714 feed and 620 resize calls. All 14 build inputs
matched the manifest, as did the native DLL and its three bundled copies.
The supplied App, Core.Tests and App.Tests Release build logs report
zero warnings and errors.

#### Review 154 — A second split and the origin of a surviving gap

Windows x64 Release `00D6505B` passes the 171 public-ABI paths for
Review 153. In particular, the previous T10a, T9a and T9b pass at
widths 4 and 80. The comparison DLL is `74E96822`. In the cases below
N denotes received CRLF, M denotes U+FEFF and SP is one ASCII space.
Scroll examples use one full original row for each capital letter.
Coordinates are one-based. The reported second flushes emitted zero.

| Priority | Reproduction | Result on the public ABI |
| --- | --- | --- |
| P1 · A second split after archiving the owner | Record ABC and N, change (1,1) to + to form H, insert two rows at 2 and use full-screen SU(1) to archive H. Insert one row at 4, splitting BC. | Before this last IL both DLLs flush HBC. IL emits zero, then both flush only HB. At row 5, C's CRLF emits zero. If width visits w+1 and returns before SD(1) in margins 1–2, B also disappears. Flush then emits H alone and CRLF on B emits only N. At width 80 the two operations each lose 80 bytes. Doing the second insertion before SU or retaining the archived owner's pending comparison during split preparation at model.rs:6170 restores HBC. |
| P1 · A completed edit precedes another edit on the line | Repeat Review 153 T9b with one addition. Immediately after recording ABCD and N, write * at (1,1) and restore that A before editing D. Supply the editing sequence in the same feed. | With that addition both releases already omit A from the pre-scroll flush. SD retires V and the next flush gives joined CD′ instead of ACD′. A's CRLF gives only N and a CRLF on CD′ leaves no A for the flush. On the candidate, separating the edits into feeds, moving the temporary change to (2,1), or omitting it preserves A. The first difference is visible when B is replaced by V. Both widths reproduce the loss. |
| P2 · Previously recorded C reopens after its edit owner disappears | Record ABC and N, change (1,1) and (2,w) to +, insert two rows at 2, then restore B at (4,w). Delete two rows starting at row 1, removing the edited A and an inserted blank. Visit w+1 and return. Issue SD(1) in margins 3–4 to separate B and C. | Both DLLs flush zero without the trip. CRLF on B then emits only N and CRLF on C emits zero. With the trip, direct flush repeats C or CRLF on C repeats CN. The same difference occurs via w−1 and disappears when B's temporary edit and restoration are omitted. |

In the archived-owner case, split preparation returns early at
model.rs:6270 because the open-line summary is absent and the visible
rows have no local pending edit. In the receive-batch case, ending
the feed immediately after restoring A preserves A. Ending it just
before that restoration or after writing V still loses A. The
end-of-feed settlement at model.rs:4329 and the split settlement at
model.rs:5029 see different edit lifetimes. In the deleted-owner
case, the trip alone submits zero. During the subsequent SD the
suffix test at model.rs:6185 marks the already covered C as
shortened. Suppressing just that decision in a diagnostic restores
the expected zero.

The following cases use the Q preparation in Review 138, usually at
80→40 columns. Each comparison checks the displayed text and wrap
links, the output before the last edit and its effect on each logical
end. A preflush submits the former bodies before the final edits.

| Priority | Reproduction | Expected and observed |
| --- | --- | --- |
| P2 · Restored body after erasing the tab and its glyph, new | Receive TAB and T at (2,1), write T from the same position and restore 80. Visit 79 and return before erasing row 1 columns 41–49. | Before a preflush this removes the temporary edit and restores upper body coverage. Expected direct flush is BZ. The candidate replays Q + 79 SP + Y before BZ and reopens the upper ending. After a preflush the revised upper body is due as QY, but the candidate inserts the same 79 spaces. Both releases pass without the trip or with the erase before the trip. The previous also passes with the trip first. The tab-tail branch at model.rs:8862, 8933 can expose a tab that the same erase removes. |
| P2 · Submitted body reopened after a temporary wide glyph, new | Receive T at (2,1), then TAB from the same position, restore 80 and flush. Visit 79 and return. Write 界 at (1,49) and erase its two cells before submission. | Expected direct flush is zero and the first CRLF on either part emits N alone. The candidate replays Q + 39 SP + T + 39 SP + Y. The no-trip path, a trip after the edits and the previous DLL retain the submitted body. Disabling the exposed-tail branch at model.rs:8933 recovers coverage in a diagnostic. |
| P2 · Requested range starts before a glyph or ends after a second character, new | At 8→3 receive TAB and TT at (2,1), then T at the same start. Restore 8, flush and erase columns 6–8. Separately, in Review 153 T5a write 界 at (1,48) and erase columns 47–49. | In the first case the candidate puts four SP between T and Y instead of one. Both partitions and the previous DLL give one. In the second, counted erase gives five SP after T, while erasing 47–48 then 49 and all previous routes give 39. A related test writes M at (1,48) and TT at (1,49), then erases 49–51. The candidate inserts 33 SP after M instead of one. The submitted-wrap decision at model.rs:8856 depends on the relation between the first cell and the last tab endpoint. |
| P2 · A partial tab survives when its endpoint mark is erased | Use Review 153 T3b with a preflush. Erase row 1 columns 43–49, then 50. | Both DLLs give Q + 73 SP + Y. The candidate's counted erase or reverse partition and both releases erasing the corresponding cells while narrow give Q + 41 SP + Y. At model.rs:8952 a surviving earlier tab prevents cleanup of the erased mark's padding. |
| P2 · A counted erase ends inside a wide glyph following a tab | In Review 153 T3a replace the T received after TAB with 界. After the preflush erase 43–49 of row 1. | Counted erase leaves 39 SP instead of one after T. The 43–48 then 49 partition and clearing the equivalent cells while narrow both preserve one. Using the full glyph end at model.rs:8879 recovers the counted erase in the diagnostic. |
| P2 · A surviving format mark is treated as visible continuation text, new | Receive M at (2,2) and M at (1,40). Erase the whole first row while narrow and restore 80. Repeat with 1–20 then 21–40, or in reverse. | Only the second row's M survives. Both previous routes and restoring width before the erase give MY. The candidate inserts 41 SP before M on the counted and forward routes, and none in reverse. The effect occurs with and without a preflush. Ignoring the format-only continuation at model.rs:8720 in a diagnostic restores all routes. At 8→3 the count is four extra spaces. |
| P2 · The erased mark is one cell short of the margin | Receive T at (2,1) and M at (1,39). Erase row 1 as a whole or in two pieces and restore 80. | Restoring width first gives 40 SP + TY. Both releases lose those 40 SP on the narrow counted erase. The candidate now loses them for 1–20 then 21–40 as well. The reverse partition preserves them. Accounting for the mark one column before the margin in the diagnostic at model.rs:8732 restores the counted and split paths. |
| P2 · Partial tab followed by a wide glyph, new | Put TAB at (2,36), 界 at (2,38) and J at (3,1). Flush and erase row 2 columns 37–39. | The candidate emits Q + 75 SP + J on a counted erase or in descending order. Ascending order, a counted erase over 37–38 that touches the same complete glyph, and all previous 37–39 routes give 79 SP. This reproduces with and without a width trip. Restoring the surviving-tab guard at model.rs:8954 in a diagnostic gives 79 on all three routes. |
| P2 · Clearing the rightmost wide glyph when another row has changed | Put 界 at (2,39) and J at (3,1), flush, erase row 2 columns 37–40 and restore 80. Separately, place M at (2,37) before writing 界 and keep the original Y. | With J, counted and descending erase preserve 79 SP before J. Ascending one-cell erases leave 40, including without a width trip. With M and the original Y, count and both orders preserve 39 SP without the trip. After 40→39→40 the descending erase leaves 79. Both releases exhibit these differences. |

**Decision matrix.** First identify the edits active when the original
line was split and the parts each edit still covers, even across a
later split or transfer to history. An earlier change that was undone
before the current edit cannot claim its parts. For a cell edit resolve
the full glyph footprint, surviving tab slots and marks, and whether a
visible continuation still anchors a file column. Compare the resulting
body with the submitted revision. Evaluate the received ending separately.
Each column starts from a fresh preparation.

| State | Direct flush | First indicated CRLF → flush | Other indicated CRLF → flush |
| --- | --- | --- | --- |
| H is in history. Unsubmitted B and C have just been separated. | HBC | B gives BN → HC | C gives CN → HB |
| Retiring V leaves A and joined CD′ due. The earlier round trip from A to * and back was complete before the D′ edit. | ACD′ | A gives AN → CD′ | CD′ gives CD′N → A |
| The changed A has been removed. B and C have recorded bodies. B now has a new end and C retains the submitted original end. | 0 | B gives N → 0 | C gives 0 → 0 |
| U, B and Z are pending. U contains the surviving mark and glyphs at their serialized columns. | UBZ | U gives UN → BZ | B gives BN → UZ |
| After a preflush the edit changes U alone. Both physical parts still have a new ending available. | U | U gives UN → 0 | B gives N → U |
| Erasing the temporary content restores the previously finalized U before the edit was submitted. B and Z are pending. | BZ | U gives 0 → BZ | B gives BN → Z |
| A preflush covered U, B and Z. The temporary glyph is erased and the submitted body is restored. Both indicated ends are due. | 0 | U gives N → 0 | B gives N → 0 |

**Work per operation**

| ID | Condition and comparison | Observed work |
| --- | --- | --- |
| S1 · P2 | Insert two individual rows at one-quarter and three-quarters of the large gap and undo both with DL. Count the next two SD operations. | At heights 24, 120 and 500 the candidate visits 28, 228 and 988 rows. A single middle IL followed by DL gives 28 throughout. The gap cache at model.rs:6034 retains two ranges. |
| S2 · P2 | Move a persistent mismatch between endpoints. Change one temporary interior cell before creating the new endpoint, change a second temporary cell, restore the two interior cells, then restore the old endpoint. | At widths 30, 150 and 450, 32 cycles take 3,136, 10,720 and 29,824 comparisons on both releases. Reordering the first two writes gives 1,408 throughout on the candidate. See model.rs:2012, 2050. |
| S3 · P2 | Run the earlier retention-limit case with one U-row eviction but omit the width trip at height 21. Keep the same height changes and expose the same P tail. | At 100 and 500 P rows the final scroll visits 119 and 519 rows. Including the width trip gives 17 at both sizes with identical bytes. The front eviction clears the boundary used by the height-only path at history.rs:869. |
| S4 · P2 | In a cleared row enter insert mode, write ! at column w−2, leave insert mode and erase the cell. Repeat 32 times. | At widths 20, 80, 320 and 640 this gives 608, 2,528, 10,208 and 20,448 erased-prefix visits on both releases, followed by Y once. Insert mode bypasses the prefix update at model.rs:5505. |
| S6 · P2 | In the reflowed-gap workload save the cursor with ESC 7 or request device status with CSI 5 n before setting the margins. | The candidate visits 35, 227 and 987 rows at heights 24, 120 and 500. The control takes 11 throughout. All runs retire VVVV and flush AAAABBBBCCC+ once. See model.rs:5254. |
| S4 · P2, new continuation scan | At width 2w prepare Q and narrow to w. Put T at (2,w−2), clear row 1, then send ECH(1) at (1,w−1) 64 times. | At widths 20, 80 and 320 the predicate at model.rs:8722 inspects 1,152, 4,992 and 20,352 continuation cells. The previous check examined 64 at every width. Moving T to column 1 keeps the candidate count at 64. A second flush emits zero. |
| S7 · P2, new | Prepare the submitted right-margin 界 as for T7, return from the width trip and address the first empty cell on its physical row. Repeat the same ECH(1) 64 times. | At widths 10, 40, 80, 160 and 320 the new gap test at model.rs:8777 examines 448, 2,368, 4,928, 10,048 and 20,288 cells. Erasing each empty cell once from left to right takes 28, 703, 3,003 and 12,403 checks at the first four widths. The counts measure the new scan alone. All 64 erases and both subsequent flushes emit zero on both public DLLs. |

Review 153 T4 also passes when the first cell, the last cell or both
cells of 界 are erased before replacing it with TT. At width 8 all
four routes give Q + 3 SP + TTY. The corresponding routes at width
80 agree on both releases.

The six S5 controls stayed bounded at widths 40, 80, 320 and 640.
The standards review found no violation of a documented repository
rule. In S1, the two cached gap ranges are initialized, shifted and
reset together, but the lookup at model.rs:6114 consults only one.
The Windows Rust Release suite passed all 603 tests. The Core suite and
the App native UTF-8 baseline passed. ABI suites r126–r155, the 24 original
acceptance paths and 52 additional scroll controls passed. The 171 latest
paths passed at their preflight estimates across 3,648 feed and 840 resize
projections. All 14 input hashes and the native DLL plus three bundled
copies matched the manifest. The supplied Release build logs for App,
Core.Tests and App.Tests each reported zero warnings and errors.

#### Review 155 — Archived edit ownership and equivalence of erases

The Windows x64 Release DLLs compared were `8AF5FD27` (candidate) and
`00D6505B` (previous). The exact Review 154 cases now pass on the
candidate, including 24 independent history and retirement paths, 684
receive-boundary paths and 207 cell-edit paths. The neighboring cases
below use the same public ABI. Coordinates are one-based. N denotes
received CRLF, M denotes U+FEFF, and SP denotes one ASCII space.
Each cutoff or addressed CRLF starts from a fresh prepared session.

| Priority | Preparation | Observed result and controls |
| --- | --- | --- |
| P1 · A restored edit on the screen hides an earlier edit in history | Record full rows ABC and N, change the first A to + to form H, insert two rows at 2 and use full-screen SU(1) to archive H. Change the first B at (3,1) to * and back to B. Insert one row at 4 to split BC. | Both DLLs flush only HB when the undo and IL arrive together. C's CRLF emits zero, followed by HB, while B's emits BN followed by H. On the candidate, ending a feed immediately after restoring B preserves HBC and both independent ends. The same temporary edit before SU or after the last IL also preserves HBC. Widths 4 and 80 reproduce the loss. At model.rs:6302 a locally pending row bypasses the archived-owner check. Checking the archive independently restores all three outputs in a diagnostic. |
| P1 · A submitted ending on an inserted blank affects other retained parts | Use the same ABC preparation. Immediately after IL(2) receive N at (2,1) on the first inserted blank. Then archive H with SU(1) and split BC with IL at row 4. No temporary B edit is needed. | The blank records only N. Immediately before the last IL, HBC is still due. After IL both DLLs flush HB. Visiting w+1 and returning before SD(1) in margins 1–2 leaves only H, and CRLF on either B or C emits zero. At width 80 the two omissions total 160 bytes. |

The first case was also run at every possible cut of the 44-byte
edit stream at widths 4 and 80. Splitting after B was restored and
before the final IL completed preserved C on the candidate. A single
feed and cuts outside that window exposed the loss.
The blank-ending case reproduces even with a separate feed for each
operation. It reaches the same ownership check at model.rs:6302. The
pending visible row is the inserted blank in this case and B in the
undo case. Checking H's outstanding edit in both circumstances
recovers the same HBC, BN → HC and CN → HB results. These are two
ways of reaching one P1 defect.

The following cases use the Review 138 Q preparation, generally
80 columns narrowed to 40. The cell comparisons retained identical
displayed text and wrap links. “Preflush” submits the existing bodies
before the final edit.

| Priority | Preparation | Observed result and controls |
| --- | --- | --- |
| P2 · Wide glyph preceding a surviving mark, new | At (2,1) receive TAB, 界 and M, then write SP from the same start. Restore 80. Erase row 1 columns 42–49 or 42–50. Column 49 contains the first half of 界. | Both erases remove the same whole glyph. With 42–49 the candidate puts 42 SP between Q and M. The 42–50 route, the 42–48 then 49 partition and the previous DLL's wide-side routes give 40 SP. Reproduced before and after a preflush. The effective-end check at model.rs:8945 changes the tab-tail decision when the adjacent mark survives. |
| P2 · Erase starting on a wide continuation, new order dependence | At (2,1) receive TAB and 界, then M and 界 from the same start. Restore 80, preflush and erase row 1 columns 49–51 versus 50–51. | Both erases remove the second wide glyph and leave the first 界. Six original tab cells survive. The candidate puts 38 SP between 界 and Y on the first route and six on the second. The previous DLL gives 38 on both wide-side routes. Omitting the second glyph or erasing it at the initial width before any restoration gives six on both DLLs. The submitted-interior check at model.rs:8957 tests the requested start, which can be a leader or a continuation. |
| P2 · Removing a mark and two temporary characters suppresses the revised body | Use Review 153 T5a, preflush and visit 79 then 80. Receive M at (1,49), write TT at (1,48) and erase 48–49. | The preflush submitted seven spaces between T and Y. Erasing the original tab slot directly or after writing just the mark leaves six in all three erase orders. With the temporary TT, the candidate's ascending erase also gives the revised six-space body. Counted and descending erase incorrectly give zero. A subsequent upper CRLF then emits N alone. The previous DLL gives zero on all three trip routes. See model.rs:9017–9027. |
| P2 · Partitioned erase at width 8 | Narrow 8→3, receive TAB and a single T at (2,1), overwrite the same start with T, restore 8 and preflush. Erase row 1 columns 6–8 in one operation or with the split between 6 and 7. | One ECH gives Q + 2 SP + T + 1 SP + Y. Both split orders give four SP after T. Erasing the corresponding narrow cells gives one. The previous DLL gives four on the three wide-side routes. The two-T fixture from Review 154 passes. |
| P2 · Position of the erased mark | Write T at (2,1) and M at (1,38), then clear row 1 and restore 80. Compare a single clear with 1–20 and 21–40 in both orders. | Counted and ascending clear lose all 40 SP before TY. Descending order or restoring width before erasing keeps them. The result holds before and after a preflush on both releases. The candidate now handles marks at 39 and 40 but still gates the anchor on the last two columns at model.rs:8777. Including the surviving continuation when a mark at 38 is erased recovers the expected result in a diagnostic. |
| P2 · The surviving continuation begins with a tab | Receive TAB and T at (2,1) and M at (1,40). Compare the same row clears before submission. | Counted and ascending clear emit TAB + TY as the upper body. Descending order and the restore-first control give 40 SP + TAB + TY. With the tab starting at (2,2), the former give seven SP + TY and the latter give 41 SP + TAB + TY. Both releases reproduce the difference. The tab's output depends on its serialized starting column. See model.rs:8767–8777. |
| P2 · Erasing a temporary wide glyph after a width trip, new | With no preflush, put TAB at (2,36), 界 at (2,38) and M at (3,1). Visit 39 and return to 40, then erase row 2 columns 36–39 with descending one-cell erases and restore 80. | The expected upper body is QMY. The candidate inserts 79 SP before M. Counted erase, ascending order, all three no-trip routes and all six routes on the previous DLL give QMY. Disabling only the exposed-tail branch at model.rs:8999 restores QMY in the diagnostic. |
| P2 · Clearing a received character before a wide glyph | Put K at (2,37), 界 at (2,39), M at (3,1), then preflush. Visit 39 and return to 40, erase columns 37–40 in descending order and restore 80. | Both DLLs give Q + 79 SP + MY. Counted and ascending erase and every no-trip order give Q + 39 SP + MY. An ordinary character and a removed wide glyph must preserve the same surviving mark and spacing across erase order. |

Another partition of the Review 154 restored-tab case still fails
after a preflush. Receive TAB and T, overwrite their start with T,
restore 80 and flush. Visit 79 and return, then erase 41–48 followed
by 49. Both releases give Q + 48 SP + Y. Counted 41–49 on the candidate
or the same forward split without the trip gives the expected QY.

**Decision matrix.** Identify every unsubmitted edit covering the
current part. A restored local change or a submitted blank-row ending
settles only its own state. A live owner in history remains relevant
even when the current row has local bookkeeping. For a cell edit,
resolve the complete glyphs removed, the surviving received spaces,
the remaining tab slots and the positions of surviving marks. Use
the resulting serialized column to decide whether a tab survives as
a tab. Finally compare the whole body with its submitted version and
test the addressed ending independently.

| Condition | Direct flush | First indicated CRLF → flush | Other indicated CRLF → flush |
| --- | --- | --- | --- |
| H is archived and the split leaves B and C subject to H's still-pending edit. An intervening B undo or N on a separate blank has already settled. | HBC | B gives BN → HC | C gives CN → HB |
| Upper body U, lower body B and successor Z are all due. U includes the surviving mark or the tab at its serialized position. | UBZ | U gives UN → BZ | B gives BN → UZ |
| A preflush covered all former bodies. Removing the temporary characters changes U, including a seven-to-six-space change. Both indicated ends are still due. | U | U gives UN → 0 | B gives N → U |
| The final edit restores the submitted body exactly and both indicated ends are still due, as in the repaired Review 154 temporary-glyph control. | 0 | U gives N → 0 | B gives N → 0 |
| The temporary edit was undone before submission and U retains its already recorded end. B and Z remain due. | BZ | U gives 0 → BZ | B gives BN → Z |

All second flushes in these comparisons emitted zero.

**Work per operation**

| Priority | Neighboring workload | Measured result |
| --- | --- | --- |
| S1 · P2 | In the large-gap workload change height to h+1 and back before the last two SD operations. Restore margins 2–3. | At heights 24, 120 and 500 both versions visit 124, 892 and 3,932 rows, versus 28 throughout for a same-size resize. Both return YYYY, then AA!AR, then zero. The height-only path clears the tracked gap rows at model.rs:4560. |
| S2 · P2, new | In the separated-ABC preparation move an outstanding change between two groups nine columns apart. Insert M before the new group's A, erase the former group's A and rewrite it. After one warm-up cycle measure 32 round trips. | At widths 30, 150 and 450 the candidate makes 2,016, 9,696 and 28,896 comparisons. The previous version takes 576 throughout, and the candidate's ordinary-character control takes 352 throughout. The format-input path at model.rs:5448 leaves the edited column out of the candidate list and forces the scan at model.rs:2070. At width 450 the median public Release DLL feed time across nine runs with alternating version order rose from 3.161 ms to 5.374 ms. The complete recorded text contains one M and matches between releases. The next flush is empty. |
| S3 · P2 | Use the Review 154 retention case with a limit of n+16 rows. The one-row eviction now removes the first P row. | At n=100 and 500 the subsequent SD visits 100 and 500 history rows, versus 17 at both sizes without SU. Both public releases submit four P bytes on SU, four Z bytes on SD, the same remaining P body on flush and zero on the next flush. The saved boundary is dropped when its first row is evicted at history.rs:378. |
| S4 · P2 | Prepare width 2w→w, receive TAB and T at (2,w−3), preflush, clear row 1 and issue ECH(1) at (1,w−1) 64 times. | The tab-prefix test at model.rs:8769 still visits 1,024, 4,864 and 20,224 cells at widths 20, 80 and 320. With the tab at column 1 it visits zero. Both releases return the same final bytes and a second flush is empty. |
| S4 · P2, two inserted characters | Starting from the previous review's single-character insertion, insert !! at column w−2 and erase both with ECH(2). | Over 32 repetitions both versions visit 576, 2,496, 10,176 and 20,416 previously erased cells at widths 20, 80, 320 and 640. A single inserted character gives zero visits at all widths on the candidate. The preservation check at model.rs:5515 applies only when the live count is zero. Both public DLLs emit Y and then zero. |
| S6 · P2 | Save the cursor with CSI s after the width trip and before setting the margins. Compare with ESC 7 from the preceding review. | At heights 24, 120 and 500 CSI s leads to 35, 227 and 987 visits on the candidate. ESC 7 and CSI 5 n now give 11 throughout. Both DLLs retire VVVV, flush AAAABBBBCCC+ and then flush zero. See model.rs:5315. |
| S7 · P2 | Start at width 3w and narrow to w at height 56. Put 界 at the right margin of physical rows 2 and 3 and preflush. Alternate 64 one-cell erases at column 1 between those rows. | At w=40, 80 and 320 the new margin lookup visits 2,432, 4,992 and 20,352 cells. Keeping all 64 erases on one row gives 38, 78 and 318. The one-entry cache is overwritten on every change of row at model.rs:8824–8834. The operations and both flushes emit zero on both public DLLs, with and without a width trip. |

The earlier S1 insertion/deletion routes now stay at 28 visits across
the tested heights. The ordinary S2 interior-edit route stays at 1,088
comparisons across the tested widths. All six S5 patterns remained
bounded. No breach of a documented repository coding rule was found.
One maintenance concern is visible in S6. Two forms of saving the cursor
invalidate different row information in the input dispatch despite
preserving the same recording state.

The Windows Rust Release suite passed 604 tests. The Core suite and the
App native UTF-8 baseline passed. Public ABI suites r126–r155 passed,
as did the original 24 acceptance paths, 52 extra scroll controls and
the 24 history, 684 receive-boundary and 207 cell paths above. Running
the previous 171 paths at the public preflight estimate covered 3,648
feed and 840 resize calls. The 14 source hashes, native DLL and three
bundled DLLs matched the manifest. The supplied App, Core.Tests and
App.Tests Release build logs each report zero warnings and errors.

#### Review 156 — Submission across a partial scroll and equivalent cell erases

Windows x64 Release `B504BAD0` was compared with `8AF5FD27`. All
explicit Review 155 history and cell expectations passed. Coordinates
below are one-based. A letter naming a full row stands for that letter
repeated to the screen width. N is a received CRLF, M is U+FEFF and
SP is one ASCII space. Direct flush and each addressed CRLF start with
a fresh copy of the prepared state.

| Priority | Steps | Public ABI result |
| --- | --- | --- |
| P1, new | Record full rows ABCD and N. Change the first B to +, insert a line at row 3, erase rows 2 and 4 from column 1, scroll up two rows over the full screen, then insert a line at row 3. Visit width w+1, return to w and scroll down three rows in margins 1–3. | D stays on screen row 4 throughout the partial scroll. A direct flush immediately before the scroll yields AD. After it, the candidate gives A alone, and CRLF on D gives zero followed by A. The scroll itself emits zero. The old DLL and the candidate without the width trip give AD, or DN followed by A. Reproduced at 4 and 80 columns and with a trip through w−1. |
| P1, both releases | Record ABC and N. Change the first B to +, insert two lines at row 2, erase row 4 and change the last cell of row 5 to * to form C′. Scroll up three full-screen rows and insert a line at row 2. Scroll down two rows in margins 1–2, which contain only blanks. | Immediately before the partial scroll the direct flush yields AC′ and CRLF on row 3 yields C′N followed by A. After that scroll the direct flush yields C′ alone and CRLF on row 3 leaves zero. A width trip before scrolling preserves A. Reproduced at 4 and 80 columns. Both bodies lie outside the displaced blanks. |
| P2, both releases | Record ABC and N, edit B, insert two rows at row 3, then erase the whole of row 2 and row 1. Directly flush, or address C and receive CRLF. | The upper part contains only erased cells. It has no body bytes. Without a resize the direct flush inserts w spaces ahead of C, while the addressed CRLF gives CN and the next flush is empty. A width trip in either direction gives C on direct flush. Reproduced at 4 and 80 columns. |

The first P1 reaches the archived-owner shortcut during the second
insertion at model.rs:6315. The subsequent scroll selects the unaffected
D as a restored neighbor at model.rs:5925. Disabling either decision
in isolation restored AD in a diagnostic. The second P1 shows that an
archived body can also lose eligibility when its visible neighbor remains
due. Skipping displacement preparation at model.rs:6032 only during that
last scroll restored AC′. Suppressing the prefix-restoration operation
alone left the omission in place.

The next cases start from the Review 138 Q preparation at 80 columns
narrowed to 40. Equivalent operations produced the same displayed
content and wrap links. Each stated difference was visible at the
public recording interface.

| Priority | Changed condition | Result and control |
| --- | --- | --- |
| P2, new | Receive TAB, 界 and M at (2,1), then SP at the same start. Restore 80. Erase 41–49 in one operation, or split the range after 41. | Counted or ascending erase gives 42 SP between Q and M. Descending gives zero on the candidate. The previous DLL gives 42 in every order. Erasing the equivalent narrow range 1–9 before restoring also gives 42. The separate Review 155 expectation of 40 for an erase starting at 42 still passes. In a diagnostic the descending path recovered 42 when it skipped the promoted-suffix update at model.rs:9075. |
| P2 | Receive TAB and 界 at (2,1), then M and 界 at the same start. Restore 80, preflush, and erase 49–51 in one operation or as 49–50 and the empty cell 51. | A single operation correctly keeps six original tab slots after the surviving 界. Both split orders give 38 spaces. Narrow erases 9–10, 9–11 and 10–11 give six on both releases. Including the trailing empty cell changes the short-wrap test at model.rs:8938. |
| P2 | After preflushing the Review 155 seven-space tab body and visiting 79 then 80 columns, write TT at (1,48) and erase 48–49. Omit the temporary M. | The candidate's ascending erase gives no revised body and upper CRLF gives N alone. Counted and descending erase give the six-space body. Erasing the same slots without writing TT first gives six in every order. At model.rs:9050 the two individual erases separate removal of the clipped tab cell from removal of the final T. |
| P2 | Receive SP then T at (2,1) and M at (1,38). Clear row 1 and restore 80. | Counted and ascending erase leave one SP before TY. Descending erase and restoring width before erasing leave 41, including the received SP. Both releases reproduce the discrepancy before and after a preflush. The test at model.rs:8792 reads the first occupied cell, which can be a space with a surviving T farther right. |
| P2 | Receive TAB at (2,36), 界 at (2,38) and M at (3,2). Visit 39 and return to 40, erase 36–39 in descending order and restore 80. | Expected upper body QYM. Both releases insert 79 SP between Q and Y. All no-trip orders and counted or ascending erase after the trip give QYM. Disabling the exposed-tail branch at model.rs:9025 in a diagnostic recovers QYM. The continuation-mark check at model.rs:8922 sees only a mark at column 1. |
| P2 | Receive SP at (2,37), 界 at (2,39) and M at (3,1), then preflush. Erase 37–40. | With or without a width trip, ascending erase removes all 39 SP between Q and MY. Counted and descending erase preserve them. The margin glyph is still present when the ascending sequence processes the earlier space. Preserving the preceding padding at that step at model.rs:9109 restores 39 in a diagnostic. With K instead of SP and M moved to (3,2), the descending trip path emits 79 SP before YM in place of 39. |

**Decision matrix**

First resolve which parts remain eligible after displacement. Submitting or
retiring a row affects the parts it covers. Keep the body and ending state
of every other part. For cell edits, expand each range to complete glyphs,
then resolve the surviving tab slots, explicit spaces, format marks and
visible characters on the continuation. A leading received space can be
followed by a character whose column still needs preserving. A format mark
can follow an existing character away from column 1. Determine the revised
body from those survivors and compare it with the submitted body. Apply
the addressed ending independently.

| State at the next operation | Direct flush | First addressed CRLF → flush | Other addressed CRLF → flush |
| --- | --- | --- | --- |
| A is archived and still due. The other due part stays on screen outside the scroll. | AD or AC′ | D gives DN → A, or C′ gives C′N → A | A is in scrollback and cannot be addressed by cursor position. |
| The upper part contains only erased tail cells, with no received space, tab or surviving character needing its column. C on the separate lower part is due. | C | C gives CN → 0 | No upper body bytes are pending. |
| Upper body U, lower B and successor Z are due. For the SP + T case U has 41 SP before TY. For the pending margin case U is QYM. | UBZ | U gives UN → BZ | B gives BN → UZ |
| A preflush submitted all prior bodies. An erase changes only U, including loss of one of seven tab slots. Both addressed ends are available. | U | U gives UN → 0 | B gives N → U |
| Prior bodies are submitted and the edit restores the covered body exactly. Both ends remain available. | 0 | U gives N → 0 | B gives N → 0 |

Every tested second flush was empty.

**Work per operation**

| Priority | Tested condition | Observation |
| --- | --- | --- |
| S4, P2, new | Narrow a 2w screen to w and restore 2w. ECH(1) at (2,1), put T at (2,w−3), preflush and clear row 1. Alternate V and T at the same location 64 times, each time followed by ECH(1) at (1,w−1). | The search at model.rs:8776 examines 1,088, 4,928 and 20,288 cells for w=20, 80 and 320. The previous DLL's corresponding source and the unchanged-T control have zero visits. Both releases give the same bytes. At w=500 the count grows to 31,808. The measured public feed times at that size were close (2.54 ms previous and 2.61 ms candidate). |
| S1, P2 | After the large insertion, make a width trip 4→5→4 before two down-scrolls. | Heights 24, 120 and 500 cost 35, 227 and 987 row visits on both releases. The repaired height-only trip stays at 28. |
| S3, P2 | With retention n+16, scroll up a second time so two leading rows of the retained P prefix have retired before the down-scroll. | At n=100 and 500 the candidate visits 99 and 499 rows, compared with 7 and 7 after one eviction. With 10,000 rows the candidate's final public SD medians were 1.759 ms after two versus 0.041 ms after one. |
| S4, P2 | Insert a cell with ICH, write !, then erase it. | Both releases revisit 20,448 cells at width 640. The repaired insert-mode route revisits zero. Its insertion code updates the erased-prefix count at model.rs:5528. The explicit ICH call at model.rs:8445 also shifts the cells. |
| S6, P2 | Separate the search in restored split coverage from the owner check after the large insertion. | Without intervening input, the search at model.rs:6161 visits 12, 108 and 488 rows at heights 24, 120 and 500. A two-row insertion takes two visits at each height. The two cursor-save forms now agree on the owner check. |
| S7, P2 | Start at 3w, narrow to w, write 界 at the right margin on each of rows 2 and 3, then V at column 1 on both rows, and preflush. Alternate 64 one-cell erases at column 2 between the rows. | The candidate's margin lookup visits 2,432, 4,992 and 20,352 cells at widths 40, 80 and 320. Without V the visits fall to 76, 156 and 636. A second graphic prevents the row from remembering it has a sole graphic, so the single entry at model.rs:8840 is replaced on every change of row. Both public releases emit zero during the erases and at both flushes, with and without a width trip. |

The S2 controls (nine edit patterns, two distances, three widths) and S5
controls (six patterns, four widths) remained bounded. Standards review
found no documented rule violation. The two insertion paths' differing
erased-prefix updates are a maintainability finding.

The Windows Rust Release suite passed 604 tests. The Core suite and App
native UTF-8 baseline passed in the normal Windows user environment. ABI
suites r126–r155 and the 24 original acceptance paths passed. The preceding
two rounds' directed suites passed 24 and 24 history paths, 684 and 984
receive-boundary paths, and 207 and 141 cell-edit paths. All 14 source
hashes and the candidate plus three packaged DLLs matched the manifest.
The supplied logs for the three Release builds reported zero warnings and
zero errors.

#### Review 157 — Retiring independent rows and repeating an erase

The candidate Windows x64 Release DLL was `5FAE8305` and the previous
DLL was `B504BAD0`. The two specific Review 156 omissions and its erased
upper-row case passed at widths 4 and 80, with and without the one-column
width trips. Its 174 cell-edit submission paths also passed. The cases
below use normal-screen Text through the public ABI. Coordinates are
one-based. A capital letter naming a whole scroll-test row stands for
that letter repeated to the screen width. C′ is C with its last cell
replaced by *. N denotes a received CRLF and M denotes U+FEFF. Each
flush and addressed CRLF comparison starts in a fresh session.

| Priority | Preparation and operation | Observed result and controls |
| --- | --- | --- |
| P1, both releases | Use the preceding review's AC′ preparation: record ABC and N, edit the first B, insert two rows at row 2, erase row 4, change the last C to *, scroll up three rows, then insert one row at row 2. With A in history and C′ on row 3, scroll up one row in margins 1–2. | Only an empty row retires. Before the scroll the direct flush gives AC′, or C′ gives C′N followed by A. The scroll emits zero. After it, the direct flush gives only C′, and C′N leaves nothing to flush. The fixed downward scroll over the empty rows preserves A. Putting q on row 2 and scrolling down two rows produces q at retirement but also loses A. Scrolling down one row instead retires the same q and preserves A. A received ASCII space in the retiring row can also expose the loss. Confirmed at 4 and 80 columns. |
| P1, both releases | Record ABC and N, edit B, insert two rows at row 3, then erase rows 2 and 1. Visit w+1 and return to w. C now occupies row 4. Scroll up one row in the blank margins 1–2. | Before the scroll, the direct flush gives C and CRLF on row 4 gives CN. The scroll emits zero. After it, both the direct flush and CRLF on the unchanged row give zero. The two-row downward scroll in the same region can also lose C. At 80 columns both the 80-byte body and its received ending disappear. |
| P2, both releases | Use the preceding ABCD preparation just before its width trip and final scroll. Write x on the independent row 2 and send CRLF there. Return to the same row without editing and send CRLF again, or directly flush after the first CRLF. D is on row 4 and A is in history. | The first CRLF gives xN. The second also gives xN, and a direct flush after the first gives AxD on the candidate, duplicating x. A fresh run that submits D first gives DN, then xN, then A. Direct flush before either CRLF gives AxD and leaves only the two endings due. Tested at 4 and 80 columns. |

In the erased-upper-row case, the same C can lose its inherited
eligibility without any scroll. After the width trip, change the first
C to $ and immediately restore it to C before submission. A and B
remain erased. The local change and its undo emit zero, but the direct
flush and the first CRLF on C also give zero on both DLLs. Omitting the
temporary change yields C or CN. A diagnostic that preserved the
surviving owner's eligibility when an empty row was removed at
model.rs:6076 restored CN in the scroll case. For the AC′ case with
written text in the retiring region, isolating the all-rows-empty
test at model.rs:7446 restored A while still retiring the written byte.
For the duplicate on row x, suppressing the reset at model.rs:7578
only on that row after the first xN restored both the zero-byte repeated
CRLF and AD on the immediate flush. Other rows kept their normal
submission behavior in that diagnostic.

Cell-edit cases use the earlier Q preparation at 80 columns narrowed to
40. “Preflush” submits all outstanding bodies before the tested edits.
The alternatives below agree on the displayed cells and soft-wrap links.

| Priority | Preparation and operation | Observed result and controls |
| --- | --- | --- |
| P2, new | Use the T5a preflushed seven-space tab body, write 界 at (1,48) and erase 48–49 twice. No write, resize or submission intervenes. | One erase gives the accepted upper body Q + 39 SP + T + 39 SP + Y. The second identical erase reduces the last gap to six spaces on the candidate. The previous DLL retains 39. The same candidate result follows a leader erase and then a continuation erase. Disabling the erased-clipped-slot condition at model.rs:9105 restores 39. |
| P2, both releases | In the same tab preparation, visit 79 then 80 columns and write TT at (1,48). Extend the erase one column to the left, to 47–49. | The direct flush must yield Q + 39 SP + T + 5 SP + Y. Erasing 47–48 and then 49 gives zero and upper CRLF emits N alone. A single erase, the reverse partition, omitting the trip or erasing the tab cells without TT gives the revised body. The cleared slot is beyond the shortened end tested at model.rs:9103. |
| P2, both releases | At (2,1) receive TAB, 界 and M, overwrite the start with T, restore 80, then erase 42–50. In a separate preparation receive TAB and 界, then M and 界 at the same start. Restore 80 without preflushing and erase 49–51. | In the first case the counted erase loses two spaces between T and M that survive both partitions and narrow erase 2–10. This reproduces with and without a preflush. In the second, six surviving tab cells after the first 界 become 38 spaces on every wide-side erase order. Erasing 9–11 before widening keeps six. The decisions are at model.rs:9130 and model.rs:8977 respectively. |
| P2, both releases | Receive one SP at (2,1) and M at (1,38). Clear row 1, then restore 80. Repeat with SP followed by TAB at (2,1). | For SP alone, a counted or ascending clear gives one space before Y. Descending clear and restoring 80 before the clear give 41. With SP then TAB before submission the corresponding prefixes are one SP + TAB and 41 SP + TAB. After preflush, a direct flush of that revision has 8 spaces instead of 48. An addressed lower CRLF resets the file column and the correct subsequent upper flush then uses 41 SP + TAB. A mark alone on the continuation gives MY in all compared orders. Isolating the continuation test at model.rs:8801 recovers the expected prefixes. |
| P2, both releases | Put SP at (2,37), 界 at (2,39) and J at (3,1). Preflush, erase 37–40, then restore 80. | A narrow ascending erase gives Q + 40 SP + J. Counted, descending and restore-first erase give Q + 79 SP + J. Placing J at the same location without the temporary glyphs also gives 79. In the related marked preparation put TAB at (2,36), 界 at (2,38) and M at (3,1) and preflush. Counted and descending erases of 36–39 insert 39 spaces before M, while ascending and restore-first give QMY. The previously tested pending marked case passes. |

**Decision matrix**

Determine the surviving owners and the actual set of rows leaving
retention before changing split coverage. Emit only the eligible body
spans in the retiring set. Submitting one of those spans preserves
unrelated bodies still in history or on screen. A scroll cannot submit a
received ending on a row outside its margins. For cell erases, compare
the full resulting body, expanding a touched full-width glyph and keeping
the surviving tab slots, received spaces and mark positions. Repeating
an erase over cells that are already empty preserves the first result.
Evaluate the addressed end separately; serialize a surviving TAB at the
actual file column after any preceding output.

| Condition | Scroll or erase itself | Direct flush | Addressed CRLF → flush |
| --- | --- | --- | --- |
| A and C′ are due outside the scrolling region; only blank rows retire. | 0 | AC′ | C′ gives C′N → A |
| The same two bodies are due, and an independent row containing q or one received SP retires. | q or one SP | AC′ | C′ gives C′N → A |
| The upper rows have been erased. Only C and its end are due. Empty rows scroll elsewhere, or a later local edit on C is fully undone before submission. | 0 | C | C gives CN → 0 |
| Independent x, archived A and visible D are due. First submit xN on its own row. | — | AD after xN | Revisiting x gives 0 → AD. Addressing D gives DN → A. |
| U, B and Z are all due after the cell edit. | 0 | UBZ | U gives UN → BZ; B gives BN → UZ |
| Prior bodies were flushed; the erase changes only U. Both ends remain available. | 0 | U | U gives UN → 0; B gives N → U |
| A temporary edit fully restores a previously covered U before any of that edit was submitted. No other bodies are due. | 0 | 0 | U gives N → 0 if its end was pending, or 0 → 0 if also finalized. |

The last two rows use U for the final upper body, B for the lower
body and Z for the successor. Each emission uses its own starting file
column. All second flushes in the reported comparisons were empty.

**Work per operation**

| Priority | Measured workload | Candidate and comparison |
| --- | --- | --- |
| S4, P2, new | In the restored 2w-wide continuation workload, keep a received SP at (2,1) and T at (2,w−3). Alternate SP and V at (2,w−2), followed each time by a one-cell erase at (1,w−1), for 64 iterations. | The first occupied and first non-space positions stay fixed. At w=20, 80 and 320 the candidate inspects 1,152, 4,992 and 20,352 cells; the previous version inspects 64 at every width. The scans are at model.rs:8782–8784. At w=500, the public DLL medians over 17 runs with alternating version order were 0.432 ms previous and 0.662 ms candidate. Recorded bytes agree. |
| S7, P2, new | At narrow width w put 界 at the right margin of rows 2 and 3, then V in column 4 of each. Preflush, make the one-column width trip and repeatedly erase only (2,1). | Even after warm-up the 64 identical erases inspect 2,240, 4,800 and 20,160 cells at w=40, 80 and 320. The previous version inspects zero. The lookup at model.rs:8881 stores the result only in the later branch at model.rs:8895, which this erase misses. At w=320 the public medians were 0.270 ms previous and 0.299 ms candidate; both final flushes are empty. |

Two earlier performance issues also have neighboring paths with width-
or height-dependent work. Following DCH with ICH, a write and an erase
revisits 20,448 cells over 32 rounds at width 640; ICH without DCH gives
zero. An intervening cursor-hide or application-keypad command makes the
scroll-owner search visit 35, 227 and 987 rows at heights 24, 120 and
500, compared with 11 at each height without the command. Both releases
exhibit these differences and their public output agrees.

The earlier S1–S7 workloads passed, including the S2 and S5 variants.
Standards review found no documented rule violation. The reflow path at
model.rs:4813 updates the inserted-gap bitset and its oldest row ID
directly, while the scroll path at model.rs:5895 clears the bit directly.
Owning those two updates in InsertedGaps would keep their invariant in
one place.
The normal Windows Rust Release suite passed 606 tests. The Core suite,
the App native UTF-8 baseline, ABI suites r126–r155 and all 24 original
acceptance paths passed. The prior focused suites passed as well. All
14 source hashes and the release DLL plus three packaged copies matched
the manifest. The supplied logs for the three Release builds report zero
warnings and errors.

#### Review 158 — Retiring, moving and revisiting recorded rows

The Windows x64 Release candidate was `4E2BB4D4`, compared with
`5FAE8305` against the same public ABI. All 30 scroll checks and 144
cell-edit checks from the Review 157 fix passed. The following cases use
its AC′, ABCD and Q preparations, with one-based coordinates. A letter
in a scroll example names a whole width of that letter. C′ ends with *
instead of the last C. N is a received CRLF, SP is one ASCII space and
M is U+FEFF. Each alternative submission starts in a fresh session.

| Priority | Preparation and operation | Actual output and control |
| --- | --- | --- |
| P1, both releases | In the AC′ preparation, put q on row 1 and scroll up one row in margins 1–2. A is in history and C′ is on row 3. | The scroll correctly emits q, but a direct flush gives only C′. Addressing C′ gives C′N followed by zero. A should survive both paths. Scrolling down two rows to retire the same q also loses A. The candidate preserves A when q starts on row 2 and the two-row scroll retires it. The empty-owner check at model.rs:7319 distinguishes these positions. |
| P1, both releases | In the erased-upper-row preparation, visit w−1 and return to w. C is on row 4. Scroll down one row within empty margins 1–3. Alternatively, leave the rows in place, change the first C to $ and restore it to C. | Both alternatives emit zero, then both direct flush and CRLF on C give zero, losing C and its ending. Before either operation they give C and CN respectively. The candidate preserves C on the opposite width trip. A diagnostic retaining the split eligibility at reflow.rs:1152 restored C and CN in both cases. |
| P2, both releases | In the ABCD preparation submit xN on row 2. Scroll down one row in margins 1–2 to retire x, or up one row in the same margins to move x. | Retirement emits x again. Movement emits zero immediately but the next flush gives AxD instead of AD. Revisiting the moved x gives xN again. After submitting DN first, the flush gives Ax instead of A. Preserving x's existing submission across replay at model.rs:7622 removes the duplicate on retirement. |
| P2, new on the AC′ path | Address the unchanged empty row 1 in the AC′ preparation with CRLF three times. | The candidate gives N, zero, N. The previous release, an ordinary empty row, and row 2 of the candidate give N, zero, zero. The next four visits are empty. Suppressing the replay reset at model.rs:7622 during the second visit restores the expected sequence and preserves AC′. Both DLLs also duplicate the third ending on empty row 2 of the ABCD preparation. |

The four scroll observations were reproduced at widths 4 and 80. The
cell cases below use the Q preparation narrowed from 80 to 40 columns.
For T3 and T5, restore width 80 before the stated erases. All paired
erase paths agree on the final displayed cells and soft-wrap links.

| Priority | Preparation and operation | Actual output and control |
| --- | --- | --- |
| T5, P2, new | Write T then TAB at the same position (2,1). Restore width, write TT at (1,48), then erase columns 48, 49 and 50 in ascending order. No preflush. | The first T, at restored column 41, survives. The candidate writes 39 spaces between it and Y. Six tab slots remain. A counted erase of 48–50, descending erases, the previous DLL's ascending erases, and the control omitting TT all give six. Isolating the revision guard at model.rs:9162 restores six on the candidate. |
| T5, P2, both releases | With seven tab slots after T already flushed, visit 79 columns and return to 80. Write 界 at (1,49), erase the last tab slot at 48, then erase the glyph at 49–50. | The changed upper body disappears. Direct flush gives zero and CRLF on the upper body gives only N. A single erase over 48–50, glyph-first erasure or omitting the transient glyph gives the revised upper body with six slots. A diagnostic retaining the shortened tab endpoint at model.rs:9165 restored that body. |
| T3, P2, both releases | Write TAB, 界 and M starting at (2,1), then write T at (2,1). After restoring width, erase M at 51 before the glyph at 49–50. | The upper body contains 39 spaces between T and Y instead of the seven surviving tab slots. The candidate's counted and ascending paths give seven, as does erasing at width 40 on both releases. This holds with and without preflush. Preserving the short wrap while removing the glyph at model.rs:9031 restores seven. |
| T6, P2, both releases | Write SP then T starting at (2,39), and M at (1,38). Erase row 1 columns 1–40, then restore width. | A counted erase and the 1–37 then 38–40 split yield 39 spaces before TY. The reverse split and restoring width before the same erase give 79, placing the surviving T in column 80. The same holds with preflush. Retaining the anchored width at model.rs:8847 on completion restores 79 for every erase order in this fixture. |
| T7, P2, new on the counted path | Write TAB at (2,37), 界 at (2,39) and M followed by J at (3,1). Erase row 2 columns 37–40 in one operation, then restore width. | The candidate gives Q, 40 spaces, M, J. The previous DLL, restoring width before erasing, and placing M and J without the transient TAB and glyph give 79 spaces. The same counted-path regression occurs with and without preflush. Suppressing the preceding row's padding change at model.rs:8854 restores 79 on this path. |

**Decision matrix**

Determine which logical row moves or leaves retention, then consult its
body coverage and ending independently. For a cell edit, expand a touched
wide glyph to both cells. Reconcile the final received characters,
surviving tab slots, mark positions and continuation column against the
last submitted body. This comparison also applies after a previously
occupied cell has become empty. The erase order and the presence of an
intermediate resize are interchangeable when their final content,
positions, prior submissions and wrap links agree.

| State before submission | Edit, movement or retirement | Direct flush afterward | Addressed CRLF, then flush |
| --- | --- | --- | --- |
| A is archived and C′ remains visible. An independent unsubmitted q leaves retention. | q | AC′ | On C′, C′N → A |
| Only C and its ending remain due outside the region. Empty rows leave. | 0 | C | On C, CN → 0 |
| Independent x and its ending were submitted. A and D remain due. | 0 whether x moves or retires | AD | On D, DN → A. On moved x, 0 → AD. |
| An unchanged empty row still owns its ending. A and C′ remain due elsewhere. | 0 on positioning | AC′ if flushed before CRLF | On the empty row, N once, then 0 on every revisit. The subsequent flush gives AC′. |
| Upper U, lower B and successor Z remain due after the erase. | 0 | UBZ | On U, UN → BZ. On B, BN → UZ. |
| All bodies were previously flushed. The final edit changes only U, and both ends remain available. | 0 | U | On U, UN → 0. On B, N → U. |
| An edit restores a covered body exactly, and no other body is due. | 0 | 0 | N once if that row's end is pending, otherwise 0. The following flush is empty. |

For T3 and T5, U is Q + 39 SP + T + k SP + Y. Removing only the
temporary glyph and mark leaves k = 7. Erasing the last surviving tab
slot as well leaves k = 6. For the T6 example U is 79 SP + TY. For T7
it is Q + 79 SP + M + J. The addressed upper and lower rows and the
direct path were checked independently. Second flushes were empty.

**Work per operation**

| Priority | Workload | Measured result |
| --- | --- | --- |
| P2, new | On a fresh hard row, receive TAB and SGR 41. At column w−1 write ! and erase it, 64 times. The tab is far to the left. | At widths 20, 80, 320 and 640 the candidate examines 1,408, 9,088, 39,808 and 80,768 cells. The previous DLL's instrumented build examines 128 at every width. The shortened-tab search at model.rs:9163 precedes the check for an eligible wrap. At width 640, alternating the official DLLs over 21 samples each gives median 1.641 ms previous and 1.916 ms candidate. Edits emit zero, flush emits TAB and the next flush is empty. |
| S4, P2, both releases | Alternate a write and a one-cell erase to the right of the first received SP and first non-space character in the continuation. Follow each with a one-cell erase on the upper row. | At widths 20, 80 and 320 the candidate examines 576, 2,496 and 10,176 cells across 64 erases. The two leading positions stay fixed. The continuation revision cache is at model.rs:8826. |
| S7, P2, both releases | Keep the right-margin wide glyph fixed. Alternate ! and V in column 4 before erasing column 1. | At widths 40, 80 and 320 both builds examine 2,240, 4,800 and 20,160 cells across 64 erases. Writing the same V each time on the candidate avoids the scan. |
| S6, P2, both releases | Change only the cursor style before scrolling the inserted gap. | At heights 24, 120 and 500 the owner search visits 35, 227 and 987 rows. Omitting the style change gives 11 at every height. Emitted bytes agree. The command classification at model.rs:9694 also invalidates the gap for a charset selection and for setting a tab stop. |

The previous DCH–ICH–write–erase performance case now has zero cell
inspections at widths 20 through 640. The prior S1–S7 controls passed.
The normal Rust Release suite passed all 610 tests. The Core suite,
App native UTF-8 baseline, 24 original acceptance paths, ABI suites
r126–r155 and the previous focused suites passed. The 14 source hashes
and the candidate plus three packaged DLLs match the manifest. The
three supplied Release build logs report zero warnings and errors.

#### Review 159 — Undo, row ownership and repeat erasure

The Windows x64 Release DLLs were `37A8B4C1` (candidate) and `4E2BB4D4`
(previous). All 58 scroll checks and 159 cell-edit checks for the Review
158 fixes passed on the candidate. The original four performance
workloads also passed. Coordinates below are one-based. N denotes a
received CRLF, M denotes U+FEFF and SP denotes one ASCII space.

| Priority | Public ABI reproduction | Result and control |
| --- | --- | --- |
| P1, both | Use the erased-upper-row preparation without a width trip. Erase the entire remaining C on row 5, scroll once in either direction within the blank margins 1–2, then write back the original C on row 5. | The edits and scroll emit zero. The direct flush and a fresh addressed CRLF both emit zero. Leaving one C intact, restoring C before the scroll or performing the entire edit after the scroll all give C and CN. The pending revision already existed before the temporary edit. Preserving its owner when the empty rows are displaced at model.rs:6066 restored C and CN at widths 4 and 80. |
| P2, both | In the AC′ preparation, write x on row 2, submit xN there, then scroll up one row within margins 1–2. | The next flush gives AxC′ instead of AC′. Addressing the moved x gives xN again. Addressing C′ first gives C′N and then Ax instead of A. Receiving CRLF on empty row 1 in place of the scroll also reopens x. Keeping x's own snapshot at model.rs:7533 restored the expected bytes. The ABCD case exercised in the preceding review now passes. |
| P2, both | In the ABCD preparation submit xN on row 2, erase x with ECH(1), then address the now-empty row twice with CRLF. | Directly after the erase the two received endings give zero, then N. A flush before the first CRLF yields AD, then the two endings give N, zero. The first CRLF on the edited row is due under either submission order. Preserving the changed snapshot across replay at model.rs:7631 restores the order. |
| T5, P2, new | In the previous T5 preparation restore 80 columns without preflushing or taking another width trip. Write 界T at (1,48). Erase columns 48–49, then column 50. Repeat the erase of column 50 before submission. | Both versions produce Q + 39 SP + T + 39 SP + Y before the repeat. The candidate shortens the second gap to six spaces on the repeat. The previous DLL retains 39. The extra erase changes neither the visible cells nor the wrap links. Disabling the unchanged-revision exception at model.rs:9216 restores 39. |
| T5, P2, both | Preflush the seven tab slots, visit 79 columns and return to 80. Write 界 at 50–51. Erase slot 48, then the glyph. | The whole revised upper body is lost. A direct flush gives zero and the upper CRLF gives only N. One erase over 48–51, glyph-first erasure, and omission of the temporary glyph all give the expected six-slot body. The equality at model.rs:9222 misses the intervening empty slot. In the pending-body variant, placing the glyph at 49–50 and making the width trip before erasing gives 39 spaces instead of six. Moving the width trip after the erase gives six. This variant takes the exposed-tail branch at model.rs:9183. |
| T3, P2, both | At width 40 write TAB, 界 and M starting at (2,1), then T at (2,1). Restore 80 columns, with the bodies pending. Erase columns 42–50 twice. | One erase leaves two spaces between T and M. The second removes both spaces from the Text body while the display and M retain their positions. A descending split or an erase before restoring width preserves the two spaces. Requiring a content revision before the promoted-suffix update at model.rs:9252 preserves them on the repeat. |
| T6, P2, both | Narrow the Q preparation from 12 to 6. Put T at (2,6), M at (1,6), then erase the first row and restore width. | Erasing 4–6 followed by 1–3 gives 11 spaces before TY. A full-row erase or 1–3 followed by 4–6 gives five, as required by the existing full-row assertion in lib.rs:6785. At 80→40 the corresponding counts are 79 and 39. With and without preflush, restoring the short width when the full erase completes at model.rs:8915 equalizes the paths in the diagnostic. |
| T7, P2, both | At width 40 write TAB at (2,36), 界 at (2,38), and MJ at (3,1). Restore width 80, then erase the former TAB and glyph at columns 76–79. | The upper body is QMJ. The candidate's narrow-width erases, and placing MJ at the same position without the transient TAB or glyph, give Q + 79 SP + MJ. Both DLLs omit the 79 spaces on the restore-first path. Bypassing the padding update at model.rs:9228 for that erase restores the 79 spaces. A related unmarked case with TAB at (2,34), 界 at (2,36) and J at (3,1) yields 78 spaces for individual erases and 79 for a counted erase of 34–37. |

**Decision matrix**

Use the state immediately before an edit to determine what the affected
logical row still owes. An edit that is undone before submission restores
that state, including an inherited pending body. Movement preserves the
submission of the row it moves. An independently edited body has its own
ending even when its new text is empty. For a cell erase, compare the
surviving tab slots, text, marks and their recording positions. A repeat
that removes no additional item preserves that result. A width change
alone submits no bytes.

| Condition | Edit or scroll | Direct flush | Addressed CRLF, then flush |
| --- | --- | --- | --- |
| C and its ending were already due. A temporary erase is undone before any part is submitted. | 0 | C | On C, CN → 0 |
| Independent xN was submitted and x subsequently moved. A and C′ remain due. | 0 | AC′ | On x, 0 → AC′. On C′, C′N → A. |
| Submitted x is edited to an empty body. A and D remain due. | 0 | AD | On the empty row, N → AD. Each subsequent unchanged visit gives 0. Flushing AD first still leaves the first N due. |
| U, B and Z are pending after an erase. | 0 | UBZ | On U, UN → BZ. On B, BN → UZ. |
| All bodies were flushed. Only U changed after that submission, and both ends are open. | 0 | U | On U, UN → 0. On B, N → U. |
| The body is covered and the erase is repeated over empty cells without changing any surviving item. | 0 | 0 when no other body is due | Only an open end gives N. A previously submitted end gives 0. |

The repeated T5 erase preserves the already exposed 39-space span. The
separate T5 edit that removes one of seven tab slots leaves six. T3
preserves the two spaces before the surviving mark. In T6, T retains
its position on the short body with no received leading space. In T7,
the addressed J anchors its position after the two narrow fragments,
and the mark stays immediately before it. Each direct flush and each
addressed CRLF was tested in a separate session. Second flushes were
empty in the reported cell cases.

**Work per operation**

| Priority | Change or control | Observed cost |
| --- | --- | --- |
| P2, new | Narrow 2w to w. Place V at (2,w−1) and M followed by J at (3,1). Preflush, then erase the already empty (2,3) 64 times. | The candidate scans 1,216, 5,056 and 20,416 cells at w = 20, 80 and 320. The previous version scans zero. The full-row content check at model.rs:8889 runs even though V survives every erase. At w = 500 the median of 31 alternating pairs on the public DLLs was 0.251 ms previous and 0.300 ms candidate. All erases and both final flushes emit zero. |
| P2, both | Repeat the red-background TAB workload on a soft-wrapped row with the following character still present. | The tab-edge lookup at model.rs:9219 examines 80,768 cells across 64 writes and erases at w = 640. The fixed candidate hard-row control takes zero. |
| P2, both | Edit and erase an interior space between a fixed leading SP and a fixed T on the continuation. | At w = 20, 80 and 320 the builds examine 1,152, 4,992 and 20,352 cells across 64 upper erases. The first occupied and first non-space positions stay fixed. |
| P2, both | Keep a right-margin wide glyph and a V in column 6. Alternate writing ! and erasing it in column 3, followed each time by ECH in column 1. | The builds inspect 2,112, 4,672 and 20,032 cells at w = 40, 80 and 320. Both final flushes are empty after preflush. |
| P2, both | At the last column, perform a forward tab movement that is clamped to the same position, then scroll the inserted gap. Backward tab at the first column gives the same result. | The owner lookup visits 35, 227 and 987 rows at heights 24, 120 and 500. The same cursor positioning alone visits 11 at each height. The recorded bytes agree. |

All 612 Rust Release tests, the Core suite, the App native UTF-8
baseline, all 24 original acceptance paths and the earlier ABI suites
passed. The 14 source hashes and the release DLL plus its three packaged
copies match the manifest. The three supplied Release build logs report
zero warnings and errors. Standards review found one duplicated
wide-glyph and tab-end predicate at model.rs:9076 and no documented
coding-standard violations.

#### Review 160 — Mixed retirement and the order of cell erases

The public Windows x64 Release DLLs were `E8B0F7B9` (candidate)
and `37A8B4C1` (previous). All 90 scroll and 216 cell-edit checks for
the preceding fixes passed on the candidate. Its five earlier performance
cases also passed. Coordinates are one-based. N is a received CRLF,
M is U+FEFF and SP is one ASCII space. The examples use the preceding
erased-upper-row and Q preparations. Each direct flush and each addressed
CRLF starts in a fresh session.

| Priority | Operation | Actual output and controls |
| --- | --- | --- |
| P1, new | In the AC′ preparation, put w copies of x on row 1 and submit them with CRLF. At (1,w) write xYZ. The last x keeps its spelling and YZ wraps onto row 2, extending the logical line. | Direct flush gives A + YZ + C′. CRLF on either fragment gives YZN and then A + C′. The expected revised line includes all w copies of x before YZ. The previous DLL, the candidate after visiting w−1 or w+1 and returning to w, and a standalone finalized line retain the prefix. At widths 4 and 80 the independent-ending test at model.rs:7664 suppresses the prefix when its row becomes part of a longer revision. |
| P1, both releases | Without a width trip, leave C due on row 5 and write independent x at (3,1). Erase C, scroll down two rows in margins 1–3, then restore the complete C. | The scroll emits x. Direct flush and the first CRLF on C both emit zero instead of C and CN. Completing the edit before the scroll or starting it afterward preserves C. On the candidate, replacing the counted scroll with two one-row scrolls emits x then zero and preserves C. The check on the displaced rows at model.rs:6701 misses the mixed group containing x. Widths 4 and 80 reproduce the loss. |
| P2, new | In the AC′ preparation submit xN on row 2, receive CRLF on empty row 1, erase x, then visit w−1 or w+1 and return to w. Address row 2 with CRLF twice. | The candidate emits zero, then N. The previous DLL and the candidate without the width trip emit N, then zero. A direct flush gives AC′ in all cases. The ordinary line-feed path at model.rs:7853 treats the first ending of the new empty revision as finalized. This reproduces at widths 4 and 80. |
| P2, both releases | Erase C′ on row 3, scroll down once within blank margins 1–2, and restore C′. A is still in history. | Direct flush gives AC′ as expected. Addressing C′ first gives C′N, but the subsequent flush gives AC′ and records C′ twice. Either operation on its own gives C′N followed by A. Preserving C′'s submitted snapshot at model.rs:7671 after its own CRLF restored this result at widths 4 and 80. |
| T5, P2, new | Restore the seven-slot T5 preparation to width 80 without preflush. Write TT at column 48, then erase columns 47 through 50 individually in ascending order. | Five untouched tab slots remain at 42–46. The candidate inserts 39 spaces between the surviving T and Y. A counted erase, descending erases, and all three previous-DLL paths give five. Submitting the lower B first still exposes the upper error. A diagnostic change to the unchanged-revision test at model.rs:9261 restored five on this path. |
| T3, P2, both releases | At width 40 write TAB, T, 界 and M starting at (2,1), then overwrite the first cell with T. Restore width 80 and erase columns 49–52. | A counted erase and descending erases produce 39 spaces between T and Y. Ascending erases or erasing the corresponding columns 9–12 before restoring width produce the seven surviving slots, 42–48. The endpoint test at model.rs:9251 handles a previously erased neighbor but misses the surviving tab immediately before this range. |
| T5, P2, both releases | Preflush the seven-slot body, visit 79 columns and restore 80, write two adjacent 界 starting at (1,48), then erase columns 48–51. | Counted and descending erases on the candidate produce zero at direct flush and only N at upper CRLF. The previous DLL also loses the revised body. The candidate's ascending erases and the control omitting the two glyphs record the body with six spaces. The inspection at model.rs:9156 considers the first glyph of the range and misses the second glyph beyond the shortened tab. |
| T6, P2, new | In the 12→6 preparation put T at (2,3) and M at (1,1). Erase columns 1–3, then 4–6 of row 1, and restore 12 columns. | The candidate gives TY instead of 8 SP + TY. Counted, reverse and restore-first erases give eight spaces. All previous-DLL paths give eight. The 80→40 analogue with T at (2,2), M at (1,38) and erases of 38–40 then 1–37 loses 41 spaces. Both fail with and without preflush. Isolating the projected-mark condition at model.rs:8951 restores the addresses. |
| T7, P2, both releases | At width 40 place TAB at (2,36), 界 at (2,38) and J at (3,1). Erase columns 39, 38, 37, 36 in descending order and restore width 80. | The candidate gives QJ with bodies pending or Q + 39 SP + J with preflush. A counted erase, ascending erases, restoring width before erasing, and omitting the transient TAB and glyph all place 79 spaces before J. Putting M after J retains the failure. The fixed case with M before J passes. Preserving the following glyph's address in the erase at model.rs:9276 restores 79 spaces in both submission states. |

**Decision matrix**

Determine which logical row owns each pending body and ending before
retirement. Emit the retiring rows in order, then retain the outstanding
state of all surviving rows. For cell edits, establish the surviving
tab slots, glyphs, marks and addressed continuation positions after the
actual content change. A subsequent erase of empty cells cannot repair
or shorten a result that should already be correct after that change.
Combine independently submitted bodies with the ending of the addressed
row at the last step.

| State and decision | Operation-time bytes | Direct flush | Addressed CRLF, then flush |
| --- | --- | --- | --- |
| A formerly independent finalized row joins a continuation after a new edit. The earlier row contains X = w copies of x, and the new tail is YZ. | 0 after the original XN | A + XYZ + C′ | On either fragment, XYZN → A + C′ |
| An independent x retires alongside a blank. C was pending, temporarily erased outside the margins and restored without submitting its revision. | x once, in either scroll grouping | C | On C, CN → 0 |
| C′ was pending and restored around a remote scroll. A remains due in history. | 0 | AC′ | On C′, C′N → A |
| Previously submitted x was erased, leaving an empty independent row. A and C′ remain due. | 0 on erase and resize | AC′ | On the empty row, N → AC′. The next unchanged CRLF gives 0. |
| Upper U, lower B and successor Z are all pending after an erase. | 0 | UBZ | On U, UN → BZ. On B, BN → UZ. |
| BN was submitted first. The erase changes U. Z is still pending. | 0 | UZ | On U, UN → Z. Revisiting B gives 0 → UZ. |
| All bodies were flushed. Only U changed and both ends remain available. | 0 | U | On U, UN → 0. On B, N → U. |
| A repeat removes no additional item. | 0 | Same outstanding bodies as after the first erase | Preserve each body's coverage and that row's separate ending state. |

For the tab cases above, U is Q + 39 SP + T + k SP + Y. The three
values of k are five when two of seven slots are erased, seven when
all seven survive, and six when one is removed. A wide glyph includes
both display cells. Neighboring empty columns do not remove extra slots.
For T6 the first surviving T retains its established position, including
the shorter position in the previous review's right-margin control. For
T7 the addressed J retains its column whether it stands alone, precedes
a mark or follows one. Equivalent erases must also agree on the residual
flush after addressing the lower row.

**Work per operation**

| Priority | Public workload and control | Instrumented work |
| --- | --- | --- |
| P2, new | At width 4 prepare a pending C beyond h−8 inserted blank rows. Scroll down by one within margins 1–2 with C intact. The scroll emits zero, followed by CCCC on flush and zero on the second flush. | At heights 24, 120 and 500 the new search at model.rs:6709 visits 17, 113 and 493 surviving rows and reopens none. The previous version has no such search. Keeping the number of inserted rows at two gives three visits at every height. The public-DLL median at height 500 over 61 alternating pairs was 0.0667 ms previous and 0.0697 ms candidate. |
| P2, new | Put tab spans in the continuation, retain V near its right margin and preflush. Erase the same empty cell at (2,3) 64 times. The edits and two final flushes give zero. | The guard at model.rs:8916 performs an additional tab traversal. At widths 20, 80 and 320 the old and new counts are 128→192, 1,152→1,728 and 4,992→7,488 tab-span visits. The no-tab control is zero in both builds. |
| P2, both | Retain 界 near the right margin, followed by an addressed MJ on the next fragment. After preflush, alternate an actual write of ! and erase it instead of repeatedly erasing an empty cell. | Across 64 erases the content check at model.rs:8925 visits 1,216, 5,056 and 20,416 cells at widths 20, 80 and 320. The received operations and both flushes emit zero. |
| P2, both | Between a fixed leading space and the first non-space character T, alternate adding and erasing M before erasing one upper cell. | The candidate visits 576, 2,496 and 10,176 cells at widths 20, 80 and 320. The preceding DLL visits twice as many. Flush emits (w−4) SP + T, then zero. |
| P2, both | Keep V in column 6 and a wide glyph at the right margin. In column 3 alternate a wide glyph and the same glyph with variation selector U+FE0F, each followed by ECH in column 1. | The right-margin lookup visits 1,056, 2,336 and 10,016 cells at widths 40, 80 and 320. Rewriting the same wide glyph without the selector gives zero. The cluster-extension path at model.rs:5723 invalidates the cached margin. Both public DLLs produce the same bytes. |
| P2, both | At the right edge issue ASCII HT before scrolling the inserted gap. Use a clamped CSI I at the same position as the control. | At heights 24, 120 and 500 HT causes 35, 227 and 987 owner visits. CSI I and cursor positioning alone visit 11. Both DLLs emit VVVV on scroll, AAAABBBBCCC+ on flush and zero on the next flush. |

Standards review found no documented rule violations. The content/tab
revision comparison is repeated six times after the same erase at
model.rs:9221. A single local comparison would express which branches
depend on a real change and avoid repeating that decision.

All 614 Rust Release tests, the Core suite, the 24 original acceptance
paths, the earlier public ABI suites and the quota checks passed. The
App native UTF-8 baseline timed out while waiting for the window to
minimize on its first run and passed on a standalone retry. All 14
source hashes and the candidate plus three packaged DLLs match the
manifest. The three supplied Release build logs report zero warnings
and errors.

#### Review 161 — Which fragment owns the pending body after an edit

The Windows x64 public Release DLLs were D09D23F5 (candidate) and
E8B0F7B9 (previous). The candidate passed the 48 scroll checks, 198 cell
checks and six performance cases from Review 160. In the following
independent trials N means received CRLF, M means U+FEFF, SP means one
ASCII space and 0 means zero bytes. Coordinates are one-based.

**Text recording results**

| Priority | Operation | Observed result and control |
| --- | --- | --- |
| P1, new | In the AC′ preparation erase C′, scroll down within blank margins 1–2, restore C′ and submit it on row 3. Write QQQQC from row 2, change its first Q to Z and insert a line at row 3. | At width 4 direct flush gives `AAAAZQQQ`, omitting `CCC*`. CRLF on the lower fragment gives 0 instead of `CCC*N`. Submitting the upper fragment first makes the missing body appear in the residual flush. The previous DLL passes all three orders. At width 80 the candidate loses 80 bytes. Preserving the earlier independent end at model.rs:7821 affects a later revision. |
| P1, both | Submit XN on row 1, where X is w copies of x. Write xYZ from its last cell so YZ wraps. Insert a line at row 2 before submitting the edit. | Direct flush gives A + YZ + C′, losing X. CRLF on the upper fragment gives 0 instead of XN. Lower-first gives YZN followed by A + X + C′. A width round trip after insertion retains X. Reproduced at widths 4 and 80. The independent-end test at model.rs:7679 suppresses the upper body. |
| P1, both | With C due on row 5, submit an empty line ending on row 4. Erase C, scroll down within blank margins 1–2 and restore C. | Direct flush and CRLF on row 5 both give 0 instead of C and CN. Completing the edit before the scroll or starting it afterward preserves C. At widths 4 and 80 the surviving row loses its pending body when its logical ID differs from the retired row at model.rs:6724. |
| P2, both | On a fresh screen submit xN on row 2. Erase x and address row 2 twice with CRLF. | The two receipts emit 0, then N. The empty revision owes N on the first receipt. No scroll or resize is needed. The empty-replacement test at model.rs:7752 depends on how the preceding end was finalized. |
| P2, new | Restore the unflushed T5 preparation to width 80. Write 界T starting at (1,48). Erase column 50, then erase 48–49. | The gap after the surviving T shrinks from 39 SP to six. Erasing the wide glyph first, or either order on the previous DLL, preserves 39. The cleared-suffix check at model.rs:9172 conflates the erased ASCII T with a second wide glyph. |
| P2, new | In the Q preparation put TAB at (2,1) at width 40 and restore 80. Write 界 at (1,2), then M at that same position. Erase the leading cell or both cells. | The candidate records Q + 10 SP + Y, where eight spaces were due. After preflush it repeats the whole incorrect body. Erasing only the continuation cell, omitting M or 界, and all previous-DLL paths preserve eight. The erased-mark test at model.rs:9306 extends an unrelated tab. |
| P2, both | At width 40 write TAB and 界 from (2,1), then overwrite the first cell with T. Restore 80 and erase 48–50 from left to right. | The final tab slot and the glyph disappear. Six slots survive, but the candidate records 39 spaces. A counted erase, reverse order and erasing at width 40 give six. The shortened-tab check at model.rs:9301 misses the adjacent wide glyph. |
| P2, both | Preflush the seven-slot T5 body, visit 79 and return to 80, write 界T starting at (1,48), then erase 48–50 from left to right. | Direct flush gives 0. Upper CRLF gives only N. The revised upper body with six spaces is due in both cases. A counted erase and reverse order retain it. The final ASCII glyph starts one cell past the shortened wrap boundary tested at model.rs:9296. |
| P2, new | In T6 at width 6 put T at (2,6) and M at (1,1). Erase row 1 in two halves in either order and restore width 12. | Both orders record 11 SP before TY. A single erase and the previous DLL give five. At widths 40 and 80 the corresponding result is 79 SP instead of 39. Pending and preflushed bodies reproduce the error. The projected mark affects the wrap extent at model.rs:8981. |
| P2, both | Move T to (2,3) and M to (1,6) in that width-6 preparation. Erase the right half, then the left half, and restore 12. | The eight spaces before TY disappear. A counted erase or left-first gives eight. A redundant right-half erase after a full erase also loses the eight spaces. |
| P2, both | At width 40 put TAB at (2,37), 界 at (2,39) and J at (3,1). Preflush, erase 37–40 in ascending order and restore 80. | The candidate leaves 40 SP between Q and J. A counted erase or reverse order leaves the expected 79. Visiting 39 and returning to 40 before a counted erase leaves 39 SP. The geometry and tab tests at model.rs:9313 lose the address of J. |

**Decision matrix**

Determine the logical revision at the time of the edit. When it splits,
associate each surviving fragment with its pending body and its own ending.
A commitment on another row changes only that row's coverage. For cell
edits, resolve the affected glyph cells, zero-width entries and actual
tab slots, then retain the recorded address of surviving content. Derive
the pending body by comparing those items with the last submission.

| State after the operation | Direct flush | Addressed upper CRLF, then flush | Addressed lower CRLF, then flush |
| --- | --- | --- | --- |
| Edited wrap split before submission. In the width-4 example A = AAAA, upper U = ZQQQ and lower L = CCC*. | A + U + L | UN → A + L | LN → A + U |
| Submitted X acquired a new tail before the split. A and C′ also remain due. | A + X + YZ + C′ | XN → A + YZ + C′ | YZN → A + X + C′ |
| C was pending before a remote scroll and is restored. The other row already submitted its empty ending. | C | Revisit the unchanged empty row, 0 → C | On C, CN → 0 |
| A submitted x was erased on a standalone row. Its replacement is empty. | 0 | On that row, N → 0 | The next unchanged CRLF on the same row gives 0 |
| Cell edit leaves upper U, lower B and successor Z pending. | U + B + Z | UN → B + Z | BN → U + Z |
| Lower BN already submitted, with U and Z pending. | U + Z | UN → Z | 0 → U + Z |
| All bodies preflushed, only U changed and both endings available. | U | UN → 0 | N → U |
| All bodies preflushed, the cell edits restore the submitted U and both endings remain available. | 0 | N → 0 | N → 0 |

For the width-6 T6 check, the expected number of spaces before TY depends
on the surviving T's address. The position of the removed M and the order
of equal-coverage erases must preserve that result. The same counts apply
with bodies pending and after preflush.

| T column | M column | Expected for every erase order | Candidate whole / left-first / right-first |
| --- | --- | ---: | --- |
| 3 | 1 | 8 | 8 / 8 / 8 |
| 3 | 6 | 8 | 8 / 8 / 0 |
| 6 | 1 | 5 | 5 / 11 / 11 |
| 6 | 6 | 5 | 5 / 5 / 5 |

**Work per operation**

The public output matched across releases in all four workloads. Counts
come from instrumented builds at widths 20, 80 and 320. Times are medians
of alternating public-DLL runs at width 500.

| Workload | Result |
| --- | --- |
| New. With a colored empty cell at the right margin, write and erase a glyph in column 7 for 64 cycles. | The candidate inspects 960 / 4,800 / 20,160 cells and the previous DLL inspects 384 at each width. The margin search starts at model.rs:8953. Over 41 pairs the median changes from 2.7350 to 2.8105 ms. |
| New. Revisit an independently finalized row with 64 unchanged CRLFs and its only glyph near the right edge. | The content test at model.rs:7752 inspects 1,216 / 5,056 / 20,416 cells. The previous DLL performs zero additional inspections. Over 61 pairs the median changes from 0.1835 to 0.2125 ms. |
| New. Reissue the first TAB in a row with multiple spans and erase its first slot, 64 times. | The previous search inspects 256 spans at each width. The candidate evaluates 576 / 1,152 / 1,536 search and overlap predicates, including a binary search after the first span already overlaps, at model.rs:2746. |
| Both. Add and erase M before the first glyph on the continuation and erase the upper cell after each change for 32 cycles. | The candidate inspects 576 / 2,496 / 10,176 cells at model.rs:8906. The preceding DLL inspects twice as many. Omitting M or placing it after the first glyph costs the candidate zero additional inspections. |

Standards review found no documented rule violations. The erase at
model.rs:8875 expands the affected wide-glyph range, then recalculates
the same range at model.rs:8942 before changing the row. The earlier
duplicated content/tab comparison has been consolidated.

All 615 Rust Release tests, the Core suite, the App native UTF-8 baseline,
the 24 original acceptance paths, the earlier ABI suites and 171 quota
checks passed. The 14 input hashes, candidate and three packaged DLLs
match the manifest. The three supplied Release build logs report zero
warnings and errors. Issue #271 remains open.

#### Review 162 — Preserving a sibling revision and equivalent erase ranges

The Windows x64 public Release DLLs were 27A863D7 (candidate) and D09D23F5
(previous). All 20 history and 483 cell-edit checks for Review 161 passed on
the candidate. The previous four performance cases and the six preceding
cases also passed. Each direct flush and each addressed CRLF below starts
from a fresh copy of the same prepared state. N denotes received CRLF, M is
U+FEFF, SP is one ASCII space and 0 denotes zero bytes.

**Text recording results**

| Priority | Reproduction | Expected bytes, actual bytes and controls |
| --- | --- | --- |
| P1, both | Use the Review 161 AC′ split with upper X = xxxx and lower YZ. After the split overwrite the lower row with qqqq and send CRLF on that row. | The receipt emits qqqqN. The residual flush emits AAAACCC* instead of AAAAxxxxCCC*. Direct flush and upper-first on the candidate retain xxxx. Writing one fewer q or visiting width 5 and returning to 4 before submission retains xxxx. At width 80 the lower-first path loses 80 bytes. |
| P1, both | From the same split, overwrite the upper row's first x with q, then restore x before either part is submitted. | Direct flush gives AAAAYZCCC* instead of AAAAxxxxYZCCC*. The upper CRLF gives 0 instead of xxxxN. The lower CRLF gives YZN and its residual flush still lacks xxxx. The earlier revision that added YZ remains outstanding. Both widths 4 and 80 reproduce this. |
| P2, existing first-receipt defect with a new loss on revisit | Submit the independent empty ending on row 4, erase C on row 5, and scroll down within blank margins 1–2. Visit width w−1 or w+1, return to w and address the still-empty row 5 twice before restoring C. | The expected sequence is N, 0. The previous DLL emits 0, N. The candidate emits 0, 0 after a width trip, losing the ending even across both receipts. With no trip the candidate emits N, 0. Both widths 4 and 80 and both trip directions reproduce these sequences. |
| P2, new | Preflush the seven-slot T5 body. At width 80 write 界T at (1,47), consuming two slots, then erase 47–49. | Five slots at 42–46 survive. Counted ECH records 39 SP after T. Ascending, overlapping erases and the previous DLL give five. With a 79→80 trip before writing, descending erases omit the revised body altogether. The submitted-slot check at model.rs:9193 recognizes a single overwritten slot. |
| P2, new | With that T5 body still pending, write 界 at (1,50). Erase empty column 49, then erase its neighbor, the glyph leader at 50. | Direct flush places seven SP after T. Erasing the glyph alone, reversing the operations, counted ECH 49–51 and both orders on the previous DLL give 39 SP. Column 49 lies outside the surviving tab. The exposed-tab-edge test at model.rs:9337 treats the empty-column erase as a change to the projected gap. |
| P2, both | On pending T5, write 界 at (1,79), place M at that same cell, then erase only column 80. | Seven tab slots survive. The candidate and previous DLL emit 39 SP after T. Erasing both glyph cells or only the leader gives seven. Putting M at 80 reverses which half fails. The mark test at model.rs:9205 uses the requested range while the erase expands to both cells. |
| P2, both | At width 40 write TAB, 界, T and M starting at (2,1). Overwrite its first cell with T, restore 80 and erase 51–53. | Counted ECH gives Q + 39 SP + T + 7 SP + 界 + 30 SP + Y. There are no spaces due between 界 and Y. Both individual orders, erasing 11–13 before restoring 80, and omitting the transient T and M give the expected bytes. The endpoint check at model.rs:9322 misses a glyph removed with the mark in the same range. |
| P2, new | In the 12→6 preparation, put 界 at (2,5) and M at (1,6). Erase the right half of row 1, then its left half, and restore 12. | The candidate inserts ten SP before 界Y instead of four. Counted and left-first erases and all three previous-DLL paths give four. Two ASCII characters TT occupying columns 5–6 exhibit the same failure. At 80→40→80 the counts are 78 instead of 38. With M on the left, both releases already fail the partitioned wide-glyph case. At model.rs:9003 the complete-clear decision tests the first character's starting column. |
| P2, both | At width 40 put TAB at (2,37), 界 at (2,39) and J at (3,1). Preflush, visit 39 and return to 40. Leave column 37 untouched, erase 38–40 and restore 80. | Counted and descending erases give Q + 76 SP + J. Ascending order, erasing at the restored width and the candidate without the trip give Q + 79 SP + J. At widths 6 and 12 the same shortfall gives eight SP instead of eleven. The remaining tab prevents the margin-anchor decision at model.rs:9349 even though J retains its address. |

The lower-first trace shows the subsequent flush dropping the upper
split body at model.rs:7344 and model.rs:9805. The local undo takes a
different path through settle_restored_submission at model.rs:2702.
For an erased empty row, reflow can mark its matching body current at
reflow.rs:536. The ending decision at model.rs:7778 then suppresses the
first CRLF of the empty revision.

**Decision matrix**

Use the revision that was pending immediately before a local edit as its
undo point. A sibling remains independently due until one of its own
submission paths consumes it. After an erase, determine the affected glyph
cells and marks, surviving tab slots and the address of the first surviving
run. Compare the resulting body with its submitted revision, then submit
the ending of the addressed row. The examples share the following outcomes.

| State or branch | Direct flush | Upper CRLF, then flush | Lower CRLF, then flush |
| --- | --- | --- | --- |
| In the four-column split, A = AAAA, C′ = CCC*, upper X = xxxx. Replace the lower body after the split with L = qqqq. | A + X + L + C′ | XN → A + L + C′ | LN → A + X + C′ |
| Undo only the later upper edit, with the earlier split revision still due. Lower body L is now YZ. | A + X + L + C′ | XN → A + L + C′ | LN → A + X + C′ |
| Row 4 already owns its submitted ending. Row 5 has become empty and has a new ending. | 0 | On row 4, 0 → 0 | On row 5, N → 0. A repeat gives 0. |
| Cell edits leave upper U, lower B and successor Z pending. | U + B + Z | UN → B + Z | BN → U + Z |
| Only BN was submitted before the upper edit. | U + Z | UN → Z | 0 → U + Z |
| All bodies preflushed. The upper edit changes U. Both endings are available. | U | UN → 0 | N → U |
| All bodies preflushed. The upper row returns to its submitted spelling and column layout. | 0 | N → 0 | N → 0 |

The upper body in the first three tab cases is Q + 39 SP + T + k SP + Y.
Set k to five for the preflushed two-slot overwrite, 39 for the pending
wide glyph beyond the tab, or seven for the far-margin glyph and mark.
Classify the recorded parts before using erase order as a control. For
the 12→6 case with M at column 6, a single T in column 5 leaves ten SP,
a wide glyph in 4–5 leaves nine, a wide glyph or TT in 5–6 leaves four,
and a single T in column 6 leaves five. The start of the first glyph alone
cannot distinguish all four outcomes.

**Work per operation**

Public Text bytes match across the two releases in all three workloads.
The instrumented work counts below use widths 20, 80 and 320.

| Newly introduced work | Previous → candidate |
| --- | --- |
| Preflush V at the right edge. Reissue a tab from column 1, write 界X from column 8 and erase from 8 through w−1, 64 times. The follower scans start at model.rs:9198. | The previous build evaluates 128 follower predicates at each width. The candidate evaluates 2,560 / 17,920 / 79,360. With 界界 both builds evaluate 128. |
| On a submitted sparse row, alternate x and y in column w−1 and submit each change with CRLF, 64 times. | The erase/ending test at model.rs:7778 adds 1,216 / 5,056 / 20,416 cell inspections relative to zero in the previous build. Rewriting x or undoing the change before CRLF adds zero in both. |
| Submit the empty ending on row 4, leave V near the right edge on row 5 and scroll down once within margins 1–2. | The survivor test at model.rs:6752 adds 19 / 79 / 319 cell inspections. With V in column 2 it adds two at every width. The scroll emits zero, the flush emits the body ending in V, and the second flush emits zero. |

Standards review found no documented rule violations. The previous
duplicate expansion of the affected glyph range is resolved. The new
clips_tab_slot predicate at model.rs:9191 repeats the two conditions in
wide_at_tab_end at model.rs:9165 before testing the overwritten tab slot.

All 617 Rust Release tests, the 24 original acceptance paths, 171 quota
checks and the earlier ABI suites passed. The full Core suite and the App
native UTF-8 baseline passed on rerun outside the sandbox. The sandboxed
Core run stopped while reading the shared-constants fixture and the App
run timed out waiting for its local TCP connection. All 14 build inputs
and the candidate plus three bundled DLLs match the manifest. The three
supplied Release build logs report zero warnings and errors.

#### Review 163 — Undo before submission and preserving recorded columns

The Windows x64 public Release DLLs were 676F4654 (candidate) and
27A863D7 (previous). The candidate passed all 24 history and 540 cell
checks for Review 162. The previous split cases also passed 48 additional
width-trip checks. In the table, N denotes a received CRLF, M is U+FEFF,
SP is one ASCII space and 0 denotes zero bytes. Each direct flush and each
addressed CRLF starts in a fresh copy of the same prepared state.

**Text recording results**

| Priority | Operation | Expected bytes, actual bytes and controls |
| --- | --- | --- |
| P1, new | In the AC′ preparation submit XN on row 1 (X is w copies of x), write xYZ from the last column, and insert a row at row 2. Erase all of YZ from row 3 before any part of the extended revision is submitted. | At width 4 direct flush gives AAAAxxxxCCC* instead of AAAACCC*. Upper CRLF gives xxxxN instead of N. Lower CRLF gives N, then the residual flush repeats xxxx. The previous DLL retains body coverage in all three orders, although it misses the upper N. Width 80 repeats 80 bytes. EL, two-cell ECH and a single receive containing write, split and erase agree. An independent newline on the inserted row has no effect. When YZN was submitted before the erase, X correctly remains due. The split calls reopen_split_body at model.rs:6538 and discards the old submission at model.rs:3542. |
| P2, both | Use a fresh screen with the same XN, last-column xYZ, row insertion and complete lower erase. Only the original XN has been submitted. | Both DLLs correctly give zero on direct flush and N on the empty lower row. Upper CRLF gives zero instead of N. The split created an upper end which has received no newline. |
| P2, new | Restore pending T5 to 80 columns, visit 79 and return to 80. Write 界 at (1,50), erase 50–51, then write A at (1,52). | The upper body should be Q + 39 SP + T + 10 SP + AY. The candidate inserts 28 SP between A and Y. The previous DLL, writing A before erasing the separate glyph, and writing only A all yield AY. Both DLLs show the same cells. The beyond_tab_gap test at model.rs:9210 promotes the erased gap. |
| P2, new | Preflush the seven-slot T5 body and visit 79 columns before returning to 80. Write 界 at (1,48) and T at (1,51), leaving column 50 blank. Erase 48–51 with one ECH. | Six slots survive. The candidate drops the entire 48-byte revised body U = Q + 39 SP + T + 6 SP + Y. Direct flush gives 0, upper CRLF gives N followed by 0, and lower CRLF gives N followed by 0. The previous counted erase and the candidate's ascending and two-part erases give U, UN → 0 and N → U. The submitted-slot test at model.rs:9229 checks only the cell immediately following the wide glyph and misses T beyond the gap. |
| P2, both | After preflushing the seven-slot T5 body, write 界 at (1,47) and T at (1,50). Column 49 stays empty. Erase T first, then the wide glyph by its leader. | The five slots at 42–46 survive, but both DLLs serialize 39 SP after the retained T. Reversing the two erases gives five in both. Counted ECH 47–50 now gives five in the candidate. At model.rs:9328 the exposed-tail branch returns before the shortened tab can determine the end. |
| P2, both | At width 40 write TAB, 界 and M from (2,1), overwrite the first cell with T and restore 80. Erase only the mark in column 51. | Both DLLs insert 30 SP between 界 and Y. Erasing the same mark at width 40 or omitting the mark gives 界Y. On the candidate, ECH 51–53 also gives 界Y although the extra cells are empty. When an independent mark remains earlier on the row, erasing a trailing T and M together can likewise add 30 SP. The multi-cell and empty-mark-list conditions at model.rs:9352 depend on cells or marks outside the actual edit. |
| P2, both | In the 12→6 preparation put T and J at columns 1 and 6 of row 2, leaving the four cells between them empty. Put M at (1,1), erase row 1 in two halves, and restore 12. | Both erase orders prepend six spaces to the expected T + 4 SP + JY. Counted ECH gives the expected body. At 80→40→80 the error prepends 40 SP while the 38 between T and J are due. With M at the right margin, right-first still fails. Filling the interior cells with visible glyphs makes both orders pass. The complete-clear test at model.rs:8972 requires every cell through the margin to be occupied. |
| P2, both | At width 40 place TAB at (2,37), 界 at (2,39) and J at (3,2), retaining the original Y at (3,1). Preflush, erase 38–40 and restore 80. | The expected upper body is Q + 79 SP + YJ. Without an intervening width trip, counted, ascending and descending erases give 79, one and 76 spaces. With a 39→40 trip they give 76, 79 and 76. Erasing after restoring 80 gives 79. At widths 6 and 12 the expected 11 becomes one or eight. The continuation check at model.rs:9172 examines the first cell and misses the addressed J in the second cell. |

**Decision matrix**

For an undo, identify which revision is being reversed, how much of the
change survives and whether any part of that revision has already submitted
bytes. A newline on an independent inserted row does not count toward that
revision. After restoring body coverage, determine separately whether the
addressed end has received a newline. For erases, determine which tab slots,
marks and addressed glyphs survive. Equal coverage gives the same resulting
body regardless of grouping, with a single wide glyph occupying both cells.

| State and branch | Direct flush | Upper CRLF, then flush | Lower CRLF, then flush |
| --- | --- | --- | --- |
| A and C′ are independently due. X was previously submitted. The added YZ was split off and fully erased before any part was submitted. | A + C′ | N → A + C′ | N → A + C′ |
| Same full undo, then q is written on the lower row. This new edit revises only the lower row. | A + q + C′ | N → A + q + C′ | qN → A + C′ |
| Only Z was erased from the unsubmitted addition. Lower Y remains. | A + X + Y + C′ | XN → A + Y + C′ | YN → A + X + C′ |
| YZN had already submitted part of the extended revision before the full erase. | A + X + C′ | XN → A + C′ | N → A + X + C′ |
| Full undo on a fresh screen with no independently due A or C′. | 0 | N → 0 | N → 0 |
| A cell edit leaves upper U, lower B and successor Z pending. | U + B + Z | UN → B + Z | BN → U + Z |
| All bodies were preflushed, only U changed, and both endings remain available. | U | UN → 0 | N → U |

For the sparse continuation, T retains its starting address and J retains
its margin address. The gap between them contributes its own columns once.
For the YJ example, the retained Y precedes the addressed J. Both travel
with the same upper body when either row is submitted first. In the T5
example, A is already past the erased glyph and its tab-derived gap. Its
placement determines the ten spaces before A and leaves Y directly after it.

**Work per operation and standards**

All three preceding performance cases improved. The 64 tab-following
erases now evaluate 256 follower predicates at each width. The additional
changed-line and surviving-row cell checks fall to zero. The public Text
bytes agree in the following two new workloads.

| New performance finding | Work at widths 20, 80 and 320 |
| --- | --- |
| Fill the continuation with T. Put M at the upper margin and erase the two upper halves, then repeat the mark and erases 64 times while the continuation stays unchanged. | The new test at model.rs:8972 visits 2,560 / 10,240 / 40,960 continuation cells. The previous DLL adds zero visits. Omitting M gives zero in both. |
| Keep V in column 1 and a background-colored empty cell at the right edge. Write 界 and M at column 3 and erase two cells there, 64 times. | At model.rs:9352 the candidate evaluates the same row-end search again. Visits rise from 2,560 / 10,240 / 40,960 to 5,120 / 20,480 / 81,920. Omitting M gives zero in both. The flush gives V, then zero. |

Standards review found no documented rule violations. The prior repeated
wide-at-tab-end check has been consolidated. The live graphic witness
validity check is now repeated at model.rs:2337, 2600 and 3617.

All 618 Rust Release tests, the Core suite, the 24 original acceptance
paths, 171 quota checks and the earlier public ABI suites passed. The App
native UTF-8 baseline timed out waiting for the presentation test during
the first parallel run and passed on retry. All 14 inputs and the candidate
plus three bundled DLLs match the manifest. The three supplied Release
build logs report zero warnings and errors. Issue #271 remains open.

#### Review 164 — Undo across multiple suffix rows and the scope of an erase

The Windows x64 Release candidate was 064A588E and the preceding DLL was
676F4654. All 20 history, 24 cell-edit and 104 position checks from Review
163 passed. The candidate also passed 72 width-trip cases and 96 additional
split paths. Each direct flush and each addressed CRLF below starts from a
fresh copy of the prepared state. N means received CRLF, M means U+FEFF,
SP is one ASCII space and 0 means zero bytes.

**Text recording results**

| Priority | Operation | Expected bytes, actual bytes and controls |
| --- | --- | --- |
| P1, new | In a fresh four-column terminal submit xxxxN. Write xyyyyZ from (1,4) and insert a line at row 2. Without submitting the addition, erase yyyy on row 3 and Z on row 4 in either order. | Direct flush gives xxxx instead of 0. Upper CRLF gives xxxxN instead of N. Lower CRLF gives N and the residual flush repeats xxxx. The previous DLL correctly suppressed the body, although it missed the new upper N. If q is then written on row 3, addressing row 4 gives qN and the next flush gives xxxxq, recording q twice. Width 80 repeats 80 previously recorded x bytes. The single-row YZ undo passes. The split tracks each nonempty suffix row separately at model.rs:6561–6570. |
| P2, new | In the same preparation, first submit yyyyZN on row 4. Erase both lower rows and write q at (4,1) while the empty row 3 still wraps to row 4. | Direct flush gives xxxxq instead of xxxx + 4 SP + q. Upper CRLF gives xxxxN followed by q, and lower CRLF gives qN followed by xxxx. Each path loses the four spaces due before q. The previous DLL retains them in all three orders. Width 80 loses 80 spaces. Writing q on row 3 correctly adds zero spaces in both releases. |
| P2, new | At width 40 write TAB + 界界 + M from (2,1), overwrite the first cell with T and restore 80. Erase columns 52–53, touching the second glyph's trailing cell and the adjacent mark. | The candidate inserts 30 SP between the surviving 界 and Y. The previous counted erase, including the leader in 51–53, erasing M first, and erasing at width 40 all give 界Y. At model.rs:9409 the endpoint comparison uses the requested start one cell to the right of the expanded glyph start. |
| P2, new | Preflush the seven-slot T5 body. Write 界 at (1,46) and T + M at (1,50). Erase column 51, then 48–50, then 46–47. | Four slots at 42–45 survive. The candidate emits 38 SP after T. The previous partition and the counted erase 46–51 emit four. The candidate also fails on individual descending erases. When only the mark is erased, the endpoint test at model.rs:9409 treats its still-live neighbor T as an erased boundary. Restoring the previous predicate in a diagnostic build corrects this and the preceding wide-glyph case. |
| P2, both | In pending T5 after a 79→80 trip, write 界 at (1,50), erase 50–51 and write M at (1,52). | The upper body should be Q + 39 SP + T + 10 SP + M + Y. Both DLLs add 29 SP between M and Y. Writing M first or writing only M gives the expected body and the same screen. The correction for a subsequent visible A is present in the glyph write path at model.rs:2632. |
| P2, both | Preflush T5, visit 79 and return to 80, write 界 at (1,48) and T at (1,51). Erase 50–51, then 47–49. | Both DLLs leave 39 SP after T instead of five. Counted 47–51 and reversed groups retain five. The first column of the second erase still belongs to the tab, so the separated-follower check does not cover the wide glyph one column farther in. The exposed-tail path at model.rs:9382 wins. |
| P2, both | At width 6 put T in column 1 of row 2. Write 界 from the last column so it wraps to the next row. Put M on row 1, column 1, erase row 1 in two halves and restore 12. | The equivalent full ECH and whole-line EL give T + 4 SP + 界. Both half orders add six SP before T. At 40→80 they add 40 before T while the 38 between T and 界 are due. The last-cell test at model.rs:9013 misses the wide glyph moved past the margin. In a second variant, write J at the right edge first and then a received space and T at the left. The same check misses the edge when the first graphic is a space. Both half orders serialize seven leading spaces instead of one at width 6 (41 instead of one at width 40). |
| P2, both | At width 40 put TAB at (2,36), 界 at (2,39) and J at (3,2), leaving Y in column 1 of row 3. Erase 36–40 and restore 80. | The expected upper body is Q + 79 SP + YJ. With all bodies preflushed, counted, ascending and descending erases give 79, 40 and 79 spaces. With bodies pending they give 79, 79 and zero. At width 6 the expected 11 spaces likewise become six or zero. The geometry agrees at each final screen. The address-preservation test at model.rs:9224 depends on the extent of the current erase and the previous submitted width. |

The history traces distinguish the two failures. During an unpaid undo
the empty first suffix row still wraps. Its four layout columns are
compared against an empty submitted body at model.rs:2087, preventing
release of its contribution to the prefix revision. After a paid lower
submission, trim_recording_wrap at model.rs:3824 drops those four columns
even when a later q needs them. A diagnostic build changing only the new
appended-suffix branch recovers the direct full undo, the qN → 0 path,
and the spaces before q in the paid case.

**Decision matrix**

First determine whether any part of the extension was submitted before
the undo. Determine complete restoration across all its surviving fragments.
Track the new upper ending separately. A post-undo edit belongs to the
logical part it changes, including any preceding soft-wrapped row needed
for its column. Submitting that part at either end of its soft wrap consumes
the same bytes once. For cell edits, expand every touched wide glyph, retain
unaffected tab slots and explicit spaces, and calculate the recorded column
of each surviving item, including a zero-width mark.

| State or branch | Direct flush | Upper CRLF, then flush | Lower CRLF, then flush |
| --- | --- | --- | --- |
| X was submitted before the extension. All added rows were erased before any of them submitted. | 0 | N → 0 | N → 0 |
| Same full undo, followed by q on the first lower row. | q | N → q | qN → 0 when addressing either soft-linked lower row |
| Some extension text L remains, including its required spaces. | X + L | XN → L | LN → X |
| The extension was submitted before both lower rows were erased. Then q was placed on the first lower row. | X + q | XN → q | qN → X |
| Same submitted extension and erase, but q is on the second lower row behind a full empty soft wrap of w columns. | X + w SP + q | XN → w SP + q | w SP + qN → X |
| Cell edit leaves upper U, lower B and successor Z pending. | U + B + Z | UN → B + Z | BN → U + Z |
| All bodies preflushed. U alone changed and both endings are available. | U | UN → 0 | N → U |

**Work per operation and standards**

Both previous performance findings improved. At widths 20, 80 and 320,
the 64 repeated marked upper erases now require 128 continuation-cell
checks at every width. The repeated reverse scan for the marked wide
erase now costs zero. The public Text bytes matched the previous DLL
in each of the following three new workloads.

| New workload | Measured work |
| --- | --- |
| Split an extended, previously finalized four-column prefix from a suffix of n nonempty physical rows, using one IL. | For n = 8, 32 and 128, adding owners at model.rs:6570 performs 28, 496 and 8,128 comparisons with already-added owners, up from zero. In 32 alternating timed pairs at n = 128 and width 80, the median public IL grows from 0.589 to 2.536 ms. |
| With J near the right edge of the next row, erase the same already-empty cell 64 times. | At widths 20, 80 and 240 the new search at model.rs:9230 visits 1,152 / 4,992 / 15,232 continuation cells. The previous version performs zero such visits. |
| Erase one wide glyph that clipped a submitted tab while its immediately following cell is vacant. | For full widths 40, 80 and 320 the follower search at model.rs:9259 visits 10 / 30 / 150 cells, including cells outside the erase. The previous version performs zero such visits. |

Standards review found no documented rule violations. The repeated graphic
witness check from the previous review has been consolidated. The new
appended-suffix loop and the following general loop both call
remember_split_edit (model.rs:6563 and 6583). On the 128-row four-column
case the second call revisits 512 recorded items.

All 619 Rust Release tests, the Core suite, the App native UTF-8 baseline,
the 24 original acceptance paths, 171 quota checks and the earlier public
ABI suites passed. All 14 inputs and the candidate plus three bundled
DLLs match the manifest. The three supplied Release build logs report
zero warnings and errors. Issue #271 remains open.

#### Review 165 — Retaining undo evidence and the column of surviving content

The Windows x64 Release candidate was 5EEA7BAD and the preceding DLL was
064A588E. All eight Text findings from Review 164 passed in their reported
forms. The focused replay included 96 history, 17 cell-edit and 72 position
checks. The findings below use fresh public ABI sessions for direct flush,
upper CRLF and lower CRLF. N denotes the received CRLF, M denotes U+FEFF
and SP denotes one ASCII space. Positions are one-based.

**Text recording results**

| Priority | Reproduction | Expected output and evidence |
| --- | --- | --- |
| P1, both DLLs | At four columns submit xxxxN, write xyyyyZ from (1,4), insert a line at row 2, then insert another at row 4. Erase yyyy on row 3 and Z on row 5 before either part submits. | Direct flush repeats xxxx. Upper CRLF emits xxxxN, and CRLF on either lower part emits N followed by xxxx on flush. The correct paths are 0, N followed by 0, and N followed by 0. Both erase orders fail. At width 80 the duplicate is 80 x bytes. Performing the second insertion after both erases passes on the candidate. During the second insertion, prepare_recording_fragment at model.rs:3191 resets the submission state of the prefix and both suffix parts. |
| P2, new | Use the first split above. Submit yyyyZN, erase the two lower rows, and put only M at (4,1). | Direct flush should give xxxxM. The candidate adds four SP before M. Upper CRLF then flush gives xxxxN followed by four SP and M. CRLF on either soft-linked lower row also adds the spaces before MN. At width 80 it adds 80 SP. The previous DLL passes the mark-only case. A visible q at that address does require those spaces. The candidate retains the extension wrap at model.rs:2056. |
| P2, new | In the pending seven-slot tab case from Review 164, write ASCII T at (1,48) and M at (1,49). Erase 49 and 50 separately. | Either order, or erasing just 49, inserts 32 SP between the final T and Y. Counted 49–50, omitting the temporary M, and the previous DLL all give Q + 39 SP + T + 6 SP + TY. The endpoint check at model.rs:9457 makes the live narrow predecessor depend on the length of the current erase. |
| P2, new | At width 40 write SP and T from (2,1), then J at (2,40). Put M at (1,1), erase row 1 in halves and restore 80. | Left-first gives one SP before T instead of 41. Counted ECH, whole-line EL, right-first and the previous DLL give 41, including the received SP. At width 6 the counts are one and seven. When J is written first, one *is* correct. In a diagnostic the leading space anchors the preceding wrap only in the first write order. Restoring the old margin guard at model.rs:9042 fixes the first order and breaks the second. |
| P2, both DLLs | In the pending seven-slot case, visit 79 and return to 80. Write 界 at (1,48) and T at (1,51). Erase 47–51 together, or as 47–49 and 50–51. | Five surviving tab slots are due after the original T. Counted and right-first give 39 SP, left-first gives five. Preflushing before the width trip makes all three pass on the candidate. The separated-follower test requires a complete submission at model.rs:9293. |
| P2, both DLLs | In that pending case after the same trip, write 界 at (1,50), put M at (1,49), then erase 50–51. | Expected Q + 39 SP + T + 7 SP + M + Y. Both add 32 SP after M. Writing only the surviving M gives the expected body with the same screen. The candidate also passes when M is written after the erase. The tail check at model.rs:9334 excludes the mark to the left of the erased glyph. |
| P2, both DLLs | At width 40 write 界 from (2,40), where it wraps. Receive TAB from (2,1), put M at (1,1), erase row 1 in halves and restore 80. | With bodies pending, both half orders insert 40 SP before the surviving TAB. Counted ECH and whole-line EL give TAB + 31 SP + 界 for the upper body. At width 6 both halves give 11 SP before 界 and the equivalent full erase gives five. The continuation starts with a tab span and its wide glyph is in the following physical row. The first-graphic test at model.rs:9042 only examines the immediate continuation for that first graphic. |
| P2, both DLLs | At width 40 set TAB at (2,36), 界 at (2,37), and J at (3,2) beside the original Y. Erase 36–38 and restore 80. | Counted ECH preserves Q + 79 SP + YJ. Both individual orders give 78 SP. At width 6 the same counts are 11 and 10. Pending and preflushed bodies reproduce this with identical final screens and receipts before erase. Relaxing the right-edge or tab-intersection condition at model.rs:9259 in a diagnostic restores the expected position in both individual orders. |

**Decision matrix**

For a split, keep the previously submitted body and the parts that still
contribute to its revision across subsequent splits. Once all those parts
match and none has submitted the edit, restore the original body coverage.
Determine the new ending separately. For cell edits, expand the erase to
whole glyphs, then derive the surviving body's serialized columns from
explicit spaces, tab slots and the positions anchored by surviving graphics.
A mark keeps its order relative to those items. A mark alone at the start
of the lower continuation adds no preceding physical row of spaces.

Here X is the submitted upper body and w is the screen width. In the
cell examples U is the upper body determined from the surviving items,
B is the lower body and Z is its pending successor. A 0 denotes zero bytes.
Each column starts from the prepared state. Every final repeated flush is 0.

| State and deciding condition | Direct flush | Upper CRLF, then flush | Lower CRLF, then flush |
| --- | --- | --- | --- |
| All additions were undone before submission, including across a second split. The addressed ends are new. | 0 | N → 0 | N → 0 |
| A lower addition submitted before the undo. Only M remains at the start of the second lower row. | X + M | XN → M | MN → X |
| Same, with a visible q on the second lower row after a full empty soft wrap. Let L = w SP + q, or w SP + M + q when M precedes q. On the first lower row omit the w SP. | X + L | XN → L | LN → X |
| Cell edit, U, B and Z pending. Keep surviving tab slots and the received position of each visible glyph. Ignore any vacant cell appended to the erase. | U + B + Z | UN → B + Z | BN → U + Z |
| Same cell edit with every body preflushed. Only U changed and both addressed endings are due. | U | UN → 0 | N → U |

For the two write orders at width 40, U contains 41 SP before T when
the first received space anchored the preceding wrap and one SP when it
did not. Both bodies end in T + 37 SP + JY. For the interior erase on
row 2, J retains the addressed column beside Y, giving Q + 79 SP + YJ.
Erasing in pieces, repeating a covered erase, or extending it into an
already vacant cell preserves these decisions.

**Work per operation and standards**

The three previous performance examples improved. At 120 suffix rows the
split now performs zero prior-owner comparisons and zero repeated recorded
item visits, down from 7,140 and 480. The 240-column empty ECH and clipped
tab cases dropped from 15,232 and 111 measured visits to zero. Three adjacent
workloads introduced extra scans. These figures count visits in the identified
branches of a diagnostic build. Both public DLLs produced identical bytes for
these workloads.

| Operation | Additional cell visits at widths 40 / 80 / 240 | Control |
| --- | --- | --- |
| On an unflushed row, redraw a wide right-margin glyph and erase three cells, 64 times. The next row retains its addressed glyph. | 2,432 / 4,992 / 15,232 at model.rs:9262 | Moving the next-row anchor to column 2 gives 64 visits at every width. |
| Refill and erase a far suffix 64 times behind a wide glyph that replaced the end of a tab. | 1,280 / 3,840 / 14,080 at model.rs:9303 | Half the visits occur when the destination flag is already set. A near refill gives 128 and an ASCII replacement gives zero. |
| Erase a wide glyph at the end of a tab, its live adjacent glyph, and the vacant tail in one ECH. | 10 / 30 / 110 at model.rs:9298 | A four-cell ECH gives one extra visit. The pre-existing reverse scan is present in both DLLs. |

Standards review found no documented rule violations. All 620 Rust Release
tests, the Core suite, the App native UTF-8 baseline, the original 24
acceptance paths, 171 quota paths and earlier public ABI suites passed.
The 14 source hashes and the candidate and three bundled DLL hashes match
the manifest. The three supplied Release build logs report zero warnings
and errors. Issue #271 remains open.

#### Review 166 — Preserving submitted bytes across reflow and partial undo

The Windows x64 Release candidate was 8621D37D and the preceding DLL was
5EEA7BAD. The eight Review 165 Text findings passed in their reported
forms across 36 history, 19 cell and 80 position checks. The results below
come from the public ABI. Each output route starts with a fresh copy of the
same preparation. N means received CRLF, M means U+FEFF, SP is one ASCII
space and 0 means zero bytes. Screen positions are one-based.

**Text recording results**

| Priority | Preparation and operation | Expected output, actual output and controls |
| --- | --- | --- |
| P1, new replay | At width 4 receive AAAAZ. Erase from (1,2) to the end of row 1 and clear row 2. Write M at (2,1) and send CRLF there. The candidate emits AMN. Visit width 5 and restore 4. | A direct flush repeats A + 3 SP + M. CRLF on the same logical end repeats that body and N. Both should emit 0. At width 80 the new copy contains 79 SP. The previous DLL used the wrong padding at the first submission but emitted 0 after resize. Without the width trip the candidate emits 0 as well. A split-line variant also reproduces the replay after addressing an independent upper end. Reflow retains the physical cells at reflow.rs:676 and moves the mark to a column that model.rs:2367 treats as a column anchor. |
| P1, both DLLs | Submit xxxxN at width 4, write xyyyyZ from (1,4) and insert a line at row 2. Erase yyyy on row 3, insert a second line at row 4, then erase Z on row 5. No part of the addition submitted. | Direct flush repeats xxxx. Upper CRLF gives xxxxN then 0. CRLF on either lower part gives N then xxxx. The expected results are 0, N then 0, and N then 0. At width 80 it repeats 80 x bytes. Reversing which suffix is erased before the second insertion passes on the candidate. At model.rs:6480 the already-erased row has no remaining edit, but the next row still owns the revision. The subsequent fragment reset at model.rs:3210 discards the prefix coverage. A diagnostic that considers the surviving owner recovers the expected output. |
| P2, both DLLs after a width trip | Use the first split above, erase both lower rows and place M at (4,1). Leave M pending. Visit 5 then 4, or 3 then 4. | The preceding empty soft wrap adds four unwanted SP before M on direct flush and on lower CRLF. Width 80 adds 80 SP. Without resize the candidate correctly emits M alone for that lower body. If the extension submitted before both erases, the separate revised upper xxxx remains due in either geometry. This is the pending-body case of the reflow defect above. |
| P2, new | Prepare the seven-slot tab case at width 80, write T at (1,49) and M at (1,51). Erase 50–51 in one ECH. | Expected Q + 39 SP + T + 7 SP + TY. The candidate inserts 31 SP between the last T and Y. Both pending and preflushed bodies fail without a width trip. The previous counted ECH, ascending single erases on the candidate, erasing while narrow and omitting the temporary mark all give the expected body. The current test for a live narrow predecessor at model.rs:9512 misses T beyond the final tab slot. |
| P2, new | At width 40, write 界 from (2,40) so it wraps. Receive TAB then T from (2,36). Place M at (1,1), clear row 1 in two halves and restore width 80. | Left-first gives 39 SP before T界. Right-first, counted ECH, whole-line EL and every previous-DLL order give the required 79. Moving M to (1,40) changes which order fails. Without T the expected count is 39 and the candidate passes. At width 6 the corresponding pending results are five and eleven. Isolating the wide-continuation exception at model.rs:9147 fixes the case with T and breaks the tab-only case. |
| P2, both DLLs, missing body | Preflush the seven-slot case, visit 79 then 80, write 界 at (1,49) and T at (1,51). Erase 48, then 49–50, then 51. | Six slots survive. The entire revised upper body U = Q + 39 SP + T + 6 SP + Y is due. Direct flush gives 0, upper CRLF gives N then 0 and lower CRLF gives N then 0. Adding vacant column 52 to the final erase gives U, UN then 0, and N then U. Counted 48–51, reversing the operations and simply removing slot 48 with no temporary writes also pass. Changing the erase-length test at model.rs:9531 recovers the body in a diagnostic. |
| P2, both DLLs | Leave the seven-slot case pending, visit 79 then 80, write 界 at (1,48) and T at (1,51). Erase 50–51, then 48–49, then 47. | Both DLLs leave 39 SP after the original T instead of five. Individual descending erases also fail. On the candidate, combining the last two ranges or counting 47–51 leaves five. The test at model.rs:9346 requires a live tab slot in the same erase or a completed prior submission. |
| P2, both DLLs | In that pending case after the width trip, write M at (1,49) and 界 at (1,51). Erase 50–52, starting one vacant cell before the glyph. | Expected Q + 39 SP + T + 7 SP + M + Y. The candidate adds four SP after M and the preceding DLL adds 32. Erasing 50 separately, either before or after 51–52, gives the expected result on the candidate with the same screen. The test for a wide glyph at model.rs:9363 inspects only the start of the erase. |
| P2, both DLLs | At width 40 put TAB at (2,36), 界 at (2,39) and M at (3,2), immediately after the original Y. With bodies pending, visit 39 then 40, erase 40 down to 36 and restore 80. | Expected upper body QYM. Both DLLs insert 79 SP between Q and Y. Counted and ascending erases, and all three orders without the intermediate width trip, give QYM with identical screens and preceding receipts. At width 6 the error adds eleven SP. If an addressed J survives next to M, all orders preserve its correct position and the 79 SP are due. The public bytes establish the failure. Its originating source branch was not isolated. |

**Decision matrix**

Determine the upper and lower body coverage, then the coverage of each
received ending. Follow the surviving owners of an unsubmitted edit even
if the fragment next to a new split already matches its old content.
Preserve the same coverage through a content-preserving width change.
For an erase, determine the surviving glyphs, received spaces, tab slots
and marks once for the whole affected range. A vacant extra cell, a wide
glyph's other half or the order of adjacent erases cannot independently
reopen, consume or reposition the resulting body.

The split examples use X for the previously submitted upper body.
In the cell examples U denotes the surviving upper body, B the lower
body and Z the pending successor. The second flush is 0 in every case.

| State determining what is due | Direct flush | Upper CRLF, then flush | Lower CRLF, then flush |
| --- | --- | --- | --- |
| Both surviving parts match after undo, including when the second split occurred halfway through undo. Both addressed ends are new. | 0 | N → 0 | N → 0 |
| After that undo, a new lower body L is pending. A lone M at the start of the second lower row gives L = M. A visible q behind a full empty soft wrap of width w gives L = w SP + q. | L | N → L | LN → 0 |
| Same lower edit, but the original extension submitted before the undo. The separate upper X is due. | X + L | XN → L | LN → X |
| The upper body is covered with a new ending. The lower body has been flushed, and its ending is still due. The width may change and return. | 0 | N → 0 | N → 0 |
| Same, but a lower CRLF already submitted its body and ending. | 0 | N → 0 | 0 → 0 |
| Cell edit with U, B and Z pending. | U + B + Z | UN → B + Z | BN → U + Z |
| All bodies were preflushed and only U changed. Both addressed endings are available. | U | UN → 0 | N → U |

At width 80 the tested tab and margin cases make the choice of U
observable. Removing the temporary T and 界 leaves five or six actual tab
slots depending on which cell was cleared. In the wrapped 界 case, adding
the surviving addressed T after the tab changes the required padding from
39 to 79 spaces. With Y and only M on the following row, the pending QYM
case needs no gap. An addressed J alongside M requires the 79 spaces.
Choose the byte spelling of an intact tab from its actual serialized column.

**Work per operation and standards**

All three Review 165 performance workloads now produce zero visits in the
separate scans identified there. Three related workloads still introduce
extra work. These counts are branch visits from diagnostic builds.
Both public DLLs returned the same bytes on each performance workload.

| Operation | Added work and control |
| --- | --- |
| Alternate J and K near the end of the next row, then write and erase A in the middle of the preceding unflushed row, 64 times. | At widths 40 / 80 / 240, model.rs:9309 visits 2,432 / 4,992 / 15,232 cells. The previous DLL performs zero such visits. A fixed next row gives zero added visits, and an anchor in column 2 gives 64. |
| Leave a styled vacant cell at the far end of one row. Append M at column 1, readdress that column and send CRLF, 32 times. | At widths 40 / 80 / 240, model.rs:2368 visits 1,240 / 2,480 / 7,440 extra cells. The previous DLL and the default-background control require zero. |
| At width 4, erase the wrapped screen rows in place, leaving only M in the upper-left cell. Scroll down inside the first three rows. | At heights 24 / 80 / 240, model.rs:7009 rechecks 24 / 80 / 240 rows after the preceding search found the last content on row 1. The previous DLL and a mark in column 2 require zero extra visits. |

Standards review found no documented rule violation. One maintainability
finding concerns the duplicated tests for tabs and positive-width cells in
has_text_content and has_recording_column_anchor. The latter's scan also
bypasses the existing text-content visit counter.

All 621 Rust Release tests, the Core suite, the App native UTF-8 baseline,
the 24 original acceptance paths, 171 quota paths and the earlier public ABI
suites passed. All 14 build inputs and the candidate plus three bundled
DLLs match the release manifest. The three supplied Release build logs
report zero warnings and zero errors. Issue #271 remains open.

#### Review 167 — Keeping an edit's owner and a surviving item's column through reflow

The Windows x64 Release candidate was 4CC982D1 and the preceding DLL was
8621D37D. The nine Review 166 Text findings passed in their reported forms
across 98 history, 24 cell and 84 position checks. The comparisons below
use fresh public ABI sessions for direct flush and each addressed CRLF.
N denotes received CRLF, M denotes U+FEFF and SP denotes one ASCII space.
Rows and columns are one-based.

**Text recording results**

| Priority | Reproduction | Expected and observed bytes |
| --- | --- | --- |
| P1, both DLLs | At four columns submit xxxxN. Write x, eight y characters and Z from (1,4). Insert a line at row 2. Clear row 5 and row 4. Visit width 5 and restore 4 before clearing row 3. No addition has submitted. | Direct flush repeats xxxx. Upper CRLF gives xxxxN followed by 0. Lower CRLF gives N followed by xxxx. The expected results are 0, N then 0, and N then 0. At width 80 the duplicate contains 80 x bytes. Omitting the trip or using a single row of y characters passes. During the first resize the upper part loses its submitted body and the identity of the surviving lower edit. The wrap-padding scope created at reflow.rs:1197 takes the path at reflow.rs:609 that skips carrying over this relationship. Preserving it in a diagnostic restores the expected result. |
| P2, new | Receive AAAAZ at four columns. Erase from (1,2) to end of line and clear row 2. Write M at (1,4) and visit width 3 then 4 before submitting. | Expected A + 2 SP + M on direct flush. The candidate gives AM. Upper CRLF similarly gives AMN. At width 80 it loses 78 spaces. The previous DLL and the no-trip route retain the addressed gap. Submitting the body before resize also passes. The mark moves to the start of the narrower continuation, and display_before_format at reflow.rs:681 classifies its preceding positions as display-only at reflow.rs:885. Disabling that classification in a diagnostic recovers the spaces. |
| P2, both DLLs, missing body | Preflush the seven-slot tab case and visit width 79 then 80. Write T at (1,50), then T at (1,48). Erase 47, then 48–52. | Five slots survive and the revised upper body U = Q + 39 SP + T + 5 SP + Y is due. Direct flush gives 0. Either addressed CRLF gives N followed by 0. Counted 47–52, reversing the two erases, and omitting the temporary writes give U, UN then 0, and N then U. The final erase leaves the old recorded width in place. The shortened-tab decision at model.rs:9575 misses the earlier removal of an interior slot. |
| P2, both DLLs | In the pending seven-slot case put M at (1,49), 界 at (1,51) and T at (1,53). Erase 50–53 one column at a time in ascending order. | The upper body should end with seven SP, M and Y. Both DLLs add 32 SP between M and Y. Counted erase on the candidate and descending erase on both give the expected body. After a preflush, erasing 50–52 and then 53 also fails. When the wide glyph disappears, T still follows it. By the time T disappears the wide-glyph evidence used at model.rs:9383 and 9599 is gone. |
| P2, both DLLs | At width 40 receive TAB, T, M, 界 and T from (2,1), overwrite (2,1) with T, then restore width 80. Erase 49–50 followed by 51–52. | Seven original tab slots should remain between T and Y. Both DLLs leave 39 spaces. With an additional 79→80 trip they leave eleven. A single 49–52 erase or reversing the two groups gives seven with the same screen. The discrepancy occurs with pending or preflushed bodies. |
| P2, residual on both DLLs | In the seven-slot case write T at (1,49), M at (1,51) and T at (1,53). Erase 51 before erasing 50–55. | The expected upper body ends in seven SP and TY. Both DLLs insert 31 SP between the last T and Y. The candidate passes if the full erase is performed first, even when followed by the extra erase of 51. The preceding DLL also failed the full erase, so the remaining failing path predates this update. The criterion at model.rs:9545 sees the removed mark only in the first operation. |
| P2, both DLLs | At width 40 write 界 from (2,40) so it wraps. Send TAB at (2,1), one explicit SP at (2,2) and M at (1,40). Visit 39 then 40. Clear the right half of row 1, clear its left half, then restore 80. | The required upper body is 79 SP followed by 界. Both DLLs emit 39 SP. Whole-row and left-first erases give 79 and every order gives 79 without the trip. At widths 6 and 12 the required eleven become five. Pending and preflushed routes agree. At model.rs:9120 the visible space is skipped when looking for a character after the tab. Treating it as a surviving graphic in a diagnostic restores its column. |
| P2, both DLLs | At width 40 put TAB at (2,36), 界 at (2,39), and M at (3,2) after the original Y. Visit 39 then 40, erase 37–40, then restore 80. One original tab slot survives. | Expected Q + 75 SP + Y + M. With bodies pending, counted and both individual orders give 79 SP. With all bodies preflushed, ascending erases give 79 and the other two orders give 75. Without the trip all three give 75. Starting at 38 leaves two slots and requires 76 SP. The projected-wrap update at model.rs:9533 is gated on the tab list being empty. Relaxing that check in a diagnostic recovers 75 in both submission states. |

**Decision matrix**

First determine whether the underlying edit was submitted and whether all
of its surviving parts were restored. Retain that relationship while their
physical rows move or their wrap padding is projected. Determine the upper
and lower ending states separately. For cell edits, determine the final
serialized columns of the surviving items across the entire erase. Temporary
characters, a removed mark, and the order in which their cells were cleared
must all lead to the same surviving body.

Use the logical column occupied before a content-preserving resize to decide
whether a gap before M is needed. An M received at the start of an otherwise
empty continuation requires no preceding physical-row padding. An M addressed
farther along the original row retains the gap to that column even when a
temporary narrower width puts it in column 1. A received space retains its
own column. Each surviving tab slot contributes to the final position.

U, B and Z below denote the upper, lower and following bodies. For the
single-mark example the lower CRLF addresses an independent blank row.
0 means zero bytes. Each final repeated flush produces 0.

| State and deciding condition | Direct flush | Upper CRLF, then flush | Lower CRLF, then flush |
| --- | --- | --- | --- |
| A submitted upper body matches again. All unsubmitted additions have been erased, including across an intermediate resize. Both addressed ends are new. | 0 | N → 0 | N → 0 |
| Only the upper U is pending and both addressed ends are due. In the four-column mark example U = A + 2 SP + M. | U | UN → 0 | N → U |
| That U was already flushed and both addressed ends are still due. | 0 | N → 0 | N → 0 |
| Cell edits with U, B and Z pending. Determine U from the surviving slots, explicit spaces, glyphs and marks. | U + B + Z | UN → B + Z | BN → U + Z |
| All bodies preflushed, U changed and both addressed ends are due. | U | UN → 0 | N → U |
| The bodies and the particular ending being revisited have already been submitted. | 0 | 0 → 0 if the upper end was submitted | 0 → 0 if the lower end was submitted |

**Work per operation and standards**

All three Review 166 performance workloads passed their original controls.
At size 240, the extra visits measured for the changing continuation,
styled mark row and reverse row search fell from 15,232, 7,440 and 240
respectively to zero. Four other workloads added measurable work. These
are instrumented visit counts. The two published DLLs produced identical
Text bytes on each performance workload.

| Priority and operation | Measured work |
| --- | --- |
| P2. Fill a narrowed, wrapped row with Z, put M and J at the start of the next row, then erase the first row one cell at a time from left to right. | The live-graphic search at model.rs:3715 picks the next cell that is about to be erased. At 40 / 80 / 240 columns it visits 819 / 3,239 / 28,919 cells, up from one at each width. This search grows quadratically. |
| P3. Send the same ECH 32 times over a styled vacant range following a tab and a mark. | At widths 40 / 80 / 240, the first-graphic lookup at model.rs:9387 adds 320 / 960 / 3,520 cell visits on top of the erase itself. |
| P3. Leave the only wrap anchor on the left and issue ICH 32 times on the right half. | At widths 40 / 80 / 240, the search of the discarded cells at model.rs:3700 adds 640 / 1,280 / 3,840 visits even though the anchor survives outside that range. |
| P3. Insert one line at row 2 of an already-flushed, wrapped body. | The additional search for an empty-baseline edit at model.rs:6509 visits 9 / 33 / 121 suffix rows as the body grows. |

Standards review found no documented rule violation or separate
maintainability finding. All 623 Rust Release tests, the Core suite, the
App native UTF-8 baseline, the 24 original acceptance paths, 171 quota
paths and the earlier ABI suites passed. All 14 build inputs, the release
candidate and three bundled DLLs match the manifest. The three supplied
Release build logs report zero warnings and errors. Issue #271 remains open.

#### Review 168 — Column edits, split ownership and equivalent erase sequences

The Windows x64 Release candidate was E22C8537 and the preceding DLL was
4CC982D1. All eight Review 167 Text findings passed in their reported
forms across 40 history, 43 cell and 72 position checks. New comparisons
below use fresh public ABI sessions for each ending. Coordinates are
one-based. N is CRLF, M is U+FEFF, SP is one received or serialized ASCII
space and 0 means zero bytes. Arrows separate successive operations.

**Text recording results**

| Priority and affected versions | Reproduction | Expected and observed |
| --- | --- | --- |
| P1, new | At width 4 receive AAAAZ. Use EL from (1,2) and (2,1), write M at (2,2), then DCH one cell at (2,1) and EL from (1,1). | The first flush owes M. The candidate sends M on eight consecutive flushes without input. The previous DLL and writing M directly at (2,1) give M → 0. Leave A intact and the candidate inserts three spaces before M, or 79 at width 80. The format position changes at model.rs:3117 while its positioned flag retains the old column. Updating the flag during the character edit in a diagnostic restores the bytes. |
| P1, both | Submit xxxxN at width 4 and write x, eight y characters and Z from (1,4). Insert rows at 2 and 5, clear rows 3 and 4, and write M at (4,1). The upper X = xxxx, middle M and independent Z are pending. | Direct flush gives XMZ. CRLF on row 3 gives MN → XZ. Row 4 addresses the same middle body but gives MN → XMZ, repeating M. This also occurs at width 80. The submission at model.rs:8043 leaves the middle receipt linked to a pending upper part. |
| P1, both | Submit xxxxN at width 4 and write xyyyyzzzzJ from (1,4). Insert a row at 4, clear row 3 and use EL from (2,2). | U = xxxxy and J are due. Direct flush inserts three spaces between them. Upper CRLF on row 1 gives U + 3 SP + N → yJ, and on row 3 gives the same ending → UJ. The required ending from either row is UN → J. Lower CRLF gives JN → U correctly. Restricting the continuation test at model.rs:7892 to anchors in the same connected part restores all paths in a diagnostic. |
| P2, both | At width 4 receive AAAAAAAAZ. Use EL from (1,2) and clear rows 2 and 3. Write M at (2,1), use ICH one cell there, and resize 4→5→4 before submission. | Expected A + 4 SP + M. Both DLLs give AM. The loss is 80 spaces at width 80. The candidate passes with direct placement at (2,2), without the width trip, or with submission before resize. The diagnostic update at model.rs:3117 also restores the ICH result. |
| P2, both | In the three-body X, M, Z case above, resize 4→5→4 before submission. | Flush inserts four spaces before M. CRLF on the middle body includes the same four spaces before MN. Submitting the independent Z first gives ZN followed by X + 4 SP + M. Width 80 adds 80 spaces. The reflow inspection at reflow.rs:1184 uses the later Z as a column anchor for the cleared intervening row. |
| P2, both, revised body omitted | In the preflushed seven-slot tab case visit 79→80. Write 界 at columns 48 and 49 of row 1 so the glyphs overlap, then T at 51. Erase 48–52. | Expected U = Q + 39 SP + T + 6 SP + Y. Direct flush gives 0 and either CRLF gives only N. Erasing 48–50 then 51–52 gives U, UN → 0 and N → U on the same screen. At model.rs:9591 the removed tab-edge cell has the replaced-slot flag but lacks the erased flag required to shorten the recorded width. |
| P2, both | In the pending seven-slot case put M at (1,49) and T at (1,51). Erase 50–52. | The expected upper body ends with 7 SP + M + Y. A counted erase adds 32 spaces between M and Y. Single-cell ascending erases give the expected bytes. An explicit space in place of T also fails. A wide glyph passes. The follower test at model.rs:9434 accepts a wide glyph only. |
| P2, both | At width 40 receive TAB, T, M, 界 and T from (2,1), overwrite (2,1) with T, and restore width 80. Leave the T at (1,49) and erase 50 before 51–54. | Both DLLs insert 31 spaces between the last T and Y. A counted erase or clearing 51–54 first gives Q + 39 SP + T + 7 SP + TY with the same screen. The surviving T extends beyond the tab, so model.rs:9585 misses the cleared wide cell's mark when the second erase resolves the tail. |
| P2, both | At width 40 write 界 from (2,40) so it wraps. Write another 界 from (2,39), TAB from (2,1), and M at (1,40). Visit 39→40, erase the right then the left half of row 1, and restore width 80. | With bodies pending, the upper body loses the 40 SP before TAB. With bodies preflushed, the direct result is 38 SP + 界界 instead of 78 SP + 界界. Whole-row and left-first erases pass, as does either order without the trip. Accepting a continuation that fills its right margin at model.rs:9153 restores these paths in a diagnostic. |
| P2, new on descending erase | At width 40 receive SP then TAB from (2,36), 界 at (2,39), and M at (3,2) after Y. Preflush, visit 39→40, erase the wide glyph, rewrite it at 39, erase 36–40 and restore width 80. | Counted erase gives Q + 39 SP + YM. Individual erases in either direction give 75 SP. The previous DLL gave 39 in descending order and 79 in ascending order. Omitting the temporary erase and rewrite passes. The projected-width update at model.rs:9643 accounts for the change in descending order. With bodies still pending, the no-trip upper body is QYM and all three orders after the trip insert 75 spaces. |

**Decision matrix**

First resolve which logical body owns each surviving item. A content edit
that moves a mark changes its logical column. A temporary width change
preserves that column. At the start of an emptied continuation, a mark
does not by itself require a whole physical row of spaces. End the search
for an anchor at the next independent body. For the tab cases derive the
upper body's columns from the surviving tab slots, received spaces, marks
and glyphs relative to its submission history. Equivalent erases with the
same surviving items and receipt history must serialize the same columns.

Then consume the pending bodies and the addressed ending separately.
U, V and Z below are the pending bytes of the first, middle and last
bodies in screen order. Concatenation omits separators. Each column starts
from the same state. The CRLF columns include the following flush. Every
subsequent flush with no further input gives 0.

| Pending bodies and ending state | Direct flush | CRLF on U | CRLF on another body |
| --- | --- | --- | --- |
| Only U is due. The other body is empty or was previously flushed. Both addressed ends are new. | U | UN → 0 | N → U |
| U and Z are due after a split. Any surviving physical fragment of U addresses the same new end. | UZ | UN → Z | ZN → U |
| U, V and Z are independently due and all addressed ends are new. | UVZ | UN → VZ | VN → UZ on V, or ZN → UV on Z |
| All bodies have been flushed and the addressed end is new. | 0 | N → 0 | N → 0 |
| The addressed body and its end were submitted and remain unchanged. R denotes all other pending bytes in order. | R | 0 → R when revisiting U | 0 → R when revisiting that other end |

Where U contains a tab, serialize its surviving columns at the actual
output position. For the preflushed two-wide case, direct U is 78 SP + 界界.
After a lower CRLF, U starts a new output line and its expected spelling
is 40 SP + TAB + 30 SP + 界界. Use the bytes for that path.

**Work per operation and standards**

The four Review 167 workloads passed their original controls. At width
240 the first three visit counts fell from 28,919 to 1, 3,520 to 0 and
3,840 to 0. Inserting a line into the 120-fragment case fell from 121
extra row visits to 0. Four adjacent workloads add work. Counts below
are instrumented visits. Both public DLLs emitted identical bytes on each
performance workload.

| Priority | Reproduction | Visits |
| --- | --- | --- |
| P2 | In the live wrapped-row case erase the first Z, set a background color, then erase the remaining cells from right to left. | At widths 40, 80 and 240, the search at model.rs:3759 grows from 40, 80 and 240 to 819, 3,239 and 28,919 cell visits. The repeated suffix search grows quadratically. |
| P3 | On a single unwrapped row place TAB at column 1 and X at the right edge. Write M one cell before X and erase it, 32 times. | The former-mark search at model.rs:9469 adds 1,920, 4,480 and 14,720 cell visits at those widths before checking the wrap condition. |
| P3 | At width 12 wrap onto row 2, clear it, put 40, 120 or 240 marks in column 1, then write and erase another mark at column 3. Send CRLF at the start of row 2 sixteen times. | The format-flag lookup at model.rs:2407 adds 640, 1,920 and 3,840 visits respectively. |
| P3 | Retain a mark at the tab tail and repeatedly write and erase V near the right edge of the row. | Two searches at model.rs:9582 and 9586 add a total of 704, 1,984 and 7,104 visits at widths 40, 80 and 240. The second searches the same range for a stricter version of the condition already found absent. |

The standards review found one duplicated search in the last workload
and no documented rule violation. All 625 Rust Release tests, the Core
suite, the App native UTF-8 baseline, the 24 original acceptance paths
and 171 quota paths passed. The 14 build inputs, the candidate DLL and
the three bundled DLLs match the release manifest. The three supplied
Release build logs report zero warnings and errors. Issue #271 remains open.

#### Review 169 — Submitting at an intermediate width or inside a split part

Windows x64 Release DLL 4660E109 was compared with E22C8537. The 24
history, 36 cell and 38 position checks provided for Review 168 passed.
One branch explicitly reported in that review, erasing the rewritten wide
glyph and its tab with the revised body still pending, remains reproducible.
The preflushed branch passes. Each result below starts a fresh public ABI
session. Coordinates are one-based. M is U+FEFF, N is CRLF, SP is ASCII
space and 0 means zero bytes.

**Text recording results**

| Priority and affected versions | Reproduction | Expected and observed bytes |
| --- | --- | --- |
| P1, both | At width 4 receive AAAAZ, clear rows 1 and 2, write M at (1,4), narrow to 3 and flush before restoring the width. | Expected 3 SP + M once and then 0. Both DLLs return M on each of five consecutive flushes. CRLF on an independent row gives N followed by repeated M. Width 80→79 loses 79 spaces. Restoring width before submission passes. At model.rs:7953 the empty-row search includes a row carrying an addressed mark projected onto column 1. Excluding that row in a diagnostic restores the bytes and the receipt. |
| P1, both | Submit xxxxN at width 4, write x, twelve y characters and Z from (1,4), then insert rows at 2 and 6. Clear rows 3–5 and put t at (3,1) and T at (5,1). The middle body V is t + 7 SP + T. | Direct flush gives xxxx + V + Z. CRLF from the empty interior row 4 submits VN, then flush gives xxxxtZ. Expected xxxxZ. On the candidate, rows 3 and 5 both give VN followed by xxxxZ. Width 80 also reproduces the duplicate. After line feed breaks the soft link at model.rs:6179, the flush compares a shorter serialization of the already submitted first fragment and emits t again. |
| P2, new | Prepare the first mark case but keep A at (1,1). At width 3, move the projected M at (2,1) one column right with ICH and back with DCH. Restore width 4. | Expected A + 2 SP + M, observed AM. The previous DLL and the no-edit control preserve the two spaces. Width 80 loses 78 spaces. A prior flush avoids the extra body. At model.rs:440 the return to the physical first column clears the mark's original logical position. |
| P2, both, revised body omitted | In the preflushed seven-slot tab case visit 79→80, write SP at (1,47) and 界 at (1,49), then erase 48 before 49–50. | Six slots survive. The revised U = Q + 39 SP + T + 6 SP + Y is due. Observed direct flush 0, upper CRLF N → 0 and lower CRLF N → 0. Counted 48–50, reverse order and omitting the round trip give U, UN → 0 and N → U. At model.rs:2977 one erase changes the tab revision and the other shortens the live extent. The required effects occur in different calls. |
| P2, both | In the pending seven-slot case put M at (1,49) and T at (1,51). Erase columns 51 and 52 separately in ascending order. | Expected the upper body to end in 7 SP + M + Y. Both DLLs add 32 spaces between M and Y. The candidate passes with counted 51–52 and in reverse order. At model.rs:9498 the isolated narrow follower requires evidence in the next cell that only exists when that cell was erased earlier. |
| P2, both; counted erase corrected | At width 40 receive TAB, T, M, 界 and T from (2,1), overwrite (2,1) with T, restore 80 and flush. Visit 79→80, write J at (1,49) and 界 at (1,51), then erase 50 and 51–52 separately. | The upper body should end in 7 SP + JY. Both orders of the two ranges insert 3 SP between J and Y. The candidate's counted erase passes. The preceding DLL also added spaces for the counted erase. Erasing the same items at the original width confirms JY in all orders. The search at model.rs:9652 only sees the cleared marked wide cell inside the current erase range. |
| P2, both, Review 168 pending branch | At width 40 receive SP then TAB at (2,36), 界 at (2,39) and M at (3,2) after Y. With the bodies still pending, visit 39→40, erase the wide glyph, rewrite it in place, erase 36–40 and restore 80. | Expected upper U = QYM. Both DLLs insert 75 SP between Q and Y in counted, ascending and descending erases. At width 12 the extra span is 7 spaces. Omitting the trip or the temporary erase and rewrite passes. Preflushing before the trip correctly gives Q + 39 SP + YM. Leaving the explicit space at column 36 also changes the expected geometry. The candidate's empty-fragment handling at model.rs:9722 requires a prior complete submission. Simply admitting the pending case there still adds 39 spaces on a counted erase in a diagnostic. |
| P2, both | In the narrowed 40-column Q/Y case write X at (3,2), J at (2,39), TAB at (2,1) and M at (1,40). Flush, visit 39→40, clear row 1 right half first, then left, and restore 80. | Expected 78 SP + J + SP + YX on direct flush. Observed 38 leading spaces. Whole-row, left-first and no-trip controls give 78. With bodies pending the missing 40 spaces precede TAB. At model.rs:9220 the immediate continuation's last column is empty, but a later graphic in the same connected part fixes the column. Taking that anchor into account in a diagnostic restores all erase orders. |
| P2, both | In the same Q/Y case, with TAB at (2,1) and M at (1,40), flush, visit 39→40, then write X at (3,2) beside Y. Clear row 1 and restore 80. | Expected 40 SP + YX on direct flush. All three erase orders give 8 SP + YX. With bodies pending, expected TAB + 32 SP + YX becomes TAB + YX. The no-trip controls preserve the column. Fresh flush probes agree immediately after X is written, then diverge to 40 versus 41 spaces after the counted erase, and 40 versus 8 after restoring 80. Extending the preceding margin-anchor test alone does not recover these columns. |

**Decision matrix**

Resolve the owning logical part and the logical column of each surviving
item first. A mark can land in physical column 1 through projection or
through a real edit. Preserve the original addressed gap through a
content-preserving resize, including when submitting at the narrower
width. For character insert/delete, update the logical position by the
net movement. A mark newly moved to the true start of an empty continuation
contributes no padding there.

Within a part, retain the columns required by surviving tabs, explicit
spaces and graphics, including a graphic in a later connected fragment.
Stop at an independent part. A series of erases of the same cells shares
one final body comparison, even when the tab slot and the last glyph
disappear in separate calls. Use the actual output position when spelling
a surviving tab. The receipt for a submitted part covers its full body
when LF leaves from any of its physical fragments.

U, V and Z below denote independently pending bodies in screen order.
The CRLF columns show the ending operation followed by a flush. Each
column is evaluated from the same starting state.

| State and deciding condition | Direct flush | CRLF on the named part | CRLF on another part |
| --- | --- | --- | --- |
| Only U is due, and both ends are new. Examples include U = 3 SP + M at width 3 and U = A + 2 SP + M after an inverse pair of edits. | U | UN → 0 | N → U on an independent blank or a body previously flushed |
| U, V and Z are due. The first, interior and last physical fragments of V share the same end. | UVZ | VN → UZ from any fragment of V | UN → VZ on U, or ZN → UV on Z |
| Bodies were flushed before an erase. Determine whether the final surviving tab slots, spaces, mark and glyphs revise U. Both ends are new. | U if revised, otherwise 0 | UN → 0 if revised, otherwise N → 0 | N → U if revised, otherwise N → 0 |
| The body has been submitted without an ending. R is the other pending content. | R | N → R for its first ending | Submit the addressed body's own bytes and ending, then flush what remains |
| Both the named body and its ending were submitted and remain unchanged. | R | 0 → R | Apply the same two receipt tests to the other part |

Every second direct flush without new input returns 0. This includes a
session that stays at its intermediate width.

**Work per operation and standards**

At width or population 240 the four Review 168 workloads went from
28,919 to 239 cell visits, 14,720 to 0 cell visits, 3,840 to 0 flag
visits and 7,104 to 0 cell visits. Both public DLLs gave the same bytes
on each performance workload. The following counts are instrumented visits.

| Priority | Workload | Observed change |
| --- | --- | --- |
| P2 | Keep a live graphic on the left. With a colored background, write V and immediately erase it, moving the position one cell right each time. | At widths 40, 80 and 240 the rightmost-graphic lookup at model.rs:3809 adds 741, 3,081 and 28,441 cell visits. The repeated unsuccessful suffix search grows quadratically. |
| P3 | Fill a wrapped body, place Z on the following row, and use styled EL from column 2 of each row. Flush. | At 40×8, 80×16 and 240×32, reevaluating the row end at model.rs:7958 adds 320, 1,280 and 7,680 cell visits. |
| P3 | Use the same preparation and widen by one column. | The reflow check at reflow.rs:1262 adds 640, 2,560 and 15,360 cell visits for the same sizes. |
| P3 | Write and erase a wide glyph after a tab, leave a T beyond the tab and rewrite and erase V near the right edge 32 times. | The wide-tail search at model.rs:9654 adds 288, 928 and 3,488 cell visits for widths 40, 80 and 240. |
| P3 | On a 12-column row put 40, 120 or 240 marks in column 2, then DCH once there. | Updating the positioned count at model.rs:432 adds 80, 240 and 480 flag visits across the display and Text projections while discarding every flag. |

The standards review found no documented rule violation. The same wrap
decision and cache update appear in submission at model.rs:7958 and reflow
at reflow.rs:1262. Separately, the fallback at model.rs:3809 for a live
witness without the rightmost flag has no producer in the current code.
All 627 Rust tests in both Debug and Release, the Core suite, the App native UTF-8 baseline,
24 original acceptance paths and 171 quota paths passed. Fourteen build
inputs and the candidate and three bundled DLLs match the manifest. The
three supplied Release build logs report zero warnings and errors.
Issue #271 remains open.

#### Review 170 — Where equivalent Text edits diverge

The Windows x64 Release candidate was B2849122 and the preceding DLL was
4660E109. All nine Review 169 Text findings passed in their reported forms
across 36 history, 19 cell and 36 position checks. The five prior performance
workloads also improved. The comparisons below used fresh public ABI sessions.
N denotes CRLF, M denotes U+FEFF, SP denotes one ASCII space and 0 denotes
zero bytes. Coordinates are one-based. Each arrow separates operations.

**Text recording results**

| Priority and versions | Reproduction | Expected, observed and control |
| --- | --- | --- |
| P1, both | At width 4 receive AAAAAAAAZ, clear all three rows, then write t, M and T at the start of rows 1, 2 and 3 respectively. Send CRLF from row 2. | The logical body V is t + 3 SP + M + 4 SP + T. Expected VN → 0. Observed VN → tM. Preflushing gives N → tM instead of N → 0. CRLF from either outer row passes. Width 80 and a five-fragment body also reproduce the duplicate. At model.rs:8201 and 8233 the treatment of preceding padding depends on whether the cursor row or a preceding row contains text. A mark contributes bytes but occupies no column. The LF changes the physical link, exposing a second comparison of an already submitted prefix. |
| P2, both | At width 4 retain A at (1,1) and M at (1,4). Narrow to 3, insert one cell at (2,1), visit 4→3 before deleting one cell at (2,1), then restore 4. | Both displays show A + 2 SP + M. Both Text flushes give AM. Width 80 loses 78 spaces. The candidate passes when the intermediate visit is omitted. Both paths also agree when observed before DCH. Reflow clears PROJECTED_FORMAT_ANCHOR when copying the mark at a nonzero column at reflow.rs:592. The subsequent DCH to the first physical column clears POSITIONED_FORMAT at model.rs:468. |
| P2, both, revised body omitted | Preflush the seven-slot tab case, visit 79→80, write 界 at columns 47, 49 and 51, then erase 48–51 in ascending single-cell calls. | Five slots survive. Expected U = Q + 39 SP + T + 5 SP + Y. Observed direct flush 0 and either CRLF N → 0. Counted, reverse and original-width erases recover U. In the counted path the shortened-tab decision at model.rs:9832 sees both the clipped slot and reduced body extent. None of the four individual erases sees both. |
| P2, both | With the seven slots pending, write M at 49, T at 50 and J at 52. Erase 51–52 together. | Expected upper body ends in M + SP + TY. Observed 30 extra spaces between T and Y. Ascending single erases, the source-width control and omitting temporary J give the expected bytes. The surviving T keeps the body endpoint past M. Clearing the preceding blank in its own operation changes the decision about padding at model.rs:9868. |
| P2, new | At width 40 write TAB, T, M, 界 and M from (2,1), overwrite (2,1) with T and restore 80. Write 界 at 50 and 53, then erase 50–54 individually in ascending order. | Expected upper U = Q + 39 SP + T + 7 SP + TY. Candidate inserts 31 SP between the last T and Y. With an extra 79→80 visit before the writes it inserts 5. Counted, descending, source-width and previous-DLL comparisons pass. At model.rs:9578 the later surviving mark hides the earlier mark next to the tab when only the earlier one is erased. Giving the erased mark precedence in a diagnostic restores the expected bytes for individual and overlapping erases. The final display and prior emitted bytes agree across the erase orders. |
| P2, both | At width 40 overwrite Y with X at (3,1), write TAB at (2,1), write M at (1,1), then preflush. Clear the first row and restore 80. Compare with the same operation after a 39→40 visit. | The source-width erase at 80 and both half-row erase orders give 80 SP + X. Whole-row ECH or EL gives 40 SP + X without the visit and 10 SP + X after it. The screen and previous outputs agree. CRLF on the independent lower part still leaves the wrong gap in the subsequent upper bytes. The tab-only continuation and an X at the first column of the following fragment exercise the anchor selection at model.rs:9261. |
| P2, both | At width 40 receive SP then TAB at (2,36), write 界 at (2,38), put M at (3,2) after Y, and preflush. Erase 37–40 and restore 80. Column 36, containing the explicit space, survives. | Expected Q + 75 SP + YM. Counted gives 75. Single-cell erases in either order give one space. The equivalent erase of original columns 77–80 gives 75 in both counted and split forms. The width trip and temporarily rewriting the glyph are unnecessary. Direct flush, upper CRLF and lower CRLF followed by flush all expose the same discrepancy. |

**Decision matrix**

Determine the logical positions and surviving body for each part, then use
its submitted spans and ending receipt to determine which bytes are still
due. A mark has a byte spelling even at zero display width. Preserve its
logical column across layout changes, including an intermediate layout
while a reversible edit is in progress. Counted and split erases must
agree when they remove the same complete glyphs, tab slots and marks with
no intervening write, layout change or submission. Preserve the location
of any explicit space or tab position that survives. Earlier submissions
can change the result. Compare equivalent paths from the same receipts.

| Deciding state | Direct flush | CRLF on the named part, then flush | CRLF on another part, then flush |
| --- | --- | --- | --- |
| V alone is pending, its end is new. The addressed physical fragment may have graphics, only a mark, or no items. | V | VN → 0 from any fragment of V | N → V on an independent blank with a new end |
| U alone changed following a preflush. Both ends are new. Resolve the final tab slots and columns before comparing the revision. | U if changed, otherwise 0 | UN → 0 if changed, otherwise N → 0 | N → U if changed, otherwise N → 0 |
| U, V and Z are independently due in screen order. | UVZ | VN → UZ on any fragment of V | UN → VZ on U, or ZN → UV on Z |
| Named body is covered. R denotes other pending bodies. | R | N → R for a new end, or 0 → R for an unchanged submitted end | Evaluate the addressed part's own body and ending receipts |

Every final repeat flush gives 0. Where a surviving tab is involved, derive
its byte spelling at the actual output position. For the 80 SP + X control,
a lower CRLF resets the output column and the following flush spells that
upper body as 40 SP + TAB + 32 SP + X.

**Why the fixes have not converged**

The acceptance contract gives a determinate outcome for these pairs. A
width-only round trip preserves logical content, an unchanged flush
consumes its pending spans exactly once, and equivalent erases leave the
same revised body. Each failure has a passing control under the same
contract. The comparison points to two coupled implementation decisions.

1. Some recording information is inferred from the current physical
   fragment. A positioned mark can be projected onto its first column or
   moved there by DCH. Its final cell coordinate cannot distinguish those
   histories. The interleaved ICH/resize/DCH test identifies the operation
   that discards the distinction. The middle CRLF case exposes a separate
   consequence: once LF breaks a display link, a new comparison of the
   shorter prefix can make bytes that were just submitted appear due.
2. Erases update recording state using evidence from the present range:
   which mark is last, whether a tab slot changed, whether the live extent
   shortened, and which neighboring cells still carry provenance. A
   counted erase can see two facts together that individual erases see in
   different calls. A later mark can hide the one actually erased. The
   three-wide test loses a whole revision this way. The two-mark test
   produces a new regression in a previously passing erase order.

Row already holds logical positions and submission records alongside
physical cells, layout padding and per-fragment flags (model.rs:195).
This version shares the wrap-column decision between submission and
reflow through RecordingWrap (model.rs:1714, reflow.rs:1270). The
remaining disagreement arises where edits update those inputs and where
a body receipt survives a display-link change.

A focused next step is to give one operation responsibility for deriving
the surviving logical spans of an edit and comparing them with the
submitted revision. Preserve each surviving item's logical position and
source, the coverage of already emitted spans, and the separate ending
receipt. A content-preserving reflow maps those spans to physical rows.
A CRLF consumes the spans of its logical part before changing the display
link. An insertion, clipping edit or retirement should have an explicit
rule for the affected spans. This is a proposed implementation direction.

An independent check need only model these supported Text operations for
short logical lines. Start with expected logical items, columns, pending
spans and endings. Compare the public ABI at each receive, addressed CRLF,
flush and repeat flush. Exercise equivalent partitions of a fixed erase,
CRLF from each fragment, and width changes before, between and after inverse
edits when nothing is clipped. Vary pending versus preflushed inputs and
cover multiple marks and wide glyphs. Keep fixed byte examples to catch
equally wrong answers on both paths. The new test at lib.rs:5260 covers
adjacent ICH/DCH; inserting a content-preserving resize between them
exposes precisely the missing transition. Retain the shortest failing
traces in the checked-in suite and continue measuring work per operation.

**Work per operation and standards**

All five prior workloads improved. At the largest sizes the advancing
overwrite/erase search fell from 28,441 visits to 0, the marked tab-tail
search from 3,488 to 0, and the flag-removal scan from 480 to 0. The
measured row-end visits for flush fell from 23,041 to 7,681 and for widening
from 47,078 to 16,356. The counters measure visits to individual cells, rows or flags.
All compared public DLL outputs agreed on the performance cases.

| Priority | Workload | Change from preceding DLL |
| --- | --- | --- |
| P3 | Keep A at the left, erase the right edge with a background color, and repeat a half-row ICH at column 2. | After warm-up, 32 insertions add 1,280, 2,560 and 7,680 cell visits at widths 40, 80 and 240. The clip search at model.rs:3832 revisits the vacant suffix. |
| P3 | Retain a tab-only continuation with a long cleared tail. Repeat full-row ECH on the first row 16 times. | At 8, 32 and 120 rows, the anchor search at model.rs:9261 adds 112, 496 and 1,904 row visits. The same suffix is checked again on an unchanged erase. |

The standards review found no documented rule violation. Erase and reflow
still update related mark/tab information at several sites. All 629 Rust tests in both Debug and Release, the Core suite, App native UTF-8 baseline, 24 original acceptance
paths and 171 quota paths passed. Fourteen build inputs and the candidate
and three bundled DLLs match the manifest. The three supplied Release
build logs report zero warnings and errors. Issue #271 remains open.

#### Review 171 — What survives an equivalent edit

The Windows x64 Release candidate was 6769266D and its predecessor was
B2849122. All seven Review 170 Text findings passed on their original
inputs. The two previous performance workloads also improved. Six nearby
Text cases still fail in fresh public ABI sessions. Two of the six passed
on the preceding DLL. Coordinates below are one-based. M denotes U+FEFF,
N denotes CRLF, SP denotes one received/output ASCII space, and 0 means
zero bytes. Each output comparison starts with the same prior submissions.

**Text recording results**

| Priority and affected DLLs | Reproduction | Expected result, observation and control |
| --- | --- | --- |
| P1, candidate only | At width 4 receive AAAAAAAAZ, clear the three rows, write M at (2,2) and t at (3,1), then send CRLF on row 2. | The complete body V is 5 SP + M + 3 SP + t. Expected VN → 0. The first output is correct, but flush repeats 5 SP + M. After a preflush, N → 0 instead gives N → 5 SP + M. Either outer fragment, M at (2,1), an x in place of M and the preceding DLL pass. Width 80 repeats 81 SP + M. The stopping condition in model.rs:8238 discards the submitted padding before a positioned mark. A diagnostic build using the existing recording-column-anchor predicate passes the failing cases and the column-one control. |
| P2, candidate only for descending narrow erases | In the Review 170 Q/Y setup at width 40, write SP then TAB at (2,36), 界 at (2,38), and M at (3,1) before Y. Preflush, erase 36–40 and restore width 80. | A counted erase, ascending single erases and descending single erases in the preceding DLL give U = QMY. Descending single erases in the candidate insert 39 SP between Q and M. The screen and previous output agree. Erasing only 37–40 instead leaves the explicit space in place and correctly preserves its position. The promotion at model.rs:9307 records the earlier fragment's padding while column 36 is still present. |
| P2, both | At width 4 receive AAAAZ, leave only A in row 1, clear row 2 and put M at its start. At width 3 insert two cells before A. Visit 4→3, then delete the same two cells. | Expected AM, as before insertion and after the inverse pair without the width visit. The result is A + 2 SP + M. The cells, marks and display match the control. The live extent returns to 1, but the recording width set on reflow stays at 3 when the body is collected at model.rs:7999. At width 80 the surplus reaches 78 spaces and causes an already flushed body to be submitted again. |
| P2, both | Preflush the seven-slot tab setup, visit 79→80, write 界 at columns 45, 47 and 49, then erase 46–49 from right to left. | Only three slots survive. U = Q + 39 SP + T + 3 SP + Y. Expected U on flush and UN → 0 on upper CRLF. Observed 0 and N → 0. Counted, ascending and source-width erases produce U. The final single erase inspects a smaller range at model.rs:9865 and misses the adjacent slot erased by the preceding operation. |
| P2, both | At width 40 write TAB,T,M,界,M,T,M from (2,1), overwrite (2,1) with T, restore 80 and put 界 at 51. With all three bodies pending, erase 50–53 together. | U = Q + 39 SP + T + 7 SP + TY. The candidate and its predecessor add 31 SP between the last T and Y in U. Ascending single erases and the equivalent source-width erase produce U. The independent bodies B repeated 80 times and Z remain due in order. The mark chosen at model.rs:9601 is the last one erased, which hides the earlier erased mark adjacent to the tab. |
| P2, both | In the Q/Y setup at width 40, put M at (3,1), TAB at (2,36) and M at (1,1). Preflush, clear row 1 and restore 80. Compare with an extra 39→40 visit immediately before clearing the row. | The source-width erase and the narrow erase without the extra visit give U = 4 SP + M + Y. With the visit, the same flush gives 40 SP + M + Y. Both half-row erase orders agree with the full erase within each layout. The screens and previous bytes match. With the body pending, the visit also changes the spelling to 36 SP + TAB before M. A downstream tab's output position changes even though no new input changed its logical position. |

**Decision matrix**

First resolve the logical body in each independently recordable part.
Use the surviving graphics, explicit spaces, tab slots and zero-width
marks with their logical positions. A width-only visit, an inverse edit
that restores all items, or any partition of an equivalent erase must
produce the same body for the same prior receipts. This equivalence
requires the same complete glyphs and slots to survive and no intervening
write or submission between erase calls. An explicit space that survives
remains an anchor. Removing that space requires reevaluating any padding
whose only justification was that anchor. Spell a surviving tab at the
actual Text output column for the selected operation.

Let U be the selected body and D its due bytes. D is U when the whole
body is due, or just the due spans when a prior submission covers part
of it. A and B are the other pending bytes before and after U,
respectively. Concatenation represents a single output and
each arrow separates a CRLF from the following flush.

| Final logical state and receipts | Direct flush | CRLF on any physical fragment of U, then flush | CRLF on another independent blank with a new end, then flush |
| --- | --- | --- | --- |
| U has due bytes D and its end is due | A D B | D N → A B | N → A D B |
| U's current body is covered, its ending is due | A B | N → A B | N → A B |
| Both U's current body and its ending are covered | A B | 0 → A B | N → A B |

For an independent nonblank selection, apply the same rows to that part.
For example with U,V,Z due in order, CRLF on V gives VN → UZ.
Every final repeat flush gives 0. The three decisions are whether the
surviving body changed, whether its bytes are covered, and whether that
part's ending is covered. Physical row number, mark count and erase order
can affect how state is updated, but cannot independently decide any of
these outcomes.

**Why fixes continue to uncover adjacent failures**

The paired controls give determinate answers under the existing contract.
Two implementation mechanisms account for several of the failures.

1. Reflow, editing and submission each interpret physical row state.
   Reflow can record the width reached during a temporary insertion. DCH
   restores the live extent without restoring that recording width. On
   a different path, LF treats a row with a positioned mark as empty for
   the purpose of preserving already submitted padding. A single logical
   fact, which columns belong to this part's body, has multiple decision
   sites. Their answers first diverge when operations are composed.
2. Some erases decide the fate of a gap using one mark, the current edit
   range or an anchor present during an intermediate step. A counted erase
   can hide an earlier mark. A split erase can finish a shortened tab after
   the evidence for shortening has moved outside its current range. A gap
   can be promoted before a later erase removes its last explicit anchor.
   Disabling the promotion at model.rs:9307 in a diagnostic DLL removes
   all 39 unwanted spaces from the descending erase. The same change
   breaks the Review 170 case that retains column 36, reducing its 75
   required spaces to one. Both results depend on whether the explicit
   anchor survives the complete edit.

For the next fix, have all three transitions consume the same account of
surviving logical positions and update the submission receipts against
that result. As an independent test oracle, compute the expected bytes of
the short input traces from the logical items and initial receipts.
Compare counted, ascending, descending and resize-interleaved paths with
those bytes after both direct flush and CRLF. Keep an absolute expected
output in the test: two paths that lose the same bytes also compare equal.

**Work per operation**

| Priority | Workload | Measured additional work in the candidate |
| --- | --- | --- |
| P3 | Keep A at column 1, write V at the right edge, then insert one cell at column 2. Repeat 32 times. | The reverse search for the last surviving graphic at model.rs:3839 adds 2,560 / 5,120 / 15,360 cell visits at widths 40 / 80 / 240. Both versions spend 64 visits inspecting the clipped cells. |
| P3 | In the narrowed Q/Y setup keep an explicit SP at width minus 4, then TAB, a wide graphic and a mark on the next row. Erase single cells from column 2 through width minus 5. | The prefix search at model.rs:9305 adds 595 / 2,775 / 27,495 cell visits at widths 40 / 80 / 240 on the warmed-up sweep. Prior submission makes no difference. |

The public and instrumented DLLs agree on the bytes for both workloads.
On the two original Review 170 workloads, 7,680 repeated clip visits at
width 240 fell to 0 and 1,904 row visits at 120 rows fell to 119.
The standards review found no documented rule violation. Rust Debug and
Release each passed 630 tests. The Core suite, 24 original ABI acceptance
paths and 171 quota paths passed. Fourteen build inputs and the three
bundled DLLs match the manifest. The three supplied Release build logs
report zero warnings and errors. Both DLLs passed the App native UTF-8
baseline in the same isolated test directory. Initial runs in the
delivered directory exceeded the 15-second receive deadline. A separate
rerun there passed. Issue #271 remains open.

#### Review 171 implementation follow-up — Preserve edit provenance across layout changes

The implementation uses the same recording-column-anchor predicate for CRLF
receipt trimming as for logical-body positioning. A positioned zero-width
mark therefore keeps the padding that was just submitted; disconnecting a
display wrap does not make those bytes due again. Body coverage and ending
coverage remain separate.

Position information now follows the edit that owns it. ICH/DCH transport a
reflowed body extent when the following fragment contains only an unpositioned
mark. A surviving positioned space can own the promotion of the preceding
wrap's padding. Reflow carries that ownership with the space, and removing
the space releases only its promotion. This distinguishes the two opposite
controls: retaining the explicit space must preserve its columns, while
erasing it must not preserve an intermediate erase order's columns.

Erasure selects the relevant tab-boundary mark from all affected marks,
including a surviving boundary mark, rather than using the last mark on the
row. Comparing a shortened submitted tab includes slots removed by earlier
erase calls. A display-only gap before a displaced tab does not justify
restoring an erased prefix's former width; a tab at the retained prefix or
a surviving graphic still preserves the corresponding position.

These changes address the review's convergence concern by carrying the
necessary position and edit provenance to the shared receipt comparison.
They do not introduce a new recording specification or claim a complete
replacement of the physical-row representation. Regression cases assert
literal expected bytes for direct flush, CRLF on each selected fragment,
and an empty subsequent flush. They include inverse column edits with an
intervening reflow, full and partitioned erasure, multiple erased marks,
retained versus erased explicit spaces, and old projected-tab controls.

The two reported extra scans are also addressed. When clipping leaves one
graphic, its first and last positions coincide, so the search alternates
between both edges instead of traversing a long blank prefix or tail. An
additional opposite-edge regression case bounds both placements. The first positioned
space is cached by row identity and content revision; layout replacement
invalidates the cache. Neither optimization changes the emitted bytes.

The delivered Windows x64 Release DLL is `3D8F3A6F` (full SHA-256
`3D8F3A6FAE34CC4A0B7AE1B3F2F74F4692C6B6F05EB8A6E33AE6461AB04CA6D9`).
Its 14 source inputs and all three bundled copies match the manifest in
`artifacts/terminal-followups-271/native-review171-final/terminal-build.json`.

| Verification | Result and evidence |
| --- | --- |
| Rust Debug | 636 passed, including six new regression tests; `artifacts/r173/debug-final-edge.log`. |
| Rust Release | 636 passed; `artifacts/r173-release-final-edge.log`. |
| Public ABI | Original 24 acceptance paths, 171 quota paths, retained Review 126–170 regressions, the six current findings and added erase/receipt controls passed; `artifacts/r173-verify-final-edge.log`, `artifacts/r173-abi-final-edge.log`, `artifacts/r173-extra-final-edge.log`, `artifacts/r173-targeted-final-edge.log`, and `artifacts/r173-root-matrix-delivered.log`. |
| Managed delivery | Core's 107 checks and App `--native-utf8-baseline` passed in the normal Windows environment. All three Release builds reported zero warnings/errors; `artifacts/r173-managed-final-edge.log` and `artifacts/r173-managed-tests-final-edge.log`. |
| Instrumented work | At widths 40 / 80 / 240, retained-graphic search visits fell from 2,560 / 5,120 / 15,360 to 64 / 64 / 64. Warmed-up explicit-space prefix scans fell from 595 / 2,775 / 27,495 to 0 / 0 / 0. These are cell visits, not elapsed-time claims. Public and instrumented bytes match; `artifacts/r173-perf-delivered.log`. |

The opposite-edge clipping control and interposed resize controls also pass.
This follow-up does not close #271.

Evidence-handling note: the first verification runner retained the previous
`r172-official-126.log` through `r172-official-151.log` output names and
overwrote those 26 generated logs. Its intermediate outputs were preserved in
`artifacts/r173-recovered-verification/`. The 26 reference logs were regenerated
with the original scripts and DLL 6769266D; all reference checks passed. No
pre-write hashes were available, so exact identity with the former log files
is unverified. Subsequent verification uses `r173-official-*` paths. Original
source snapshots, comparison DLLs and reviewer reproduction files were not
modified.

#### Review 172 — Which edits change the recorded body

The Windows x64 Release candidate was 3D8F3A6F and its predecessor was
6769266D. Both original performance cases improved and all six Review 171
Text cases passed on their reported inputs. The findings below were
reproduced using fresh sessions of each public DLL. M denotes U+FEFF, N
denotes CRLF, SP denotes one ASCII space and 0 denotes zero bytes.
Coordinates are one-based. An arrow separates successive operation results.

To prepare Q/Y, start Text recording at width 80. Receive 80 A characters,
80 B characters and CRLF. At (1,1) erase to the end of the row. Insert a
row at (2,1), write XY from (1,80), insert one cell at (1,2), then write
Q at (1,1). Send CRLF at (2,2), write Z at (4,1) and narrow to 40.

**Text recording results**

| Priority and affected versions | Reproduction | Expected result and evidence |
| --- | --- | --- |
| P1, both | At width 4 create three soft-wrapped rows with AAAAAAAAZ, clear them, write TAB at (2,1) and q at (3,1). Flush 8 SP + q, insert one cell at (2,1) and send CRLF from each row in separate runs. | Direct flush is 0 and all three CRLF calls emit N. The following flush must be 0 for every fragment. Row 2 instead replays 5 SP + TAB and row 3 replays 5 SP + TAB + q. Row 1 passes. Moving the insert before the initial flush also passes. The whole-line comparison at model.rs:7674 accepts an unchanged spelling at the current output column, but leaves a tab shape change outstanding. Accepting that spelling in a diagnostic DLL eliminates the replay. Width 80 reproduces when the tab and insert are at column 73. |
| P2, candidate regression, one cause with two effects | In the Review 171 Q/Y setup at width 40 put a space at (2,36), J at (2,38) and M at (3,1). Preflush, erase 37–40, restore 80. Repeat without writing J, so the erase targets already empty cells. | With J, expected Q + 75 SP + M + Y. A counted erase and the predecessor preserve the position. Split erases on the candidate give Q + SP + M + Y. Without J, the current body was already submitted. Every erase order makes the candidate output Q + SP + M + Y instead of 0. Omitting the erase or using the predecessor gives 0. A diagnostic bypassing only the tab-or-prior-promotion prerequisite at model.rs:9367 fixes both. Invalidating only the cache leaves both failures intact. |
| P2, both | Retain A and M on the first and third wrapped rows, leaving the middle row empty. At width 3 insert two cells before A, visit 4→3, delete the two cells, and restore 4. | Expected AM, or 0 if AM was previously submitted. Both versions give A + 2 SP + M. Width 80 gives 78 extra spaces with a 78-cell inverse pair. Removing the middle row from the fixture reproduces the original case which now passes. The look-ahead at model.rs:9468 checks the next physical row. Extending it within the same part through the empty continuation restores both fresh and submitted cases in a diagnostic DLL. |
| P2, both | In the preflushed seven-slot tab setup, write 界 at columns 46 and 48. Erase 47–49, which also removes the left half of the first glyph at 46. | Four slots survive. Expected Q + 39 SP + T + 4 SP + Y. A counted or ascending erase instead leaves 39 SP before Y. Descending passes on the candidate, and directly erasing the overwritten slots without the temporary glyphs passes on both. At model.rs:9847 the expanded erase ends beyond the submitted tab. Searching from that end back to the earlier tab endpoint produces no range. The later fallback restores the physical width. |
| P2, both | At width 40 receive TAB,T from (2,1), overwrite (2,1) with T and restore 80. Before the first flush, add M at (1,54), then erase that cell. | Expected U = Q + 39 SP + T + 7 SP + TY, followed by the pending independent bodies in order. Both versions insert 31 SP between the final T and Y. The same erase without M, a T received at width 80, and a separate preliminary erase of column 53 produce U. The surviving reflowed T lacks the physical-cell flag consulted at model.rs:9939. A preflush before adding M gives the correct 0 on removal. |
| P2, both | Repeat the Review 171 erased-anchor case with SP,TAB at (2,36), 界 at (2,38) and M before Y. Preflush and restore 80 **before** erasing the equivalent columns 76–80. | U = QMY. Ascending and descending single erases produce U, as do all three orders at width 40 on the candidate. At width 80 a counted erase gives Q + 78 SP + M + Y on both versions. The final screens and prior bytes match. Upper CRLF submits the surplus before N, and an independent lower CRLF leaves it for the following flush. |
| P2, both | At width 40 overwrite Y with SP at (3,1), put TAB at (2,36) and M at (1,1), and preflush. Replace that SP with X, clear row 1, then restore 80. | A full-row ECH gives 40 SP + X. Erasing the two halves in either order gives 80 SP + X. Clearing the same columns after widening gives 79 SP + X. All three have identical final screens and prior receipts. The disagreement between the full and split erases at **the same width** establishes the defect independently of the cross-width control. An absolute space count for this preparation is not inferred from a majority of the DLL outputs. |

**Decision matrix**

First establish which logical items survive, their positions, and the part
to which they belong. An empty soft-wrapped fragment can separate related
items. A detached or independently inserted part ends that search. Erasing
a wide glyph includes both halves. Only the surviving tab slots and anchors
can justify a gap. Equivalent erases and content-preserving width visits
must give the same result for the same initial receipts. Evaluate tab
spelling at the actual output position before updating body and ending
receipts. Reaching a new output column after CRLF cannot undo that update.

| State after the edit | Direct flush | CRLF on any fragment of this part → flush | CRLF on an independent blank with a new end → flush |
| --- | --- | --- | --- |
| D bytes of the selected body are due, in addition to independent pending bytes A before it and B after it. Its end is due. | A D B | D N → A B | N → A D B |
| Selected body is covered, including an unchanged spelling after a tab edit or an erase of empty cells. Its end is due. | A B | N → A B | N → A B |
| Both selected body and end are covered. | A B | 0 → A B | N → A B |

Every final repeat flush gives 0. An independent nonblank part applies the
same rule to its own due bytes. In the displaced-tab case the exact padding
is still under investigation, but this matrix already excludes different
bodies from equivalent counted and split erases.

**Why these fixes have not converged**

The failing controls expose two distinct losses of information. First,
eligibility to preserve a logical position depends on a physical proxy:
a live tab, an immediately adjacent mark, an erase range wholly within
the previous tab, or a cell flag identifying a tab follower. The position
can still matter after any of those proxies disappears. The diagnostic
which bypasses the live-tab prerequisite recovers the 75 columns for a
surviving space and the prior receipt for the same space on an untouched
body. At width 80 a separate trace after removing the original anchor
shows that a counted erase leaves the recording extent at 79, while the
split erase reduces it to 1. Second, the recording code can decide that a body needs no output
without accepting the tab spelling on all participating rows. The next
comparison then uses the post-CRLF column and finds work that had already
been covered. The width-4 CRLF case distinguishes this second mechanism
from an incorrectly calculated body extent.

Give the erase, shift and reflow paths one shared rule for resolving the
final extent and logical position of the affected items within their
recording part. Give the submission path one rule for accepting equivalent
tab spelling and body coverage, including the zero-byte outcome. Keep the
ending receipt separate. Short regression tests should specify literal
expected bytes for a fresh body, a covered body and a real revision.
Vary the erase partition, the location of a blank wrapped fragment and
the side of the edit on which a resize or flush occurs. Include an empty
erase and an inverse edit as controls. Compare every selected CRLF and
subsequent flush as well as the direct flush.

**Work per operation and standards**

| Priority | Workload | Cell or mark inspections on predecessor → candidate |
| --- | --- | --- |
| P3 | Keep A in the middle, write V on the right edge and insert one cell after A, 32 times. | The alternating-edge search at model.rs:3871 changes 1,344 → 2,496, 2,624 → 5,056 and 7,744 → 15,296 at widths 40, 80 and 240. The old left-edge workload improves to 64 visits at all widths. |
| P3 | Preflush the narrowed Q/Y setup with the positioned space at width minus 4. Write V and erase it at (2,2), 32 times. | The prefix search at model.rs:3907 changes 32 → 1,152, 32 → 2,432 and 32 → 7,552. A write invalidates the cached first space. For the original sweep with no intervening writes, the warm cache takes 0 visits. |
| P3 | On an unwrapped 80-column row put TAB, then 8, 40 or 240 copies of M at column 20, and A at 70. Erase the blank at 50, 32 times. | The old endpoint selection reads the last mark 64 times. The candidate adds boundary searches with 448, 704 or 960 predicate comparisons respectively. The eligibility check for trimmed wrap padding occurs after those searches at model.rs:9695. These figures exclude the shared mark-search work. |

The public and instrumented DLLs agree on the bytes for the three
workloads. Standards review found no documented rule violation. The
recordable positioned-space predicate is repeated in model.rs and reflow.rs.
Rust Debug and Release each passed 636 tests. Core passed 107 checks and
the delivered App passed its native UTF-8 baseline. The original 24 ABI
acceptance paths, 171 quota paths and previous targeted checks passed.
All 14 inputs and the three bundled DLLs match the candidate manifest.
The three supplied Release build logs report zero warnings and errors.
Issue #271 remains open.

#### Review 172 implementation follow-up — Accept receipts and retain position owners

The submission path now accepts an equivalent tab spelling on every row
of the selected body even when that operation emits zero bytes. It does
so before a CRLF changes the output column. The following flush therefore
uses the accepted receipt instead of re-evaluating the old tab shape at
the new column. Ending receipts remain separate.

Position maintenance now follows the surviving item rather than a live-tab
prerequisite. A received glyph replacing an addressed space inherits that
space's position anchor. An explicit space can preserve a preceding gap
without a tab, and removing that anchor releases its padding even after
reflow has placed both on one physical row. Inverse cell shifts look through
empty continuations within the same recording part; an independently inserted
row ends the search. Erasure compares the glyph-expanded range and already
erased interior tab slots with the submitted tab endpoint. A reflowed glyph
immediately following the tab supplies the same endpoint as a newly received
glyph there.

The previously unresolved X example has an independent positional oracle:
before clearing the prefix, its revised body is M + Q + 79 SP + X. X was
received at logical column 81. Erasing Q and M does not shift X, so the
result is **80 SP + X**. The failure occurred when replacing the received
space with X discarded its position anchor while the preceding fragment
was already promoted. Preserving the anchor makes the counted erase,
both half-row orders, the width round trip, and the widened control agree.
This expected value is derived from the received position, not from the
number of implementations producing a particular output.

Six new Rust tests cover equivalent tab receipts from every physical
fragment, inverse shifts across empty continuations, expanded wide-glyph
erases, a mark following a reflowed tab follower, surviving explicit spaces
with and without a real edit, the addressed X case, and bounded clipping
work. Public ABI assertions additionally cover all reported erase orders,
direct flush and independently selected CRLF paths. They compare literal
expected bytes and verify a final empty flush.

The performance changes retain a sparse-row glyph witness during cell
movement, bound positioned-space queries to the requested prefix, and skip
tab-end mark searches when the row cannot use their result. The witness
shares the existing graphic-count word for rows with at most two glyphs;
retained-row size and quota charging do not increase. A dense row keeps
its ordinary count and falls back to the existing search.

The instrumented baseline is the Review 172 input (3D8F3A6F), and the new
instrumented build uses the delivery sources. At width 240, 32 middle-glyph
clipping operations take 64 clipped-cell inspections and no survivor search,
instead of 64 + 15,296 inspections. Repeated write/erase queries before the
positioned space take 96 inspections instead of 7,552; the same 96 holds at
widths 40 and 80. With 240 marks, the ineligible tab-end searches fall from
960 comparisons to zero. The shared erase-boundary search is unchanged.
These are operation counts, not timing claims. Every measured workload's
instrumented bytes agree with its public DLL, and baseline/delivery bytes
agree for all 44 performance controls (`artifacts/r174/perf-final.log`).

**Verified delivery**

Windows x64 Release DLL:
`artifacts/terminal-followups-271/native-review172-final/tabtty_terminal.dll`.
SHA-256:
`F71649A36BEA6C7FB84479628C36037C269F95084AED41031FC896F6FC04B2D4`.

| Verification | Result and evidence |
| --- | --- |
| Review 172 literal-byte assertions | 60 history paths, 21 cell paths and 51 position/ending paths; all passed. See `artifacts/r174/final-history.log`, `final-cell.log` and `final-root.log`. |
| Rust Debug and Release | 642 passed in each configuration. See `artifacts/r174/tests-seventh.log` and `release.log`. |
| Existing public ABI regressions | Earlier history, receive-boundary, cell, width, recording and performance controls passed. See `artifacts/r174/verify.log`, `extra.log`, `abi.log` and `targeted.log`. |
| Original acceptance and quota paths | 24 and 171 passed respectively (`artifacts/r174/official-accept.log`, `official-quota.log`). |
| Windows managed validation | Core 107 passed; App `--native-utf8-baseline` passed. See `artifacts/r174/core-release.log` and `app-release.log`. |
| Release builds and delivery identity | Core.Tests, App and App.Tests builds each reported zero warnings/errors. All 14 source inputs and the candidate plus three bundled DLLs match the manifest (`artifacts/r174/managed-build-summary.log`, `final-manifest.log`). |

The six new Rust tests and the pre-existing regression suite also caught
two overbroad tab-shortening changes during development. Those candidates
were not delivered. The final implementation preserves the endpoint-only
projection controls while recognizing erased interior tab slots. A trial
per-row clipping cache increased quota overhead; packing its sparse witness
into the existing word removed that increase and restored the fixed-limit
admission test without changing the test's limit.

Implementation and verification artifacts for this follow-up are under
`artifacts/r174/`. Earlier reviewer logs and comparison DLLs are inputs,
not output destinations. Issue #271 remains open pending independent
review of the replacement DLL.

#### Review 173 — Preserving positions and receipts across parts

F71649A3 is the Windows x64 Release candidate and 3D8F3A6F is its
predecessor. All seven Review 172 Text findings passed their original
literal-byte checks (60 history, 21 cell, and 51 position/ending paths).
The three previous performance cases improved. Seven nearby Text findings
remain, including one regression against the predecessor. The paired
checks below used fresh public ABI sessions. M is U+FEFF, N is CRLF and
SP is one ASCII space. The Review 172 setup defines Q/Y and the seven-slot
tab. Coordinates are one-based.

**Text recording results**

| Priority and versions | Operation | Expected and observed bytes |
| --- | --- | --- |
| P1, both | At width 4 prepare the three wrapped rows with TAB at (2,1) and q at (3,1), preflush 8 SP + q and insert a cell at the tab. Send CRLF from the independent blank row 5. | Expected N → 0. Both DLLs give N → 5 SP + TAB + q. An intervening direct flush returns 0 and makes the candidate give N → 0. With B in row 5, BN is followed by the same replay. The Review 172 same-part control passes on the candidate. The spelling acceptance at model.rs:7729 covers the selected range, while the output column belongs to the recording stream shared by all parts. Width 80 reproduces with the tab at column 73. |
| P2, candidate regression | In the Q/Y setup put SP at (2,36), J at (2,38), and X followed by M at (3,1). Preflush. Erase 36–40 and restore 80, or widen first and erase 76–80. | X was at logical column 81. Expected U = Q + 79 SP + XM. The previous DLL gives U for all nine routes. On the candidate the narrow erases give 39 SP. After widening, counted and descending erases give no spaces, while ascending gives 79. Final displays and prior bytes agree. Turning off only the local padding release at model.rs:9438 restores U in all nine. Removing M from the fixture also restores U. The release remains necessary for the previous M-only case whose space really was the last anchor. |
| P2, both, revised body omitted | Preflush the seven-slot tab, overwrite column 42 with 界 and 44 with SP, then clear 42–44. | Four slots survive. U = Q + 39 SP + T + 4 SP + Y. Ascending erases give U. Counted and descending erases give 0, even when the next operation is upper CRLF (N → 0 instead of UN → 0). Without preflush all orders incorrectly retain seven spaces. In the related case with wide glyphs at 46 and 48, omitting the preflush leaves 39 spaces instead of four. The final slots are identical but the shortcut at model.rs:9913 depends on the submitted extent and the erase that happened last. |
| P2, both | Receive TAB followed by TV or 界 at width 40 in the tab-follower setup. Overwrite (2,1) with T, restore 80, then write and erase M at (1,54) before flushing. | Erasing the temporary mark should restore the undisturbed body. Both DLLs add 30 SP before Y. Omitting M, or first clearing the unused cell 53, gives the expected TVY or 界Y suffix. The corrected single-T control passes. At model.rs:10012 the last cell is the second letter or the continuation half of a wide glyph. The endpoint check loses the connection to the tab in both cases. |
| P2, both | At width 4 keep A on the first wrapped row, M at the start of the second and T at the start of the third. Narrow to 3, insert and delete two cells at (1,1), then restore 4. | Expected A + 3 SP + M + 4 SP + T, or 0 if preflushed. Both DLLs output the whole body with only one space before M. At width 80, 79 spaces shrink to one. The insertion sees a live end of 1 before the existing recording extent of 3. The inverse deletion sees a live end of 3 and moves that extent back to 1. The decision at model.rs:3113 consequently differs across the inverse operations. Suppressing just that contraction in a diagnostic restores the pending and covered controls. |
| P2, both | In the Q/Y setup put SP at (2,36) with Y alone in the next fragment, then preflush. Erase the already empty cell (2,39) and restore width 80. | Expected 0. Both give Q + SP + Y, or the same body before N on upper CRLF. With the erase omitted, with the equivalent erase after widening, or with a mark before Y, the result is 0. The retained-space path at model.rs:9429 tests for marks on the next fragment. Bypassing just that prerequisite fixes this diagnostic without changing the input or display. |
| P2, both | Repeat the addressed-X case with J also at (2,39). Put SP at (3,1), TAB at (2,36), M at (1,1), preflush, and replace SP with X. Clear the first 40 columns either before or after widening. | Before clearing, both widths give M + Q + 77 SP + J + SP + X. Removing M and Q leaves J at column 79 and X at 81. Expected 78 SP + J + SP + X. All narrow orders pass. After widening, all orders omit the space between J and X. A trace of the widened erase shows the recording extent falling from 80 to 79 while X still occupies the next fragment. The width visit alone preserves the space. |

**Decision matrix**

Resolve the body's surviving items and their logical positions, then compare
their output with the previously accepted bytes. The stream's output column
affects tab spelling. Before a different part changes that column, preserve
the coverage of any already-equivalent edited tab. Independent bodies that
still have bytes due keep those bytes for their own submission.

Here U is the due portion of the selected body, N is a new ending, and
A and B are the other due bytes in screen order before and after it.

| Condition | Direct flush | CRLF on any fragment of the selected body → flush | CRLF on an independent blank with a new ending → flush |
| --- | --- | --- | --- |
| The final body has due bytes U. Use the final tab slots and the columns of all surviving text, including wide glyphs. | A U B | U N → A B | N → A U B |
| An empty-cell erase, inverse edit or temporary mark restores a covered body. Its ending is due. | A B | N → A B | N → A B |
| An edited tab has the same spelling at the comparison position. Its covered body and due ending follow the same rule even when another part changes the output column first. | A B | N → A B | N → A B |
| Both the selected body and its ending are covered. | A B | 0 → A B | N → A B |

A remaining X or other positioned item can justify padding after a space
anchor is erased. When no surviving item requires the gap, discard it.
For a change confined to another part, replace the independent blank's N
with that part's own due bytes and ending. Every final repeat flush gives 0.

**Why the adjacent cases keep failing**

Two decisions use an incomplete view of the state they govern. First,
recording positions span physical rows and multiple cells. A last-cell
predicate cannot distinguish a removed sole anchor from an erased space
whose columns a later X still needs. A single follower flag cannot
represent the end of TV or the second cell of 界. A preflush also cannot
change how many tab slots survive. These are independently observable
constraints on the logical body before the receipt comparison occurs.
Second, an operation may advance the shared output column while accepting
equivalent tab spellings only on rows selected for that operation.
The next operation can then reinterpret covered bytes from a new column.
The independent-row test exposes that mismatch without editing either body.

For the position fixes, give erase, shift and reflow the same calculation
of the surviving logical extent, including the independent anchors that
still require each gap. For receipt handling, retain the comparison
position or accept equivalent pending tab edits before the stream column
changes. Limit work to affected parts. A global scan would impose a cost
even when no other part has an edited tab. Use literal byte expectations
from the input columns and initial receipts, and exercise each with a
same-part ending, an independent ending and a direct flush. Include a
covered counterexample and a genuine revision for each rule. The case
that drops the entire revised four-slot body is an example where a final
empty flush alone gives the wrong verdict.

**Work per operation and standards**

| Priority | Workload | Measured comparison |
| --- | --- | --- |
| P3 | At width 8 apply ICH or DCH 32 times at the empty last cell of a hard row. The next, independent line contains cleared wrapped fragments. | The continuation lookup at model.rs:9536 changes from 64 row visits to 576 / 2,112 / 7,744 for 8 / 32 / 120 fragments. |
| P3 | In the narrowed, preflushed Q/Y setup keep a positioned space at width minus 4, a wide glyph and a following mark, with no TAB. Write V and erase it two columns before the space, 32 times. | At widths 40 / 80 / 240 the predecessor performs no prefix cell checks. The candidate performs 1,120 / 2,400 / 7,520 as successive writes invalidate the cached search. |
| P3 | In the three-fragment tab test put 8 / 40 / 240 zero-width marks on the first, tab-free fragment, then insert at the tab on row 2 and flush. | The new receipt acceptance visits 16 / 48 / 248 prior positions on a zero-byte flush, compared with 0 at this site previously. With 240 marks, 240 visits immediately skip a zero-width item. |

Public and instrumented bytes agreed on these workloads. The original
clipping, prefix, and endpoint-search workloads improved. No documented
standards violation was found. Independent checks passed for 642 Rust
tests in Debug and Release, 107 Core checks, the App native UTF-8 baseline,
24 original acceptance paths and 171 quota paths. All 14 inputs, the
candidate and three bundled DLLs match the manifest. The three supplied
Release build logs report zero warnings and errors. Issue #271 remains open.

#### Review 173 implementation follow-up

The fixes retain the distinction between a changed body and an equivalent
body whose internal tab spelling must still be accepted. A pending cell
shift is resolved against the complete logical body before CRLF changes
the shared Text output column, including CRLF on an independent row.
Acceptance records zero-byte equivalence without emitting the body.
It is deferred until submission: accepting immediately after ICH would
otherwise hide a genuine edit made before the next submission.

Position ownership is retained separately from the display padding range.
A surviving positioned continuation can retain the interval previously
supported by an erased explicit space. This does not replace the existing
padding projection with the physical row width. The same surviving-item
predicate is used when erasing and when restoring promoted padding.
Inverse cell shifts inspect the remainder of their own recording body,
including empty and mark-only fragments, but stop at an independent body.

Erasure first expands to the whole touched glyph. Removed tab-prefix slots
retain their omitted status across separate erases, including a received
space removed before its neighboring wide glyph. An interior wide glyph
must have occupied two cells within the original tab; a glyph straddling
its endpoint is a different case. A positioned continuation can still
require that interval. Temporary mark removal uses the complete surviving
contiguous tab follower, covering both multiple ASCII characters and a
wide glyph.

The performance changes preserve a positioned-space search witness and
its unaffected checked prefix across edits. Tab spelling acceptance skips
tab-free fragments with no unsubmitted tab-layout change, so unrelated
zero-width marks are not scanned. These are bounds on the actual queries,
not suppression of changed-body recording.

Literal-byte ABI regressions are in `artifacts/r175/history.py`,
`cell.py`, and `root.py`. They independently test direct flush, each
relevant CRLF, and an empty final flush. The 202 checks include the seven
reported cases and nearby controls for a genuinely revised body versus
an equivalent body. Rust integration regressions cover independent-row
CRLF, inverse shifts across a mark, whole-glyph tab-prefix erasure,
temporary multi-cell followers, and a surviving positioned continuation.
Older tab-end and positioned-gap regressions were also rerun; a diagnostic
variant that passed only the new cases was rejected when those tests failed.

The final public DLL is `0DFD42FA` (full SHA-256
`0DFD42FAC13CE23BB1D97587C2F2EF5C0625AA8E637DAFECE986EF73A3B449DB`),
at `artifacts/terminal-followups-271/native-review173-final/`.
The 202 new checks and the preceding 132 checks pass against this DLL.
The older ABI groups, 24 original acceptance paths, and 171 quota paths
also pass. The native manifest verifies all 14 source inputs; Core.Tests,
App, and App.Tests were rebuilt with zero warnings/errors and their three
bundled DLLs match the candidate. Detailed outputs are under
`artifacts/r175/`.

Final-source Rust tests pass in both Debug and Release (646 each).
Core passes 107 checks and App passes `--native-utf8-baseline` with the
final bundled DLL. The initial sandboxed Core run could not read its
constants fixture; the normal Windows-user run passed. Final managed
validation was run serially in that environment. Logs are `debug-final.log`,
`release.log`, `core-release.log`, and `app-release.log`.

The final instrumented build and public DLL agree on all 13 performance
controls in `perf.py`. Counts below are visits, not elapsed-time results.

| Query | Before | After |
| --- | --- | --- |
| ICH/DCH before an independent 120-fragment body, 32 repetitions | 7,744 rows | 0 rows |
| Positioned-space lookup, widths 40 / 80 / 240, 32 write/erase cycles | 1,120 / 2,400 / 7,520 cells | 32 / 32 / 32 cells |
| Zero-byte tab acceptance with 240 marks on the first tab-free fragment | 248 prior items, including 240 marks | 4 prior items, no marks |
| Same marks on the trailing, tab-free graphic fragment | 245 prior items, including 240 marks | 4 prior items, no marks |

Issue #271 remains open. This follow-up does not replace the recording
model or assert that every remaining physical-row inference has been
eliminated; it makes the identified ownership and receipt decisions
explicit and tests their byte-level consequences.

#### Review 174 — Recording receipts and surviving columns

The Windows x64 Release DLL `0DFD42FA` passes the original checks for all
seven Review 173 Text findings. Its predecessor is `F71649A3`. The
four performance comparisons in the implementation follow-up also reproduce
(the last two measure the same query on different fragments). The public ABI
still gives three ways to replay a covered tab body and eight other incorrect
Text results. Two of the eight have a route that passed on the predecessor.
Coordinates are one-based. SP denotes one ASCII space, M is U+FEFF, N is
CRLF and 0 means zero bytes. The Q/Y and seven-slot setups are defined in
Reviews 172–173. Each submission alternative starts in a fresh session.

**Text recording results**

| Priority and affected DLL | Operation | Expected and observed bytes |
| --- | --- | --- |
| P1, both | At width 4 start with three soft-wrapped fragments, TAB at (2,1) and q at (3,1). Flush 8 SP + q, insert one cell at the tab and move that fragment to retained history with two scrolls. Send a new CRLF on an independent blank row. | Expected N → 0. Both give N → 5 SP + TAB + q → 0. Reducing only the height from 12 to 10 also reproduces it. Leaving the tab on screen, or flushing it before the ending, passes on the candidate. |
| P1, both | Put the same three fragments at rows 5–7 and leave the edited tab on screen. Write seven Bs on the independent first row, then directly flush both bodies. | Expected seven Bs → 0. Both append 5 SP + TAB + q to the Bs. Six and eight Bs pass. An intervening zero-byte flush at the tab also restores the expected output. |
| P1, both | First cover the ending on independent row 12. Prepare and preflush the tab as above. After ICH temporarily change q to z, revisit the covered ending (0), restore q, then send a fresh CRLF on row 15. | Expected N → 0 after restoration. Both give N → 5 SP + TAB + q. Moving the covered ending after restoration passes on the candidate. Each of these three findings also reproduces at width 80. |
| P2, regression on the preflushed ascending route | Preflush the seven-slot tab, receive 界 at 42 and SP at 44, then erase 42–45. Column 45 is an original tab slot. | Expected Q + 39 SP + T + **3 SP** + Y. Counted ECH passes. Both split orders give four spaces on the candidate. The predecessor gives three on the preflushed ascending route. The tab has identical final endpoints in the counted and split cases. |
| P2, regression without M | At width 40 place SP at (2,36) and XV at (3,1), then preflush. Erase X and cells (2,36–40) in either order and widen to 80. | V remains at column 82. Expected Q + 80 SP + V. Clearing X first gives only 40 spaces. The other order passes. The predecessor gives 80 in both orders. Adding M after V exposes the same fault on the candidate, but that variant also failed on the predecessor. |
| P2, both | In the width-40 tab-follower setup receive TAB followed by `T V` including a real space. Overwrite (2,1) with T, widen to 80, then write and erase M at (1,57) before the first flush. | Expected Q + 39 SP + T + 7 SP + `T VY` in the upper body. Both insert 29 SP between V and Y. Omitting the temporary mark, or first clearing the empty cell 56, preserves the expected bytes. |
| P2, both | In the pending seven-slot setup retain M before Q. Write 界 at columns 46 and 48, then erase 47–49, touching both glyphs. | Expected M + Q + 39 SP + T + **4 SP** + Y. Counted, ascending and descending erases give 39 spaces after T. A direct erase of the same slots before overwriting them gives four. The mark and final display agree. |
| P2, both | With A on row 1, J on row 2 and M on row 3 at width 4, narrow to 3. At (2,1) insert then delete two cells, re-enter the clipped J at (2,2), and restore width 4. | The pending body should be A + 3 SP + J + M, or 0 if already flushed. Both versions insert one space before M and replay even the covered body. The 80→79 variant inserts 77 spaces. Replacing the shifts with an erase and re-entry passes. |
| P2, both | At width 40 put SP at (2,36) and X at (3,1), preflush Q + 79 SP + X, then resize 40→39→40 with no edit. | Expected 0. Both replay Q + 77 SP + X. The final visible text, wraps and prior output agree with the no-resize control. The single resize to 39, a 40→41→40 visit, or omitting the positioned SP gives 0. M after X is optional. |
| P2, both | In Q/Y place SP at (2,36), J at (2,38) and XM at (3,1), then preflush. Leave the SP in place and erase only J and its trailing cells, 37–40, or 77–80 after widening. | Expected Q + 79 SP + XM. After widening, counted ECH gives 75 spaces, while ascending and descending unit erases give 79. Both routes have the same display, prior receipts and next independent ending. |
| P2, both | In Q/Y at width 40 place J at (2,38), SP at (3,2), TAB at (2,36) and M before Q. Preflush, replace the SP with X, and erase the first 40 columns before or after widening. | Removing M and Q leaves 77 SP + J + **2 SP** + YX. Both versions keep two when erasing before widening, and only one afterwards. Before erasure, both widths agree on the two spaces. Full and split leading erases agree within each width. |

**Submission and edit decision matrix**

Compute the due bytes U from the surviving items and the accepted body.
An equivalent edited tab uses its comparison column before any other
output advances the stream. A and B are independent due bytes before and
after this body in recording order. The independent CRLF below belongs
to a blank row with a fresh ending. If it has text, include its own due
bytes before N. Arrows separate consecutive public calls.

| Condition at submission | Direct flush | Same body's CRLF, then flush | Independent CRLF, then flush |
| --- | --- | --- | --- |
| Body is covered or has returned to equivalent bytes. Its ending is due. This includes an edited tab on screen or in history, and the pure width round trip. | A B | N → A B | N → A B |
| Body and ending are both covered. | A B | 0 → A B | N → A B |
| A surviving item's logical position or the recorded text genuinely changed. U is due and the ending is new. | A U B | U N → A B | N → A U B |
| The tab's body is genuinely different when another, already-covered blank ending is visited. | If flushed now, A U B | If ended now, U N → A B | Covered ending gives 0. Retain the comparison. If restored before the next submission, use the covered-body row. If still changed, U remains due. |

Derive U using the whole footprint of each touched glyph and the union
of erased tab slots. A received space inside a surviving follower occupies
one column. A remote surviving mark keeps its own position. A later
positioned graphic can justify the gap even if the first cell of its
fragment has been erased. ECH leaves that graphic at its address. Reflow
changes coordinates for display. It preserves recording positions and
receipts even when one gap spans several fragments. A clipped glyph that
is subsequently re-entered at its old position restores only the columns
actually occupied there. In all four rows a further direct flush gives 0
after all due bodies have been submitted.

**Why the failures recur**

* The tab comparison has stream-wide consequences, but the work flag is
  cleared before the screen-only walk at `model.rs:9154`. A covered
  ending can clear it while another body is still different. Direct flush
  clears it at `model.rs:5395` and can advance the output column before
  reaching the tab. Three isolated diagnostic changes distinguish these
  causes. Including retained history fixes the scroll case, accepting
  equivalence before the direct flush fixes the seven Bs, and retaining
  an unresolved comparison fixes the temporary z. All three results hold
  at widths 4 and 80. Track unresolved comparisons by logical body across
  movement and end their lifetime on acceptance or retirement.
* Several erase and reflow decisions independently infer the same gap from
  local observations. The split erase tests the “replaced tab slot” flag
  on a cell that was still an original slot. The follower test excludes
  received SP. The interior-wide test excludes marks anywhere on the row.
  On the XV regression a diagnostic that recognizes the surviving V in
  the second cell restores 80 spaces in both orders. On the J/YX case the
  recording extent falls from 80 to 79 because the predicate at
  `model.rs:9483` recognizes only a one-column gap. Even preserving extent
  80 is insufficient in the counted J erase. The trace marks columns
  77–80 as omitted and all four disappear from the log. The width-only
  case loses two columns on the return from 39 to 40. At
  `reflow.rs:665` the second source fragment projects its final two cells
  as padding. A diagnostic that recognizes the later positioned item in
  the following fragment restores the expected zero-byte flush. In the inverse
  shift the insert advances the extent from 2 to 79 after clipping J,
  and the inverse deletion returns early with nothing left to move.
* One literal fixture per previous failure can validate every fix while
  missing equivalence under operation order, receipt timing or row
  movement. Use a small independent oracle for logical item positions,
  original tab slots, accepted body and ending, and the output column.
  Exercise equivalent operation pairs with the same literal expectations.
  Include a genuine edit alongside every zero-byte control. Check the
  first submission and its bytes as well as the final empty flush.

**Work per operation and standards**

| Priority | Workload | Previous → candidate visits |
| --- | --- | --- |
| P3 | One eligible tab edit before independent CRLF, at screen heights 8 / 32 / 120 / 500 (`model.rs:9156`) | 0 → 7 / 31 / 119 / 499 rows. Without the edit there is no walk. |
| P3 | Write and erase a temporary mark 32 times beyond a contiguous 240-character follower (`model.rs:10123`) | 32 → 7,680 cells. The candidate also checks 7,680 cells after preflush, when no further body bytes are due. |
| P3 | Repeatedly erase a blank prefix on a tab-free reflowed row, 32 times at widths 40 / 80 / 240 (`model.rs:9975`) | 0 → 1,248 / 2,528 / 7,648 cells. An unreflowed control skips this scan. |
| P3 | Repeat ICH and DCH 32 times at the empty right edge with 120 cleared continuations of the same logical line and M in the second fragment (`model.rs:9602`) | 64 → 7,680 fragment visits. All 64 shift calls return without changing the row. |

These are visit counts. Each diagnostic build produced the same bytes as
its corresponding public DLL on the measured cases. The screen-wide walk
also conflicts with Review 173's direction to limit work to affected
parts. No violation of a documented repository coding standard was found.

Independent runs passed the 202 latest ABI checks, the preceding 132,
the original 24 acceptance and 171 quota paths, Rust Debug and Release
(646 each), 107 Core checks and the App native UTF-8 baseline.
All 14 native inputs and three bundled DLL hashes match. The three
supplied Release build logs report zero warnings and errors. Evidence
for this review is under `artifacts/review174-history/`,
`artifacts/review174-cell/`, `artifacts/review174-root/` and
`artifacts/review174-stand/`. Issue #271 remains open.

#### Review 174 implementation follow-up — Receipts before stream changes

The receipt decision now runs before both a normal Text flush and a
received line ending can change the shared output column. An edited tab
retains its unresolved state on its row; a bounded screen index and the
scrollback revision index find the affected logical bodies. Moving a row
to history, changing height, or reflowing the screen transports or rebuilds
the index. A failed equivalence comparison remains pending. Visiting a
covered independent ending therefore does not forget a temporary edit,
and an accepted spelling is preserved before preceding output changes
the tab expansion context. Genuine changed bodies remain due.

The geometry changes preserve the position required by a surviving
graphic beyond the first cell, including gaps longer than one column.
Adjacent visible characters inherit an established position anchor;
received spaces retain their separate provenance. Reflow no longer
reclassifies the end of such an anchored gap as display padding. A clipped
glyph does not advance an otherwise empty recording extent during ICH.
The erase decision accounts for original tab slots as well as overwritten
slots, the complete touched glyph, and remote marks outside that footprint.
A received space inside a contiguous tab follower is part of the follower.

The implementation uses the existing logical-body comparison and receipt
operations for these decisions. It does not replace the entire recording
model. Physical-row inference remains elsewhere; the tests below establish
the specific equivalences and real-edit distinctions covered here.

**Regression coverage**

`artifacts/r176/history.py`, `cell.py`, and `root.py` check 230 submission
paths against literal expected bytes. They cover all eleven findings,
direct flush, independent endings, target endings, and the subsequent
empty flush. The history controls include a restored q and a still-changed
z; the latter must be emitted. `history-near.py` adds 102 checks across
widths 4, 8, 16, 40, 80 and 160, several archive movements, and preceding
outputs of lengths 1–9. The six earlier history/cell/root harnesses add
the preceding 334 checks. Repository Rust tests include five new tests
for archive movement, output ordering, unresolved receipts, surviving
second-cell anchors, and width-only roundtrips. Existing slot-count and
follower tests now include an erased original tab slot and a received
interior space.

Broader regression checks caught two overextensions during development:
propagating an anchor through received spaces retained an erased row's
width, and treating a whole original tab as an overwritten interior slot
lost necessary spacing. Both were corrected before the final build;
the older whole-row and projected-tab expectations remain unchanged.

**Work per operation**

The screen index visits eligible rows rather than unrelated screen rows.
A revision-keyed follower result survives mark-only edits outside the
follower, but glyph or tab changes invalidate it. The tab-free erase path
checks for an eligible tab before inspecting replaced slots. An empty
shift that cannot move body content skips the continuation search.
The final diagnostic/public comparison covers 64 controls; all byte
sequences agree. These counts are visits, not elapsed-time measurements.

| Review 174 workload | Before | After |
| --- | --- | --- |
| One eligible tab before independent CRLF, heights 8 / 32 / 120 / 500 | 7 / 31 / 119 / 499 rows | 1 / 1 / 1 / 1 eligible rows |
| Temporary mark beyond 240 received follower characters, 32 cycles | 7,680 cells | 0 cells after warm-up |
| Tab-free cleared prefix, widths 40 / 80 / 240, 32 erases | 1,248 / 2,528 / 7,648 cells | 0 / 0 / 0 cells |
| Empty right-edge shifts with 120 continuations | 7,680 fragment visits | 0 fragment visits |

The unrelated tab-containing control still searches for a wide glyph;
this table does not claim that all remaining recording scans are constant.
Instrumentation, before/after results, and public-output comparisons are
under `artifacts/r176/perf/`.

**Candidate and validation**

The Windows x64 Release candidate is `17216B01` (full SHA-256
`17216B0166879DBAAEDB8F175642795CACFDC9B47ED59AC4F8D138AE66BB9F36`),
at `artifacts/terminal-followups-271/native-review174-final/`.
The 230 finding checks, 102 adjacent history checks, and preceding 334
checks pass against this candidate. The earlier ABI groups, original
24 acceptance paths and 171 quota paths also pass. The manifest matches
all 14 build inputs. Core.Tests, App and App.Tests were rebuilt with zero
warnings/errors, and all three bundled DLLs match the candidate.
Core passes 107 tests and App passes `--native-utf8-baseline`; these final
managed tests were run serially in the normal Windows-user environment.
The final Release DLL and diagnostic DLL agree on all 64 performance
controls in `artifacts/r176/perf/check-release.py`.
Final-source Rust tests pass in Debug and Release, 651 tests each.
Their logs are `debug-final.log` and `release.log`.

Issue #271 remains open. Logs and the literal ABI assertions for this
implementation are under `artifacts/r176/`.

#### Review 175 — Output order, restored bodies and surviving gaps

The Windows x64 Release candidate is `17216B01` and the predecessor is
`0DFD42FA`. All eleven Review 174 Text findings pass their original
230 public ABI checks. The four earlier work regressions also improved.
The table records eleven failing conditions from adjacent tests. In two
of them a previously correct erase order regressed. Coordinates are
one-based, SP is one ASCII space, M is U+FEFF, N is CRLF and 0 means
zero bytes. The three-fragment tab, Q/Y and seven-slot setups are
described in Reviews 172–174.

**Recording results**

| Priority and versions | Operation | Expected and observed bytes |
| --- | --- | --- |
| P1, both | At width 4 prepare the three-fragment tab at rows 5–7, flush 8 SP + q, insert one cell at the tab, and write seven Bs on row 1. Scroll the top three rows up by two so the Bs are recorded. Release the margins and flush. | The scroll emits the seven Bs. The next flush should give 0, but both append 5 SP + TAB + q. Evicting the Bs at the retention limit also reproduces this. At width 80 the replay contains 153 SP + TAB + q. Directly flushing the Bs and tab together passes on the candidate. |
| P1, both | After the same preflush and ICH, temporarily change q to z. Send a fresh CRLF on an independent blank row, undo z to q, then flush. | Expected N → 0. Both replay 5 SP + TAB + q at width 4. Ending the restored target also replays the body before N. The candidate passes if the independent ending was already covered, or if q is restored before the fresh ending. Leaving z in place must still record the genuine revision. |
| P2, regression on descending erase | In the pending seven-slot tab put M at 45 and 界 at 44 and 47, then erase 43–48. | One original slot remains. Expected one SP between T and Y. Both versions give one on counted and ascending erases. Descending gives 38 on the candidate and one on its predecessor. |
| P2, regression on ascending erase | Retain M at 51, put 界 at 44 and a received SP at 50, then erase 45–50. | Four SP belong between T and M. Ascending gives two on the candidate and four on its predecessor. Counted and descending give six on both. The surviving mark occupies the same displayed position. |
| P2, both, revised body lost | Put 界 at 43 and 45, then erase 42–47 in one operation. Only slot 48 survives. | Expected Q + 39 SP + T + one SP + Y. Both give seven SP after T with no preflush. If the original seven-slot body was flushed first, both give 0 for the entire revised body. A target CRLF then gives N alone. Direct slot erasure gives the literal expected body. |
| P2, both | Leave M immediately after TV in the tab-follower setup. Write a second M at (1,55) and erase that second mark. | The suffix should be TV + M + Y. Both insert 30 SP between the surviving M and Y. Omitting the temporary mark or first clearing the empty cell 54 preserves the expected suffix. |
| P2, both | At width 40 put SP at (2,36) and receive either `X V` or `界V` at (3,1). Preflush. Erase the first glyph of that suffix and the preceding fragment's cells 36–40, then restore 80. | V stays at logical column 83. The expected revised body is Q + 81 SP + V. Both give only 41 SP if the first glyph is erased first. Reversing the erases gives 81 for identical screen text and prior output. |
| P2, both | At width 40 place SP at (2,36), J at (2,38) and X at (3,1). Flush Q + 76 SP + J + 2 SP + X. Erase only the already-empty (2,35), then widen to 80. | Expected 0. Both replay `Q JX`. Making the same erase after widening gives 0. Erasing 35 alone before 36–40 gives QX, while a single 35–40 erase gives Q + 79 SP + X. The otherwise empty first erase changes which columns later edits preserve. |
| P2, both | At width 40 put SP at (2,35) and X at (3,2) after Y. Preflush Q + 79 SP + YX. Visit widths 39, 41 and 40 without editing. | Expected 0. The candidate replays Q + 74 SP + YX and its predecessor gives 76 SP. The candidate passes the 39→40 and 41→40 return trips separately. The displays and prior recording bytes agree across these routes. |
| P2, both | In the clipped-J inverse-shift setup narrow 4→3, insert two at (2,1), visit 4→3, delete two at (2,1), re-enter J at (2,2), restore 4. | Pending output should be A + 3 SP + J + M. A covered body should give 0. The candidate sends A + 2 SP + J + M in both cases. The predecessor instead adds one SP after J. Omitting the intermediate width visit passes on the candidate. At width 80 the candidate likewise loses one of 79 spaces before J. |
| P2, both | At width 6 use A on row 1, J界 on row 2 and M on row 3. Narrow to 5 and insert/delete two at (2,1), leaving J but clipping 界. Re-enter 界 at (2,3) and restore 6. | Expected A + 5 SP + J界 + M, or 0 if preflushed. Both add one SP before M and replay the covered body. At 80→79 the additional run is 75 SP. Erasing and restoring only the wide glyph passes. |

**Decision matrix**

For each affected logical body, retain its accepted bytes, ending and the
reference output column for comparing a restored tab spelling. Determine
the due bytes U from surviving received items, their logical positions,
and the union of the touched original tab slots. Each column below
starts from the same state. R denotes bytes independently due at retirement.
The independent CRLF column uses a blank row with a fresh ending.

| State of the target | Direct flush | Target CRLF → flush | Independent CRLF → flush | Independent retirement → flush |
| --- | --- | --- | --- | --- |
| Body is covered or restored, ending is new | 0 | N → 0 | N → 0 | R → 0 |
| Body and ending are covered | 0 | 0 → 0 | N → 0 | R → 0 |
| Body genuinely changed, ending is new | U | U N → 0 | N → U | R → U |
| Body was temporarily different when the independent operation ran and was restored before flush | 0 after restoration | Apply the restored body's ending state | N → 0 | R → 0 |

A covered independent ending emits 0 in place of N. With other pending
bodies, include their own due bytes in recording order. An unrelated
retirement, a zero-byte submission or a fresh ending must preserve the
target's reference while it can still be restored. The underlying edit
rule is the same for counted and split erases. A surviving mark preserves
its position, a removed mark contributes no bytes, and a mark immediately
after a follower has zero width. A half-wide erase covers the full glyph.
A layout-only visit carries the logical distances between surviving items
through every intermediate width. All final repeat flushes give 0.

**Root cause and verification**

* The two receipt failures have different triggers. Only normal flush
  and received line feed invoke the pending-tab comparison. Regional
  scrolling can also submit bytes at `model.rs:6568`. A diagnostic
  accepting equivalence before scrolling fixes both regional and quota
  retirement. It does not fix q→z→q across an independent fresh ending.
  For the latter, a row remains in the index, but the comparison at
  `model.rs:9227` uses the stream column after N. A separate diagnostic
  that records the earlier equivalence restores q without suppressing z.
  Centralize comparison at all byte-emitting paths and retain the
  comparison context for each unresolved logical body.
* The intermediate erase can change which slots and gaps the recorder
  considers part of the body. For the two mark-order regressions, reverting
  only the mark test at `model.rs:10043` restores the previously correct
  order. For the missing revised body, the direct and overwritten routes
  both retain slot 48. Only the latter returns early at `model.rs:10133`
  with six erased cells still counted. The resulting false equivalence
  suppresses the revised body. The follower-end test at `model.rs:10203`
  also excludes a mark exactly at the endpoint. A diagnostic that allows
  equality restores the expected suffix.
* The cross-fragment examples expose a separate loss of position
  information. A received space or wide continuation can interrupt the
  propagation from the first glyph to V. Counting the surviving V on
  the following fragment in an isolated diagnostic restores all 81 spaces.
  In the empty-cell erase, the trace shows the fragment losing its
  promoted padding even though J and X survive. On the compound width
  trip the same gap is retained at 39→41 and partly omitted at 41→40.
  The inverse-shift guard at `model.rs:3283` distinguishes an empty
  moved suffix, but one surviving glyph can hide the loss of the next.
  A diagnostic using the existing wide-glyph clipping result at that
  guard restores the pending and covered J界 cases at widths 6, 8 and 80.
  Use the logical positions of the surviving items as the common input
  to erase, shift and reflow. Test a composed operation against the
  unedited or directly erased control with a literal expected body.
  Compare the first bytes, ending and final flush independently.

**Work per operation**

| P3 workload, 32 repetitions | Previous → candidate visits |
| --- | --- |
| One unresolved archived tab and 120 unrelated revised history rows, with a covered independent CRLF (`model.rs:9216`) | 0 → 3,872 archived rows |
| One genuinely different, unchanged-since-last-check body of 120 fragments, repeatedly visiting a covered ending (`model.rs:9227`) | 0 → 3,840 fragments passed to body comparison, on screen or in history |
| Tab-free reflowed row with 240 remote M marks, repeatedly erasing one cell (`model.rs:10043`) | 0 → 7,680 marks |
| Unwrapped row with 120 tabs, ICH or DCH at the empty right edge (`model.rs:9675`) | 7,920 → 15,600 tab-extent visits |
| Scroll or insert within a two-row region with 120 pending tab owners outside it (`model.rs:390`) | 0 → 7,680 out-of-region owner visits |

The counts measure work, not elapsed time. The instrumented DLLs gave
the same bytes as their respective public DLLs on these workloads. No
documented coding-standard violation was identified. The six positional
fields of the follower cache at `model.rs:4668` make its invalidation
conditions harder to audit. Named fields would expose those dependencies.

Independent runs passed the 230 latest ABI paths, 102 adjacent history
paths, the preceding 334, the original 24 acceptance and 171 quota paths,
Rust Debug and Release (651 each), 107 Core checks and the App native UTF-8
baseline. All 14 native inputs and three bundled DLLs match the manifest.
The supplied Release build logs for Core.Tests, App and App.Tests report
zero warnings and errors. Public reproductions and diagnostic traces
are under `artifacts/review175-history/`, `artifacts/review175-cell/`,
`artifacts/review175-root/` and `artifacts/review175-stand/`.
Issue #271 remains open.

### Implementation follow-up to Review 175

The implementation treats acceptance of an equivalent, settled tab layout
as part of the receipt before subsequent edits or independent output can
change the comparison column. It clears the resolved pending-layout state
on the row as well as the screen index, so moving the row into history does
not revive the comparison. Finalized scopes and shortened projections keep
their shifted snapshots until submission; accepting their layout early can
hide a later real deletion. The regression suite retains that counterexample.

Tab erasure now combines surviving original slots with the complete cell
ranges of overwritten wide glyphs. Marks beyond the original tab and marks
exactly at the follower's end do not stand in for erased tab slots. The
follower cache has named fields for its row, content revision, tab revision,
range, and contiguous-content result. The tab extent uses the last span of
the ordered, nonoverlapping span list instead of walking the whole list.

Position retention distinguishes a surviving graphic after erased leading
cells from a tab-only continuation. Reflow looks for surviving received
anchors beyond the projected gap, including a gap split by consecutive width
changes. Restoring a clipped glyph restores the leading columns it requires.
Erasing an already empty interval preserves the recording projection while
still contributing to the union of erased physical cells. This last distinction
keeps a later complete erase independent of which half was cleared first.

Four permanent Rust tests cover independent retirement and temporary tab
edits, inverse cell shifts with clipped glyphs, combined tab/wide-cell erasure,
and consecutive width changes. Their expected bytes are literal or computed
from the known slot counts; they do not use another implementation path as
the oracle. The additional public-ABI checks in `artifacts/r177/` cover 152
outcomes for Review 175, including revised-body controls and repeat flushes.
The previous 230 checks also pass. The original review evidence is unchanged.

In 48 instrumented performance conditions, the measured bytes agree with
the corresponding uninstrumented DLL. At the largest reported sizes,
repeated archived-row checks fall from 3,872 to zero, long-body comparisons
from 3,840 fragments to zero, remote mark checks from 7,680 to zero, tab-extent
visits from 15,600 to 130, and out-of-region pending-row checks from 7,680 to
zero. These are visit counts, not elapsed-time claims. Pending row shifts
preserve the outside bits and only move entries within the affected region.

The final Windows x64 Release DLL is `4040B84F`
(`4040B84FB717FDFDBE96A7543595171E266246624DAA981D075FF80EECF4E18F`),
under `artifacts/terminal-followups-271/native-review175-final/`.
Validation passed Rust Debug and Release (655 each), Core (107), and the
App `--native-utf8-baseline` in the normal Windows user environment.
The final DLL passed the 152 current and 230 preceding ABI checks, the
older regression groups, original 24 acceptance paths, and 171 quota paths.
The 48 performance comparisons also agree with the final public Release
DLL's bytes. All 14 build inputs and all three bundled copies match the
manifest. Fresh Core.Tests, App, and App.Tests Release builds report zero
warnings and errors. Logs, diagnostic comparisons, and test drivers are
in `artifacts/r177/`; `current-final.log`, `targeted-final.log`,
`abi-final.log`, `extra-final.log`, `verify-final.log`, and `perf/final.log`
record the final ABI and performance results.

Issue #271 remains open. This follow-up resolves the reported conditions
and the checked controls; it does not claim that every possible operation
sequence has been proven correct.

#### Review 176 — Restoring a tab receipt and the columns around an erase

The Windows x64 Release candidate `4040B84F` passes all 152 original
Review 175 checks. The comparison DLL is `17216B01`. The five earlier
work regressions improved in an independent run of the 48 published
performance conditions. The following results use fresh public ABI
sessions. SP is one ASCII space, M is U+FEFF, N is CRLF and 0 means
zero bytes. Coordinates are one-based. Reviews 172–175 define the
seven-slot tab, Q/Y and three-fragment tab fixtures.

**Recording results**

| Priority and affected versions | Operation | Expected and observed |
| --- | --- | --- |
| P1, candidate regression | At width 4 flush the three-fragment tab at rows 5–7 (8 SP + q). ICH one cell at the tab in row 6, then DCH one at that same position, with no intervening output. | The tab and screen return to their original state. Expected direct flush 0 and target CRLF N. The candidate sends 4 SP + TAB + SP + q on flush and prepends it to the target N. The predecessor passes. DCH followed by receiving a tab at the same start also reproduces this. At width 80 the replay starts with 152 SP. |
| P1, both | Use the same paid body. Change q to z **before** ICH, submit a fresh independent ending, then restore q. | Expected N → 0. Both replay 5 SP + TAB + q after N at width 4. Independent retirement in place of the ending also reproduces it. The candidate passes with ICH before z, or if q is restored without intervening output. |
| P1, both | Submit the target including its ending. On row 1 write and flush seven Bs. Insert one cell at the target tab, write C on row 3, then scroll rows 2–4 up by three. | The retirement emits C. The next flush should return 0, but both replay 5 SP + TAB + q at width 4 (153 SP at width 80). Flushing immediately after ICH, before writing C, gives 0 on the candidate. The target ending was already covered. |
| P2, candidate regression | In the pending seven-slot fixture, put M at 46 and 界 at 47, then erase 47–50. | The suffix is T + 4 SP + M + one SP + Y. The predecessor keeps one SP after M in counted and both split orders. The candidate gives 35 in all three. Directly erasing the same slots before overwriting them gives one. |
| P2, regression on ascending erase | Put M at 47, overwrite with wide glyphs at 45 and 47, and erase 46–48 in ascending order. | Three SP should remain between T and Y. The predecessor gives three and the candidate gives 39. Candidate descending gives three. Counted erasure gives 39 on both. |
| P2, regression after preflush | Place M at 49 and flush. Write 界 at 46 and J at 48. Erase cell 47, then 48. | Four SP should precede M. The predecessor gives four and the candidate gives five. Candidate counted erasure gives four. |
| P2, both, revised body lost | Without overwriting anything, erase the middle slots 45–46 of the seven-slot tab (42–48). | Expected Q + 39 SP + T + **5 SP** + Y. Both output seven SP if pending. If preflushed, both omit the revised body entirely and a target CRLF emits N alone. With a wide glyph written across the same two cells before erasing, both output five SP. |
| P2, regression on one erase order | At width 40 place SP at (2,36) and `X V` at (3,1). Flush Q + 79 SP + `X V`. Erase empty cells (2,37–40), then the space at (3,2), and widen to 80. | X and V keep their positions, so the spelling is still covered. Expected 0. Candidate gives Q + 75 SP + `X V`. The reverse order gives 0. The predecessor gives 0 in both orders. The isolated lower erase also fails on the predecessor. |
| P2, both | In Q/Y at width 40 put SP at (2,36) and X at (3,2), leaving Y at (3,1). Preflush, erase X and the preceding 36–40 run, and widen to 80. | Y remains at column 81. Expected Q + 79 SP + Y. Clearing X first gives only 39 SP. Reversing the erases gives 79 with the same prior bytes and final display. |
| P2, both | In Q/Y at width 40 place only SP at (2,36), leave the original Y on the following fragment and flush. Erase only the already-empty (2,35) and widen to 80. | Expected 0. Both replay `Q Y`. Omitting the erase or making the equivalent erase after widening gives 0. This is distinct from the corrected fixture with J at 38 and X on the following row. |
| P2, both | At width 40 put K at (2,34), SP at (2,36) and X at (3,1). Flush Q + 72 SP + K + 6 SP + X. Widen to 80 and erase 75–80 together. | K and X retain their columns, so expected 0. Both replay Q + 72 SP + KX. The six unit erases or an equivalent erase before widening give 0. |

**Decision matrix**

Track the submitted body and the submitted ending independently. For a
tab retain the original accepted comparison and the output column that
gave it its spelling. An intermediate byte-equivalent edit can suppress
replay during unrelated output while preserving the ability to undo it.
U is the due target body, R is the independently due retirement output,
and all columns start from the same state.

| Target state | Direct flush | Target CRLF → flush | Fresh independent blank CRLF → flush | Independent retirement → flush |
| --- | --- | --- | --- | --- |
| Original body restored or equivalent, ending due | 0 | N → 0 | N → 0 | R → 0 |
| Original body restored or equivalent, ending covered | 0 | 0 → 0 | N → 0 | R → 0 |
| Surviving slots or text genuinely differ, new ending due | U | U N → 0 | N → U | R → U |
| Temporarily different during independent output, restored before the next flush | 0 after restoration | Apply the restored ending state | N → 0 | R → 0 |

For the geometry decision, form the union of original tab slots erased,
expanding each touched wide glyph to its whole footprint. A removed
interior slot stays removed even when it lies between two surviving tab
fragments. Assign a surviving M the slots on each side of its actual
position. An erased M contributes nothing. Then preserve the distances
required by surviving received graphics. An erased received SP can still
leave an equal output space between two graphics. A physically empty
erase contributes to the accumulated erase range, while its occurrence
alone supplies no reason to move a surviving graphic or replay paid bytes.

**Root cause**

The recorder needs two facts during a temporary tab edit: the current
spelling can be accepted for unrelated output, and the original spelling
can still be restored without replay. The call at `model.rs:9173`
accepts an eligible intermediate spelling, replaces the tab comparison
and clears the pending state at `model.rs:9269`. That repairs one ordering
but loses the original comparison for an immediate inverse edit. A revised
or finalized body skips the early acceptance. The former can then be
compared from a different stream column, and regional retirement can
reach `model.rs:6589` with the latter still unresolved. Removing only
the eager call restores inverse edits at widths 4 and 80 while reopening
the original failure with ICH before the temporary z. Resolving just
before regional scrolling fixes the finalized case but still misses z
before ICH. Keep the original receipt alongside the equivalent current
layout. Serialize a genuine revision at the actual output column.

For cell edits, the same final tab has different recorded padding depending
on how the remaining slots were produced. The three mark regressions return
to their previous correct outputs when only the mark condition at
`model.rs:10104` is reverted in a diagnostic. The interior erase actually
leaves spans 42–44 and 47–48 on both versions. Treating the two intervening
cells as physically present but omitted from Text restores the five-slot
body, including the previously missing revision.

The empty-erase shortcut at `model.rs:9545` also changes the evidence
available to the next edit. Disabling it alone restores the previously
correct `X V` order. Conversely, in the empty-cell-35 case its local
prerequisite is false, and experimentally preserving that empty projection
restores 0. The Y-at-column-81 case returns to 79 spaces when the remaining
graphic is considered. In the K/X case the recording extent is still 80,
but the counted erase marks all six intervening cells as padding. Retaining
their contribution for the surviving graphic restores the paid body.
These diagnostics distinguish causes; applying any one of the toggles
universally would not establish the full rule.

For convergence, test the two independent questions against literal
expectations: which items and logical distances survive, and which bytes
and ending have already been submitted. Pair four paths for each edit:
direct submission, undo before submission, unrelated output then undo,
and unrelated output with the genuine revision kept. Cross the paths
with counted/split erases and the two orders of disjoint edits. Include
the first emitted bytes as well as the final empty flush.

**Work per operation and standards**

| P3 site | Workload | Predecessor → candidate visits |
| --- | --- | --- |
| Early tab resolution on ICH (`model.rs:9173`) | Change q to z before ICH, then repeat an unrelated empty right-edge ICH 32 times. With 120 unrelated edited archive rows, or one genuinely different 120-fragment body, the output and the target are unchanged. | 0 → 3,872 archived row checks, or 0 → 3,840 fragments passed to comparison. The latter reproduces on screen and in history. |
| Region bit clearing (`model.rs:400`) | No pending tab anywhere, height 500, 32 full-screen scrolls or line feeds at the bottom. | 0 → 32,000 per-row bit clears across the display and Text projections. |
| Writing to a soft-wrapped row (`model.rs:2920`) | At width 1,000 erase columns 3–1,000 with a colored background, then overwrite column 1 alternately with T and V 32 times. | 0 → 63,936 cell visits in the new end-of-text query. At width 500 it is 31,936. |

These are operation counts. Instrumented and public DLLs produced the
same bytes on the measured workloads. No documented coding-standard
violation was found. The new empty-erase branch duplicates the cell
expansion, erased flags and prefix update at the end of the same method.
Sharing that update would keep its two callers consistent.

Rust Debug and Release each passed 655 tests. Core passed 107 checks and
App passed its native UTF-8 baseline. The 152 current, 230 preceding and
102 adjacent ABI paths, earlier regression groups, 24 original acceptance
paths and 171 quota paths passed. The 14 native source inputs and all three
bundled DLL hashes match. The three supplied Release build logs report
zero warnings and errors. Evidence is under `artifacts/review176-history/`,
`artifacts/review176-cell/`, `artifacts/review176-root/` and
`artifacts/review176-stand/`. Issue #271 remains open.

## Implementation follow-up to Review 176

The revision keeps the recorded tab receipt and the output-column basis used to
compare a pending cell shift. Accepting an equivalent layout no longer replaces
the original tab geometry. The comparison basis follows the tab through reflow
and retirement; a genuine new submission replaces it. Consequently, a temporary
`q -> z -> q` edit and an immediate `ICH -> DCH` inverse can both restore the old
receipt, including after independent output. A remaining `z` still submits the
changed body. Comparison metadata is packed with the tab revision, so this does
not increase the fixed charge for every retained row.

Erasure now excludes the deleted interval between surviving fragments of the
same original tab, including when successive erases grow that interval. Marks
inside the original tab and surviving marks beyond its end are treated
separately, and narrow non-space replacements participate in the original-slot
calculation. This preserves both the shortened tab body and the positions of
surviving marks. The regression matrix checks literal expected bytes, rather
than only equality between erasure orders.

The broader historical replay also caught six failed checks in the older
right-to-left tab erasure matrix. A following character at the wrap margin still
requires its original interval even when an interior tab slot has disappeared.
Applying the existing margin-continuation rule to the new interior-gap path
keeps that position while allowing the reported central-tab erases to shorten
the body. A permanent test covers paid and unpaid bodies, all three erase
orders, direct flush, and target and independent ending paths.

For projected wrapping, an empty erase before retained content preserves the
existing positions. A surviving character in the next fragment can keep the
preceding addressed interval, and an interior character before the erased range
can keep the gap to a later character. Restoring these positions also removes a
new shortening flag when the resulting body is unchanged. The cumulative erased
prefix update is shared by the no-content-change and ordinary paths.

The pending-tab bitset skips empty ranges and clears affected machine words
instead of clearing every screen row. Cell shifts retain their comparison basis
without scanning unrelated pending receipts. A write at column zero skips the
unused search for preceding display padding. The existing recording-line pass
also collects the comparison basis, avoiding a second traversal.

Validation evidence and final native manifest are recorded under `artifacts/r178/`
and `artifacts/terminal-followups-271/native-review176-final/`. Issue #271 remains
open; this implementation result does not claim that all adjacent operation
combinations have been exhausted.

Final validation on 2026-12-09 used Windows x64 Release DLL `7E741CFE`
(`7E741CFEEB19641D462F4E9955E19FEC64DF30160AD3DE32AD098E9EC4C42377`).
The Review 176 replay passed 231 checks (54 history, 144 cell, 33 geometry),
with another 54 history checks at widths 8 and 16. The previous 152 and 230
checks also passed, as did the selected older ABI regression groups, the
24 original acceptance paths, and the 171 quota paths. The older 216-check
matrix that exposed the margin-follower regression passed after its correction.
The comparison scripts check the first emitted bytes, the targeted CRLF, and
the subsequent empty flush; a zero final flush alone is not the oracle.

Rust Debug and Release each passed 658 tests. Core passed 107 tests and App
passed `--native-utf8-baseline` in the normal Windows user environment. The
three managed Release builds each reported zero warnings and zero errors.
All 14 manifest inputs matched the final source files; the native DLL and its
three bundled copies matched the hash above. The three reported performance
groups had zero added visits in the instrumented branches (formerly 3,872
history rows / 3,840 fragments, 32,000 per-row bit clears, and 63,936 cells at
the largest reported sizes). All 64 instrumented/public-DLL comparisons agreed
on output bytes. These are visit counts, not elapsed-time measurements.

#### Review 177 — Partial retirement, the next tab edit and surviving columns

The Windows x64 Release DLL `7E741CFE` passed the 231 Review 176 checks.
The comparison DLL is `4040B84F`. Each row below uses a fresh public ABI
session. Coordinates are one-based. SP is one ASCII space, M is U+FEFF,
N is CRLF and 0 means zero bytes. An arrow separates the output of two
operations. The Q/Y, seven-slot tab and three-fragment tab fixtures are
described in Reviews 172–176.

**Recording results**

| Priority and versions | Reproduction | Expected and observed |
| --- | --- | --- |
| P1, candidate regression | Flush the three-fragment tab at width 4. Delete one cell at the tab in row 6, then receive TAB there to restore it. Receive CRLF on independent row 19. Start a new ICH at the tab. | The next flush should emit 5 SP + TAB + q, or the target CRLF should emit that body plus N. The candidate gives 0 or N. The predecessor and a control omitting the first edit and undo both pass. At width 80 the missing body starts with 153 SP. With seven Bs flushed on independent rows before and after the edit/undo, the converse also occurs. At width 80 the candidate replays 160 SP + q where the control and predecessor give 0. |
| P1, candidate regression on one ordering, also present in predecessor on others | Flush 8 SP + q at width 4. ICH at the tab, change q to z and insert a line above z to split the body. Scroll rows 5–6 up by one. Retirement emits 4 SP. | Keeping z should leave 4 SP + z for direct flush. The candidate emits z alone, the predecessor gives the full remainder. Changing q to z before ICH loses the four spaces on both. Restoring q **after** the partial retirement should leave 4 SP + q. Both give 0, or N alone on the lower CRLF. Scrolling by two retires all 8 SP and correctly leaves only z or q. Width 80 also reproduces. |
| P2, candidate regression on the pending body | In the pending seven-slot tab (42–48), place M and J at 45 and 界 at 47. Erase 48 down to 45 one cell at a time. | The candidate leaves 39 SP between T and Y instead of 3. The predecessor gives 3, as do the candidate's counted and ascending erases. A surviving M at 43, SP at 45 and 界 at 47 gives 38 SP after M instead of 2 on a descending erase of 47–45. |
| P2, both | Add a second received tab, giving adjacent slot ranges 42–48 and 49–56. Erase 47–50 together. | The two surviving ranges contribute 5 + 6 = 11 SP. Both emit 15 SP when pending and omit the entire changed body after preflush. The candidate gives 11 for ascending and 14 for descending unit erases. A wide overwrite at 47 followed by the counted erase gives 11 on both. |
| P2, both | On a single seven-slot tab erase only its ends, 48 then 42. Separately, put M at 43 and erase 42–46 together. | The first case leaves slots 43–47 but emits 6 SP instead of 5. Reversing the two erases gives 5. The second leaves 47–48 but emits 6 instead of 2. With M at 46, J written at 42 and 44, and a counted erase of 42–44, the surviving M has 3 SP before it instead of 1. |
| P2, candidate regression | At width 40 put K at (2,31) and flush the target spelling Q + 69 SP + KY. Write T at (3,6) and erase T before any intervening submission. | Expected 0. The candidate replays Q + 69 SP + K + 9 SP + Y, including at width 40 before any resize. The predecessor, omission of the temporary write/erase, and an empty erase alone give 0. |
| P2, both | Put J at (2,36) and flush Q + 74 SP + JY. Erase the already-empty cell (2,39), then widen from 40 to 80. | Expected 0. Both replay QJY. Omitting the erase, or applying the equivalent erase after widening, gives 0. The erase alone at width 40 also gives 0. |
| P2, both | Put a received SP at (2,36) and `X V` at (3,1). Flush Q + 79 SP + `X V`. Erase (2,36–40), then the space at (3,2), then widen to 80. | X and V still require the same distances, so the body remains covered. Both replay Q + 39 SP + `X V`. The candidate gives 0 for the reverse order and for either erase alone. |
| P2, both | Put K at (2,39), J at (2,38) and SP at (2,36), retain Y at (3,1) and flush Q + 76 SP + JKY. Erase (2,34–38) and widen to 80. | Removing J creates a genuine revision. The required body is Q + 77 SP + KY. Counted and descending erases give it. Ascending erases give QKY on both DLLs, with the same prior output and final screen. |

**Decision matrix**

First determine the bytes belonging to the edited logical body. Then
apply the ranges actually submitted for that revision and the ending
state of the targeted part. In the examples below a new target ending
is due. Each submission path starts from the state in its row.

| Condition before submission | Direct flush | Target CRLF → flush | Independent fresh blank CRLF → flush |
| --- | --- | --- | --- |
| An edit is fully undone before any of its revision is submitted. Independent output may have occurred. | 0 | N → 0 | N → 0 |
| A new edit starts after a complete undo. Its body differs at the new output-column basis (width-4 example). | 5 SP + TAB + q | 5 SP + TAB + q + N → 0 | N → revised body at the resulting output column |
| Same-revision retirement already emitted 4 of the upper 8 SP. The lower text is z, or was subsequently restored to q. Call that character L. | 4 SP + L | L + N → 4 SP | N → 4 SP + L |
| Same fixture, but all 8 upper SP were already emitted | L | L + N → 0 | N → L |
| Erasure or temporary input leaves the submitted spelling intact, including its contributing spaces | 0 | N → 0 | N → 0 |
| Erasure changes the spelling. U is the revised target body, including the contributing slots and distances. | U | U + N → 0 | N → U, serialized at the resulting column |

An ending already submitted for the same revision remains covered. An
independent blank can advance or reset the stream column. Its ending
belongs to that blank. For cell erasures, expand each touched wide glyph,
take the union of the erased slots within each original tab, retain each
surviving M at its relative position, and preserve the distances needed
by surviving graphics. This yields five and six slots in the two-tab
case even though the tab origins differ. A temporary graphic can use a
display gap that the recorded spelling omitted. Once the graphic is
erased that gap resumes its earlier contribution.

**Root cause and acceptance**

The comparison column outlives the edit it describes. At
`model.rs:9117`, a new ICH captures a basis only when the stored one is
empty. A diagnostic that refreshes the basis there restores both the
missing and the duplicate output. The lifecycle rule must also preserve
the basis for an edit still in progress. Separately,
`model.rs:8190` checks a retiring row as if it ended the line. A blank
soft-wrapped fragment can already have emitted four real spaces.
Checking it with its actual continuation status restores both the
remaining upper span and the lower z or q. The four-space upper span
still belongs to the next flush when the lower CRLF is submitted first.

The geometry failures have a related loss of information. One mark
condition at `model.rs:10138` changes which padding survives the next
erase. Reverting only that condition restores the descending M/J/界 case
but reopens an ascending case. At `model.rs:10166`, surviving fragments
are tested for a common tab origin. In the two-tab example, recording the
actual removed slots before mutation restores all three orders, including
the missing revision after preflush. For the Q/Y examples, bypassing the
anchor guard at `model.rs:9469` restores the temporary-T case but breaks
the reverse `X V` order. Allowing the empty suffix to retain its projection
restores the J case. Disabling padding restoration restores the correct
77-space genuine revision on ascending erase. These are isolated
diagnostics; the opposing outcomes rule out a universal guard reversal.

Use the same byte expectations for counted, ascending and descending
erasures. Compare with omission of a complete edit/undo cycle before
starting a second edit. For a split, vary how many bytes of **that
revision** have already left the recorder (none, some, all). Check
retirement, direct flush, target CRLF and independent CRLF separately,
including the next flush. For geometry, compare both a paid unchanged
spelling and a genuinely shortened spelling. A final empty flush is
compatible with both a correct recording and a lost body.

**Work per operation and standards**

| P3 site | Workload | Predecessor → candidate added work |
| --- | --- | --- |
| `model.rs:10166` | Width 992 → 496 → 992. Write V and ECH one cell beyond 60 unrelated tabs, 32 times. | 0 → 1,888 adjacent tab-pair checks. With 32 tabs the count is 992. |
| `model.rs:9633` | Width 1000 → 500. Write K at (2,494), SP at (2,496) and X at (3,1), then flush. Widen to 1000 and erase one cell at (1,996). | 0 → 993 cells examined for an interior graphic. At width 480 it is 473. |
| `model.rs:9735` | Same one-cell ECH. The shortened-submission flag is already clear on entry. | 0 → 1,000 extra comparison items, or 1,240 with 240 unrelated U+FEFF marks. |

These are counted visits. Public and instrumented DLL output agrees on
the workloads. All 64 earlier performance comparisons passed. No
documented coding-standard violation was found. A maintainability
finding at `lib.rs:4443` is that the same integer path selector encodes
multiple independent steps and expectations. Naming the cases would
make an omitted operation visible when reading the test.

Rust Debug and Release each passed 658 tests, Core passed 107 and the
App native UTF-8 baseline passed. The 152 and 230 preceding ABI checks,
the 216 margin paths, the 24 original acceptance paths and the 171 quota
paths also passed. The 14 manifest inputs and all three bundled DLLs
match, and the three supplied Release build logs report zero warnings
and errors. Public ABI traces and isolated diagnostics are under
`artifacts/review177-history/`, `artifacts/review177-cell/`,
`artifacts/review177-root/` and `artifacts/review177-stand/`.
Issue #271 remains open.

## Implementation follow-up to Review 177

The follow-up keeps the original receipt separate from an accepted equivalent
layout. A tab comparison column now expires when the actual original item
geometry is restored, rather than being inherited by the next edit. Merely
accepting an equivalent tab spelling does not count as restoring that geometry.
Partial retirement uses the fragment's actual continuation state when deciding
whether this revision has emitted bytes. Thus four submitted spaces commit the
revision without marking the other four spaces, or its surviving suffix, paid.

Erase processing records the intersected original tab slots before removing
their spans. This includes disjoint survivors of one tab and survivors from
adjacent received tabs. Interior glyph replacements retain their consumed-slot
provenance; the tab's initial position anchor and a fully removed tab still use
the existing column projection rules. A wide glyph crossing a tab endpoint
retains that endpoint provenance after erasure, so a later erase does not
reinterpret its projected gap as an ordinary removed tab slot. Accumulated
suffix erasures are resolved
only after a real content change. Re-erasing an already resolved empty range
preserves the result. Surviving addressed text keeps the preceding gap that it
needs, while restoring a temporary continuation releases its temporary gap.

The regression tests assert the first output, the selected newline and the
remaining flush independently. They cover full cancellation followed by a new
edit at a changed stream column, partial versus complete retirement followed
by restoration, separate tab origins, cumulative erase orders, unchanged empty
cells and genuinely changed bodies. The original-position tests also retain the
older full-tab erasure controls. The existing tab-receipt matrix now uses named
`EditPath` variants instead of reinterpreting integers in several branches.

Performance probes use the same inputs on the public and instrumented builds.
The adjacent-pair scan after unrelated tabs is removed; the existing tab bounds
select the intersected spans. The interior-graphic search starts at the known
last graphic and reuses an already established space witness. A cleared
shortened-submission flag no longer triggers another whole-body comparison.
The three reported workloads reduce 1,888 pair checks to zero, 993 graphic
visits to two, and 1,000 comparison items to zero. These are visit counts, not
elapsed-time measurements. Probes and replay logs are under `artifacts/r179/`.

The rebuilt Windows x64 Release DLL is `A71CC073` (full SHA-256
`A71CC0730F64D9001CAEB681AADCCCF532627188E8F2B3E1A5AEC8FC3FD7386E`),
under `artifacts/terminal-followups-271/native-review177-final/`.
The final source passed all 662 Rust Debug tests and all 662 Release tests.
Core passed 107 tests and the App `--native-utf8-baseline` passed in the normal
Windows user environment. All three managed Release builds completed with
zero warnings and zero errors. The 14 manifest inputs, native DLL and three
bundled DLLs match.

The Review 177 matrix passed 522 independent ABI checks: 72 edit-lifetime
and partial-retirement paths, 396 cell-edit paths and 54 position paths. The
231, 152 and 230 preceding matrices and 54 nearby tab-history paths also
passed. Historical ABI runners (`r126` through `r173`), including the 207
whole-tab/wide-boundary paths, the original 24 acceptance paths and 171 quota
paths, passed. First-output and post-newline bytes are explicit expectations;
repeated flushes are checked separately. At width 80, a remaining tab after
CRLF is serialized as 73 spaces plus TAB, whereas the direct-flush path uses
80 spaces; each oracle uses its actual preceding output column.

The 20 targeted performance comparisons and 64 earlier performance controls
passed with matching public/instrumented output. Final results are in
`artifacts/r179/debug-current.log`, `release.log`, `current.log`, `verify.log`,
`extra.log`, `abi.log`, `targeted.log`, `perf-targets.log`, `perf-prior.log`,
`core-release.log`, `app-release.log` and the three `build-*.log` files.
Issue #271 remains open; these results cover the stated cases and controls,
not an exhaustive proof for all terminal operation sequences.

#### Review 178 — Bytes emitted at retirement and cell ownership after overwrite

Windows x64 Release candidate `A71CC073` passes all 522 Review 177 ABI
checks (72 history, 396 cell, 54 position). The comparison DLL is
`7E741CFE`. The probes below use fresh public ABI sessions. N is CRLF,
M is U+FEFF, SP is one ASCII space, and 0 means zero bytes. Coordinates
are one-based. The seven-slot tab occupies 42–48, the next tab 49–56.
In those fixtures the target body starts with Q + 39 SP + T and ends with Y.

**Recording results**

| Priority and versions | Operation | Expected and observed |
| --- | --- | --- |
| P1, candidate regression | Flush a three-fragment line with M as its only content at row 6. Write z on row 7, split it with IL on row 7, retire one row by scrolling rows 5–6 up, then erase z on row 8. | Retirement emits 0. Undo should leave a direct flush of 0. The candidate replays M. Either lower or independent CRLF followed by flush gives N → M instead of N → 0. The predecessor, skipping the edit and skipping retirement give the expected output. Widths 4 and 80 reproduce. |
| P1, both | At width 4 flush 4 SP + K + 3 SP + q with K on row 6 and q on row 7. Change q to z, split and scroll as above. Retirement emits 4 SP. Restore q on row 8. | Expected Kq, observed K. Lower CRLF should give q + N → K, but gives N → K. Keeping z gives Kz, omitting the retirement and undoing gives 0. The same loss occurs at width 80. |
| P1, candidate regression | Flush the seven-slot tab. At 43 replace one slot with a single-cell glyph, either e + U+0301 or U+1D400, then erase 43. | The revised body contains six spaces between T and Y. Candidate flush gives 0, target CRLF gives N alone. Without preflush it emits seven spaces. The predecessor and the candidate using ASCII J submit the six-space body. Whole-input and byte-at-a-time receive agree. |
| P2, candidate regression | Overwrite 46–47 with 界 in two adjacent tabs, then erase 45–46 together. In another case place M at 42, 53 and 58, put a space at 44 and erase 43–44. | Expanding the wide glyph removes three of 15 slots. Expected 12 spaces, observed 14. In the marked case the distance between the first two marks is 9 spaces, observed 10 for counted and descending erases. The predecessor passes both. With a single tab and SP at 44, descending erasure of 44–42 gives 5 instead of 4. With three tabs and J at 51, a counted erase of 50–53 gives 20 instead of 19. |
| P2, candidate regression | In adjacent tabs, leave a wide glyph alive across their boundary at 48–49. Erase 46 down through 42. | Slot 47 supplies one SP before 界, and 50–56 supply seven after it. The candidate emits five SP before 界. Counted and ascending erases on the candidate, and all three on the predecessor, preserve one. No erased cell intersects the wide glyph. |
| P2, candidate regression | At width 40 put K at (2,31) and 界 at (3,1). Flush Q + 69 SP + K + 9 SP + 界. Write A at (3,5), erase A and widen to 80. | Expected 0. Candidate replays Q + 69 SP + K + 界, dropping the nine spaces. The same occurs with `X ` (a trailing received SP) in place of 界. Single X, the predecessor, an empty erase alone and omission of the width change give 0. |
| P2, candidate regression | Put SP at (2,36) and `X 界` at (3,1). Flush Q + 79 SP + `X 界`. Erase only the interstitial space at (3,2) and widen 40 → 80. | X and 界 require the same distance. The candidate replays Q + 75 SP + `X 界`, expected 0. The predecessor passes. Including the upper erase (2,36–40) in either order gives just 39 SP on the candidate. A narrow final V passes in the candidate, while `X V ` with a trailing received SP reproduces the failure. |
| P2, both | At width 40 write SP at (2,36), J at (2,38), then K at (2,39), with Y at (3,1). Flush Q + 76 SP + JKY. Erase 36–38 in ascending order and widen to 80. | K stays in its column. The revised body needs Q + 77 SP + KY. Both give QKY. Counted and descending erases give all 77 spaces. Writing K, J and SP in reverse order before preflush now passes all erase orders on the candidate, although both setups have identical paid bytes. |

**Decision matrix**

Each column starts with a fresh session in the stated condition. A new
target ending is due and all unrelated text bodies were already flushed.
U is the revised target body at the applicable stream column. A second
flush following the last output in each cell should be empty.

| Condition driving the decision | Direct flush | Target CRLF → flush | Fresh independent CRLF → flush |
| --- | --- | --- | --- |
| Original body restored, and retirement of this revision emitted 0 (M-only case) | 0 | N → 0 | N → 0 |
| Retirement of this revision emitted the leading spaces. K and lower L remain due. L may be the kept z or the restored q. Target the lower end. | K + L | L + N → K | N → K + L |
| Previously submitted seven-slot tab, one slot genuinely removed. U = Q + 39 SP + T + 6 SP + Y. | U | U + N → 0 | N → U |
| A temporary glyph is gone, or an erased space between surviving graphics still contributes the same distance. Submitted spelling remains equal. | 0 | N → 0 | N → 0 |
| A real edit removes J while K keeps its position. U = Q + 77 SP + KY. | U | U + N → 0 | N → U |

For an already covered ending, emit only bytes still due. For erases,
expand the requested range to include each touched wide glyph, then take
the union of affected original tab slots. This also counts slots that a
previous overwrite removed from the live tab spans. Preserve the positions
of surviving marks and the distance needed by surviving graphics. A wide
glyph across a tab boundary consumes its own cells; earlier slots in the
same tab can still be erased independently.

**Root cause and convergence**

- Retirement has two versions of the same decision. `model.rs:8215`
  checks whether an outgoing fragment could contribute text. The emitter
  at `model.rs:8267` separately computes whether its columns contribute
  bytes in this layout. The new continuation test classifies the M-only
  case as committed even though it writes zero bytes. Applying only that
  change to the predecessor reproduces the duplicate. In the K/q case,
  a later restoration at `model.rs:5688` accepts the original q despite
  actual output from that revision. Bypassing settlement on the lower
  row in the diagnostic recovers q on all three submission paths. Use
  one determination of the emitted ranges to update the surviving
  revision. Output on an independent line retains its own identity.
- Tab erasure at `model.rs:10199` sees the current surviving spans. A
  preceding overwrite can remove a slot from that set while it still
  matters to the next erase. Recognizing a gap between fragments of the
  same original tab restores the six-space Unicode body, the 12-space
  wide case and the nine-space mark distance in isolated diagnostics.
  Relaxing only the text-length check at `model.rs:2782` recovers
  U+1D400 but leaves the combining sequence broken. In the crossing
  case restricting the endpoint exception at `model.rs:10202` to the
  affected slots is a separate requirement. Bypassing only that
  exception restores one space before the surviving 界 in all orders.
- Wrap-padding restoration at `model.rs:9497` uses the last graphic's
  width and whether it is SP as evidence about the preceding gap.
  Admitting a wide final graphic restores both 界 cases. Admitting a
  trailing received SP restores both corresponding space cases.
  Review 177's temporary-T control had consecutive recorded K and Y.
  After its undo those letters remain adjacent. In the new fixture,
  K + 9 SP + 界 already contained nine spaces before the temporary edit.
  After undo those nine spaces still contribute. Determine that contribution from the
  submitted spelling and surviving positions. The final screen is
  identical across the failing and passing erase orders.

For acceptance, derive the literal body from original slots, surviving
graphics and actual output ranges independently of the production
comparison. Cross zero and positive retirement with undo and keep.
For a cell replacement compare ASCII, a combining sequence, a
supplementary scalar and a wide glyph at the same position. Cross counted
and unit erases, both orders, and the order of the independent setup
writes. Check the first output, target and independent newlines, and the
remaining flush. Together these distinguish a lost revision from a
correctly empty repeat flush.

**Work per operation and standards**

| P3 site | Workload | Counted visits |
| --- | --- | --- |
| `model.rs:10239` | Configure a 250-cell tab and erase 248 slots from right to left. | The new suffix check visits 30,875 cells. Ascending and counted erasures visit 248 each. For 38 and 118 descending erases the totals are 740 and 7,020. |
| `model.rs:9538` | Repeat whole-line erase 32 times on an already erased 1,000-column line. | Two checks visit 32,000 cells each before the existing early return. At width 160 they visit 5,120 each. The predecessor had zero visits at those sites for this input. |

The 20 earlier performance comparisons and 64 controls still pass,
including the reductions from 1,888 to 0, 993 to 2 and 1,000 to 0.
Public and instrumented builds agreed on output across all 32 new
comparisons. The figures measure work, not elapsed time. No documented
coding-standard violation was found. The original tab endpoint formula
at `model.rs:2777`, `4061` and `10238` can share the existing
`TabSpan` implementation. The setup at `lib.rs:4440`, `4479` and
`4510` duplicates a terminal input sequence. Each test can share that
setup and keep its own operations and expected bytes.

Rust Debug and Release each passed 662 tests, Core passed 107, and App
passed `--native-utf8-baseline` on a separate rerun. The first App run
timed out waiting for the final visible row. The three preceding ABI
matrices (231, 152 and 230), 54 adjacent history cases, the 24 original
acceptance paths and 171 quota paths passed. All 14 manifest inputs,
the native DLL and three bundled copies match. The three supplied
managed Release build logs contain zero warnings and errors. The public
traces and diagnostic comparisons are under `artifacts/review178-history/`,
`artifacts/review178-cell/`, `artifacts/review178-root/` and
`artifacts/review178-stand/`. Issue #271 remains open.

## Implementation follow-up to Review 178

Retirement now resolves the outgoing recording columns once, using the same
projection for replacement classification and byte submission. Surviving
fragments are committed only after the recording buffer actually receives
bytes. Zero-byte retirement therefore preserves cancellation of an unsubmitted
edit, while emitted wrapped spaces commit the revision and leave its unwritten
suffix due even if that suffix is restored to its old spelling. Body coverage
and newline receipts remain separate.

Tab erasure uses `TabSpan::original_columns()` and the neighbouring surviving
fragments to retain overwritten slot membership. The normalized glyph range
includes both wide cells; combining sequences and supplementary scalars consume
their display cells independently of UTF-16 length. Removed slots are marked
after glyph erasure, so clearing the glyph cannot discard that decision. The
tab's original start and endpoint projections remain distinct from interior
slots, and a surviving endpoint glyph does not protect unrelated slots.

Restoring projected padding now also considers the preceding recorded extent
and the surviving item's recorded position. An initial placement order, a wide
glyph, or a trailing received space does not discard an established logical
gap. The existing controls which remove the final tab anchor still release
that gap. The tests distinguish those controls from an unchanged body and from
a genuinely revised body whose first bytes must be emitted.

Three permanent tests cover actual zero/nonzero retirement, Unicode and
adjacent-tab ownership, and surviving positions with reordered initial writes.
The repeated retained-tab setup is shared by the receipt tests. First output,
selected CRLF, residual body and the next empty flush are asserted separately.

A row-identity/revision proof avoids rereading a previously erased tab suffix;
resize, reset and alternate-screen replacement invalidate it. The fully cleared
row fast path now precedes the two no-change projection scans. For the reported
250-cell tab, descending erasure visits 248 suffix cells instead of 30,875,
matching counted and ascending erasure. Repeating whole-row erase 32 times at
1,000 columns adds zero visits in either predicate instead of 32,000 each.
These are instrumented visits, not elapsed-time measurements. Public and
instrumented byte streams are compared in the performance harness.

Validation against the final Windows x64 Release library `A757759A`
(SHA-256 `A757759AF8572250647005083F7DC8A6CB7E4A06FD4DECC5A803EA739C447BE7`):

- Rust Debug and Release: 665 tests each; Core: 107 tests;
  App `--native-utf8-baseline`: passed in the normal Windows user environment.
- Current exact-byte public ABI matrix: 416 checks (32 retirement,
  288 cell-edit and 96 retained-position checks), including independent CRLF
  paths and a second empty flush. Whole-input and bytewise receive paths are
  compared where applicable.
- Historical public ABI batches through Review 177, receive-boundary and
  scroll controls, the original 24 acceptance paths and 171 quota paths passed.
- Current performance matrix: 32 conditions; previous performance controls:
  84 conditions. Instrumented/public output comparisons passed.
- Three managed Release builds reported zero warnings and errors; the native
  Release build completed without warnings or errors. The 14 native build
  input hashes and all three bundled library hashes match the build manifest.

The library SHA-256 and final evidence index are recorded in
`artifacts/r180/final-validation.json`. Test and build logs are under
`artifacts/r180/`; the current ABI matrix is in `final-current.log`, and the
performance comparisons are in `perf-final.log`, `perf177-final.log` and
`perf-prior-final.log`. These checks establish the reported cases and their
controls; they do not establish that all surrounding recording defects have
been eliminated.
Issue #271 remains open. No issue-state changes or external comments are made.

#### Review 179 — Which revision a retired byte belongs to

Windows x64 Release DLL `A757759A` passes the 416 Review 178 ABI checks.
The comparison DLL is `A71CC073`. SP is one ASCII space, M is U+FEFF,
N is CRLF and 0 means zero bytes. The arrow separates two operations.
Coordinates are one-based. The tab and Q/Y fixtures use the setup from
Reviews 177–178. Reported byte counts and bodies come from public DLLs.

**Recording results**

| Priority and affected versions | Reproduction | Expected and observed |
| --- | --- | --- |
| P1, candidate regression | Prepare three linked rows 5–7 with only q on row 5. Flush q. Change q to z, insert a line at 6, and put V on the independent inserted row. Scroll rows 6–7 up by two. Retirement emits V alone. Restore q on row 5. | Direct flush should give 0. Candidate gives q. Upper CRLF gives q + N instead of N. With the original ending already submitted, lower CRLF should give 0 → 0, but gives N → q. The predecessor passes the ASCII case at widths 4 and 80. Scrolling one row twice, pre-submitting V, or omitting V also passes. A control in which K from the original revision retires alongside V correctly leaves q due. With M on row 7 both versions can replay M, and the candidate additionally replays q. |
| P1, both | At width 4 receive AAAAq starting on row 6 and flush it. Change q to z **before** splitting with IL at row 7. Scroll rows 4–7 up by one. Only the previously empty row 4 retires. | The edit and scroll emit 0. The surviving body should flush as AAAAz. Both emit only z. Lower CRLF gives z + N → 0 instead of z + N → AAAA. An independent CRLF gives N → z instead of N → AAAAz. Omitting the scroll or moving both parts together preserves AAAAz. An edit made **after** splitting correctly owes only z. Width 80 reproduces with 80 As. |
| P1, candidate regression | Flush the seven-slot tab. Insert two cells at 49, then two at 46. Erase 47–48 together. | The revised body U is Q + 39 SP + T + 8 SP + Y. Candidate flush gives 0, target CRLF gives N → 0 and independent CRLF gives N → 0. The predecessor and both unit-erase orders on the candidate submit U. Without preflush the counted erase emits seven spaces instead of eight. A single ICH of three at 43 followed by a counted erase of 43–46 gives six spaces instead of nine. The erase covers three new cells and one original slot. |
| P2, both | Put J at 48, the final slot of the first of two adjacent tabs. Erase 46–49. | Four of 15 slots were removed. Both DLLs emit 12 spaces for counted and descending erases, 11 for ascending. Placing 界 across 48–49 gives candidate 14/11/11 for counted/ascending/descending. The predecessor also fails the counted case, which can omit the revised body after preflush. |
| P2, candidate regression | Widen the pending seven-slot fixture from 80 to 160, receive HT at (1,83), narrow to 87, put 界 at (2,6) and erase the empty cells (2,4–5). | The tab fragment on row 2 occupies only column 1. The suffix before the glyph needs TAB + 4 SP. The candidate emits TAB + 2 SP in all erase orders. The predecessor, omission of ECH and a diagnostic clipping each endpoint separately keep all four spaces. |
| P2, candidate regression | At width 40 receive SP followed by HT starting at (2,36), put 界 at (2,38) and X at (3,2) after Y. Flush Q + 76 SP + 界 + SP + YX. Widen to 80 and erase (1,78–80). | Y keeps its column. Expected Q + 79 SP + YX. Candidate gives 77 spaces, or 78 when the overwritten text was J followed by SP. Erasing the equivalent cells before widening gives 79. The predecessor gives 79 in either order. The final display agrees. |
| P2, both | At width 40 put K at (2,31) and a single received SP at (3,1). Flush Q + 69 SP + K + 10 SP. Write A at (3,12), erase it, then widen to 80. | The paid body is restored. Expected 0. Both emit Q + 69 SP + K + one SP. Widening alone, the empty erase alone and a flush before widening all give 0. Putting X before the trailing SP passes on the candidate. |
| P2, both | At width 40 place SP at (2,36), J at (2,38), and M then K at (2,39). Retain Y at (3,1) and flush Q + 76 SP + J + M + KY. Erase 36–38 one cell at a time in ascending order and widen. | Removing J produces Q + 77 SP + M + KY. Both emit Q + M + KY, losing 77 spaces. Counted and descending erases pass. Omitting M passes even for ascending erasure on the candidate. |
| P2, both | Place J at (2,37), SP at (2,36), K at (2,39) and X at (3,1). Flush Q + 75 SP + J + SP + K + SP + X. Erase 38, 37, 36 in descending order and widen. | Expected Q + 77 SP + K + SP + X. Both lose the space **after** K. Counted and ascending erases preserve it. In a related fixture with HT at (2,36), J at (2,38) and X at (3,1), ascending erasure of 36–40 gives 78 spaces before X instead of 79. Counted and descending erases give 79. |

**Decision matrix**

First assign each emitted span to its logical revision. Then compare the
reconstructed surviving body with its submitted ranges and handle the
targeted ending independently. Each column starts with a fresh session.
A new ending is due except where stated. U denotes the revised target
body serialized at the actual stream column.

| State at the next submission | Direct flush | Target CRLF → flush | Fresh independent CRLF → flush |
| --- | --- | --- | --- |
| Only independent V retired. The original body was restored before any of its own revised bytes were submitted. | 0 | New upper ending: N → 0. Previously submitted original lower ending: 0 → 0. | N → 0 |
| V and K from the original revision both retired. The surviving original fragment was restored to q. | q | On q: q + N → 0 | N → q |
| Pre-split edit remains pending. An empty scroll moves only the upper part while all its text survives. | AAAAz | On the lower part: z + N → AAAA | N → AAAAz |
| Same scroll with z edited after the split. The previously recorded AAAA is covered. | z | On the lower part: z + N → 0 | N → z |
| Two insertions and a counted erase genuinely change a previously recorded tab body. U = Q + 39 SP + T + 8 SP + Y. | U | U + N → 0 | N → U |
| Temporary input was undone and the same recorded gap and received space survive. | 0 | N → 0 | N → 0 |
| Erasure removed original slots or changed text. Derive U from the surviving slots, marks and required distances. | U | U + N → 0 | N → U |

Distinguish a cell inserted by ICH, a slot consumed by a replacement,
and a column required solely to position a surviving graphic. Each can
look blank on screen. Extend a touched wide glyph to both cells, keep
each surviving mark in byte order, and apply an endpoint exception only
to the cells whose contribution it preserves. Equivalent erases on
either side of a lossless resize preserve the same surviving positions.

**Root cause and convergence**

The new retirement check at `model.rs:8312` fixes the previous
zero-versus-nonzero cases, but its byte-count difference covers the entire
submitted range. V by itself and VK have different effects on the
original revision even though both produce output. Associate the
emitted ranges with their owning revisions when updating coverage. The
AAAA case exercises the converse: no bytes are emitted, but scrolling
through the inserted boundary disconnects a still-due fragment. A trace
at `model.rs:6672` and `6828` shows that the new blank does not
inherit the link to the pending edit. The lower edit still exists.

The tab calculation at `model.rs:10240` reconstructs removed slots from
nearby tab fragments. In a diagnostic limited to live intersections,
the insertion case recovers nine spaces and the widened 界 case recovers
79. The earlier Unicode-overwrite cases require knowing slots that
have already disappeared from the live spans. Keep the identity of
an overwritten slot and distinguish it from cells created by insertion
and from a surviving glyph's required column. At the tab boundary,
removing just the single-cell endpoint exemption in the diagnostic
restores the J case. The wide case also requires accounting for the
other half of the glyph.

The narrow-wrap case also has a separate arithmetic cause.
For the observed fragment `start=0, end=1, offset=5, width=6`,
`model.rs:2048` clamps the original start to zero before adding six.
That makes the row-local interval 0..6. The original interval projects
to just 0..1 on this row. Clipping the two endpoints independently
restores four spaces before 界 in the public-byte comparison.

The gap cases expose two additional lost distinctions. At
`model.rs:9537` the last received SP can retain its recorded gap even
when it is the only graphic. Allowing it in the diagnostic restores
the zero-byte flush. At `model.rs:9533` looking only at the first
recorded item at K's column selects M. Checking all items at that column
before matching K restores the 77-space prefix without moving M.
For the missing space after K, retaining the following X's position in
the diagnostic restores the expected output in all three erase orders.

For convergence, use a small byte oracle independent of the production
projection. Cross each retiring range with three owners (target only,
independent only, both); also move an empty row through the split while
keeping all target text. For cells, cross original slot, replaced slot,
and inserted cell with counted versus ordered erasure and lossless
resize. Compare the bytes returned by setup, edit, retirement, resize,
newline and both flushes. Some new permanent tests discard the bytes
returned by setup flush or resize (`lib.rs:4588`, `4637`, `4639`).
Asserting them prevents an early duplicate from passing an otherwise
correct final-flush assertion.

**Work per operation and standards**

| P3 site | Workload | New work observed |
| --- | --- | --- |
| `model.rs:10254` | Erase 248 slots of a 250-cell tab individually. | 248 temporary range-buffer allocations, each with 64 bytes of capacity, in either direction. Counted erase allocates once. The predecessor allocated no buffer at this site. The cumulative capacity is 15,872 bytes. |
| `model.rs:7966` | On a four-column screen, preflush a long wrapped body, edit one A to K and scroll 240 rows together. | The candidate stores and reads back 240 row-end positions (1,920 bytes of entries). The replacement classifier reads zero of them for this input. The predecessor computed each end at emission. Reproduced with 4, 32, 120 and 240 rows. |

Public and instrumented output agreed in these comparisons. All 116
prior performance conditions passed independent replay, including the
30,875 → 248 suffix-cell improvement and both 32,000 → 0 whole-row
scans. These counts measure operations and allocation capacity.
No documented coding-standard violation was found. Two maintainability
items remain: the cached suffix's four integers at `model.rs:4743`
would benefit from named fields, and `model.rs:10226` still duplicates
part of the tab interval calculation encapsulated by
`TabSpan::original_columns()`.

Rust Debug and Release each passed 665 tests. Core passed 107 and App
passed `--native-utf8-baseline`. The 522, 231, 152 and 230 preceding
ABI matrices passed, as did the original 24 acceptance and 171 quota
paths. All 14 manifest inputs, the candidate DLL and its three bundled
copies match. The three supplied managed Release build logs show zero
warnings and errors. Detailed reproductions and comparisons are under
`artifacts/review179-history/`, `artifacts/review179-cell/`,
`artifacts/review179-root/` and `artifacts/review179-stand/`.
Issue #271 remains open.

### Implementation follow-up to Review 179 (2026-12-09)

The implementation addresses the three P1 cases, six P2 families and two
allocation findings above. Issue #271 remains open. This is evidence for
these paths and their controls, not a claim that all adjacent combinations
have converged.

Retirement now determines whether a revision emitted bytes at each owning
row's submission, rather than from the growth of the shared output buffer.
An inserted independent row's V cannot commit the original revision; VK
still commits it when K belongs to that revision. The surviving fragments
retain their own newline state. Moving only one fragment also preserves the
pending split link through an inserted gap, so an edit made before splitting
keeps AAAA due, whereas an edit made after splitting affects only z.

Tab erasure combines the normalized glyph range with actual original-slot
ownership. Live tab cells and overwritten original cells are distinguished
from newly inserted cells. Adjacent tabs do not protect an overwritten
boundary cell, and an already recorded glyph that anchors the following
text is not mistaken for an unsubmitted overwritten slot. Grapheme extension
preserves its base cell's ownership; a later independent write derives new
ownership from the current tabs. Original tab intervals clip their start
and end separately, including fragments whose original start is offscreen.

Position restoration checks every recorded item at a column, including a
mark and a glyph sharing it. A sole received space can retain its recorded
gap. A surviving glyph and continuation preserve their recorded interval
across erasure without treating an already removed explicit space as a
live anchor. These distinctions are exercised alongside the earlier
wide-glyph rewrite and reverse-erasure controls.

The erased-slot set uses a fixed 128-byte stack bitmap under the public
1,024-column bound. The replacement classifier calculates row ends only
when needed, and emission uses the same row-end calculation without a
precomputed vector. The cached erased suffix now has named fields, and the
remaining duplicate original-tab-end formula uses `original_columns()`.

Five permanent regression tests cover revision ownership, moving one
fragment, inserted versus overwritten tab cells, clipped tab intervals,
and received spaces or multiple recorded items at a column. They compare
expected bytes independently for setup, editing, retirement, resizing,
CRLF and both flushes. The existing position-preservation matrix also now
asserts its setup submission and resize returns. The tests pair zero-output
restoration with a real revision that must be emitted, and independent-only
retirement with mixed-owner retirement.

The final Release DLL is `2FB1A8E0B3E8B9B8F5925093B415B77A28066F571FCEBC92B60185766544C447`.
Rust Debug and Release each passed all 670 tests (five added). The Debug
source copies match the final manifest inputs.
The current public-ABI suites passed 144 revision/cell checks, 76 position
checks and 48 clipped-tab checks. Historical ABI matrices, the original 24
acceptance paths and 171 quota paths passed against this same DLL. All 14
manifest inputs and all three bundled copies match. Core passed 107 tests
and App passed `--native-utf8-baseline` on its first normal-user run; the
three managed Release builds reported zero warnings and errors.

Performance replay passed the prior 116 conditions and 64 current controls,
with instrumented and public bytes matching. For a 250-cell tab, individual
erasure now makes zero temporary range-buffer allocations, down from 248
and 15,872 bytes of cumulative capacity. Retiring 240 rows stores zero unused
row-end entries, down from 240 entries and 1,920 bytes. The earlier descending
suffix bound remains 248 inspected cells, and both repeated whole-row scan
counters remain zero. These are operation/allocation counts, not timings.

Implementation evidence and rerunnable checks are under `artifacts/r181/`;
current results are `final-check.log`, `final-root.log`, `final-clipped.log`,
`perf-check.log` and `perf-retirement.log`. Historical replay and input/bundle
verification are recorded by the `final-*.ps1` scripts and `verify.ps1`.
The consolidated result is `artifacts/r181/final-validation.json`.

### Cross-operation validation after Review 179 (2026-12-09)

At the user's request, this follow-up crosses erase partition/order, width
changes inserted between edits, initial write order, prior submission and
finalization target. Each session checks setup, edits, resize, retirement,
CRLF and the first and second flush against explicit expected bytes. Expected
bytes are derived from surviving original tab slots and known logical columns,
not from equality between two implementations or two operation paths.

The matrix comprises:

| Suite | Sessions | Crossed conditions |
| --- | ---: | --- |
| Original inserted-cell and adjacent-tab cases | 3,640 | Counted, ascending, descending and every two-part erase; narrow/wide/composed round trips at each edit boundary; paid/unpaid; four finalization targets. |
| Adjacent-tab replacement endpoints | 11,232 | Four erase ranges, four glyph positions, ASCII, combining sequence, supplementary scalar and wide glyph; erase order, intermediate width changes, paid/unpaid and finalization target. |
| Surviving positions | 2,176 | Coincident mark/glyph, inter-glyph gap and sole received SP; initial write order, paid/unpaid, erase partitions, intermediate round trips and finalization target. |
| Revision ownership and fragment movement | 636 | Width 4/80, independent-only or mixed-owner retirement, edits before/after split, paid boundary and intermediate round trips with a stable target. |
| Clipped original tab interval | 186 | Empty-range erasure, both directions, paid/unpaid, 87→86/88→87 and composed round trips, and target/independent CRLF. |
| Widening during erasure | 656 | Change from 40 to 80 columns at each erase boundary, then erase the remaining cells at their corresponding new coordinates; paid/unpaid and both initial write orders. |

This is 18,526 fresh sessions. The retirement harness initially also tried
holding physical CRLF row numbers fixed while resizing completely erased
trailing wraps. Snapshot evidence showed those wraps compacting and the same
row number becoming an independent logical line. Those are not equivalent
operation paths and are excluded from this byte-equivalence matrix; the
remaining ownership paths keep the operation target stable.

Two additional fault families were reproduced:

- Replacing the origin cell of the second adjacent tab with J, e + U+0301 or
  U+1D400 and erasing it counted that cell as a surviving space in counted or
  descending erasure. For example, deleting columns 46–49 from the two-tab
  fixture leaves eleven slots, not twelve. The initial leading-tab exemption
  also protected an overwritten origin at an adjacent boundary. The fix keeps
  the leading projected glyph control but consumes a replaced slot adjoining
  the preceding original tab. Removing the exemption globally was rejected
  because it lost a required column before a surviving glyph.
- Without a prior submission, erasing J and a positioned SP could drop the
  gap between surviving K and X. Merely removing the prior-submission test
  was rejected because a coincident mark/glyph control gained an unwanted
  gap. A live promoted interval with a positioned continuation is also proof
  of the gap; an arbitrary live glyph alone is not. The proof remains usable
  when erasure continues inside that projected interval after widening to
  the original width. Extending retention to edits before that interval was
  rejected: the existing EditAfterFlush control must release its old
  projection when Q is removed, yielding 40 SP + 界T. Both this control
  and the mixed-width gap cases are asserted. The expected
  result is `Q + 77 SP + K + SP + X`, independent of erase and initial-write
  order, while the mark control remains `Q + 77 SP + M + KY`.

Two permanent tests cover these fault families. They include an intermediate
round trip inside ordered tab erasure, and widening at every boundary between
erase operations with adjusted target columns. Their setup receipts and each
resize/erase return are asserted, as are target/independent CRLF, remaining
body and the empty second flush. Baseline byte failures and rejected diagnostic
variants remain under `artifacts/r182/`, separate from production source.
Final Windows x64 Release DLL SHA-256:
`D1E5029AA4774D36B73C5665C5D49D706004F8BF85CAE99C95CD9C14F49AACFC`.
All 18,526 matrix sessions passed on this public DLL, together with the
previous follow-up's 268 sessions and the historical suites replayed in
`final-current.log`, `final-targeted.log`, `final-abi.log`, `final-extra.log`
and `verify.log`. The original 24 acceptance paths and 171 quota paths passed.
Rust Debug and Release each passed 672 tests; Core passed 107 tests and App
passed `--native-utf8-baseline`. The 64 current and 116 prior performance
conditions retained the verified counter results and public/instrumented byte
agreement; these are operation counts, not elapsed-time claims. All 14 source
input hashes and the three bundled DLL copies match the final manifest. The
three managed Release build logs contain zero warnings and zero errors.

The checks, exact output logs and source deltas are in `artifacts/r182/`, with
machine-readable results in `artifacts/r182/final-validation.json`. Issue #271
remains open; this matrix establishes the listed cases, not exhaustive
correctness for every possible edit sequence.

#### Review 180 — Split revision ownership, overwritten tab slots and reflow between edits

The Windows x64 public ABI comparison covers the last reviewed release
`A757759A`, the intermediate release `2FB1A8E0` and the candidate
`D1E5029A`. Coordinates are one-based. N denotes CRLF, M denotes U+FEFF,
SP is one ASCII space, and 0 means zero output bytes. Each finalization path
starts in a fresh session. The tab fixture has prefix P = Q + 39 SP + T.

**Recording findings**

| Priority | Reproduction | Expected and observed |
| --- | --- | --- |
| P1 | At width 4, write `AAAAB` starting on row 6, flush it, overwrite the first A with z, insert a line at 7, then scroll margins 3–6 up once. Only the empty row 3 retires. | All three versions flush `zAAA` instead of `zAAAB`. CRLF on the lower fragment at row 8 returns N then a flush gives `zAAA`. The missing B belongs before that N. Omitting the scroll passes. Moving the same edit after the split correctly leaves only `zAAA` due. With two splits, undo followed by a new edit on the middle fragment can instead replay the already submitted lower C and its ending. |
| P1 | At width 4, write `AAAAKKKKZ` from row 5, erase Z and flush. Change the first A to z, insert a line at 6 and overwrite every K with V. Scroll rows 6–8 up by three and restore the first A. | Retirement emits `VVVV` alone. All three versions replay `AAAA` on flush. Three unit scrolls leave 0 due as required. When one original K remains, retirement emits `VVVK` and all partitions correctly leave `AAAA` due. Counted scroll-down also reproduces the full-replacement fault. |
| P1 | Flush the two-tab fixture. Write 界 at 49 and another 界 at 50, then erase 49–50. The second glyph occupies 50–51. | The candidate and intermediate releases give P + 12 SP + Y for a counted erase. In either unit order the direct flush gives 0, or target CRLF gives only N followed by 0. The last reviewed release retains the body with 13 SP for unit erasure. An unpaid control overwrites decomposed é with 界 at 47 and erases 48–49. It preserves 14 SP instead of 12 on both newer releases. |
| P2 | Submit q and M with the original ending on four linked rows, change q to z, split, then retire independent R together with two empty original fragments. Restore q. | The intermediate and candidate releases replay M on flush, or M + N on the unchanged original end. Both should give 0. The last reviewed release also replays q. Unit scrolls pass. The split and retirement cases above reproduce at widths 4 and 80. |
| P2 | Replace slots in the two-tab fixture with SP at 46 and K at 47, flush, then erase 45–49. | Counted, ascending and descending erasure leave 12, 10 and 11 SP respectively on the two newer releases. Each should leave 10. The last reviewed release gives 10 throughout. Both direct flush and target CRLF expose the differences. |
| P2 | In the one-tab fixture submit M at 46, then write e + U+0301 at 48 and K at 46. Erase 47–48. | The expected body is P + 4 SP + M + KY. Either unit order inserts another 33 SP between K and Y on the two newer releases. Counted erasure and the last reviewed release give the expected body. |
| P2 | In the 80→40 Q/Y fixture put J, SP and `K ` at columns 32, 36 and 38 of row 2, and X at row 3 column 1. Erase 32–36 and return to width 80. In a second fixture use K and the original Y, and widen to 77 after the first two unit erases, adjusting the remaining coordinates before returning to 80. | All three releases have the same final screen across erase orders. Ascending erasure drops one of the two required SP between K and X in the first fixture. In the second it drops all 76 SP before K, giving `QKY`. Counted and descending erasure preserve the expected bodies. Target CRLF and direct flush agree on each discrepancy. |
| P2 | In the same narrow fixture, put K at row 2 column 31, keep Y at row 3 column 1, and flush. Put a temporary A at row 3 column 12, widen to 80 and erase that A at its new row 2 column 12. | The paid target was Q + 69 SP + KY. All three releases replay Q + 69 SP + K + 9 SP + Y on direct flush. Target CRLF should give N alone. Writing and erasing A entirely before or entirely after widening gives the expected 0 on flush. The intermediate snapshot locates the temporary A, and the final snapshots agree across paths. |

**Decision matrix**

Determine which revision owns the emitted bytes, which original columns
survive, and whether the targeted ending was submitted. Use those decisions
at every boundary. An independent CRLF below is on a fresh empty line. The
arrow separates that CRLF or the target CRLF from the next flush.

| State after editing or retirement | Direct flush | Target CRLF → flush | Independent CRLF → flush |
| --- | --- | --- | --- |
| Edit before split, only an unrelated blank retired, upper zAAA and lower B both still due | zAAAB | On B, B + N → zAAA | N → zAAAB |
| Same move, edit after split on upper only, original lower body paid with its ending still available | zAAA | On B, N → zAAA | N → zAAA |
| Independent VVVV retired, upper A restored, no original bytes retired | 0 | On the new upper end, N → 0 | N → 0 |
| VVVK retired with K from the original revision, upper A restored | AAAA | On the upper end, AAAA + N → 0 | N → AAAA |
| Independent R retired, original q and M restored, original ending already paid | 0 | On the original end, 0 → 0 | N → 0 |
| After undo, only middle zBBB changed, lower C and its original ending already paid | zBBB | On C, 0 → zBBB | N → zBBB |
| Real change to cells or positions, surviving target serializes to U, no other pending text | U | U + N → 0 | N → U |
| Temporary cell fully removed across reflow, prior body restored, ending still available | 0 | N → 0 | N → 0 |

**Root cause and acceptance**

At `model.rs:6684` and `6842`, keeping the pending comparison depends on
which physical row a scroll cuts. At `7985` the full-replacement test covers
the entire retiring range. A zero-byte original row changes that result.
Lines 8289–8297 then credit the independent replacement's bytes to the old
revision. Lines 8337–8345 can also clear the comparison on an unedited
mark-only sibling. Retain the identity and submitted spans of each inherited
revision through moves and credit each emitted span to its owner.

For tabs, distinguish the slot a glyph occupied before overwrite, the current
glyph footprint, and whether its bytes were submitted. At `model.rs:10285`
the old slot can no longer be recovered from the live tab after a second
overlapping write. At `10290` a prior matching submitted glyph excludes a
genuinely consumed slot. In isolated diagnostics, retaining the replaced
base's slot restored the missing body in the overlapping-wide case, while
removing the submitted-glyph exclusion fixed the 12/10/11 case. Disabling
the grapheme flag restoration at `6389` alone fixed the 33-SP case. These
controls distinguish three decisions that need independent coverage.

For the Q/Y cases, the final snapshot and submission history agree while the
serialized spacing differs. The erase predicate at `model.rs:9710` uses the
current width, last graphic and previously promoted interval. The width-77
and temporary-A controls establish that intermediate geometry can change
the result. An independent oracle should carry the original position of
each surviving glyph or explicit SP through reflow, and compare against
the submitted body once a temporary edit is undone. Cross the time of the
split or reflow with edit, overwrite, undo and retirement. Check the output
of each operation, each CRLF target and both flushes. Screen equality alone
cannot check submitted body or ending coverage.

**Work per operation and standards**

| Priority | Workload | Measured change from A757759A to the two newer releases |
| --- | --- | --- |
| P2 | Fragment one tab at alternate columns, then erase the interval once. | At `model.rs:10283` 39 overlapping fragments visit 2,925 columns for a 75-column interval, and 124 visit 30,380 for a 245-column interval. The predecessor visits 75 and 245 respectively. Combine overlapping cuts of the same original tab before classifying each column. |
| P2 | Place 256 U+FEFF and X at column 3 of the continuation, flush, erase column 1, then erase the already empty cell 16 times. | `model.rs:9545` walks all saved items at the graphic's column on each erase. Saved-item visits rise from 0 to 4,112. With 1, 16 and 64 marks they rise from 0 to 32, 272 and 1,040. The existing `positioned_cell_at` can locate the displayed cell before comparing its text. |

These are operation counts. The public and instrumented DLLs returned
identical bytes on the performance fixtures. All 180 previous performance
controls passed. No documented coding-standard violation was identified.
The same four-line expectation builder in the tests at `lib.rs:4619`,
`4654` and `4695` is a minor maintainability finding.

Rust Debug and Release each passed 672 tests. Core passed 107, and App
passed `--native-utf8-baseline`. The previous 268 and 18,526 ABI checks,
original 24 acceptance paths and 171 quota paths passed. All 14 manifest
inputs and three bundled DLL copies match the candidate. The three supplied
managed Release build logs show zero warnings and errors. The per-operation
traces are in `artifacts/review180-history/`, `artifacts/review180-cell/`,
`artifacts/review180-root/` and `artifacts/review180-stand/`. Issue #271
remains open.

### Implementation follow-up for Review 180

The implementation keeps submission ownership separate from display movement.
A hard-ended fragment moved by scrolling retains the edit inherited before its
split. Retirement credits an original revision only when a fragment that still
belongs to it actually emits bytes: an entirely replaced `VVVV` fragment does
not commit the original revision, whereas `VVVK` does. A zero-byte retirement
of unrelated rows also preserves the restored mark's original body and ending
receipt. The regression fixtures distinguish edits before and after splitting,
bulk and individual retirement, complete replacement and a surviving original
character, and submitted versus new line endings.

Tab replacement now carries original-slot ownership when a new glyph overwrites
the continuation cell of an earlier wide glyph. The exposed leading cell keeps
its consumed-slot state even when a later erase only sees an empty cell. Erase
classification uses that ownership independently of the UTF-16 length and of
whether a narrow replacement was submitted. A submitted projection reaching the
wrap boundary still retains the spacing needed by the next fragment; this is
separate from consuming slots inside a shorter tab receipt. The endpoint decision
is shared by the relevant erase paths.

Reflow carries the position supported by a received space to a surviving visible
item, including across a resize during erasure. It stops carrying that support
across omitted display padding and leaves tab projection geometry separate.
Restoring a temporary glyph after reflow drops only the padding introduced by
that glyph, preserving the preceding graphic's position. The extended legacy
checks caught two intermediate regressions (a coincident mark/character gained
one space, and a submitted narrow tab replacement lost one space). Both have
permanent tests and pass with the final implementation.

Validation uses independently constructed expected bytes, including preparation
receipts, silent edits and resizes, retirement output, the selected CRLF, and two
following flushes. The new ABI matrices cover 240 history paths, 3,876 cell-edit
paths, and 920 geometry paths. They combine counted, ascending, descending and
two-part erasure with resize before, after and between edits; prior recording is
omitted, performed before writes, or performed after the replacement writes as
appropriate. They include the controls where the correct result is a changed
body, not just an empty final flush. A separate 48-path cell smoke check and the
legacy geometry controls also pass.

For the two performance findings, overlapping fragments of one original tab are
classified once, with a monotonic live-span cursor. The 245-column case now
visits 245 cells instead of 30,380. Saved glyph comparison locates the displayed
cell directly rather than walking coincident format marks: the 256-mark,
16-empty-erase case visits zero saved items instead of 4,112. Instrumented and
public DLL bytes agree across 52 current performance controls; the previous
180 performance controls retain their bounds. These are visit counts, not
elapsed-time claims.

The final Windows x64 Release DLL is `AF316C6A` (SHA-256
`AF316C6A42366962F48E84F54FE14DEB95B1A71B97CFB3549B58A33CF241FB01`).
Rust Debug and Release each pass 680 tests; Core passes 107 and App passes
`--native-utf8-baseline`. The previous 18,526 and 268 ABI checks, older
regression suites, original 24 acceptance paths and 171 quota paths pass.
All 14 manifest inputs and three bundled copies match the final DLL. Native
and all three managed Release builds completed without compiler warnings or
errors. Debug compilation reported two incremental-cache hard-link warnings
and used the compiler's copy fallback; all Debug tests passed.


Evidence: `artifacts/r183/implementation.patch`, `final-new-*.log`,
`all-abi.log`, `final-perf*.log`, `perf-current.log`, `debug-final.log`,
`release-final.log`, `managed.log`, `core-release.log`, and `app-release.log`.
Issue #271 remains open pending independent review of the new candidate.


#### Review 181 — Which fragment was edited, when a glyph was recorded, and where it moved

Compared the packaged Windows x64 Release DLL `AF316C6A` with the previous
candidate `D1E5029A`. N is CRLF, M is U+FEFF, SP is an ASCII space and 0
means zero bytes. The tab fixture's prefix P is Q + 39 SP + T. Coordinates
are one-based. Each target or direct flush starts from a fresh session.

**Recording results**

| Priority | Public ABI reproduction | Expected and observed |
| --- | --- | --- |
| P1, both | At width 4, receive `AAAAB` from row 6 and submit CRLF on row 7. Change B to z before inserting a blank at row 7. Scroll margins 3–6 up once. Only an empty row retires. | Direct flush should give `AAAAz`. Both versions give only `z`. Upper CRLF gives N → z instead of AAAA + N → z. Lower CRLF gives z + N → 0 instead of z + N → AAAA. Including row 7 in the margins or omitting the scroll passes. Editing B after insertion correctly leaves only z due. A two-split version that restores C and then edits only the first A replays middle BBBB with zAAA. |
| P1, both | In the same paid-line fixture change B to z before splitting. Replace the first three As with Vs. Retire the upper fragment in margins 5–6 and restore z to B. | Both SU 2 and two SU 1 operations retire `VVVA`. The surviving original A commits this revision. SU 2 leaves B due. After the unit scrolls, direct flush and lower CRLF both give 0, losing B and its ending. If all four As are replaced, retirement emits `VVVV` and both partitions correctly leave 0 due. Widths 4 and 80 reproduce both history findings. |
| P1, counted path worsened | In the one-tab fixture write 界 at 48, flush, then write another 界 at 49 over the first glyph's continuation. Erase 47–48. The second glyph at 49–50 survives. | U = P + 5 SP + 界Y. Candidate counted erase gives 0 on direct flush, N → 0 on target or independent CRLF. Both unit orders give U. The predecessor's counted erase gave P + 7 SP + 界Y, and its unit paths lost the body. Changing the second glyph to 語 makes the candidate emit an incorrect 6 SP on the counted path. |
| P2, candidate regression | Preflush one tab, write 界 at 47 then 界 at 48, and erase 46–48. The erase also removes the second glyph's continuation at 49. | Only original slots 42–45 survive. Counted erase emits P + 38 SP + Y, versus the expected 4 SP in both unit orders and all predecessor paths. A second case writes 界 at 47, flushes, overwrites its continuation with SP and erases 47–48. Descending erase gives 38 SP instead of 5. |
| P2, both | In an unpaid two-tab fixture write 界 at 49 and then 界 at 48. Erase 48–50. | Of 15 slots, 12 survive. Both releases emit 12 SP for counted erase and 13 for either unit order. On target CRLF the differing body is followed by N and the pending independent 80 Bs and Z remain for flush. |
| P2, both | Flush one tab, insert two cells at 43, write a received SP at 42 and erase 43–45. | The erase covers two inserted cells and one original slot. With the received space, U is P + 8 SP + Y. Counted erase gives only 6 SP on both releases. Unit erasure and the control omitting the write at 42 give 8. |
| P2, candidate regression | Pay Q + 69 SP + KY. At width 40 write a temporary character at row 3 column 12; widen to 81, erase it at its observed new row 2 column 11, then return to 80. | Candidate direct flush replays Q + 69 SP + K + 9 SP + Y, or target CRLF replays it with N. The predecessor and the candidate's erase-before-widen control give 0 on direct flush and N alone on target CRLF. The same candidate passes the previously reported widening to 80. |
| P2, candidate regression | At width 40 put J, SP and K at row 2 columns 32, 36 and 37 and M + Y at row 3 column 1. Flush. Perform a 40→81→40 round trip, then erase J and the SP. | Both releases without the round trip give Q + 75 SP + K + M + Y. Only the candidate inserts another 3 SP between K and M after this round trip. The trip and edits give 0 at the time. Target CRLF and direct flush expose the extra bytes. |
| P2, both | Keep the previous mixed-width fixture but place K at column 39 instead of 38, or keep K at 38 and replace the following X with wide 界. Widen after the first two unit erases. | At width 77 the candidate preserves the control at 38 but ascending erasure gives QKY instead of Q + 77 SP + KY at 39. At width 81 it drops both SP from Q + 76 SP + K + 2 SP + 界. Counted and descending erasure give the expected bodies. The predecessor also fails these variants. |

The geometry witnesses compare the final visible text and wrap boundaries
and check the bytes returned by every edit, resize and finalization. The
temporary character's position was read from the widened screen before the
erase. The pre-split edit and two-split undo oracles still fail 150 of
5,600 and 60 of 14,220 sessions respectively, down from 240 and 120 in the
previous candidate. The additional retirement oracle fails 48 of 7,680 in
both releases. These counts refer to the specified fixtures.

**Decision matrix**

Each independent CRLF below is on a new empty row. The arrow separates the
named CRLF from the subsequent flush. For the cell examples, U denotes the
body calculated from surviving original slots, actual received spaces and
positioned glyphs. The independent pending suffix S is empty in a paid
fixture and 80 Bs + Z in the unpaid two-tab example.

| Condition | Direct flush | Target CRLF → flush | Independent CRLF → flush |
| --- | --- | --- | --- |
| B was edited before the split, and only an unrelated blank retired | AAAAz | Upper AAAA + N → z, lower z + N → AAAA | N → AAAAz |
| B was edited after the split, and the original upper body is paid | z | Upper N → z, lower z + N → 0 | N → z |
| The restored B kept its original ending, and the retiring replacement contained no original bytes | 0 | On B, 0 → 0 | N → 0 |
| At least one original byte was in the retiring replacement, then z was restored to B | B | On B, B + N → 0 | N → B |
| A sibling edit was fully undone, then only the upper A changed. The middle split has a new ending | zAAA | On that middle fragment, N → zAAA | N → zAAA |
| A second write or erase truly changed the surviving text or original tab slots, including when the surviving glyph has the same spelling as the submitted one | U + S | U + N → S | N → U + S |
| Temporary cell fully removed across reflow, paid body restored, ending available | 0 | N → 0 | N → 0 |
| Equivalent erases or reflow retain a positioned glyph or a coincident mark and glyph, and the edit changed the body | U | U + N → 0 | N → U |

**Root cause and convergence**

At `model.rs:6856`, preserving a hard-ended fragment through the scroll
depends on a pending edit on that physical row. Its revision can instead be
inherited from a sibling. Once movement has discarded that relationship,
the per-row retirement check at `model.rs:8308` cannot recover who owned
the emitted A in VVVA. Preserve the inherited revision across every
surviving fragment, including fragments containing none of the edited cells.

The tab code uses original slot ownership for two different decisions.
Skipping the whole original interval when an endpoint retains its position
(`model.rs:10303`) skips some consumed slots too. Bypassing that predicate
in an isolated DLL made all three erase orders give 5 SP and the surviving
glyph. Separately, the inherited slot flag from the previous wide glyph at
`model.rs:2969` can satisfy the clipped-tab padding test at `model.rs:10100`.
In the 38-SP cases, disabling that use alone restored the expected bytes.
In the reverse-direction case the new glyph starts to the left of the
previous wide glyph. Its former right half is now exposed. The update at
`model.rs:2988` records the exposed leading half for the opposite overwrite.
In an isolated diagnostic, marking the exposed trailing cell as display-only
when the overlap consumed an original slot made all three paths give 12 SP.
The insertion case crosses a different boundary. A replaced cell before
the erase can satisfy `erased_tab_prefix` at `model.rs:10265`. Applying its
display-only flag to the entire cut at `10352` includes two inserted cells.
Suppressing that blanket application restored 8 SP in the counted case.

For geometry, the candidate updates the previous row's recorded padding
start to its graphic extent at `model.rs:9596`. Suppressing this update
and its associated promotion reset eliminated the new 81-column undo replay.
At `reflow.rs:1014`, a prior space can confer position on a glyph that lands
at the first cell of a fragment. Suppressing this assignment eliminated the
three invented spaces before M. Extending it experimentally to an interior
cell restored the missing 77-SP prefix and both spaces before 界 but still
failed the mark control. These interventions identify which decision is
overbroad or too narrow. Retain the interval needed by the *specific*
surviving item, including any coincident mark and its order.

For the next acceptance pass, vary the edited sibling independently of the
moved or retired sibling. Submit between overlapping writes as well as
before and after them. Reverse both write order and erase order. Place the
surviving glyph immediately before, on, and after a new wrap boundary,
including a wide glyph and a leading mark. Use the same independent
expected body for equivalent operations, and compare intermediate output
and the remaining due body for each CRLF target.

**Standards and cost per operation**

| Priority | Workload | Measured predecessor → candidate |
| --- | --- | --- |
| P2 | At width 32, record 256 As, replace them with 256 Vs and submit the full line with flush or CRLF. | 257 → 769 saved-item visits. The ownership checks at `model.rs:8280` and `8308` inspect replacement coverage even for a complete submission. Their results are needed when settling surviving parts after partial retirement. |
| P2 | Place 256 U+FEFF at column 49, then restore the same J at column 46 after each of 16 repeated erases in a submitted tab interval. | 19,904 → 24,880 saved-position visits with individual calls. All 4,976 extra visits come from the reverse `column_end()` scan at `model.rs:10328`. The per-erase cache expires while the same submitted extent remains valid. Both releases return the initial 899 bytes and nothing thereafter. |

Public and diagnostic bytes agreed in the operation-count comparisons. The
reported 30,380 → 245 and 4,112 → 0 improvements are confirmed. All 52
current and 180 preceding cost controls passed. The supplied script for
20 of the older controls selected an older instrumented DLL for part of the
comparison. Those 20 were rerun with the candidate's instrumented binary.
No documented coding-standard violation was found. The duplicated four-line
test expectation at `lib.rs:4752`, `4783` and `4831` is a minor
maintainability finding.

All 5,036 new paths, the additional 48-path smoke test, 18,526 previous ABI
cases, 268 earlier cases, the original 24 acceptance paths and 171 quota
paths passed independent replay. Rust Debug and Release each passed 680
tests, Core passed 107, and App passed `--native-utf8-baseline`. All 14
manifest inputs, the public DLL and its three packaged copies match. The
three supplied managed Release build logs show zero warnings and errors.
Evidence is under `artifacts/review181-history/`, `review181-cell/`,
`review181-root/` and `review181-stand/` within `artifacts/`.
Issue #271 remains open.

### Implementation follow-up for Review 181

The implementation keeps #271 open for independent review. This follow-up
covers the nine Text findings, both cost findings, and the adjacent failures
found by crossing intermediate receipts and reflows with the erase orders.
The existing recording specification is unchanged.

**Revision ownership and retirement**

A moved hard fragment retains its inherited pre-split body even when its
edited cell belongs to a sibling. Scrolling an unrelated blank therefore
cannot make the unedited sibling paid. The same ownership survives separate
retirement calls: an emitted original `A` in `VVVA` commits the shared
revision, whereas a complete `VVVV` replacement does not. Controls edit
before and after splitting, move either sibling, restore the edit, and
submit each surviving fragment independently.

**Original tab slots and replacement glyphs**

Live glyph provenance now distinguishes a direct tab replacement from a
replacement that inherited its predecessor's consumed slot. This uses the
existing private flag byte, preserving the 32-byte public cell layout.
Both halves of a wide glyph retain their blank provenance through reflow.
Endpoint projection and consumed original slots consequently remain
separate decisions across overlapping writes, intermediate flushes, and
width changes. Inserting cells does not make those new cells original tab
slots. The erase no longer classifies its entire blank range as consumed
merely because it intersects an old tab prefix.

The expanded checks also exposed a narrow replacement after an unpaid wide
glyph and a wide continuation whose blank provenance disappeared during
reflow. Both are covered by the same inherited-slot distinction and by
preserving the continuation's provenance. Their first output is checked,
not just the empty flush after it.

**Logical position and reflow**

A surviving graphic can retain its received-space interval inside a new
fragment, not only at its first column. A coincident unpositioned mark does
not acquire that interval from an unrelated earlier space. Cancelling a
temporary continuation preserves an omitted interval when a surviving
character lies beyond it; the interval's start is never moved beyond its
end. These rules are checked together with the 77-column missing prefix,
the 81-column wide suffix, and the coincident mark that must not gain spaces.
The older leading-space control also prevents assigning an interval twice:
an already anchored received space keeps its own interval instead of
promoting the following graphic. This extra regression was found by replaying
the older ABI corpus and now has an explicit first-receipt test.

**Cost and validation**

Complete submissions skip retirement ownership scans that are only needed
to settle surviving fragments. Recorded extent lookup skips runs of
zero-width items at the same column using the sorted position index.
Instrumentation counts the binary-search probes as well as selected items.
The 256-character replacement now visits 257 saved items instead of 769.
The 16 erase/redraw cycles with 256 coincident marks visit 5,120 saved
positions instead of 24,880, including the added extent lookup (1,024
instead of 4,976). These are operation counts, not timing claims.

Eight permanent tests cover the ownership, replacement and reflow rules.
The red tests reproduce the baseline failures before the production fix.
Setup receipts, edits, resizes, retirement, the first submission, CRLF and
subsequent flushes are checked against explicit expected bytes. Public ABI
matrices include counted, ascending, descending and two-part erases;
79/80/81-column excursions at each edit boundary; an intervening receipt;
and independent choices of edited, moved and finalized fragment.

The final Windows x64 Release DLL is `52957AEA` (SHA-256
`52957AEA0F1BAB405D67C891613E02DEEEBE72B176777E88EFDFACA77A746D2F`). Rust Debug and Release each pass 688 tests;
Core passes 107 and App passes `--native-utf8-baseline` in the ordinary
Windows user environment. The new ABI matrices pass 16,087 paths,
the previous matrix passes 18,526, and the immediately preceding
ownership/cell/geometry matrices pass 5,036. Older ABI suites,
the original 24 acceptance paths and 171 quota paths also pass. All 180
older cost controls, 52 preceding controls and 20 new cost workloads (80 binary transcript checks)
pass. All 14 input hashes and the three bundled DLLs match the final manifest.
Native and the three managed Release builds report no compiler warnings or
errors. The implementation does not close the issue.


Evidence: `artifacts/r184/verification.json`, `history-cross-results.json`,
`cell-cross-results.json`, `final-new-*.log`, `final-legacy-*.log`,
`final-perf-*.log`, and the native/managed build logs. The older 20-condition
performance runner explicitly loads this follow-up's instrumented DLL;
it no longer obtains that side of the comparison from an earlier runner.


### Additional combination verification after 52957AEA

The additional ABI matrix varies the edited fragment independently from the
moved or retired fragment. It inserts body submissions and width excursions
before and after splits, replacement, individual retirement calls, and erase
steps. Every receive, resize, retirement, CRLF and the following flushes has
an explicit expected byte string. A resize resets scroll margins, so the
retirement harness explicitly reestablishes the selected margins after an
intermediate resize before retiring the next fragment.

Two additional geometry failures were reproduced on `52957AEA`:

- A temporary continuation written at width 40, reflowed to 81, then through
  80 and back to 81 before erasure caused the already recorded `Q + 69 SP + KY`
  to be replayed with nine extra spaces between K and Y. Submitting the
  temporary text before erasure exposed the same stale projection in the
  changed body, where the original spelling must be emitted again.
- An ascending prefix erase interrupted at width 77, with a 76-to-77 or
  78-to-77 excursion, lost all 77 spaces before the surviving K. The same
  erase without the extra excursion emitted `Q + 77 SP + KY` correctly.

The first issue retained the stable status of a temporary projected interval
when the last continuation item disappeared. Clearing that status belongs to
the geometry update, including when the erased item was already submitted;
body coverage is evaluated separately. The surviving preceding anchors then
determine which part of the interval is still needed.

The second issue reconstructed a received-space anchor once, but did not
carry that specific relationship through the next reflow. A private bit on
the glyph now identifies the inherited interval. Reflow preserves it with
the glyph and restores the relationship on the new preceding fragment. The
public cell layout remains unchanged. The earlier diagnostic that applied
the rule to every addressed glyph was rejected because four existing tests
showed that unrelated anchors must not inherit the interval.

Two permanent tests check these cases together with the no-excursion and
real-edit controls, both before and after submission. Both tests fail against
the saved `52957AEA` source and pass after the fixes. Diagnosis and throwaway
instrumentation remain under `artifacts/r185`; production code contains no
diagnostic switches. The changes use existing constant-time content metadata
and the existing per-cell reflow walk; they add no allocation or search loop.

The final Windows x64 Release DLL is `F3B51180` (SHA-256
`F3B5118049B2F0DC16525F70C5A6261E26B6E8304C6E018283D3658149C276FE`). All 50,544 additional ABI paths pass, as do
the preceding 16,087, 18,526 and 5,036 matrices and the older ABI suites.
The original 24 acceptance paths and 171 quota paths pass. Rust Debug and
Release each pass 690 tests, Core passes 107, and App passes
`--native-utf8-baseline`. All 14 source input hashes and the three bundled
DLL copies match the final manifest. Native and all three managed Release
builds report no compiler warnings or errors. #271 remains open for review.


Evidence: `artifacts/r185/verification.json`, `final-new-*.log`,
`final-previous-*.log`, `final-legacy-*.log`, `final-prior-*.log`,
`test-red-final.log`, `test-paid-red.log`, the six `target-*.log` controls,
`trace.log`, and `probe-{none,anchor,stable,both}.log`.


### Additional combination verification after F3B51180

The next matrix crosses temporary continuation edits and positioned-prefix
erases with intermediate submissions, width excursions before and between
erases, and whole/ascending/descending erase orders. Each case pairs a complete
cancellation with a surviving real edit. Expected bytes are computed from
the surviving logical positions and the last accepted body, including an
append-only suffix when appropriate. Every preparation receive, resize,
edit, CRLF and the following two flushes is checked individually.

Four related failures were reproduced on `F3B51180`:

- Submitting the temporary A at width 40 before erasing it retained nine
  obsolete spaces between K and Y. The changed body should return to
  `Q + 69 SP + KY`, even though its previous temporary revision was recorded.
- Moving A to width 81, erasing it there and flushing immediately exposed
  the same nine obsolete spaces. Waiting for a resize to 80 masked the error.
  A later resize must not be responsible for normalizing an already erased
  continuation before submission.
- After writing a second temporary C, erasing A and resizing 81-to-80-to-81
  lost the nine spaces that C still needed. C had no position anchor because
  A had already promoted the preceding interval when C was written.
- Placing the rightmost J before the leading received space and T, then
  resizing before clearing the preceding row, added 40 unwanted spaces.
  The same initial order without resizing keeps only the received space.
  The independent order/width matrix reproduces 200 failures in 480 paths
  on F3B51180, including both submitted and unsubmitted bodies.

The fix separates the surviving geometry from its submission comparison.
An empty or unpositioned leading continuation can release the temporary
projection when a surviving positioned prefix owns the interval, even when
the erase produces a new body revision. The preceding interval is bounded by its own last surviving item, not the last item of an
entire wider physical row. Each new continuation item also retains its own
ownership of the already promoted columns. This does not transfer the
independent position of a leading received space to the following glyphs.
Erasing A therefore releases only columns that no remaining item needs;
keeping C still produces the complete changed body.

Reflow also carries the origin of an unpositioned leading input space in an
existing private glyph flag. The space can move into the interior of a wider
physical row without becoming an anchor for the previous fragment. This
preserves the input-order distinction across repeated width changes without
changing the public cell layout or adding a per-row search.

Broader diagnostic conditions were rejected: unconditional propagation of
anchors changed established received-space behavior, and bypassing submission
comparison for every empty continuation released unrelated projected gaps.
The seven existing content tests that exposed those distinctions, the new
cancellation/survivor tests, and the unchanged-history visit bound are retained
as explicit controls (`ready-*.log`, `regression-history-fixed.log`).

Two permanent tests fail against the saved F3B51180 implementation and pass
with the changes. They cover 112 combinations of submission, cancellation,
real edits, immediate flushes, intermediate reflows, and target/independent
CRLF. The existing leading-space test additionally covers the opposite initial
placement order and its intermediate width changes. Production code has no
diagnostic environment switches. The interval search replaces the existing search rather than adding a second traversal;
no new collection or allocation is introduced.

The final Windows x64 Release DLL is `8FFFB83B` (SHA-256
`8FFFB83BBFA8ACFE35A85E5B435005E73C01316E5757507DD35B23972C956B58`).
All 6,640 additional ABI paths pass: 3,360 continuation/submission paths,
2,800 positioned-interval paths, and 480 leading-space/order paths. The
preceding 50,544, 16,087, 18,526 and 5,036 matrices, the older ABI suites,
the original 24 acceptance paths, and all 171 quota paths also pass.
Rust Debug and Release each pass 692 tests; Core passes 107 and App passes
`--native-utf8-baseline`. All 14 source input hashes and the three bundled
DLL copies match the final manifest. Native and the three managed Release
builds report no compiler warnings or errors. #271 remains open for review.

Evidence: `artifacts/r186/verification.json`, `final-matrices.log`,
`final-continuation.log`, `final-interval.log`, `final-leading.log`,
`leading-baseline.log`, `test-red.log`, `test-survivor-red.log`,
`test-leading-complete.log`, `debug-complete.log`, `release-final.log`,
`core-release.log`, and `app-release.log`. Diagnostic branches are retained
only under `artifacts/r186/probe`; production code has no diagnostic switches.

#### Review 182 — Surviving revisions and the original columns of overwritten cells

The independent review compared the Windows x64 public ABI of `8FFFB83B`
with the two intermediate builds `52957AEA` and `F3B51180` and the last
reviewed build `AF316C6A`. N means CRLF, M means U+FEFF, SP is one ASCII
space, and 0 means zero bytes. P is the paid or pending tab fixture's
prefix Q + 39 SP + T. Each finalization target uses a fresh session.

**Recording findings**

| Priority | Reproduction | Expected and observed |
| --- | --- | --- |
| P1, all four builds | Record AAAAB and its ending starting at row 6 on a four-column screen. Change B to z, then IL at row 7. In margins 3–6, put the cursor at row 3 and DL once. The empty row is discarded, the upper fragment moves, and the lower fragment survives. | Direct flush should give AAAAz. It gives z. Upper CRLF gives N → z instead of AAAA + N → z. Lower CRLF gives z + N → 0 instead of z + N → AAAA. SU at the same edge passes on the three newer builds. Both widths 4 and 80 reproduce the DL failure. |
| P1, all four builds | In the same paid fixture edit upper A to z before IL at 7. After the split, write V over B on row 8. SU once in margins 7–8, retiring only the blank row. Restore z to A on row 6. | Only V is due. Direct flush gives AAAAV. Upper CRLF gives AAAA + N → V instead of N → V. Lower CRLF gives V + N → AAAA instead of V + N → 0. Restoring A before movement or omitting the scroll gives V. The same failure occurs with partial lower replacement and at width 80. |
| P1, all four builds | Flush the one-tab fixture. Write 界 at 44, J at 45, then 界 again at 44. Erase 44–45 together or in either order. | U = P + 5 SP + Y. All three erases lose the whole changed body. Direct flush gives 0, target CRLF gives N → 0, independent CRLF gives N → 0. Erasing the same original slots without the three writes gives U. Decomposed é in place of J also reproduces. |
| P2, introduced by 52957AEA | Write 界 at 44 and flush. Erase 43–45. | All three newer builds give P + 6 SP + Y in all erase orders. Four of the seven original slots survive, so P + 4 SP + Y is due. AF316C6A passes. An omitted intermediate flush is a passing control for the adjacent repeated-write fixture. |
| P2, all four builds | In an unpaid one-tab fixture put J at 47 and J at 48, then erase 46–49. | Four original slots survive. A counted erase produces P + 37 SP + Y, compared with P + 4 SP + Y for both unit orders. Target CRLF submits the erroneous body and N. The independent 80 Bs and Z remain due. |
| P2, introduced by 8FFFB83B | Pay Q + 69 SP + K + 9 SP + X. At width 40 write a temporary character at row 3 column 12. Widen to 81, erase it at its observed row 2 column 11, then return to 80. | With no intervening receipt, direct flush should give 0. It replays Q + 69 SP + KX. The preceding three builds give 0. With the temporary text submitted, the restored body is due, including all nine spaces. The candidate emits the same shortened body. The original unpositioned Y control passes on the candidate. |
| P2, all four builds | Use the corresponding paid Q + 69 SP + KY fixture, widen to 79 instead of 81, erase the temporary character at its observed row 2 column 13, then return to 80. | Direct flush replays Q + 69 SP + K + SP + Y instead of 0. Target CRLF replays it with N. With the temporary text submitted, the restored body must include KY with no intervening space. At width 81 this Y control passes on the final build. |
| P2, all four builds | At width 40 put K at row 2 column 37 and M then Y at row 3 column 1. Flush Q + 75 SP + K + M + Y. Make a lossless 40→88→40 round trip without editing. | Each resize is silent. The next flush replays the paid body with 3 SP inserted between K and M. Target CRLF replays it with N. Without the excursion direct flush is 0 and target CRLF gives N alone. Plain Y and M followed by a genuinely positioned X pass as controls. |

**Decision matrix**

The body and ending receipts are independent. Retiring an empty row emits
no bytes of either surviving fragment. U is a genuinely changed target
body serialized from its surviving original slots, marks and required
positions. S is the remaining independent body, such as 80 Bs and Z in the
unpaid tab fixture. Each independent CRLF is on a fresh empty line.

| State when the next operation is received | Direct flush | Target CRLF → flush | Independent CRLF → flush |
| --- | --- | --- | --- |
| B changed before splitting, both fragments survive movement, no shared bytes submitted | AAAAz | Upper AAAA + N → z, lower z + N → AAAA | N → AAAAz |
| Upper edit fully undone before any shared submission, independent lower edit survives | V | Upper N → V, lower V + N → 0 | N → V |
| A real change removed original slots or changed their replacement glyphs | U + S | U + N → S | N → U + S |
| Temporary edit fully undone before submission, original body restored, ending available | 0 | N → 0 | N → 0 |
| Temporary edit submitted, then erased, making the previous shorter body U due | U | U + N → 0 | N → U |
| Lossless reflow of paid text, with the same order and positions of explicit spaces, marks and glyphs | 0 | N → 0 | N → 0 |

**Root cause and convergence**

The previous movement, undo and retirement oracles now all pass: 5,600,
14,220 and 7,680 paths, respectively. They previously had 150, 60 and 48
failures. Changing the movement operation to IL or DL at the same edge,
with only blanks discarded, gives 540 mismatches in 5,400 paths on each
build. All 540 occur with DL. At
`model.rs:6896` preserving an inherited body on a hard-ended row depends
on `RowShift::Scroll`. Whether a surviving fragment owns pending bytes is
determined by the edit and its receipts, including when the edit is on its
sibling. A second witness shows the converse: moving an independently
edited lower fragment can prevent an unpaid edit on the upper fragment
from being cancelled. The order of undo and movement changes the result
even though no original bytes were submitted between them. The two-edit
matrix has 512 mismatches in 3,840 paths on each build. Leaving a second
inserted blank between the pieces prevents replay. This matches the
inserted-row prerequisite for restoration at `model.rs:5853–5858`.
The early-undo and late-undo controls have identical public snapshots,
including wrap flags. The additional 7,200 partial-CRLF/undo and 720
retirement/width controls pass on the candidate.

At `model.rs:2996` a replacement glyph derives inherited slot ownership
from its starting base. In the 44→45→44 fixture only the second cell of the
incoming wide glyph still carries the former ownership. An isolated change
considering both covered cells restored all three erase orders. A different
decision at `model.rs:10402` exempts a matching submitted wide glyph from
consuming its original slots. Suppressing that exemption restores the 4-SP
result in the paid-wide case. A third decision at `model.rs:10169` treats a
clipped endpoint as justification for display padding. Suppressing its
padding effect fixes the 37-SP result. Track the original slots consumed
by a write, the live footprint after that write, and which bytes were
submitted separately.

The temporary-X and original-Y controls distinguish two intervals on an
identical screen. X already owned the nine preceding spaces. The temporary
character alone introduced them in the Y fixture. At `model.rs:9665` the
restoration sets the preceding padding start to the last graphic *inside*
the saved interval. In an isolated build, using the full graphic extent
instead restores X but causes Y to gain the same nine spaces. At width 79
the continuation retains an extra column before Y even after erasure. Its
trace has an empty saved interval (start 2, end 1). The width-81
intervention does not resolve this width-79 case. In the no-edit round trip,
disabling the trailing-mark contribution at `reflow.rs:647` alone prevents
the three invented spaces. Preserve the gap required by each surviving
item and the position of a coincident mark relative to it.

For acceptance, keep the same expected bytes while varying movement
whenever the retired bytes and logical relationships are identical. Cross
the order of an undo and a sibling's move, same/different replacement
spelling, and the time of the first flush. For reflow, pair a previously
positioned survivor with one whose gap arose solely from the temporary
write. Place each on both sides of the wrap and include a pure width round
trip on already recorded text. Check the next target and independent CRLF
as well as direct and repeat flushes.

**Cost and standards**

P2: `RecordedRow::column_end` at `model.rs:1340` applies a binary search
of the remaining prefix even for a single zero-width mark at a column.
In a 640-column display with 250 U+FEFF at distinct columns, 16 identical
erase/redraw pairs require 85,200 saved-position visits versus 15,040 on
AF316C6A. At 160 columns and 50 distinct marks the counts are 39,280
versus 11,520. All four public/instrumented transcripts agree, including
the initial 1,970-byte submission in the larger case and both final empty
flushes. An adjacent-column check can distinguish singletons before looking
for an equal-column run. The existing coincident-mark improvement
(24,880 → 5,120) and 256-character replacement improvement (769 → 257)
were independently confirmed. These numbers count visits, not elapsed time.
No documented coding-standard violation was identified.

All 96,833 paths in the five published matrices (6,640, 50,544, 16,087,
18,526 and 5,036) passed independent replay, as did the original 24
acceptance and 171 quota paths. Rust Debug and Release each passed 692
tests, Core passed 107, and App passed `--native-utf8-baseline`. The 14
source inputs, Release DLL and three packaged copies match the manifest.
The three supplied managed Release build logs show zero warnings and
errors. Independent probes and receipts are in
`artifacts/review182-history/`, `artifacts/review182-cell/`,
`artifacts/review182-root/` and `artifacts/review182-stand/`. Issue #271
remains open.

#### Follow-up to Review 182 — Revision ownership and positioned survivors

The follow-up treats the eight Text findings as three state transitions rather
than eight input signatures. A surviving split revision retains its ownership
when a blank is removed by DL as well as SU. Cancelling the original edit still
works after its last inserted layout row has disappeared; an independent later
edit remains due. A replacement grapheme inherits consumed-tab provenance from
every cell it covers. Submitting that grapheme does not restore the original tab
slots when it is subsequently erased.

For geometry, a positioned survivor beyond an omitted interval retains its own
columns. An unpositioned continuation glyph does not acquire those columns from
a temporary input. A leading omitted interval is preserved when the temporary
input is erased, including after that input was submitted. Reflow distinguishes
positioned marks from marks transported beside an unpositioned continuation.
This retains the original nine spaces before X while releasing the temporary
nine spaces before Y and avoids promoting three spaces before M.

The new matrix also found and fixed two adjacent cases: repeated DL across
nested splits still lost sibling revisions, and a resize between two narrow
tab overwrites caused the erase endpoint to exempt an additional consumed slot.
The former now uses the surviving revision and gap state independently of the
row-shift command. The latter distinguishes a single projected endpoint from
an erase that also removes original tab columns. The old single-endpoint
projection case remains covered.

Seven permanent tests exercise the public recording seam. The independent ABI
matrices check each preparation receipt, write, resize, erase, retirement,
CRLF, and subsequent flush rather than accepting agreement between two DLLs.
Append-only receipts are checked as suffixes where the preceding bytes have
already been submitted. Cancelling a temporary input and keeping a real edit
are separate arms.

| Additional oracle | Paths | Dimensions |
| --- | ---: | --- |
| Minimal history, cell, and geometry reproductions | 210 | Direct flush, target CRLF, independent CRLF, repeated flush |
| Nested revision movement | 16,200 | Edited sibling, split order, DL/IL, submission boundary, intermediate width, selected ending |
| Original versus temporary position | 4,800 | X/Y, original K column, initial receipt, retained/removed input, width 79/81/88 and compound trips, intermediate receipts |
| Covered tab slots | 5,346 | Narrow/combined/wide overwrites, intermediate receipt, whole/ascending/descending erase, repeated erase, intermediate width |
| Last-gap cancellation | 3,840 | Partial/full later edit, early/late cancellation, SU/DL, width excursion, target ending |

For performance, `RecordedRow::column_end` searches for a format run only after
an adjacent item confirms a shared column. The distinct-column measurement
counts both the added adjacency checks and binary-search comparisons: 85,200
position references become 22,560 for the 640-column, 250-mark case. The matched
same-column control changes from 8,320 to 8,400 references, the bounded adjacency
check overhead; its long run still uses binary search. These are visit counts,
not timing measurements. Instrumented and public DLLs return identical bytes.

Final Windows x64 Release DLL: `B68E7A3C`. All 30,396 new ABI paths and the existing 96,833 matrix paths pass. Rust Debug and Release each pass 699 tests; Core passes 107 tests and App passes `--native-utf8-baseline`. The original 24 acceptance and 171 quota paths also pass. All 14 source inputs and three bundled DLLs match the final build manifest. Native and the three managed Release builds contain no compiler warnings or errors. #271 remains open for review.

Evidence: `artifacts/r187/verification.json`, `final-history.log`,
`final-cell.log`, `final-root.log`, `final-history-cross.log`,
`final-root-cross.log`, `final-cell-cross.log`, `final-cancel-cross.log`,
`matrices-final.log`, `debug-final.log`, `release-final.log`,
`performance-before.log`, `performance-after.log`, `core-release.log`,
and `app-release.log`. Probe switches and counters exist only in the artifact
directory. No Issue transition or external publication was performed.


#### Additional validation of B68E7A3C — Covered slots and reflowed leading intervals

The additional public-ABI matrix pairs cancellation with retained changes and
checks each receive, resize, retirement, CRLF, and both subsequent flushes
against independently specified bytes. The history cases swap the edited part
and the moved or retired part. They distinguish DL/IL deleting only blanks from
SU/SD actually submitting a nonempty part. A submitted prefix is deducted from
append-only output; an intermediate receipt is not silently discarded.

The matrix found two further defects in B68E7A3C:

- Writing wide glyphs at columns 44 and 45, then J at column 44, exposes and
  reuses an original tab slot. Erasing columns 43–47 leaves two original slots,
  but the baseline records three spaces. The same test without either earlier
  wide overwrite succeeds. The write path had ignored the original-tab flag
  whenever the cell was currently blank. It now transfers that provenance
  independently of whether a glyph presently occupies the cell.
- Two temporary writes at logical columns 92 and 94, with width 40→79 between
  them, can turn the original KY into K SP Y after both are erased and width is
  restored to 80. Either temporary write alone is correct. The second write had
  consumed an omitted leading interval before an existing unpositioned Y.
  Writing beyond that item now preserves its preceding omitted interval. The
  later write still retains its own addressed position while it survives.

Both permanent regression tests fail against the baseline source and pass with
the fix. The position test pairs the original positioned X with unpositioned Y,
keeps or removes the second input, and separately submits the temporary revision.
It checks direct flush and CRLF on either fragment or an independent row. The
tab test checks initial submission, whole/ascending/descending erase, and each
submission path. Neither fix introduces a new full-row or full-line scan.

| Additional independent oracle | Paths | Dimensions |
| --- | ---: | --- |
| Split revision ownership | 13,824 | Upper/lower edit; before/after split; SU/SD/DL/IL; moved part; actual retirement; cancellation/retention; intermediate flush and compound width trip; selected ending |
| Overlapping tab replacements | 6,912 | One/two tabs; wide/narrow/combined glyphs; overwrite direction; intermediate receipt; initial recording; erase order; intervening 79/81 width trips |
| Two temporary positions | 14,400 | Positioned X/unpositioned Y; original K column; two write positions; retained/removed final input; erase order; width 79/81/88 and compound trips; intermediate receipts; selected ending |

All 35,136 additional paths pass. Before the fixes, the history matrix passed,
the tab matrix had 576 failures, and the two-position matrix had 720 failures.
The tab oracle tracks current glyphs and remaining original tab slots separately:
overwriting one half removes the whole earlier glyph, while the original slot
provenance still governs a later erase. The position matrix keeps each addressed
write within the same surviving logical body throughout reflow.

Final Windows x64 Release DLL: `14A104AB`. All 35,136 new ABI paths, the previous follow-up’s 30,396 paths, and the existing 96,833 matrix paths pass. Rust Debug and Release each pass 701 tests; Core passes 107 tests and App passes `--native-utf8-baseline`. The original 24 acceptance and 171 quota paths also pass. All 14 source inputs and three bundled DLLs match the final build manifest. Native and the three managed Release builds contain no compiler warnings or errors. #271 remains open for review.

Evidence: `artifacts/r188/verification.json`, `source.diff`, `history-baseline.log`,
`cell-baseline.log`, `root-baseline.log`, `red-cell.log`, `red-root-confirm.log`,
`final-history.log`, `final-cell.log`, `final-root.log`, `new-final.log`,
`matrices-final.log`, `debug-final.log`, `release-final.log`, `core-release.log`,
and `app-release.log`. Diagnostic switches and traces are confined to
`artifacts/r188/diag`; none are present in production sources.


#### Review 183 — Submitted fragments, the last tab slot and the owner of a gap

The Windows x64 public ABI of candidate `14A104AB` was compared with
`B68E7A3C` and the last reviewed DLL `8FFFB83B`. The six recording
counterexamples below reproduce on all three. N denotes CRLF, SP denotes
one ASCII space, and 0 denotes zero bytes. In the one-tab fixture, P is
Q + 39 SP + T, with seven original tab slots at columns 42–48. The
unpositioned continuation Y immediately follows the surviving slots and
glyphs in serialized order. Each finalization target uses a fresh session.

| Priority | Reproduction | Expected and observed on the candidate |
| --- | --- | --- |
| P1 | At width 4, receive AAAAB at row 6 and finalize on row 7. Change the first A to z. Scroll margins 5–6 up once, removing a blank and splitting the joined body for the first time. Restore z to A at row 5. | Direct flush should be 0 and emits AAAAB. Upper CRLF should give N → 0 and gives AAAA + N → B. Lower CRLF should give 0 → 0 and gives B + N → AAAA. DL removing the same blank and width 80 also reproduce. |
| P1 | At width 4, finalize AAAABBBBC starting at row 6. Change the first A to z, scroll margins 7–10 down once, then 5–8 up once. Submit BBBB + N on row 7. Delete the blank at row 6 in margins 6–10. Finalize the upper fragment on row 5. | Upper CRLF emits zAAA + N as expected. Flush should emit C and emits BBBBC. Direct flush from before that CRLF correctly emits zAAAC. Editing the middle to BVBB before submitting it duplicates BVBB in the same way. |
| P1 | Place K in column 48 and flush. Erase columns 42–47, consuming the six remaining original tab slots. | The revised body is P + KY. A single ECH loses the entire revision. Direct flush gives 0 and target CRLF gives only N. Ascending and descending unit erases both emit P + SP + KY. Leaving one or two original slots gives the expected one or two spaces. |
| P2 | Write 界 at 43, J at 43, then 語 at 44. Erase 43–45. | Four of the seven original slots survive. All three erase orders give P + 6 SP + Y instead of P + 4 SP + Y. Dropping any of the three writes removes this failure. |
| P2 | Write F at 44 and J at both 45 and 47. Erase 45–48 as four descending unit erases. | The expected P + 2 SP + FY is also the result of a single erase and four ascending erases. Descending erases insert another 32 SP between F and Y. |
| P2 | At width 40, pay Q + 66 SP + KY with K at row 2 column 28. Add a temporary tilde at row 3 column 12, widen to 67, erase only the tilde at its observed row 2 column 25, then restore width 80. | With the temporary body unpaid, flush should give 0 and emits Q + 66 SP + K + 12 SP + Y. After submitting the temporary body, the restored body is due, again with zero spaces between K and Y. The candidate inserts the same 12 spaces. Erasing before the resize, choosing width 68, or using an originally positioned X at width 67 passes. |

**Expected recording decisions**

For a genuine edit, U is the serialized body still due after accounting for
any bytes of the current revision already submitted. In the tab examples
the original fixture and the independent line have already been flushed.
An independent CRLF below is on a fresh empty line. Each arrow separates
two individual ABI calls. A further flush is empty in every column.

| State before finalization | Direct flush | Target CRLF → flush | Independent CRLF → flush |
| --- | --- | --- | --- |
| Fully undone pre-split edit, no bytes of that revision submitted and no surviving local edit | 0 | Newly created upper end N → 0. Original finalized lower end 0 → 0 | N → 0 |
| Three fragments, upper changed, middle body and ending submitted, lower C still due | zAAAC | Upper zAAA + N → C. Middle 0 → zAAAC. Lower C + N → zAAA | N → zAAAC |
| Changed tab or glyph body with an available ending | U | U + N → 0 | N → U |
| Original positioned or unpositioned body restored before the temporary edit was submitted, ending available | 0 | N → 0 | N → 0 |
| Same restoration after submitting the temporary edit, previous shorter body U now due, ending available | U | U + N → 0 | N → U |

The serialization rule shared by the tab and spacing findings is to retain each
surviving original tab slot and each explicit space once. Erasing the last
slot leaves zero tab spaces. Replacing either half of a wide glyph removes
the entire glyph. A positioned survivor retains the gap needed to locate
that survivor. A temporary item releases its gap when erased. The submitted
state determines whether those bytes are due, independently of their spelling.

**Cause and repeatability**

- The upward move takes the split path with `keep_pending` false and reopens
  the surviving parts without retaining the edit needed to cancel them
  (`model.rs:7113`, `model.rs:7173`). In the three-fragment case the middle
  fragment is already fully submitted and has a recorded independent end.
  Finalizing the upper part reopens the middle outside the submitted range
  (`model.rs:8415`). Both state transitions were observed in diagnostic
  DLLs that reproduced the public bytes.
- The last-slot check skips original-slot classification when no tab
  fragment survives (`model.rs:10387`). When a narrow glyph replaces a
  wide one, the exposed right cell retains the display flag but loses its
  original tab membership (`model.rs:3023`). The descending erase selects
  the clipped-tab branch and restores display columns up to the row extent
  (`model.rs:10189`, `model.rs:10553`). Isolated changes to each decision
  restored the expected bytes for its respective witness.
- At width 67, K and Y land on the same row. K owns a position and Y does
  not. Immediately before the return to width 80 the intervening 12-column
  interval is still promoted. The early return at `model.rs:9615` sees a
  surviving position on the row even though its last glyph, Y, has no such
  position. At width 68 the two glyphs are on separate rows and the same
  interval is omitted. A row-level test of whether a position survives does
  not identify which glyph owns which side of a gap.
- Recordedness depends on the revision at edit time, the spans actually
  submitted and which ending was submitted. Row position and the number
  of intervening blank rows are insufficient to recover those facts.
  Acceptance checks should compare every receipt against a small independent
  model of spans, endpoints, original tab slots and positioned items.
  Vary which side moves at the first split, zero versus one surviving slot,
  and wrap width immediately before, on and after a positioned glyph.

**Specification review**

The accepted split examples determine the expected bytes for the history
witnesses. Q57 in `receive-logging-issue.md` still speaks of the versions
of an individual row. Reading that as a physical row permits XAAA for the
pre-split edit that the binding matrix requires to emit as XAAABBBB.
Use “logical output line at the time of the edit” and refer to the existing
rules for surviving spans and line endings.

The phrase “can still require spaces to preserve its column” in
`session-and-recording.md` leaves ownership open. The existing X/Y fixtures
fix the intended distinction. A positioned glyph retains enough columns to
reach its own position. A continuation copied by reflow acquires no such
claim. A temporary item cannot transfer its claim to a neighbor. Giving
that distinction a normative example would let an independent test author
derive the bytes without reading the implementation.

One accepted behavior still needs an explicit ordering decision. Put unpaid
A and B on rows 2 and 3 of an 80-column screen, set margins 2–3, then receive
CRLF on row 3. That one operation finalizes B and retires A. All three DLLs
emit B + N + A, followed by two empty flushes. Finalizing before retiring
the separate row matches the shipping order. The specification describes
both events independently, permitting an implementer to choose A + B + N.
These wording changes are review recommendations pending approval.

**Receive-path cost and verification**

At width 640, place U+FEFF in 125 pairs with a visible A after each pair.
Erase and redraw an unrelated J 16 times. Saved-position references rise
from 82,720 on `8FFFB83B` to 90,240 on both newer builds (P2).
`RecordedRow::column_end` starts a binary search on finding only one
equal-column neighbor. A bounded short-run diagnostic uses 37,600 references
for this case. The intended singleton improvement holds at 85,200 → 22,560.
All public and instrumented builds agree on the bytes for all 44 distributions.
These figures count references, not elapsed time. No additional breach of a
documented coding standard was identified in the reviewed change.

The candidate passes the two delivered matrices (30,396 and 35,136 paths)
and the earlier 96,833 paths, the 24 acceptance and 171 quota paths, Rust
Debug and Release (701 each), Core (107), and the App UTF-8 baseline.
The manifest matches 14 inputs and three bundled DLLs. The prior plain
width-trip check passes all 10,752 paths. The separate temporary-edit
check still fails in 234 of 3,920, and the two-temporary-input check in
756 of 6,720. These counts describe their respective matrices.
Keep #271 open. Review evidence is in `artifacts/review183-history`,
`artifacts/review183-cell`, `artifacts/review183-root` and
`artifacts/review183-stand`.

#### Review 183 implementation follow-up — Preserve receipts and gap ownership

The follow-up separates the decisions identified by the review. An ordinary
empty row without a recorded boundary can leave at the first split without
committing the surviving revision. Finalizing an upper fragment does not
reopen a separately finalized middle fragment's body or ending. An uncovered
half of a replaced wide glyph retains its original tab-slot membership until
a later write or erase consumes it.

Erasing the final live tab fragment still accounts for its consumed original
slots. Padding required by a surviving mark or an independently received
following glyph remains distinct from those slots. An ASCII replacement
inside the original tab no longer acquires the projection belonging to the
tab's original endpoint. The compatibility checks include the opposite case:
erasing an actual projected endpoint still preserves its required gap.

After reflow, a positioned prefix and an unpositioned suffix can share one
physical row. Undo releases the suffix's temporary interval without releasing
the preceding columns owned by the prefix. The interval must be represented
inside that display row before it can be resolved there. This also retains
the existing narrower-width cases where a stored interval extends beyond the
current row.

The public-ABI checks in `artifacts/r189` use independent expected receipts:

| Matrix | Paths | Distinctions |
| --- | ---: | --- |
| `history.py` | 1,152 | Upper/lower edits; SU/DL and SD/IL; undo versus retained edits; paid middle fragments; width excursions; each CRLF target |
| `cell.py` | 585 | Last slot, exposed wide half and descending ASCII erase; intermediate submission; width excursions; erase orders |
| `cell-cross.py` | 4,536 | Two, one and zero remaining original slots; ASCII, combining and supplementary glyphs; shifted wide overlaps; submissions between operations |
| `root.py` | 3,840 | Positioned `X` versus unpositioned `Y`; widths on both sides of `K`; one or several width excursions; submitted/unsubmitted temporary input; undo versus retained input |

All 10,113 paths match the expected bytes at every preparation, edit, resize,
submission and ending operation, followed by repeated empty flushes. The
baseline failed 256 of the history paths, 375 of the first cell matrix and
360 of the root paths. Five permanent Rust tests cover receipt ownership,
the three tab cases, within-row gap ownership and simultaneous LF/retirement
ordering. Existing broad tests caught the projected-endpoint and surviving
mark/glyph controls during the change; those expectations were preserved.

The format-run lookup now visits short runs directly and uses binary search
only after detecting at least five equal-column items. Across 44 distributions
the instrumented and public DLL receipts agree, with no increase over the
reviewed candidate's lookup count. At width 640, pairs at 125 locations fall
from 90,240 to 37,600 references. The singleton control stays at 22,560;
256 marks at one location stay at 8,400. These are item visits, not timings.

Q57 now names the logical output line at edit time and links to the formal
split table. The English and Japanese specification also make gap ownership
explicit with positioned `X` and unpositioned `Y`, and specify `B\r\nA` when
one LF both finalizes `B` and retires independent `A`. No Issue state was
changed; #271 remains open pending independent review.

The final Windows x64 Release DLL is `ABB61FB5`
(`ABB61FB5E013E341B716D7A72CB4C42D88D7884DCC5DC0B9777019A2B5AEB3FD`),
under `artifacts/terminal-followups-271/native-review183-final`. The existing
162,365 public-ABI paths and the new 10,113 paths pass. Rust Debug and Release
each pass 706 tests; Core passes 107, and App passes
`--native-utf8-baseline` in the normal Windows user environment. The original
24 acceptance paths and 171 quota paths pass. All 14 build inputs and the
three bundled DLL copies match the manifest. The three managed Release builds
report zero warnings and errors. Logs and exact receipts are in
`artifacts/r189`, including `matrices-packaged.log`,
`prior-matrices-packaged.log`, `packaged-*.log`, `perf-packaged.log`,
`debug-final.log`, `release-final.log`, `managed-final-build.log`,
`core-release.log` and `app-release.log`.

#### Review 184 — Which bytes and columns belong to the surviving item

This review compares the Windows x64 public ABI of `ABB61FB5` to
`14A104AB`. N is CRLF, SP is one ASCII space, M is U+FEFF and 0 is
zero bytes. P is Q + 39 SP + T in the tab fixture. In the history
examples, the independent row P contains just that letter. Each finalization
target starts from its own copy of the prepared state. Coordinates are
one-based. The new Q57 wording and the ordering of a received line
ending and a separate retirement agree with the accepted examples.

**Recording findings**

| Priority and affected version | What the user does | Expected and observed |
| --- | --- | --- |
| P1, both | At width 4, finalize independent P on row 5 and AAAAB starting at row 6. Change the first A to z. Scroll margins 5–6 up once, then restore z to A at row 5. | Direct flush should emit 0 and emits AAAAB. Upper CRLF gives AAAA + N → B instead of N → 0. Lower CRLF gives B + N → AAAA instead of 0 → 0. If P was unpaid, SU correctly emits P and the same duplicate follows. DL explicitly discards unpaid P and also duplicates AAAAB. Omitting P passes on the candidate. |
| P1, both | At width 4 finalize AAAABBBBC starting at row 6. Change the first A to z. Scroll margins 7–16 down and 3–8 up, once each. Fully replace the separated C on row 9 with v and submit v + N. Restore z to A on row 5. | Direct flush should emit 0. The candidate emits BBBB and the predecessor emits AAAABBBB. Middle CRLF gives BBBB + N → 0 instead of N → 0. The v receipt contained no inherited cell. If one original C survives in the submitted vC, the remaining inherited body AAAABBBB is correctly due. Splitting twice by moving the lower part is a passing control. |
| P1, both | Leave just two original tab slots, 42 and 43, either by setting a custom stop or by erasing 44–48 in the seven-slot fixture. Flush P + 2 SP + Y and the independent body. Write J at 42 and an explicit SP at 43. Erase only J with one ECH. | U = P + SP + Y. Direct flush gives 0, target CRLF gives N → 0 and independent CRLF gives N → 0. Leaving slot 43 untouched gives U correctly. A seven-slot fixture with three wide glyphs and a final explicit space also loses the body. In a related seven-slot case with a wide glyph at 47 and J at 46, erasing 42–46 in ascending order retains an extra space before the wide glyph. |
| P2, both | In the seven-slot fixture replace columns 45 and 48 with K and J. Erase 46–48. | The revised body is P + 3 SP + KY. A single ECH and descending unit erases give that body. Ascending unit erases put 33 additional spaces between K and Y. Removing K from the preparation or consuming only 47–48 passes. |
| P2, introduced in ABB61FB5 | Flush Q + 66 SP + K + 12 SP + X. K and explicitly positioned X occupy logical columns 68 and 81. Widen from 40 to 67, put a temporary tilde immediately before X at row 2 column 13, erase just the tilde with ECH, then restore width 80. | Direct flush should give 0 and replays Q + 66 SP + KX. When the tilde was submitted first, the restored body is due with all twelve spaces. The candidate again removes all twelve. The predecessor passes both arms. Width 68 and a resize without the tilde pass. A second witness with a wide glyph overwritten on its right half by a space also loses the original gap. |
| P2, both | Flush Q + 66 SP + K + M + Y, insert a temporary tilde at row 3 column 12 at width 40, widen to 67, erase it at row 2 column 25 and return to width 80. | Direct flush should be 0 and replays the body with twelve spaces between K and M. A tab following Y gives the same unwanted twelve spaces while retaining its own seven. The ordinary KY control passes at 67. At intermediate width 41 even plain KY replays with twelve extra spaces. |

**Expected decisions for the next CRLF and flush**

U is the due body serialized from surviving items. The ending and body
are tracked separately. An independent CRLF below is on a fresh empty
row. Every further flush after the two indicated operations is empty.

| State before the next call | Direct flush | Named CRLF → flush | Independent CRLF → flush |
| --- | --- | --- | --- |
| Pre-split edit fully undone, no inherited bytes submitted, separate P already retired or explicitly deleted | 0 | New upper end N → 0. Original lower end 0 → 0 | N → 0 |
| The separately submitted lower body was wholly replaced by v and the original edit was undone | 0 | New upper or middle end N → 0. Paid lower end 0 → 0 | N → 0 |
| The submitted lower body vC contained one inherited C, then the upper edit was undone | AAAABBBB | Upper AAAA + N → BBBB. Middle BBBB + N → AAAA. Paid lower end 0 → AAAABBBB | N → AAAABBBB |
| Original tab slots consumed, an explicit SP or replacement glyph survives, target end available | U | U + N → 0 | N → U |
| An unpaid temporary write is undone, restoring the already-submitted body and its original positions, end available | 0 | N → 0 | N → 0 |
| The temporary body was submitted first, then undone, target end available | Restored U | U + N → 0 | N → U |

SU submits an unrelated unpaid P exactly when P leaves all retention.
It emits 0 for an already submitted P. Explicit DL can discard unpaid P.
None of those events submits a byte belonging to the surviving split
revision. For tab erasure, each surviving original slot and each explicit
space contributes once. When all original slots have been overwritten,
their replacement cells still have an origin. Counted, ascending and
descending erases of the same set must retain the same glyphs and slots.

**Root causes**

- The first split tests whether the displaced rows were empty
  (`model.rs:6740`, `model.rs:6759`). With independent P present it
  reopens the surviving fragments and loses the information needed to
  cancel their edit. In the three-part case the candidate correctly
  recognizes a complete replacement, then reopens the untouched middle
  body (`model.rs:8306`). Tracing the next flush shows only that middle
  body still marked due. The relevant question at submission is whether
  the submitted bytes include a surviving cell from the inherited revision.
- Erasure looks for original slots by iterating live tab spans
  (`model.rs:10424`). Covering every slot removes that index entry
  before the erase even though replacement cells still identify their
  origin. Reading those cell origins in an isolated diagnostic restores
  U. A different branch recognizes the glyph at the original endpoint
  as a clipped tab (`model.rs:10217`) and exposes the display suffix as
  text on the last ascending erase. Suppressing that decision in the
  diagnostic removes the 33 extra spaces.
- The new within-row restoration at `model.rs:9628` can remove a gap
  still required by X. Disabling just that branch restores the correct
  bytes in the before-X witness. In the opposite direction, the presence
  of any tab or format mark on the row prevents restoration
  (`model.rs:9631`). Relaxing each exclusion individually restores the
  corresponding tab or mark witness. At width 41 the temporary item is
  on row 3 while K and Y remain on row 2. With the temporary edit unpaid
  the next flush incorrectly emits 81 bytes. If it was submitted before
  erasure, the restored 69-byte body is correct. The positioned X control
  passes in both cases. The required unit of ownership is the individual
  interval and the surviving item that requires it.

Existing matrices heavily exercise widths, erase orders and submission
targets, but those coordinates can select the same internal transition.
For example, the delivered geometry matrix places its temporary input at
logical column 92, beyond X. The failing ASCII edit writes at column 80,
immediately before X. A useful independent check first specifies whose
bytes were submitted, whose gap remains, and whether a tab has zero live
spans with surviving replacements. Then it varies physical layout while
holding those facts fixed and compares each receipt, including empty ones.

**Specification review**

1. The gap rule in the binding English and Japanese specifications says
   that a character explicitly written at a logical column retains the
   spaces needed to reach it. The accepted K-at-48 tab example uses
   explicit cursor addressing too. After six earlier slots are erased, K
   follows T at serialized column 42. In the binding X example a character
   at column 81 retains twelve spaces. Specify the precedence. A glyph that
   replaces an original tab slot inherits that slot's position in the
   surviving tab content. An independently positioned glyph outside the
   slot retains its own required gap. Record a received space once under
   either rule. The two-slot J/SP counterexample makes the distinction
   observable without wide characters.
2. The formal split rule says that submitting bytes “of that revision”
   commits it. The accepted draft at line 509 supplies the decisive
   distinction: a complete post-split replacement v can be submitted
   without committing the inherited revision, whereas vC with one
   surviving inherited C commits it. Promote that pair to the binding
   specification and identify the receipt by its contributing spans.
   A CRLF or a byte from an independent row cannot commit the inherited
   body simply because the same operation also moved it.

These are proposed wording changes. The accepted ordering B + N + A for
simultaneous finalization and independent retirement remains consistent
with both examples.

**Verification and cost**

The candidate passes the delivered 10,113 ABI paths and the earlier 162,365
paths, the original 24 acceptance paths and 171 quota paths. In the
previous independent geometry checks, the 10,752 pure width trips pass.
Temporary-input restore still fails in 166 of 3,920 one-input paths and
588 of 6,720 two-input paths, previously 234 and 756 respectively. A new
4,032-path placement matrix finds ten paths that passed on the predecessor.
These counts are per matrix. Fourteen source inputs and all three packaged
DLLs match the candidate manifest. Rust Debug and Release pass 706 tests
each and Core passes 107. The App UTF-8 baseline timed out in its receive
wait during parallel verification and passed when rerun on its own in the
normal Windows user environment. No new violation of a documented coding
standard was found in the reviewed change.

The previous paired-format lookup improvement holds. A separate P2 cost
arises at `model.rs:10417`. When a following mark already determines
that columns are retained, the code still scans for a following glyph to
reach that same decision. In sixteen redraw/erase cycles this redundant
search visits 512 cells at width 80, 4,992 at width 640 and 7,872 at
width 1,000. Short-circuiting the search when the mark already determines
the result reduces all three counts to zero. Matched controls without
the mark retain their original counts. All twenty public and diagnostic
receipt sequences agree. The previous paired-mark lookup case improves
from 90,240 to 37,600 references. A separate 400-case short-run check
found a small increase for four marks at width 48 (3,680 to 3,760).
These are item visits, not elapsed times.

The independent ABI witnesses and diagnostic variants are in
`artifacts/review184-history`, `artifacts/review184-cell`,
`artifacts/review184-root` and `artifacts/review184-stand`. Keep #271 open.

## Review 184 implementation follow-up — receipt ownership and surviving positions

The follow-up uses `ABB61FB5` as its public baseline. Issue #271 remains open.
The fixes preserve facts from the edit rather than inferring submission from
whether a displaced display row is blank:

- An unrelated retired logical body does not commit a surviving split edit.
  The displaced body's own receipt remains independent, including SU versus DL
  and a previously submitted versus unsubmitted displaced row.
- Finalizing a completely replaced non-owner fragment preserves the original
  comparisons on its siblings. A fragment which still owns an edit keeps the
  existing resolution path. The `vv`/`vC` pair distinguishes complete replacement
  from submission of a surviving original item.
- Replacement cells retain consumed tab-slot membership even after no live tab
  span remains. A narrow glyph which originally anchored the tab head retains
  that provenance separately; consuming a later replacement must not consume
  this projection anchor. A surviving replacement before an erased endpoint
  defines the suffix instead of inheriting the endpoint's former display gap.
- Required gaps are checked against independently positioned surviving graphics
  and marks inside the interval. Tab replacements follow the remaining tab
  sequence. A temporary input may promote a reflowed gap while present, but
  removing it releases only the interval it required. Marks and tabs outside
  that interval are not blanket reasons to retain it.
- A newly promoted interior gap invalidates its prior submission comparison.
  This also covers writing after reflow: keeping the input must submit the
  changed body, while undoing it before submission must remain silent.
- Once a surviving mark determines the erased tab's projection, the redundant
  search for a following visible item is skipped.

The English specification and Japanese mirror now explicitly state the tab-slot
priority over a generic positioned-character rule and the `vv`/`vC` receipt
ownership example. These clarify the existing accepted outcomes.

New ABI checks use explicit expected bytes for preparation, every edit/resize,
optional intermediate submission, finalization, and repeated flushes. The new
history matrix has 12,928 paths; the tab matrix has 1,134; the gap matrix has
2,384. They pair undo with a surviving real change and cross the gap boundary
on both sides of the positioned glyph. Resized display coordinates are checked
before targeting the temporary glyph; expected Text bytes are not taken from
the candidate DLL. Eight permanent Rust tests retain representative cases.
The older continuation matrix also caught a two-column regression when the
last covered tab slots were erased in ascending order before a positioned
`Y/M/J` continuation. Slot consumption now preserves that continuation's
independent address, and a permanent test covers all three erase orders with
and without an intervening width round trip.
A second legacy check distinguishes a tab before the projected interval from
a tab following an unpositioned suffix: erasing the endpoint repeatedly must
retain the former projection. Both paid and unpaid forms are permanent tests.

Final candidate: `70AC17FC`
(`70AC17FCEA33F1C6431D42EDE2D56A111684699AC9EC88B9C28C026B5FAA6343`).
The final DLL, all 14 manifest inputs, and the three bundled copies match.
The native and managed Release builds completed without warnings or errors.

- Public ABI: 172,478 existing paths and 16,446 new paths passed, for 188,924
  total. The original 24 acceptance paths and 171 quota paths also passed.
- Rust: Debug and Release each passed all 714 tests. Core passed 107 tests;
  App passed `--native-utf8-baseline` with the final bundled DLL.
- Performance: all 64 configurations passed with matching public and diagnostic
  output. With a surviving mark, 16 erases at width 1,000 reduced the redundant
  following-cell visits from 7,872 to zero. The unmarked control was unchanged.
  These are instrumented visit counts, not elapsed-time measurements.
- The new matrices check initial receipts, intermediate flushes and resizes,
  each erase order, final CRLF, and repeated flushes against expected bytes.
  Undo and retained-change cases are separate expectations.

The [machine-readable validation record](../../artifacts/r190/validation.json),
[new history receipts](../../artifacts/r190/final-r190-history.log),
[tab receipts](../../artifacts/r190/final-r190-cell.log),
[gap receipts](../../artifacts/r190/final-r190-root.log), and
[performance counts](../../artifacts/r190/perf-final.log) identify this final
candidate. Issue #271 remains open for review; passing these matrices does not
establish that all possible editing sequences are correct.

#### Review 185 — A resize after a retained edit and the ownership of submitted bytes

This independent review exercised the public ABI of the packaged Windows x64
DLL `70AC17FC` and its reviewed predecessor `ABB61FB5`. Each target CRLF,
independent CRLF and direct flush starts from a fresh copy of the same
preparation. N denotes CRLF, SP one received or serialized ASCII space,
M U+FEFF, and 0 an empty receipt. In the tab fixtures the common prefix P
is Q + 39 SP + T. In the history example PPPP is literal text.

**Recording findings**

| Priority and version | Reproduction | Expected and observed |
| --- | --- | --- |
| P1, introduced in 70AC17FC | In the 8-column fixture record Q + 4 SP + KY and the independent body. K is positioned, Y an unpositioned continuation. Widen from 4 to 10 and write a tilde at row 1 column 10, immediately after Y. Keep the tilde and resize to 8. | Before that last resize both DLLs flush U = Q + 4 SP + K + 2 SP + Y~. The predecessor still flushes U afterwards. The candidate emits only the tilde. If U was already submitted before resizing, the next flush should be 0. The candidate instead replays Q + 4 SP + KY~. The resize itself is silent. Widths 12 and 80 reproduce with three and twelve interior spaces respectively. |
| P1, both | At width 4, finalize PPPPAAAAB beginning at row 6. Scroll margins 3–6 up once, separating PPPP before any new edit. Change the first A to z. Scroll margins 5–7 up by two, removing the former sibling PPPP and a blank. Restore z to A. | No bytes of the surviving edit were submitted. Direct flush returns AAAAB instead of 0. Upper CRLF returns AAAA + N → B instead of N → 0. Lower CRLF returns B + N → AAAA instead of 0 → 0. Removing the two rows by DL also reproduces. The independently created P from Review 184 now passes. |
| P1, both | At width 4, finalize AAAABBBBCC. Edit the first A to z and split into three parts. Completely replace the lower CC with vv. Retire it with SU, then restore z to A. In a separate run change the first C to x before splitting, fully replace xC with vv after the split, and submit the replacement with CRLF. | Retirement correctly emits vv and CRLF correctly emits vv + N, respectively. In both runs the candidate later flushes the untouched BBBB instead of 0. Submitting vC with one inherited C correctly leaves AAAABBBB due. Plain CRLF on a completely replaced part that had no earlier local edit now passes. |
| P1, omission on the candidate, incorrect spacing on both | In the seven-slot fixture write CDEFG starting at 44, erase slot 43 and flush P + SP + CDEFGY and the independent body. Write AB at 42, then erase 42–43 together. | The remaining body is P + CDEFGY. The candidate gives 0 at flush and only N at target CRLF. The predecessor emits P + 2 SP + CDEFGY. Replacing only A before the same erase passes on the candidate. If AB was submitted before erasure, the candidate instead retains one extra space. |
| P2, both | Place M at 43 in the seven-slot fixture, write ABCDEFG at 42 and erase 42–43. Separately, use two adjacent tabs, write 界 at 42, then erase only the first tab's columns 42–48. | In the first case the candidate gives P + CDEFGY for counted and descending erases, but P + SP + CDEFGY for ascending erases. The predecessor adds two spaces for all three. In the two-tab case the eight slots of the untouched second tab survive. Both DLLs give eight spaces for counted and ascending erases and ten for descending erases. Removing M or omitting the wide replacement, respectively, makes the candidate controls pass. |
| P2, both | Start with Q + 7 SP + K + M + Y already submitted, with M following K. Add an unpaid temporary tilde at row 3 column 4 at width 6, widen to 8, erase it at row 2 column 8 and return to 12. | Direct flush should give 0 and emits Q + 7 SP + K + M + 3 SP + Y. With the temporary body submitted, the restored body must also have zero spaces between M and Y. The repaired examples with a mark beside Y do not cover a mark on the other edge of the interval. |
| P2, both | Start with Q + 4 SP + K + 2 SP + X already submitted. At width 5 write and erase a tilde at row 1 column 5 immediately before K, then return to width 8. Alternatively write just before X at width 9, return to 8, then erase the tilde. | In the first run the candidate replays QK + 2 SP + X, losing the four spaces before K. In the second it replays Q + 4 SP + KX, losing the two spaces before X. Both should emit 0. The Review 184 witness with a wide glyph overwritten on its right half by an explicit space also remains: the paid Q + 4 SP + K + 2 SP + Y + 2 SP is replayed without its two spaces between K and Y. |

**Expected decisions at the public ABI**

A body can be owed either as a whole updated revision or as a suffix when
the submitted prefix of the current revision still applies. For the kept
tilde above, inserting two spaces before the previously recorded Y changes
that prefix. U therefore denotes the entire revised body. Each arrow
separates the named call from the following flush. Another flush is empty
in every case.

| State at the next call | Direct flush | Target CRLF → flush | CRLF on an independent fresh blank → flush |
| --- | --- | --- | --- |
| A real edit survives lossless reflow and its changed body U is unpaid | U | U + N → 0 | N → U |
| The same U was submitted before reflow and its ending is available | 0 | N → 0 | N → 0 |
| An unpaid edit is fully undone after a first split. A discarded row was independent when the edit occurred, even when it once shared the same wrapped line | 0 | Newly split upper end N → 0. Original recorded lower end 0 → 0 | N → 0 |
| Only the replacement vv was submitted or retired, then the earlier edit was undone | 0 | Each retained new upper or middle end N → 0. The lower end, if independently finalized and still retained, 0 → 0 | N → 0 |
| The separate submission included inherited C in vC, then the upper edit was undone | AAAABBBB | Upper AAAA + N → BBBB. Middle BBBB + N → AAAA. A retained finalized lower end 0 → AAAABBBB | N → AAAABBBB |
| Erasure changes the surviving tab body U, target ending available | U | U + N → 0 | N → U |
| Temporary input is undone and its original gap, marks and explicit spaces are restored, ending available | 0 if the temporary edit was unpaid. Restored U if it was submitted | N → 0 if unpaid. U + N → 0 if submitted | N → 0 if unpaid. N → U if submitted |

**Root causes and specification**

- A line's original identifier outlives a split. At `model.rs:6796` comparing
  identifiers cannot tell whether two fragments were independent *when the
  new edit occurred*. The trace shows equal IDs, a discarded comparison,
  and replay of the reverted edit. For the vv cases the code correctly
  identifies complete replacement. The submission path then reopens the
  middle body at `model.rs:8348` depending on the presence of an ending
  or an earlier edit on the submitting part (`model.rs:8111`). The bytes
  actually submitted determine whether an inherited revision has been paid.
- The added write branch at `model.rs:3108` also selects interior omitted
  intervals. Writing the surviving tilde makes its position relevant, then
  reflow can drop that interval. Restricting only that branch to its former
  domain restores both receipts of the kept-tilde case. Preventing gap
  reduction during reflow fixes that example too but breaks the no-write
  control. In the separate M case a mark exactly at the start of the
  interval blocks releasing the entire suffix. Relaxing that one mark check
  restores the expected bytes for both submission paths. These interventions
  establish the cause of the witnesses; neither is a general production fix.
- The tab example with AB shows a consumed slot losing its original
  membership when B is written back at 43. Erasure subsequently counts A
  but not B. Supplying the missing classification for B alone in a diagnostic
  changes the empty flush to P + CDEFGY. In the erase-order examples the original-slot fallback at
  `model.rs:10539` depends on the last mark of the row and on whether
  *any* live tab remains. Removing the mark exclusion in an isolated build
  fixes the ascending case. Enabling original-slot accounting alongside
  the other live tab fixes the descending case. An erase needs to consume
  each touched original slot once and retain every unrelated slot; the
  membership of a different tab is independent.
- The binding vv/vC and K/X examples now agree in English and Japanese.
  Extend the receipt rule to explicitly cover LF, a body-only flush and
  retirement. A complete replacement contributes no inherited body cells
  through any of those paths, even if the replaced part held an earlier
  edit. A removed sibling's original ID cannot change that answer.
- Specifying the final column alone does not locate the spaces in the
  serialized body. In the kept-tilde example both K + 2 SP + Y~ and
  KY + 2 SP + ~ put the tilde at the same column. The accepted live-input
  examples use the former. State where each required interval falls in
  logical order while its owner survives, then separately state what undo
  removes. This preserves the accepted bytes through resize and makes
  the reference calculation independent of the renderer.
- A second ambiguity concerns “fully undone.” At Y's displayed column 81,
  explicitly retyping the identical Y produces 0 on both DLLs. Writing X
  and then Y there, without submitting X, produces the restored spelling
  with twelve new spaces. If retaining the observed policy, specify that
  acquiring a new explicit position is a content change for this purpose,
  and that full restoration includes the item's position ownership. The
  screen alone cannot distinguish the two examples.

**Receive-path cost and verification**

Two new measured costs merit P2. Erasing and redrawing a 1,000-column ASCII
row sixteen times adds 32,000 original-tab membership checks across the two
models despite the absence of any tab. A half-row ECH performs 16,000.
With multiple positioned items, repeatedly erasing a single cell triggers
10,688 range visits in `has_positioned_graphic` on the measured large
fixture instead of six visits in the predecessor's two corresponding
searches. The separately counted directed checks bring the candidate's
total to 10,720. The selected control runs return identical bytes. These
figures are visit counts. Interleaved Release timings did not show a
consistent slowdown across workloads. The previous redundant mark-case
search remains fixed.

The packaged DLL and all three output copies match SHA-256
`70AC17FCEA33F1C6431D42EDE2D56A111684699AC9EC88B9C28C026B5FAA6343`.
All 14 inputs match. The 172,478 prior ABI paths and 16,446 added paths
pass, as do the 24 acceptance and 171 quota paths, Rust Debug and Release
(714 each), Core (107), and the App UTF-8 baseline. No additional breach
of a documented coding standard was identified.

The earlier two-temporary-input oracle improved from 588 mismatches to
zero in 6,720 paths, the one-input oracle from 166 to 30 in 3,920, and
all 10,752 plain width trips pass. The 4,032 placement paths that included
ten newly failing cases in the preceding review now have 106 mismatches,
all also present on the predecessor. Varying whether the input *survives*
the next resize exposed the new kept-tilde regression. Path counts describe
their respective oracles and do not measure the number of distinct defects.

See `artifacts/review185-root/features.log`, `tiny.log` and `trace.log`,
`artifacts/review185-history`, `artifacts/review185-cell` and
`artifacts/review185-stand`. Keep #271 open.

## Evidence and remaining technical work

Microsoft's VT reference distinguishes cursor positioning, scroll operations,
and text modification. Positioning does not itself scroll; reverse index may
scroll at a margin. Insert/delete-line operations are constrained by margins
and can discard content. These display effects do not prescribe Text logging;
Q149-Q151 are accepted TabTty product policies.

- [Microsoft VT cursor, scroll, and text-editing semantics](https://learn.microsoft.com/en-us/windows/console/console-virtual-terminal-sequences)

Tera Term 5.7.1's ordinary text logging is incremental character logging with
filtering, not this edited-screen snapshot model. Its initial screen-buffer dump
is a separate option. Therefore it cannot directly resolve TabTty's accepted
Text finalization policies. This finding comes from static source/manual review,
not a runtime comparison.

- [Tera Term 5.7.1 logging options](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/doc/en/html/menu/file-log.html)
- [Tera Term 5.7.1 parsed-character logging](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/vtterm.c)
- [Tera Term 5.7.1 log serialization](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/filesys_log.cpp)

Do not assume identical ED3 semantics across reference terminals: Tera Term's
enabled ED3 path invokes ClearBuffer, affecting the entire retained buffer and
cursor/margins, while Microsoft's saved-line erase retains the active page.
Also distinguish LF from control operations such as IND/NEL/VT/FF that can
perform line movement. Their supported display behavior and Text boundary
mapping must be specified explicitly; no implicit LF equivalence is accepted
by this round. Microsoft documentation and implementation also differ in the
wording of SU/SD's affected range; the exact control matrix needs source review.

- [Tera Term 5.7.1 buffer operations](https://github.com/TeraTermProject/teraterm/blob/v5.7.1/teraterm/teraterm/buffer.c)
- [Microsoft terminal control implementation](https://github.com/microsoft/terminal/blob/main/src/terminal/adapter/adaptDispatch.cpp)
- [Tera Term control-function reference](https://teratermproject.github.io/manual/5/en/about/ctrlseq.html)

Complete the supported-control matrix, logical-line identities after nonlinear
edits, already-recorded prefixes, moved/split/merged content, per-source boundary
provenance, interval exclusions, and bounded snapshot ownership. Define later
acceptance examples for these operations across CRLF chunks, reflow, quota
retirement, pause/resume, EOF, and write failure. Q149-Q151 examples express
accepted expected results. None are tests
that have been run. Implementation readiness has not
yet been reached.


## Review 185 implementation follow-up (2026-12-10)

The independent fixes and expanded acceptance checks are recorded in
[Text recording: Review 185 implementation follow-up](text-recording-review185-followup.md).
Candidate `0E811F84` passes the existing 188,924 and added 32,952 ABI paths,
Rust Debug/Release 720 tests each, Core 107 tests and the App UTF-8 baseline.
The `Y -> X -> Y` position-ownership choice remains deferred for discussion
with the user; this follow-up does not select or change that policy. Keep #271 open.
