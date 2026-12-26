# Short WPF highlight comparison with prefetch

## Selected delay

TabTty uses a **100 ms** idle delay for visible logical-line text changes,
manual vertical scrolling and automatic scrolling with incoming output.
Each pane tracks its own delay. After matching its visible lines, the
pane can prefetch up to ten pages above and below them.

We chose 100 ms to prioritize how quickly readers see highlights after
an update. It gave the shortest median wait for an uncached highlight
in every round with both rule sets. Compared with 150 ms, the median
time to a highlighted WPF draw fell by 48 ms with ten rules and 50 ms
with 100 rules. Neither input nor scroll p95 showed a consistent penalty
across rounds.

The shorter delay increased work. With 100 rules it started 4,141 more
line evaluations and required 144 more draws than 150 ms across 48
uncached trials. The additional elapsed work averaged 11.90 ms matching
and 1.84 ms drawing per trial. Of the 671 discarded evaluations with
100 rules and the 100 ms delay, 670 were prefetch work. All candidates
started the same number of evaluations at a requested 50 ms update
interval. At 125 ms only the shortest delay frequently allowed work
between updates.

## Short-run results

All 96 split trials evaluated and drew the history target while the
other pane continued following live output. Across the separate 288
scrolls to prefetched targets, all first draws
had the expected color and no target needed reevaluation. The median
request-to-draw time was 1.39 ms and p95 was 3.14 ms. Across all 480
trials, no scroll was superseded and no rule timed out. Peak input
acceptance and scroll times were 27.31 ms and 20.04 ms.

These trials did not include sustained load or concurrent search.
WPF drawing times cannot establish physical display presentation times
or the formal 20-session results.

### Build and uncached latency

The [raw report](result.jsonl) records a single Windows x64 Release
build from a working tree based on `a85543a397d3c29528d432798655dfd0ea4662ad`.
Its first line includes SHA-256 digests of the WPF runner, app, core and
Rust DLLs. The process ran on Windows build 26300 with .NET 10.0.14 and
12 logical processors. The following lines are individual observations
in execution order. These results apply to those binaries and workloads.

Each cell below gives median / p95 in milliseconds across three rounds
per rule count and delay. For uncached targets, each run has 16 trials,
covering four scenarios at four update intervals. This gives 48 target
evaluation starts and highlighted draws, 216 input requests and 72 manual
scroll requests per row. Medians average the two middle values for even
counts. P95 uses nearest rank.

| Rules | Delay ms | Start | Highlight | Input | Scroll |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 10 | 100 | 112.69 / 119.06 | 113.50 / 120.88 | 1.93 / 5.74 | 1.78 / 5.86 |
| 10 | 150 | 159.80 / 174.69 | 161.74 / 175.72 | 1.61 / 6.44 | 1.42 / 5.62 |
| 10 | 200 | 211.54 / 228.67 | 212.96 / 229.48 | 1.92 / 5.82 | 1.70 / 7.30 |
| 10 | 500 | 511.02 / 524.15 | 511.89 / 524.59 | 1.75 / 4.92 | 1.45 / 4.54 |
| 100 | 100 | 111.91 / 121.24 | 114.67 / 123.72 | 1.47 / 5.30 | 1.69 / 5.00 |
| 100 | 150 | 162.42 / 173.83 | 164.59 / 177.44 | 1.76 / 5.30 | 1.51 / 5.57 |
| 100 | 200 | 210.12 / 226.33 | 213.26 / 230.12 | 1.51 / 5.71 | 1.27 / 6.65 |
| 100 | 500 | 508.55 / 521.89 | 512.51 / 524.47 | 1.91 / 5.31 | 1.64 / 3.46 |

### Work over all three rounds

Times are in milliseconds. **CPU** is the measured worker CPU time
around matching. **Mc** is millions of thread cycles, useful when CPU
accounting is coarse. OS CPU totals advanced in 15.625 ms steps on
this machine. A short call can straddle a step or miss it entirely, so
summed CPU samples can exceed elapsed time or be zero. **Match** and
**draw** are total elapsed times inside the corresponding operations.

