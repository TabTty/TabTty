# Recording responsibilities and data flow

[Japanese](recording-implementation-handoff-ja-jp.md) · [Design decision](../adr/0012-record-payload-text-and-display-results.md)

## Responsibilities and entry points

| Owner | Responsibility | Current entry points |
| --- | --- | --- |
| Rust session and Raw | Order reception and recording boundaries for all formats. Select Raw bytes after protocol processing and before decoding. Deliver the exact payload in receive order through the managed adapter, including remote echo and excluding local echo. | [Native ABI](../../src/TabTty.Terminal/src/lib.rs) · [TerminalRecordings.cs](../../src/TabTty.Core/TerminalRecordings.cs) |
| Rust Text | Copy the resolved characters and control markers into the Text buffer in receive order. Use the same eligible bytes as Raw. Track partial units and their byte eligibility without duplicating the decoder or parser. | [Native ABI](../../src/TabTty.Terminal/src/lib.rs) · [Text operation conversion table](../specification/text-log-format.md) |
| Rust Terminal | Handle normal-screen writes, erasures, moves and retirement, and alternate-screen switches, when the terminal applies them to the display. Include enabled local echo. | [Screen model](../../src/TabTty.Terminal/src/model.rs) · [History](../../src/TabTty.Terminal/src/history.rs) · [Reflow](../../src/TabTty.Terminal/src/reflow.rs) |
| C# profile and files | Resolve settings and selected formats at connection start. Check append targets, prepare files, queue the Rust output for its part and handle file encoding, writes, durability, close, failures and retries. | [RecordingSettings.cs](../../src/TabTty.Core/RecordingSettings.cs) · [RecordingLifecycle.cs](../../src/TabTty.Core/RecordingLifecycle.cs) · [SessionRecording.cs](../../src/TabTty.Core/SessionRecording.cs) · [Session and recording](../specification/session-and-recording.md) |

