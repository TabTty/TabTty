# Text receive-log format

[日本語](text-log-format-ja-jp.md) · [Recording formats](../adr/0012-record-payload-text-and-display-results.md)

Text records the received characters and operations on both screens in
arrival order. A received BS remains visible as `!![[BS]]!!` even when the
next character overwrites the preceding one. Use [Terminal](terminal-log-format.md)
to capture the displayed result.

[Raw and Text](session-and-recording.md#receive-and-display-operations)
share the same byte-level eligibility. Both exclude local echo,
locally generated diagnostics, authentication/protocol exchanges and SFTP data.
Remote echo is received data.
The source decoder consumes an uninterrupted initial UTF-8 signature,
including across reads and ordinary flushes. If Text already emitted part of
that signature as FRG at an interval boundary or to preserve source order,
emit its remaining eligible bytes as FRG. The source decoder can still
recognize the complete signature for that source. No received
character is omitted because of a screen/grapheme storage limit. Text is not
byte-for-byte Raw, a screen dump, or a replay guarantee.

Rust emits the Text payload in UTF-16 LE without adding a BOM. The C# writer
saves it using the profile's [log file encoding](session-and-recording.md#log-file-encoding),
shared with Terminal. The default is UTF-16 LE with a BOM on an empty file.
UTF-8 adds no BOM. These choices leave the receive decoder, the marker
spellings and the original bytes represented by hex fields unchanged.

## Envelope and ordinary text

An operation marker is `!![[NAME]]!!` or `!![[NAME:arguments]]!!`.
`NAME` consists of two or three uppercase ASCII letters. The delimiters are
literal printable ASCII.

For each eligible ordinary received character, Text uses the same Unicode
character that the terminal resolves for display, before any screen edits
or storage limits. Under [DEC special graphics](terminal-and-encodings.md#terminal-character-sets-and-saved-cursors),
`q` becomes `─` (U+2500). A local echo operation on Telnet or serial can
change this interpretation for later received characters without adding
its own text or marker.

Emit characters in receive order. TAB, CR and LF are
preserved exactly, including standalone CR and LF and CRLF across receives.
Do not expand TAB, add local-wrap newlines, or apply a received edit to earlier
Text output. REP is an operation marker, not repeated generated text.
One received operation produces one marker unless a boundary requires fragments.
Do not combine repeated operations, cancel inverse operations, or normalize
aliases, counts, omitted fields, zeroes or leading zeroes.

Escape every nonoverlapping occurrence of ordinary text `!![[`, scanning left
to right, as `!![[!![[]]!!`. This is one special literal-prefix marker with
body `!![[`; it is not nested syntax. Generated markers are never escaped again.
Ordinary `<BS>`, `]]!!`, quotes and backslashes need no other escaping outside
markers. A reader recognizes the literal-prefix marker before the NAME grammar.

Keep a trailing ordinary-text prefix candidate `!`, `!!` or `!![` pending
across ordinary receive calls/flushes. On interval end, emit only that suffix
as FRG of its original bytes. This prevents appended intervals from accidentally
forming an operation marker. Detect prefix collisions in the combined emitted
ordinary text, including adjacent text from different receive sources.

## Arguments and exact spellings

For numeric controls, the outer colon separates NAME from the received argument
spelling. Preserve the original parameter text, including `;`, subparameter
`:`, private prefixes such as `?`, empty fields and leading zeroes. Omit the
outer colon when there were no parameters. Do not replace a requested count
with a clipped cursor displacement or a parser's saturated integer value.
Position parameters remain in received row/column order; do not resolve origin
mode, margins or omitted/default coordinates into computed positions.

Examples include `!![[CUF]]!!`, `!![[CUF:0]]!!`, `!![[CUF:003]]!!`,
`!![[CUP:;34]]!!`, `!![[CUP:0012;0034]]!!`, `!![[SM:?1049]]!!`,
`!![[SGR:38:2::255:0:0]]!!`. Keep the received decimal spelling of each numeral.

Quote arbitrary decoded string arguments with ASCII double quotes. Escape
`"` as `\"`, backslash as `\\`, CR/LF/TAB as `\r`/`\n`/`\t`, and square
brackets as `\u005B`/`\u005D`. Other C0/C1 controls inside a string use
`\uXXXX` with uppercase hexadecimal digits. Leave other Unicode characters
unchanged. These escapes apply inside string arguments, not to ordinary Text.
They prevent a payload from closing or nesting a marker. Preserve all accepted
payload content; do not truncate a title, URL, clipboard payload or hex field
for readability. Representing an operation does not authorize its external effect.

Hex fields use `hex=` followed by pairs of uppercase hexadecimal digits with
no spaces. They retain original eligible bytes before decoding; do not encode
replacement characters back to bytes and call those the original input.

## Operation conversion table

In the tables, ESC means received byte 1B, CSI means ESC followed by `[`, and
`p` is the exact received parameter spelling. Insert `:p` only when nonempty.
`q(s)` means the quoted/escaped representation of string `s` above. Match a
complete private/parameter/intermediate/final form, not merely its last byte.
An unsupported value in an otherwise recognized command is still retained;
display execution policy does not decide whether Text records it.

### Single controls

| Received input | Text representation |
| --- | --- |
| TAB (09), LF (0A), CR (0D) outside a string payload | The same character |
| 00/01/02/03/04/05/06 | `NUL` / `SOH` / `STX` / `ETX` / `EOT` / `ENQ` / `ACK` markers |
| 07/08/0B/0C/0E/0F | `BEL` / `BS` / `VT` / `FF` / `SO` / `SI` markers |
| 10/15/16/17/18/19/1A | `DLE` / `NAK` / `SYN` / `ETB` / `CAN` / `EM` / `SUB` markers |
| 11/12/13/14 (DC1-DC4) | `!![[CTL:hex=11]]!!` through `!![[CTL:hex=14]]!!`; CTL keeps NAME alphabetic |
| 1C/1D/1E/1F/7F | `FS` / `GS` / `RS` / `US` / `DEL` markers |
| ESC starting a sequence | Part of that sequence; not also a standalone ESC marker |
| Decoded unsupported C1 control | CTL with its original encoded bytes; do not execute it as a seven-bit VT spelling |

Every named single-control entry expands to `!![[NAME]]!!`. A BEL terminating
OSC belongs to the string marker's `end=BEL`, not to a second BEL marker.
CAN/SUB cancelling a sequence follows its FRG and is emitted once as CAN/SUB.

### CSI commands

| Recognized received form | NAME or complete representation |
| --- | --- |
| CSI p A / B / C / D | CUU / CUD / CUF / CUB |
| CSI p E / F | CNL / CPL |
| CSI p G / backtick / d | CHA / HPA / VPA; keep G and backtick distinct |
| CSI p H / f | CUP / HVP; keep both spellings distinct |
| CSI p @ / P / X | ICH / DCH / ECH |
| CSI p L / M | IL / DL |
| CSI p J / K | ED / EL |
| CSI p S / T | SU / SD |
| CSI p I / Z / g | CHT / CBT / TBC |
| CSI p b | REP; do not expand it into characters |
| CSI p m | SGR, including all received color/style parameters |
| CSI p h / l, including recognized `?` private forms | SM / RM; preserve `?` in p, including screen/input/cursor-visibility modes |
| CSI p c / n, including recognized private query forms | DA / DSR; replies generated locally are not received Text |
| CSI p r / s / u; CSI p SP q; CSI ! p | Generic `!![[CSI:q(s)]]!!`, where s is the complete received body after ESC `[`, including final and intermediates |
| Any other complete unrecognized form | UNK with the entire original sequence's bytes |

Parameterless CSI s and CSI u share the active screen's full saved cursor
with ESC 7/8 and mode 1048. Text keeps `!![[CSI:"s"]]!!` and `!![[CSI:"u"]]!!`.
Mode 1049 uses the same per-screen saves and keeps its SM/RM markers.
Cursor style CSI 5 SP q is `!![[CSI:"5 q"]]!!`. Soft reset
(DECSTR) is `!![[CSI:"!p"]]!!` and RIS is `!![[ESC:"c"]]!!`.
The generic form keeps long standard names within the two/three-letter
NAME rule without collapsing distinct source spellings. It does not turn an
unrecognized private prefix into a known operation.

### ESC and string commands

| Recognized received form | Text representation |
| --- | --- |
| ESC 7 / 8 / D / E / M / H / = / > / c | `!![[ESC:q(s)]]!!`, where s is the received suffix after ESC |
| Terminal character set designation, including ESC ( or ESC ) followed by its designator | ESC with the entire received suffix |
| Complete codec-owned designation | ESC with its received designation suffix; retain the operation as well as interpreting subsequent text |
| OSC with numeric selector followed by `;` and payload | `!![[OSC:selector,q(payload),end=BEL]]!!` or `end=ST`; preserve selector spelling and all payload after the first separator |
| Other complete OSC body | `!![[OSC:q(body),end=BEL]]!!` or `end=ST` |
| Complete DCS / SOS / PM / APC | Corresponding NAME with `q(body),end=ST`; retain the whole body, including any DCS header |
| Other complete unrecognized ESC sequence | UNK with original bytes |

Examples: ESC 7 -> `!![[ESC:"7"]]!!`; OSC 0;title BEL ->
`!![[OSC:0,"title",end=BEL]]!!`; OSC 8 parameters and URL stay in the quoted
payload, and the subsequent visible label stays ordinary text. BEL and ESC
backslash (ST) endings remain distinct. Representations of received queries,
title/clipboard/window controls do not execute those effects or add responses.

String payloads are decoded with the applicable source codec. If a payload
contains an undecodable byte span, preserve surrounding eligible sequence
bytes as FRG and that span as BAD, in order, instead of also emitting a complete
string marker containing a replacement character. A control interrupted by an
independently emitted control uses the same non-duplication principle.

### Unknown, invalid and partial input

| Condition | Representation |
| --- | --- |
| Complete unrecognized control | `!![[UNK:hex=...]]!!` |
| Invalid encoded character bytes | `!![[BAD:hex=...]]!!`; a genuinely received U+FFFD remains ordinary U+FFFD |
| Incomplete/cancelled control or character; interval/source-order fragment | `!![[FRG:hex=...]]!!` |
| Ordinary-text delimiter prefix candidate at interval end | FRG of only the pending suffix's original bytes |

Byte spans partition the eligible input: no byte appears both in a fragment and
in a later complete marker. Do not emit empty FRG/BAD markers. Follow the
codec's invalid-span recovery boundary, independent of receive chunking.
For a cancellation, the cancelling CAN/SUB is outside the preceding FRG; a new
ESC belongs to its new sequence, not to both sequences. A completed sequence
already represented in fragments is not later re-emitted under its mnemonic.

When a decoded scalar at or above U+00A0 cancels an unfinished ESC (including
intermediate bytes) or CSI, emit the eligible control prefix as FRG. In the
same uninterrupted part, record the scalar once as ordinary Text, including
a literal U+FFFD. Record an invalid span as BAD instead. Keep the existing
fragment rules across recording parts, source changes and EOF. Raw preserves
the original bytes. The [terminal](terminal-and-encodings.md) consumes the
scalar without displaying it or including it in macro matches.

## Recording boundaries and ordering

Text interval eligibility is byte-based, at the same accepted terminal-payload
boundary as Raw. Decoding, VT parsing and character set changes continue
through pauses. Include only bytes admitted during recording. Do not reintroduce
pre-start/paused bytes to complete a readable marker, and do not omit an eligible
suffix merely because its prefix belonged to another interval.

| Event | Required Text behavior |
| --- | --- |
| Ordinary receive split | Keep partial characters/controls and delimiter candidates; the final concatenated bytes must not depend on chunk size |
| Ordinary file flush | Write ready converted output; retain incomplete units. Do not create a FRG or insert separators merely because flush was called |
| Pause/stop or final receive cutoff/EOF | Finish eligible ready text; emit remaining partial bytes and delimiter candidates once as FRG; no synthetic LF/EOF/stop marker |
| Resume/retry | Admit every newly eligible byte immediately. Represent the eligible continuation of an earlier partial unit as FRG until that unit ends; never dump retained screen lines |
| Cancellation or interruption by a separately recorded control | Emit preceding partial bytes as FRG, then the new control, then any continuation as fragments; preserve order |
| Another SSH source arrives while the first has a partial unit | Emit the first pending bytes as FRG before the intervening source; subsequent continuation remains fragments, never uses the other source's bytes |
| Screen switch, resize, scroll or retirement | No generated Text snapshot/newline. Record received operations only; a local resize itself is not received input |

On a partial unit spanning sources/events, coalesce adjacent fragment bytes
from the same unit until completion or the next semantic boundary. Receive-call
boundaries and flushes alone must not change fragmentation. Ordinary ready text
from multiple sources is escaped as one ordered output stream; a source switch
alone does not require fragmenting the short literal-prefix lookahead.

Apply the parser and recording limits and the I/O failure rules. Do not
truncate Text for readability. Resource admission accounts for
pending state and the UTF-16 LE size of escaped text and hex fields.
For example, `!![[BS]]!!` takes 20 payload bytes even when it occupies
10 bytes in a UTF-8 file. Report failures and mark the log incomplete.
Repeated EOF/close must not repeat a tail.

## Exact acceptance examples

In input descriptions, `<ESC>`, `<BS>`, `<CR>`, `<LF>`, `<TAB>` and `<FF>`
denote control bytes. The output column gives characters. Outside quoted
marker arguments, `\r`, `\n` and `\t` stand for actual CR, LF and TAB.
`0` means zero payload bytes. For each example, check the UTF-16 LE bytes
from Rust and the saved bytes for each file encoding. Count any BOM added
during file preparation separately.

| Input or ordered operations | Exact Text result |
| --- | --- |
| `KY<BS>X<BS>Y<CR><LF>` | `KY!![[BS]]!!X!![[BS]]!!Y\r\n` |
| `<ESC>[31mR<ESC>[0m` | `!![[SGR:31]]!!R!![[SGR:0]]!!` |
| `<TAB><CR>X<LF><FF>` | `\t\rX\n!![[FF]]!!` |
| `<ESC>[C`, `<ESC>[0C`, `<ESC>[003C` in that order | `!![[CUF]]!!!![[CUF:0]]!!!![[CUF:003]]!!` |
| `<ESC>[;34H` | `!![[CUP:;34]]!!` |
| Literal `!![[BS]]!!X` | `!![[!![[]]!!BS]]!!X` |
| Literal `abc!!`, then stop | `abc!![[FRG:hex=2121]]!!` |
| `<ESC>[`, ordinary flush, then `31m`, flush twice | First flush `0`; then `!![[SGR:31]]!!`; final flush `0` |
| `<ESC>[`, stop; resume, then `31m` | Old interval `!![[FRG:hex=1B5B]]!!`; new interval `!![[FRG:hex=33316D]]!!` |
| Source A `<ESC>[`, source B `ERROR`, source A `31m` | `!![[FRG:hex=1B5B]]!!ERROR!![[FRG:hex=33316D]]!!` |
| `<ESC>[31`, then CAN | `!![[FRG:hex=1B5B3331]]!!!![[CAN]]!!` |
| Invalid UTF-8 byte FF, then valid UTF-8 U+FFFD | `!![[BAD:hex=FF]]!!` followed by U+FFFD (`FD FF` in UTF-16 LE, `EF BF BD` in UTF-8) |
| OSC 0;`a]]!!b` BEL | `!![[OSC:0,"a\u005D\u005D!!b",end=BEL]]!!` |
| Received U+001F | `!![[US]]!!` |
| Complete unknown `<ESC>[999z` | `!![[UNK:hex=1B5B3939397A]]!!` |
| Literal `!![[BS]]!!`, ordinary flush, EOF, close | Receive `!![[!![[]]!!BS]]`, flush `0`, EOF `!![[FRG:hex=2121]]!!`, close `0` |
| UTF-8 source start `EF`, ordinary flush, same source `BB BF` | `0` at each step |
| UTF-8 source A start `EF`, source B `X`, A `BB BF` | `0`, then `!![[FRG:hex=EF]]!!X`, then `!![[FRG:hex=BBBF]]!!` |
| `<ESC>[3`, then UTF-8 `あmZ` | `0`, then `!![[FRG:hex=1B5B33]]!!あmZ` |
| Paused UTF-8 byte `C3`, resume, receive `A9 0A` | `0` while paused and on resume, then `!![[FRG:hex=A9]]!!\n` |
| Paused UTF-8 `は`, resume, receive combining U+3099 and LF | `0` while paused and on resume, then U+3099 and LF (`99 30 0A 00` in UTF-16 LE, `E3 82 99 0A` in UTF-8) |

If a UTF-8 source starts with `EF BB BF EF BB BF`, the decoder consumes
the first signature. The second U+FEFF is content. Rust emits `FF FE`.
An initially empty file contains `FF FE FF FE` in UTF-16 LE or `EF BB BF`
in UTF-8. Preserve that content when appending another part.

### Character set and cursor acceptance cases

Start each case with UTF-8 reception and the default character sets. Echo denotes a
local echo operation on Telnet or serial. All other input is received.
The bytes for `─` are `00 25` in UTF-16 LE and `E2 94 80` in UTF-8.

| Ordered input | Exact Text result |
| --- | --- |
| `<ESC>(0`, echo `q`, receive `q` | `!![[ESC:"(0"]]!!─` |
| Echo `<ESC>(0`, receive `q` | `─` |
| SSH DATA `<ESC>(0`, stderr `q`, DATA `q` | `!![[ESC:"(0"]]!!q─` |
| `<ESC>(`, pause, resume, `0q` | First part `!![[FRG:hex=1B28]]!!`, next part `!![[FRG:hex=30]]!!─` |
| `<ESC>(0<ESC>7<ESC>(B<ESC>[uq` | `!![[ESC:"(0"]]!!!![[ESC:"7"]]!!!![[ESC:"(B"]]!!!![[CSI:"u"]]!!─` |
| `<ESC>(0<ESC>[s<ESC>[!p<ESC>8q` | `!![[ESC:"(0"]]!!!![[CSI:"s"]]!!!![[CSI:"!p"]]!!!![[ESC:"8"]]!!q` |
| `<ESC>(0q<ESC>cq` | `!![[ESC:"(0"]]!!─!![[ESC:"c"]]!!q` |

### Checks for all examples

After output has been produced, another ordinary flush without input is 0.
This does not mean a flush must emit an incomplete unit. For every example,
assert each receive/boundary output as well as concatenation and the final two
flushes; do not discard preparation output. Exercise all byte splits, empty
receives, long payloads, prefix/suffix collisions, source interleaving, pause
inside strings/UTF sequences, and EOF/close races. Compare the bytes
against expectations derived independently from the tables.

An overwrite and its inverse remain two received operations. A local resize
alone yields no Text bytes. Received erase, ICH and DCH commands remain
recorded even when they affect no cells. See the [recording checks](../drafts/recording-implementation-verification.md).