| Rules | Delay ms | Evaluations | Discarded | CPU | Mc | Match | Redraws | Draw | Timeouts |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10 | 100 | 19027 | 27 | 93.75 | 372.8 | 143.44 | 979 | 382.0 | 0 |
| 10 | 150 | 15058 | 76 | 62.50 | 248.9 | 88.59 | 840 | 331.8 | 0 |
| 10 | 200 | 11370 | 0 | 78.13 | 169.5 | 59.63 | 720 | 308.0 | 0 |
| 10 | 500 | 7608 | 0 | 15.63 | 116.4 | 41.66 | 600 | 240.6 | 0 |
| 100 | 100 | 17673 | 671 | 328.13 | 4374.1 | 1944.57 | 953 | 405.3 | 0 |
| 100 | 150 | 13532 | 450 | 281.25 | 3035.6 | 1373.34 | 809 | 317.0 | 0 |
| 100 | 200 | 10590 | 208 | 234.38 | 2723.4 | 1250.19 | 705 | 341.0 | 0 |
| 100 | 500 | 7608 | 0 | 234.38 | 2181.0 | 996.22 | 600 | 293.1 | 0 |

### Prefetch subset for the uncached trials

These counts and times are included in the table above. A prefetch
can be canceled by the next change even after the visible line is drawn.

| Rules | Delay ms | Evaluations | Discarded | CPU ms | Mc | Match ms |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10 | 100 | 17446 | 26 | 78.13 | 323.5 | 124.67 |
| 10 | 150 | 13859 | 75 | 31.25 | 196.2 | 69.40 |
| 10 | 200 | 10527 | 0 | 78.13 | 147.9 | 52.29 |
| 10 | 500 | 7110 | 0 | 15.63 | 104.8 | 37.24 |
| 100 | 100 | 16125 | 670 | 281.25 | 3662.0 | 1655.53 |
| 100 | 150 | 12403 | 449 | 265.63 | 2591.7 | 1196.12 |
| 100 | 200 | 9767 | 208 | 171.88 | 2360.2 | 1106.91 |
| 100 | 500 | 7110 | 0 | 218.75 | 1958.5 | 907.07 |

### Prefetched scroll targets

Each row below summarizes twelve additional trials and 36 scrolls
into prefetched history, separately from the uncached measurements.
Latency pairs are median / p95 in milliseconds. The draw column uses
the final scroll of each trial. The scroll column includes the input
dispatch queue for all three moves. Totals include work after the
scrolls as the prefetch range moves to cover new lines.

| Rules | Delay ms | Highlight | Input | Scroll | Evaluations | Discarded | CPU ms | Mc | Match ms | Redraws | Draw ms | Timeouts |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10 | 100 | 1.23 / 2.23 | 1.90 / 3.73 | 1.32 / 3.05 | 672 | 0 | 0.00 | 13.3 | 4.53 | 65 | 24.0 | 0 |
| 10 | 150 | 1.38 / 2.78 | 2.07 / 7.00 | 1.54 / 3.04 | 672 | 0 | 0.00 | 13.8 | 4.68 | 60 | 29.1 | 0 |
| 10 | 200 | 1.67 / 2.58 | 1.89 / 4.29 | 1.35 / 2.96 | 672 | 0 | 0.00 | 13.5 | 4.57 | 54 | 22.2 | 0 |
| 10 | 500 | 1.50 / 5.83 | 1.87 / 4.30 | 1.36 / 3.70 | 672 | 0 | 0.00 | 11.3 | 3.78 | 48 | 24.6 | 0 |
| 100 | 100 | 1.30 / 7.42 | 1.76 / 3.84 | 1.37 / 4.03 | 672 | 0 | 15.63 | 248.2 | 98.28 | 65 | 38.0 | 0 |
| 100 | 150 | 1.61 / 2.43 | 1.76 / 3.78 | 1.58 / 2.96 | 672 | 0 | 15.63 | 296.0 | 116.62 | 60 | 31.5 | 0 |
| 100 | 200 | 1.91 / 2.78 | 1.87 / 5.23 | 1.48 / 3.22 | 672 | 0 | 0.00 | 258.3 | 101.62 | 54 | 31.2 | 0 |
| 100 | 500 | 2.08 / 3.52 | 1.61 / 4.63 | 1.31 / 3.79 | 672 | 0 | 31.25 | 232.4 | 91.26 | 48 | 30.7 | 0 |

### Update intervals

Measured gaps pool both rule sets and all candidates in the uncached
trials. Evaluation counts include prefetch.

| Requested ms | Median / p95 ms | 100 ms | 150 ms | 200 ms | 500 ms |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 50 | 49.74 / 62.66 | 3804 | 3804 | 3804 | 3804 |
| 125 | 127.44 / 135.80 | 9718 | 3804 | 3804 | 3804 |
| 175 | 176.58 / 187.68 | 11850 | 9654 | 3804 | 3804 |
| 250 | 251.64 / 261.94 | 11328 | 11328 | 10548 | 3804 |

### Uncached trials in execution order

The four latency columns show median / p95 in milliseconds. Work columns
show totals over the 16 uncached trials in that run, including prefetch.

