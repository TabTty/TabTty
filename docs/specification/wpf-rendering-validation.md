# Terminal drawing under continuous output

This covers [ASCII batching](https://github.com/TabTty/TabTty/issues/311),
[row reuse](https://github.com/TabTty/TabTty/issues/312) and the
[Windows comparison](https://github.com/TabTty/TabTty/issues/313).

## Reviewer run before removing four DLL entry points

The ABI 49 package identified below passed the formal runs on December 17.
The four-path comparison is a separate test build. The source in this
checkout uses ABI 50 and the same renderer. It retires the single-model
recording calls and the separate Raw and Telnet completion calls.
Build the matching Rust and managed components together. See
[Reproduce on Windows](#reproduce-on-windows) for the comparison procedure.

[All 24 trials](evidence/wpf-20261217/abi49/measurements.md) passed.
The [samples](evidence/wpf-20261217/abi49/trials.json) regenerate the same
tables. ASCII text submissions fell from 4,800 to 40. A warm one-row scroll
reused 39 rows and rebuilt one. Median follow drawing time fell from
7.25 to 2.68 ms on repeating output and from 7.61 to 6.51 ms on mixed text.
The earlier mixed result of 4.10 ms remains faster. Mixed scrolling with
reuse alone took 14.55 ms longer and varied in direction across pairs.
Its input acceptance took 4.67 ms longer. Both changes together reduced
mixed scroll time from 52.28 to 38.74 ms. Timings end at WPF callbacks.

The [normal package reports](evidence/wpf-20261217/abi49) cover two
20-session runs of 1,800 seconds and 600 actions each. All 20 Raw logs
matched per run. Neither run had an unexpected disconnect. Both observed
rekey while the SFTP reply was held. Latencies are p95 in ms.

| Distribution | Local | Tab switch | Above 100 ms | Pressure stop | Disconnect |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Equal](evidence/wpf-20261217/abi49/equal.json) | 64.76 | 76.74 | 3 | 0.92 | 5.17 |
| [One busy](evidence/wpf-20261217/abi49/one-busy.json) | 18.17 | 25.76 | 0 | 1.38 | 6.16 |

All six background memory cases completed with 3,314,821 bytes per receiver.
Peak private bytes reached 392,376,320 and peak working set reached 487,518,208.
The separate 20-session workload has different memory requirements.
On the packaged build, 52 scroll observations passed at 100% and 125%.
A separate 480-check probe followed live output, held a middle row until it
reached the oldest position and then advanced with manual top navigation.
Clean Windows verification remains deferred. Earlier notes below describe
their own builds and include unsuccessful attempts.

## Scroll requests during eviction, 2026-12-17 JST

**Short checks only.** The candidate is in `artifacts/restore-scroll`.
The formal comparison, memory matrix and two 30-minute workloads remain
with the reviewer. Clean Windows verification is deferred.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt | `EA83B8582092A9CBFF64FA7D73CFCEB23117620C048714D3D3F06160F9292EAC` |
| TabTty-win-x64.zip | `3A6781EFA0C2D9F344F33CB3F7DFB95229AA71E7622E9BFDB457D0A4CBA27388` |
| Packaged TabTty.dll | `E4000DB081C25CF5E3A6E257E5B8FCE3BC3CF0D61DB6CE395926D87851AB6416` |
| Diagnostic TabTty.dll | `82CA7F8EA31E084E880FAFC91C75E632F3E064AA27BB4A82ED32E88E9F35A8DB` |

At 100% and 125% DPI, aligning either edge of the visible UI Automation
range at the live end preserved following. The row and page checks use
the same history anchor as the drawing workload. They verify painted
row identities after each of two evictions, in both directions.

The diagnostic checks also found two ordering problems. A native page
command between captures could lose to an earlier request. A new pane
could jump to the end if output arrived before its first layout. The
surface now resolves outstanding WPF scroll commands against the prior
snapshot and copies a history anchor or live-following state on split.
The diagnostic suite passed these checks and all 19 restoration scenarios,
including the shared startup failure and refusal fixture.

The reviewer's packaged probe ran with the ZIP's product DLLs. The
13 scenarios each produced two observations per DPI. All 52 reported
the expected row and a current drawing. With receipt before layout,
the top line remained 4398 after a row move and 4359 after a page move.
Both zero-distance alignments showed 5001 after the second receive.
See `packaged-scroll.log`. These checks observe WPF state and exclude
monitor presentation time.

Two short reference attempts failed to demonstrate another search
drawing on a newer snapshot before End. The match was retained at the
painted top row in both cases (1074 and 1307). See `reference.log` for
the second failure. A separate instrumented run completed search at
2,136 ms and showed the match on newer snapshots before End at 2,450 ms
(`timeprobe/times.log`). The cause of the two failures remains uncertain.
The schedule and acceptance checks were unchanged.

The uninstrumented rerun passed all 12 visits on each of the repeated
reference, repeated combined and mixed combined paths. Each matched the
supplied Raw bytes. The reference took 404.44 ms to complete search in
the 500 ms window. A second uninstrumented reference run passed all 12
visits, with search completed in 125.50 ms and the match remapped from
row 1380 to 828 (`reference-repeat.json`). The combined runs reused
39 rows on the warm scroll.
Mixed turnover medians were 2.581 ms for reference and 2.301 ms for both
optimizations.

All 399 source inputs, 33 Rust inputs and 430 extracted files matched
their manifests. Native loading and terminal ABI 49 passed. Both packaged
hosts used seven files from the ZIP. Short checks passed for SSH reconnect
output, AI collaboration, UTF-8 reception, disconnected tabs, terminal
drawing, focus, IME, search and broadcast with split panes.

## Preserving display warnings and checking row totals, 2026-12-17 JST

**Short checks only.** The earlier candidate is in `artifacts/restore-freshness`.
The formal 24-trial comparison, memory matrix and both 30-minute workloads
remain with the reviewer. Clean Windows verification is deferred.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt | `53A90695D861E7F272390D91F680EA302B79448A287F09D1995CAE6250650390` |
| TabTty-win-x64.zip | `E72967A5EBFC992FB2A1FCD208A422F4653862B721C491598BB9D41EBC30C55B` |
| Packaged TabTty.dll | `A377A81EFE139BEC7D5D03433C790C1E814D3D6ABFBEE1F7045AE14323FD93F2` |
| Diagnostic TabTty.dll | `B9A0D931B8F1FAE544CBBAE075B2C776B03FE18C773BA9963642F88F29E1E1C0` |

All 19 diagnostic restoration scenarios passed. Releasing the capture
source cancels the retry independently of the stale display warning.
The reviewer's quota probe confirmed both the warning and the connection
failure on interrupted retry, a second restoration, connection refusal
and startup failure. Successful recapture cleared the warning. A normal
final capture followed by refusal also preserved the last line without
a stale display warning. See `replay/quota.log`.

The first short reference run lost sight of the search match before End.
With two snapshots queued before layout, a separate regression test
reproduced an offset of 4929 instead of 4928. A pending search could also
lose its destination. The surface now remaps the requested row until WPF
applies it. Tests cover consecutive evictions, search, UI Automation and
End. The original timing failure could not be attributed conclusively to
one of those sequences.

After the fix, two reference runs on repeated input and one combined
run per input each passed 12 scroll visits and matched the supplied
Raw bytes. See also `reference-repeat.json`. Both optimized
runs reused 39 rows on the warm scroll. Mixed turnover medians were
2.843 ms for the reference and 2.379 ms for both optimizations.

Both input guard suites passed. Individual validation and reaggregation
rejected each of four edits setting rebuilt rows to one or zero during
output or drain. The drain originally had 64 rebuilt rows, 2,288 grouped
cells and 1,732 text runs. See `rebuilt-review/before.log` and
`rebuilt-review/after.log`. For nine synthetic controls with reuse
disabled, the generator moved reused rows into the rebuilt count instead
of dropping them. Measured files were unchanged.

The current runs used WPF tier 2. The archived reports used tier 0, so
the archive check used the tier 0 reference from `restore-status`. The
synthetic control passed all 24 entries. Substitution of the three old
reports rejected exactly those three for missing tail observations.
See `synthetic-archive.log`.

The source manifest covered 399 files. All 33 Rust sources and 430
extracted distribution files matched their manifests. Native loading and
terminal ABI 49 passed. The test host used seven files from the ZIP.
Packaged checks passed for SSH reconnect output, AI collaboration,
native UTF-8 reception, disconnected tabs, drawing, focus, IME, search
and broadcast with split panes.

## Recovery status, SSH shortcuts and drain counters, 2026-12-17 JST

**Short checks only.** The earlier candidate is in `artifacts/restore-status`.
The reviewer owns the formal 24-trial comparison, memory matrix and both
30-minute workloads. Clean Windows verification remains deferred.

The diagnostic suite passed all 17 restoration scenarios. Capture errors
now leave the connection and recording state intact. A current capture
clears the warning. Showing a queued fallback alone does not. Checks
cover normal disconnection, a transport error, a live refresh and
capacity limits both before and after reflow.

The SSH output test uses WPF keyboard events and captures copied text
inside the test process. Ctrl+C copied the selected word once before
Shift+Tab, after Shift+Tab and after Tab. With the selection cleared,
neither focus target copied anything. The packaged SSH scenario passed
the command, focus, selection and frame checks.

The reviewer's probes also ran against the new diagnostic build. Both
failed final captures recovered to Disconnected with no stale warnings.
All four keyboard routes copied the selected text. See
`replay/status.log` and `replay/keys.log`.

Both guard suites passed. The review script in `drain-review/` rejected
all four modified drain counters and all four modified active counters
on the reference. It also rejected disabled features on the batch-only
and reuse-only paths. The inconsistent synthetic comparison rejected
one of 24 entries. A separate synthetic control accepted all 24, then
rejected exactly the three archived reports lacking tail observations.
See `drain-review/results.log` and `synthetic.log`. These counts refer
to validator tests using edited records.

The repeated reference and both optimized inputs each recorded 12 scroll
visits and matched the supplied Raw bytes. The reference reported zero
grouped cells and reused rows in all four intervals. Both optimized runs
reused 39 rows on the warm scroll. The mixed turnover check measured
median preparation times of 2.464 ms for the reference and 2.311 ms
for both optimizations.

Packaged tests passed for native UTF-8 reception, disconnected tabs,
drawing, focus, IME, search and broadcast with split panes. The simulated
serial session test passed. In the first AI run, the queued paste fixture
failed while directly feeding the bracketed paste mode escape sequence.
An unchanged retry passed. Direct injection bypassed session locking
after the window opened. The fixture now sends the mode with the status
query through its wire. All 12 AI checks passed in three consecutive
runs on the same packaged DLL. See `ai-first.log` and `ai-checked-*.log`.

All 399 source inputs, 33 Rust inputs and 430 extracted files matched
their manifests. The packaged test host used seven files from the ZIP.
Native loading and terminal ABI 49 passed.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt | `1C56AC5FCAD797D0CE79FE49F2E318F4AC8B8E423330651C112A37580B5E5D56` |
| TabTty-win-x64.zip | `B38B9078747B005F7171DB4D1635521A0046857BC33067FFA8059263373C85EC` |
| Packaged TabTty.dll | `73AAD12976B7204E7FF17CC864F2F46D8D079A5FA53D8CB4D76136C22B0A8BD2` |
| Diagnostic TabTty.dll | `764BF9B0C9368213779C4C6AEE13E38027B86A0FDF1F6AE6863B76EAD534C231` |

## Rechecking the following pane, 2026-12-17 JST

**Short checks only.** This earlier candidate is in
`artifacts/restore-tail-proof`. The reviewer owns the formal 24-trial
comparison, memory matrix and both 30-minute workloads. Clean Windows
verification remains deferred.

These three diagnostic runs each produced 12 scroll observations, four
settled checkpoints and a matching Raw recording. The following pane
changed and had zero stale drawings at all three observations. Positions
below are cumulative bytes. At settlement the required and rendered
positions matched exactly.

| Input and path | Follow settled | Search request | Tail before End | Browse settled |
| --- | ---: | ---: | ---: | ---: |
| Repeated, reference | 2707064 | 3509582 | 3553614 | 3611966 |
| Repeated, both | 2707064 | 3508558 | 3555662 | 3611966 |
| Mixed, both | 2707049 | 3508543 | 3555647 | 3611860 |

The diagnostic suite passed. Both optimized runs reused 39 warm rows
and built one. In the separate mixed turnover check, median preparation
took 2.773 ms on the reference path and 2.464 ms with both optimizations.
Both guard suites passed. Replaying intermittent stale output failed the
live check with 80 stale drawings. Freezing the pane failed it with 150
stale drawings and no new last row. See `TailProbe/shifted.log` and
`FrozenTail/shifted.log`.

The three archived reports from `review-evidence-2633e56-1217`
(`before.json`, `tail-yes.json`, `tail-yes2.json`) had matching inputs,
recordings and checkpoints against the new reference. The validator
rejected all three for missing observations. The synthetic summary
control accepted 24 entries. Substituting those three reports rejected
exactly three entries and excluded the affected comparison. See
`synthetic.log` and `synthetic-only/`. These are validator tests.

The SSH output test passed on both builds. The output is inside a
one-DIP frame with square corners. Its caption labels the terminal
surface, and its viewport keeps the black terminal background. All
three packaged refusal probes found the frame and enabled selection
copy on the focused control and the surface. Both initial refusals
and both accepted reconnects passed. See `replay/*.log`.

The packaged tests passed for AI collaboration (12 checks), native
UTF-8 reception, disconnected tabs, drawing, focus, IME and search.
The first broadcast and split-pane run failed the Broadcast Input
submenu opening and animation check. An isolated rerun passed with
the same binaries. The cause remains undetermined. See
`--broadcast-splits.log` and `--broadcast-splits-retry.log`.

All 399 source inputs, 33 Rust inputs and 430 extracted files matched.
The packaged test hosts used the seven checked distribution files.
Native loading and terminal ABI 49 passed.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt | `A5363462014675A654B5D3E06CDBC7B13BFD2215A357119160E468B40431E8BF` |
| TabTty-win-x64.zip | `85FC26B1CEC1BDE82FD4B78DEA5FBE78FBD5728AB4848801F371314101C389CE` |
| Packaged TabTty.dll | `482579DDAFD498A8AF029B39580E5C8F224BEDAA3E150D7992BDC630C399598E` |
| Diagnostic TabTty.dll | `3FCE26DE058A89DD137997D372F7CC9D8370529BBC84D8C2A0486B1392986427` |

## Live tail, saved measurements and SSH copy, 2026-12-17 JST

**Short checks only.** This earlier candidate is in
`artifacts/restore-evidence`. The reviewer owns the formal 24-trial
comparison, memory matrix and two 30-minute workloads. Clean Windows
verification remains deferred.

The SSH messages view owns its Copy command. In all three packaged
refusal probes, the command was available on the focused input element
and on the surface, with a local context menu. The two initial refusals
and two accepted reconnects also passed. See `replay/*.log`.
The permanent SSH test ran against both builds. It checks that clearing
the selection disables Copy. The diagnostic build also executed Copy and
captured only the selected substring without writing to the clipboard.
The SSH and Telnet scenarios share the WPF window and tab lifecycle.
The other eight packaged scenarios passed, covering the 12 AI checks,
native UTF-8 reception, disconnected tabs, drawing, focus, IME, search
and split-pane broadcast input.

The diagnostic rendering suite and both short workloads passed. Each had
12 scroll observations, four checkpoints, 39 reused rows on the warm
scroll and a matching Raw recording. Mixed full-screen turnover medians
were 2.346 ms for the reference and 2.086 ms with both optimizations.

The reviewer's two injections were applied to the updated workload in
separate test hosts. Both kept the history pane live. These tests deliberately
altered the other pane to exercise the guard.

| Test log | Old tail drawings | Outcome |
| --- | ---: | --- |
| `before/before.log` | 83 | Passed before the fix |
| `TailProbe/shifted.log` | 82 | Rejected intermittent stale drawings |
| `FrozenTail/shifted.log` | 152 | Rejected a frozen tail with no new end row |

The saved-report tests in `synthetic.log` use modified copies of prior
records for validation only. No new formal performance trials were run.
The synthetic control passed all 24 rows. Substituting the repeating
trace for every mixed trace rejected exactly the 12 substituted rows.
Removing all trace digests rejected all 24. Removing one CPU value or
inserting a negative drawing duration rejected only the affected trial.
Both current short reports also passed the guard suite.

The 399 source inputs, 33 Rust sources and 430 packaged files matched
their manifests. Native dependency loading and ABI 49 passed.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt | `2787048A720E4C811B8372F370222604086BAC9FEA7FBEF8B0F028D7C510F8F5` |
| TabTty-win-x64.zip | `81E787C77FF035F2C15142284BAD3424BBA8E0ACB2F525448AF7998BF8E5CF6B` |
| Packaged TabTty.dll | `571812FB59F03C7997DD18E16F2D15C6BE271ECEC76578A2C49F9AD888FCCC8A` |
| Diagnostic TabTty.dll | `1D49435A393F1C64405A887F64996ACEF0567F05D7A058D3328AE357C3DC2BC3` |

## SSH startup output and search visibility, 2026-12-17 JST

**Short checks only.** This earlier candidate is in
`artifacts/restore-startup`. Formal acceptance results from earlier builds
do not cover this candidate. The reviewer owns the 24-trial comparison,
memory matrix and two 30-minute workloads. Clean Windows verification
remains deferred.

The packaged application replayed the SSH peer from
`artifacts/review-consistency-2633e56-1217`. The replay checked the
contents of the **SSH messages** window as well as the main pane.

| Case | Observations |
| --- | --- |
| Reconnect refused | 3/3 retained `last-line` in the main pane. SSH messages displayed `second-session` separately. Sharing stayed unavailable and the refusal reason remained visible. |
| Initial shell refused | 2/2 displayed the received message in the main pane. |
| Reconnect accepted | 2/2 replaced the old output with the new session's message. |

See `replay/refused-*.log`, `replay/initial-*.log` and `replay/accepted-*.log`.
The permanent `--ssh-reconnect-output <port>` regression uses the repository's
loopback SSH peer with two successive shell refusals. Both the first
queued drawing and the second attempt's separate view showed the ordered
standard output and standard error. The test passed with the extracted DLLs.

In the instrumented search control the whole match at columns 0–8 was
visible at columns 0–60. Moving the pane to columns 59–119 caused the
expected failure immediately before End even with the correct row still
visible. See `columns/no.log` and `columns/yes.log`. This was an induced
movement to test the validator.

The eight other packaged application scenarios passed, including the
12 AI checks. The diagnostic rendering suite passed. Both short trials
with batching and reuse passed 12 scrolls, four checkpoints and the Raw
payload check. Each reused 39 rows on the warm scroll. The match at columns
0–8 was inside columns 0–60 at both observations. The repeating input
remapped the match from row 1336 to 843 and mixed input from 3025 to 2866.
Both reports passed the guard suite. Mixed full-screen turnover medians
were 2.533 ms for the reference and 2.206 ms with both optimizations.

Revalidating `artifacts/render-freshness/final/trials.json` excluded all
24 historical trials from the current comparison. They lack the required
search viewport evidence. All 24 individual rejection reasons matched
the summary. See `historical.md`. The input file was unchanged.
The 398 source inputs, 33 Rust source files and 430 extracted package
files matched their manifests. Native dependency loading and ABI 49 passed.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt | `B2959FD1DE1725E00C0B400AD47374EAEC43097F6AD542F6E83C8AA5B2895A84` |
| TabTty-win-x64.zip | `44C6419B239F790F364D0606300D49F64A79B1348FE75ED25E0614E944390C43` |
| Packaged TabTty.dll | `FDB8985561598DE3283CE3BB563B7CDBB54D09D8E3CFA06C936577D61EE958C0` |
| Diagnostic TabTty.dll | `20452D3087A515927F41C1CAE1CE3E05FBAADFC377BAEA08ADC83D854D8A0FF2` |

## Interrupted restore and layout changes, 2026-12-17 JST

**Short checks only.** This earlier candidate is in
`artifacts/restore-consistency`. The formal 24-trial rendering comparison,
both 30-minute workloads and the memory matrix remain with the reviewer.
Clean Windows verification is deferred. Earlier formal results apply only
to the binaries used for those runs.

The diagnostic regressions reproduced a missing drawing callback after
an interrupted restore, clipped text still present at the original grid
size and a cleared pane still reporting a completed drawing. The updated
`--render-check` passed. The tab now retires the interrupted capture and
uses a queued frame if one exists. Otherwise it releases the wait and
redraws the stored snapshot. Final and viewport capture failures share
retry handling and preserve an existing connection error. The layout epoch
comes from the same Rust model as the snapshot and requires no ABI change.

The diagnostic native UTF-8 and terminal checks passed. The two short
trials with both optimizations each passed 12 scroll checks, four distinct
checkpoints, 39 reused rows on the warm scroll and the Raw payload check.
The mixed full-screen turnover medians were 2.991 ms for the reference
and 2.787 ms with both optimizations.

| Before End | Remapped row | Painted rows, inclusive | Result |
| --- | ---: | --- | --- |
| `cycle.json` | 843 | 843–882 | Pass |
| `mixed.json` | 2872 | 2872–2911 | Pass |
| Forced displacement before the fix | 872 | 1109–1148 | Incorrectly passed |
| Forced displacement after the fix | 856 | 1049–1088 | Rejected |

The displaced cases used the reviewer's scroll injection in a separate
test host. See `displacement/before.log` and `displacement/shifted.log`.
The match remained selected in both cases. The comparison guard suite
passed on both new reports. A saved report lacking `searchBeforeEnd`
cannot establish final visibility and fails the updated check.

The packaged probes used the test hosts from
`artifacts/review-recovery-2633e56-1217` with the extracted application
files. Each condition ran three times. All 18 observations passed.

| Local logs | Observed behavior |
| --- | --- |
| `RestoreBusy-early-*.log` | Refusal during retry drew the stored ready line without a second tab switch and kept the failure warning. |
| `RestoreBusy-late-*.log`, `RestoreBusy-quota-free-*.log` | Refusal after recovery or a successful final capture retained the final line. |
| `RoundTrip-both-*.log` | Both captures failed. After 83 → 57 → 83 columns, the first restored drawing omitted the clipped marker without new bytes. |
| `RoundTrip-first-*.log`, `RoundTrip-second-*.log` | Failure on either one of the two resizes also produced the correct first drawing. |

The eight additional packaged probes passed for silent reconnect, local
echo and resize failures before and after commit, each with a control.
All eight packaged application scenarios passed, including the 12 AI
checks, native UTF-8 reception, disconnected tabs, drawing, focus, IME,
terminal search and split-pane broadcast input.

All 396 source inputs and 430 extracted files matched their manifests.
The native dependencies loaded, ABI 49 passed and all 33 Rust source hashes matched.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt | `E75B63F598B6DECF056B10B5B43CA7B9204A399DCC9A4F48E1B22461E1D7AD78` |
| TabTty-win-x64.zip | `474FA7CB738FA7C2BD10EE93E38967B65A621076AF29448FABDA072701E41E5C` |
| Packaged TabTty.dll | `011FF5CF7BFA5628E13C3081219B78DC73006D4DBC460392CD837796BAD3D200` |
| Diagnostic TabTty.dll | `34AF2EAC3608A2C6E1DE1AAAB0235AFF440AE7C340B0F594A448775E5335F7F2` |

## Recovery after quota pressure, 2026-12-17 JST

**Short checks only.** This earlier candidate is in
`artifacts/restore-recovery`. The reviewer owns the formal 24-trial
comparison, the two 30-minute workloads and the memory matrix. Clean
Windows verification remains deferred. Earlier acceptance results below
apply only to their original binaries.

A failed capture now leaves a retry request for the next activation,
independent of received bytes. It does not continuously restart the
frame timer. This covers silent reconnects and local changes made by
ordinary input, paste, broadcast or AI input. A failed final capture
keeps the best available drawing and can retry from the disconnected
session's retained output. Starting another connection cancels that retry.

The tab distinguishes requested and committed sizes. After a resize
error it reads the committed dimensions under the session gate without
allocating another snapshot. Restoration retries a rejected resize before
the first drawing. After a committed reflow, it only refreshes the viewport.
A superseded resize cannot overwrite the result of a later request.

The mixed-row test starts its detached WPF roots at 100% and 125%.
It verifies the root and terminal DPI on both axes and reads the bitmap
width directly. The background, IME, status and row reuse checks also
set the intended scale. No Windows display setting was changed.
The comparison and summary share one input and repetition plan. The
guard tests cover duplicate repetition numbers. Recomputing the old
24-trial report changed only the spelling of the repetition count.

The diagnostic rendering and native UTF-8 checks passed. One short
mixed trial during concurrent build and test activity failed to observe a
new drawing of the search row before the end step. Its cause is unconfirmed.
An isolated repeat with the same assertions passed. The repeating and
mixed trials with both optimizations each passed 12 scroll checks, four
checkpoints and search retention. The mixed full-screen turnover medians
were 2.948 ms for the reference and 2.606 ms with both optimizations.
These local diagnostics do not establish acceptance.

The review hosts from `artifacts/review-ownership-2633e56-1217` ran each
forced condition and control once on this final build. The 14 packaged
checks and two diagnostic checks passed. The earlier intermediate build
in `artifacts/restore-retry` also passed three repetitions of the first
four pairs before the disconnected-session retry was added.

| Log prefix | Result under pressure or forced ordering |
| --- | --- |
| blank | The first restored frame was empty and the AI target matched the silent new session. |
| echo | Local echo was visible without additional received bytes. |
| resize | The rejected 57-column request left the committed size at 83. Both restorations reached 57. |
| resize-quota | After commit the first restored frame showed 57 columns and 3 rows. |
| retained | Failed SSH startup retained the old output and disabled sharing. |
| more, capture | Both live and final capture failures preserved the queued output. |
| order | Delayed resize publication preserved newer output in the diagnostic host. |

The diagnostic suite separately injected a failed final capture with no
queued replacement. It verified fallback on the first restoration and
recovery of the last line on the next restoration.
All eight application scenarios passed with the packaged DLLs, including
all 12 AI collaboration checks.

The 396 source inputs and 33 Rust sources matched their manifests.
All 430 files extracted from the ZIP matched the distribution manifest.
Native dependencies loaded and ABI 49 passed verification.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt | `30C476FBC0E3C845DD053729232F974596ED7EAC0BFE57F31EDBFE54F1224D41` |
| TabTty-win-x64.zip | `121AA07903C6AB5F5C02F83FE53996DCBE84D0A0E9239355951FC5CA96A05A04` |
| Packaged TabTty.dll | `E80388D6EDDFBC0FE3FCEE3D12099E4EE50949BE4157FFD840F2D88361D825AF` |
| Diagnostic TabTty.dll | `6FE7AEDFBF7B19C9E97AF5A915C8E769CE0C25554574DA284EBB74363A51EA96` |

## Sharing after reconnect and resize recovery, 2026-12-17 JST

**Short checks only.** This earlier candidate is in `artifacts/restore-ownership`.
The full rendering comparison and both 30-minute runs remain with the
reviewer. Earlier formal results cover other builds. Clean Windows testing
remains deferred.

The previous candidate could show the last line from the old connection
while offering the failed session's startup output for a new AI share.
Starting a reconnect releases the previous session's retained terminal
state. If validation fails and its screen stays visible, the tab now
releases the failed session's output and offers no sharing target.
After a successful reconnect, the new session becomes eligible once
its frame replaces the previous screen. The local probes inspect
eligibility without granting access to an external counterpart.

A committed reflow can outlive a failed viewport capture. The tab tracks
the outstanding size until it applies a snapshot with the requested
dimensions. Restoring the tab requests a new viewport even when no new
bytes have arrived. It does not resend the size notification.

The diagnostic `--render-check` uses a shared loopback setup with separate
resize, capture failure and reconnect scenarios in `TabRestore.cs`.
The producer and the interaction schedule use the same clock wait helper.
The diagnostic native UTF-8 check and one mixed trial with both optimizations
passed, including 12 scrolls, four distinct checkpoints and retained search.
The comparison guard tests passed.

The review hosts from `artifacts/review-fallback-2633e56-1217` reproduced
both failures on the previous DLL. These short results use the new
packaged DLL. The logs are `retained-*.log` and `resize-quota-*.log`.

| Probe | Forced condition | Control |
| --- | --- | --- |
| SSH startup with output | 3/3 failed reconnects showed the previous line and disabled sharing | 3/3 successful reconnects showed and offered the same new output |
| Post-reflow capture | 3/3 quota failures recovered on the first restore after quota release | 3/3 restored at the committed size |

The resize probes started at 83 columns and 2 rows. Both restorations
displayed 57 columns and 3 rows without additional received bytes.
All 430 extracted files matched the distribution manifest. Native library
loading, ABI 49 and the 33 Rust source hashes passed verification.
One repeat of each previous SSH, capture and resize condition and control
passed (eight runs). The first AI suite run stopped at a paste fixture
that bypassed startup without marking the session as established. Four
fault-injection fixtures now share the setup for an established connection.
All 12 AI checks passed on rerun with the same packaged application DLL.
All seven packaged application scenarios passed, covering UTF-8 reception,
disconnected tabs, drawing, focus, IME, search and broadcast input.
The rebuilt diagnostic test host also passed `--render-check`.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt (395 inputs) | `E5D02207CCC159A8B12C4FF378D839D3A135A46CBAA795684EE3FA5C88F9A582` |
| TabTty-win-x64.zip | `1D29CCFA0C3DF3B392AA76E7997542DB80A7A2D4A329BC82028FDB5E52C24788` |
| Packaged TabTty.dll | `9A6093B7D17607E403D9A42DE5516264FC60EC7ECC3DDEEF8CD1813FE1B54492` |
| Diagnostic TabTty.dll | `6776496F9A4BF535608C850F1FEAB4F3AC859CC1C9DA50BAE098D6F82D046DB9` |

## Snapshot fallback and publication order, 2026-12-17 JST

**Short checks only.** This earlier candidate is in `artifacts/restore-fallback`.
The reviewer owns the full 24-trial rendering comparison and the two
30-minute workloads. No formal results below apply to this candidate.
Clean Windows verification remains deferred.

A reconnect can acquire a session and then fail startup validation.
The new session can update the display only after validation succeeds.
The previous final frame stays available through unsuccessful cleanup.
While restoring a tab or capturing the last frame after disconnection,
the application keeps the queued frame until it has a replacement.
If capture fails, it draws the queued frame or keeps the last displayed
frame. A capture error cannot replace an existing connection failure.
If a viewport update intervenes during resize, the tab requests current
output instead of publishing the older resize result.

The diagnostic `--render-check` exercises these interleavings. Its combined
error case injects a transport failure followed by a resource limit during
final capture. The test verifies that the original reason stays visible.
The native UTF-8 test and one mixed trial with both optimizations passed.
The trial contains 12 fresh scrolls and four distinct checkpoints.
The comparison guard tests passed. Recomputing the report from the
previously saved 24 trials before and after sharing the sorted samples
produced byte-identical Markdown.

The short probes used the review hosts from
`artifacts/review-reconnect-2633e56-1217`. Each condition and its control
ran three times. The SSH and quota hosts used the DLL from the ZIP. Only
the diagnostic host deliberately delayed resize publication.

| Probe | Forced condition | Control |
| --- | --- | --- |
| SSH reconnect | 3/3 channel closes before validation preserved the old line and failure reason | 3/3 new connections replaced old output |
| Live restore | 3/3 quota failures displayed the queued line | 3/3 successful refreshes displayed it |
| Final capture | 3/3 quota failures displayed the queued line | 3/3 successful captures displayed it |
| Resize publication | 3/3 late results preserved the newer line through tab restoration | 3/3 normal results preserved it |

The candidate directory contains `ssh-*.log`, `more-*.log`,
`capture-*.log` and `order-*.log` for these probes. The 430 extracted
files matched the distribution manifest. Native loading, ABI 49 and the
33 Rust source hashes passed verification.
All seven packaged application scenarios passed, covering UTF-8 reception,
disconnected tabs, drawing, focus, IME, search and broadcast input.
One repeat of each previous TCP refusal timing and both Telnet resize
notification conditions also passed (five cases).

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt (394 inputs) | `D9A9D970876E87769D08715F000622BF2DEBA2E56560733EBF628C55ECA55DA5` |
| TabTty-win-x64.zip | `23F0B2DFEAA49744331E745B284D8EEA49599A0C92135B9A4076B1E698EB7C21` |
| Packaged TabTty.dll | `DDDB684FF6D0C5D704704BEEF0754D127B23B43FF172DF512B5C63277AF3D425` |
| Diagnostic TabTty.dll | `D793CF8C83C98C797E79467C592A6B97D9F0FACD6EB8BCFA27BA65C44DD4EA79` |

## Reconnect and resize follow-up, 2026-12-17 JST

**Short checks only.** The previous local candidate is in
`artifacts/restore-reconnect`. The formal 20-session runs and full
24-trial comparison below cover earlier builds. The reviewer will run
those checks for the new candidate. Clean Windows testing remains deferred.

The previous build dropped a queued final frame at the start of a reconnect.
It also treated a committed reflow as idle while the size notification was
still pending. The diagnostic `--render-check` reproduced both failures.
It now exercises a refused reconnect both while hidden and while waiting for
the first drawing. It also holds publication of a resize and compares the
first restored drawing with the committed Rust snapshot, with no new input.

The application and diagnostics now use the same received byte count at
the start of each viewport capture. One mixed trial with both optimizations
enabled (`mixed.json`) passed all 12 scroll freshness checks and the four
checkpoint checks. The comparison guard tests passed.

The review harnesses from `artifacts/review-eof-2633e56-1217` ran against
the application DLL extracted from this ZIP. The three test directories
each matched all seven application, dependency and terminal manifest files
checked against the distribution. All 430 extracted files matched the
distribution manifest. Native loading and ABI 49 checks passed.
All seven short regression scenarios passed with the extracted DLLs,
covering native UTF-8 reception, disconnected tabs, terminal drawing,
focus, IME, search and split-pane broadcast input.

| Packaged application, three trials per condition | Observed result |
| --- | --- |
| Refused reconnect after final drawing | 3/3 retained the final line |
| Refused reconnect while hidden | 3/3 first drawings included the final line |
| Refused reconnect after restore, before final drawing | 3/3 first drawings included the final line |
| Resize with normal notification | 3/3 first drawings showed 57 columns and 3 rows |
| Resize with Telnet size notification held | 3/3 first drawings showed 57 columns and 3 rows before release |

All nine reconnect trials reported the connection refusal and retained
the last line across another switch away and back. The resize trials
started at 83 columns and 2 rows and received no additional payload.
See `reconnect-*.log` and `resize-*.log` in `artifacts/restore-reconnect`.

| Candidate file | SHA-256 |
| --- | --- |
| source-hashes.txt (394 inputs) | `F6AF4E0F8F7A510F31E87E61DAE7C189AFAD2C35C10288FEFD37FDCBBF7E215F` |
| TabTty-win-x64.zip | `41FBE0EA51EED9714B8486A30C0686AAB620CBD9C5FFADD028AC45ADFE0084B2` |
| Packaged TabTty.dll | `C598FC08CAB1EAB237F9DC6E3AA17AD7637DF5A65F50A2904843564A0F497A49` |
| Diagnostic TabTty.dll | `92C31FFE8ED62615ABE8A02EA74A9F4AAA4CB383CF750D8498A3A25E343893A3` |

## Disconnect restoration follow-up, 2026-12-17 JST

**Short checks only.** The application in `artifacts/restore-eof` supersedes
the candidate measured below. A hidden tab could receive its last line and
lose the live session reference before its final snapshot was available.
Restoring the tab during that interval reported a completed drawing of the
previous snapshot. Delaying the capture by 180 ms reproduced the problem.

The tab now tracks the pending final capture after detaching the session.
It discards any older queued viewport and keeps the pane waiting through
disconnection until the final snapshot is applied. On capture failure the
last available snapshot can draw again. The diagnostic `--render-check`
holds the capture through dispatcher idle and exercises both outcomes.
No completed drawing or current-snapshot indication is allowed during the hold.

| Short check | Result |
| --- | --- |
| Extracted application, immediate final capture | 3/3 first drawings included the final line |
| Extracted application, 180 ms delay | 3/3 first drawings included the final line |
| Diagnostic rendering and native UTF-8 checks | Passed |
| Extracted DLLs, native UTF-8, disconnected tabs and terminal focus | Passed |
| Distribution contents and dependencies | 430 files matched, native loads and ABI 49 passed |

The review harness logs are `control-1.log` through `control-3.log` and
`restore-1.log` through `restore-3.log` in the follow-up directory.
The new ZIP has no long-running acceptance results yet. Those checks belong
to the reviewer. Clean Windows verification remains deferred.

| Follow-up file | SHA-256 |
| --- | --- |
| source-hashes.txt (394 inputs) | `E902AD0FADD283A2CDD85AC9C8E26B5E2EE33D1115B596A36C42ED787F695AE0` |
| TabTty-win-x64.zip | `F7E5A495C22CDEA8A60D9191AD03BAE8CA45CB64DA3B4E419173FA897D5210DC` |
| Packaged TabTty.dll | `E2DB0C735EAA3CB90DEBFCAC35AB9C1E78BFDA05C9D8C3551930B5DDEB16DB50` |
| Diagnostic TabTty.dll | `804BE3B39607638BA2FCF6036DF3C07C1F9459D14DEFBC852002A0964D1BB4F5` |

## Previous candidate acceptance results, 2026-12-17 JST

All [24 diagnostic trials](wpf-rendering-measurements.md) matched the
reference checkpoints, copied range and recordings. Each trace had
three repetitions per configuration. No trial was excluded. The desktop
used Windows build 26300, eight logical processors, .NET 10.0.15,
WPF tier 2 with the default rendering mode, Consolas 11 pt and 96 DPI.
The 1,030 × 764 DIP window had a 720 DIP viewport height. Background CPU
during the active intervals ranged from 4.6% to 24.1%.

The eligible 120-letter row went from 120 submissions to one. A whole
screen went from 4,800 to 40. Each warm scroll with reuse rebuilt one
row and reused 39. Peak shared layout charge across trials was 99,140,096
bytes, below the 134,217,728-byte limit.

| Input | Workload and metric | Reference | Both enabled | Interpretation |
| --- | --- | ---: | ---: | --- |
| Repeating | Browse, scroll latency | 44.98 ms | 31.05 ms | Lower in all three pairs |
| Mixed | Browse, scroll latency | 56.74 ms | 36.54 ms | Lower in all three pairs |
| Repeating | Follow, drawing preparation | 7.79 ms | 2.58 ms | Lower in all three pairs |
| Mixed | Follow, drawing preparation | 7.90 ms | 5.80 ms | Lower in all three pairs |

Times are medians of trial medians. Batching alone gave the lowest
median drawing time for repeating output (2.43 ms). With only row reuse,
repeating scroll latency increased by 19.05 ms in the median comparison
and was higher in each pair. The corresponding mixed result was noisy.
With both enabled, the mixed workload processed 1,808,384 to 1,849,344
bytes by the last write and needed another 277 to 324 ms to draw the tail.
The time to prepare a drawing alone cannot establish total throughput.

### Comparison with the reviewed implementation

Previously, building row drawing groups with both features enabled took
3.48 ms for repeating output and 24.27 ms for mixed output. Recording
commands directly into row visuals reduced those medians to 2.58 and
5.80 ms. With identical mixed blocks in the separate turnover check,
the combined median was 2.30 ms (reference 2.64 ms). The reference also
changed. It now closes the same row contexts inside the measured callback
as the other three paths. The original single-context reference measured
1.64 and 4.10 ms, both lower than the new combined results. The paired
differences in the table apply only to the current four paths.

Two earlier scroll comparisons are superseded. The first could accept
a stale snapshot at row 5,000. The next fixed the tail but allowed row,
page and search visits to finish with newer received bytes still pending.
A mixed trial reproduced this on eight row moves, two pages and one search.
In the current [measurements](wpf-rendering-measurements.md#scroll-freshness),
all 288 visits had a nonnegative byte margin. All 286 requests with an
update pending used a replacement snapshot. Each trial verified that
the search match survived new output. The search latencies ranged from
102 to 462 ms. The shorter latencies from the previous checks do not
measure the same behavior.

The first attempt with live search and 195 ms spacing passed 17 of 24
trials. Six failed the search check and one missed the active browsing
checks. Those trials are in `artifacts/render-followup/results/trials.json`.
The next 24 trials in `artifacts/render-followup/final/trials.json` used
the current schedule but checked freshness only on the return to the end.
The current 24 trials are in `artifacts/render-freshness/final/trials.json`.
The traces and scheduled offer rates are unchanged. Resource sampling and
callback classification now share the actual last write as their boundary.
It fell 7.65 ms early to 10.63 ms late during follow and 10.06 to 7.77 ms
early during browsing. An early finish is possible because each chunk is
scheduled at its starting byte offset.

| SHA-256 | Repeating | Mixed |
| --- | --- | --- |
| Cycle | `60DE481A2DEC1F4446B0773E64A5C18E43311DEFD4D86CD48702779A50581EC9` | `475E1A70311C97909926B640CB2283DFFC3A190640E5C21DB722812C9724BF38` |
| Payload and Raw | `76EA56B60D6D34FF17D076D0CB754CD6A2E6B4D99CA589A376097ECA2B75B506` | `078A9EB23B38F216223536E6984D83993F16E7B197BCB0FF5D48CE9D37E05DB3` |
| Text | `DD0B1AECDC332C57E4A86A1FAF5E8E4D06B143F8B3DFBB46A13D6BB72F7A9DC0` | `17E745F20BF73BB8E04423ED5A6ABB655AD91CE6F571391051BD4167CE2774D3` |
| Terminal | `9BA38F5B95537017F46793470C1B3FC3E16608DB4163C89383E82E705F314037` | `354ECC2511238A916A79BADF2E273BF8303B8260DFF6F1C0938864E64A6EADDA` |

### Separate 20-session gates

Both 1,800-second Release workloads passed the existing load and latency
checks. Each scheduled 600 interactions across 20 SSH sessions and verified
all 20 Raw logs, shared-channel input, SFTP rekey, overload and resource
release. Times below are milliseconds.

| Distribution | Received B/s | Local p95 / max | Tab switch p95 | Menu p95 | Input p95 | Stop p95 | Overload stop p95 / max | Disconnect p95 / max |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Equal | 1,048,598 | 80.76 / 215.35 | 90.91 | 51.59 | 12.14 | 12.78 | 1.34 / 2.47 | 1.70 / 10.21 |
| One busy | 1,048,571 | 15.77 / 95.18 | 22.90 | 14.59 | 14.33 | 0.36 | 0.45 / 0.93 | 5.92 / 5.93 |

The 100 ms p95 gate combines switches, menu operations and input. Stop
and disconnect p95 must stay below 250 ms. The two runs were sequential,
after the diagnostic comparison and the normal build's regression checks.
The equal and one-busy runs completed 526 and 546 SFTP transfers,
respectively. Neither had an unexpected disconnect. Peak working sets
were 1,671,229,440 and 317,816,832 bytes. Both reports passed the
offline `Assert-ArchitectureLoad` checks. Local reports are under
`artifacts/render-freshness/gates/`.

- `architecture-equal-1800-208b0d9c94dd479e9c6b972f606908dc.json`
- `architecture-one-busy-1800-0d651e4d18154c7f92b54d7cd94e26b9.json`

#### Equal-load switch latency

The earlier development run reached 87.12 ms overall with other builds
running. The independent ABI 49 review measured 113.34 ms and failed.
These runs used the same workload thresholds. The review and current
results below use 200 switches among 600 interactions. The interval after
layout is the total minus submission delay, dispatcher wait, selection and
layout for each switch. Percentiles use nearest rank on those differences.

| Equal load | Reviewed | Current |
| --- | ---: | ---: |
| Local p95 / max, ms | 113.34 / 637.64 | 80.76 / 215.35 |
| Switch p95, ms | 167.46 | 90.91 |
| After layout p95 / max, ms | 124.58 / 617.62 | 74.86 / 97.90 |
| Switches over 100 ms | 70 | 6 |
| All interactions over 100 ms | 71 | 6 |
| Menu p95, ms | 39.30 | 51.59 |
| Input p95, ms | 26.36 | 12.14 |
| Peak private memory, MiB | 1,672 | 1,524 |

The local p95 passed even though six switches took over 100 ms. The
after-layout interval accounted for over half of four of those six.
Menu p95 was higher than in the independent ABI 49 review.

An intermediate build measured 79.17 ms overall and 88.43 ms for switches.
Its first callback after restoration could still use a capture started
before hiding the tab. This invalidates that run as acceptance evidence for
the current build. The regression case commits A, starts a viewport capture,
hides the tab, commits B and restores the tab before the capture returns to
the dispatcher. The first callback omitted B in three of three reproductions
before the fix. Both the packaged and diagnostic builds included B in three
of three reproductions each after the fix. The current workload continues
to time the first completed drawing of the restored snapshot.

### Distribution identity and scope

The [#309](https://github.com/TabTty/TabTty/issues/309) and
[#39](https://github.com/TabTty/TabTty/issues/39) evidence below uses the
working tree based on `2633e56c0a3f67bbf430704087f61a35d7641c72`, SDK
10.0.404 and Rust terminal ABI 49. The local output directory is
`artifacts/render-freshness`. The workload field `packageSha256`
identifies the loaded application DLL. The ZIP has a separate digest.
Both completed workload reports matched the packaged application hash.

| File | SHA-256 |
| --- | --- |
| source-hashes.txt (working tree source, tests and build files) | `B1CE486712436D66B505FE4C423002D162C77A15B700D42861D3171288105385` |
| TabTty-win-x64.zip | `BFB468E49F230B44C2CBF5C99133AD36EC3C8708C0A27E1C71887B5262DC0680` |
| Packaged TabTty.dll | `1025FC8BF1CFDD671709F5EB273FE61F5BCECD26296934271D3555B4EF7D2869` |
| Packaged TabTty.Core.dll | `5E7E040884D18FD2C50168E49DED33E24342B53B06A3B23540174E0B6C9B3D9C` |
| Diagnostic TabTty.dll | `2058634D219E63B3BCB2467D271C63F1D8A1A773987D600EC9252A11253C3A8C` |

All 430 files extracted from the ZIP matched the distribution manifest.
The host check verified the self-contained runtime files, localized resources,
native library loading and ABI. The workloads load the extracted application,
core, Japanese resources and native DLLs in the test host. Clean Windows
installation and startup are deferred until the remaining changes are ready.
Physical COM validation remains deferred to #45.

The existing `BroadcastInput.cs` working-tree change shares mouse delivery
reporting between normal sends and cancellation cleanup for #318.
It is separate from the rendering changes and was left untouched.

Both used Rust library
`24418E3DBA4BE3D319D7C527A8311D81659A45FFCCDDD085F497B7A77B54E4A0`.
All 33 source digests in the local Rust build manifest matched this checkout.
The packaged DLLs passed the terminal visual, focus restoration, IME,
native UTF-8 presentation, search, disconnected tab and broadcast/split
scenarios.

## Reproduce on Windows

Use an interactive Windows x64 desktop with Consolas, the .NET 10 SDK with
WPF, Visual Studio C++ x64 tools and Windows SDK, the Rust MSVC x64
toolchain, native Windows Perl and Node 24. Run from the repository root.
The native preparation script builds the pinned OpenSSL and OpenSSH helper.
The project builds the Rust library from the checkout. Use separate output
directories for the instrumented and normal builds.

```powershell
./eng/Prepare-Native.ps1
dotnet build tests/TabTty.App.Tests -c Release -p:RenderDiagnostics=true -o artifacts/render-test
$test = 'artifacts/render-test/TabTty.App.Tests.dll'
dotnet $test --render-check
node tests/fixtures/compare-rendering.cjs artifacts/render-results $test
node tests/fixtures/test-render-guards.cjs artifacts/render-results/mixed-1-both.json
dotnet $test --render-turnover artifacts/render-results/mixed.bin
```

The comparison runs the drawing checks first. It writes both input cycles,
per-process JSON, an ordered `trials.json` including failures, and
`measurements.md`. Choose a new results directory for each comparison.
The runner returns failure on missing work, unmatched evidence or a failed
trial. An unavailable interactive desktop produces `NOT RUN` and exit code 2.
The guard tests remove and duplicate checkpoints, invalidate search and
scroll evidence, alter the time boundary and simulate an unavailable
desktop. The separate turnover test alternates
the order of two WPF views of the same 40-row replacements. After eight
warm-up blocks, it flags a doubling of the median drawing time over 24
blocks as a diagnostic regression. Both runners average the two center
samples for an even count. The release thresholds are unchanged.
Regenerate the tables from saved samples using the same
[validation rules](../../tests/fixtures/render-validation.cjs) as a fresh run.
The command preserves recorded failures and rechecks the input, path,
repetition, individual measurements and agreement with the reference.
For both workloads, require zero grouped cells when batching is disabled
and zero reused rows when reuse is disabled. Apply these rules during
active output and drain. Enabled optimizations may have no work during
drain. Each callback accounts for 40 rows in this fixed viewport.
The sum of reused and rebuilt rows must equal 40 times the drawing
sample count. Only rebuilt rows submit text, with at most 120 cells
per row. A grouped run covers 2 to 120 cells. For G grouped cells,
at most floor(G / 2) submissions can be grouped. Count every remaining
submission as at least one additional cell when checking row capacity.
An interval without drawings must have zero drawing counters.
It computes SHA-256 directly from each deterministic generator and checks
the declared trace, the byte counts and the full supplied payload, including
warm-up data. This still detects substitution when the reference was also
replaced. Required durations and counters must be finite and nonnegative.
The signed write delta can be negative. A short drain can have empty
sample arrays and a null background CPU percentage.
Validate the fixed action sequence and the four viewport ranges even
when the reference contains the same values. Scroll byte positions must
advance or stay equal within the browsing input. Both panes must agree
on retained output, visible cells and cursor after returning to the end.
Reports without the observations below lack evidence of what happened
between checkpoints. Keep those records for historical use and exclude
them from current comparisons. Missing evidence alone does not show that
the original drawing was stale.
It writes the report and returns exit code 1 for invalid or incomplete
results. Use a separate output path when evaluating historical results.

```powershell
node tests/fixtures/summarize-rendering.cjs artifacts/render-results/trials.json artifacts/render-results/measurements.md
```

For the reviewer's separate [20-session acceptance workloads](resources-and-validation.md#deterministic-performance-workload),
use a normal Release build and the repository's synthetic SSH peer. Start
with an empty fixture directory on a clean checkout. Use a disposable
fixture key and keep the desktop available to the test windows.

```powershell
$release = 'artifacts/render-package'
./eng/Publish.ps1 -OutputDirectory $release
$dist = (Resolve-Path $release).Path
Get-ChildItem $dist -Recurse -File -Force | Sort-Object FullName | ForEach-Object {
    (Get-FileHash -LiteralPath $_.FullName).Hash + ' ' + [IO.Path]::GetRelativePath($dist, $_.FullName)
} | Set-Content artifacts/distribution-hashes.txt -Encoding utf8
Expand-Archive "$dist.zip" artifacts/render-extracted
$package = 'artifacts/render-extracted/render-package'
pwsh -NoProfile -File ./eng/Test-SessionPackage.ps1 -Distribution $package -EvidenceDirectory artifacts
if ($LASTEXITCODE) { throw 'Distribution verification failed' }
dotnet build tests/TabTty.App.Tests -c Release -o artifacts/render-product
foreach ($name in 'TabTty.dll','TabTty.Core.dll','ja/TabTty.resources.dll','ja/TabTty.Core.resources.dll','libcrypto-3-x64.dll','TabTty.Native.dll','tabtty_terminal.dll') {
    $destination = "artifacts/render-product/$name"
    Copy-Item -LiteralPath "$package/$name" -Destination $destination -Force
    if ((Get-FileHash "$package/$name").Hash -ne (Get-FileHash $destination).Hash) { throw $name }
}
$product = 'artifacts/render-product/TabTty.App.Tests.dll'
dotnet $product --visual-check terminal
dotnet $product --visual-check terminal-focus
dotnet $product --visual-check terminal-ime
dotnet $product --native-utf8-baseline
dotnet $product --terminal-search-moves
dotnet $product --disconnected-tabs
dotnet $product --broadcast-splits
New-Item -ItemType Directory -Path artifacts/interop-ssh
Copy-Item tests/fixtures/prepare-ssh-peer.cjs artifacts/interop-ssh
Push-Location artifacts/interop-ssh
npm install --ignore-scripts --save-exact ssh2@1.17.0
node prepare-ssh-peer.cjs
node -e "require('node:fs').writeFileSync('fixture_host', require('ssh2').utils.generateKeyPairSync('ed25519').private, {flag:'wx'})"
Pop-Location
./eng/Test-ArchitectureWorkload.ps1 -Distribution equal -Seconds 1800 -TestAssembly $product
./eng/Test-ArchitectureWorkload.ps1 -Distribution one-busy -Seconds 1800 -TestAssembly $product
```

## What the checks cover

The product retains the existing WPF cell layout for individual or unsafe
cells. It validates the actual shaped glyph, baseline, nominal width and
outline against the grid before batching. Glyph indices share the charged
font layout entries. A frame can keep its validated indices even if another
layout evicts an entry. Row bodies use the existing per-pane visible-row
cache. Each retained row holds a dispatcher-owned `DrawingVisual` and
a copy of its highlight spans. All four paths record into row visuals.
Disabling reuse rebuilds every row's commands. When the entire viewport
changes at the same height, WPF can replace the commands in place. This
avoids constructing and freezing a per-row drawing tree for each frame.
Cursor and composition overlays stay separate. The application charges
cached drawings and the underlying layouts to the same 128 MiB budget.
During a pressure test, waiting synchronously for finalizers blocked the
dispatcher. A full layout cache now falls back to uncached drawing without
forcing a collection or waiting for finalizers.

The standalone tests inspect real glyph submissions and render WPF bitmaps
at 96 and 120 DPI. Individual cell clipping affects edge antialiasing.
For the batching comparison the test checks per-cell ink placement within
0.55 device pixels and red and green coverage within 12% plus one full
pixel. Both coverage checks apply even when red ink is insufficient for
a centroid. Adding six green pixels to a blank cell must fail. The test
also checks background continuity. The mixed row must have
byte-identical pixels during output, after a 750 ms pause and dispatcher
idle, and after receiving the same row again. Cached and uncached rows
using the same text path must also match exactly. The checks cover selection, copy, UI Automation,
mixed-width cells, concealment, highlighting, search, IME, cursor overlays,
reflow, screen changes, history eviction, font and DPI changes, and low
cache space. The native UTF-8 scenario covers hidden and minimized views.
When a hidden tab has pending output, its first completed drawing on
restoration must include the new output. A queued final frame remains
available until a new connection succeeds, including after a refused
reconnect or a channel close during startup validation. If a replacement
snapshot is unavailable, the first drawing uses the most recent available
output. Show a separate warning while the view is stale. Keep connection
and recording state intact, including any transport failure. Clear the
warning on successful capture, including a retry after disconnection.
Releasing a disconnected session cancels its outstanding retry. Keep
the warning if a reconnect is refused or fails startup validation, even
after hiding and restoring the tab again. Show the connection failure
alongside it until a new attempt changes the connection state.
Distinguish a resize rejected before reflow from a failed capture after
reflow. Retrying the capture alone cannot apply a rejected resize.
The fallback also covers a reconnect that interrupts a retry from a disconnected
session. Clearing the drawing layers invalidates the previous completion
until the pane draws again. A failed reconnect cannot supply an AI sharing target for a screen
retained from another connection. An outstanding resize requires a fresh
snapshot on restoration even when the received byte count is unchanged.
That requirement survives failed post-reflow captures even if the grid
returns to its initial dimensions. Compare the layout epoch as well as the
grid because shrinking the alternate screen can discard text. A rejected resize
leaves the committed size unchanged and restoration retries the requested
size before the first capture. Failed viewport requests remain eligible
for retry on activation, including local echo and a silent reconnect.
Restoration invalidates
captures and resize results started in an older generation. The regular snapshot
schedule and the acceptance workload's viewport completion check are unchanged.

## Comparison protocol

Each process uses the same Release WPF application and a real loopback
Telnet session with Rust processing. The test build alone can disable
batching or reuse, count submissions and intercept the final clipboard
write. The [path definitions](../../tests/fixtures/render-paths.json) are
embedded in the diagnostic runner and read by the comparison scripts.
The [trial plan](../../tests/fixtures/render-plan.cjs) supplies the inputs
and repetition count to both measurement and reporting. The summary pairs
results by repetition number. A duplicate or missing repetition makes
the affected comparison inconclusive.
The four paths are reference, batch, reuse and both. The order
reverses on alternate repetitions and between input cycles. Each path
runs three times per cycle. Frame scheduling and highlight delays use the
application defaults with one enabled `ERROR` rule.

The existing [cycle generator](../../tests/fixtures/generate-workload.cjs)
and the [mixed generator](../../tests/fixtures/generate-mixed-render.cjs)
produce 4,096 UTF-8 lines each. The mixed generator uses seed 313, Japanese
text, varying ANSI colors, combining marks, wide characters and CR edits.
The fixture repeats complete lines up to each byte target, adds CRLF
boundaries and overwrites `END` with `DONE` as a completion check.

1. Warm a 120 × 40 session with 5,000 retained rows, ending with 40 rows
   of 120 letters. Count actual WPF runs on the full screen. Offer about
   2 MiB over 2 seconds in 8 KiB writes while following the tail.
2. Warm the same session again and split side by side. Each pane displays
   a portion of the same grid. Check the first callback moving from seed
   row 4400 to 4399. Offer about 288 KiB over 3 seconds in 1 KiB writes,
   keeping the numbered targets within retained history.
3. Starting at 150 ms, schedule actions 150 ms apart independently of
   rendering. Visit 4398 through 4395 and back to 4399 one row at a time,
   page to 4359 and 4319, select and copy across two lines, find 4239 and
   return to the end 500 ms after requesting search. Verify ordered visits by row identity and revision
   after mapping through eviction. The recorded schedule is the one used
   to dispatch the operations. Use the tab's search field and Next Match
   command. Verify the current match remains on the same text through
   fresh output. At search completion and immediately before End, verify
   that the entire match lies within the painted rows and columns and that
   both ranges agree with the scroll position. Map text offsets to terminal
   cells before comparing columns. Record the row, match columns and
   half-open viewport ranges in `searchAtCompletion` and `searchBeforeEnd`.
   If another snapshot arrives before the scroll viewer applies an
   offset, preserve the requested history row across further evictions.
   Exercise pending row, page, search, accessibility and End requests
   before layout. Verify the identity of the first painted row after each
   of two consecutive evictions at 100% and 125% DPI. Include a native
   page command between snapshots and a split before its first layout.
   At the live end, align the first visible row to the top or the last
   row to the bottom through UI Automation. Both zero-distance requests
   must leave the pane following new output.
   The other pane must stay at the end without selection or a current match.
   Check every tail drawing against the ordered snapshot, including the
   received byte boundary and the last row's identity, revision and text.
   Require progress through the search request before End and through the
   full input after settling. Bytes received while a capture is in flight
   may belong to a later drawing. A stale drawing fails the run even if
   the next drawing catches up.
   Save `follow.tailAtSettlement`, `browse.tailBeforeEnd` and
   `browse.tailAtSettlement`. Each records the cumulative `StaleDrawings`
   for that workload, whether the last row `Changed`, and the absolute
   `RequiredBytes` and `RenderedBytes` positions. Require zero stale
   drawings and a changed row at each point. Derive settlement positions
   from the generated payloads including both warm-ups as applicable.
   Before End, require the search request's position and check that the
   rendered position lies between the search and End requests. Preserve
   both `searchSurvived` and `searchLost` so a later recovery cannot
   hide a lost match.
   Every scroll requires a completed drawing from a snapshot captured
   after at least the request's received byte count. If an update
   was pending, the snapshot must also differ from the request-time one.
   The retained count can stay at 5,000 through many evictions.
4. Compare retained text and soft wraps, visible cells, cursor position,
   WPF glyph origins, indices, fonts, colors and geometry at four settled
   checkpoints. Verify the phase and pane in order (follow/tail,
   warm/history, browse/tail, browse/history). Check the copied range.
   After EOF, compare Raw against
   the full supplied payload and Text and Terminal against the respective
   reference digests. All configurations must agree.

Drawing time ends at the end of the WPF drawing callback. Snapshot time
includes the asynchronous viewport request and return to the dispatcher.
Scroll latency begins at the scheduled time and ends at the first callback
showing the target. Acceptance ends when the local action returns. These
times exclude monitor presentation. The tables separate callbacks during
the offer from those completing during drain. The producer publishes the
boundary immediately after its final write and samples resource counters
there. The tables report the planned duration, actual final write time,
signed difference and rate over the actual offer. CPU and allocation
include the loopback producer and test harness. System CPU outside the
process is estimated from Windows system counters. Short drains may have
no measurable system CPU tick. EOF and the idle checkpoint waits are
outside both timed workloads.
