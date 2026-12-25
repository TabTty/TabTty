# Resource accounting, acceptance, and delivery gates

The budgets below govern admission and failure handling. For measured
workloads, tested configurations and outstanding checks, see
[implementation status](implementation-status.md).

## Internal budgets

| Resource | Bound and accounting |
| --- | --- |
| Terminal grid | 2-1024 columns, 1-512 active rows, additionally active rows <= captured retained-row limit; excess viewport area is unused rather than increasing retention |
| Retained rows | Accepted 100-100000, default 5000, normal active plus scrollback per session; no early eviction to satisfy another budget |
| Terminal state and shared paste envelope | 2 GiB per session for one terminal model including actual Text buffers. Text adds no grid or scrollback. The 4 GiB application envelope counts all retained sessions, including disconnected tabs, shared paste source and common work, and actual per-target paste work once each |
| State charge | At least 64 bytes per allocated cell slot, plus owned text UTF-16 capacity, row/cluster/provenance/index capacities, and native model buffers at their actual allocated sizes; shared immutable buffers counted once only with actual shared ownership |
| Stored cluster spelling | Retain the first 256 Unicode scalars; consume further continuations while advancing bounded complete-stream break state, without length-triggered session failure or an artificial cluster break; width uses the retained prefix |
| Receive queue | 2 MiB and 1024 items per session, 128 MiB application; include outstanding read buffers and source partials |
| CSI/ESC parser | Up to 4,096 parameter and intermediate bytes combined per sequence. Exclude the introducer (`ESC [` for CSI or `ESC` for other escape sequences), the final byte and independently processed controls. Count private prefixes, leading zeros and separators. A CSI with 4,096 parameter bytes and no intermediate bytes occupies 4,099 bytes including its introducer and final byte. Allow up to 32 main parameters with 16 subparameters each. Check numeric arithmetic. |
| String controls | Consume at most 1 MiB per OSC/DCS/SOS/PM/APC string, keeping only bounded recognized fields; overflow is explicit resource failure |
| Input | Existing 2 MiB owned queued/preflight/transmit work per session and 256 queue units, shared by ordinary input and target-specific paste work; retain existing separately reserved codec/bracket closure capacity |
| Shared paste source | One immutable original and common analysis/preview ownership in the 4 GiB application envelope; physical sharing counts once, real copies and overlap count separately |
| Clipboard paste admission | Configurable per-paste source maximum, default 512 MiB of actual UTF-16 text bytes before target encoding; exclude terminating NUL, allocation padding and other clipboard formats; no separate encoded-payload cap. Valid in-limit text confirms for CR/LF or source size >1,024 bytes |
| Automatic replies | 64 KiB and 128 queued replies per session, charged to input budget; no insertion inside an active paste |
| Log payload | Per Rust effect, Text admits 512 KiB and Terminal 256 KiB of UTF-16 LE body bytes, independent of file encoding. Writers share 8 MiB and 4,096 queued items per part across all selected formats and 256 MiB application-wide. See [recording buffers](#recording-buffers). |
| Log I/O | One outstanding write per file, at most 128 application-wide; at most one failed/cancelled prior part group per session, 32 application-wide; retry waits/fails visibly when unavailable |
| File preparation | Four concurrent preparations application-wide; at most eight cancelled-but-incomplete preparations; no repeated new worker per cancellation |
| Activation queue | 64 pending file opens; capacity error on new excess, no existing session closure |
| Background CPU work | At most four terminal-processing workers; at most two search/highlight workers; one running expensive KDF/import worker; no regex on UI/receive/log owner |
| Recomputable caches | 64 MiB application for search/highlight ranges and 128 MiB for glyph/layout snapshots; evict/recompute caches rather than terminal content |
| UIA snapshots | 64 MiB application-wide transient snapshot budget; reserve for the requested full result, or explicitly fail the provider call; no implicit GetText truncation/pagination |

Allocation charges are admission/accounting rules, not an exact process working-
set ceiling; CLR, WPF, OS, graphics, native crypto, and driver overhead differ.
Reserve before mutation/allocation where possible. On budget pressure first
drop recomputable caches and reject/defer new work. Existing hard-state failure
ends only the affected session with available output retained and an explicit
incomplete-capture status. Do not silently alter saved retention, encoding,
handshake, recording selections, or content. A process-level fatal OOM is not
promised recoverable. The reference 20-tab workload fits these accounting
budgets for its ordinary text; measurement must verify actual overhead.

TCP/SSH can stop admitting new payload while backpressure works; resume when
budget becomes available. Serial uses its selected handshake and explicit
overrun policy, not invented lossless backpressure. Unresolvable parser or
terminal-state allocation failure cannot wait forever
while claiming a healthy connection. Log file preparation or a selected format's
first payload write failure fails the connection. A write failure after that
format's first successful payload stops the recording group and keeps the
connection usable. [Recording lifecycle](session-and-recording.md#recording-state-and-boundaries)
A regex timeout suspends the rule. Search/cache pressure degrades only the
recomputable operation.
Long grapheme continuations follow the bounded retention policy; reaching the
256-scalar stored prefix alone is not such a failure. Observations preserve the
authoritative stored spans rather than re-segmenting concatenated prefixes.

The user can configure the per-paste source maximum. Treat the other
engineering limits as internal policy. When tuning them, preserve the
specified retention, feature coverage, failure behavior and acceptance targets.

### Recording buffers

Text reserves space for every eligible character and expanded operation
marker, including pending fragments at cutoff. The 512 KiB limit accommodates
262,144 ASCII characters such as hex digits, at two bytes each. Measure both
native outputs before file encoding. Include buffer growth, overlapping copies
and delivery in peak admission. A recording-only refusal stops the group
without losing valid terminal effects.

The writer charges Raw at its original size and Text and Terminal at the
size of their owned UTF-16 chunks. Count queued, staged, in-flight and
failed-but-owned buffers until release. For [UTF-8 output](session-and-recording.md#log-file-encoding),
reserve a reusable 6 KiB conversion buffer within the part and application
budgets before accepting data. Each serial writer converts at most 4,096
bytes of complete UTF-16 scalars at a time. The 2,048 code units require
at most 6,144 UTF-8 bytes. A full queue can still drain. Keep the buffer
until the last I/O using it completes. Raw-only and UTF-16 LE writers
need no conversion space.

Advance each file position from its prepared end by the actual number of
bytes written. Release the corresponding input charge using the queued size.
For example, `ABC` and `あいう` each occupy six queued bytes. In a UTF-8
file their writes advance by three and nine bytes respectively.

## Shared paste storage and existing input work

The 4 GiB application limit covers terminal state and owned paste data
together. Each session also has a 2 GiB terminal-state limit. Keep one immutable
paste original and common analysis/plan/index/preview ownership at application
scope; targets refer to that storage rather than each retaining a full copy.
Do not charge the whole original again to every target's input allowance.
Real copies, capture/compaction overlap, native/managed handoff, owned pools,
per-target work and delayed cleanup remain charged at actual owned capacity.
A shared allocation is counted once only while ownership is physically shared.

Each target's existing 2 MiB/256-unit input allowance bounds its queued,
preflight and transmit work together with ordinary input. Do not add another
2 MiB paste allowance. Actual paste-related target work also belongs to the
4 GiB application envelope; this is nested admission, not a second physical
allocation. Retain existing encoder/bracket closure reservations and count
those actual capacities in the application envelope. Local-echo terminal state
continues to use terminal-state admission. Other resource domains retain their
existing budgets and ownership.

Reserve controlled capacity before whole-text copies or other owned growth;
size capture before copying, or use bounded capture within reserved storage.
An external clipboard provider may render before the size is known and is not
promised immediately cancellable. Retain bounded ownership of late results;
repeated cancellation must not spawn detached workers. Preview provides access
to the entire immutable text through bounded scalar-safe pages, without one
full-text visual copy or an unbounded per-grapheme index. The per-paste limit
applies to clipboard source data. Its configurable maximum has a
default 512 MiB (536,870,912 bytes). Measure actual UTF-16 text at two bytes per
code unit before target encoding, excluding terminating NUL, allocation padding
and other clipboard formats; count actual CR/LF without normalization. Capture
the saved maximum when the operation starts; later settings changes do not
truncate or cancel it. Source equality is admissible subject to validation and
capacity; greater size rejects the whole operation. No separate encoded-output
cap is added. See [settings persistence](persistence-and-windows.md). Actual peak
ownership still has to fit the shared envelope and existing work limits; the
source setting does not guarantee available memory or preparation duration.

Before the first payload or bracket-start marker, validate the complete input
for every frozen target and reserve its remaining bounded send, Stop and healthy
closure peak. Use reusable target workspace instead of retaining a full encoded
copy per target. Confirmation does not guarantee admission: failed preparation
or reservation sends nothing to any target. Preserve the existing 30-second
broadcast preparation deadline, beginning after required confirmation or when
preparation begins if no confirmation is needed. Dialog time is excluded;
retries do not restart the deadline. Check cancellation and expiry after the
last target's conversion and immediately before first-send commitment.

Use the existing bounded rejection/defer and capacity-wait behavior within
that original deadline. Do not hold multiple session locks while awaiting
capacity; release/retry partial reservations under the same deadline rather
than waiting in a cycle. Do not add a new waiting queue, serialize all pastes,
evict another paste's source, truncate input or spool it to a temporary file.
Independent terminal hard-state, transport and OS allocation failures retain
their existing outcomes; paste admission pressure alone does not close a
healthy session.

Keep actual allocated capacities and future reservations disjoint: consuming
a reservation replaces its charge without double counting. Committed sending
and Stop/closure reuse their held workspace; another operation cannot take it.
Cancellation, a closed window, a detached observer or an expired operation
releases charges only when its workers/results/writes actually release ownership.
The shared 4 GiB limit is an accounting envelope, not an exact process working-
set ceiling, an allocation-success guarantee or an OOM recovery promise. No
independent paste pool, available-memory percentage rule or aggregate-limit
setting is introduced.

Human clipboard confirmation follows [the input contract](session-and-recording.md):
for otherwise valid text within the captured source maximum, show the same
confirmation when it contains CR/LF or exceeds 1,024 source bytes. Both triggers
still show one dialog. At or below 1,024 bytes without CR/LF, neither the text
size nor equality with a configured maximum forces confirmation. Refuse invalid
or over-limit input without prefix transmission. AI-supplied
paste keeps its separate 256 KiB UTF-8 request limit and authorization/confirmation
contract in [AI collaboration](ai-collaboration.md). Shared analysis does not
remove those external limits or move ordinary AI request/transport buffers
into paste ownership.

## Scheduling and immutable results

Process one session sequentially, yielding between batches at approximately
5 ms or 1024 operations. This is a scheduling target, not a preemptive deadline
inside native work. Drain fairly across sessions. Coalesce UI invalidations to
the latest snapshot with a target of at most 60 frames/second per visible tab;
do not discard terminal operations or log data when skipping intermediate paints.
Hidden tabs and tabs in minimized windows continue receiving, updating terminal
state, and logging while periodic snapshot capture, painting, and highlighting
are suspended. When a tab is visible again, present its latest state.

On the normal screen, each visible pane tracks its own idle time. Text
changes, manual scrolling and automatic scrolling with output all restart
the same delay. For example, one pane can keep following new output while
another shows older lines. When scrolling stops in the second pane, its
uncached lines become eligible for highlighting after the delay expires.

If any part of a logical output line is visible, changes anywhere in that
line restart the wait, including edits to wrapped portions outside the pane.
Changes to other lines, shifts in buffer indices that preserve the view and
identical rewrites of the same line leave the deadline unchanged.

Visible lines become eligible immediately when the tab becomes visible again,
the user saves changes to matching rules or suspended rules resume. Style-only edits
apply to valid matches at once. While a pane waits, it keeps valid highlights
and immediately displays matching results from other panes for the same
lines. For uncached lines, worker availability, matching and drawing also
affect when colors appear.

One queued revision per line/set is sufficient; supersede old unstarted work, discard stale results
by session/content/set revision, and retain no history of superseded matches.
Allow at most 100 rules, 4,096 UTF-16 units per pattern, 65,536 per line
and 4,096 enumerated matches per line. Use a 50 ms regex timeout and
approximately 20 ms per cooperative work slice.
Overlong/dense lines receive no partial overlay.

The terminal tab owns the active highlight rule set revision and the rules
suspended in its current session. A timeout in any pane suspends that rule
in every pane of the tab, including panes opened later. The tab observes its
shared suspension state directly and updates its status indicator. Notify once
per suspension. Other tabs using the same set keep their own suspension state.
The C# tab evaluates each logical output line visible in any of its panes
once for the current text and matching rules. A visible wrapped fragment is
enough to keep that line in scope. Panes draw from the shared matches, clipped
to their own viewports. A change of focus preserves those matches. Discard
late results after a content, matching-rule or suspension change. Remap valid
matches after a layout-only reflow.

Release a line's cached result when the last pane showing any part of that
line leaves it. If the line becomes visible again, evaluate it under the
existing worker and memory limits. Show the underlying terminal attributes
until a valid result is available. Check that two panes displaying the same
`ERROR` line use one evaluation, that moving focus leaves the highlight
available, and that scrolling both panes away releases the result.

The tab resolves the profile's highlight rule set selection. An empty selection
turns highlighting off. If a selected set cannot be found, the tab shows a
nonfatal missing-set warning and the panes display the underlying terminal
attributes. The localized missing-set warning takes precedence over the
suspension status and updates on a display-language change. Resume from the
tab refreshes all panes.

When a rule is suspended, remove its styling from all panes immediately.
If the remaining rules already establish the correct style for a range, draw it
at once. Where the style is uncertain, show the terminal's underlying attributes,
including received ANSI colors, until reevaluation determines the style.
Reception and drawing continue during reevaluation.

**Resume highlight rules** in any pane resumes all suspended rules in that
tab. Saving a change to a suspended rule's pattern or Ignore case setting
clears the suspension for that rule. Changes to its name, style, position or
enabled flag alone preserve the suspension, as do edits to other rules.
Reuse valid match spans after a style-only edit. Only enabled rules are
evaluated. A fresh terminal session starts with no suspended rules.

Search remains literal, ordinal case-insensitive by default, normal retained
content only, query <=1024 UTF-16 units. Cache at most 10000 matches but continue
bounded navigation through uncached content; reaching the cache cap is not the
end of search. Bound work by the same revision/cancellation and worker policy.
Terminal content, selection/copy, logging, and transport never wait for a match.

One search owner per terminal tab manages the query, case option, search work,
shared match ranges and their memory reservation. Each pane keeps its own
current match. With no current match, Next starts at the beginning of the
invoking pane's visible area and Previous starts at its end.

Each pane's current match follows the original characters. If an edit
removes those characters, clear the current match and its white outline
even if the same text is retyped at the same position before the next
display update. When the retained text is unchanged, keep the shared
highlights and count.

For example, show `B1 B2` in two panes on the normal screen. Search for
`B` and use Next to outline the first B in one pane. Erase the line and
write `B1 B2` again in a single update. Both panes still highlight both
occurrences in yellow. The count stays at two and the outline disappears.
With the entire line visible, Next selects the first B again.

Now select the second B in the other pane. Redrawing that B in place
without erasing it preserves both outlines. Erasing just the second B
and retyping it clears only the second pane's outline.

Use both the visible row and column for that initial search position. If a
match fits horizontally, scroll the invoking pane only as far as needed to
show the whole match. A fully visible match requires no horizontal movement.
If a match is wider than the pane, reveal its start for Next and its end for
Previous. For example, with columns 40 through 69 visible and matches on the
first visible row at columns 3 and 50, the first Next selects column 50
without scrolling. A subsequent one-cell match at column 75 moves the pane
six columns to the right. Check that the other pane and the session grid keep
their positions and dimensions respectively.

Apply explicit Next and Previous commands in the order invoked for each pane,
even while an earlier match is still being located or the count is pending.
For example, if the next matches are on rows 55 and 59, two presses of Next
reach row 59 whether the second press arrives before or after row 55 appears.
Changing focus leaves pending moves with their invoking pane. Changing the
query or case option, or closing the search bar, discards pending moves for
the previous search. Editing either search condition refreshes highlights
and the count while preserving every pane's scroll position.

Closing the search bar cancels navigation and aggregation, clears match
overlays and releases the retained-result reservation. Keep the query and case
option for reopening in the same tab. Removing the tab ends its search owner
and releases the retained results immediately. Discard late results from either
operation. Each cancelled operation retains its worker slot and temporary
workspace until its work finishes. Moving a tab preserves its search state.

When the tab [displays a new session after reconnect](broadcast-and-split-views.md#shared-grid-and-independent-views),
keep the query and case option. Clear each pane's current match and
discard pending moves and late results from the previous session.
If search is open, refresh the highlights and count on the new content
without moving any pane to a match.

Next and Previous use a bounded directional search. As soon as the nearest
match in the requested direction is certain, reveal and outline it in the
invoking pane, even while the count is pending. Before wrapping, rule
out any match between the navigation anchor and the end in that direction.
A separate bounded background scan uses the same query and case option to
collect shared highlights and update the count. Keep navigation anchors and
navigation callbacks out of the aggregation operation. Publishing its results
preserves each pane's position and current match. Show a searching or partial
state while the count is undetermined. Both operations use the shared worker
and memory limits and discard results superseded by query, case or content
changes.

For a literal search for U+FEFF, count each occurrence in the retained text.
In the invoking pane, draw a thin vertical line at the position of the current
match. For example, searching for U+FEFF in `A` + U+FEFF + `B` yields one
match with the line between A and B. Reserve this marker for the current
search match. A regular-expression highlight that matches only U+FEFF leaves
the neighboring cells' styles intact.

Using comparable long histories and pane positions, record process CPU time,
time to reveal the nearest match and time to finish the count before and after
separating the operations. Preserve the existing resource limits and report any
extra work from scanning history twice.

Within the tab's shared cache of 10,000 match ranges, give matches visible in
its panes priority over offscreen matches. A pane can navigate to and outline
its current match even when that range is outside the cache. Report an exact
10,000 when that is the final count, and show `10,000+` once an additional match
is confirmed.

The [SFTP contract](file-transfer.md#file-management-deadlines-and-limits)
defines separate bounds for transfer batches, channel buffers, requests,
listing and plan metadata, and local provider calls. Bulk transfer work shares
the authenticated transport with the terminal channel and must preserve its
interactive response targets and the terminal and recording budgets above.

## Background receive efficiency objective

For the additional 1-6 receiving-tab workload, improve sustained receiving in
non-selected tabs and minimized windows while keeping whole-process memory
around 1 GB. Keep the configured 5000-row reference retention and all three
logs in the measurement. Record private memory and working-set peaks across
visible-history seeding, hidden reception, EOF/log drain and restoration.
Use decimal GB (1,000,000,000 bytes) and state whether peaks exceed that reference;
do not substitute terminal accounting charges or a headless core measurement.

Treat 1 GB as a measurement target for this workload. The internal admission
budgets and the 20-session acceptance workload apply independently. Keep
retention and output intact. See [WPF measurements](wpf-rendering-validation.md).

## Highlight responsiveness and load checks

Exercise automatic scrolling, manual scrolling and browsing history in one
pane while another follows live output. Use the [reference cycle and ten
patterns](#deterministic-performance-workload) and repeat with 100 enabled
rules and dense matches.

For an uncached matching line, measure from the last change to evaluation
start and to the first WPF draw containing the correct highlight. Distinguish
WPF drawing from presentation on the display. Record median and p95 delays,
input and scroll latency, evaluation counts, discarded work, regex CPU time,
redraw counts, drawing time and rule timeouts. Report short runs separately
from formal acceptance.

## Short recording comparisons

For a fixed build, compare recording off, both textual logs in UTF-16 LE
and both in UTF-8. Keep Raw selection fixed across the two recording runs.
For the mixed reference (Text in UTF-8 and Terminal in UTF-16 LE), identify
the separate build and workload in the evidence. The profile always selects
one encoding for both files.

Exercise ASCII, Japanese, supplementary and combining characters, frequent
style and cursor changes, and the [4,096-line cycle](#deterministic-performance-workload).
Report receive throughput, CPU, allocations, GC counts, peak queued bytes
and items, bytes written and UI latency. Check for missing or duplicate
output in every selected file. Report short comparisons separately from the
formal 20-session measurements.

## Deterministic performance workload

The accepted baseline is a recorded Windows 11 x64 PC with >=4 CPU cores,
16 GiB RAM, and local SSD; two windows, one selected tab in each; 20 connected
SSH sessions using aes128-gcm@openssh.com after connection setup, 120x40 grids,
5000 retained rows each, all three logs enabled. It is
a reference machine, not a new installation minimum or a hard tab-count limit.

Define a repeating 4096-line UTF-8 cycle. In the table, `dddd` is the zero-padded
four-digit decimal index 0000-4095, `F` is exactly 96 ASCII X characters, and
backslash escapes name actual CR/LF/ESC bytes (not literal backslashes).

| Index modulo 6 | Exact line construction |
| ---: | --- |
| 0 | `INFO status index=dddd F\n` |
| 1 | `WARN count=dddd F\r\n` |
| 2 | `ERROR code=dddd F\n` |
| 3 | `status index=dddd 接続状態を確認しています F\n` |
| 4 | `\x1B[31mERROR\x1B[0m status index=dddd F\n` |
| 5 | `progress count=dddd 10%\rprogress count=dddd 100% F\r\n` |

Replace only the named `dddd`/`F` placeholders; all other spaces/characters are
literal. Repeat without varying/random content. No delay is
inserted within a logical line, but transport chunk splits cycle 1/7/64/4096
bytes without changing the byte stream. Save
the resulting payload digest and exact encoded cycle with the test report.

Use ten simple patterns per session: `INFO`, `WARN`, `ERROR`, `code=[0-9]+`,
`count=[0-9]+`, `[0-9]{4}`, `status`, `progress`, `接続状態`, and `X{16}`;
case-sensitive, all enabled, each an explicit fixed color. Produce a measured
aggregate 1,048,576 terminal-payload bytes/second. Run both equal distribution
and one busy producer (19 other sessions remain connected). After retention
fills, measure each workload for 30 minutes. Do not substitute transport bytes
or generated text characters for received payload bytes.

During each run schedule at least 600 local interactions at deterministic
three-second intervals, rotating tab selection, input acceptance, and opening/
closing a local menu. Measure from original input timestamp, including dispatcher
waiting, to valid current viewport or local queue/control acceptance. Remote
echo/RTT is excluded. Require p95 <=100 ms, and report max/tail stalls as well.
In overload cases measure Cancel/Disconnect acceptance p95 <=250 ms, without
claiming transport/file completion within that time. Record queue peaks,
resource refusals, missed output, log state, actual memory, CPU, and storage.
Missed targets are failures to resolve, not permission to drop output or relax
criteria silently. The [20-session measurements](wpf-rendering-validation.md#formal-acceptance)
apply to the package built from `cef8a9fc`. Evaluate each candidate separately.

Exercise the same terminal response targets with concurrent SFTP upload and
download. Include transfer stalls and rekey on a shared connection. Check Raw
logs against the expected terminal-only digest and report transfer resource
usage separately. See [SFTP acceptance cases](file-transfer.md#acceptance-cases).

## Functional and failure acceptance matrix

The [desktop and device acceptance inventory](desktop-acceptance-inventory.md) tracks the outstanding product-wide checks from initial development onward. It maps each workflow to a pass observation, the required environment and any assistance needed from the user.

| Area | Required checks |
| --- | --- |
| Deployment | Clean supported Windows 11 x64 with no additional runtime installation; bundled native dependencies; absence of optional fonts/device drivers handled as specified |
| Localization/theme | English/Japanese/system language including fallback; live saved theme changes and OS app-preference changes; terminal fixed defaults and ANSI/highlight composition |
| Highlight timing in split panes | Keep one pane following output every 50 ms while scrolling another through older lines every 50 ms. With disjoint views, only the second pane should start matching after scrolling stops. Repeat with identical rewrites and with edits to a hidden fragment of a visible wrapped line. Only the fragment edits restart the wait. Verify that shared lines are evaluated once and cached colors persist while scrolling. |
| Highlight latency and load | With a controlled clock, alternate text changes and manual and automatic scrolling. Check eligibility just before and at expiry of the common delay after the last event. Confirm tab activation and matching-rule changes bypass the wait. Measure [highlight responsiveness and load](#highlight-responsiveness-and-load-checks). |
| Highlight suspension in split panes | Time out a rule in one pane while another pane is evaluating it. Check both panes, a newly opened pane and a separate tab using the same rule set. Verify one notification, removal of the stopped style, and correct underlying colors while the replacement is pending. Resume two suspended rules from the other pane. In a separate case, save a style edit and then a pattern correction to verify that only the correction resumes the affected rule. |
| Highlight status on the tab | Verify that splitting, focusing or closing a pane preserves the tab's suspension indication while a rule remains suspended. Check that an empty set selection leaves highlighting off without a warning and an unresolved selection shows the missing-set warning. |
| Profiles/settings | All transport fields/defaults; basic activation versus editor validation; unknown optional preservation; version/corruption recovery; copied/moved/missing profiles; relative/UNC/case-sensitive/long paths; no secret fields |
| Search navigation before the count is known | Keep the background count pending and invoke Next with a nearby match and a long unsearched tail. The invoking pane reveals the nearest match before aggregation finishes. Completing aggregation preserves both panes' positions and current matches. Repeat with Previous and exercise wrapping in both directions. |
| First navigation in a split tab | Put matches on rows 1, 55, 59 and 90. In a pane showing rows 50–60 with no current match, Next reveals row 55. From the same initial state, Previous reveals row 59. The other pane keeps its position and current match in both cases. |
| Close a tab with cached results during search | Exercise pending navigation and pending aggregation. The retained-result reservation returns on tab removal without waiting for garbage collection. Late results cannot restore highlights or move a pane. Each running operation releases its worker slot and temporary workspace when it exits. |
| Search highlights in split panes | Show early and late output in separate panes with more than 10,000 matches across the tab and only a few visible in each pane. Both visible sets receive highlights within the shared cap. Navigate to an uncached match and verify its outline. Compare exactly 10,000 matches with 10,001 to check the count indicator. |
| Windows | Double-click ordering, modal queue/cancel, shared unlock, last-tab detach/merge, closure racing activation, per-monitor DPI/removal, disconnected retained output |
| Terminal/encoding | Every supported control family and reset; every codec identity; all relevant byte splits; malformed prefixes; JIS/kana/extensions; combining/emoji/right-edge edits/reflow |
| Input | All key/mouse modes, per-connection mouse routing, IME once-only commit, strict whole-unit rejects, preview/control filtering, pacing bounds/remember lifetime, Stop/rekey/disconnect, replies after paste |
| Shared grapheme contract | Pinned independent Unicode vectors; 255/256/257 and longer continuations with complete incoming break state, retained-prefix width and authoritative spans; original outgoing text versus bounded display; independent REP/grid/recording tails |
| Paste admission | One physically shared original; actual copies/capture overlap inside the shared 4 GiB envelope; existing target 2 MiB/256-unit competition with ordinary input; configured source maximum and 1,024-byte/CR-LF confirmation boundaries, in-flight setting capture and bounded full-text preview; reserved send/Stop/closure capacity and actual release; original 30-second broadcast deadline and final preflight expiry check before any send |
| Logging | Exercise Off and all seven format combinations. Compare eligible received bytes for Raw, the [Text conversion examples](text-log-format.md) and the [Terminal capture and threshold examples](terminal-log-format.md) with independent expected bytes at every operation through two ordinary flushes. Cover receive splits, pause/resume, local echo, soft wraps, CR/LF/BS/TAB, history retirement, threshold boundaries, alternate screens, BOM and first payload failure, and EOF/close. Repeat with panes browsing different history rows. |
| Terminal retirement and threshold capture | At the same window size and pending cell count, test two layouts for each trigger. Put all unwritten content in the window showing the latest position, then put one unwritten portion above that window. Verify the initial bytes and the next capture after editing the portion left inside. Scrolling a pane up must produce the same sequence as following the latest output. |
| SFTP | [File transfer acceptance cases](file-transfer.md#acceptance-cases), including an independent SSH/SFTP server, inactive-tab targeting, cross-pane drag-and-drop, recursive file operations, safe overwrite and cancellation, and terminal/Raw isolation under load |
| Storage faults | Partial/late/failed writes, disk full/disconnected share, stalled flush, five-second close choice, retry without replay, initial-file timeout, maximum abandoned-I/O admission |
| Security | Known-answer crypto vectors; key validation, import envelopes and strict UTF-8 passphrase encoding; host-change rejection/replacement; MFA/banners; malformed protocol/KDF/container inputs; vault copy/restore/password-change/conflict; owned-secret cleanup |
| Accessibility | Keyboard-only create/edit/connect/search/copy/paste/move/close; Narrator retained text/selection/caret in EN/JA, no per-line forced announcement; native dialogs and focus recovery |
| Capacity | Baseline above; 100/5000/100000 rows in appropriate single-session cases, 2/120/1024 columns, bursts, inactive/disconnected tabs, many windows, continuous resize, slow disk, regex timeout, serial overrun, hard-limit failure |

Use independent expected byte/state results and external protocol peers; do
not verify a serializer solely by reading it with the same implementation.
Fuzz/inject failures at parsers, cancellation/ownership, and file commits.
Reference-source inspection is evidence for design, not a substitute for these
runtime checks or an independent security review.

### Asynchronous WPF test scenarios

The WPF test runner starts the scenario on the existing STA dispatcher and
continues processing UI work until the task returned by the scenario finishes,
including its asynchronous continuations. End that wait on success, failure
or cancellation and propagate the original result or exception to the caller.
The caller owns scenario selection, ordering, output, exit codes and cleanup.
Scenario-specific deadlines still apply. Tests that observe application exit
or an intermediate dialog keep their existing wait conditions.

Verify the same command's output and exit code before and after refactoring.
Include a failure after an `await` and check that it reaches the existing error
handler and cleanup. A standalone desktop check reports an unavailable desktop
as `NOT RUN` and exits with 2. In the default suite, a visual check with the
same prerequisite reports `NOT RUN` and the suite continues.

## Implementation and release gates

Ship a self-contained Windows x64 ZIP with the .NET 10 WPF application and
the [Rust session and terminal core](native-terminal-core.md). Include the
Rust standard library notices, Microsoft components, OpenSSL 3.5 LTS at a
supported servicing level and the narrowly scoped OpenSSH/OpenBSD private-key
import code. Pin the native source, binary and data hashes and license notices.
Bundle required redistributables and native dependencies so a clean supported
PC needs no separate installation. Prefer native calls through a narrow owned
adapter; do not load crypto providers/libraries from the working directory or
an uncontrolled search path.

Use Windows 11 APIs available from build 22000 as the API baseline, and declare
that minimum in packaging where needed; actual supported editions/releases at
delivery must also be supported by Microsoft and the selected .NET version.
API availability and product support lifetime are different checks. ARM64 is
optional and requires its own matching native binaries/tests if shipped.

Verify [standalone macro launch](../drafts/macro-specification.md),
shared constants, profile approval, post-connection execution, cancellation
and input ownership with the [macro acceptance matrix](../drafts/macro-validation.md).

Before releasing the ZIP, pass the acceptance matrix, complete independent
review of SSH, vault and native secret handling, verify clean-PC deployment,
record dependency and OS support, and reproduce the package. ZIP updates use
manual folder replacement with user data outside program files. Refuse to
overwrite unsupported stores. Exclude automatic updates, automatic upload,
telemetry and crash dumps containing secrets. Review and regression-test
rebuilds for security advisories and runtime or dependency updates.
Before creating the ZIP, require the native build record to identify the pinned
OpenSSL source version and SHA-256. Compare its two output digests against the
packaged OpenSSL DLL and private-key import helper. A missing build record or
a mismatch stops packaging. The build record comes from the trusted build
environment and accompanies the ZIP contents.

For Store distribution, verify publisher and package identity, signing,
association declarations, packaged data resolution, ZIP-to-MSIX transfer,
uninstall retention and certification separately.
