# Terminal display-result log

The 2026-12-10 recording contract was clarified on 2026-12-11. Normal-screen
retirement and threshold capture select content by its actual location.
The alternate screen uses whole-screen snapshots.

[Japanese translation](terminal-log-format-ja-jp.md).
This is a specification change only; implementation and prototyping are not
authorized by this document.

## Purpose and precedence

Terminal is an append-only plain-text record of display results, including
enabled local echo. On the normal screen it records surviving, not-yet-written
content and approximates the final display **within each unwritten portion**.
On the alternate screen it records a complete final snapshot at exit or stop,
not intermediate updates. It is not a screen-replay format. Already-written
bytes never change; later normal-screen fragments need not reproduce the
current whole screen.

Raw remains original received terminal-payload bytes. [Text](text-log-format.md)
remains the receive-only stream with readable control markers. Neither includes
local echo. Terminal uses display editing rather than Text's operation markers;
colors and formatting are not serialized.

This contract supersedes the earlier Terminal VT-operation stream and the
intermediate proposals to compare recorded whole-line revisions, recognize
complete undo, or submit only the LF target line. Historical edited-row Text
tests are not automatically Terminal requirements. Profile/file ownership,
resource bounds and failure handling in [session and recording](session-and-recording.md)
remain in force. This does not close Issue #271 or establish current DLL conformance.

## Written and unwritten normal-screen content

Track written state with the cell's **content**, not with a fixed screen
coordinate. This is a behavioral requirement, not a prescribed data structure.
An output is written for this purpose once accepted into the ordered recording
output; asynchronous file durability remains the writer's responsibility.
Do not call failed or discarded output successfully recorded.

| Operation | Required effect |
| --- | --- |
| Write a character, including enabled local echo | The written content becomes unwritten, even when its spelling equals the previous character |
| Overwrite unwritten content | Only the surviving replacement is eligible for the next capture |
| Erase unwritten content | The erased content disappears without being logged |
| Erase written content | Saved bytes remain; erasure does not restate the surviving whole line or emit a deletion marker |
| Move, split or reflow surviving content | Its written state travels with it; movement alone does not create unwritten content |
| Capture unwritten content | Emit the surviving unwritten content in order, then mark that content written |
| Cursor movement or formatting change alone | Do not mark unchanged content unwritten |

There is no old-string comparison or special complete-undo suppression. After
saved `KY`, writing `X` and then `Y` over the last cell makes the new `Y`
unwritten. Before any capture of `KY`, the same edits leave unwritten `KY`.

Keep full-width characters, combining sequences, zero-width marks and tab
spans associated with their content. Do not serialize a wide character twice
because it occupies two cells, split a stored character spelling, or lose a
mark because it has no display width. Use the terminal's retained display
content; this is not a second lossless receive stream.

## Normal-screen capture boundaries and scope

