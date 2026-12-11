# Recording implementation verification

## Connection, file preparation and recovery reports (#283)

| Issue | Regression coverage |
| --- | --- |
| #284 | The [write deadline tests](../../tests/TabTty.Core.Tests/RecordingDeadlines.cs) exhaust the shared I/O slots, hold a first payload and hold a subsequent payload. Only the issued first payload timeout disconnects the session. Its late success releases the original part's resources while a replacement connection remains usable. The [file tests](../../tests/TabTty.Core.Tests/RecordingCollisionContracts.cs) also cover queue refusal with Text pending after Raw succeeded, and first and subsequent failures in all three formats. |
| #285 | The [preparation tests](../../tests/TabTty.Core.Tests/RecordingDeadlines.cs) charge 12 seconds for lookup, pause for two minutes of approval and charge five seconds for slot reacquisition. This leaves 13 seconds for the remaining work. They also hold Terminal initialization past the deadline and check slot retention through cleanup. The [Windows tab tests](../../tests/TabTty.App.Tests/ProfileTrust.cs) exercise declined approval, timed-out reacquisition, redirection during approval and successful reconnect. |
| #286 | The [tab notice tests](../../tests/TabTty.App.Tests/RecordingNotices.cs) delay presentation until part 4 is active. They check the reports for parts 2 and 3 in order, acknowledgement of one report, and recovery after acknowledgement. |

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

## Byte-level checks

The [Text ABI tests](../../src/TabTty.Terminal/tests/received_text.rs) exercise the 21 acceptance examples, including ordinary flushes, interleaved sources, interval changes and EOF. Additional cases exercise every byte split of representative operations, Shift-JIS fragments, JIS designations and independently interrupted control strings.

The [Terminal ABI tests](../../src/TabTty.Terminal/tests/terminal_recording.rs) exercise T01–T57 and S01–S29 with UTF-16 LE expectations. They include reflow retirement, a TAB split by reflow and reads of different rows from the same shared grid. In S20 the write emits `A\r\nH\r\nB`, stop emits `\r\nC界`, and both final ordinary flushes emit zero bytes. The view cases read native snapshots at the requested positions.

The [managed file tests](../../tests/TabTty.Core.Tests/RecordingCollisionContracts.cs) exercise the disabled configuration and all seven nonempty selections, append and overwrite, local echo, profile changes across a reconnect, and first and subsequent payload failures. Windows byte-range locks exercise both a failure writing the BOM to an empty file and payload failures after successful preparation. The [session ownership tests](../../tests/TabTty.Core.Tests/ArchitectureOwnershipContracts.cs) also exercise overlapping EOF, pause and close.

Run the ABI tests with `cargo test --manifest-path src/TabTty.Terminal/Cargo.toml --test received_text --test terminal_recording` in the Windows build environment. Build the native bundle and run `TabTty.Core.Tests` with `--recording-formats` for the file group, or without arguments for the full managed suite.

Before the mixed-test migration, the ABI test executables passed all 12 Text and 20 Terminal test functions, which group the examples and additional regressions. The Windows x64 Release Core executable completed with exit code 0 and 107 PASS lines. Its ABI 16 native DLL had SHA-256 `DF85A15571745FB57A861E41B9C484897381EF1030D1200D75F6755E26C4F43F`.

At the start of regression triage, the full Rust library test run had 61 passes and 661 failures. The isolated performance measurement was excluded from that run and executed separately. Many earlier tests expect Text output deferred until row retirement or an ordinary flush. Others combine these expectations with checks on history, resource admission or cursor behavior. The migration results below track these guarantees separately.

## Regression migration

The initial 661 failures included 654 assertion failures, six out-of-bounds accesses and one unwrap of an empty history. These counts describe the first failing checks. Later assertions in the same tests may protect different behavior.

| What the test protects | How to verify it |
| --- | --- |
| Text bytes, source or interval boundaries | Derive expected bytes for each receive, ordinary flush and cutoff from the Text specification. Match the case to an acceptance example or retain a focused test for the additional input or boundary. |
| Display content, cursor position or reflow | Use a display snapshot after the operation. If the same input also exercises Text, check its UTF-8 effects independently. |
| Terminal retirement, threshold or alternate screen | Check UTF-16 LE bytes at the operation that publishes them and at stop. Preserve cases with distinct combinations of operations, including S20. |
| History limits, admission or bounded work | Construct the pending content in the model that owns it. Check the setup and retain the original admission or traversal bound. |

