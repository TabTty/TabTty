# Recording implementation verification

## Connection, file preparation and recovery reports

| Area | Regression coverage |
| --- | --- |
| Write deadlines | The [write deadline tests](../../tests/TabTty.Core.Tests/RecordingDeadlines.cs) exhaust the shared I/O slots, hold a first payload and hold a subsequent payload. Only the issued first payload timeout disconnects the session. Its late success releases the original part's resources while a replacement connection remains usable. The [file tests](../../tests/TabTty.Core.Tests/RecordingCollisionContracts.cs) also cover queue refusal with Text pending after Raw succeeded, and first and subsequent failures in all three formats. |
| Preparation deadlines | The [preparation tests](../../tests/TabTty.Core.Tests/RecordingDeadlines.cs) charge 12 seconds for lookup, pause for two minutes of approval and charge five seconds for slot reacquisition. This leaves 13 seconds for the remaining work. They also hold Terminal initialization past the deadline and check slot retention through cleanup. The [Windows tab tests](../../tests/TabTty.App.Tests/ProfileTrust.cs) exercise declined approval, timed-out reacquisition, redirection during approval and successful reconnect. |
| Notices | The [tab notice tests](../../tests/TabTty.App.Tests/RecordingNotices.cs) delay presentation until part 4 is active. They check the reports for parts 2 and 3 in order, acknowledgement of one report, and recovery after acknowledgement. |

The write deadline tests also fire the timer immediately before issue and while
the recorder observes an already successful first write. The former leaves the
file empty and the latter preserves byte `0x41`. Both connections still accept
input. Two additional checks park the writer on either side of file submission
and fire the timer from a different thread. They check the real temporary file,
write count, recording outcome and connection both before and after releasing
the writer. Pre-issue expiry makes zero writes. Expiry after success preserves
the single byte and the successful recording outcome.

The [Windows file adapter tests](../../tests/TabTty.Core.Tests/WindowsRecordingDeadlines.cs)
hold the stream handle getter during preparation and check that the payload
deadline has not started. They then park the adapter while pinning the payload
and while releasing its pin after the OS write. A second handle reads zero
bytes before issue and `0x41` after success. Both sessions accept input after
expiry. The tests also hold an overlapped pipe write pending. Draining the pipe
completes the write. Expiring a separate first payload disconnects the original
session once and retains the write through cancellation.

The native submission tests park the writer after its final token check. A
second thread expires the deadline, then the parked writer calls the real
Windows WriteFile entry point. The tests check an empty new file, an unchanged
append prefix, an empty recording pipe, zero transport closes and successful
terminal input. A separate late-error fixture checks that a file error on
resumption cannot promote the unissued timeout to a connection failure.

For ordinary files the timeout requests a shared byte-range lock on the
expired append. The request can queue behind a reader's exclusive lock.
The test releases the reader's lock after expiry and before the writer
resumes. It checks the original bytes before file cleanup as well as after
close. Cleanup cancels and drains an outstanding lock request and explicitly
unlocks any range Windows granted. A second handle takes an exclusive lock on
the same byte while the original file handle is still open.

The lock-rejection cases return Windows error 1 (`ERROR_INVALID_FUNCTION`)
from the lock call and use real Windows files for payload writes. With the
writer parked before interop borrows the submission handle, timeout leaves
the mapped append prefix at `12`, and explicit discard leaves a new file
empty. A separate case parks interop with a reference already borrowed and
checks that withdrawal cannot acknowledge the still-unissued call. Releasing
the writer allows the racing append to finish. These tests simulate the
lock provider locally.

A read-only view maps the original byte `12` while Windows completes the
append of `41` between the unissued observation and withdrawal. The saved
file contains `12 41` after cleanup. While withdrawal is paused, the same
test submits a second payload and checks the incomplete notification,
unchanged payload reservation and retained ownership. The explicit discard
test resumes the native call after the write token signals cancellation and
checks that the new file remains empty.

Another test holds the first file call before it can return a completion
handle. The timer disconnects the original session once while that call is
blocked. Its late success writes byte `0x41` and leaves the replacement
connection usable. The tab notice tests check the timeout detail in English and
Japanese.

