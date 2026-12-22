# Reviewing Raw, Text and Terminal logging

[Japanese](text-log-format-reviewer-handoff-ja-jp.md) · [Data flow](recording-implementation-handoff.md) · [Test suites](recording-implementation-verification.md)

Use the [Text operation table](../specification/text-log-format.md),
[Terminal output cases](../specification/terminal-log-format.md),
[session lifecycle](../specification/session-and-recording.md) and
[file rules](receive-logging-issue.md) together.

| Mode | What it preserves | Local echo | Format |
| --- | --- | --- | --- |
| Raw | Original eligible received terminal-payload bytes, unchanged | Excluded | Original bytes |
| Text | Decoded received text and readable representations of received controls, in receive order | Excluded | Profile's log file encoding |
| Terminal, normal screen | Surviving unwritten content at each capture | Included when enabled | Append-only plain text in the same encoding as Text |
| Terminal, alternate screen | Whole final screen at exit or orderly stop | Included when enabled | Same Terminal file/encoding |

Remote echo is received data. Raw starts at terminal payload delivery. Thus
authentication, transport protocol exchanges, SFTP and local diagnostics do not
become received terminal data. Recording hidden control payloads in Text does
not authorize executing their external effects.

## How to review

1. **Compare all three formats on the same input.** Start on an empty normal screen with room to avoid wrapping and no intermediate capture. Receive `KY<BS>X<BS>Y<CR><LF>`. Raw contains `4B 59 08 58 08 59 0D 0A`, Text contains `KY!![[BS]]!!X!![[BS]]!!Y\r\n`, and the Terminal payload is `KY\r\n`. Here `\r\n` denotes the actual line ending. Check each file's BOM separately under both [encoding settings](../specification/session-and-recording.md#log-file-encoding).
2. **Hold the operation fixed and vary placement.** Compare T45/T46 for retirement and S10/S16 for threshold capture. Use the shared session grid at the latest position both for deciding when to emit everything and for identifying the inside content to defer. S20 checks that content selected both before retirement and after the threshold update appears once.
3. **Check terminal output at the ABI and file flushes at the writer.** Cover all [Text examples](../specification/text-log-format.md#exact-acceptance-examples), including the character set and cursor cases, plus 57 basic and 42 additional Terminal examples. Derive expected bytes independently from the specification and compare every step from setup through cutoff. Check two ordinary flushes without new input, the BOM, failure on the first payload write and later write failures at the file boundary. [Desktop acceptance item 13](../specification/desktop-acceptance-inventory.md)
4. **Report the first mismatch.** In the findings table, identify the specification case, initial state, operations, and expected and actual bytes at the first divergent step. In a separate matrix, vary the surrounding conditions and show where the same rule applies and where the expected output changes. Distinguish observed facts from hypotheses about recurring failures or ambiguities in the specification.

## Text in receive order

- Compare conversion counts with recording off and with each combination
  of Text and Terminal. Resolve each ordinary received character and
  encode it in UTF-16 exactly once. Verify reuse for DEC line drawing,
  a supplementary character and a combining mark added to a stored base.
- Preserve ordinary TAB, CR and LF exactly on both screens; do not normalize
  standalone CR or wait for line completion. Color/style and cursor-appearance
  controls are included.
- Use printable `!![[NAME:arguments]]!!` markers. Escape a literal ordinary
  `!![[` as `!![[!![[]]!!`, without recursively escaping generated output.
- Preserve received command identity and argument spelling, including omissions,
  zeroes, leading zeroes, aliases, private prefixes, intermediates and separators.
  REP remains a received operation; do not merge, cancel or expand operations.
- Retain full quoted/escaped string payloads, including OSC titles, URLs and
  clipboard data. Distinguish BEL/ST termination without recording BEL twice.
  Apply the formal operation table rather than inventing new marker spellings.
- Use UNK/BAD/FRG for the specified unknown, invalid and partial/cancelled spans.
  Follow Raw's byte-level eligibility across pause/resume and preserve source
  receive order, including interleaved SSH DATA/stderr. Do not backfill paused
  bytes or repeat a fragment in a later complete marker.
- Ordinary file flush does not cut parser units or end a recording interval.
  Apply the formal interval-end rules for incomplete input and pending literal
  delimiter prefixes. A display storage limit must not drop received Text.

| Received bytes or operation | Text output |
| --- | --- |
| Source A begins with `EF`, B sends `X`, A continues with `BB BF` | `!![[FRG:hex=EF]]!!X!![[FRG:hex=BBBF]]!!` in order. With only ordinary chunk splits, consume A's complete initial BOM. |
| In UTF-8, receive `ESC [ 3` followed by `あmZ` | `!![[FRG:hex=1B5B33]]!!あmZ`. The display, Terminal and macro line contain only `mZ`. |
| Ordinary text `!![[BS]]!!`, ordinary flush, then stop | Output through the flush is `!![[!![[]]!!BS]]`. Stop adds `!![[FRG:hex=2121]]!!`. |

A changed character followed by its restoration remains two received operations.
Equal final screens do not justify suppressing either in Text. Width/reflow,
retained-row placement and display clipping must not choose its log bytes.

## Terminal normal screen: content-level written state

Written state belongs to content and travels with it through movement, splitting
and reflow. Every write makes its content unwritten, **even a same-character
write at the same location**. Overwriting pending content leaves only the last
replacement; erasing it removes it from future capture. Erasing already-written
content does not rewrite the file or restate the surviving line.

The trigger selects the capture scope. Within that scope emit pending content
top to bottom and mark only the emitted content written. Skip written content
without padding its positions. To locate normal content, take all retained
physical display rows, from oldest history through the end of the normal
screen, using the current wrapping. Use **the window showing the latest
position**. Use the full tab's shared session grid width and height for this
calculation, including when an inner split shows fewer rows or columns. The
last grid-height rows are the **bottom window**; earlier rows are outside it.
Use this range even if one pane displays older rows, another
follows the bottom or the tab is hidden.
Even while viewing history, the same latest-position window determines both
whether to emit all pending content and which surviving portion stays pending
on a partial capture.
Every eligible normal-screen LF is an output event even when no body is pending.

| Normal-screen trigger | Scope and effect |
| --- | --- |
| Received or enabled-local-echo LF | Drain all pending content, then append LF or the immediately paired CRLF |
| Unwritten content retires beyond all retention | Inspect placement immediately before the move or discard. If every pending item is inside the bottom window, emit all. Otherwise emit pending content outside it plus anything pending about to retire, once in order. |
| Unwritten cell count exceeds a positive threshold | Inspect placement after the display change. If every pending item is inside the bottom window, emit all. Otherwise emit pending content outside it only. |
| Recording stops / interval ends | Drain the eligible pending tail once; no added trailing newline |
| Enter alternate screen | Drain normal pending content, then switch to alternate snapshot behavior; do not pause the recording group |

Both triggers use the positions of unwritten content, including zero-width
marks. Rows outside the bottom window containing only written items still
permit a full capture. A single unwritten item outside the range selects the
limited scope, even if all pending items would fit into an empty window.
Apply this to each fragment of a soft-wrapped line. On a limited capture,
every surviving fragment inside stays pending and editable. Select the scope
once per trigger. Marking outside content written does not immediately drain
the remainder inside the window. A later triggering event checks the current
positions again. Written-only retirement produces no capture by itself.

When retirement and threshold capture coincide, select the retirement scope
before displacement and the threshold scope after the update. Emit their union
once in content order (S20). If a separate LF also coincides, include the eligible
content for each once. Explicit deletion (DL), insertion truncation and erasure (including
ED3 history clear) discard affected pending content. Scrolling displacement
that takes pending content out of retention triggers capture before loss. If
an LF also causes displacement, emit eligible content once in order and append
that LF once. Ordinary file flush writes only already-produced output.

Retain intact TABs, surviving explicit spaces (including trailing spaces), and
necessary interior layout gaps. Do not pad the unused viewport or fill holes
left by skipping written characters. Join soft wraps without a separator;
separate independent emitted rows with CRLF when needed, without a redundant
separator after LF or an automatic final newline. Full-width characters,
combining sequences and zero-width marks remain associated with their content.
Colors and formatting are absent from Terminal.

### Decisive normal-screen examples

The examples show additional payload after any saved setup. `\r`, `\n` and
`\t` denote actual controls. `0` means no payload bytes. Count any UTF-16 LE
file BOM separately. An ordinary reflush after each case is `0`.

| Setup and action | Expected additional output |
| --- | --- |
| Unwritten KY; change last character to X then Y; CRLF | `KY\r\n` |
| Saved KY; change last character to X then Y; CRLF | `Y\r\n` |
| Saved ABC; write B again at its cell; CRLF | `B\r\n` |
| Saved ABC; delete B and shift C left; CRLF | `\r\n` |
| Saved ABCDE; change B/D to X/Y; CRLF | `XY\r\n` |
| Saved ABCDE; change B/C/D to X/SP/Y; CRLF | `X Y\r\n` |
| Saved ABCDEF; split/move without writing; CRLF at each fragment | `\r\n` then `\r\n` |
| Same setup, write X over A before splitting; CRLF at each fragment | `X\r\n` then `\r\n` |
| Independent pending A above B; LF at B | `A\r\nB\n` |
| Pending A retires from outside the bottom window while independent pending B stays inside. Overwrite B with X, then receive LF. | Retirement `A`, overwrite `0`, LF `\r\nX\n`. |
| All pending content is inside the bottom window, A above independent B. A retires directly. Receive LF without editing. | Retirement `A\r\nB`, LF `\n`. |
| Pending H is outside the bottom window, A and B are inside on independent rows. A retires directly; B survives. Stop without editing. | Retirement `H\r\nA`, stop `\r\nB`. |
| Independent pending rows A, B on screen. Explicitly delete A, then stop. | Delete `0`, stop `B`. |
| In one soft-wrapped line ABCDEF, ABCD retires from outside the bottom window while EF stays inside. Receive LF. | Retirement `ABCD`, LF `EF\n`. |
| Only saved A retires while B is pending | `0`; B remains pending until another capture trigger |
| Receive progress `結果:10\r結果:20\n` before capture | `結果:20\n` |
| Saved 結果:10; rewrite only 10 as 20; CRLF | `20\r\n` |


## Terminal alternate screen and recording intervals

All cells in an active recorded alternate screen are **always unwritten**.
Do not output its LF or intermediate updates. Exit or recording stop captures
the whole current screen, not a delta. Use the formal text/row serialization
rules; whole-screen capture does not mean padding every unused viewport cell.

| Sequence | Required behavior |
| --- | --- |
| Enter alternate screen while recording | First drain all pending normal content; recording remains enabled |
| Update alternate display through 10%, 50%, done; exit | Save the final screen containing done only |
| Stop recording in alternate screen | Save that whole screen once and stop |
| Exit while still stopped | Emit nothing; mark the departing alternate region written/settled and never carry it into a later resume |
| Pause with A; change to B while paused; resume while alternate; exit | Save B's whole screen at exit, including paused edits |
| Pause with A; resume unchanged while alternate; exit | Save the whole current screen containing A again |
| Restore normal screen | Preserve its written state; do not redump already-written normal content |

Settling a screen on exit while stopped does not claim its paused edits reached
the file. It excludes them from future eligibility. Ordinary flush and repeated
stop/close must not repeat a snapshot. Resume alone is not a capture trigger.

On the normal screen, determine eligibility when a display operation completes.
Paused writes are excluded from the log at resume. A post-resume write or
extension makes the entire updated display grapheme eligible, including a
paused base. Other paused content stays excluded. Use the retained spelling
(up to 256 scalars per grapheme) without Unicode normalization.

| Setup and action | Expected additional output |
| --- | --- |
| Pause after A, append B while paused, append C and CRLF after resume | `A` at pause, `C\r\n` after resume |
| Paused UTF-8 `C3`, eligible `A9 0A` after resume | `é\n` |
| Saved base e, receive U+0301 while recording, then LF | `e\u0301\n` |
| While paused display あは. Resume, receive U+3099 then LF. | `は\u3099\n` (UTF-16 LE body `6F 30 99 30 0A 00`, UTF-8 body `E3 81 AF E3 82 99 0A`) |
| Normal A, enter alternate, write X, exit, append B to restored normal row and stop, same file | Entry `A`, exit `\r\nX`, stop `\r\nB` |

Separate nonempty output from different screens like independent rows in
the same file. An empty capture adds no separator. An existing trailing LF
already separates the next output.

## File preparation and failure checks

Check both Text and Terminal with `logging.encoding` omitted, `utf-16le`
and `utf-8`. A new, empty or overwritten UTF-16 LE file starts with one
`FF FE`. The UTF-8 writer adds no BOM. Nonempty appends preserve every
existing byte. Test a leading U+FEFF in the body separately from the BOM.

Verify [append checks](../specification/session-and-recording.md#log-file-encoding)
before writing any file. Include a mismatch in just one selected format,
an unreadable target, odd UTF-16 LE length and a split final character.
Preparation or first payload failure fails the connection, including on
resume and retry. A successful BOM write counts only as preparation.
Later write failures in a format with a successful payload stop recording
and leave the connection active.

## Normal-screen unwritten-cell threshold

The optional profile field `logging.terminalUnwrittenCellThreshold` defaults
to **10,240** when omitted. **0 disables this trigger**.
Positive values enable it. Profile changes apply to the **next connection**,
not immediately or on resume of the current connection.

- Count currently surviving unwritten cells in normal history and display,
  not cumulative input, scalar count, UTF-16 code units or bytes.
- Same-cell pending overwrites do not accumulate; erasure reduces the count.
  Rewriting a written cell makes it count again.
- Wide characters count as two occupied cells; TAB counts its occupied span.
  Combining/zero-width additions do not increase the count unless occupied
  width changes. Unused empty cells do not count.
- At the default setting, a combined pending count of **10,240** stays
  pending and **10,241** triggers capture. Actual placement selects the scope.
  Capture adds no trailing newline or new part.

| Threshold and placement | Output on the triggering write, then ordinary flush, then LF |
| --- | --- |
| Threshold 3. A, B, C and the new D are all on one row inside the bottom window. Compare a pane following that row with one scrolled up until all four letters are out of view. Both runs emit the same full payload. | `ABCD`, `0`, `\n` |
| Same window dimensions, threshold and four pending cells. A is outside the bottom window, BCD is on an independent row inside. Check both with a pane browsing A and with the pane following the bottom. | `A`, `0`, `\r\nBCD\n` |
| Threshold 1. Pending A is outside the bottom window. Write wide 界 on an independent row inside. The two cells left pending inside still exceed 1. | `A`, `0`, `\r\n界\n` |

- Keep output units whole and capture boundaries independent of receive-chunk
  sizes. The threshold is not a byte-memory bound and does not replace existing
  resource limits. It is inactive while stopped and never applies to alternate
  screens.

## Verification matrix

Use the exact-output tables in the [Text contract](../specification/text-log-format.md)
and the base and threshold tables in the [Terminal contract](../specification/terminal-log-format.md)
as minimum documented oracles, then cross surrounding conditions.

1. Assert every operation's exact output: setup, write, erase, move, resize,
   retirement, screen switch, pause/resume and LF. Check two ordinary flushes
   through the C# writer before closing the part. Even when no output is
   due, check for pending payloads before comparing the file bytes.
   A final zero alone cannot expose lost or duplicated output. Check UTF-16 LE
   payloads without an added BOM for both formats at the ABI. Check each
   file in its selected encoding, including any BOM from preparation.
2. For Text, split input at every byte boundary. Flush through the C# writer
   and check the file after the first fragment before sending the second.
   Test literal delimiters, quoted strings, color/style, exact parameters,
   REP, unknown/invalid/partial input, source interleaving and interval cutoffs.
   Verify complete byte ownership and ordering, without executing external effects.
3. For Terminal normal content, pair never-captured edits with already-captured
   edits; erased edits with retained edits; repeated same-character writes with
   pure moves; one erase with ascending/descending erases. Vary which fragment
   is edited and moved, and resize before/during/after. Derive expectations from
   actual writes and captures, not whole-line revision equivalence.
4. Hold geometry and pending count fixed. Compare all unwritten content inside
   the bottom window with some outside it. Include outside rows containing only written
   data and written-only retirement. Check which surviving inside fragments remain pending
   by editing them and issuing LF or stop, including a soft-wrap continuation.
5. Cross alternate enter/exit, LF, stop, stopped exit, resume before exit and
   unchanged reentry; include local echo. Test a grapheme completed after resume
   on the normal screen and a whole alternate snapshot containing paused edits.
6. Test threshold below/equal/above, disabled zero, overwrites, erasure, wide
   characters, tabs, zero-width content, multiple rows, chunking, subsequent LF,
   profile changes and alternate-screen exemption. Do not substitute byte counts.
7. Keep resource and performance checks separate from output correctness.
   Test
   large retained histories, tab spans, distributed/repeated marks and repeated
   small edits; record work/allocation counts and timing separately where used.