Start with the indexing and empty-history failures, then migrate mixed tests by the behavior they protect. For a test that only asserts superseded behavior, identify its replacement by test name and verify coverage of its inputs, operation order and boundaries before retiring it. A mismatch with a current requirement calls for a failing focused regression followed by a production fix.

Two tests illustrate the migration. `first_visible_line_can_be_independent_of_scrollback` now builds 32,768 pending Terminal cells and checks that preflight for a one-cell write visits at most one history row. `reflow_keeps_the_cursor_in_the_unused_tail_of_a_nonempty_row` checks both the received CUP token and the resulting position of X after resizing twice. The full library run after these two changes had 63 passes, 659 failures and one ignored performance measurement.

The six out-of-bounds failures all reproduced when a test indexed screen rows on the receive-only Text model. The migrated tests exercise reverse index, TAB and downward shifts, saved cursor restoration, scroll margins and retirement on the display model with Terminal recording active. The retirement cases check both the immediate UTF-16 LE output and the pending content emitted at cutoff. The admission checks retain the bound of zero or at most one history row visit. After this group the full library suite had 69 passes, 653 failures and one ignored performance measurement. Comparing the failure lists showed that exactly these six cases changed to passing. Both recording ABI suites passed again (12 Text and 20 Terminal test functions).

### Tests with multiple guarantees

The migrated [recording tests](../../src/TabTty.Terminal/src/lib.rs) check the UTF-8 receive stream, the UTF-16 LE display recording and the displayed rows separately. An overwrite can leave both characters in Text and only its replacement in Terminal. The cursor and reflow cases check the resulting cell as well as output at LF, alternate-screen entry, scroll retirement or resize retirement. Pause and stop cases distinguish an ordinary flush from the operation that actually drains the recording.

The [history tests](../../src/TabTty.Terminal/src/history.rs) create written and unwritten content on the display model before checking admission limits, visits to history, or the bytes emitted by retirement. The large setup writes run in bounded chunks and check for recording refusal on each chunk. The scroll-region cases check the row about to leave the region, the output at that operation, and the content still eligible at cutoff. The short-history and long-history variants compare work for the same edit.

The migration exposed a display-dependent separator in Terminal. After inserting a blank row into a soft-wrapped line, editing the separated fragments to `x` and `z` could produce `xz` when no snapshot had refreshed the cached logical line IDs. Capture now follows the current soft wraps through history and the screen. The [ABI regression](../../src/TabTty.Terminal/tests/terminal_recording.rs) requires `x\r\nz` with and without a snapshot, including after the edited rows move into history at smaller grid heights.

The full Rust library run finished with 197 passes, 525 failures and one ignored measurement. Comparing named failures with the 69-pass baseline identified 128 resolved failures and zero new failures. All history-module tests passed. The 12 Text and 21 Terminal ABI test functions passed, including the 98 acceptance examples and the snapshot regression. The isolated Release measurement passed separately.

The final Windows x64 Release bundle and the DLL loaded by the Core tests both had SHA-256 `22BCDA866EDB90E77660ECD9B8C8FD275DE69DEA25C233525C93BA6F56632296`. All 107 managed checks passed, including file collisions, BOM handling, payload failures and session ownership.

### Audit of the 525 remaining failures

Before migration, all 525 original failures reproduced. Each first failure compared bytes returned by the **Text** receiver or its ordinary flush to a superseded expectation. For all 525, the observed bytes agreed with the current [Text contract](../specification/text-log-format.md). The audit found no current-format defect in the comparisons described below.

| First failing operation and old expectation | Tests | Worked example |
| --- | ---: | --- |
| Receive expected zero bytes | 429 | After a paused UTF-8 lead byte on source 0, source 1 receives CUP and `ABC`. Its output is `!![[CUP:4;1]]!!ABC`. |
| Receive expected a different, nonempty body | 84 | Scrolling `status` out of a region with SU emits `!![[SU]]!!` in Text. The displaced word is a separate Terminal assertion. |
| Ordinary flush expected a nonempty body | 12 | `accepted_tab_edits_survive_independent_retirement_and_temporary_changes` expected eight spaces and `q` at flush. The current flush emits zero bytes. |