| Round | Rules | Delay ms | Start | Highlight | Input | Scroll | Evaluations | Discarded | CPU ms | Mc | Match ms | Redraws | Draw ms | Timeouts |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 10 | 100 | 111.63 / 118.01 | 112.54 / 119.46 | 1.76 / 6.31 | 1.72 / 3.74 | 6285 | 1 | 15.63 | 87.2 | 34.70 | 325 | 108.5 | 0 |
| 1 | 10 | 150 | 160.30 / 174.95 | 161.44 / 176.60 | 1.39 / 7.70 | 1.17 / 3.36 | 5131 | 0 | 31.25 | 64.1 | 21.75 | 284 | 112.3 | 0 |
| 1 | 10 | 200 | 205.78 / 229.23 | 206.92 / 229.90 | 1.36 / 3.89 | 1.28 / 4.43 | 3790 | 0 | 31.25 | 44.7 | 15.44 | 240 | 67.5 | 0 |
| 1 | 10 | 500 | 511.20 / 524.15 | 512.43 / 524.59 | 1.29 / 4.13 | 1.16 / 1.93 | 2536 | 0 | 0.00 | 38.7 | 13.29 | 200 | 61.4 | 0 |
| 1 | 100 | 200 | 209.53 / 226.33 | 211.74 / 228.44 | 1.25 / 5.59 | 1.29 / 5.18 | 3628 | 94 | 78.13 | 927.4 | 402.27 | 238 | 94.7 | 0 |
| 1 | 100 | 500 | 508.35 / 521.96 | 509.97 / 522.91 | 1.37 / 5.77 | 1.31 / 2.81 | 2536 | 0 | 93.75 | 686.8 | 318.08 | 200 | 87.5 | 0 |
| 1 | 100 | 100 | 110.38 / 127.14 | 113.05 / 132.17 | 1.37 / 3.70 | 1.84 / 3.74 | 5943 | 0 | 140.63 | 1459.7 | 652.69 | 319 | 111.7 | 0 |
| 1 | 100 | 150 | 162.42 / 181.88 | 163.58 / 185.74 | 1.46 / 5.36 | 1.26 / 2.67 | 4477 | 261 | 62.50 | 1003.3 | 471.14 | 270 | 93.5 | 0 |
| 2 | 10 | 150 | 158.21 / 174.69 | 159.08 / 175.72 | 1.56 / 4.61 | 1.56 / 7.50 | 4859 | 0 | 15.63 | 83.1 | 30.10 | 274 | 113.9 | 0 |
| 2 | 10 | 200 | 211.13 / 232.35 | 212.16 / 233.81 | 2.34 / 8.59 | 1.93 / 8.31 | 3790 | 0 | 0.00 | 56.2 | 20.16 | 240 | 120.9 | 0 |
| 2 | 10 | 500 | 509.41 / 525.74 | 510.41 / 527.81 | 2.37 / 6.78 | 1.67 / 6.83 | 2536 | 0 | 0.00 | 39.6 | 15.55 | 200 | 103.2 | 0 |
| 2 | 10 | 100 | 112.81 / 128.81 | 114.03 / 130.65 | 2.24 / 6.92 | 2.05 / 6.44 | 6387 | 26 | 46.88 | 154.2 | 57.89 | 326 | 146.7 | 0 |
| 2 | 100 | 500 | 511.25 / 522.47 | 513.68 / 525.47 | 2.08 / 5.42 | 1.62 / 2.85 | 2536 | 0 | 93.75 | 770.9 | 330.85 | 200 | 101.4 | 0 |
| 2 | 100 | 100 | 112.14 / 132.21 | 115.20 / 137.21 | 1.32 / 6.36 | 1.47 / 5.47 | 5804 | 189 | 62.50 | 1380.5 | 633.63 | 318 | 143.2 | 0 |
| 2 | 100 | 150 | 162.11 / 171.00 | 164.41 / 175.45 | 1.67 / 5.60 | 1.75 / 3.55 | 4577 | 126 | 93.75 | 1001.5 | 456.26 | 264 | 103.5 | 0 |
| 2 | 100 | 200 | 214.21 / 227.43 | 216.82 / 232.32 | 1.86 / 5.76 | 1.67 / 7.43 | 3294 | 38 | 62.50 | 920.5 | 443.81 | 229 | 125.8 | 0 |
| 3 | 10 | 200 | 212.64 / 228.67 | 214.25 / 229.48 | 2.23 / 7.17 | 1.99 / 7.30 | 3790 | 0 | 46.88 | 68.5 | 24.03 | 240 | 119.6 | 0 |
| 3 | 10 | 500 | 512.90 / 524.81 | 513.68 / 526.14 | 1.52 / 5.12 | 1.37 / 4.54 | 2536 | 0 | 15.63 | 38.1 | 12.82 | 200 | 75.9 | 0 |
| 3 | 10 | 100 | 113.83 / 118.78 | 114.81 / 119.81 | 1.81 / 5.16 | 1.79 / 5.86 | 6355 | 0 | 31.25 | 131.3 | 50.84 | 328 | 126.8 | 0 |
| 3 | 10 | 150 | 161.60 / 177.25 | 162.99 / 178.17 | 1.66 / 6.44 | 1.42 / 5.62 | 5068 | 76 | 15.63 | 101.8 | 36.74 | 282 | 105.6 | 0 |
| 3 | 100 | 100 | 113.01 / 121.24 | 116.28 / 123.72 | 1.71 / 5.60 | 1.80 / 4.15 | 5926 | 482 | 125.00 | 1533.8 | 658.25 | 316 | 150.4 | 0 |
| 3 | 100 | 150 | 162.47 / 177.22 | 166.82 / 180.43 | 1.97 / 5.11 | 1.80 / 6.41 | 4478 | 63 | 125.00 | 1030.8 | 445.93 | 275 | 120.0 | 0 |
| 3 | 100 | 200 | 207.11 / 223.73 | 210.58 / 231.00 | 1.66 / 5.71 | 1.21 / 2.58 | 3668 | 76 | 93.75 | 875.6 | 404.12 | 238 | 120.5 | 0 |
| 3 | 100 | 500 | 507.77 / 521.89 | 511.98 / 525.56 | 2.08 / 5.27 | 1.94 / 3.50 | 2536 | 0 | 46.88 | 723.3 | 347.29 | 200 | 104.2 | 0 |

