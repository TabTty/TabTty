# Implementation handoff for Raw, Text and Terminal recording

The specifications and acceptance criteria for the new formats are settled. Implementation starts on a separate request. Closing the parent issue requires runtime evidence against the new specifications. [#271](https://github.com/TabTty/TabTty/issues/271) · [Japanese](recording-implementation-handoff-ja-jp.md)

## Responsibilities and entry points

| Owner | Behavior to implement | Current entry points |
| --- | --- | --- |
| Rust session and Raw | Order reception and recording boundaries for all formats. Select Raw bytes after protocol processing and before decoding. Deliver the exact payload in receive order through the managed adapter, including remote echo and excluding local echo. | [Native ABI](../../src/TabTty.Terminal/src/lib.rs) · [TerminalRecordings.cs](../../src/TabTty.Core/TerminalRecordings.cs) · [#299](https://github.com/TabTty/TabTty/issues/299) |
| Rust Text | Convert received characters and control operations to UTF-8 in order, using the same eligible input as Raw. Track decoding and parser state per source and the recording eligibility of each byte. | [Native ABI](../../src/TabTty.Terminal/src/lib.rs) · [Text operation conversion table](../specification/text-log-format.md) |
| Rust Terminal | Handle normal-screen writes, erasures, moves and retirement, and alternate-screen switches, when the terminal applies them to the display. Include enabled local echo. | [Screen model](../../src/TabTty.Terminal/src/model.rs) · [History](../../src/TabTty.Terminal/src/history.rs) · [Reflow](../../src/TabTty.Terminal/src/reflow.rs) |
| C# profile and files | Resolve settings and selected formats at connection start. Prepare recording parts, enqueue the Rust output for the matching part and handle the Terminal BOM, writes, durability, close, failures and retries. | [RecordingSettings.cs](../../src/TabTty.Core/RecordingSettings.cs) · [RecordingLifecycle.cs](../../src/TabTty.Core/RecordingLifecycle.cs) · [SessionRecording.cs](../../src/TabTty.Core/SessionRecording.cs) · [Session and recording](../specification/session-and-recording.md) |

The existing edited-row comparisons and VT operation stream implement the previous formats. When migrating tests, retain applicable checks for receive order, resource limits and file ownership. Derive the expected output for each format from its specification. The sections below suggest an implementation order and leave the internal data structures open. [Responsibility boundaries in ADR 0007](../adr/0007-complete-terminal-processing-in-rust.md)

Start tracing the current code at `TerminalRecordings.Receive` and Rust's `tc_feed`. The old Text row output runs through `flush_normal_text`, `record_line_feed` and `retire`. The old Terminal operation output runs through `operation_scalar` and `operation_bytes`. Also check how saved profile fields reach the settings used at connection start. [Connection profile](../../src/TabTty.Core/ConnectionProfile.cs)

## 1. Produce Text from received bytes

Emit TAB, CR and LF as received. Use the specified `!![[…]]!!` markers for color, formatting, cursor operations, REP and other controls. Preserve omitted arguments, leading zeroes and separators. Escape a literal `!![[` in ordinary text. Use `UNK` for a complete unknown operation, `BAD` for invalid character bytes and `FRG` for a partial unit. Account for each original byte once. Continue parsing across reads and ordinary flushes. Preserve arrival order when SSH sources interleave. Finalize remaining eligible fragments once at pause, EOF or another interval end. The display's grapheme storage limit does not apply to received Text.

For example, receive UTF-8 `C3` while paused and `A9 0A` after resume. The Raw payload is `A9 0A`, and Text emits `!![[FRG:hex=A9]]!!\n`. On the normal screen, Terminal writes `é` to the display after resume and emits the payload `E9 00 0A 00` at LF. In this example, `\n` denotes an actual LF.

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
- Write Text as UTF-8 without a writer-added BOM. Write Terminal as plain UTF-16 LE text, with a single `FF FE` on a new or empty file. The BOM is part of file preparation. For any selected format, failure during preparation or on the part's first payload write also fails the connection. If a later write fails after that format's first successful payload, stop the recording group and keep the connection active.
- For example, suppose Raw's first payload succeeds and the recording queue fills while an already-issued first Text payload write is pending. Stop recording at that point and keep the connection active. If that Text write reports failure within the deadline, disconnect because the original part's first payload failed. If it succeeds, keep the connection active. The part remains incomplete in either case.
- At an orderly interval end, emit the eligible tail once. On recording admission or writer failure, abort unsubmitted content and treat the recording as incomplete. Distinguish bytes accepted for writing from bytes made durable on disk. Overlapping pause, EOF and close must not submit the tail twice. [Recording lifecycle](../specification/session-and-recording.md)

## Verification to deliver on completion

1. At the public ABI, check the expected bytes for the 21 Text examples, 57 basic Terminal examples and 20 Terminal threshold examples. Account for every operation from the first setup output through the final two ordinary flushes without input, including zero-byte stages. Construct the expected bytes independently from the specifications.
2. In file integration tests, cover recording off and all seven nonempty combinations of the three formats. Verify the BOM and payload bytes for new files and for appends to empty and nonempty files. Exercise first-payload and subsequent failures per format, pause and resume, and retry. [Desktop acceptance item 13](../specification/desktop-acceptance-inventory.md)
3. Report correctness and performance separately. Record work visited, allocations and elapsed time for small edits, retirement and reflow with a large retained history. Use the specified expected bytes to assess correctness. The old DLL can serve as a performance comparison. [Reviewer handoff](text-log-format-reviewer-handoff.md)