The [case ledger](recording-legacy-expectations.csv) gives the test name, first failed source line, exact input and old/current expected bytes, all failing assertion sites reached, and the operations exercised. Byte fields use Python byte-literal notation. A source line can be in a shared fixture. The related Terminal test in each row is a starting point for checking the display guarantee. Retiring a case still requires coverage of its particular input, order and boundaries.

**How the comparison was made.** The unchanged test binary stops at the first failed assertion. A separate copy of the harness evaluated the original assertion operands and recorded their results so every loop, branch selected by the fixture, and later assertion could run. It retained ABI status and recording-refusal checks. The first mismatch in each trace matched the unchanged run. This produced 10,829 fixture instances, 78,706 receives, 23,986 ordinary flushes, 18,103 applied resizes and 72 canceled resizes. An independent converter for the UTF-8 inputs and control forms in this corpus checked Text at every operation. The Release DLL also passed a replay with additional receive splits, intervening flushes, orderly cutoff and two stopped flushes per fixture.

**Terminal checks.** The same fixture operations ran on the Release DLL with Terminal recording enabled and the optional threshold set to zero. At all 120,867 operations and 10,829 final stops, output matched across the original input grouping, a run with a screen snapshot before each operation, and a run with additional input splits and ordinary flushes. For normal-screen ASCII edit prefixes, a separate display probe marked characters by the interval in which they were written and read surviving cells from snapshots. It predicted the entire UTF-16 LE body at 17,332 LFs and 10,828 probe cutoffs. The byte oracle ended before unsupported operations or possible unmodelled retirement. View and split equivalence cover the longer traces but cannot by themselves establish every Terminal byte. The existing ABI suites, including the threshold cases, passed again.

**What to preserve during migration.** Four cases contain explicit column-visit bounds, one checks that a visible `X` survives reflow, and one compares outputs with and without a width round trip. All six checks passed after execution continued beyond their preceding legacy assertions. The ledger identifies those cases individually. Keep the original bounds and observations. For the other cases, retain any distinct display or Terminal guarantee at its owning interface and derive new Text expectations from the received operations.

### Completed migration

The [ABI regression suite](../../src/TabTty.Terminal/tests/recording_edit_scenarios.rs) contains a named test for each of the 525 ledger entries. The ledger's line numbers refer to the pre-migration source. Its `migrated_abi_test` column gives the current test filter. For example, run `cargo test --manifest-path src/TabTty.Terminal/Cargo.toml --test recording_edit_scenarios -- scroll::text_records_scroll_displacement_and_discards_explicit_line_edits --exact`.

All 10,829 original grid and input variants retain their receive boundaries, source, resize decisions and ordinary flushes. Another 3,169 paths across 131 cases exercise edits after an orderly pause and resume at intermediate flush checkpoints. An ordinary flush leaves pending content eligible. An orderly pause submits it. For example, in `accepted_tab_edits_survive_independent_retirement_and_temporary_changes`, the pause submits `\t q`. Subsequent retirement then emits `BBBBBBB`. With only the ordinary flush, retirement emits `BBBBBBB\r\n\tq`.

Each path checks Text and Terminal bytes separately, recording admission, the final cutoff and two stopped flushes. It runs once with the original receive grouping and again with a snapshot before each operation and a flush between split receives. The [four work tests](../../src/TabTty.Terminal/src/tests/recording_edit_work.rs) retain the column-visit limits with recording enabled. The reflow case still reads the surviving X from the public history snapshot. The widened-cluster case requires the same explicit LF and cutoff bytes on both width paths.

**Expected bytes.** The Text literals come from the independent receive conversion used in the audit. The large Terminal tables retain the audited Release behavior as a regression baseline, including output on the additional cutoff paths. The independent display probe covered eligible ASCII prefixes. On the 3,169 additional paths it also checked 6,223 LFs, 1,565 pauses and 3,169 probe cutoffs with zero deviations. This partial oracle does not establish every Terminal table entry. The 98 specification examples retain their separate, operation-by-operation expectations. As a check on the migrated harness, substituting the old Text expectation `status` for SU failed at receive, and expecting an already-submitted Terminal `A` again failed at stop.

