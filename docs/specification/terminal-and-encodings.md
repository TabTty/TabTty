# Terminal operations and encodings

The [Rust terminal core](native-terminal-core.md) owns decoding, display
execution and input encoding for [47 encodings](../drafts/terminal-codec-consultation.md).

[Raw](session-and-recording.md#receive-and-display-operations) preserves
terminal payload bytes. [Text](text-log-format.md) records decoded receive
operations, including formatting and controls that have no visible effect.
[Terminal](terminal-log-format.md) records the display result on the normal
and alternate screens. Display execution alone cannot determine Text output.

## Terminal operations

Accept seven-bit ESC control spellings. High bytes belong to the selected
codec, not global raw C1 recognition. Decoded C1 control scalars are unsupported
nonprinting controls, not an alternate way to execute VT commands; Raw still
preserves the received bytes. Default origin mode off, autowrap on,
insert/LNM off, application cursor/keypad off, normal screen, mouse off, bracketed
paste off, fixed white foreground/black background, and visible blinking block
cursor. Default tab stops are columns 9, 17, 25, and so on (one-based).

| Family | Supported operations |
| --- | --- |
| C0 | NUL ignored; BEL visual app policy; BS moves left without erase; HT moves to next stop; LF/VT/FF move down (LNM adds return); CR returns; SO/SI invoke the applicable charset/kana state; CAN/SUB cancel an unfinished escape |
| ESC | `7/8` save/restore cursor, rendition, origin/wrap and charset state; `D/E/M` IND/NEL/RI; `H` set tab; `=/ >` application/numeric keypad; `c` RIS |
| CSI cursor | `A/B/C/D` relative, `E/F` next/previous line column 1, `G` and backtick HPA, `d` VPA, `H/f` CUP/HVP; default count 1, zero count means 1; clip to applicable bounds |
| CSI editing | `@` ICH, `P` DCH, `X` ECH, `L/M` IL/DL, `J/K` ED/EL 0/1/2, `3J` scrollback erase; blanks use current erase rendition |
| Scrolling | `S/T` SU/SD across the scrolling region, independent of cursor row; `r` DECSTBM with valid top < bottom; invalid margins leave prior state |
| Tabs/save | `I/Z` CHT/CBT, `g` TBC 0/current or 3/all. Parameterless CSI `s/u` and ESC `7/8` use the same [saved cursor](#terminal-character-sets-and-saved-cursors). |
| Modes | ANSI 4 insert and 20 receive-side LNM; DEC ?1 application cursor, ?6 origin, ?7 autowrap, ?25 cursor visibility; unsupported modes ignored as whole mode items |
| Screens | ?47 and ?1047 switch screens. ?1048 saves or restores the cursor. ?1049 combines both operations as [specified below](#terminal-character-sets-and-saved-cursors). |
| Replies | Primary DA `CSI ?1;2c`; DSR 5 -> `CSI 0n`; CPR 6 -> `CSI row;column R`; private CPR ?6 -> private reply; no arbitrary OSC/device query answers |
| Cursor style | DECSCUSR `CSI Ps SP q`: 0/1 blinking block, 2 steady block, 3/4 underline, 5/6 bar; Windows-disabled blink remains disabled |
| Input modes | Mouse ?9/1000/1002/1003, coordinate format ?1006, bracketed paste ?2004 |
| Reset | CSI `!p` DECSTR resets rendition, insert, origin, wrap, LNM, margins, cursor and application keypad modes. RIS additionally clears both screens and history, resets tabs and input modes and returns to the normal screen. See [character set and saved cursor resets](#terminal-character-sets-and-saved-cursors). |

Read CSI numbers in decimal. Leading zeros count toward the parser byte
limit and keep their spelling in Raw and Text. They do not change the value
or turn an explicit zero into an omitted parameter. For example, `?0001h`
enables application cursor keys and `?01049l` restores the normal screen
and saved cursor. Apply known modes in order, skipping unknown numbers.
A misplaced private prefix invalidates the entire mode list. An overflowing
number never selects a mode, report or color by wrapping.

DSR accepts one parameter, 5 or 6, with the private prefix allowed only
for 6. Primary DA accepts an omitted parameter or a single zero. Count each
accepted request once, including `005n`, `?006n` and `000c`. If it would
exceed the 128 pending replies, reject the entire display operation before
any edit or reply. The Raw recording retains accepted input. Automatic
replies are outbound and do not appear in received recordings.

Apply private/parameter/intermediate/final spelling as a unit. An unknown command
does not execute a known-looking suffix. Ignore unsupported well-framed controls
within parser limits. OSC terminates with BEL or ST; DCS/SOS/PM/APC terminate with
ST, with CAN/SUB cancellation. Embedded eligible C0 controls execute once; an
ESC beginning a new sequence cancels the incomplete preceding sequence unless
it is the string terminator. Truncated controls at EOF are discarded, not
printed as text. Over-limit parser work follows explicit resource failure.

Across all 47 encodings, if an unfinished ESC (including its intermediate
bytes) or CSI encounters a decoded scalar at or above U+00A0, cancel the
control and consume that scalar once. Resume with the next decoded unit.
This includes halfwidth kana, a literal U+FFFD and a replacement produced
for an invalid span. Keep the codec's byte boundaries. Never mask the high
bit or decode those bytes again. Valid JIS designations and control string
payloads retain their usual handling. An ESC that starts a new command
inside a string is subject to this rule.

Keep the decoded observation and exclude the consumed scalar from macro
line matching. It occupies no cells, leaves the cursor and REP graphic
unchanged and adds nothing to Terminal. For example, `<ESC>[31界mABC`
displays `mABC` in the existing rendition. `A<ESC>[界<ESC>[1b` displays
`AA`. See [Text recording](text-log-format.md) for the retained evidence.

IND keeps its column even under LNM. Neither LNM nor RIS rewrites profile
Enter/encoding settings,
disconnects transport, restarts logs, or changes the app theme. Text records
erase operations as markers. Movement and reset do not insert LF into Text.
DECCOLM, outer-window
commands, remote title/icon/clipboard changes, images, and hyperlink activation
are excluded. Consume OSC 0/1/2/8/52 without those external effects; OSC 8 labels
remain ordinary subsequent text. OSC's terminating BEL does not ring the bell.

## Display erasure

On both screens ED covers the active page, including unused rows outside
the scrolling margins. Keep the cursor in place. Include the cursor cell
and erase the whole grapheme if either edge touches a wide character.

| Control | Erased range | Text log marker |
| --- | --- | --- |
| `CSI J` | Cursor through end of page | `!![[ED]]!!` |
| `CSI 0 J` | Cursor through end of page | `!![[ED:0]]!!` |
| `CSI 1 J` | Start of page through cursor | `!![[ED:1]]!!` |
| `CSI 2 J` | Entire page in place | `!![[ED:2]]!!` |

These forms cancel pending wrap and preserve autowrap mode. EL preserves
pending wrap. ED 3 clears normal scrollback only when the normal screen
is active. It preserves the page, cursor, pending wrap and margins.

Determine whether ED clears a whole row after expanding the range to
include complete wide glyphs. If all cells are covered, also remove format
marks received at the right edge while wrap was pending. A partial row
erase preserves marks outside the effective columns.

ED, EL, ECH and blanks created by insertion, deletion or scrolling use
the current SGR background before inverse video. Blanks have default
foreground and no style flags. This includes the remaining half of a wide
glyph split by an insertion or deletion. Erasure preserves the rendition for later
characters. SGR reset leaves existing cells unchanged.

Reserve storage before applying the edit. A refused edit leaves the page
and cursor intact. Raw preserves received bytes. Color alone adds no
logical columns, scrollback, unwritten content or Terminal output. It
cannot move saved positions or cause earlier retirement, even after
repainting the same area in the default color. Reflow preserves received
spaces, tab positions, distances to positioned format marks and wrap
boundaries outside the erased range. Keep the background of erased cells
that fit on the resulting row. Keep paint at each page coordinate that
is unused both before and after resizing, even when text wraps or unwraps.
Apply this rule per cell beyond the occupied part of each row. A moved
glyph keeps its attributes. At an unused coordinate, preserve the existing
page paint in preference to a different color carried from a trailing blank.
An explicit erase to the default background retains this priority even
when an intermediate resize omits that row from the visible snapshot. A
coordinate with no prior paint can inherit the moving blank's background.
Carry only the background of such a blank. Painting it cannot establish a
tab position or revive an edited gap. An empty continuation reserves its
row for wrap and cursor positions while the preceding fragment keeps any
paint that still fits.

Include any extra rows needed to display this paint in the snapshot.
Exclude these display-only rows from retained text and scrollback, and
omit them and their separators from copies and UI Automation text.
Applying ED, EL, ECH, ICH or DCH to an unused row alone does not turn it
into a text row. Preserve received spaces, explicit line breaks and
genuine blank lines. When erasing the end of a wrapped line, keep its
physical margin for cursor placement. Omit unwritten trailing padding
from copies and UI Automation text even when the erase starts on the
continuation row. Keep spaces needed to position later input, including
format characters.
Anchor a selection extending into those display-only rows at the end of
the text when selected. At a soft wrap, anchor the exclusive end to the
preceding text, skipping empty continuation rows. An explicit line break
remains part of the selection. Map both endpoints across reflow using displayed
text with tabs expanded. Resizing or receiving more lines must not change
the surviving selection or append new text to it. When a wrap exposes the
expanded spaces of a tab, keep those spaces in the displayed text even if
widening removes that wrap. This includes tabs split by narrowing the
page. If earlier fragments leave history, subtract their displayed
length, including expanded tab spaces, when mapping surviving selections.
Preserve the original tab in Terminal. Map surviving text even when
intermediate layouts were never displayed and the final width equals
the starting width. Invalidate selections whose text changed or retired.

### Erasure checks

- Repeat each table entry on a fresh 8 × 3 page on each screen with a
  blue background. At home expect 24, 24, 1 and 24 blue cells in order.
  At row 2 column 4 expect 13, 13, 12 and 24. Terminal stays empty.
- Enable red foreground, blue background, bold, underline and inverse.
  Erase and write a character. The blanks stay blue and the character
  appears blue on red.
- At 4 × 3 with autowrap, write `ABCD`, apply ED 2, write `X` and query
  the cursor. Expect row 1 column 4. The next `Y` starts row 2.
- On the normal screen at 3 × 6, write `AAAAAAA`, erase from row 2
  column 1 with ED, save at row 3 column 2 and return home. Resize to
  widths 8, 2, 7 and 3. With default or blue background expect three
  retained rows, no scrollback and restoration at row 3 column 2.
  Expect three rows in the default snapshot and six with blue, including
  display-only rows 4–6. Before receiving more text, both a full copy
  and UI Automation `DocumentRange.GetText(-1)` return `AAA` in both cases.
- On an 8 × 3 normal screen, write `A`, select blue, erase and reset SGR.
  Widen to 9 columns. ED, EL and ECH 3 preserve 23, 7 and 3 blue blanks
  respectively. History, Terminal, a full copy and UI Automation contain only `A`.
- Write `ABCDE` on a 4 × 3 page, select blue, erase to the end of the
  page and reset SGR. Widen to 5 columns. The text fits on row 1,
  row 2 keeps blue in columns 2–4 and row 3 keeps four blue blanks.
  Expect the same seven blue cells when narrowing from 8 columns to 4
  after writing `ABCDE` and erasing in blue from row 2 column 1, even
  if the original blanks after `E` were red.
- On a 4 × 3 screen write `ABC界`, erase the wrapped glyph with EL and
  clear row 1 column 4 in blue with EL or ECH. Widen to 5 columns. Only
  column 4 stays blue, even if the wrapped glyph was erased in red.
  History and Terminal contain only `ABC`.
- On an 8 × 3 normal screen, write `A`, erase to the end of the page
  in red, start a new line, write `B` and repeat the erase in blue.
  Reset SGR after each erase. Start a third line and write `C`.
  Reduce the height to two rows. The seven cells after `B` stay red
  and the seven after `C` stay blue. Repeat with the normal screen
  parked during the resize.
- On an 8 × 3 normal screen with Terminal recording enabled, write 25
  copies of `A`, apply ED 2, reset SGR and place U+FEFF at column 8.
  At the original width and after resizing to 7, 9 or 16 columns, expect
  eight copies of `A`, seven spaces and U+FEFF at stop. Repeat with blue
  selected before ED. The erased wraps retain their cursor geometry
  without adding spaces before the mark. In the 16-column case, write
  `X` at row 1 column 11 and erase to the end of the page before stopping.
  Expect eight copies of `A`, two spaces and `X`. Record interior spaces
  that establish the position of a newly written character or tab. If
  ECH removes only the new `X` and U+FEFF survives, expect the original
  seven spaces before U+FEFF.
- In a separate run after widening to 16 columns, write a character,
  a tab or another U+FEFF at row 2 column 4. Erase from row 2 column 9
  through the end of the page. Keep all eleven spaces between the eight
  surviving copies of `A` and the new item, including the eight spaces
  on the preceding row. Resizing again must preserve this gap.
- On a 4 × 3 page, receive `AAAAA` and erase from row 1 column 2 to the
  end of the page. Place U+FEFF at row 2 column 2 and delete the first
  column of that row with DCH. As with direct placement at row 2 column 1,
  keep three spaces between `A` and U+FEFF even after narrowing the page.
- Repeat the 25-character case with ED 2 and no mark. Widen to 9 columns
  and send a tab at row 2 column 5. Expect eight copies of `A`, four
  spaces and a tab, including after resizing to 4 columns and back to 9.
- On a 4 × 3 page, write `A`, a tab and `界`. Erase from row 2 column 1
  with ED and select through the last row. Widen to 5 columns directly or
  via 2 columns. Expect `A` and two spaces in the copy, the UI Automation
  document and both the original and current selections.
- On a 10 × 3 page, write `A` and two tabs and apply ED. Narrow to 8
  columns so the first tab ends exactly at the wrap. Select all and
  return to 10 columns. Keep `A` and seven spaces in the selection,
  copy and UI Automation document. Record `A` and both tabs in Terminal.
- On a 4 × 3 page, write `ABCDE` and erase the remainder in blue. Select
  through the last painted row. Resize to 2 columns and back to 4 before
  displaying another snapshot. The selection must still contain `ABCDE`.
- After the 25-character ED 2 case without a mark, widen to 16 columns.
  Write a tab and `X` at row 2 column 4. Erase from row 2 column 9 with
  ED. The remaining tab still needs eleven spaces after the eight copies
  of `A`, including after narrowing to 8 columns.
- On a 4 × 3 page, write thirteen copies of `A`, apply ED 2 and place
  U+FEFF at column 2. Write `X` at row 3 column 1 and delete it with
  CR and DCH. Preserve the eight spaces before the surviving mark after
  narrowing to 2 or 3 columns and after returning to 4 columns.
- On a 4 × 3 page, write `ABCDE` and apply ED from row 1 column 2.
  Select all, narrow to 2 columns and return to 4. The document,
  selection and copy contain only `A` at each step. With `A  DE` and
  ED from column 4, keep both received spaces after `A`. In the first
  case, appending `Z` with or without a preceding CRLF immediately after
  selection keeps only `A` selected.
- On a 10 × 3 page, write `A`, TAB and `ABC`. Erase from row 1 column 9
  with ED, select all and widen to 11 columns directly or via 8 or 2.
  Keep `A` and seven spaces selected. Terminal records `A` and TAB.
- On a 4 × 3 page, write `AB界Z`. Erase from row 2 column 1 with ED,
  then apply ED 1 through either half of `界`. The effective erase reaches
  the margin in both cases. No wrap padding appears in copied text or
  UI Automation before or after resizing.
- On a 4 × 3 page, write `AAAAA`, erase from row 2 column 1 with ED or EL,
  and place U+FEFF at column 4. Narrow to 3 columns and apply DCH at row 3
  column 1. Widening to 5 columns must preserve the two spaces between
  `AAAA` and U+FEFF in history and Terminal.
- On a 4 × 3 page, write thirteen copies of `A`, apply ED 2 and widen to
  5 columns. At row 3 column 1 write `X` followed by U+FEFF. Use CR and
  DCH to delete `X`. History and Terminal retain four copies of `A`, six
  spaces and U+FEFF, including after narrowing to 4 columns or resizing
  to 2 columns and back to 5.

## Terminal character sets and saved cursors

The terminal tracks the designations for G0 and G1 and which set is active.
Initially both use normal characters and G0 is active.
`ESC ( B` and `ESC ( 0` designate ASCII and DEC special graphics respectively
for G0. `ESC ) B` and `ESC ) 0` do the same for G1. SI selects G0 and SO selects
G1. Designation leaves the active selection and profile encodings unchanged.

The terminal resolves each printable character once when it arrives. For
example, `q` yields `─` (U+2500) under DEC special graphics. Display and Text
[share the UTF-16 units](native-terminal-core.md#utf-16-for-text-and-display)
of that character. Terminal captures the surviving display content, including
enabled local echo. Later character set changes never reinterpret stored text
or the character repeated by REP. [Text](text-log-format.md) retains the
received control spellings and excludes local echo.

SSH DATA and stderr have independent current terminal character sets. On
Telnet and serial connections, reception and enabled local echo share the
current terminal character set in session order. Each input keeps its own
decoder, unfinished VT sequences and last graphic for REP.

Keep [Japanese codec state](#encoding-providers) separate. Codec-owned kana
shifts do not select G0 or G1. In JIS, `ESC ( B` returns the decoder to ASCII
and also designates ASCII for G0. A shift inside a control string payload
cannot change the terminal character set or CP932 kana mode outside the string.

The normal and alternate screens each have one saved cursor shared by all
inputs. Each save replaces that screen's previous save with the cursor
position, pending wrap, rendition (colors and styles), origin and autowrap
modes, and the issuing input's G0, G1 and active selection. Restore applies
the saved character set to the input requesting the restore and leaves the
save available for reuse. The default saved cursor is at home with default
rendition and character sets, origin off, autowrap on and no pending wrap.

When resizing puts a saved normal-screen position in scrollback, follow
the retained row across reflow and retirement of earlier rows. If the row
is evicted, restore the saved screen coordinate within current bounds.
Further resizes cannot attach that save to a replacement row. A new save
starts tracking again. Alternate-screen saves use screen coordinates.

| Operation | Effect |
| --- | --- |
| `ESC 7`, parameterless `CSI s`, `CSI ?1048h` | Save the full cursor on the active screen. |
| `ESC 8`, parameterless `CSI u`, `CSI ?1048l` | Restore the active screen's full cursor regardless of which command saved it. |
| `CSI ?47h/l`, `CSI ?1047h/l` | Switch screens without saving or restoring. Only ?1047 clears the alternate screen on return. |
| `CSI ?1049h` | Save on the active screen, then enter a cleared alternate screen. If already there, save on the alternate screen without clearing it again. |
| `CSI ?1049l` | Select the normal screen, then restore its ordinary saved cursor, even after entry via ?47. There is no separate ?1049 save. |
| DECSTR (`CSI ! p`) | Reset the issuing input's current terminal character set and the active screen's saved cursor to defaults. Preserve the other screen's save, both screens' text and history. Stay on the active screen. |
| RIS (`ESC c`) | Reset every input's current terminal character set and both saved cursors to defaults. Clear both screens and history and return to the normal screen. |

### Character set and cursor checks

- Set G0 to ASCII, select G1 graphics and save bold red with `CSI s`. Swap
  the designations, select G0, move the cursor and reset the rendition.
  After `ESC 8`, send `q`, SI, `q`, SO, `q`. Expect bold red `─q─` at the
  saved position. Check all save and restore pairs, including origin and
  pending wrap.
- Save graphics on SSH DATA, then save ASCII on stderr. Restore on DATA and
  verify `q`. On Telnet or serial, select graphics on receive and echo `q`
  locally. Verify `─` on screen and in Terminal, with no echo in Raw or Text.
- Save on the normal screen, move, enter via `?47h` and return via `?1049l`.
  Check the saved position and restore it again with `CSI u`. Enter via
  `?1049h`, write text and repeat `?1049h`. Verify that the text survives
  and only the alternate save changes.
- Apply DECSTR on the alternate screen with graphics active. Verify that
  `q` prints as `q`, the alternate save resets and the normal save survives.
  Repeat with RIS and verify both saves and all current character sets are
  back at defaults.
- With JIS, send `ESC ( 0`, `q`, `ESC ( B`, `q` and verify `─q`. With CP932
  SO/SI kana enabled, put SO inside an OSC payload. After BEL, verify that
  `!` still prints as `!`.

## Rendition, geometry, and Unicode

SGR supports reset 0; bold 1, faint 2, italic 3, single underline 4, inverse 7,
conceal 8, strike 9; resets 22/23/24/27/28/29; 30-37/40-47 and 90-97/100-107;
39/49 restore fixed defaults; indexed and RGB 38/48 in semicolon syntax and
colon forms with omitted/zero color-space slot. Unsupported blink/double-
underline/color-space variants are ignored, without changing stored text.
Conceal affects rendering, not secret redaction. Highlight styling is visual
only and follows selection > search > first matching rule > terminal rendition.

For both foreground and background, decimal selectors determine how many
arguments to consume and which color to apply. For example, `38;05;196m`
selects foreground index 196 and `48:02:00:1:2:3m` sets background RGB
(1, 2, 3). The optional RGB color-space field may be empty or numerically
zero. A palette index and each required RGB component must be present
and in 0–255. Invalid colors leave the previous color intact. Continue
with the next attribute after the color arguments.

The 16 palette entries, in index order, are
`000000 CD0000 00CD00 CDCD00 0000EE CD00CD 00CDCD E5E5E5`
`7F7F7F FF0000 00FF00 FFFF00 5C5CFF FF00FF 00FFFF FFFFFF`.
Indices 16-231 use the six-level RGB cube 0/95/135/175/215/255, and 232-255
use gray 8+10n. Default white is FFFFFF, independent of index 7. Retain true RGB.
Selection is white on 0050A0 and search is black on FFD54F, with a white outline
for the current match. For each visible cursor shape (block, bar, underline or
unfocused outline), choose whichever of black and white has the higher contrast
ratio against the cell's displayed background after terminal rendition,
highlighting, search and selection. Use the sRGB relative luminance and
[contrast ratio defined by W3C](https://www.w3.org/TR/WCAG22/#dfn-contrast-ratio).
Focus loss gives an outline. A cursor hidden by the peer stays hidden.

A filled block redraws a visible glyph in the color opposite its fill using
the cell's effective bold and underline, including attributes added or cleared
by the winning highlight rule. A concealed glyph stays concealed under the
cursor. Verify rendered colors as a cell changes from a white highlight to
search yellow (black cursor in both cases) and then selection blue (white
cursor). On an FF0000 background the cursor is black. Verify the outline after
focus loss and the effective glyph decorations and concealment under a block.

Pin Unicode 17.0.0, UAX29 revision 47, UAX11 revision 44, Emoji 17/UTS51 revision
29 for segmentation/width data. Do not derive cell width from fonts or whichever
Unicode data happens to ship in the OS. The [WPF surface](../../src/TabTty.App/TerminalSurface.cs)
reuses unchanged rows. It draws eligible [ASCII runs](../../src/TabTty.App/TerminalSurface.Ascii.cs)
with `GlyphRun` and shapes individual cell text with `FormattedText`.
Font fallback leaves the grid widths determined by Rust intact.

| Case | Cell/content rule |
| --- | --- |
| Ordinary Unicode cluster | Maximum width of its non-mark base scalars: Wide/Fullwidth 2, Ambiguous profile 1/2, other 1 |
| Recognized emoji sequence | Two cells for the pinned repertoire defined below; VS15 in the retained spelling selects the ordinary text-width rule |
| Combining/variation/joiner continuation | Extend the preceding eligible cluster without normalizing text; chunk boundaries do not end clusters |
| Isolated mark | One cell with a dotted-circle rendering aid; stored/copied/logged content excludes the synthetic dotted circle |
| Interior/repeated U+FEFF | Preserve in content/copy/logs as a zero-width format; consume a complete UTF-8 signature only at the start of each source |
| Unrecognized grapheme/ZWJ sequence | Retain scalars subject to the stored-prefix guard below and use the ordinary maximum-base rule; no promise of one combined glyph |
| Legacy decoded text | Same Unicode width policy after exact mapping; no extra hidden locale/OS byte-width override |
| Wide cluster at last column | With wrap, move the complete cluster to the next row; without wrap, reserve the last two cells by moving its start left one column; never store half a cluster |
| Edit/erase touches part of a cluster | Affect the entire cluster and leave cleared cells; no orphan continuation cell or split Unicode content |

Text-changing operations advance revisions; pure attribute/layout changes do
not. An incrementally extended cluster can change its width; recompute its
cell placement before publishing the next snapshot. Keep the last editable
cluster's provenance and apply the bounded stored-prefix rule below. Layout
reflow joins only soft-wrapped normal lines and
preserves anchors, attributes, clusters, Terminal written state, and explicit
hard boundaries. Enforce the captured physical-row quota before publishing.
Qualifying retirement uses the [Terminal capture rules](terminal-log-format.md).
Reflow and retirement produce no Text output of their own. Alternate resize
clips/pads, does not reflow, and parks normal content until its return/reflow.

### Pinned emoji recognition

The recognized repertoire is the union of the Emoji 17 RGI set, every emoji-style
pair in the pinned `emoji-variation-sequences.txt`, and the multi-scalar
minimally-qualified/unqualified forms listed in `emoji-test.txt`. Include the
RGI sequence and ZWJ files; do not generate additional missing-selector variants
or recognize a known substring of an otherwise unsupported sequence. A bare
text-default symbol remains under the ordinary width rule even when listed as
an unqualified singleton. Supported VS16 pairs select two cells. Any VS15 in
the spelling being measured selects ordinary width, which can itself be two.

For recognition lookup only, remove the maximal trailing run whose scalars
have both General_Category Mn/Mc/Me and Grapheme_Cluster_Break Extend/SpacingMark,
excluding the full Variation_Selector property and U+20E3 COMBINING ENCLOSING
KEYCAP. The entire remaining core must match the repertoire. Do not remove
interior marks, selectors, joiners, modifiers, tags or keycap structure to
manufacture a match. Lookup never changes stored content or normalizes text.
An unmatched sequence uses the ordinary maximum of non-mark base widths;
isolated-mark and zero-width FEFF rules retain their special meanings.

Reevaluate from the retained original spelling after every stored extension,
including intermediate shrink/growth within one receive chunk. For example,
`00A9 FE0F 0301` is two cells, while `00A9 FE0F 0301 FE0F` and
`00A9 FE0F 200D 00A9` use ordinary width. `2764 FE0F FE0E` uses ordinary width.
Chunk/page ends do not freeze recognition. The bounded-prefix exception below
means that omitted continuations beyond scalar 256 do not change this geometry.
Font shaping and the OS Unicode category database are not independent rule
authorities. Data provenance and independent verification belong to the
[shared Rust grapheme design](native-terminal-core.md#shared-grapheme-operations).

### Bounded stored spelling and complete-stream segmentation

Retain at most the first 256 Unicode scalars of each stored cluster. Consume
further continuations without ending the session, inserting a replacement or
ellipsis, manufacturing a break at scalar 257, or keeping an unbounded archive.
This is a per-cluster storage guard, not a line-length or outgoing-input limit.
Keep a separate bounded incremental break state and advance it over every
eligible scalar, including omitted ones. Start the next stored cluster at the
next real grapheme break or existing VT continuation cutoff. Repeatedly testing
the truncated prefix against the next scalar is insufficient: a retained ZWJ
must not absorb a later independent cluster after its omitted continuation.

The source-local last-graphic/REP spelling, editable-grid state and receive-log
conversion remain independent. One owner's saturation must
not stop the whole source operation: other projections, recording eligibility
and full-stream break state still advance. Width, recognition and drawing-aid
eligibility use each owner's retained prefix through scalar 256; omitted
VS15/VS16 or other suffixes do not alter its stored geometry. Estimate and
Execute use the same classification from their independent states.

Screen, scrollback, copy, UIA, screen/history observations, search and Terminal
recording use retained display spellings. On either screen, for a received
`e` followed by 256 combining U+0301 marks, the retained cluster contains
`e` and the first 255 marks. Capture this retained spelling when eligible.
An omitted continuation beyond scalar 256 advances segmentation but cannot by
itself change the spelling or make a previously written cluster unwritten.
On both screens Text records all 257 eligible scalars. Raw records their original
eligible bytes. For display execution REP reuses its source-local retained
spelling. Text records the received REP operation. Recording interval, source
ordering and I/O failure rules continue to apply.

Reflow, selection and observations use authoritative stored spans. Freshly
segmenting exported concatenated prefixes may produce different spans and must
not redefine the stored ones. Add no invisible separators to copied text.
UIA's full-result promise covers retained text and permits no additional
provider-time truncation. Terminal preserves an intact TAB and serializes an
edited tab span under its [spacing rules](terminal-log-format.md#newlines-spacing-and-tabs).
Text preserves the received TAB on either screen.

This omission is normal continued processing, without a per-scalar warning,
new dialog, fatal incomplete status or recording failure. Actual resource,
transport, recording and provider failures retain their existing outcomes.
Successful outbound paste preserves the complete validated input; the display
prefix is never its payload. Local echo can use a bounded stored prefix of that
exact submitted input. See [input and recording](session-and-recording.md) for
the source-size cap, confirmation and scalar/codec-safe Stop, and
[resource accounting](resources-and-validation.md)
for shared-source/application admission, existing target input-work bounds and
observation capacities.

### Presentation and accessibility

Use Consolas 11 pt with installed fallback and fixed row/cell metrics; absent
fonts are visible nonfatal fallback status. Keep required shaping while
disabling optional programming ligatures. Fit glyphs to assigned cells instead
of widening columns. IME composition is an uncommitted overlay anchored at the
caret, excluded from transport/logs until one commit; consume the corresponding
key event so it cannot send another Enter. Follow caret position/DPI for the
candidate UI. Tab switching, disconnect, and focus movement to another terminal
pane (including within the same tab) cancel uncommitted composition and send
nothing. Menu/dialog focus changes use Windows IME semantics, without generating
an extra commit or inventing remote input. Each pane has independent
scrolling, selection, and search navigation over the shared terminal model;
query/case and temporary zoom remain tab-shared. See the
[split-view contract](broadcast-and-split-views.md).

Track a mouse drag across display updates from the moment the button is
pressed. An empty row or a row containing only zero-width U+FEFF marks has
a single pointer position. If the row ends in a hard break at the time of
the press, track both the position and that break until the drag first
selects a nonempty range. Small movements within the same boundary keep
this tracking active. During that interval, erasing the marks or writing
and replacing text leaves the position before the new text. Losing the
break ends the drag.

On a four-column, three-row page, write `A\r\n\uFEFF\r\nBC` and press on
row 2. Before moving the pointer, erase that row and write `WXYZ` from
column 1. Dragging to the right margin selects `WXYZ`. In a separate run,
also write `Q` before moving. The wrap replaces the hard break, so the
same movement selects nothing, with or without a display update before
`Q`. Moving to row 2 column 1 and sending CRLF immediately after `Q`
creates a new break. The drag still ends even when both operations
appear in one display update. Repeat with row 2 initially empty and on
both screens.

Once a selection forms, returning to the start does not resume tracking
the original break. For example, select `WX` and move back to the start
of row 2 with the button held. Appending `Q` now leaves the boundary before
`W` intact. Dragging to the right margin selects `WXYZ` again. Overwriting
`W` with `U` instead removes the boundary and ends the drag. Verify both
outcomes with and without a display update while `WX` is selected.

If either endpoint is lost, clear the selection and end the drag.
Further motion with the button held cannot start a new selection.
For example, press between A and B in `ABC`
and replace AB with 😀. Moving past C must leave nothing selected. Appending
an unrelated X instead lets the same motion select `BC`. Check both drag
directions and loss of either endpoint.

Pressing on a display-only row anchors the drag at the current end of the
text. On an 8 × 3 page write `ABC`, erase to the end of the page with a
blue background and reset SGR. Press on row 3, append X and refresh before
the first movement. Dragging back to just after A selects `BC`. If X
replaced C instead, the original endpoint disappeared and the drag ends.

When copying a mouse selection, include a zero-width U+FEFF only when its
position falls strictly between the selection endpoints. For `A` + U+FEFF +
`B`, selecting A alone copies `A`, selecting B alone copies `B`, and selecting
both copies `A` + U+FEFF + `B`. Verify the same clipboard text when dragging in
the opposite direction. Consecutive U+FEFF characters at the same position
follow the same rule, preserving their order and count inside the selection.
At a soft wrap, apply the rule to both sides of the boundary. On a
four-column page write `XYZA`, U+FEFF and `B`. Dragging from the start of A
to the start of B copies only `A`. Dragging from the end of A through B
copies only `B`. Selecting both includes U+FEFF. Repeat in reverse and
with marks placed at the start of the second row.

For `A` followed by U+FEFF and display-only rows, dragging between the
start of A and any of those rows copies only `A` in either direction.
If an explicit line break follows U+FEFF, both the mark and the break
are part of that selection.
With `A` + U+FEFF + `BC`, verify that searching for B and a highlight rule
matching B each highlight only the B cell. Its zero-based display column is 1
and its UTF-16 start offset in the captured row text is 2.

Show that row in two panes. Search for B without using Next or Previous.
Once both panes highlight B in yellow and the count reaches one, send CR,
EL 2 and the same text in a single update. The count stays at one and both
panes still highlight only B.
Close search and repeat the rewrite while a highlight rule matching B is
being evaluated. Its result must highlight only B in both panes.

On an 8-column, 3-row screen, repeat the rewrite with a blue background,
ED 0 and SGR reset immediately after C in the same update. The two extra
rows are for painting only. Rewrite the text again and reduce the height to
one row before restoring it to three. Adding or removing these display-only
rows preserves the search count and highlights on B. Check both completed
and pending highlight rules.

Expose UIA Text/TextRange selection, caret, visible ranges, and retained text
with stable content anchors and ordinary logical boundary positions. Alternate
mode exposes only its active content.

When output wraps from the previous line into an empty row, keep a
zero-length UIA range on that row immediately before the incoming text.
On a four-column normal screen, write `A\r\n\r\nBC`. Starting just after
`A`, write `123W` and widen to five columns. With or without a display
update before widening, expanding the original empty row's range to one
character returns `W`. A range on the hard break after that row still
contains the break after `W`. A drag begun on the empty row can select
`W` alone. A pane browsing from that row now shows `A123W` at the top.

When a pane [switches to a new session on reconnect](broadcast-and-split-views.md#shared-grid-and-independent-views),
clear the old selection, end any selection drag and collapse previously
held UIA ranges to the start of the new document.

For example, on a four-column normal screen, write `ABCDEFGHI` and hold
a UIA range on `I`. If the new session first displays `XYZ` in the same
pane, the held range is empty immediately before `X`. Expanding it to
one character returns `X`.

If an edit removes the start of a held range, [collapse the range](native-terminal-core.md)
at the current end of the preceding surviving input, skipping unwritten
gaps. For edits within a surviving logical line, search only that line.
If the starting line is deleted or the range starts on a break removed
by line deletion, search earlier lines and skip hard breaks. If the
search finds no input, use the nearest surviving boundary, preferring
the earlier one in a tie. On the alternate screen, if clipping and editing
are indistinguishable causes of the loss, prioritize the final display.
Reading may skip or repeat text in this case.

Stale ranges never read freed buffers. GetText(-1) returns
the complete requested range; a nonnegative maximum follows UIA's contract.
Reserve snapshot memory before copying; if unavailable, return an explicit
provider failure, never implicit truncation or invented pagination. Coalesce
text events, no default live
announcement of every incoming line, and no output-triggered focus change.

UIA range movement and expansion use row positions and the terminal snapshot's
stored character spans. A one-character move must work even when copying the
entire document would exceed the 64 MiB UIA snapshot budget. For `TextUnit.Line`,
each displayed terminal row is a line, including a row ending in a soft wrap.
A soft wrap introduces a navigation position without adding a character to the
text returned by UIA, copied to the clipboard, or searched. See
[Microsoft's UI Automation text units](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-uiautomationtextunits#line).

For an empty, unexpanded range, `Move(TextUnit.Line, -1)` and
`Move(TextUnit.Line, 1)` move the insertion point to the previous or next
line boundary, respectively. The document end counts as a boundary.
From between A and B in the single-line document `ABC`, moving back one
line lands before A and moving forward one line lands after C. In either
case the range stays empty.

For `TextUnit.Page`, group terminal rows from the start of the UIA document,
including scrollback. A page holds as many whole rows as fit in the pane,
with a minimum of one. Count soft-wrapped rows separately and exclude
display-only rows. The last page ends at the document end. Scrolling leaves
the page boundaries unchanged. Expansion and range movement use the page
containing the start of the range.

With 100 rows and room for 20 whole rows, display rows 81–100. From the
start of row 45, two successive calls to
[`MoveEndpointByUnit(Start, Page, -1)`](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationcore/nf-uiautomationcore-itextrangeprovider-moveendpointbyunit)
reach rows 41 and 21. Each returns `-1`. A request for two more pages back
reaches row 1 and returns `-1`. A further backward request returns `0`.

After an expanded line loses its text and the range collapses,
[`Move`](https://learn.microsoft.com/en-us/windows/win32/api/uiautomationcore/nf-uiautomationcore-itextrangeprovider-move)
moves the insertion point and leaves the range empty. For example, expand
the first line of `A` followed by CRLF and `B`. Overwrite A with X and
move forward one line. The range is empty at the start of B. Expanding
it to a line now returns `B`.

`FindText` can match part of a stored grapheme. For `e` followed by U+0301,
select a match for `e` and append X. The held range, selection and copied
text must still contain exactly `e`. Extending the original grapheme with
another combining mark instead invalidates the selection.

When a match disappears, [collapse the held range](native-terminal-core.md)
at a stored grapheme boundary. For example, hold a match on U+0301 alone
in an initial `e` followed by U+0301. Replace the text with 😀 using CR
and the emoji. Both boundaries are one UTF-16 unit from the former start.
Collapse before 😀 on either screen.

`FindText` searches within the requested range without copying that whole
range into a string. Preserve forward and backward searches, the caller's
case choice, matches spanning a soft wrap, and matches containing an explicit
line break. For a command that wraps across three terminal rows, verify that
line movement visits each row, search finds text across a wrap in either
direction, and `GetText` returns the original command. With a document whose
full text exceeds the copy budget, verify a one-character move and a search
for a short phrase alongside the explicit failure of a full-document read.

## Keyboard and mouse

Normal arrow keys send CSI A/B/C/D,
application arrows SS3 A/B/C/D; Home/End CSI 1~/4~; Insert/Delete/PgUp/PgDn
CSI 2~/3~/5~/6~; Shift+Tab CSI Z; F1-F4 SS3 P/Q/R/S; F5-F12 CSI
15~/17~/18~/19~/20~/21~/23~/24~. Numeric keypad sends ordinary characters;
application keypad uses SS3 p-q-r-s-t-u-v-w-x-y for digits 0-9, n for decimal,
M for Enter, j/k/m/o for multiply/plus/minus/divide. Plain Tab sends HT;
Escape sends ESC. Printable input follows the selected strict transmit codec.
Ctrl letters use ordinary ASCII C0 mappings; Alt printable input uses an ESC
prefix, except AltGr/IME text remains printable. Modified navigation/function
keys use CSI parameter 1 + Shift(1) + Alt(2) + Ctrl(4). Local commands take
priority. The terminal does not enable modifyOtherKeys or enhanced keyboard protocols.

Enter defaults to CR for SSH and serial and CRLF for Telnet. Backspace
defaults to DEL for SSH and Telnet and BS for serial. Local echo is off for
SSH. Telnet follows the remote echo option by default and can disable local
echo. Serial defaults to off and also supports on.
Ctrl+Shift+C/V are local copy/paste. Ctrl+C/V remain remote input.
Each connection defaults to sending eligible mouse input when the host requests
tracking. While the host requests tracking, the tab context menu offers one action to switch
between **Use the mouse in TabTty** and **Send mouse input to the host**. The
choice covers clicks, drags, pointer motion, and the wheel across the tab's panes
and resets on reconnect. A pane's local context menu also offers **Send mouse
input to the host** when the host requests tracking and the choice is TabTty.
With local routing, right-click opens the local menu and the wheel scrolls any
available local history. Scrollbars and retained-output browsing stay local.

When the host requests mouse tracking, the status bar shows the active pane's
mouse destination. Each time mouse routing switches to the host, show a brief
non-interactive message once the active pane is visible. The message explains
how to change routing from the tab context menu. Keep keyboard focus on its
current target.
Menu-based zoom has no new Ctrl+wheel binding.

Mouse 9 sends presses only; 1000 adds release/wheel; 1002 adds drag motion;
1003 adds all cell motion. Latest enabled tracking mode wins; disabling it
leaves tracking off. 1006 chooses SGR format and never enables tracking alone.
Classic reports are CSI M plus encoded button/x/y with one-based coordinates
from 1 through 223 on each axis. SGR is CSI <button;x;y M, with m for release. Add standard Shift/Alt/Ctrl
bits 4/8/16, motion 32, wheel 64/65. Coalesce motion within one cell. Shift is
a mouse report modifier. Preserve matching releases for presses already sent
when routing changes. Cancel a remote gesture on protocol mode or generation
change and send releases only within the matching mode and generation.
Reports use cell coordinates in the classic or SGR format.

Single-session, broadcast and AI input share one rule for in-grid coordinates.
Skip a press, motion or wheel event if the target's format cannot represent its
row or column. A skipped press creates no matching release. If an earlier press
was sent and its generation still permits release, bound the release to the
current grid and format when the button is released. Skipped motion alone
does not end a drag.

For example, on a 300-column grid, a classic press at column 224 sends no
bytes. A press at 223, motion to 224 and button-up there sends one press and
one release, both at 223. An SGR target receives column 224 when its tracking
mode supports the event. Check the same limit on rows. Rust determines whether
each target can report the event and produces its bytes and effective coordinates
from the same grid, mode and generation. C# tracks the recipients of each press
and orders submission. See the [broadcast contract](broadcast-and-split-views.md)
for out-of-grid dragging, capture and same-session pane coordinates.

## Encoding providers

The editor and profile validator support 47 identities. Profile validation
rejects unsupported encoding identifiers. Win32 strict conversion defines the supported Windows/OEM
code pages and KOI8-R. Undefined printable units yield U+FFFD on receive.
CP932 A0, FD, FE and FF are undefined as standalone bytes. Strict send
preflight checks that the library's output decodes to the exact original text.

Windows ICU supplies ISO-8859-10/11/14, EUC-JP and JIS. EUC-JP uses
`euc-jp-2007` for the ASCII, SS2 kana and two-byte repertoire. A well-shaped
EUC SS3 unit yields one U+FFFD. ICU selects the byte mapping for each accepted
character, including U+FF5E as A1 C1 and U+2460 as AD A1.

JIS uses ICU's Japanese ISO-2022 converters. Each direction's kana setting
selects ICU version 3 for SO/SI or version 4 for eight-bit kana. ICU owns
Roman and Kanji designations, repertoire selection, and transmit closure.
Profiles require `kanjiIn` and `kanjiOut`. Neither value affects conversion.
The JIS codec keeps receive state independent
per source across chunks. TabTty routes VT controls to the terminal parser.
The CP932 receive SO/SI option remains a terminal wire interpretation that
routes the invoked kana bytes to the CP932 converter.

For legacy multibyte decoding, a well-shaped undefined/unsupported unit consumes
its whole unit and produces one U+FFFD. On an invalid continuation, replace
the pending prefix once and reprocess the offending byte as a new start/control.
At EOF replace one pending character prefix once; chunk end is not EOF. Thus
EUC 8F A1 A1 -> one replacement; 8F A1 0A -> replacement then LF. An unfinished
charset/VT designation is an incomplete control, not a printable character.
UTF-8 uses maximal-subpart replacement: E3 81 1B -> replacement then ESC;
C0 AF -> two replacements. Single-byte undefined positions produce one
replacement. Strict preflight checks all outgoing units. Rejected input
leaves the live encoder state unchanged.

The profile selects the receive and transmit encodings explicitly.
Neither direction supports automatic detection or UTF-16. The
[log file encoding](session-and-recording.md#log-file-encoding) is independent
of both directions and leaves source decoding and VT interpretation unchanged.

## Verification and sources

Verify aliases and resets, full-screen paging, live updates and editing,
all codec chunk splits, malformed-to-C0 resynchronization, exact Roman four-
character round trips, extension duplicates, unsupported repertoires, emoji/
combining/edge edits/reflow, all key/mouse modes, IME once-only commit, and
Narrator workflows in English and Japanese. See [verification status](implementation-status.md).

The [codec reference](../drafts/terminal-codec-consultation.md) describes
the mapping policy. Sources for conversion and segmentation include
[Windows ICU](https://learn.microsoft.com/en-us/windows/win32/intl/international-components-for-unicode--icu-),
[RFC 1468](https://www.rfc-editor.org/rfc/rfc1468.html),
[Microsoft CP932 map](https://www.unicode.org/Public/MAPPINGS/VENDORS/MICSFT/WINDOWS/CP932.TXT),
[Microsoft EUC-JP](https://source.dot.net/System.Text.Encoding.CodePages/System/Text/EUCJPEncoding.cs.html),
[Unicode 17](https://www.unicode.org/versions/Unicode17.0.0/core-spec/chapter-3/),
[UAX29 rev47](https://www.unicode.org/reports/tr29/tr29-47.html),
[UAX11 rev44](https://www.unicode.org/reports/tr11/tr11-44.html),
[UTS51 rev29](https://www.unicode.org/reports/tr51/tr51-29.html).
Cell-width adaptations and internal limits are TabTty decisions, not claims
that those standards define every terminal-cell behavior.