Snapshot the [profile](../../src/TabTty.Core/ConnectionProfile.cs) settings
at connection start. The [single terminal model](../specification/native-terminal-core.md#one-terminal-model-per-session)
uses `tc_part_begin` and `tc_part_end` to apply one recording interval to
all selected formats. Before an orderly cutoff with Text or Terminal,
the adapter calls `tc_part_end_required` and follows the
[recording operation results](../specification/native-terminal-core.md#recording-operation-interface).
`tc_receive_plan` associates eligible Raw bytes with
the part before display processing.

## 1. Produce Text from received bytes

Rust resolves the character set and encodes each ordinary received scalar
into UTF-16 once. Text and the display use the same code units in their
own buffers. Text takes eligible units before edits and storage limits.
Extending a grapheme reuses the stored prefix. Terminal reads retained
units from the display. Enabling either log adds no UTF-16 conversions for
ordinary text.

Emit TAB, CR and LF as received. Use the specified `!![[…]]!!` markers for color, formatting, cursor operations, REP and other controls. Preserve omitted arguments, leading zeroes and separators. Escape a literal `!![[` in ordinary text. Use `UNK` for a complete unknown operation, `BAD` for invalid character bytes and `FRG` for a partial unit. Account for each original byte once. Continue parsing across reads and ordinary flushes. Preserve arrival order when SSH sources interleave. Finalize remaining eligible fragments once at pause, EOF or another interval end. The display's grapheme storage limit does not apply to received Text.

For example, receive UTF-8 `C3` while paused and `A9 0A` after resume. The Raw payload is `A9 0A`, and Text emits `!![[FRG:hex=A9]]!!\n`. The normal screen displays `é` after resume. At LF, Terminal emits `E9 00 0A 00` at the ABI. The file body is `E9 00 0A 00` in UTF-16 LE or `C3 A9 0A` in UTF-8. In this example, `\n` denotes an actual LF.

## 2. Track unwritten content on the normal screen

Written state follows content through moves, splits and reflow. Overwriting a character makes the write unwritten even when the spelling stays the same. Discard unwritten content removed by erasure or explicit deletion. Appending a combining character while recording makes the entire updated grapheme retained on the display eligible. Mark only content accepted into the output as written.

To determine which content is inside the window, lay out normal history and screen rows at the current shared grid width. Take the last grid-height physical rows, including blank rows. Use this range while panes are split, a pane is browsing history or the tab is hidden. Apply the following capture rules. [Terminal specification](../specification/terminal-log-format.md)

| Trigger | When to decide | What to emit |
| --- | --- | --- |
| Eligible LF | At each normal-screen LF | Emit all unwritten content, then LF or the CRLF paired with the immediately preceding CR. Emit the line ending even when the body is empty. |
| Unwritten content retires beyond retention | Immediately before displacement, including the retiring portions in the decision | If all unwritten content is inside, emit all of it. If any is outside, emit all unwritten content outside and all retiring unwritten content. Retirement of written content alone does not trigger capture. |
| A positive threshold is exceeded | Immediately after updating content or its placement | If all unwritten content is inside, emit all of it. If any is outside, emit only the outside unwritten portions. Keep the inside portions pending and reevaluate on the next actual update. |
| Orderly pause, interval end or alternate-screen entry | Before closing the interval or switching screens | Emit all unwritten content once without adding a trailing newline. A standalone CR and an ordinary file flush do not trigger screen capture. |

If the same operation causes retirement and exceeds the threshold, combine the portions selected at the two decision points and emit them once in display order. In S20, retirement selects A and H, and the threshold selects H and B. The write emits `A\r\nH\r\nB`, and the subsequent stop emits `\r\nC界`. If LF also displaces content, emit the eligible body and the received line ending once each. Join soft wraps without a newline and insert CRLF when independent row bodies would otherwise run together. Skip written characters without padding their positions. Preserve explicit spaces, necessary interior gaps and intact TABs.

The optional profile field `logging.terminalUnwrittenCellThreshold` takes a nonnegative integer. Its default is 10,240 when omitted, and 0 disables it. Read the setting at connection start. Changes apply on the next connection. The trigger applies when the occupied unwritten cells across history and the normal screen **exceed** the setting. A wide character counts as two cells and a TAB counts its occupied span. A standalone zero-width mark counts as zero cells and remains eligible for output.

## 3. Handle screen switches, recording intervals and files

- On the alternate screen, intermediate LF and threshold crossings do not trigger capture. At exit while recording or an orderly recording stop, save the whole current screen once. Exit while stopped emits zero bytes. If recording resumes before exit, resume emits nothing. The next exit or stop saves the whole screen, including edits made while paused. Restore the normal screen with its previous written state.
- Rust returns Text and Terminal bodies in UTF-16 LE without adding a BOM and reports lengths in bytes. Each effect admits up to 512 KiB for Text and 256 KiB for Terminal. C# copies complete scalars into owned chunks and queues them for the asynchronous writer.
- The writer applies the profile's [log file encoding](../specification/session-and-recording.md#log-file-encoding) to both bodies. It writes their bytes directly for `utf-16le` (default) or converts them to UTF-8 for `utf-8`. Queue accounting covers retained input and conversion storage. File offsets advance by actual bytes written.
- C# checks all selected nonempty Text and Terminal append targets before any file write. Preparation adds `FF FE` once to each empty UTF-16 LE file. UTF-8 adds no BOM. A preparation failure or a format's first payload write failure fails the connection. A later write failure in that format stops the recording group and keeps the connection active.
- For example, suppose Raw's first payload succeeds and the recording queue fills while an already-issued first Text payload write is pending. Stop recording at that point and keep the connection active. If that Text write reports failure within the deadline, disconnect because the original part's first payload failed. If it succeeds, keep the connection active. The part remains incomplete in either case.
- At an orderly interval end, emit the eligible tail once. On recording admission or writer failure, abort unsubmitted content and treat the recording as incomplete. Distinguish bytes accepted for writing from bytes made durable on disk. Overlapping pause, EOF and close must not submit the tail twice. [Recording lifecycle](../specification/session-and-recording.md)

## Verification

1. At the public ABI, check the expected bytes for all [Text examples](../specification/text-log-format.md#exact-acceptance-examples), including the character set and cursor cases, 57 basic Terminal examples and 42 additional Terminal examples. Account for every terminal operation from setup through cutoff, including zero-byte stages. Construct the expected bytes independently from the specifications.
2. In file integration tests, cover recording off and all seven nonempty combinations of the three formats under both encoding settings. During and after a split CSI sequence, verify that the C# writer completes a flush for each updated format. Compare the file bytes separately. A second ordinary flush without new input may coalesce and must add zero bytes. Cancel Terminal preparation and immediately reopen each created file exclusively. Check the BOM and payload bytes on creation, overwrite and append. Before changing any file contents, reject Text or Terminal appends on an encoding mismatch, an incomplete final character or a read failure. Exercise first-payload and subsequent failures per format, pause and resume, and retry. [Desktop acceptance item 13](../specification/desktop-acceptance-inventory.md)
3. Assess correctness and performance separately. Record work, allocations and elapsed time for small edits, retirement and reflow with a large retained history. See the [review checklist](text-log-format-reviewer-handoff.md).
