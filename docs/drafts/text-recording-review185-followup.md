# Text recording: Review 185 implementation follow-up

Date: 2026-12-10. Baseline: `70AC17FC`; issue #271 remains open.

> This report describes the former edited-row Text implementation. Its byte expectations, DLL results and open rewrite-policy question are historical. Current acceptance uses the [Text receive contract](../specification/text-log-format.md) and [Terminal display contract](../specification/terminal-log-format.md).

## Scope

This follow-up fixes the reported recording defects independently of the
unresolved policy for writing `Y`, then `X`, then `Y` at the same display
position. The user requested a discussion of that policy after the independent
work is complete. Its current behavior has not been selected as a new policy
or changed by this follow-up.

## Changes and causal checks

- A surviving positioned suffix keeps the gap it introduced before the
  transported suffix. Reflow preserves both the body and its receipt when the
  new input survives. Erasing that input before submission restores the old
  body; erasing it after submission makes the restored body due again.
- Consumed tab slots retain their provenance when empty, when erased again,
  and when rewritten. Current glyph occupancy, original tab membership and
  submission state remain separate. The erase fallback observes the same
  reflow-width boundary as the main tab calculation and cannot override an
  already evaluated projection or count the other half of a wide glyph outside
  its original tab.
- A line separated before an edit cannot commit that edit just because its
  historic logical ID matches. The active recording span constrains retirement.
- A fully replaced fragment submits its own cells. Its receipt does not reopen
  an unchanged sibling or destroy a surviving sibling's undo comparison.
  Layout-link maintenance still runs: skipping the entire replacement block
  regressed an older scroll case, so only submission-state changes are excluded.
- Gap ownership follows the surviving positioned glyph or received space.
  A zero-width mark at the beginning of a gap does not own the space after it.
  Reflow carries an already established connection to the following positioned
  glyph rather than creating a new gap owner from the physical row alone.

Adjacent checks also exposed loss of consumed-tab provenance after a repeated
empty erase. A second check found that protecting only an unchanged middle
fragment was insufficient: the still-edited suffix also needs its restoration
comparison after the independent replacement retires. Both cases have permanent
regression coverage, including real-change controls.

## Test design

Every added ABI scenario compares preparation, edit, resize, retirement,
CRLF and flush receipts with independently specified expected bytes. It also
checks two subsequent empty flushes. Final screen agreement alone is not an
oracle. Histories vary the edit owner and submitted/moved fragment separately;
cell cases vary whole, ascending and descending erasure, repeated empty erasure,
intermediate submission and width changes. Root cases pair retained and erased
input, submitted and unsubmitted input, and widths on both sides of a boundary.

Six Rust regression tests cover previously separated owners, complete
replacement receipts, retained addressed suffixes, rewritten consumed slots,
restorable surviving edits after replacement retirement, and erasure in a
narrow display fragment. Existing tests remain enabled.

## Performance and memory

The tab-provenance fallback is excluded from ordinary ASCII rows. A positive
position witness and a checked empty interval are cached separately; edits
invalidate only the part they overlap, and column shifts reset the cache.
This avoids rescanning unchanged ranges on every one-cell erase.

The cache uses four data bytes and changes the aligned Windows x64 internal
`Row` size from 288 to 296 bytes. The existing resource accounting charges the
larger row. One admission test's fixed metadata allowance was updated by the
five-copy, bounded row-capacity charge (8 bytes per row), preserving its receive
headroom and history-visit assertion; the production resource limit and rejection
rules were not relaxed. This is an explicit memory cost, not a free optimization.

## Specification and deferred discussion

The English and Japanese recording specifications now clarify that full
replacement is classified by the inherited cells actually submitted, whether
submission is caused by flush, CRLF or retirement. They also give the byte-order
pair `Q    K  Y~` while the positioned `~` survives and `Q    KY` after its
unsubmitted cancellation. A historically shared ID alone does not connect a
later edit to an already separated line.

The remaining choice is whether `Y -> X -> Y`, without an intervening receipt,
retains the explicit position acquired when `X` was written or restores the old
wrap-derived position of `Y`. The existing diagnostic example has suffix `KY`
before editing and `K` + 12 spaces + `Y` under the current retention behavior.
Repeating the same `Y` without first changing it currently produces no receipt.
Neither option is adopted here. If the intermediate `X` has actually been
submitted, restoring the body requires a new receipt under either option.

## Validation

Final validation is recorded in `artifacts/r191/validation.json`; per-operation
matrices, baseline comparisons and instrumentation are under `artifacts/r191`.
Final Windows x64 Release candidate:
`0E811F84399FD2B3622B7B66B8D8099F59DFED122999E67DC55C3CB50E5E8962`
(`0E811F84`), packaged in
`artifacts/terminal-followups-271/native-review185-final`.

| Check | Result |
|---|---|
| Existing ABI matrices | 188,924 paths passed |
| Added receipt-by-receipt matrices | 32,952 paths passed |
| Combined ABI matrices | 221,876 paths passed |
| Original acceptance / resource quota | 24 / 171 paths passed |
| Rust Debug / Release | 720 / 720 tests passed |
| Core / App | 107 tests / UTF-8 baseline passed |
| Performance | 86 current and 64 preceding conditions passed |
| Build integrity | 14 inputs and all 3 bundled DLL copies match |
| Managed Release builds | All 3 logs contain zero warnings and zero errors |
| Deferred position policy | All 6 diagnostic receipts unchanged from baseline |

For the 1,000-column ASCII example, the new provenance scan visits zero cells
(previously 32,000 across the two models). In the 500-column repeated-position
example, range probes fall from 10,688 to 334; the unchanged interval is reused.
These are instrumented visits, not elapsed-time claims. The instrumented
candidate and final public DLL produce identical receipts in all 86 current
performance conditions. The 64 preceding conditions retain their improvements.

The added path counts are 27 focused, 81 cell, 108 repeated-tab-erasure,
96 root, 1,536 retained/cancelled-suffix, and 31,104 history paths. Counts refer
to executed scenarios, not distinct bugs. The focused baseline reproduces 19
receipt mismatches in 27 paths; the cell baseline fails 27 of 81 paths and the
root baseline fails 92 of 96. Each candidate matrix has zero mismatches.

Core initially stopped at the known sandbox-restricted constants-file read.
Core and App were rerun successfully in the normal Windows user environment;
the final packaged candidate was checked there again. A resource admission
fixture also exposed the aligned cache cost described above; its revised
metadata allowance and the unchanged public quota checks both pass.

Key evidence:

- `artifacts/r191/validation.json` and `audit.py`: final hash and result audit.
- `artifacts/r191/all-previous.log`, `all-recent.log`, `final-r189-*`,
  `final-r190-*`: existing ABI reruns; replay output is isolated from old reports.
- `artifacts/r191/final-history-*`, `final-focus.log`, `final-cell.log`,
  `final-tab-extra.log`, `final-root.log`, `final-root-pairs.log`: new matrices.
- `artifacts/r191/debug-final.log`, `release-final.log`, `core-release.log`,
  `app-release.log`: test results.
- `artifacts/r191/perf-final.log`, `perf-prior.log`, `deferred-choice.log`:
  performance and unchanged-policy checks.

Issue #271 remains open. No issue update, commit or publication was performed.
The undecided position-ownership policy is still reserved for user discussion.