The Windows mapping tests cancel four waiters while the mapping lock is held
and verify that all four file preparation slots remain available. They also
cancel an outstanding drive query and approve a different destination while the
first query still holds its slot. Once released, the cancelled query makes zero
calls to read the approval state. Cancellation
after reading the approval state leaves the file byte-for-byte intact. Advancing
the clock by 31 seconds in the approval dialog's close handler times out the
connection attempt, and the next attempt prompts for approval again.

Run the Windows Release Core test executable and the App test executable with
`--profile-trust` and `--broadcast-splits` to exercise these paths.

## Byte-level acceptance checks

Derive expectations at two boundaries. At the ABI, compare the Text and
Terminal bodies as UTF-16 LE without an added BOM. Lengths count bytes.
At the file, use the [profile's shared encoding](../specification/session-and-recording.md#log-file-encoding)
and account for preparation bytes separately. In either configuration,
compare Raw with the original eligible payload.

- Count ordinary scalar conversions with recording disabled, Text only,
  Terminal only and both. Each ordinary received scalar undergoes one
  UTF-16 conversion after character set resolution. Include `q` mapped to `─`, an emoji and
  U+3099 extending a retained base. The base keeps its existing units.
- For the [cutoff reservation case](../../tests/TabTty.Core.Tests/TextRecordingAllocationContracts.cs),
  stop after ESC, `]` and 90,000 ASCII `a` bytes. The FRG marker contains
  180,020 ASCII characters. Its 360,040-byte native result fits the
  512 KiB Text limit. Reserve the entire result before delivery and
  verify zero output on reservation failure. A successful stop delivers
  the fragment once. It adds 180,020 bytes to a UTF-8 file. Check
  the independent 256 KiB Terminal limit.
- At the writer, place a supplementary character after 2,047 ASCII
  characters in one native result. Check that the 4 KiB split keeps
  its two UTF-16 units together. Write `ABC` and `あいう` in consecutive
  chunks. Each occupies six queued bytes. In UTF-8 the file advances
  by three and nine bytes respectively. Check the queue charge through
  I/O completion, including the conversion buffer. Reject invalid
  internal UTF-16 without replacing or dropping characters.

The [Text ABI tests](../../src/TabTty.Terminal/tests/received_text.rs) exercise the 21 base examples, including interleaved sources, interval changes and EOF. The [receive tests](../../src/TabTty.Terminal/tests/receive_decoding.rs) split a UTF-8 character and a CSI sequence across pauses for all seven format selections. Additional cases exercise every byte split of representative operations, Shift-JIS fragments, JIS designations and independently interrupted control strings.

For acceptance, also verify the [character set and cursor cases](../specification/text-log-format.md#character-set-and-cursor-acceptance-cases)
at the ABI. Compare each step with and without Text enabled. The terminal
display, replies and Terminal output must agree across both runs.

The [Terminal ABI tests](../../src/TabTty.Terminal/tests/terminal_recording.rs) exercise UTF-16 LE output for display operations. Review them against T01–T57 and S01–S42 in the specification. They include reflow retirement, a TAB split by reflow and reads of different rows from the same shared grid. In S20 the write emits `A\r\nH\r\nB`, and stop emits `\r\nC界`. The view cases read native snapshots at the requested positions.

Use the [Text writer cases](../../tests/TabTty.Core.Tests/RecordingCollisionContracts.Text.cs)
to replay all 21 base examples and seven character set and cursor examples
through real files in each encoding. Split each input operation at every
byte boundary, including empty fragments. Flush before sending the second
fragment. Splitting `KY` after `K` puts `FF FE 4B 00` in a fresh UTF-16 LE
file and `4B` in a fresh UTF-8 file before `Y` arrives. Incomplete received
characters, control sequences and delimiter prefixes stay pending.

Check the [Terminal writer cases](../../tests/TabTty.Core.Tests/RecordingCollisionContracts.Terminal.cs)
T01–T57 and S01–S42 in both encodings. S17 writes one U+FEFF from history.
Expect `FF FE FF FE` with the UTF-16 LE file BOM or `EF BB BF` in UTF-8
with no added BOM. S18 then overwrites B and appends only `\r\nAXCD`.
View variants read the shared grid or skip the snapshot for a hidden tab.
The ABI tests check S35 rejection and memory accounting before a successful resize.

The [shared writer checks](../../tests/TabTty.Core.Tests/RecordingCollisionContracts.Writer.cs)
request two ordinary flushes without intervening input at every recorded
step. For each selected format, the tests track how many bytes the file
writer has successfully flushed, including the preamble. An earlier flush
cannot satisfy a later write or a write to another file. After each request
the tests check that the writer has no queued or in-flight payload before
comparing the complete file. For T11, neither `ABC` nor the following CR may queue
any bytes. Only stop submits the six UTF-16 LE bytes for `ABC`. The file
body grows by six bytes in UTF-16 LE or three bytes in UTF-8.
A clean tail can coalesce the second request and
must add zero bytes. The tests drain each part and compare it again after
close to catch late writes.

The [managed file tests](../../tests/TabTty.Core.Tests/RecordingCollisionContracts.cs) exercise the disabled configuration and all seven nonempty selections, append and overwrite, local echo, profile changes across a reconnect, and first and subsequent payload failures. They check each file during a split SGR sequence, after the color change, after LF submits the Terminal line, and after pause submits the remaining character. Canceling Terminal preparation must release both the earlier Text file and the unfinished Terminal file for immediate exclusive access. Windows byte-range locks exercise both a failure writing the BOM to an empty file and payload failures after successful preparation. The [session ownership tests](../../tests/TabTty.Core.Tests/ArchitectureOwnershipContracts.cs) also exercise overlapping EOF, pause and close.

Check creation, overwrite and append on both Text and Terminal. Before
any write, reject a mismatch in either selected file, an unreadable
nonempty target, an odd UTF-16 LE length or an incomplete final character.
Allow a UTF-16 LE file containing just its BOM and preserve an existing
UTF-8 signature on append. Verify that a failed append check leaves every
existing file unchanged and prevents connection or ends the session on
resume or retry. Raw requires no encoding check.

Run the ABI tests with `cargo test --manifest-path src/TabTty.Terminal/Cargo.toml --test received_text --test terminal_recording` in the Windows build environment. Build the native bundle and run `TabTty.Core.Tests` with `--recording-formats` for the file group, or without arguments for the full managed suite.

## Display edits and recording boundaries

| What the test protects | How to verify it |
| --- | --- |
| Text bytes, source or interval boundaries | Derive expected bytes for each receive and cutoff from the Text specification. Match the case to an acceptance example or retain a focused test for the additional input or boundary. |
| Display content, cursor position or reflow | Use a display snapshot after the operation. If the same input also exercises Text, check its UTF-16 LE ABI results independently. |
| Terminal retirement, threshold or alternate screen | Check UTF-16 LE bytes at the operation that publishes them and at stop. Preserve cases with distinct combinations of operations, including S20. |
| History limits, admission or bounded work | Construct the pending content in the model that owns it. Check the setup and retain the original admission or traversal bound. |

The [scenario index](recording-test-index.csv) covers 541 named
[ABI scenarios](../../src/TabTty.Terminal/tests/recording_edit_scenarios.rs).
Each `input_paths` count includes every grid, source and sequence of edits
and cutoffs exercised by the scenario, including variants generated in loops.
The suite runs each of the 14,166 paths twice, once as written and once
with snapshots and split receives. Each pass checks that cutoff preflight
reports an inactive part after stop. Use `abi_test` to select a case.

```powershell
cargo test --manifest-path src/TabTty.Terminal/Cargo.toml --test recording_edit_scenarios -- scroll::text_records_scroll_displacement_and_discards_explicit_line_edits --exact
```

To check the index from the repository root, enable path counts at build
time. Sum the counts for each test before comparing names and counts with
the CSV. Expect `Count` 541 and `Sum` 14166. In a mismatch, `=>` identifies
the test output and `<=` identifies the index entry.

```powershell
$index = Import-Csv docs/drafts/recording-test-index.csv
$paths = @{}
$previous = $env:TABTTY_RECORDING_INDEX
try {
    $env:TABTTY_RECORDING_INDEX = '1'
    cargo test --manifest-path src/TabTty.Terminal/Cargo.toml --test recording_edit_scenarios -- --show-output |
        ForEach-Object {
            if ($_ -cmatch '^input_paths (\S+) (\d+)$') {
                $paths[$Matches[1]] += [int]$Matches[2]
            }
        }
    if ($LASTEXITCODE) { throw 'Scenario tests failed' }
} finally {
    $env:TABTTY_RECORDING_INDEX = $previous
}
$expected = $index | ForEach-Object { "$($_.abi_test) $($_.input_paths)" }
$actual = $paths.Keys | ForEach-Object { "$_ $($paths[$_])" }
$diff = Compare-Object $expected $actual -CaseSensitive
if ($diff) {
    $diff
    throw 'Scenario index mismatch'
}
$paths.Values | Measure-Object -Sum
```

Check Text and Terminal independently at every step, including admission
and the final cutoff. The
[work tests](../../src/TabTty.Terminal/src/tests/recording_edit_work.rs)
also bound column visits. The large Terminal tables capture regression
expectations. Independent display checks cover only a subset of those paths.
Use the [Text](../specification/text-log-format.md#exact-acceptance-examples)
and [Terminal](../specification/terminal-log-format.md#exact-output-acceptance-examples)
examples for independent byte-level acceptance.

Compare cutoff preflight with an orderly pause in
`accepted_tab_edits_survive_independent_retirement_and_temporary_changes`.
Pause submits `\t q`. Subsequent retirement emits `BBBBBBB`. With only a
cutoff estimate, retirement emits `BBBBBBB\r\n\tq`. On the alternate screen,
vary width and height independently. Include clipping through a TAB,
combining at the right margin and cursor restoration across resize.

## Column shifts after wrapped text

In [`empty_column_shifts_at_wrapped_tail`](../../src/TabTty.Terminal/src/recording_work.rs),
fill 508 rows of an 80×512 normal screen with `W` before recording. With a
threshold of three, submit a mark in history and leave `ABCD` pending across
the final two rows. Send 300 DCH and then 300 ICH operations at the empty
column after D. Limit each batch to 600 row visits. Expect no allocation
or output from either batch and `\r\nABCD` at cutoff.

In [`column_shifts_recheck_deferred_text_when_its_placement_changes`](../../src/TabTty.Terminal/tests/terminal_recording.rs),
use the 8×3 case to edit the gap in wrapped `ABC D`. Expect `\r\nABCD` for
DCH or `\r\nABC  D` for ICH immediately, then zero bytes at cutoff.
Vary the edit before, at and after a trailing
U+FEFF to distinguish movement or removal of the mark from an unchanged tail.

## Measured model work

One instrumented Windows x64 Release run used an 80-column, 24-row grid with 5,000 materialized physical rows. The oldest row contained pending A. The small edit wrote X in the last row. A subsequent NEL retired A, followed by a width change to 40 columns. Setup and output assertions ran outside each timed operation.

| Operation | Elapsed | Allocation or reallocation requests | Requested bytes | Row occupancy counts | Rows visited for capture | Source rows copied for reflow |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| One-cell write | 34 µs | 0 | 0 | 0 | 0 | 0 |
| Retirement | 43.4 µs | 3 | 2,888 | 4 | 1 | 0 |
| Width change | 13.03 ms | 10,016 | 12,059,784 | 4,976 | 0 | 5,000 |

These counters cover the named traversal sites. Requested allocation volume includes the requested size of reallocated buffers. Timing covers model operations and excludes managed publication, file I/O and receive preflight. Run the [isolated measurement](../../src/TabTty.Terminal/src/recording_work.rs) with `cargo test --release --manifest-path src/TabTty.Terminal/Cargo.toml --lib recording_work:: -- --ignored --test-threads=1 --nocapture`.