## Reproduction

Run from the repository root on the Windows build machine.

```powershell
node tests/fixtures/generate-workload.cjs artifacts/highlight424/cycle
dotnet build tests/TabTty.App.Tests -c Release -m:1 -p:UseSharedCompilation=false --artifacts-path artifacts/hl424
& artifacts/hl424/bin/TabTty.App.Tests/release/TabTty.App.Tests.exe --highlight-comparison artifacts/highlight424/cycle.bin artifacts/highlight424/result.jsonl
```

The [fixture](../../../../tests/TabTty.App.Tests/HighlightComparison.cs)
starts a fresh synthetic serial session for each candidate and rule set
in each round. No port is opened. Each session uses a 120 × 40 grid, 5,000
retained rows, UTF-8, no local echo and no recording. It first receives
the [4,096-line cycle](../recording-20261225/cycle.bin.gz) unchanged,
then uses that history and replays another cycle during the trials. The fixture
verifies the uncompressed SHA-256 before starting. Reads within each
payload cycle through 1, 7, 64 and 4,096 bytes.

The first ten enabled, case-sensitive expressions are the [specified
reference patterns](../../resources-and-validation.md#deterministic-performance-workload)
in order. The dense set appends one expression for each run of 1 through
91 X characters, skipping 16. For example, a 96-X field yields 96
single-character matches for the first additional rule. Each rule has a
fixed background of RGB 0x204060 plus 0x010101 times its zero-based index.
The target word ERROR starts at column one and uses RGB 0x224262.

Each session starts with a fresh window. A trial attaches a new
highlight view and applies the same rule set for that session. On exit
it detaches the view and clears the overlays. Only the split trial
shows the second pane. These deliberate resets and changes of pane
visibility occur between trials. Within a trial a new or changed
line can first appear on its terminal background and acquire color
after matching. The [separate stability diagnostic](stability.md)
keeps both panes and the selected rules in place while checking
continuously visible rows. Neither experiment identifies the cause
of a particular visual observation outside its own measurements.

For each candidate and rule count, the timed updates cover a second
complete cycle across 48 batches of 85 or 86 lines. In each round, run
the five scenarios below at 50, 125, 175 and 250 ms between updates.
Each scenario starts after matching the initial viewport and completing
prefetch. All five use the same idle delay for text changes, manual
scrolling and following incoming output. Each pane fit 18 full rows,
so the prefetch distance was 180 terminal rows in each direction.

| Scenario | Three updates, then stop on an ERROR line |
| --- | --- |
| Burst | Overwrite the incomplete bottom line with a carriage return and the next ERROR code line, without its LF. Complete the line with CRLF before resuming the cycle. |
| Follow | Publish one cycle batch at each update while following the end. |
| Manual | Scroll to three uncached history ranges. Jump by 13 full pages plus 20 rows between target positions, adjusting each to the nearest preceding ERROR code line. |
| Cached | Start in history after prefetch. Move to ERROR code lines about two, four and six pages from the starting position, downward in rounds one and three and upward in round two. |
| Split | Use the same uncached jumps beside a pane following cycle batches. Schedule 12, 5, 4 or 3 additional batches at 50, 125, 175 or 250 ms respectively, then let both views settle. |

At a requested 50 ms interval the measured time from applying the last
manual scroll to applying the final update ranged from 587.90 to 614.39 ms.
Of 24 trials, 11 fell below the nominal 600 ms. The ranges for 125, 175
and 250 ms were 612.25–634.51, 687.88–709.37, 739.51–761.22 ms respectively.

Use the time the UI thread starts applying the third update as the origin
for the highlight delays. Identify the target by row identity and display
revision. Measure evaluation start on the worker and inspect the row's
WPF drawing at the end of each successful viewport render. Count the
first draw of the correct colored rectangle at the expected column and
width. A split trial follows its history target across buffer index shifts.
The raw `updatesMs` arrays record actual intervals between UI updates.
`continuedMs` measures the time from applying the third update to applying
the final live update. The nominal continuation at 50 ms is 600 ms.

For each update, post a one-character input at input priority and time
local acceptance, including dispatcher waiting. Confirm the synthetic
wire received the input. For each manual scroll, time the dispatch request
through WPF drawing the requested first row on the current snapshot.
A superseded scroll is counted separately. For a cached scroll, also
require the correct color in the first draw on each of the three targets.
Verify the targets were prefetched during setup and that the trial starts
no new evaluations for those lines. The draw delay uses the third target.
There is no start delay for these hits.

Count each call to the production matcher for one logical output line.
Discarded work counts calls that did not leave a completed
result in the shared cache. The top-level counters include visible and
prefetch calls, including canceled work. The nested `prefetch` counters
describe the subset started for the ten pages above and below each pane.
One page counts rows fitting completely, with a minimum of one. Include
the entire logical line at each edge. Wait for work and cancellation
cleanup to finish before collecting totals or resetting counters.
Measure user plus kernel time on the calling worker with
GetThreadTimes and record thread cycles with QueryThreadCycleTime.
Short calls may record zero CPU time at the OS accounting resolution.
The reports include separate elapsed time for matching. Sum WPF drawing
time across completed viewport renders in both panes, ending before
the fixture inspects the drawing. Include work through the final settled
drawing, including subsequent live updates in the split case.

## Separate 65,535-character check

The [long-line fixture](../../../../tests/TabTty.App.Tests/LongHighlightLines.cs)
ran in the same process before the comparison. Its [raw samples](result.long.jsonl)
use the build and rules recorded in [the comparison header](result.jsonl).
These timings are specific to the tested expressions and inputs.

One ASCII logical line contains 65,520 copies of the fill character and
a 15-character tail starting with `ERROR abcdefgh` followed by one varying
lowercase letter. It has 65,535 UTF-16 units. Its first 546 terminal rows
fill all 120 columns. The final fragment occupies 15 columns. Replace
that last fragment in place and follow the end. The timer starts when
WPF receives the snapshot, after the native terminal has applied the edit.
This check used the 100 ms delay throughout.

Each pair below gives the median and p95 in milliseconds for ten edits,
excluding sample zero, which loads the line. With ten samples p95 is
the maximum. **Match** is elapsed time inside the worker's matcher.
**Text**, **start** and **highlight** are times from the edit to the first
draw of the new text, the start of matching and the first correctly
highlighted draw respectively.

| Fill | Rules | Matches | Match | Text | Start | Highlight |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 10 | 1 | 0.390 / 0.746 | 0.915 / 17.936 | 106.054 / 130.155 | 107.224 / 132.030 |
| A | 100 | 1 | 1.331 / 4.932 | 0.625 / 1.144 | 108.506 / 124.544 | 113.017 / 125.742 |
| X | 10 | 4096 | 1.160 / 4.702 | 1.755 / 3.319 | 111.397 / 118.425 | 118.972 / 124.122 |
| X | 100 | over limit | 1.705 / 5.728 | 0.592 / 1.302 | 109.512 / 129.756 | — |

The WPF worker evaluated the full line once per edit. No rule timed
out. The fixture separately checked the result of matching the same
text through the matcher API before each edit. These verification calls
are excluded from WPF counts and timings. With X fill and ten rules,
`X{16}` contributes 4,095 matches and `ERROR` adds one. The 100-rule
set reaches match 4,097 and stops early. The worker publishes no partial match.
The row stays unhighlighted and the text remains readable. The dash
indicates that no highlight was expected.