| Verification at migration | Passed |
| --- | ---: |
| Rust library tests | 201 |
| Migrated ABI cases (13,998 paths, each run twice) | 525 |
| Received Text ABI test functions | 12 |
| Terminal ABI test functions | 21 |
| Isolated Release performance measurement | 1 |
| Windows x64 Release Core checks | 107 |

Run `cargo test --manifest-path src/TabTty.Terminal/Cargo.toml` for the normal Rust suite. The performance measurement is the one ignored test in that run and passed separately with the command below. The rebuilt Release bundle and the DLL loaded by the managed Core suite both had SHA-256 `C6495F112A96A37BA8AC820825E47606356966DE9978EE6B5AC57AEE8D302C75`. The managed run included BOM, append, payload failures and session ownership. This migration changed tests and their verification record only.

### Review corrections for #271

Release DLL `C6495F11` omitted internal spaces across soft wraps and missed a
trailing U+FEFF inside a TAB. The [gap cases](../../src/TabTty.Terminal/tests/recording_cases/edits.rs)
now require four spaces at both widths and after a width round trip, and 159
spaces in the 162-to-80-column case. The [TAB cases](../../src/TabTty.Terminal/tests/recording_cases/tabs.rs)
require the mark once at cutoff, with or without a following glyph. The
[Terminal ABI tests](../../src/TabTty.Terminal/tests/terminal_recording.rs) also
cover a history-to-screen gap and two marks in a reflowed TAB before and after
partial erasure.

For the affected migration fixtures, a separate check expanded display rows
into logical columns, omitted submitted cells, trimmed exterior gaps and
collapsed complete TABs. One shared setup has Q in the first column of an
80-column fragment and Y at the beginning of its continuation. Its LF therefore
submits Q, 79 spaces, Y and CRLF.

The split runs compare the first receive, intervening flush and second receive
individually. Moving the first Text byte of `AB` to the second receive failed
the first check. The two erasure work tests apply the same visit limits with
the body pending and after checking the exact pause body and resuming.

The corrected Release suite covers 526 scenario tests and 14,003 paths, each
run with both receive groupings. All 10,829 original operation sequences were
accounted for by comparing grid sizes, received bytes, sources, receive
boundaries, resizes and flushes. The 201 library tests, 12 Text ABI tests, 23
Terminal ABI tests, isolated performance check and Windows x64 Release Core
suite passed. The DLL used for the public ABI matrix and the managed Core run
had SHA-256 `B78347187738A3FACF5AF9D050BA7097D513A6F481DFA2864B64F727C385F0DC`.

### Partial captures at retirement and threshold boundaries

