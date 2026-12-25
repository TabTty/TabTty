# Verifying Rust sessions on Windows

Use a matching Rust DLL and managed build from the same checkout. Rust owns
protocol processing and orders session operations. The Windows application
coordinates input authorization, prompts, file writes and presentation.
See [session boundaries](session-and-recording.md), [protocol contracts](transports-and-authentication.md)
and the [package measurements](wpf-rendering-validation.md).

## Focused checks

Build in Release with the [Windows toolchain](implementation-readiness.md#build-on-windows).
Choose the relevant scenario. Run UI checks on an interactive desktop.

```powershell
$core = 'tests/TabTty.Core.Tests/bin/Release/net10.0/TabTty.Core.Tests.dll'
$app = 'tests/TabTty.App.Tests/bin/Release/net10.0-windows/TabTty.App.Tests.dll'
dotnet $core --native-bundle
dotnet $core --session-input-order
dotnet $core --session-recording-order
dotnet $app --render-check
```

| Boundary | Runner and checks |
| --- | --- |
| Native bundle | [Package verifier](../../eng/Test-SessionPackage.ps1) for the extracted package, native loader, build records and file digests. Check startup with missing and mismatched libraries in disposable copies. |
| Telnet | Core `--telnet-session-contracts` and `--telnet-negotiation`. App `--telnet-profile-addresses` for saved profiles, IPv4 and IPv6. Split IAC, CR, negotiation and subnegotiation at each byte. Verify exact payload, local echo transitions, NAWS, replies and retained display. |
| Serial | Core `--serial-session`. App `--serial-profile-error`. Test line settings, a missing or busy port, short writes and pending Windows I/O. Verify output and incomplete recording status on failure. |
| User input and replies | Core `--session-input-order`. Interleave user input, automatic replies, geometry changes, Stop and disconnect across independent tabs. Exercise paste cancellation before and after issue. Compare actual peer bytes with reported completion. |
| Recording | Core `--session-recording-order`, `--recording-formats` and `--recording-names`. Test interval transitions, resizes, EOF and pending writes with a separate file for each selected format. See the [byte and file matrix](../drafts/recording-implementation-verification.md). |
| Ownership | App `--broadcast-splits`, `--ai-collaboration`, `--macro-profile-connect` and `--post-connection-macro`. Verify that denied or revoked input is never sent through another owner. Keep prompts and recording approval bound to the initiating attempt. |
| Profile and SSH | App `--profile-trust`. Core `--ssh-transport`. Exercise malformed identification and signatures, cancellation during trust decisions and stale completions after reconnect. |
| Rendering | App `--render-check`. Check scroll, copy, IME and search against the ordinary WPF renderer. Use [desktop checks](desktop-acceptance-inventory.md) for actual IME, audio, pointer and display behavior. |

Use [Test-SessionProfiles.ps1](../../eng/Test-SessionProfiles.ps1) with the
[SSH peer fixture](../../tests/fixtures/ssh-peer.cjs) and the Node prerequisites
in [reproduction](wpf-rendering-validation.md#reproduction). The script supplies
the port and other arguments required by its selected scenarios.

```powershell
./eng/Test-SessionProfiles.ps1 -Scenario ssh-profile-dialogs,ssh-session-contracts,ssh-send-progress,ssh-directional-eof
./eng/Test-SessionProfiles.ps1 -Scenario ssh-trust-cancel,ssh-prompt-cancel,ssh-prompt-disconnect,ssh-rekey-prompts
./eng/Test-SessionProfiles.ps1 -Scenario mixed-network-profiles,transfer-window-close,sftp-batch,transfer-followups
```

Compare fingerprints and credentials against the configured test peer.
Exercise password, public key, keyboard-interactive and multiple factors.
Cancel pending approvals and replace the session while the result is delayed.
For rekey, check trusted output across approval, rejection during startup
and after shell readiness, and the release of held resources. Check channel
flow control, directional EOF, simultaneous terminal and SFTP traffic, and
transfer-window closure without contaminating terminal data or Raw logging.
Use independent OpenSSH peers for algorithm interoperability.

## Transport state and validation

### Telnet ECHO delivery

`tc_telnet_receive` emits payload lengths and remote ECHO changes directly in
receive order. Verify that the parser needs no intermediate list of signed
positions or separate `tc_negotiation_parse` export.
The parser can negotiate ahead of delivery. The session's `remote_echo`
changes only when delivery reaches the corresponding event.

Feed `A`, IAC WILL ECHO, `B`, IAC IAC, IAC WONT ECHO, `C`, CR and a lone IAC.
In one read expect payload `41 42 FF 43` and events `[1, -1, 2, -2, 1]`.
With `followRemote`, local echo turns off at `-1` and back on at `-2`.
At EOF deliver the pending CR once and report the incomplete command.
Repeat at every split point and compare payload and ECHO boundaries.
Allow 256 changes and 513 events per ordered read, including the final
possibly empty run. The 257th change must report the metadata limit.
With no events requested, compare final ECHO and reply bytes for 256–258
changes in whole and split reads.

### SFTP operations

Use one Rust definition per operation for request planning and encoding,
slot selection, partial header matching and complete reply validation.
Check the wire type, file or control slot, mutation flag, requested read
limit, permitted reply types and lengths against independent vectors.
Opening for read and exclusive creation share OPEN on the wire but differ
in mutation handling. Keep INIT/VERSION separate from numbered requests.

Feed replies one byte at a time, together and out of order. Only a unique
candidate committed by the first length byte earns progress. With a 32 KiB
READ and a READDIR outstanding, a body length of 32,777 alone is ambiguous.
At 32,778 only READDIR qualifies. Check the 256-byte handle limit, the
4 KiB file STATUS limit, the 256 KiB frame body limit and the
[slot and buffer limits](#sftp-and-ssh-buffer-accounting). Reject duplicate,
unknown or premature IDs, empty or oversized DATA, invalid fields and
trailing bytes. Accept STATUS OK only for operations expecting STATUS and
EOF only for READ or READDIR. Verify that a malformed reply cannot complete
another request. Deliver READDIR and a four-byte READ reply in reverse
request order at every byte split. Cancel the READ after the final fragment
and register a replacement before completion. The late reply must fail and
the replacement must still complete once. A matching header retires its
request even when the body fails validation. Reject five bytes of DATA for
that READ. For NAME replies,
require exactly one path for REALPATH and reject `/` in a READDIR entry.

### SSH channel routing

On a connection with enough credit, count one channel OPEN, one SFTP
subsystem request and one INIT before VERSION. Refusal or cancellation
while waiting for subsystem acceptance must close that channel without
INIT. Verify that the terminal still carries input and output. For terminal
startup, withhold the shell request until the PTY reply and delivery of
all earlier payload.

Exercise recipient checks through the Rust multiplexer. It resolves the
local ID once and passes the identified channel to message validation.
The `tc_ssh_mux_route` query uses the same channel table. Verify that there
is no separate `tc_ssh_route_received` export or repeated comparison of the
same recipient ID. Accept confirmation only for a pending OPEN. Reject an
SFTP peer ID already in use by the terminal. A late confirmation after
cancellation permits cleanup only. Check terminal stderr isolation. After
EOF reject DATA and extended DATA but allow credit and CLOSE. After peer
CLOSE ignore further traffic for the same channel until
[retirement](transports-and-authentication.md#closure-failure-and-bounded-ownership).

Reopen SFTP with a fresh local ID and the same peer ID. For the retired
ID, ignore only EOF, CLOSE, CHANNEL_SUCCESS and CHANNEL_FAILURE. Reject
DATA and WINDOW_ADJUST for that ID and all messages for never-issued IDs.
Check that stale replies change neither outstanding requests nor credit
on the replacement or the terminal.

Close a channel after reservation but before issue. Its send returns the
credit once. A rekey wait reserves nothing. After issue, a failed packet
retains its spent credit and uncertain byte range. Compare direct packet
progress with channel progress. For an uncertain final SFTP packet, drain
accepted input before deciding the outcome and retain a matching reply.

### SSH authentication progress

Exercise `tc_ssh_auth_step` and `tc_ssh_auth_decode_reply`. Only the Rust
driver's pending action distinguishes an unsigned probe from a signed
request. Check that neither the Rust nor C# layout carries a separate
`signed` flag and no transition exists solely to set it. Keep stage-specific
password limits separate from the attempt-wide request count. Verify that
`tc_ssh_auth_eligible`, `tc_ssh_auth_transition` and `tc_ssh_auth_result`
are absent from the export table. Rebuild the DLL and managed assembly
together. Compare field offsets and sizes on both sides, including the
36-byte authentication state and the 76-byte enclosing driver.
Keep startup layout and DLL digest checks enabled and reject a mismatched pair.

After host verification, reject success or partial success for a probe,
a mismatched PK_OK and a second PK_OK after signing. Check the exact
session-bound signing input. A signed request can succeed, fail or advance
to another factor on partial success. Verify method order, attempt limits,
no reuse of accepted static factors and credential cleanup on cancellation.

## Physical COM verification

Record the adapter, driver, settings and results under
[#45](https://github.com/TabTty/TabTty/issues/45).
Verify bidirectional traffic and recording, flow control, DTR/RTS ownership,
BREAK timing and cleanup, unplug during a pending read, port reuse and
concurrent operation with Telnet and SSH. Software and
[virtual COM checks](../drafts/hyper-v-serial-validation.md) cover a subset.
With a controlled writer, delay completion until a replacement session starts.
Check the original session closes once and the replacement sees no stale input.

## Workload integrity

Schedule interaction zero at measurement start and each subsequent
interaction three seconds after the preceding *scheduled* time. Record
`SubmittedElapsedTicks`, `CallbackElapsedTicks` and `CompletedElapsedTicks`
from the same stopwatch in 100 ns units since measurement start. They mark
submission to the dispatcher, entry to the callback and the local result.
Read the clock in the UI callback that observes the result. `TotalMs` must
equal the interval from the scheduled time to that result, including any
delay before submission and all dispatcher waiting. Exclude the subsequent
wait for the measurement task to resume.

- For a tab switch, capture the first rendered current viewport. Record
  `SelectionElapsedTicks` after selecting the tab and `LayoutElapsedTicks`
  when the layout update returns. Check the selection and layout durations
  against those readings and the callback entry. Rendering can finish during
  layout. The next submission waits for both the render and the layout.
- For a menu, verify it opened in the expected window and remains visible
  when the close request runs. Capture the time when the click returns and
  verify the menu collapsed. An intervening dismissal invalidates the sample.
- For input, capture the time immediately after local submission. Check the
  transport outcome separately.

Keep the UTC observations at measurement start, submission and callback.
Compare each interval between consecutive observations to the corresponding
stopwatch interval within 16 ms. The two clocks must also agree on elapsed
time since measurement start within 100 ms at each observation. Consecutive
UTC readings may coincide, including across interactions. Reject any UTC
reversal, even within these bounds. Verify the schedule, ordering and
latency on the stopwatch without either tolerance.

The workload samples each session's cumulative received payload after
protocol processing and admission to the terminal. Local echo, transport
control bytes and delayed file writes do not contribute to the rate. The
producer's baseline counts must match the drained session counters. After
disconnect the runner checks the complete Raw cycle and file sizes separately.

Every tab must finish with a saved recording and no pending release or
recording failure. The shared live and offline checks require 20 saved
recordings, all three sets of logs, complete Raw data, successful pressure
verification, all pressure and disconnect samples, no unexpected disconnect
and a return to the initial transfer storage reservation.

The workload records the final cumulative received payload for each session
in `finalReceived` after disconnect. For each of the 20 sessions, the Raw
file must match the expected cycle and its length must equal that independent
counter. The portion after the baseline must cover at least the earlier
pressure sample. The live and offline checks reject missing counts and a
truncated tail even when the remaining content matches the cycle. Use
[guard checks](../../eng/Test-ArchitectureLoadGuards.ps1) on disposable
copies. Accept gradual UTC drift of 25 ms across an otherwise unchanged run.
Reject a shifted start, a UTC jump, an early submission, missing elapsed
time, omitted dispatch waiting and contradictory switch or completion times.
Keep the original measurements unchanged.

For a short check, run [the workload](../../eng/Test-ArchitectureWorkload.ps1)
with `-Seconds 60` once for `-Distribution equal` and once for
`-Distribution one-busy` on the same build. Use the same fresh
`-OutputDirectory` for the pair. Keep both reports and their counters.
Run `./eng/Test-ArchitectureLoadGuards.ps1 -WorkloadDirectory <directory> -Seconds 60`.

Check each distribution separately. Apply the same timing rules to all
20 interactions, including the first. Sort the `TotalMs` values from
`interactionTiming` in ascending order. The 19th must match `localP95Ms`
and be at most 100 ms. The 20th must match `localMaxMs`. Report both values.

Formal review requires 1,800 seconds and 600 interactions per
distribution. Omit `-Seconds` for those guard checks. See
[measured results](wpf-rendering-validation.md#formal-acceptance).

## SFTP and SSH buffer accounting

The SFTP channel reserves 2 MiB. Its buffer calculation includes the
1 MiB receive ring, a 32 KiB parser chunk, a five-byte partial header,
two 256 KiB control replies, eight 32,777-byte file replies, one shared
65,600-byte outgoing frame, a 32,800-byte SSH message allowance and three
32 KiB blocks for consumers. The sum is 2,064,557 bytes. This is a capacity
calculation. The regression test separately checks allocations during queued
write submissions while the writer is blocked. It does not measure peak
process memory.

Each consumer reserves a block before reading and retains it until its
callback completes, even after channel closure. It returns the request slot
before calling the consumer so a dependent write can proceed. In addition to
the eight active file requests and two active control requests, one batch of
each kind can wait locally. Excess requests fail with a capacity error.
Cancellation returns the waiting slot without submitting a request.

The SSH session reserves its 2 MiB receive budget up front, including the
64 KiB transport workspace and the Rust pump's bounded 64 KiB queue for
replies awaiting approval. Reapproval tests check the reservation during
startup and after shell readiness, approved output and release on rejection.

## SSH channel and packet checks

The SSH channel table has nine 32-bit fields, including the reopen waiter
at offset 32. Rust asserts the size at compile time. Both suites check
all nine offsets, including the two nested Rust channel identities. The
managed runtime checks the 36-byte table size and verifies the native
DLL against the SHA-256 embedded in the managed assembly before loading it.

During rekey, keep the original KEXINIT and the current packet separate.
The receiver opens the current packet in its private wire buffer. It
verifies the EtM tag before advancing CTR and copies the payload only
after verification and return from Rust. The original proposal and reply
are borrowed separately by `tc_ssh_exchange_parts`. Rust supplies ordered
length prefixes and fields to OpenSSL for hashing without concatenating
another copy of the exchange. Install the managed and native updates together.

The isolated Rust allocation check uses an upper bound of 1,572,864 bytes
for the 1 MiB receive ring, 128 KiB source bitmap, 64 KiB transport workspace,
64 KiB approval queue and one 256 KiB proposal. Add the current four-byte
header and tagged wire buffer. The larger of the following two amounts
completes the receive buffer calculation.

- Rust packet scratch measured by the allocator plus the digest output
- The authenticated payload copied after Rust releases its scratch

The maximum tested sum is 2,097,132 bytes for CTR with EtM. The managed
test independently retains a negotiated proposal while reading the next
maximum-sized packet for each tag size. It checks payload integrity and
allocation growth. The checks cover buffer storage, excluding runtime and
provider overhead. Neither the fixed reservation nor cumulative allocation
counts measure process peak memory.

The isolated extension check submits 16,384 distinct names through the
SSH reply API and repeats with a duplicate at the end. The duplicate
index stores two 32-bit offsets for each entry of at least nine wire bytes.
It sorts the offsets in place. The index requires 131,072 bytes in this
case and stays smaller than the packet. This check runs separately from
the rekey packet calculation above.

## Broadcast mouse delivery

The broadcast regression disconnects the source after a reported press.
It tests both delivery and loss of the physical release, then repeats stale
callbacks. Expect one release for the surviving session, one report for
the unavailable session and no outstanding gesture lock.

For a broadcast drag, press left and right at (3,3), move to (8,6) and
lose capture. Repeat with the opposite press order and a source disconnect.
Both releases on each surviving recipient must use (8,6) in press order.
An unconfirmed motion, a skipped recipient or a stale tracking generation
must not change the recipient's last confirmed position. Hold the first
click's release in the writer and start a second click on the same pane.
Expect both press and release pairs in order, even after an old capture
loss notification.

Repeat with tracking mode 1000, which suppresses motion. After a left
press at (3,3) and a right press at (8,6), expect both cancellation
releases at (8,6). If the right button is released at (12,10) first,
expect only the left cancellation release at (12,10). Repeat in reverse
order, after a drag in mode 1002 and after a source disconnect. Compare
the bytes at both peers. For a ten-column recipient, a skipped press at
column 12 leaves the previous position intact. A matching physical
release at column 12 confirms column 10 for that recipient. A partial
or uncertain release may prevent a retry but cannot move another button.

Check physical releases that first reach the peer during cancellation.
Hold two buttons at (2,2) and release one at (12,10). Disconnect one
recipient before the release, or lose capture while the first recipient
is completing it. On each live recipient expect the physical release first,
followed by the remaining button at (12,10). Check both press orders and
both choices of released button. Expect one incident and no repeated send.
With three buttons held, queue two releases in reverse press order. Use
the last confirmed effective coordinate on each recipient for the third
button, including when that recipient clamps the column.