Use **the window showing the latest position** as the reference. Its width
and height are those of the [shared session grid](broadcast-and-split-views.md#shared-grid-and-independent-views), sized as if the terminal tab had no inner dividers.
At that width, order all retained physical normal-screen rows from oldest to
newest, including scrollback and the normal screen. Take the last grid-height
rows, counting blank rows. If fewer remain, take them all. A pane browsing older history, a
hidden tab or an obscured window uses the same reference. The cursor and the
last pending item do not move its bottom edge.
Use this same bottom-aligned window both to decide whether to write everything
and to identify the surviving inside portions deferred by a selective capture.

For each capture, select its scope, emit pending content top to bottom and
in content order within each row, and mark only the accepted content written.

| Boundary | Scope and output |
| --- | --- |
| Received or enabled-local-echo LF | Drain all unwritten history and active-screen content, then append the applicable LF or CRLF, even if the body is empty |
| Unwritten content retires from the retained model | Before removal, include the retiring portions in the location test. If all pending content is inside the reference window, drain it all. Otherwise emit the retiring content and the other pending portions outside the window, leaving surviving portions inside it pending |
| Only written content retires | No retirement capture |
| Orderly pause, stop or interval end | Drain all eligible history and active-screen content once, without adding a trailing newline |
| Enter the alternate screen while recording | Drain all unwritten normal history and active-screen content before the switch |
| Unwritten cell count exceeds the configured threshold | After the triggering update, before capture, drain all pending content if it is all inside the reference window. Otherwise emit only the pending portions outside. Add no trailing newline |

The shared test is whether **every eligible unwritten portion actually lies
inside this window**. Any unwritten portion outside, even a zero-width mark,
selects the narrower scope. Written or unused portions outside the window
have no effect. Test the physical location of each portion. A storage tag, the
configured retained-row limit or the number of cells the window could hold
cannot decide it.

Freeze the reference layout immediately before a qualifying retirement,
including the content about to disappear. A fragment above that window counts
as outside even when it is the only retiring item. A row displaced directly
from within the window counts as inside. In the mixed case collect the outgoing
unwritten content and pending portions outside the reference, and keep the
surviving pending portions inside for later editing. A written-only retirement
alone triggers nothing. Movement into retained scrollback alone is not
retirement.

If a soft-wrapped line straddles the reference boundary, its fragment outside
can be captured while the surviving fragment inside stays pending. A later
capture joins that suffix without a soft-wrap newline.

Explicit erasure and deletion, including ED3, DL and truncation by IL, remove
the affected unwritten content without pre-saving it. Scrolling with SU, SD
or reverse index at a margin can instead displace content beyond retention,
triggering the retirement row of the table. The same resulting display can
therefore yield different output. If one LF also displaces content or satisfies
the threshold, include the outgoing and surviving unwritten portions once in
the LF capture's top-to-bottom order, followed by the one received newline.
If retirement and a qualifying threshold event coincide, determine each scope
once at its stated boundary before accepting their output. Drain the union in
content order. Collecting the same selection in one pass or in several ranges
yields the same bytes, including line separators, intact TABs and interior
spaces. If a margin wrap also selects the newly written character at the
threshold, insert it in content order. Keep a suffix that continued the
pre-retirement line joined after the inserted character. Keep the CRLF before
a suffix that was an independent line before retirement. Clearing unwritten history by this capture does not trigger a second
scope test for the same operation.

CR alone, cursor movement, an ordinary file flush or a resize with no
qualifying displacement/threshold condition does not collect display content.
An ordinary flush writes already-produced output. Repeat finalization/flush
without new input produces no duplicate. Receive EOF and later close must not
double-finalize an eligible tail; existing source/session ownership applies.
Recording admission or writer failure aborts unsubmitted recording state under
the [session lifecycle](session-and-recording.md); only orderly cutoff requests
the normal tail or alternate snapshot.

## Unwritten-cell threshold

Store the optional nonnegative integer `logging.terminalUnwrittenCellThreshold`
in the connection profile. Omission defaults to **10,240**; explicit **0**
disables the threshold trigger. A positive value enables it. The connection
captures the setting at startup and keeps it on recording resume. A profile
change takes effect at the next connection.

Count surviving unwritten occupied cells in **both retained history and the
active normal screen**. Rewriting an unwritten cell does not increase the
count; erasing it removes its contribution. A newly written or updated
grapheme occupies its display width once, including when its former spelling
was already written. Wide characters occupy two cells, and a TAB contributes
its occupied span. Extending an already-unwritten grapheme without changing
its width adds no cells. Standalone zero-width content remains eligible at
capture even though it contributes zero cells. Unused empty cells contribute zero.

Evaluate after a change to display content or its placement. Erasing only
unused cells leaves the body and its placement unchanged. For REP (CSI b),
evaluate after each repeated display write, just as for the same characters
received directly. The trigger is strictly **count > threshold**: the default
at 10,240 cells gives zero bytes.
Use the reference window after the triggering update and before any of its
pending content is marked written. If all pending portions are inside, capture
them all. If any portion is outside, emit only those outside. Mark the emitted
portions written.

After a mixed-location capture, the cells inside the reference window may
still exceed the threshold. They stay pending and editable. Writing the outside
portions does not
immediately trigger a second capture of the grid. An ordinary flush, an empty
receive or repaint adds no capture. On the next actual display update, compare
the resulting count again, even if it was already above the threshold. If it
is still above, choose the scope from the new locations. If it has fallen
to or below the threshold, leave the content pending until a qualifying event.
Preserve whole graphemes, intact TABs and independent-row separators. Threshold
capture adds no trailing newline or new recording part. Receive-chunk boundaries
and ordinary flushes do not affect it.

This is a normal-screen capture trigger. It is inactive during pause and
alternate-screen display. Existing memory and writer-admission limits still
apply independently.

## Alternate-screen snapshots

While recording on the alternate screen, **every cell is always considered
unwritten**. Apply received and enabled-local-echo display edits, but do not
capture on LF or another intermediate display update. A snapshot includes the
whole current alternate screen, not a difference from any earlier snapshot.
Use the text/space/tab and soft-wrap/independent-row rules below; "whole screen"
does not mean filling unused viewport cells with spaces or recording formatting.

When a narrower alternate screen retains the start of an intact TAB, retain its
original occupied range. Only the columns inside the current width are visible.
Widening the screen while the TAB is intact exposes that range again. An
overwrite inside the TAB breaks it at the current width. Only its remaining
visible cells become spaces. Any clipped portion is discarded at that point.
Ordinary characters clipped from the right edge, such as B in S33, return
only if written again.

When DCH shifts the visible fragment of a clipped TAB, its surviving cells
become spaces. A height-only resize preserves pending autowrap and the active
grapheme's combining target when the cursor and the target cell stay in place.
A width change also preserves the combining target if the whole base remains
and the cursor stays in the cell immediately after it. At the old right margin,
a cursor resting on the base loses that target when widening clears pending
autowrap. A subsequent isolated combining mark occupies the current cell.

Entering the alternate screen first drains normal-screen pending content, but
does not put the recording group into the user's Paused state. On exit, capture
the alternate screen **before** discarding/restoring it and resume normal-screen
incremental recording. Restoring the normal screen preserves its written state;
do not output its saved content again merely because it becomes visible.

If recording stops while the alternate screen is active, capture its current
whole screen once and stop. Exiting later while recording remains stopped
produces nothing. Ordinary flushes or repeated stop/finalization requests do
not produce a second snapshot: boundary processing is once-only even though
cells in an active recorded alternate screen remain unwritten.

On exit **while recording is stopped**, treat the departing alternate-screen
region as written/settled for future eligibility, without emitting it. Do not
carry it into a later resume. This is a disposition of excluded content, not
a claim that its paused changes reached the file. Reentering an alternate
screen while recording starts a new all-unwritten alternate-screen episode.

If recording resumes while the alternate screen is active, its entire current
screen is eligible again. The next exit or stop captures it all, including
display edits made while paused. This is an explicit exception to normal-screen
paused-input exclusion. Thus pause with A captures A; change A to B while
paused, resume, then exit captures B. If the screen did not change, the later
capture may repeat A. Do not capture immediately just because recording resumed.
Progress display `10% -> 50% -> done` before exit records only the final screen
containing `done`.

## Newlines, spacing and tabs

On the normal screen, CR edits the cursor. An immediately following LF retains CRLF; otherwise LF
retains LF. A read-chunk boundary does not break the pair, but intervening
input does. Do not serialize a standalone CR, including one pending at stop.
Do not normalize a mixed LF/CRLF stream. Each eligible LF is a new output
event; do not suppress it by comparing a previously recorded line ending.

Join soft-wrap continuations without an added separator. Separate independent
emitted rows with CRLF when their text would otherwise run together, including
across capture calls in the same file. Consecutive nonempty bodies from distinct
screens are independent: normal `A`, alternate `X`, then `B` on the restored
normal row yields `A\r\nX\r\nB`. An empty switch adds no separator by itself.
An existing LF already separates the bodies. No separator is appended merely
because capture ended. Independent pending `A` above `B`, with LF at `B`,
yields `A\r\nB\n`.

Skip written content rather than replacing it with padding. Saved `ABCDE`,
then `B -> X` and `D -> Y`, yields `XY` at the next capture, not `X Y` and
not `AXCYE`. If `C` is also overwritten with an explicit space, emit `X Y`.

Preserve surviving explicit spaces, including trailing spaces and locally
echoed spaces. Preserve interior layout gaps needed by unwritten content;
omit unused right-hand viewport padding and erased trailing cells. These
layout gaps do not reinsert placeholders for skipped written characters.
Deleting `B` from unwritten `ABC` and shifting `C` left yields `AC`; erasing
the `B` cell without shifting `C` yields `A C`. Do not confuse keyboard BS
with either operation: use the actual display edit applied by the terminal.

Preserve an intact TAB as TAB. If edits cut or overwrite its span, represent
the surviving content and required gaps as text/spaces. Never invent a TAB
from unrelated blanks. Track its written state consistently with its span;
do not emit it once per occupied cell. Pure reflow preserves these facts.
When any occupied cell of an intact unwritten TAB retires, emit the whole TAB
once and mark all its surviving cells written, including across soft wraps
and reflow. A later overwrite of a surviving cell is newly eligible.

## Local echo, intervals and files

Include actual enabled local-echo display updates, not arbitrary key presses.
Apply the same unwritten-content rules to remote and local writes, including
local echo's actual Enter/newline behavior. Raw/Text remain receive-only.

On the normal screen, evaluate eligibility when the display operation completes.
If UTF-8 `C3` arrives during pause and `A9` after resume, the resulting write
of `é` is eligible. Apply the same completion rule to display-edit controls.
Source interpretation and the live display continue while paused. Resume alone
does not import the paused screen. If `A` was captured at pause, `B` written
while paused and `C\r\n` appended after resume, the two intervals together
contain `AC\r\n`.

A recording-time update makes the **entire updated grapheme as retained by the
display** unwritten. Extending an already-written `e` with U+0301 therefore
emits `e\u0301` at the next applicable capture. If `あは` was written while
paused and only U+3099 is added to the final character after resume, LF emits
`は\u3099\n` (UTF-16 LE payload `6F 30 99 30 0A 00`). Only the updated
grapheme becomes eligible. Keep the retained scalars without normalization;
a continuation omitted after the 256-scalar display limit does not by itself
make an unchanged stored grapheme unwritten. On the alternate screen the
whole display remains eligible at the next recorded exit or stop after resume.

Use UTF-16 LE. Write BOM `FF FE` once on a new/empty file; a nonempty append
receives no additional BOM. The BOM is file preparation. A BOM failure
follows recording-start failure handling. Successful BOM output does not
complete the part's first payload write: failure of that first payload ends
the connection under the start-failure rule. After the first successful payload,
later writer failure stops the recording group and keeps the connection usable.
Apply the same classification when BOM and payload share one I/O write. A new
interval alone adds no separator. File naming, collisions, bounded writing and
the existing append policy remain in force.

## Exact-output acceptance examples

The cells below show decoded character sequences; `\t`, `\r`, `\n` are
literal TAB, CR and LF, `\uXXXX` denotes the indicated Unicode code point, and `0` means
no payload bytes. Encode the sequences as UTF-16 LE and account for the
one-time file BOM separately. Saved setup output is a prerequisite, not part
of the listed next output. Each row is an independent case. Unless specified
otherwise, use the normal grid with the threshold disabled. Non-LF retirement examples use displacement without a
received LF. All later ordinary reflushes without input add zero bytes.

| ID | Setup and operation | Next output | Following ordinary flush |
| --- | --- | --- | --- |
| T01 | Unwritten `KY`; change last cell to X then Y; receive CRLF | `KY\r\n` | `0` |
| T02 | Saved `KY`; change last cell to X then Y; receive CRLF | `Y\r\n` | `0` |
| T03 | Saved `ABC`; overwrite B with X; receive CRLF | `X\r\n` | `0` |
| T04 | Saved `ABC`; delete B and shift C left; receive CRLF | `\r\n` | `0` |
| T05 | Saved `ABC`; write B again at the B cell; receive CRLF | `B\r\n` | `0` |
| T06 | Saved `ABCDE`; overwrite B/D with X/Y; receive CRLF | `XY\r\n` | `0` |
| T07 | Saved `ABCDE`; overwrite B/C/D with X/SP/Y; receive CRLF | `X Y\r\n` | `0` |
| T08 | Receive progress text `結果:10\r結果:20\n` before any capture | `結果:20\n` | `0` |
| T09 | Saved `結果:10`; overwrite just 10 with 20; receive CRLF | `20\r\n` | `0` |
| T10 | Saved `結果:10`; erase and rewrite all of `結果:20`; receive CRLF | `結果:20\r\n` | `0` |
| T11 | Unwritten `ABC`; receive CR, then stop without LF | `ABC` | `0` |
| T12 | Unwritten `ABC`; receive CR then LF, possibly across chunks | `ABC\r\n` | `0` |
| T13 | Independent unwritten A above B; LF at B | `A\r\nB\n` | `0` |
| T14 | A is pending above the latest-position window. It retires while independent unwritten B stays inside | `A` | `0` |
| T15 | After T14, B also retires without edits | `\r\nB` | `0` |
| T16 | Prior output ends in LF. Only written A retires; independent B is unwritten. Ordinary flush | `0` | `0` |
| T17 | Then stop in T16 | `B` | `0` |
| T18 | Saved ABCDEF soft-wrapped at width 4; split/move without writing; CRLF at each fragment | `\r\n` then `\r\n` | `0` |
| T19 | Same setup, overwrite A with X before split; CRLF at each fragment | `X\r\n` then `\r\n` | `0` |
| T20 | Unwritten ABC; erase B without shifting C; receive CRLF | `A C\r\n` | `0` |
| T21 | Unwritten ABC; delete B and shift C left; receive CRLF | `AC\r\n` | `0` |
| T22 | Unwritten ABC; erase C; stop | `AB` | `0` |
| T23 | Unwritten ABC; overwrite C with SP; stop | `AB ` | `0` |
| T24 | Unwritten intact A, TAB, B; receive LF | `A\tB\n` | `0` |
| T25 | A col1, TAB to B col9; overwrite col4 with X before capture; LF | `A  X    B\n` | `0` |
| T26 | Unwritten ABCDEF wraps at width 4. The fragment ABCD lies above the window and retires. EF stays inside | `ABCD` | `0` |
| T27 | After T26, receive LF without intervening writes | `EF\n` | `0` |
| T28 | Pending alternate-screen X; exit alternate screen, then ordinary flush | `X` | `0` |
| T29 | Enabled local echo writes ABC and Enter emits CRLF | `ABC\r\n` | `0` |
| T30 | A at pause; B while paused; C plus CRLF after resume | `A` then `C\r\n` | `0` |
| T31 | Unwritten wide character plus combining sequence; resize only, then LF | `界e\u0301\n` | `0` |
| T32 | Pending normal-screen A; enter alternate screen | `A` | `0` |
| T33 | On alternate screen, write X, receive LF, then erase X | `0` | `0` |
| T34 | After T33 write done, then exit alternate screen | `done` | `0` |
| T35 | Alternate-screen A; stop recording, then exit while still stopped | `A` then `0` | `0` |
| T36 | Alternate A captured at pause; change it to B while paused, resume into a new empty file and exit | `B` | `0` |
| T37 | Alternate A captured at pause; resume into a new empty file without edits, then exit | `A` | `0` |
| T38 | Prior normal output ends in `A\n`; enter alternate, write X, exit, then stop on the restored normal screen | `0` → `X` → `0` | `0` |
| T39 | Alternate-screen A captured at pause; replace with B while paused; exit still paused, resume normal recording, then stop | `0` | `0` |
| T40 | Receive UTF-8 C3 while paused. Resume, receive A9, then LF | `0` → `0` → `0` → `é\n` | `0` |
| T41 | Capture `Ae` at pause. Resume on the same normal row, then receive U+0301 and LF separately | `Ae` → `0` → `0` → `e\u0301\n` | `0` |
| T42 | On the normal screen write `あは` while paused. Resume, extend は with U+3099, then LF | `0` → `0` → `0` → `は\u3099\n` | `0` |
| T43 | In one file, write normal A and switch to alternate. Write X, exit, append B on the restored normal row and stop | `A` → `\r\nX` → `\r\nB` | `0` |
| T44 | Only independent A and B are pending, both inside a two-row scrolling region in the latest-position window. DL at A deletes it. Stop | `0` → `B` | `0` |
| T45 | Same setup as T44. SU retires A directly from inside the window while B survives. Stop | `A\r\nB` → `0` | `0` |
| T46 | Repeat T45 with independent unwritten H outside the window. A retires directly from inside, B stays inside. Stop | `H\r\nA` → `\r\nB` | `0` |
| T47 | After T14 overwrite visible B with C, then LF | `\r\nC\n` | `0` |
| T48 | An LF at B in a two-row region also displaces independent unwritten A beyond retention. Stop | `A\r\nB\n` → `0` | `0` |
| T49 | After T14 erase visible B, then stop | `0` → `0` | `0` |
| T50 | 100 rows × 80 columns, retained-row limit 100, threshold 0. A full normal-screen scroll retires unwritten A directly while independent unwritten B stays on screen; stop | `A\r\nB` → `0` | `0` |
| T51 | 24 rows × 80 columns, retained-row limit 5,000, threshold 1,000. Only A above the window and nine Bs on an independent row inside it are pending. Retire A at the retention limit, then stop | `A` → `\r\nBBBBBBBBB` | `0` |
| T52 | 99 rows × 80 columns, retained-row limit 100, threshold 7,921. Unwritten A retires from the sole scrollback row, independent unwritten B stays on screen. Stop | `A` → `\r\nB` | `0` |
| T53 | T50 geometry, A is already written and the prior output ended in LF. Retire A while B is unwritten; stop | `0` → `B` | `0` |
| T54 | T51 geometry and pending content with threshold 0. Retire A; stop | `A` → `\r\nBBBBBBBBB` | `0` |
| T55 | Same dimensions, limit, threshold and ten pending cells as T51, but A and the nine Bs are all inside. Any content outside is already written and the previous output ends in LF. A margin scroll retires A directly, then stop. Repeat following the latest position and with the pane showing only older written rows | `A\r\nBBBBBBBBB` → `0` | `0` |
| T56 | Repeat T45 with one unwritten standalone U+FEFF (received after stream start) on an independent row above the window. Retire A, then stop | `\uFEFF\r\nA` → `\r\nB` | `0` |
| T57 | 99-row window, 100 retained rows. A is in the oldest row, B is in row 2 of the latest-position window; the 97 rows below B are blank. Retire A by scrolling one blank top row out of the window. Repeat at latest, with a pane scrolled to A, and with the tab hidden. Stop in each run | `A` → `\r\nB` | `0` |

Check every operation's output, not only a final empty flush. Pair erased and
retained edits, same-spelling writes and mere moves, whole and split erasures,
and resize before/during/after edits. Capture midway in separate cases and
derive the later expected payload from which content was actually written.
In T14, retiring A was already in history. In T45, A retires directly from
the grid and all pending content was on-screen. In T46 the same direct
retirement occurs with H pending in history, so B stays unwritten. Only the
locations at the trigger change the scope. At a
limit of 256 retained scalars per grapheme, an input of e followed by 256
combining accents before LF records the e and first 255 accents, then LF.
An ordinary flush before a capture returns no pending display body.

### Threshold acceptance cases

These supplement T01–T57. Unless stated otherwise, use an 80-column,
24-row active normal grid, a retained-row limit of 5,000 and no other
capture boundary. Threshold tests count unwritten cells across history and
the active grid. `A × N` denotes N ASCII A characters; a plus sign between
code spans denotes concatenation. Every subsequent ordinary reflush adds zero
payload bytes.

| ID | Setup and operation | Expected output or state |
| --- | --- | --- |
| S01 | Default threshold on an 80-column, 24-row grid with a 5,000-row limit. Write and move one soft-wrapped line of 10,240 As entirely into retained scrollback without LF. | `0`; 10,240 cells remain unwritten |
| S02 | Continue S01. Write B at column 1 of an independent active row | `A × 10,240`. At 10,241 pending cells, history is captured. B remains unwritten on the 1,920-cell grid |
| S03 | Threshold 3; write ABC, then overwrite B with X repeatedly | `0`; count stays 3 |
| S04 | Threshold 3; write ABC, erase C, then write D into the cleared cell | `0`; count changes 3 to 2 to 3 |
| S05 | Threshold 3; write AB followed by a wide character | `AB界`; four occupied cells trigger one capture, no split character |
| S06 | Threshold 3; write A, then a TAB spanning seven cells | `A\t`; eight occupied cells trigger one capture, not eight TAB bytes |
| S07 | Threshold 3; write ABC and extend C with combining/zero-width content without increasing occupied width | `0`; count stays 3, added content is still eligible at the next capture |
| S08 | Threshold 0; write 10,241 A characters without any other trigger | `0`; all remain unwritten until another capture boundary |
| S09 | Threshold 3; alternate screen displays ABCDE and receives LF | `0`; exit while recording then snapshots `ABCDE` |
| S10 | Threshold 3, 80 columns × 24 rows. A and BCD are on independent rows inside the latest-position window. D raises the count to four. Repeat with the whole grid visible, with a shorter pane following the bottom that shows BCD only, and with a pane showing older written rows only (prior output ends in LF) | `A\r\nBCD` in every run. Both rows become written |
| S11 | Current connection threshold 3; change profile to 0, then write ABCD | `ABCD`; the next connection uses threshold 0 |
| S12 | After S02, receive LF with B unwritten | `\r\nB\n`; history A is not repeated |
| S13 | 24 × 80 = 1,920 active cells, threshold 1,920. H on an independent row above the window and 1,919 As inside it give 1,920 unwritten cells. Append B in the last active cell | `0` → `H`. The initial count equals the threshold. On crossing, H outside makes the active line stay pending |
| S14 | Same geometry with threshold 1,921 and an independent history row HH. Write 1,919 As on the active screen, append B in the last active cell, then stop | `0` → `HH` → `\r\n` + `A × 1,919` + `B`; only history is written on crossing; stop captures the active line |
| S15 | Repeat S14 through crossing, erase the entire active page with ED2 and stop | `HH` → `0` → `0`; the erased visible line was still unwritten |
| S16 | Repeat S10 with the same four pending cells and threshold 3. This time A is above the latest-position window and BCD is on one row inside. Write D to cross, then LF | `A` → `\r\nBCD\n`. The different locations change which portions are recorded at the crossing |
| S17 | Threshold 3, one unwritten standalone U+FEFF on an independent row above the window, received after stream start. Write ABCD inside. Call ordinary flush twice | `\uFEFF` → `0` → `0`. The outside mark occupies zero cells but selects outside-only capture. The four inside cells stay pending |
| S18 | After S17, update one of the four inside cells by overwriting B with X. Then stop | `\r\nAXCD` → `0`. The next real content update still leaves four cells, all inside the window |
| S19 | After S17, erase B without shifting C/D, then LF | `0` → `\r\nA CD\n`. Three cells equal the threshold, so LF captures the body and its interior gap |
| S20 | Threshold 4, retention full, previous output ends in LF. Four independent rows each contain one pending character: A in the oldest history row, H later in history, B on the top screen row and C in the bottom-right cell after written content. Write 界 with autowrap pending after C, then stop | Setup `0`. On the write, `A\r\nH\r\nB`. Retirement selects A and H before the scroll. The five cells left pending after the write are H, B, C and the two cells of 界. The threshold selects H and B in history. Emit H once. Stop emits `\r\nC界` |
| S21 | After S17, move to column 80 of an 80-column row and receive HT. Move to B, overwrite it with X and stop | Cursor moves and HT each emit `0`. Overwrite emits `\r\nAXCD`. Stop emits `0` |
| S22 | As in S20, with H in column 1 of a four-column soft-wrapped row immediately before B. Columns 2–4 are empty. Receive 界 and stop | `A\r\nH   B` → `\r\nC界` |
| S23 | A five-cell TAB spans the only history row (one cell) and the top screen row (four cells). C is pending at the bottom-right corner with autowrap pending. Write 界 and stop. Repeat at thresholds 6 and 7, with and without a standalone U+FEFF inside the four-cell suffix | Seven occupied cells survive. Threshold 6 triggers retirement and threshold capture. Threshold 7 triggers retirement alone. Both writes emit `\t` (or `\t\uFEFF` with the mark). Stop without edits emits `\r\nC界`. At threshold 7, erasing the final TAB cell before retirement gives one space on the write, then three spaces and `\r\nC界` at stop. Overwriting a surviving cell with X after intact retirement emits zero bytes on overwrite and `X\r\nC界` at stop |
| S24 | After S17, erase the empty cell after D with ECH or EL. Overwrite B with X and stop | Erase emits zero bytes, overwrite emits `\r\nAXCD`, stop emits zero bytes |
| S25 | Two columns, three rows, scroll region 1–2, threshold 2. Write A at row 1 column 1 and C at row 2 column 2. Repeat C twice with REP, erase that row and stop. Compare two directly received Cs | The first repetition retires `A\r\nC`. Two cells remain pending after the second repetition. Erase and stop each emit zero bytes |
| S26 | On a two-column, four-row grid, write ABCDEFGH. Set scroll region 1–2, overwrite D at row 2 column 2, write 界 and stop. Repeat at thresholds 0, 99 and 10,240 | Each run emits `ABCDEFGH` at retirement and `界` at stop |
| S27 | On a ten-column, four-row grid write H and B at columns 1 and 8 of the first row and Z on the last row. Resize to two columns and six rows and scroll rows 3–4 up once. Repeat at height five with scroll region 2–3 | Both retire H, six spaces and B. Stop emits `\r\nZ`. If column 4 holds an already written W, the gap is five spaces |
| S28 | On a 16-column grid receive TAB at column 7 and Y at column 10. Narrow to seven columns with the first TAB cell in the only history row and C pending at the bottom right. Write 界 at threshold 4 | `\t Y` on write, `\r\nC界` at stop. Y at columns 11 and 12 gives two and three spaces. LF in place of 界 emits the same TAB, gap and Y followed by `\r\nC\n` |
| S29 | Use the two-column, four-row grid of S26 and threshold 7. Write ABCDEFG, erase B at row 1 column 2 with ECH, and write H at row 4 column 2. Set scroll region 1–2, overwrite D, write 界 and stop | The wide write emits `A CD界EFGH` and stop emits zero bytes. EFGH continued CD before retirement and stays joined after the threshold-selected 界 |
| S30 | After S17 at 80 columns, resize to 81 or 79 columns, changing only unused columns. Overwrite B with X and stop | Resize emits zero bytes, the overwrite emits `\r\nAXCD`, and stop emits zero bytes |
| S31 | At threshold 3, use one SSH source whose last graphic is a standalone U+FEFF and the other to establish the S17 deferred ABCD. From the first source repeat U+FEFF twice using one REP, erase the marks with ECH and stop | The first repeated write emits `\r\nABCD\uFEFF`. The second write, ECH and stop emit zero bytes. Two single repetitions or two direct writes give the same result |
| S32 | At 4 columns by 5 rows, threshold 4 and scroll region 1–2, place A at row 1 column 1, H at row 2 column 1 and YZ at row 4 column 1. Write 界 at row 2 column 4 and stop | The write emits `A\r\nH  界\r\nYZ` with two spaces after H. Stop emits zero bytes. At widths 5 and 8, writing at the rightmost column preserves three and six spaces respectively |
| S33 | In a 12-column alternate screen receive `A\tB`. Exit after each of four separate runs. (a) Shrink to 4 columns. (b) Shrink to 4, widen to 12, then write X at column 5. (c) Keep 12 columns and erase from column 5 through the end with EL. (d) Shrink to 4, write X at column 3, then widen to 12. | Resizes and edits emit zero bytes. Exit emits (a) `A\t`, (b) A, three spaces, X and three spaces, (c) A and three spaces, or (d) A, one space, X and one space. In (b) the TAB occupies columns 2–8 again before X is written. In (d) only columns 2 and 4 survive as spaces. B at column 9 is clipped on shrink. |
| S34 | In a 2-column, 3-row alternate screen write ABCD with automatic wrapping. Change only the height to 4 or 2 rows and stop or exit. Repeat with AB and CD on independent rows | Resize emits zero bytes. Stop or exit emits `ABCD` for the wrapped rows and `AB\r\nCD` for the independent rows |
| S35 | At 80 columns by 24 rows and threshold 511, submit the outside U+FEFF as in S17, leaving 511 As and one B pending inside. Grow to 25 rows | Reserve for both the display change and the Terminal output before applying. A rejected preparation keeps the body pending. Successful apply emits CRLF and the 512 letters (1,028 bytes), with charged memory at or below the reservation |
| S36 | In the 12-column alternate screen of S33, shrink to 4, delete A at column 1 with DCH, and write X at column 4. Stay at 4 columns or widen to 12 | Editing and resizing emit zero bytes. At either width, exit or stop emits three spaces followed by X |
| S37 | At width 2, height 3 and threshold 2, write qr starting in the last column of row 2. Move home and receive LF to submit `qr\n`. Set margins 1–2, write A in row 1, erase row 2, write H at its start, then write 界 at its right edge | The wide write emits `A\r\nH界`, and stop emits zero bytes. At widths 4, 5 and 8 the gap after H is two, three and six spaces, just as on a fresh row |
| S38 | In a 2-column, 3-row alternate screen write AB, change only the height to 4 or 2 rows, then write CD and stop | The pending wrap after B carries C to the next row. Stop emits `ABCD` |
| S39 | On the same alternate screen write e, change only the height to 4 or 2 rows, receive U+0301, then erase the e cell and stop | The accent joins e. Erasing the cell removes both scalars. Stop emits zero bytes |
| S40 | Write ABCD on a 2-column alternate screen. Widen to 3 columns, return to 2 without sending more text, then exit or stop | Both resizes emit zero bytes. The old soft wrap stays cleared. Exit or stop emits `AB\r\nCD` |
| S41 | Write e at column 1 on a 3-column alternate screen, widen to 4, receive U+0301 and erase column 1 with ECH. Repeat with は and U+3099 | Both scalars belong to one grapheme. Exit or stop emits zero bytes. As a control, write AB at width 2 and widen to 3. The cursor is on B, so U+0301 occupies column 2 as an isolated mark. Erase A and stop: only U+0301 remains |
| S42 | With four deferred cells on an independent row as in S17, receive 300 DCH or 300 ICH at its empty end. Then overwrite or shift pending text | The empty edits emit zero bytes and only the addressed row needs comparison. An edit that changes placement evaluates the threshold after the change. With an unused cell between A and BCD, DCH at that cell emits CRLF and ABCD; ICH there emits CRLF, A, two spaces and BCD |

## Readiness and reviewer guidance

The behavioral specification is settled and ready for separately requested
implementation. No implementation, prototype, executable test, build, DLL
replacement or performance measurement accompanies this documentation change.
ADR 0007's Rust semantics/C# file-lifecycle division remains unchanged.

Rebaseline old tests explicitly: whole-line revision equality, restoring a
recorded spelling, and remembered line-ending receipts are not the new oracle.
On the normal screen, same-spelling writes produce new content; mere moves do
not; every eligible LF is output. Alternate-screen LF is only a display update;
exit/stop saves the whole final screen. Append-only incremental fragments can intentionally look unlike
the full current display. Retain historical failure evidence, but do not count
old ABI totals as acceptance of this new contract. Issue closure requires a
separately authorized implementation and validation against these rules.