[S21–S23](../specification/terminal-log-format.md#threshold-acceptance-cases)
cover the follow-up review of Release DLL `B7834718`. On the rebuilt DLL,
one wide-character write returned `A\r\nH   B` for the soft-wrapped gap.
For the five-cell TAB the same write returns UTF-16 LE `09 00` at thresholds
6 and 7, or `09 00 FF FE` with an interior U+FEFF. Cutoff emits only
`\r\nC界`. At threshold 7, erasing the last TAB cell before retirement yields
one space on retirement and three spaces before `\r\nC界` at cutoff.
Overwriting a surviving cell with X after intact retirement yields zero bytes
on overwrite and `X\r\nC界` at cutoff. Right-edge HT returned
zero bytes, overwriting B returned `\r\nAXCD`, and cutoff returned zero bytes.

The public ABI checks also cover a resize that evicts the TAB prefix and
a margin scroll that retires only the middle of a TAB spanning four rows.
A separate margin scroll captures a new wide glyph before an independent
surviving row below the margin. The split-receive harness checks
A, an empty intermediate flush, and B for both stdout and stderr.

Four migrated resize cases also retire part of an intact TAB. Their Terminal
expectations now include the TAB on resize and skip its written cells at the
following cutoff or LF. The original receive and resize operations still run.

The Release run passed 527 scenario tests, 201 library tests, 12 Text ABI
tests, 29 Terminal ABI tests and the isolated model-work check. The public DLL
and the DLL loaded by the Windows x64 Release Core suite had SHA-256
`700193A28A2B96D1ED9D7339CC3828139EF0E2EEC7D151313C712BAF60D5A74A`.

### No-op erasure, REP and margin retirement

[S24–S28](../specification/terminal-log-format.md#threshold-acceptance-cases)
reproduce five differences in DLL `700193A2`. The public ABI tests check
each operation, including zero-byte results.

| Case | Comparison | Observed Terminal output |
| --- | --- | --- |
| S24 | ECH, EL and ED over unused cells after S17 | Erase emits zero bytes, overwriting B emits `\r\nAXCD`, and stop emits zero bytes. |
| S25 | REP twice and two directly received Cs | Both emit `A\r\nC` on retirement. Erasing the repeated cells and stopping emits zero bytes. |
| S26 | Thresholds 0, 99 and 10,240 | Retirement emits `ABCDEFGH` in each run. Stop emits `界`. |
| S27 | Retire at heights five and six, or keep the selection until stop | H and B have six intervening spaces. With an already written W between them, five spaces remain. Z starts an independent line in all runs. |
| S28 | Retire the TAB prefix while Y crosses the threshold, or capture with LF | Both preserve the TAB and the one, two or three intervening spaces before Y. After partial capture, stop emits `\r\nC界`. |

S29 checks the confirmed overlap rule. With one erased B, the write that both
retires A and crosses threshold 7 emits `A CD界EFGH`. Cutoff emits zero bytes.
The independent suffix in the existing margin control still starts with CRLF.
Direct DLL calls also confirmed the separator across captures. T50 emits
`A\r\nB` at retirement. T52 emits `A` at retirement and `\r\nB` at cutoff.
In T53 the prior output ends in LF, retirement emits zero bytes and cutoff
emits `B`.

The public DLL and the DLL in the Windows x64 Release Core test directory
had SHA-256 `C6E5A2116967BDCD4AD6F83045A0A26C95E95129A7126FA71017E83F6F21F9CE`.
The Release run passed all 527 migration scenarios, 201 library tests, 12 Text
ABI tests, 35 Terminal ABI tests, the isolated model-work test and 107 Core checks.

### Deferred updates and alternate-screen resizing

All five S30–S34 regressions reproduced against `C6E5A211`. Direct calls to
the rebuilt Windows x64 Release DLL checked each receive, resize and cutoff.
S30 kept ABCD editable at widths 79 and 81. S31 captured the first repeated
U+FEFF and left the second mark available for erasure. S32 preserved two,
three and six spaces before 界 at widths 4, 5 and 8.

S33 emitted one TAB after shrinking to four columns. Widening back to 12
before writing X at column 5 yielded A, three spaces, X and three spaces.
Erasing from column 5 at the original width yielded A and three spaces.
In a follow-up direct DLL check, writing X at column 3 while the screen was
four columns wide, then widening to 12, yielded A, one space, X and one space
at exit. The overwrite and both resizes emitted zero bytes. All 41 Release
Terminal ABI tests passed with this case included.
At heights two and four, both stop and exit in S34 preserved the distinction
between wrapped `ABCD` and independent `AB\r\nCD`.

The public DLL and the DLL used for the 107 passing Core checks had SHA-256
`FBA0E6C7D8391B9EAEBF52335C6EBFCCBDB00CEDA9859F29C2D29C01957BA688`.
The Release run also passed 527 migration scenarios, 201 library tests,
12 Text ABI tests, 40 Terminal ABI tests and both isolated work measurements.

With an 80-column, 512-row grid, a single public ABI receive containing 4,096
SGR resets (16 KiB) emitted zero bytes. With deferred text its median time
went from 43.508 ms to 1.268 ms. The control with the same layout and threshold
disabled measured 1.206 ms and 1.482 ms respectively (nine samples following
two warm-ups per condition). The isolated test counted zero row visits for
deferred-layout comparison during SGR processing and confirmed that the
following erase still performed the comparison.

### Resize admission, clipped TAB edits and wide wrapping

The S35 public ABI fixture used a retained-row limit of 1,000. With
`FBA0E6C7`, the 80×24 to 80×25 resize requested 497,736 bytes and charged
499,392 bytes after applying. With the corrected DLL it requested 502,016
bytes and charged 499,392. An allowance one byte below the estimate rejected
preparation. Retrying at the estimate emitted CRLF, 511 As and one B (1,028
UTF-16 LE bytes). The managed Core test exercised the same body through
resize preparation, publication and disposal of the reservation.

S36 checked both stop and alternate-screen exit, at four columns and after
restoring 12 columns. All four captures emitted three spaces followed by X.
S37 compared widths 2, 4, 5 and 8 with and without the old wrap, and with
and without retiring A. The gap between H and 界 was 0, 2, 3 and 6 spaces.
S38 and S39 checked the pending wrap and combining target after growing and
shrinking the alternate screen while both the cursor and target remained.

The public Windows x64 Release DLL and the Core test copy had SHA-256
`0759030F6B17E75C7ED4F96BFAA1C92DC5748800ABCF1629A720D610C687D8D8`.
All 527 migration scenarios, 201 library tests, 12 Text ABI tests, 45 Terminal
ABI tests, two isolated work measurements and 107 Core checks passed.

With the earlier 80×512 fixture, 4,096 empty single-cell ECH operations on
an independent row emitted zero bytes. The median for one public ABI call on
the previous DLL was 11.75 ms with deferred text and 1.80 ms in the control.
The first run on the corrected DLL measured 2.06 ms and 2.04 ms. In five
further runs the medians ranged from 1.78 to 1.85 ms and 1.69 to 1.77 ms,
respectively. The isolated test limits layout comparisons for this batch to
two visits to the addressed row per ECH. SGR still performs zero such visits.

### Combining targets after widening at the right margin

For S41, compare a base followed by an unchanged cursor with a base under
the cursor at the old right edge. The following observations come from
released source code, with autowrap enabled, no intervening input and no
remote redraw. They are not runtime measurements of the three products.

| Release | With AB ending at the old right edge, widen, then receive U+0301 |
| --- | --- |
| Windows Terminal 1.25.3131.0 | The alternate buffer resize copies rows and leaves the delayed-wrap cursor state in place. The next output processes a pending line feed at that cursor position before writing to the new row. [Alternate resize](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/cascadia/TerminalCore/Terminal.cpp#L308-L322), [buffer resize](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/buffer/out/textBuffer.cpp#L1023-L1057), [write dispatch](https://github.com/microsoft/terminal/blob/v1.25.3131.0/src/terminal/adapter/adaptDispatch.cpp#L125-L157) |
| Tera Term 5.7.2 | With clear-on-resize disabled, widening leaves the cursor at the old column. Only a cursor at the **current** last column with pending wrap selects its own cell for combining. The cursor is now inside the row, so the accent selects A to its left. [Resize](https://github.com/TeraTermProject/teraterm/blob/v5.7.2/teraterm/teraterm/buffer.c#L5031-L5052), [combining target](https://github.com/TeraTermProject/teraterm/blob/v5.7.2/teraterm/teraterm/buffer.c#L2967-L3006) |
| RLogin 2.32.1 | The minimum width is four columns. For the equivalent four-to-five-column change, resizing resets the saved previous character. The UTF-8 nonspacing-mark branch only appends when that character exists. [Minimum width](https://github.com/kmiya-culti/RLogin/blob/2.32.1/RLogin/TextRam.cpp#L2435-L2438), [resize](https://github.com/kmiya-culti/RLogin/blob/2.32.1/RLogin/TextRam.cpp#L2594-L2600), [reset](https://github.com/kmiya-culti/RLogin/blob/2.32.1/RLogin/TextRam.cpp#L9287-L9305), [mark handling](https://github.com/kmiya-culti/RLogin/blob/2.32.1/RLogin/TextRamProc.cpp#L2712-L2716) |

All three paths release B as a combining target in this example. TabTty
clears pending wrap on widening and applies its existing one-cell rule for
isolated marks. Erasing A afterwards leaves just U+0301 in B's former cell.

Direct Windows x64 Release DLL checks covered both cutoff and exit after
erasing e + U+0301 and は + U+3099 following a resize from 3 to 4 columns.
All four captures were empty. Both captures after the S40 width round trip
returned `AB\r\nCD`.

In S42, each public ABI call carried 300 column edits (900 bytes) on an
independent row of an 80×512 grid. With four cells deferred, the median time
over nine samples after two warm-ups went from 0.796 to 0.108 ms for DCH and
from 0.744 to 0.108 ms for ICH. Both controls with the threshold disabled
measured 0.104 ms on the corrected DLL. All batches emitted zero bytes. The
isolated test caps layout comparisons at 600 row visits per batch; the prior
DCH path visited 307,200. Subsequent edits that moved text submitted the
updated body at the expected operation.

The public DLL and the Core test copy had SHA-256
`FDC53242D7EFEEAF69FD5EB1051CEDC683034E9B2177C940799C064D37D752E9`.
The Release run passed 527 migration scenarios, 201 library tests, 12 Text
ABI tests, 49 Terminal ABI tests, two isolated work checks and 107 Core checks.

## Column shifts after wrapped text

On an 80×512 normal screen, 508 rows received `W` before recording began.
With the threshold set to three, a mark in history was submitted and `ABCD`
remained pending across the final two rows. One public ABI call sent 300 DCH
or ICH operations at the empty column after D. The table gives the median
time in milliseconds over 81 calls per condition, rotating the conditions
between nine runs and excluding two warm-up calls from each run.

| Operation | FDC53242, deferred | FA2590D1, deferred | FA2590D1, threshold disabled |
| --- | ---: | ---: | ---: |
| DCH × 300 | 5.783 | 0.164 | 0.156 |
| ICH × 300 | 5.289 | 0.150 | 0.143 |

The original DCH batch visited 307,200 rows during layout comparison. The
isolated regression test limits both batches to 600 visits each. Both ran
without allocating, emitted zero bytes and preserved `\r\nABCD` for cutoff.
In a second fixture, editing the gap in wrapped `ABC D` immediately submitted
`\r\nABCD` for DCH or `\r\nABC  D` for ICH. Cutoff then returned zero bytes.

An additional 1,512 public ABI traces covering different widths, thresholds,
edit positions and counts, wide text, TAB and U+FEFF matched FDC53242 at each
receive and cutoff. Release verification passed 527 migration scenarios, 201
library tests, 12 Text ABI tests, 49 Terminal ABI tests, three isolated work
checks and 107 Core checks. All 16 build inputs matched the manifest. The
distribution DLL and Core test copy both had SHA-256
`FA2590D160AD8B07B093ED4DFBBB035E0F34CC5A2912FCACF7C166A1DFBEBDC6`.

After the column-shift boundary check was shared, all 1,512 traces matched
FA2590D1 at every receive and cutoff. Six additional public ABI checks placed
DCH or ICH before, at and after a trailing U+FEFF. Edits that moved or removed
the mark submitted the updated body immediately. Edits after the mark kept the
body pending until cutoff. The distribution and Core test DLLs had SHA-256
`A76ACD6DA1B59BD585752CFCFDC4FC1815963297C07F4F90694D5F490F06351E`.

## Measured model work

One instrumented Windows x64 Release run used an 80-column, 24-row grid with 5,000 materialized physical rows. The oldest row contained pending A. The small edit wrote X in the last row. A subsequent NEL retired A, followed by a width change to 40 columns. Setup and output assertions ran outside each timed operation.

| Operation | Elapsed | Allocation or reallocation requests | Requested bytes | Row occupancy counts | Rows visited for capture | Source rows copied for reflow |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| One-cell write | 34 µs | 0 | 0 | 0 | 0 | 0 |
| Retirement | 43.4 µs | 3 | 2,888 | 4 | 1 | 0 |
| Width change | 13.03 ms | 10,016 | 12,059,784 | 4,976 | 0 | 5,000 |

These counters cover the named traversal sites. Requested allocation volume includes the requested size of reallocated buffers. Timing covers model operations and excludes managed publication, file I/O and receive preflight. Run the [isolated measurement](../../src/TabTty.Terminal/src/recording_work.rs) with `cargo test --release --manifest-path src/TabTty.Terminal/Cargo.toml --lib recording_work:: -- --ignored --test-threads=1 --nocapture`.
