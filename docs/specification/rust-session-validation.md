# Rust session migration validation

The [R48c Windows candidate](#abi-35-r48c-telnet-negotiation-and-ssh-messages) uses Rust
for Telnet, SSH, SFTP and serial protocol processing and session ordering.
The Windows adapter handles presentation, approvals and recording files.
There is no transport selector. Instructions referring to environment switches
or comparison runs in the historical results apply only to the named builds.

| Issues | Acceptance evidence and outstanding work |
| --- | --- |
| #295–#297 | Saved Telnet profiles, IPv4/IPv6, negotiation, exact bytes and retained output. Run `--telnet-session-contracts` and `--telnet-profile-addresses` in WPF. |
| #298–#299 | `--session-input-order` and `--session-recording-order` cover queued user input and terminal replies, independent tabs, resize, recording intervals and EOF. |
| #300 | The one- and six-tab matrix reports all pairs and the CPU-matched subset. The equal-render comparison did not establish a throughput benefit. |
| #301–#302 | Software verification is complete. `--serial-session` covers saved line settings, missing ports, short writes and pending Windows I/O. [Physical COM verification](#physical-com-verification-after-migration) is deferred until the migration is complete. |
| #303–#306 | `--ssh-transport` checks identification and invalid host signatures. `Test-SessionProfiles.ps1` covers host trust, passwords, public keys, multiple factors and late cancellation. Separate OpenSSH runs cover eight exchanges and five user and host key formats. |
| #307–#308 | Directional EOF, flow control, rekey, separate terminal and SFTP payloads, and transfer-window closure are covered by the Core and WPF suites. |
| #294, #309 | The Windows candidate and workload measurements below reuse the deployment and load gates from [#16](https://github.com/TabTty/TabTty/issues/16) and [#39](https://github.com/TabTty/TabTty/issues/39). The clean Windows guest check remains outstanding. The live three-transport run is part of the deferred COM verification. |

## Physical COM verification after migration

Under the [updated migration plan](https://github.com/TabTty/TabTty/issues/294#issuecomment-7673780483),
physical COM checks do not block the migration or software cutover. Once all
migration work is complete and the hardware is available, record the adapter,
driver, settings and results under [#45](https://github.com/TabTty/TabTty/issues/45).
Verify bidirectional traffic and recording, flow control, DTR/RTS ownership,
BREAK timing and cleanup, unplug during a pending read, port reuse and
concurrent operation with Telnet and SSH. These checks remain unperformed.

The R7 software follow-up used a saved serial profile, controlled receive
completions and a Windows named pipe for the production serial writer.
In both modes the WPF tab displayed the Japanese text, the peer received the
status reply before `K日Z`, and the Raw file matched the input bytes. A
simulated read failure retained the screen and marked the recording incomplete.
A cancelled read completed after a replacement session started. The previous
session closed once and the replacement received no stale data.

## Historical Telnet baseline (#295)

On 2026-12-12 the managed Telnet connection and authoritative Rust terminal
passed all 15 session contract cases on Windows x64 (build 26300). The run used
a fresh archive of product source `a31e91af4bf66358d0da5d32988ab873e4cb9bd1`
with the two test sources below. Both assemblies and the terminal DLL were
built in that directory. The tests used local TCP peers on ephemeral ports
and ordinary temporary profile and recording files.

| Cases | Coverage | Passed |
| --- | --- | ---: |
| Existing saved-profile cases | Input and NAWS/ECHO, Raw payload, pause/resume, three recording formats, split recording units, resize, encoding, tabs and bracketed paste | 9/9 |
| Fragmented Telnet | Per-byte escaped IAC and final CR, BINARY with CR-NUL, terminal-type subnegotiation | 3/3 |
| Concurrent connections | Three rounds of six duplex connections, each with a cancelled pending read, 64 distinct records in each direction, Raw payload and EOF | 1/1 |
| Local disconnect | Disconnect during a pending read and wait for disposal twice, repeated 24 times | 1/1 |
| Queued input | Race cancellation with release of a held peer write 1,000 times. Observe following input at the peer in submission order | 1/1 |

The last case exercises the session input operation in place of the trial's
private gate probe. These checks establish functional behavior. The WPF
responsiveness and throughput measurements belong to #300.

### Reproduce

From the repository root on Windows x64, with PowerShell 7, the .NET 10 SDK,
Rust for x64 MSVC, Visual Studio C++ tools and the Windows SDK available,
run the following. The first command builds and verifies the terminal bundle.

```powershell
./eng/Build-TerminalCore.ps1 -Configuration Release
dotnet build tests/TabTty.Core.Tests -c Release --disable-build-servers -p:NuGetAudit=false -p:SkipTerminalCoreBuild=true
dotnet tests/TabTty.Core.Tests/bin/Release/net10.0/TabTty.Core.Tests.dll --telnet-session-contracts
```

The recorded build used .NET SDK 10.0.404, rustc and Cargo 1.63.0, MSVC
14.44.35207 and Windows SDK 10.0.19041.0. Cargo used the repository Release
profile, target `x86_64-pc-windows-msvc` and `-C target-feature=+crt-static`.
The runtime requires access to the Windows drive mapping for the recording
directory. A sandbox run failed that check before the first Raw file opened.

| Baseline input or loaded binary | SHA-256 |
| --- | --- |
| Core.Tests/Program.cs | `6E9DF5513D9CE6A4903B07553224F5D810DCDEB527032D7260371929A4C35182` |
| Core.Tests/TelnetSessionContracts.cs | `D11A9C5AB2183BFA69397BEF536B868A08C3823686A805337D9F648EE6CAEC2F` |
| TabTty.Core.dll | `17F716DF432231BFDE6B40A7ED2C27C22414DD50C809A6890549D77E47AD97B3` |
| TabTty.Core.Tests.dll | `52A7DB637C1CE681CEE3E2A47E600B06FE0F128BF185830677C611533CB4415E` |
| tabtty_terminal.dll | `F58B0474F61D32522474C57C72B9D164419A20FF26E4E3B5426A0C3F094F44DB` |

## Rust TCP connection (#296)

Set `TABTTY_RUST_SESSIONS=1` in the Windows test process to route a saved
Telnet profile through the native TCP connection. An unset variable selects
the baseline. At this stage Telnet framing still used the managed parser.

The Core suite passed all 15 baseline checks with the Rust socket.
`--rust-tcp-session` also passed IPv6 I/O and EOF, connection refusal,
the saved startup deadline, cancellation while waiting for viewport geometry
and a successful replacement attempt after late completion. The deadline
case holds viewport delivery under the attempt's deadline.

The Release App.Tests suite passed `--telnet-profile-addresses` for
`localhost`, `127.0.0.1` and `::1`. Each run observed manual input at the
peer, output in the visible terminal, continued recording in a hidden tab
and history after disconnect. The WPF tab closure and broadcast/split
scenarios also passed. The presentation fixture uses annotated receive
controls for its Text oracle and surviving edited text for its Terminal oracle.

## Telnet negotiation (#297)

On 2026-12-12 the earlier loopback-only Rust trial failed five cases on the
first received IAC. The integrated Rust socket and negotiation state then
passed all 15 baseline cases. The `--telnet-negotiation` Core scenario passed
on both paths. It checks the exact startup offers, NVT CR-NUL, outgoing
binary CR, doubled IAC, ECHO changes, option withdrawal and the received Raw
bytes across both binary states. Its peer delivers one byte per receive call.

## Input ordering and recording intervals (#298, #299)

On 2026-12-12 `--session-input-order` reproduced a terminal-generated reply
overtaking the second user input while the first write was outstanding. With
the common input admission gate, the peer observed the first two inputs, the
reply, then the last input. A second session sent and received independently
while the first writer remained blocked. The full Release Core suite passed
with `TABTTY_RUST_SESSIONS=1`, including partial writes, cancellation, local
echo, paste, macro admission and AI revocation. The macro test now waits for
a blocked terminal reply at the wire boundary.

`--session-recording-order` received 512 identifiable lines on either side of
a recording pause while resizing the viewport. It compared the two sets of
Raw, Text and Terminal files, observed paused output in retained history,
and checked EOF with a pending CR followed by repeated disposal. The Rust
candidate passed this check and the 15 Telnet baseline cases. The managed
recording lifecycle continues to own file finalization and failure reporting.

## Paired WPF workloads (#300)

On 2026-12-12 both paths ran in the same Release WPF binaries on the
baseline Windows host. The peer offered 5 MiB/s to one tab or 10 MiB/s
across six tabs for six seconds after loading 5,000 history rows per tab.
Each run scheduled seven inputs and eight tab actions independently. Input
latency ran from the scheduled time to send completion on the dispatcher.
The tab measurement ended after selection, layout and refresh submission.
Rate includes all offered payload through EOF and recording drain.

Two pairs per condition alternated run order. All 32 runs received every
scheduled input and terminal-type reply. Each enabled Raw file matched the
independent byte oracle. Final screen and Raw/Text/Terminal hashes matched
between implementations in every pair. The runner checked the connected
wire type for every tab and counted grouped glyph cells during measurement.

The first comparison held the current renderer fixed. In the second, the
Rust candidate used the trial's active-output ASCII grouping and 350 ms
idle repaint. Values below are managed / Rust. Rates are run medians and
latencies are pooled nearest-rank p95 in milliseconds.

| Display | Tabs | Logs | MiB/s | Input p95 | Tab p95 | CPU-matched pairs |
| --- | ---: | --- | --- | --- | --- | ---: |
| Equal | 1 | Off | 2.06 / 1.89 | 67.6 / 203.7 | 46.6 / 41.2 | 0/2 |
| Equal | 1 | Three | 1.02 / 1.00 | 94.9 / 76.1 | 58.6 / 43.9 | 0/2 |
| Equal | 6 | Off | 5.18 / 5.18 | 316.8 / 368.4 | 41.9 / 34.8 | 0/2 |
| Equal | 6 | Three | 2.78 / 2.68 | 472.5 / 373.4 | 39.9 / 62.0 | 1/2 |
| Candidate | 1 | Off | 1.97 / 2.04 | 73.9 / 30.8 | 39.5 / 14.2 | 1/2 |
| Candidate | 1 | Three | 0.95 / 1.37 | 325.9 / 30.8 | 58.6 / 24.5 | 0/2 |
| Candidate | 6 | Off | 4.89 / 5.93 | 380.6 / 63.0 | 42.3 / 23.6 | 1/2 |
| Candidate | 6 | Three | 2.74 / 2.85 | 403.5 / 93.0 | 46.4 / 35.5 | 1/2 |

A separate process sampled system and process CPU about every 250 ms.
The matching rule allows at most 0.30 logical cores of difference in
outside CPU, independently over the interactive interval and through drain.
Host activity included builds during part of the matrix. Only four of 16
pairs met both limits.

| CPU-matched display and workload | MiB/s | Input p95 | Tab p95 |
| --- | --- | --- | --- |
| Equal, six tabs, three logs | 2.63 / 2.66 | 472.5 / 373.4 | 39.9 / 62.0 |
| Candidate, one tab, logging off | 2.03 / 2.31 | 73.9 / 29.7 | 31.3 / 14.2 |
| Candidate, six tabs, logging off | 4.82 / 5.65 | 380.6 / 53.7 | 34.5 / 23.2 |
| Candidate, six tabs, three logs | 2.67 / 2.98 | 267.4 / 93.0 | 46.4 / 12.1 |

With equal rendering the six-tab logging run showed a tab-action regression
and little throughput difference. No other equal-render workload had a
matched pair. The earlier 12-second prototype reported 14–30% higher rates
with candidate rendering. Each matched condition here has only one pair.
These measurements do not establish a session-only throughput improvement.

The local evidence bundle is `artifacts/session-workload-300/evidence.zip`
(SHA-256 `d46496e81e9a41384404028f9dd062f1165c6bc853c9fd16331f4f0561a1aa02`).
It contains the measured source, harness, CPU samples, individual reports,
binary identities and comparisons. From the measurement directory run
`python run_matrix.py --tag equal-repeat --seconds 6 --pairs 2` and repeat
with `--tag shipping-repeat`, then run `python compare.py <tag>` for each.
Both matrices used the native DLL
`22c8bad7cfdd474dafbcf4193504ad31fda584ba39b3983fa165ac2101575aee`.

`artifacts/session-workload-300/replay.zip` also contains the exact measured
binaries, matching hash list, CPU sampler and runnable matrix. Its SHA-256
is `133ac6633eba8ecfea72250f425ad1cbdfb2b0fcb459d1fbfc7ab82e63ed9c3d`.
Extract it on a Windows x64 desktop with Python and the .NET 10 Windows
Desktop runtime. Its README gives commands for both renderer configurations.
A clean extraction completed one additional equal-render, one-tab,
logging-off pair. It delivered all seven inputs on each path and met the
CPU matching rule. Managed/Rust completed rates were 2.06/1.91 MiB/s,
input p95 was 46.57/233.66 ms and tab p95 was 42.04/38.99 ms. Two Rust
inputs exceeded 100 ms. This replay is separate from the original 32 runs.

The local Git branch `validation/issue-300-replay` preserves both archives at
commit `3aacc8a16573005f2b9de093a7a04d463a71c04c`. From another directory,
clone that branch from the local TabTty repository. Under
`tests/fixtures/session-workload-300/`, `replay.zip` contains the measured
executables and `evidence.zip` contains their source and observations. A fresh
single-branch clone with local object sharing disabled reproduced both SHA-256
values above. This branch is local only. The binaries in it predate the review
fixes below.

## COM transport and physical acceptance (#301, #302)

The opt-in path opens the selected COM device exclusively, sets and reads
back its DCB, and uses cancellable Win32 overlapped transfers through Rust.
The Release `--serial-session` check now identifies a missing port by its
profile name. It also checked saved settings, short-write handling and
confirmed prefixes. A Windows pipe held native writes pending, allowing
the test to verify cancellation, disconnect, repeated close and data at the
other end. The pipe exercises Windows I/O completion. Driver-specific
behaviors still require a serial device.

Windows reported no COM ports on the baseline host on 2026-12-12. Physical
line control, BREAK timing, unplug and subsequent port reuse remain unverified.

## SSH trust, authentication and channels (#303–#308)

With `TABTTY_RUST_SESSIONS=1`, a saved SSH profile uses the Rust TCP
connection. Rust selects the algorithms from the client and server KEXINIT
packets, tracks authentication attempts and partial factors, and accounts
for window credit separately on the shell and SFTP channels. The application
still owns the destination-bound host decision and credential UI. Version
exchange, OpenSSL call sequencing, SSH packet protection, message dispatch,
and channel startup/close were orchestrated in C# in that run. ADR 0001
describes the intended ownership at cutover.

The controlled peer authenticated a password, a signed public key, and a
two-round keyboard-interactive exchange. It also verified a key signature,
returned partial success, and required a second factor. Cancelling that
factor did not open a shell. A prompt that returned a password, signing
key or interactive response after cancellation did not hold the attempt
open. The discarded fixture secret was cleared. A separate test held the
host decision and checked cancellation before a credential could be requested.

The channel tests opened a shell and a transfer on one authenticated
connection and exercised SFTP refusal. The directional EOF case checked
the final incomplete UTF-8 unit in the displayed terminal and Text/Raw
recordings, reverse input and resize before channel close, and the final
Terminal file after cutoff. During directional EOF, the open Terminal file
contained its UTF-16LE preamble. Its final contents became available at
recording cutoff.

The final Core executable passed all 118 reported cases on each path with
SSH ownership, fragmented SFTP replies and the SFTP interoperability fixture enabled. Five
additional runs used a separate Microsoft Win32-OpenSSH 10.4p1 server on
loopback. The user keys were Ed25519, ECDSA P-256/P-384/P-521 and RSA-3072.
Each run verified the server's destination and Ed25519 host fingerprint,
negotiated `mlkem768x25519-sha256` and `aes128-gcm@openssh.com`, opened a
shell, uploaded and downloaded the fixture file, and checked shell output
and the separate SFTP payload across the server's 32 KiB rekey threshold.
The key variants are
user authentication keys. The independent OpenSSH server was configured for
public-key authentication. The password and interactive cases above used
the test-only ssh2 peer. A failure inside the local OpenSSL signing operation
with an otherwise valid key has not been independently induced.

The WPF profile-dialog scenario rejected a first-seen host key, accepted
the original key, retried an incorrect password, rejected a changed key
and then reconnected with the original approval. It then replaced the
stored key, reconnected without a prompt, and verified the previous and
presented fingerprints when the original key returned. Two-round challenges
used a visible field and masked fields. A separate saved profile selected
its signing key from an unlocked fixture vault. The server verified the
signature and required a masked second factor. Cancelling the factor kept
the shell unavailable. A later attempt succeeded. A server that advertised
both public-key and password authentication verified and refused the
signature before accepting a password under the profile's configured
method order. All nine successful shells produced the exact CP932/stdout
and stderr bytes. Each SSH messages window displayed the peer's banner.
The messages and the scanned Text/Terminal recordings contained none of
the fixture credentials.

On Windows with PowerShell 7.4 or later, build both Release test assemblies
and supply the `node_modules` directory containing ssh2 1.17.0. The runner
starts a fresh loopback peer per scenario and generates ephemeral host keys.

```powershell
$env:TABTTY_RUST_SESSIONS = '1'
./eng/Test-SessionProfiles.ps1 -NodeModules ./artifacts/interop-ssh/node_modules
./eng/Test-SessionProfiles.ps1 -Scenario full-core
$env:TABTTY_RUST_SESSIONS = '0'
./eng/Test-SessionProfiles.ps1 -Scenario full-core
```

For the mixed-profile scenario, two real WPF tabs exchanged SSH and Telnet
traffic. The Telnet tab retained its screen at EOF and reconnected while an
SFTP upload on the SSH tab remained open. The subsequent download matched
all 8,192 bytes. The three connection intervals produced separate Raw,
Text and Terminal files. Closing the window released both retained
sessions and restored receive and recording-payload charges to their
starting values. The transfer-window open, cancel, close, and retained
results scenarios also passed. A live serial tab was unavailable for this run.

The protocol and dependency references used during this work were the
[OpenSSH protocol specifications](https://www.openssh.org/specs.html),
[OpenSSL EVP interfaces](https://docs.openssl.org/3.5/man7/evp/),
[Microsoft's OpenSSH key management guidance](https://learn.microsoft.com/en-us/windows-server/administration/openssh/openssh_keymanagement)
and the [OWASP logging guidance](https://cheatsheetseries.owasp.org/cheatsheets/Logging_Cheat_Sheet.html).

## Windows candidate (#294, #309)

The self-contained Windows x64 archive is
`artifacts/session-309-candidate.zip`. It was built from
`a31e91af4bf66358d0da5d32988ab873e4cb9bd1` with the working-tree
product changes in `artifacts/session-309-product.patch`. The desktop
workload runner uses a copy of the Release App.Tests output with the published
`TabTty.dll`, `TabTty.Core.dll` and `tabtty_terminal.dll` overlaid from the
package. The .NET test host loads these binaries. Clean-machine launch of
the self-contained `TabTty.exe` is a separate deployment check.

| Candidate item | SHA-256 |
| --- | --- |
| Product-source patch | `EE9EF58DB561941920C5FE362E74ADC97114C3F05DDC7DCF1FD40A648B980F34` |
| Package ZIP | `F743D74E14F889C2EC0F8664CA39F80A7024D735DA743762C4F265CD200DA666` |
| TabTty.dll | `165BB0AA582F88DA2B66EC3B5E142F85F8CE0FFF3D0A7463FE80BFC1FAA51C45` |
| TabTty.Core.dll | `A24BD6FE35777F4EDB729D86D125E125323A11405760AAFE5A20A98EFD10A876` |
| tabtty_terminal.dll | `56CB47C7028DE7595568A9B942D72E21EE838244F2661CA0EFB8CB663031FA9B` |
| Core test assembly for the 118-case run | `BB5770D403DBE0097E58B80EC97C8EF3CD468976588BC9CC93CD82135970678F` |
| ArchitectureWorkload.cs | `99ED026A9035163F0ADB4A9CB5283CFE0374A0543A4BAE942EAC9462B47A9E82` |
| Test-ArchitectureWorkload.ps1 | `11C4F7E220C439ACB55E58D179BF0EADC339F62CC68A4E93BBF786AFE71BBBBB` |

The Release solution built without warnings or errors. The Windows x64
Rust unit test run passed 201 tests. Three tests explicitly marked for
isolated timing measurements were skipped. The packaged assemblies also
passed the WPF Telnet address, tab-close and broadcast/split-view tests.

The same workload driver and PowerShell wrapper apply to both receive
distributions. The reference cycle, fixture dependencies and workload
settings are described in [architecture acceptance](architecture-acceptance.md).

```powershell
$env:TABTTY_RUST_SESSIONS = '1'
$probe = (Resolve-Path artifacts/session-309-probe/TabTty.App.Tests.dll).Path
./eng/Test-ArchitectureWorkload.ps1 -Seconds 1800 -Distribution equal -TestAssembly $probe
./eng/Test-ArchitectureWorkload.ps1 -Seconds 1800 -Distribution one-busy -TestAssembly $probe
```

The short equal-load trial used two windows and 20 SSH sessions over 30
seconds. All 20 Raw files matched the byte-cycle oracle and nine SFTP round
trips completed. Input p95 was 10.08 ms, menu p95 61.25 ms, and stop p95
4.50 ms. The first of four tab switches took 128.36 ms, exceeding the
100 ms local-response target for this run. Tab selection and layout
accounted for 5.48 ms of that sample. The short run alone cannot attribute
the remainder to one cause.

Both distributions completed 600 scheduled actions over 30 minutes, with
zero unexpected disconnects. All 20 Raw files matched their expected
content and all 20 Text and 20 Terminal files finalized in each run. The
equal-distribution run recorded payload on all 20 sessions. The one-busy
run recorded payload on exactly one session and kept the other 19 connected.
Each peer reported a completed rekey while an SFTP write response was held.

| 20 sessions, two windows, 30 minutes | Equal distribution | One busy producer |
| --- | ---: | ---: |
| Measured terminal payload, bytes/s | 1,048,635 | 1,048,575 |
| Input / menu / tab-switch p95, ms | 6.41 / 20.75 / 90.32 | 21.12 / 21.19 / 27.90 |
| All scheduled local operations p95 / max, ms | 64.70 / 595.45 | 23.10 / 148.82 |
| Tab switches over 100 ms | 8 of 200 | 5 of 200 |
| Stop p95 / max, ms | 7.57 / 42.87 | 16.17 / 35.33 |
| SFTP round trips | 535 | 543 |
| Peak private / working set, bytes | 1,689,636,864 / 1,797,025,792 | 269,037,568 / 378,753,024 |
| Peak terminal-state / receive / log payload charges, bytes | 3,019,691,348 / 41,943,040 / 1,300,440 | 445,059,446 / 41,943,040 / 1,105,948 |
| Application CPU / GC pause, seconds | 4,981.61 / 54.82 | 2,050.08 / 18.90 |

The slowest switch in the equal-distribution run was sample 159. Selection and synchronous layout took
6.32 ms combined and GC pause during that sample was 17.56 ms. The test
also waits for the selected viewport to render. These timings leave part
of the outlier unattributed. Both aggregate p95 targets passed in each run.
The full reports in `artifacts/session-309-workload/` include every
tab-switch timing, log size, cycle check and observation refusal.
`artifacts/session-309-validation.zip` contains both reports, the
working-tree product and test patches, a binary/hash manifest, Core and
desktop test outcomes, and the independent OpenSSH outcomes.

### Release disposition

The host had no COM ports and the current Windows identity could not
enumerate the Hyper-V guests. No clean guest deployment or simultaneous
live serial/Telnet/SSH run was observed for this ZIP. Earlier guest
results refer to different binaries. The Rust implementation remains
opt-in pending those checks and the remaining SSH protocol ownership
work. The managed default and the selection flag are present in the ZIP.

## Review follow-up on Windows x64

The release decision is **hold**. The local opt-in package
`artifacts/review-followup-win-x64.zip` has SHA-256
`7A25EBDFA36ACAA0DE3E1FD805B9827E3C65705C8D7A89FE4E087EEA0CD9F7FD`.
It contains terminal ABI 18. The Core DLL hash is
`0F598410C9FD732D5A61A11D2F867DDE7058EDC08B01EABC77B0AE499BFE0B1E`
and the native terminal DLL hash is
`555FEDE5A4C91FCF97C419C73DAEA76D8B1F49AC1B6F4BA22CD2A4FA38546128`.

| Scope | Observed result |
| --- | --- |
| #298, simultaneous typing, terminal reply and bracketed paste | The original independent probe held the first manual write, waited for paste admission, and observed exactly `A ESC[0n ESC[200~ paste ESC[201~` in five of five runs per backend. A repository contract also checks broadcast paste admission through its normal API. |
| #298, disconnect | The transport completes the Telnet parser under the reader grant, retains any final CR or protocol error for terminal finalization, and releases negotiation storage with its receive reservation. The disconnected tab can still show history. |
| #299, recording cutoff | The Rust terminal identifies the active Raw interval. C# binds that interval to the opened file group. A loopback producer overlapped its burst with Pause. The saved Raw file contained a contiguous prefix and the retained screen included the later unrecorded marker. Both backends also passed the exact Raw/Text/Terminal pause and resume comparisons. |
| #301–#302, COM | The independent overrun probe preserved `72656164790D0A` and reported `Incomplete` with the cause on both backends. A second fixture returned an accepted byte and driver error in the same completion. An active part included the byte and the error. A previously paused part stayed saved. A real pending Windows pipe write prevented BREAK from reaching the driver before write completion. |
| Serial configuration and UI | Both paths read back all five timeout fields and compare DC1/DC3 under software flow control. A saved unavailable COM profile showed its port and a localized reason in the English and Japanese WPF status bars. No physical driver, modem signal, timed BREAK, unplug or reopen was observed. |
| #303–#308, SSH and SFTP | Each connection captures its backend choice. The Rust path now creates the session open, PTY, shell and SFTP subsystem requests and advances startup after confirmed requests. A separate OpenSSH server exercised the shell and SFTP together with Ed25519, RSA-3072 and the three ECDSA curves. Managed code still verifies and installs exchange keys, protects packets, drives authentication exchanges, dispatches messages, coordinates rekey and closes channels. |

The Release solution built with zero warnings and errors. Both backends passed
all 118 Core suite cases with the SSH peer and all 15 Telnet contract cases.
The native recording integration suite passed 50
tests. The WPF saved-profile SSH dialogs, mixed network tabs and transfer window
close scenarios passed.

The packaged application assemblies also ran two **12-second smoke tests** with
20 SSH sessions. Each run finalized 20 Raw, 20 Text and 20 Terminal files, with
all Raw cycles matching and zero unexpected disconnects. Each run scheduled four
foreground interactions. With equal traffic the local p95 was 123.59 ms and
input p95 was 9.62 ms. With one busy sender the values were 101.28 ms and
11.55 ms. Tab switching exceeded the 100 ms local target in both short runs.
The 30-minute results above and the historical #300 comparison were obtained
with different binaries. Acceptance still requires the remaining SSH ownership
work, physical COM coverage, simultaneous serial/Telnet/SSH and a clean Windows
deployment.

## Re-review of input ordering and receive failures (ABI 19)

The Windows x64 re-review compared the existing independent probes against
both the managed default and the opt-in Rust backend. The failing inputs were
replayed against the ABI 19 build on the same host.

| Event sequence | Result on each backend |
| --- | --- |
| Hold the write of A, submit B, receive a status query, then prepare and commit a broadcast paste | All five runs delivered A, B, the status reply, the opening bracket, the paste body and the closing bracket in that order. |
| Receive a status query while broadcast paste awaits its commit decision, then cancel the paste | Both runs delivered the reply before the following B. |
| Receive hexadecimal `41 0D FF`, then peer EOF | The Raw file ended in `41 0D`. The recording was incomplete and retained the truncated Telnet command error. |
| Receive across pause, resume and resize with UTF-8 split at both recording boundaries | Both parts of each of Raw, Text and Terminal matched the six expected files byte for byte. |

The independent results are in the `mode-0.log` and `mode-1.log` files under
`artifacts/rereview-fixes-independent/`. The final local package is
`artifacts/rereview-fixes-win-x64.zip`, SHA-256
`E15837AEBDAB58C160DE59966DCD84C21228FA251F8DC22C4431BEF93887B164`.
The probes used copies of the packaged Core and native DLLs with matching hashes.

Both backends retained the completed Windows pipe read in the screen and Raw
recording when the subsequent COM status query failed. The recording reported
incomplete with a status-query reason. With a controlled serial peer, a status
reply waited for BREAK to end and two subsequent pastes reached the peer.
The English and Japanese WPF status bars distinguished an unavailable port,
an access conflict, rejected settings and receive overrun. The unavailable
port was opened through a saved profile. The other display cases used injected
Win32 or line errors.

The Telnet budget test held a pending control write while receiving a full
64 KiB subnegotiation. It checked the process receive charge while the buffers
were live, decoded the next payload byte, and checked that the charge returned
to its starting value with disconnected output still readable.

The Release solution built with zero warnings and errors. Each backend passed
118 Core tests with the loopback SSH peer, 15 Telnet contract tests, and the
focused input, recording, serial and negotiation checks. The packaged WPF
assemblies passed the SSH profile dialogs, mixed network tabs and transfer
window close scenarios on both backends. The Rust suite passed 790 tests and
skipped three. Full-suite logs are in `artifacts/rereview-fixes-core-*.log`,
`artifacts/rereview-fixes-desktop-*.log` and `artifacts/rereview-fixes-rust.log`.

### ABI 19 packaged workload

On Windows build 26300, the opt-in backend ran 20 loopback SSH sessions in
two windows. Each distribution ran for 1,800 seconds with 600 scheduled local
operations. In each run all 20 Raw files matched the expected payload,
20 Text and 20 Terminal files finalized, and no session disconnected
unexpectedly. Both peers completed a rekey while holding an SFTP write reply.

| Measurement | Equal traffic | One busy session |
| --- | ---: | ---: |
| Sessions with nonempty Raw output | 20 | 1 |
| Terminal bytes per second | 1,048,633 | 1,048,585 |
| Input / menu / tab-switch p95 (ms) | 6.24 / 21.44 / 77.41 | 8.75 / 31.15 / 31.00 |
| Local operation p95 / maximum (ms) | 64.87 / 487.59 | 26.81 / 120.58 |
| Tab switches over 100 ms, out of 200 | 3 | 7 |
| Stop p95 (ms) | 6.93 | 10.25 |
| SFTP round trips | 539 | 544 |

Both distributions met the 100 ms local and 250 ms stop p95 targets. The
reports and peer logs are under `artifacts/rereview-fixes-workload/`. Both
reports record the packaged application DLL hash
`5C9E4EABE45F146F03907D1AA5D8A31B757BC95708119C7B49B08DBBC18BC872`.
The production switch remains on hold. Hardware COM signals and unplug,
three simultaneous live transports and clean Windows deployment remain
unverified. SSH exchange key installation, packet protection, authentication
message exchange, rekey coordination and channel teardown still rely on
managed code.

## ABI 19 follow-up for AI input and receive finalization

The independent probes ran against the reviewed ABI 19 package and the
corrected session libraries. The managed and opt-in Rust paths both showed
the original AI ordering regression in all five attempts. The fixes preserve
the ABI and the opt-in selection.

| Scenario | Observed result after correction |
| --- | --- |
| Hold the first terminal reply, receive a second query, then submit B through an existing AI input grant | In all five attempts on each backend, the peer received `ESC[0n`, `ESC[1;1R`, then `B`. |
| Keep the first write held and decline 300 prepared broadcast pastes | Before the write was released, the Rust queue inspection showed zero waiting entries after the declines, down from 300 on the reviewed build. |
| Start BINARY negotiation from a saved Telnet profile and receive `41 0D FF FC 00 00 42` | Both Raw files contained `41 0D 42`. An affirmative WILL in the same position preserved the NUL. Whole and byte-fragmented parser inputs produced the same result. |
| Receive `41 E3 FF` with all recording formats enabled, then peer EOF or local close | In all four backend/close combinations Raw contained `41 E3`, Text contained `A!![[FRG:hex=E3]]!!`, and both the retained line and the Terminal recording contained `A` and U+FFFD. The recording retained its incomplete disposition. |

The post-open serial read test closed the peer of a connected Windows named
pipe. Both adapters identified the failure as a read and preserved the Win32
detail in the incomplete recording notice. The WPF status check exercised the
same error in English and Japanese. The status bar and recording notice use
the same localized operation label. Physical unplug remains unverified.

The local ZIP is `artifacts/abi19-input-receive-win-x64.zip`, SHA-256
`5BCE379C26D533788122A5A39A64188ABE4A6EBF9084DE3303A61C912F062E92`.
The final independent outputs are under `artifacts/abi19-final-independent/`.
The packaged Core DLL has SHA-256
`0D0509BF7C5113FAC9A2E027B4D3B9CFB07EE02EB3A36A69C44BE2D97E58E0C1`,
and the native terminal DLL has SHA-256
`1E229BC3D818520907210935BE17CCD02642177357E12E070CC4991FA330A3CB`.
Two broader regression checks also covered returning AI control while a paste
was waiting and preserving a previously saved recording part after a converter
failure. These cover separate paths from a transport error with a working decoder.

Both backends passed the 118-case Core suite, 15 Telnet contract cases, the
focused input, serial, recording and negotiation scenarios, the WPF AI and
serial error scenarios, and the SSH dialog, mixed network tab and SFTP window
checks using the packaged DLLs. The Rust suite passed 790 tests with three
ignored. Logs are under `artifacts/abi19-input-receive-*.log` and
`artifacts/abi19-followup-rust-tests.log`. The previous input, recording
boundary and overrun probes also passed on both paths. Their outputs are in
`artifacts/abi19-prior-regressions/`.

The 30-minute reports above were rechecked against the earlier packaged
application DLL. Their local operation p95 values of 64.87 ms and 26.81 ms
apply to that build. This follow-up has no 30-minute measurement for the new
ZIP. The production switch remains on hold.

## ABI 20 macro order, Telnet prefix and serial signals

The reviewed ABI 19 build sent the macro character M between two previously
accepted terminal replies, in five of five trials per backend. With macro
writes and terminal replies sharing the input queue, the same peer receives
`ESC[0n`, `ESC[1;1R`, then `M`. The macro's actual submission still checks
its owner, pause state and credential preparation before sending.

Native ABI 20 returns the decoded prefix and echo boundaries even when a later
byte in the same read fails Telnet parsing. At a fatal parse error, both paths
finish the surviving decoder output while the recording part is active, mark
it incomplete, and retain the first protocol error. The native DLL and Core
DLL must come from the same package.

| Scenario | Observed result |
| --- | --- |
| Saved Telnet profile, receive `41 42 FF F0` together or split immediately after B | Both backends retained AB on screen and in Raw, Text and Terminal. The receive error and incomplete recording reason both identified the malformed Telnet command. |
| A valid ECHO transition between A and B, followed by a malformed command and another payload byte | Only AB appeared in the screen and all three recording formats. |
| BREAK asserted, then driver rejects the release | A controlled driver result exercised both adapters. The next write was refused, and closing the device issued another release. |
| Windows pipe rejects a DTR, RTS or BREAK operation | The adapters identified the failed signal operation and preserved the Win32 detail. The English and Japanese WPF status tests exercised DTR, RTS, BREAK start and BREAK release errors. |

The serial tests cover software state and error presentation. Physical BREAK
timing, modem signals and unplug still require a device.

The local Windows x64 package is `artifacts/abi20-stream-order-win-x64.zip`
(SHA-256 `E6869EA3E2B08D332AC6A514BCEDEB926B0BA46721F63E60E222D0AE40C238F2`).
The packaged Core DLL hash is
`688D4E7D36DC8F8C3411BA47338CD67A83C52EA53E45834A638FD5B16FA4EF9A`,
and the native DLL hash is
`565940DF422D66C0D0831854B3E4D5D67FE8C49660BD78F5A15ECC850181BB45`.
The independent macro and receive probes ran against copies of those DLLs.
Their per-backend logs and the file-backed profile captures are under
`artifacts/abi20-stream-independent/`.

The Release solution built with zero warnings and errors. Each backend passed
118 Core cases, the 15 Telnet contract cases, and the focused input order,
recording order, serial and negotiation scenarios. Packaged WPF assemblies
passed the AI control, serial status, SSH profile dialog, mixed network tab
and SFTP window scenarios. The Rust suite passed 790 tests with three ignored.

The ABI 20 Rust candidate ran two 30-minute Windows desktop workloads with 20
SSH sessions. The application DLL hash in both reports matches the packaged
`TabTty.dll` (SHA-256 `0A1D2490096A091D78ACF21D0CAA174E12D998EFEFCA40D1117AAA400D03E692`).

| Inbound traffic | Local actions | Local p95 | Input p95 | Paste stop p95 | Local maximum | Tab switches over 100 ms | SFTP transfers |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Equal across 20 sessions | 600 | 57.68 ms | 4.52 ms | 7.06 ms | 601.00 ms | 3 | 540 |
| Concentrated on one of 20 sessions | 600 | 10.51 ms | 1.97 ms | 11.83 ms | 227.89 ms | 9 | 543 |

Both runs met the local p95 target of 100 ms and the paste stop p95 target
of 250 ms. Each produced 20 Raw, 20 Text and 20 Terminal logs with zero
disconnects. All Raw logs matched the expected data, including the 19 empty
logs in the concentrated run. Both peers completed a rekey while holding an
SFTP write reply. The JSON measurements and peer logs are under
`artifacts/abi20-stream-order-workload/`.

The Rust migration still requires the remaining SSH protocol work, a concurrent
Telnet, SSH and physical COM run, and verification of the package on a clean
Windows installation.

## ABI 20 serial BREAK delivery and disconnect

The December 13 Windows x64 package is `artifacts/abi20-serial-break-win-x64.zip`
(SHA-256 `2F6903A53ABF90391D3869F280C853D09C0338C80CAEA8A17D92989E1E7F1E94`).
The managed transport and UI changes use the same native ABI 20 DLL as the
preceding package. The test assemblies loaded Core, the application and its
Japanese resources from copies verified against the ZIP entries.

| Scenario | Result on both backends |
| --- | --- |
| BREAK requested during the first 1,024-byte write of a 2,048-byte broadcast | In five named-pipe trials per backend, the peer received 1,024 X bytes, the target reported `Partial` with 1,024 confirmed bytes, and the terminal echoed 1,024 X characters. A separate test kept BREAK active for a second input and verified `NotIssued` with zero confirmed bytes. |
| Disconnect while BREAK is active and the driver refuses the first clear | The adapter retried once before closing the handle. A successful second clear completed both operations. When both clears failed with Win32 error 31, closing the handle still released the device and both the close and the pending BREAK reported the release error. |
| Ordinary key after an unsuccessful BREAK release, or a write to a closed named pipe | The Japanese terminal status identified the active BREAK or failed COM write. The write failure included the Windows driver detail. Routed key input was also checked in both display languages using a read-only handle. |

The independent captures are in `artifacts/abi20-serial-break-tests/Prefix/`
and `artifacts/abi20-serial-break-tests/Keyboard/`. These checks use controlled
driver results and Windows I/O. Physical signal levels and unplug remain
unverified.

Both modes passed 118 Core tests with the loopback SSH peer, 15 Telnet
contract cases, and the serial, input-order and recording-order suites.
The packaged WPF application passed the bilingual serial status test and the
SSH profile dialog, mixed network profile and SFTP window scenarios.

Both 30-minute Rust-mode desktop reports in `artifacts/abi20-serial-break-workload/`
record the packaged `TabTty.dll` SHA-256
`ECE945E5936D849E1260EFD6533E125D7BC2424571E6D8E11AD8B006B4B8BE8A`.

| Received traffic on 20 SSH sessions | Local actions | Local p95 | Paste stop p95 | Local maximum | Tab switches over 100 ms | SFTP transfers |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Equal | 600 | 57.12 ms | 6.83 ms | 537.95 ms | 6 | 540 |
| One busy session | 600 | 9.96 ms | 3.60 ms | 225.82 ms | 9 | 544 |

Both runs met the 100 ms local p95 and 250 ms paste stop p95 targets. Each
finished with zero disconnects, 20 Text logs, 20 Terminal logs and 20 Raw
logs matching the source cycle (including the 19 idle sessions in the second
run). Both peers completed rekey during a pending SFTP write reply.

## ABI 20 mouse reports, paste and broadcast admission

The local Windows x64 ZIP is `artifacts/abi20-input-admission-win-x64.zip`
(SHA-256 `B2DBA01AFEFDD2621A79141F8AC748335080BFDC6A1FE2A8A9EF214CDD57042C`).
The packaged application and Core DLLs have SHA-256 hashes
`82C42423B5F81877421B00C5B7C5696BD10BF402449329912F2240B33F0A5D9A`
and `90EB2D5B51A787E85D36FB2544690096782F43AB7A1434B1912EC5C80CF72636`.
The native ABI is 20.

| Scenario | Observed on both backends |
| --- | --- |
| Mouse press refused during a one-second serial BREAK | The tab keeps the same session and displays the active BREAK in the selected language. Releasing the refused press sends no report. After BREAK, the peer receives a new press and an ordinary key. |
| Single-character paste after the driver rejects BREAK release | No payload is sent. The tab reports the active BREAK in English or Japanese according to the selected UI language. |
| Broadcast times out while a preceding key owns the middle target's send order | The first target receives B, the middle receives only the preceding A, and the last receives nothing. The report identifies the middle and last targets as not sent. Cancellation after an actual write begins retains its transport outcome. |
| BREAK interrupts a serial paste after the opening marker and A | The terminal keeps ownership of the open frame through BREAK. The peer receives the closing marker before the next ordinary key. If the driver refuses the closing marker, the session stops accepting input. |

The independent WPF three-target probe timed out at 30.07 seconds in each
mode. Its report identified the middle target as `Failed · Not sent`.
Five explicit cancellations per mode produced the peer stream and local echo
`AC` for the accepted A, cancelled B and subsequent C. The serial probes
received `ESC[200~ A ESC[201~ K` (spaces denote boundaries) for both ordinary
and broadcast paste interrupted after A.

The Release solution built with zero warnings and errors. Each mode passed
118 Core cases with the loopback SSH peer, all 15 Telnet contracts, the serial
and ordering suites, and the packaged WPF serial status, SSH profile dialog,
mixed network tab and transfer window scenarios. The independent observations
are under `artifacts/abi20-input-admission-tests/{Broadcast,Queue,Serial}/`.
The driver-control fixture and Windows named pipes cover software behavior.
The host enumerated no physical COM ports.

Both 30-minute Rust-mode workload reports in
`artifacts/abi20-input-admission-workload/` match the application DLL hash above.

| Received traffic on 20 SSH sessions | Local actions | Local p95 | Paste stop p95 | Local maximum | Tab switches over 100 ms | SFTP transfers |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Equal | 600 | 58.10 ms | 6.52 ms | 409.78 ms | 2 | 539 |
| One busy session | 600 | 30.69 ms | 5.57 ms | 141.13 ms | 3 | 544 |

Each run met the local p95 target of 100 ms and paste stop p95 target of
250 ms. Each completed with zero disconnects, 20 verified Raw logs and
20 logs of each decoded format. In the concentrated run, the 19 idle sessions
had empty Raw logs as expected. Both peers completed rekey while an SFTP write
reply was pending.

## ABI 20 broadcast paste and serial completion

The Windows x64 candidate is `artifacts/abi20-paste-completion-win-x64.zip`
(SHA-256 `7DB33E0CF89A95B3EE57A067FB89ED6A3AFC78CE15613FFC49B21D9B1AAB78AE`).
The test runs used the packaged application, Core, native terminal and Japanese
resource DLLs. The application SHA-256 is
`886E735D16757B8E63E43D56FB3E963BEC2D0EEAAB5DFAE2A71945A5A26F389F`.

| Reproduction | Acceptance observation |
| --- | --- |
| #298, three-tab bracketed broadcast paste | While the middle tab's preceding A held its send order, its paste timed out. The report displayed `Failed · Not sent`. The peer received only A and the later verification key C. Both other peers received the opening marker, B and the closing marker. |
| #302, release of a delivered mouse press during BREAK | The peer received one press, one matching release and then K, in the same order as the control run without BREAK. The session stayed connected. A mouse-mode change during the wait invalidates the old report. |
| #302, serial driver completes a 128-byte body write with zero bytes | A Windows named pipe produced the zero-byte completion after the six-byte opening marker. Ordinary and broadcast paste both reported zero confirmed payload bytes and stopped accepting input. The peer received only `1B 5B 32 30 30 7E`. |
| #302, paste fails after the write has started | The routed paste warning about possible partial delivery used the selected English or Japanese UI resource. A pre-write BREAK rejection retained its distinct reason in both languages. |

The Release solution built with zero warnings and errors. Both managed and
Rust modes passed 118 Core tests, all 15 Telnet contracts, the serial and
input/recording order suites, and the WPF serial and broadcast tests. The
three-tab paste reproduction passed twice per mode.

The independent probe logs are under
`artifacts/abi20-paste-completion-tests/{Paste,Mouse,Zero,Language}/`.
The host enumerated zero physical COM ports. Physical signal changes, unplug
and reuse of a real port remain unverified. The 30-minute workload figures
above belong to earlier ZIPs.

## ABI 20 broadcast failure and Stop

The local Windows x64 ZIP is `artifacts/abi20-broadcast-cleanup-win-x64.zip`
(SHA-256 `D5C46E9508FAA1C18485E714D60633D8DBE0B34962EB5B6E41FEBFCB60FABB7B`).
The tests used the application and Core DLLs from this archive, with SHA-256
hashes `E7579307F1332D528ED61321DB02F56BC767C098E6750140AE6D0BC693408418`
and `684E884182EE44259A1CCB67D518BD6EB43DFA196CBEFF5FC4AB104DF3EE341F`.

| Scenario | Observed on both backends |
| --- | --- |
| #298, serial body write completes with zero of 128 bytes after the opening marker | The peer receives only `1B 5B 32 30 30 7E`. The target report identifies the opening marker and zero content bytes. The session rejects the next key. |
| #298, paste expires before its first write | The blocked peer receives the preceding A and subsequent C. The report identifies the paste as unsent. |
| #302, broadcast Stop during a one-second BREAK | Both Stop before button-up and Stop while the physical release waits for BREAK produce exactly one press and one matching release before K. Capture loss during BREAK produces the same bytes. |

The Release build completed with zero warnings and errors. Each mode passed
118 Core tests, 15 Telnet contracts, the serial and input/recording order
suites, and WPF `--broadcast-splits`, `--serial-profile-error` and
`--ai-collaboration`. The opening-only report matched the observed delivery
in both English and Japanese. All five mouse scenarios, including ordinary
button-up during BREAK and Stop without BREAK, produced the same peer bytes
(`1B5B3C303B323B324D1B5B3C303B323B326D4B`).

The independent Windows named-pipe probes record peer bytes and target
reports under `artifacts/abi20-broadcast-cleanup-tests/{Frame,FrameJa,Mouse}/`.
The host enumerated zero COM ports.
Physical signals, unplug and reuse of a real port remain unverified.

## ABI 20 broadcast results and mouse release coordinates

The Windows x64 candidate is `artifacts/abi20-broadcast-results-win-x64.zip`
(SHA-256 `ADF164425E898E905B0CD9FADB50EF534C1DAF7CA8CAE741F1893B0DC89CAB7A`).
The application and Core DLLs extracted from the archive have SHA-256 hashes
`F315221F749B0AB2F5B288BB21601E1C477BEA25B10D416FB67F36A3EE530A25`
and `86330EC74D4EA99E611D9BC956DC669D3651896ECACB9300605A4AA9F5CD4BFD`.

The Release build completed with zero warnings and errors. Each backend
passed 118 Core tests, 15 Telnet contracts, the serial and input/recording
order suites, and the WPF broadcast, serial and AI input suites.
The regression tests use `--broadcast-splits` for target reports, timeouts,
mouse positions and cleanup failures. The `--serial-profile-error` suite
checks the lifetime of a single-tab paste warning in both UI languages.
The independent reproduction logs are under
`artifacts/abi20-broadcast-results-tests/`.

| Probe | Observations in managed and Rust modes |
| --- | --- |
| #298, `Markers` and `Control` | Invoking Send BREAK after the opening marker prevented the 128-byte body write. The peer received `1B5B3230307E 1B5B3230317E 4B` (both markers, then K). The report identified both markers and zero content bytes. Dismissing the menu allowed all 128 bytes through. |
| #298, `Language` | The blocked tab's report gave the timeout reason and unsent disposition in Japanese. Its peer received only A and C. A separate failed single-tab paste left a warning available for acknowledgement. |
| #302, `Coords` | After a press at (2, 2) and button-up at (4, 5), ordinary release, Stop and capture loss during BREAK all produced `ESC[<0;2;2M ESC[<0;4;5m K` (spaces separate events). A tracking generation change suppressed the stale release. |
| #302, `Cleanup` | When the driver refused to clear BREAK, the peer received only the press. The original cancellation report identified the affected target, the failed release and the active BREAK. Disconnect retried the signal operation. |

The serial probes used Windows named pipes and controlled signal results.
The host enumerated zero COM ports. Physical signal control, unplug and
reconnection remain unverified. Earlier workload figures apply to their
respective packages.

## ABI 20 input outcomes after Stop and disconnect

The Windows x64 ZIP is `artifacts/abi20-input-outcomes-r2-win-x64.zip`
(SHA-256 `36F1FFA71B05F48817CE772D60AEE3FAF380B12BD6C03BADFC772429C403B34E`).
The packaged application and Core DLLs have SHA-256 hashes
`7429C155499D9C209033D1A68A1427FB387622278A7AA4896648C11F721DD406`
and `B4DB0EB462220140D7E76880EAAC91767420FCCC63BA38794ED996F84CA25FAD`.

The five projects from the local review archive were rebuilt and run with
the DLLs extracted from this ZIP. Logs for `TABTTY_RUST_SESSIONS=0` and
`1` are under `artifacts/abi20-input-outcomes-r2-tests/`.

The first build exposed an exception-ordering regression in the Core echo
quota test. Revision 2 preserves the original resource-limit exception when
releasing paste ownership observes a disconnected session. A failure to send
the closing marker is recorded separately.

| Reproduction | Checks |
| --- | --- |
| #298, `routed` | Complete clipboard capture with an error before disconnect, cancellation after disconnect and an error after disconnect. Check that the Paste menu completes each time without a dispatcher exception. A separate failed key write retains its notice after the next key succeeds. The peer receives `58 4B`. |
| #298, `clear-fail` and `clear-fail-stop` | Refuse the first ClearBreak operation after a confirmed opener. Both a rejected body and Stop Paste leave only `1B 5B 32 30 30 7E` on the pipe. The target report identifies the opener, zero content bytes and the failed closing marker. The next key fails. |
| #302, `release-fault` | Normal completion, lost completion and Stop after issue each deliver one release. A short write during physical button-up or during cleanup delivers only `1B 5B 3C` of the release. Both reports retain the three confirmed bytes. |
| #302, `real-short` | With and without BREAK, Windows completes zero of nine bytes. One attempt leaves only the press and K on the pipe (`1B5B3C303B323B324D4B`). The target reports the release as unsent. |

The supplied `real-short` probe compares every short release to a fixed
three-byte prefix. Its `match=False` is expected when Windows returns zero.
Validate the actual completion count, one release attempt, peer bytes and
report together. The separate three-byte cases exercise positive short writes.

The Release build had zero warnings and errors. Each backend passed the 118
Core tests, 15 Telnet contracts, serial, input order and recording order tests.
Both modes also passed all five reproduction checks above and the packaged
WPF broadcast, serial profile and AI input suites. The serial profile tests
verify English and Japanese key warnings through acknowledgement.
The serial checks used Windows named pipes and controlled signal results. The
host enumerated zero COM ports. Physical signals, unplug and reconnect remain
unverified.

## ABI 20 input delivery after AI control return and Stop Paste

The R3 Windows x64 archive is `artifacts/abi20-input-delivery-r3-win-x64.zip`
(SHA-256 `B8D2269E9D91E0179CE38E4974B6E7A012C2A991989B3D80F399E69EE01D777C`).
The application and Core DLLs extracted from the archive have SHA-256 hashes
`16A5933ED4760B5E7C6EC4C85A27005A2D3ECCAF7290488521E55CEA90A7B45B`
and `2234A28B6AE02AF7A09E4C7CB2AA8012ED4B5F5FF1FB5F6B5A360905E60A53D1`.

The four independent projects from the local review archive ran against
those DLLs with `TABTTY_RUST_SESSIONS=0` and `1`. Each mode passed 20 cases.
The logs and `Verify-Delivery.ps1` are under
`artifacts/abi20-input-delivery-r3-tests/`.

| Probe | Observations in both modes |
| --- | --- |
| `ai-mouse` | One release attempt for each of success, lost completion, three bytes and zero bytes. Automatic revocation after the lost or short completion added no bytes. The AI suite also verifies cleanup when control returns with a button still held. |
| `stop-body` | With and without Stop Paste, zero bytes, three bytes and a full 128 bytes followed by completion loss each produced one failure report and stopped broadcast. No closing marker or subsequent K reached the peer. Only the zero case reported the opening marker alone. The short and lost completions confirmed 3 and 0 body bytes respectively. Healthy completion retained broadcast, closed the frame and allowed K without an error report. |
| `overlap-win` | A three-byte or uncertain left release and an unsent right release retained separate labeled results on the same target. Each single-failure control reported only its failed button. All four peer streams matched. |
| `single-mouse` | The tab retained a warning after partial or uncertain delivery. Successful and zero-byte completions raised no uncertainty notice. The serial profile suite checks the confirmed count and acknowledgement in English and Japanese. |

The Release build completed with zero warnings and errors. Each mode passed
118 Core tests, 15 Telnet contracts, serial, input and recording order tests,
the three WPF suites and the prior regression probes. For `real-short`, the
zero-byte checks use the completion, attempt count, actual peer stream and
unsent status as described for R2.

The local log archive is `artifacts/abi20-input-delivery-r3-tests.zip`
(SHA-256 `928DFA663217BBF323B6FB9A164DC847A9B661F19E5E0244BC1D383AA72401E0`).
After extraction, run `Verify-Delivery.ps1` and `Verify-Regression.ps1`
from that folder to check the saved results. Both checks passed on a fresh
extraction. The archive contains logs and check scripts only.

The host enumerated zero COM ports. Windows pipes and controlled I/O
exercised completion behavior. Physical signal levels, BREAK timing, unplug
and reopening a real port remain unverified. R3 has no new 30-minute load
measurement.

## ABI 20 broadcast interruption and capture loss

The R4 Windows x64 archive is `artifacts/abi20-broadcast-stop-r4-win-x64.zip`
(SHA-256 `985806AE78ABD98A5BD8802268B9FAF53B6BB941BD2F79A1478456E548F74330`).
The application and Core DLLs extracted from the ZIP have SHA-256 hashes
`2533D91AE545D425E1498B7D1CB92D6A6B7D2827DF45C1FD774FC500895523F6`
and `2234A28B6AE02AF7A09E4C7CB2AA8012ED4B5F5FF1FB5F6B5A360905E60A53D1`.
The Release build completed with zero warnings and errors.

The independent review probes used the extracted DLLs. Both managed and
Rust session adapters passed the following 19 cases per mode.

| Probe | Observed result |
| --- | --- |
| `stop-keys` (5) | The first of three tabs received AB. Cancellation before or after the middle peer accepted B produced one window report with the first target submitted, one confirmed byte and unknown remaining delivery for the middle target, and the last target unsent. The middle echo was A in both cases. Loss of completion with and without Stop preserved the same prefix. When the second write completed successfully after Stop, the report identified both submitted targets and the unsent last one. Direct C did not repeat earlier input. |
| `pipe-keys` (2) | Stop during the second Windows pipe write left exactly 1,024 of 2,048 X bytes on the peer and in local echo. The report confirmed 1,024 bytes without inferring whether the remaining write reached the device. The healthy run delivered and echoed 2,048 bytes without an incident. Both tails contained only C. |
| `release` (12) | Capture loss followed by a short, zero or uncertain release stopped broadcast before K. Successful cleanup allowed K. Stop or capture loss during an issued release retained one incident. A left short write followed by a right zero completion retained both labels and outcomes. Each button had one attempt and one acknowledgement cleared the report in every case. |

The WPF `--broadcast-splits` tests also cover quiet cancellation before
admission and use the report dialog to acknowledge interrupted input and
overlapping button failures. The same fixture now owns session setup and
teardown for the controlled broadcast key, paste and mouse cases.

Both modes passed 118 Core tests, 15 Telnet contracts, the serial, input
and recording order suites, the WPF broadcast, serial profile and AI suites,
and the prior 20 delivery cases. The older `real-short` comparator still
expects a three-byte write. For zero-byte completions the checks verify the
actual zero count, one attempt, the press and K only, and the unsent report.

The local archive `artifacts/abi20-broadcast-stop-r4-tests.zip` (SHA-256
`25F5597B03B9D134F487BB03746B27E5E63E43E1FA082CD9C73985DB52C089D5`)
contains logs and three PowerShell checks. `Verify-Stop.ps1`,
`Verify-Delivery.ps1` and `Verify-Regression.ps1` all passed after extraction.

No COM ports were enumerated. The Windows pipe and controlled signal tests
leave physical DTR, RTS, flow control, BREAK timing and release, unplug and
reopening a device unverified. R4 has no new 30-minute workload measurement.

## ABI 20 input boundaries and delivery reports

The R5 Windows x64 archive is `artifacts/abi20-input-boundaries-r5-win-x64.zip`
(SHA-256 `DC44598B1828620FAE2517DDB6FF2C12821DBEB54986090E34AA71CEE4A64AAE`).
The Release build completed with zero warnings and errors. The test directories
used the application and Core DLLs extracted from the archive. Their SHA-256
hashes matched the published files.

| File | SHA-256 |
| --- | --- |
| `TabTty.dll` | `028223AA2B2D9AE1D3A34BACFBF1678DC060A4E5AAA555472F4313EC2A62007D` |
| `TabTty.Core.dll` | `8073483AAFF7759286C9E5CC24E8519253AC1A0F28575B9189543100300CC058` |

The six projects from the R4 review reproduced the following results with
`TABTTY_RUST_SESSIONS=0` and `1`. All 34 cases passed in each mode.

| Probe | Observations |
| --- | --- |
| `boundaries` (8) | After Stop and a direct C, the middle peer received the complete UTF-8 character followed by C (`E6 97 A5 43`), Enter followed by C (`0D 0A 43`), or an escaped IAC followed by C (`FF FF 43`). The serial case split the character at byte 1,024. Stop excluded the next Z and left the last target unsent. The uninterrupted controls submitted to all three targets. |
| `pipe-utf8` (2) | The Windows pipe confirmed 1,024 bytes ending in E6. After Stop the adapter wrote the remaining two bytes of the character. Peer input and local echo both contained 1,023 X characters followed by 日C. The control ended in 日ZC. |
| `stop-press` (5) | A pending or lost completion retained three confirmed bytes for the middle tab. A successful completion after Stop updated the same report and the peer received one press and one release. The last tab received nothing. |
| `direct` (4) | Pasting X日Z confirmed two payload bytes on a short write and one on zero or lost completion. Echo ended at X. The healthy run echoed all three characters and raised no warning. The WPF test also checks that bracketed paste framing contributes no payload bytes. |
| `release-retry` (7) | A refused release and cleanup shared one report for the gesture. One acknowledgement cleared it. The report retained the BREAK refusal and any subsequent three-byte completion or successful recovery. A two-second cleanup timeout named the timeout and showed zero confirmed bytes. The healthy control delivered the release at (4, 5) without a warning. |
| `mixed` (8) | Five combined masks retained both overrun and parity or framing details in the exception and recording notice. Three single-category controls retained only their own category. All eight kept the screen and the exact Raw bytes `72 65 61 64 79 0D 0A` with an Incomplete recording. |

The Stop boundary applies after a successful write with a known byte count.
The target lifetime and send deadline remain in force while completing that
unit. Cancellation during an outstanding write can leave its delivery
unknown. The client preserves the confirmed prefix and never replays that write.

The 16 controlled serial cases passed per mode. The tests used a driver
substitute and reopened an ordinary file exclusively. Windows enumerated
zero COM ports. Physical DTR, RTS, flow control, BREAK duration and release,
unplug and reopening a real port remain unverified. R5 has no new 30-minute
workload measurement.

Each mode passed 118 Core tests, 15 Telnet contracts, input order, recording
order, serial, WPF broadcast, localized serial notices and AI collaboration.
The earlier 19 interruption cases and 20 delivery cases also passed. The
legacy `real-short` probe compares against three bytes and prints
`match=False` when the pipe completes with zero bytes. Both zero-byte cases
per mode had one release attempt, only the press and K on the peer, and an
unsent result. Separate controlled cases verified three-byte completions.

The log archive `artifacts/abi20-input-boundaries-r5-tests.zip` has SHA-256
`A36FA0D229EE37BE38D7DBF20F5FFF2CEDCC3ADE36CCF9F238BA21D547FFABA1`.
Run `Verify-Boundaries.ps1`, `Verify-Stop.ps1`, `Verify-Delivery.ps1` and
`Verify-Regression.ps1` in the extracted folder to check the saved logs.
All four checks passed before archiving and on a fresh extraction.

## ABI 20 paste closure and mouse gesture outcomes

The R6 Windows x64 package is `artifacts/abi20-paste-gesture-r6-win-x64.zip`.
The Release build finished with zero warnings and errors. The five R5 review
projects ran with the application, Core and native terminal DLLs matching the
files extracted from this archive.

| File | SHA-256 |
| --- | --- |
| Windows x64 ZIP | `31F2EE165D2855E29E1A1A61C8E9A33B1A4E648D80FF930E928B68FCCB38DE31` |
| `TabTty.dll` | `C1BD4F22F7DB63BCE506F871D46CEDE40EB5CD34529A2E4A7CA7EEEF4C08C43F` |
| `TabTty.Core.dll` | `D0C239F01E1E16768FDE0D68C4214325F6970D4AE352E4708650722F69EEDD9C` |

Each mode passed 15 failure and control cases and 30 encoding cases with
`TABTTY_RUST_SESSIONS` set to `0` or `1`.

| Probe | Observations |
| --- | --- |
| `telnet-close` (2) | After the closing marker timed out, the peer stream ended at `1B 5B 32 30 30 7E 58 1B 5B 32`. No retry, queued reply or K followed. The session rejected K and local echo remained X. The healthy control sent the complete closing marker, the status reply and K in order. |
| `pipe-close` (2) | The Windows pipe confirmed six opening bytes and zero closing bytes after Stop Paste. The report identified only the opener, zero body bytes and the closing failure. K was rejected. The healthy control delivered both markers and K. A separate WPF case checks that a three-byte closer cannot be classified as opener only. |
| `overrun` (4) | With recording off, masks 0x02 and 0x06 retained the received screen and the localized failure, with automatic tab closure disabled. The same outcomes held when Disconnect followed confirmation of the fault before WPF processed it. |
| `mouse` (7) | An acknowledged report stayed dismissed after successful release on Stop or capture loss. A late press completion updated the outcome. A successful left press and rejected right press retained separate labels and one left release. A queued press cancelled before submission settled as unsent, with only the earlier K on the peer. |
| `codec` (30) | The UTF-8, JIS and Alt interruption points and uninterrupted controls matched the peer bytes and echo, including codec closure before a direct C. |

The WPF suite also checks for a new partial release failure after an early
acknowledgement. A new failure remains visible with its confirmed prefix.
The previous `real-short` fixture prints `match=False` on zero completion
because it expects three bytes. The independent checks verify the actual
count, one attempt, the peer stream and the unsent result.

The host enumerated zero COM ports. The controlled driver and Windows pipe
runs leave physical DTR, RTS, flow control, BREAK timing and release, unplug
and reuse of a real port unverified. The #301 dependency remains open.
R6 has no new 30-minute load measurement.

Each mode passed 118 Core tests, 15 Telnet contracts, 16 controlled serial
cases, input and recording order, WPF broadcast, localized serial notices
and AI collaboration. The earlier 34 boundary cases, 19 interruption cases
and 20 delivery cases also passed.

The local archive `artifacts/abi20-paste-gesture-r6-tests.zip` (SHA-256
`0CCE41BC027CD09474EDA953337DA930F2AFA1D52FBA48AE1DB094C90F48C179`)
includes the five R5 review projects, Replay.ps1, the logs and five check
scripts. All 156 extracted files matched their source hashes. All five
checks passed both before archiving and after extraction. The archive
README gives the commands for checking logs and replaying the five projects.

## ABI 20 terminal replies and concurrent failures

The R7 archive is `artifacts/abi20-reply-outcomes-r7-win-x64.zip`.
The Release build completed with zero warnings and errors. The R6 review
script checked each project's application, Core, terminal, native and
Japanese resource DLLs against the published files.

| File | SHA-256 |
| --- | --- |
| Windows x64 ZIP | `D052327A8849D83663C2C310411DCD58BEE2FBD83F0BC4772245DF1E9F3F8759` |
| `TabTty.dll` | `8E50F8582863103B7C00EA9626DA1174ADDA9224F3BAC627CFDE584AB1C898D1` |
| `TabTty.Core.dll` | `8772FF4D6F4625599AD849DEEFF11DBA6688B62635D71FE5BCD2F2963BF10212` |

The five R6 review projects passed 23 cases per mode with
`TABTTY_RUST_SESSIONS=0` and `1`. The checks used controlled I/O,
a local listener and WPF with isolated settings.

| Probe | Observations |
| --- | --- |
| `queued` (2) | K waited while the terminal replied to a device status request. The healthy peer received the closing marker, `1B 5B 30 6E` and K in order. After timeout the stream ended with `1B 5B`. The session rejected the waiting key and local echo remained X. |
| `reply` (3) | A later K also failed after a partial reply or a partial closing marker. Neither sequence was replayed. The normal control echoed XK. |
| `paste-ui` (3) | Stop Paste after X in XZ. The normal control raised no warning. On failure the Japanese UI distinguished the closing marker from the subsequent terminal reply and retained the one confirmed body byte. The WPF regression suite also checks four UTF-8 bytes for X日 with three closing bytes excluded. |
| `mouse` (7) | A right press cancelled behind K in either queue was unsent. The left press remained submitted and the peer received one left release. A zero completion for the right press retained separate results. A failed drag was labeled as a drag and distinguished zero from three confirmed bytes. Successful presses and a completed drag retained the expected releases. |
| `overrun` (8) | With recording off, both masks retained the overrun and any accompanying parity or framing detail, with and without Disconnect. Two rejected ClearBreak attempts added the release error. All cases kept the screen, released the file handle and prevented automatic tab closure. |

A failed terminal reply invalidates the session before the next ordered write
gets its turn. A refusal during serial BREAK before a write starts remains
a separate outcome. The COM checks used a controlled signal function with
a file handle. The host enumerated zero COM ports. Physical DTR, RTS, flow
control, BREAK timing and release, unplug and reuse remain unverified.
The subsequent [software review](https://github.com/TabTty/TabTty/issues/294#issuecomment-7673780483)
closed #301 and #302. R7 has no new 30-minute workload measurement.

Both modes passed 118 Core tests, 15 Telnet contracts, 16 controlled serial
cases, input and recording order, WPF broadcast, bilingual serial failures
and AI collaboration. The previous 45 reply and closure controls, 34 boundary
checks, 19 interruption cases and 20 delivery cases passed. The legacy
`real-short` fixture compares against three bytes and prints `match=False`
on zero-byte completion. Both zero-byte cases per mode showed a single
release attempt, only the press and K on the peer, and the unsent result.

The archive `artifacts/abi20-reply-outcomes-r7-tests.zip` (SHA-256
`0C7652775BF81659AE7A8273A47F4CAB0B80E264D2CF1820BEDC6EC023D58450`)
contains the five R6 review projects and their replay script, saved logs
and six PowerShell checks. The project sources and replay script match the
R6 review files. All 166 files matched their source hashes after extraction.
All six checks passed before archiving and on a fresh extraction. The README
describes how to rerun the 23 cases and verify the saved results.

## ABI 20 paste ordering and repeated mouse presses

R8 addresses the three #298 cases from the R7 review. Both session modes
use the same terminal and WPF input changes. The default remains managed.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi20-paste-handoff-r8-win-x64.zip` | `2A3E10538E10BA701FD35A750C92DA8D233198C7E6930FDEDCADDA0728EE904D` |
| `TabTty.dll` | `5FE4E4CFE415C34E8A4B411F00147D94AF3A2EBD7D8EF6A3C60E3DDC9565C251` |
| `TabTty.Core.dll` | `2170E4D6C24BDDE0C7EE424740237FC5FDC11B06FD01CD9FA68BA90F87CAF807` |

The Release solution built with zero errors and warnings. The existing
ABI 20 terminal DLL and all 23 source hashes matched its build manifest.
The review projects checked the packaged DLLs before running.

| R7 review project | Checks per mode | Observed behavior |
| --- | ---: | --- |
| `tcp` | 62 | After an injected partial status reply, all 60 loopback streams ended at `1B 5B`. There were zero later write attempts. The queued key was also rejected. The healthy peer received the full reply and bracketed X. These trials test a forced race and do not estimate its frequency. |
| `gates` | 8 | A paste rechecks the connection after obtaining its send turn. Five injected failures with shutdown held pending emitted no marker. The healthy paste and both screen observation cases preserved order. |
| `state-ui` | 2 | After Stop Paste, the reply takes its send turn before paste ownership ends, independently of an observer holding session state. Both WPF streams ended with the closing marker, `1B 5B 30 6E` and K. A subsequent receive and J produced only J. |
| `mouse` | 7 | A new right press waiting behind K left the earlier right press visible. The report distinguished the unsent repeat and retained three confirmed release bytes on a partial write. Capture loss and Stop produced a single report with no replay. |

The session input order and WPF broadcast suites include regression tests
for these cases. The gesture retains a bounded summary per target and
button so a pending press cannot erase the preceding submission.

No physical COM ports were enumerated. Controlled serial tests leave
physical DTR, RTS, flow control, BREAK duration and release, removal and
port reuse unverified. R8 has no new 30-minute workload measurement.

Both modes also passed the 23 R6 review cases, 118 Core tests, 15 Telnet
contracts, 16 controlled serial cases, serial short writes, input and
recording order, WPF broadcast, bilingual serial notices and AI collaboration.

The local archive `artifacts/abi20-paste-handoff-r8-tests.zip` (SHA-256
`EF411F694B234F5060A2AEFFDC7B54F6A544C5E6ECD281D08576217112E7CBA9`)
contains both review suites, replay instructions, logs and three verification
scripts. The 20 source, project and replay files matched their respective
review versions. All 60 files matched their source hashes after extraction.
All three scripts passed before archiving and on fresh extraction.

## ABI 20 deferred replies and paste timeout reports

R9 addresses the three R8 review findings for #298. The default session
path remains managed. Release built with zero warnings and errors. The
terminal DLL and all 23 source hashes matched the ABI 20 build manifest.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi20-reply-capacity-r9-win-x64.zip` | `97F0BD9DF8285BB3C5E10B981CCB93F73B560C6B29A5E131DC34641192801310` |
| `TabTty.dll` | `F364BEE6C01EE0EB3D06600702FD35AF4AC21644BB60AB1CD2FA64198C88AD97` |
| `TabTty.Core.dll` | `A1602B3EDB9CF0622C08661CA3FDABEF8E86307BEED1E59CF8A7FD3508BEA089` |

Stopping a paste before its opening write transfers its input slot to
the pending replies. The session reserves the queue and byte capacity
before removing the replies from the terminal. Each reply waiting for a
turn counts separately. Once the ordered writer takes the batch, the
single active write batch retains one slot and all reserved bytes until
completion. The session still limits input to 256 units and 2 MiB.

The session input order tests also hold the writer while offering a key.
With 128 earlier keys and 128 deferred replies the extra key is rejected
until capacity becomes available. With 129 earlier keys and 128 replies,
admission fails explicitly and the affected session rejects further input.
With a batch of 128 replies already writing and another 128 queued, K waits
its turn and follows all 256 replies.

| R8 review probes | Checks per mode | Peer and UI observations |
| --- | ---: | --- |
| `keys` | 3 | The peer received 128 A inputs, all 127 or 128 status replies and K and J. No paste marker or body was sent. |
| `gates`, `queue-ui` | 5 | The peer received 255 or 256 replies before the subsequent input. WPF reported a stopped paste, with no queue error. |
| `state-ui` | 2 | The healthy paste sent 日Z. With the second preparation delayed, only the three bytes of 日 preceded the closing marker, the reply and K. The notice identified the timeout, the confirmed prefix and the unsent remainder. |
| `mouse` | 5 | One notification distinguished the first submitted right press, the second zero or three-byte outcome and the third unsent press on Stop or capture loss. The healthy control retained both submissions. The dialog and accessible text agreed. |

The WPF broadcast suite also checks the English timeout notice and
interrupted third press. Each gesture keeps counts and a failure per
target and button, so repeated presses do not require a growing history.

The final package passed all 15 R8, 79 R7 and 23 R6 review cases per mode.
Each mode also passed 118 Core tests, 15 Telnet contracts, 16 controlled
serial checks, serial short writes, input and recording order, WPF
broadcast, bilingual serial notices and AI collaboration. Five additional
runs of the input order suite passed per mode.

The final replay reused the review test executables built during R9
validation, checked their sources and replaced the product DLLs with
hash-verified copies from the final package. The archive
`artifacts/abi20-reply-capacity-r9-tests.zip` (SHA-256
`D88545688FE5EDC4A40AA5A8EB0835DB5F564A6040C759BC34E59E37292A3B69`)
includes instructions to rebuild all 14 probes. The 31 source, project
and replay files matched the reviews. All 84 files matched their source
hashes after extraction. All four verification scripts passed both before
archiving and after extraction.

The host enumerated zero COM ports. Physical signals, BREAK timing,
unplug and reuse remain unverified. R9 has no new 30-minute measurement.

## ABI 21 input results and SSH transport

R10 keeps the managed transport as the default. Use the matching application
and native DLL together. ABI 21 adds SSH transport, authentication and
channel frame operations. The following hashes identify the local Windows
candidate tested on 2026-12-14.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi21-ssh-session-r10-win-x64.zip` | `E4064F92400EAF439D0BD8F4E18620821C30672DF34F614ABC405C9E7619EF27` |
| `TabTty.dll` | `0AB7C94415F63A9BF0D02652BD913254C62F9974E9DC1E9FF15F95BEDCAF04CC` |
| `TabTty.Core.dll` | `4BEB52D79B27B186CC7DEDA752D2B4FC62515AE25D315BB7AD19A3588E1C36BC` |
| `tabtty_terminal.dll` | `047134B2A8A7B8AFF562FE0E47162F483BC531EAB3ABB4F56F576BF12DAEB051` |

### Input results and reply ownership

The terminal counts each automatic reply waiting for the ordered writer
against the same 128-reply allowance as the replies still in the terminal.
The writer releases that count when it takes ownership or abandons the
batch. The input byte charge stays with the batch through completion.

| R9 case | Observed in each session mode |
| --- | --- |
| Two reads behind a held key | 64 + 64 delivered all 128 replies before K. With 65 + 65 or 127 + 127 the second read failed with a resource limit and the session rejected K. |
| Single paste | The opening deadline produced a retained timeout notice with zero confirmed bytes. Explicit Stop produced no timeout. The successful control delivered both characters. |
| Broadcast paste | The stalled tab reported three confirmed payload bytes and an unsent remainder. Its peer received 日, the closing marker, the reply and K. The control received 日Z. |
| Broadcast mouse | A press outside a target's grid kept its original position in the report. A second press inside that grid retained its own submission or partial result. The two-success control retained both submissions. |

The gesture assigns press numbers before testing each recipient's grid.
The report groups consecutive identical results. Beyond 64 presses of
one button it shows bounded totals and identifies any pending or failed
press by number. This avoids inferring order from successful submissions.

### SSH and SFTP

The Rust path parses identification and KEXINIT, binds the selected host
algorithm to the returned proof, hashes the exchange transcript, requires
successful verification before deriving traffic keys, and uses the first
exchange hash as the session identifier across rekeys. See
[RFC 4253 sections 4 and 7](https://www.rfc-editor.org/rfc/rfc4253).
Rust frames packets, checks padding, manages sequence and per-key limits,
and drives AES-GCM or AES-CTR with encrypt-then-MAC. Synchronous callbacks
use the application's existing private OpenSSL context for agreement,
hashing, signature primitives and packet protection. C# owns key handles,
asynchronous reads and writes, deadlines, NEWKEYS installation and the
destination-bound trust decision.

Rust also builds the authentication service request, method requests and
interactive answers. It parses service, success, failure, partial success
and method-specific challenge messages. C# still owns method preference
and prompt orchestration, private-key signing and the final signature
envelope. Rust decodes channel frames, including terminal and transfer
recipients, data ranges, request replies and exit requests. Managed code
still coordinates rekey, request correlation, EOF, channel closure,
transfer lifetime and SFTP operations. These remain migration work.

The independent loopback OpenSSH tests used saved profiles, a shell and
a simultaneous SFTP upload, listing, download and removal. The peer
requested rekey after 32 KiB. Each run recorded eight received NEWKEYS
packets, including the initial exchange. Raw recording contained the
terminal marker and excluded the transfer marker.

| Exchange | Cipher | User key |
| --- | --- | --- |
| ML-KEM-768 with X25519 | AES-128-GCM | Ed25519 |
| Curve25519 SHA-256 | AES-128-CTR with SHA-256 ETM | RSA-3072 |
| Curve25519 SHA-256 libssh variant | AES-128-GCM | Ed25519 |
| ECDH P-256 | AES-256-CTR with SHA-512 ETM | ECDSA P-256 |
| ECDH P-384 | AES-256-GCM | ECDSA P-384 |
| ECDH P-521 | AES-128-GCM | ECDSA P-521 |
| DH group 14 | AES-128-CTR with SHA-512 ETM | Ed25519 |
| DH group 16 | AES-256-CTR with SHA-512 ETM | Ed25519 |

These eight runs used Ed25519 host keys. Four additional runs used RSA
and the three ECDSA host formats. A controlled peer supplied an invalid
Ed25519 exchange signature. Both backends rejected it before NEWKEYS,
trust approval or credential acquisition. The public-key test caught
an intermediate build rejecting success after signing. The final decoder
accepts success and failure in this state and rejects a second PK_OK.

The final product DLLs passed 118 Core tests, 15 Telnet contracts,
16 controlled serial cases, input and recording order, WPF broadcast,
bilingual serial notifications and AI collaboration in each mode. All
seven session profile scenarios passed in both modes, including trust and
credential cancellation, directional EOF, mixed tabs and transfer UI.
The controlled peer exercised password and multi-factor authentication.
The independent OpenSSH runs used public keys. Failure inside the signing
primitive remains unverified.

The release decision still requires the #298 results alongside the SSH
and SFTP migration gates, clean Windows validation and fresh workload
and memory results on the same distribution for #309 and #39. The R10
candidate has no new 30-minute measurement. Physical COM signals, BREAK
duration, unplug, port reuse and the live three-transport check remain
deferred to #45.

### R10 local evidence

The package manifest matched all 25 native source hashes. Debug and
optimized Rust test runs each passed 790 checks. The three recording
measurements excluded from the parallel suite also passed in a separate
single-thread run. The optimized tests used 16 codegen units with LTO
disabled. The distribution used the normal Release build settings.

The archive `artifacts/abi21-ssh-session-r10-tests.zip` (SHA-256
`DC9CF900235EDBB06D07A8B7E1D36500D3AD3D10757045963BF89DB1D5538168`)
contains the 11 R9, 15 R8, 79 R7 and 23 R6 review checks per mode,
product regression logs and replay instructions. All 134 files matched
their source hashes after extraction. All six verification scripts
passed before archiving and after extraction.

## ABI 22 authentication and input cancellation

R11 keeps the managed transports as the default. The channel frame now
carries an explicit exit kind. ABI 22 is required on both sides of the
boundary. The following hashes identify the local Windows candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi22-session-r11-win-x64.zip` | `F69ED4A4F523971F8B2AA0C77478DF674F12431BE7871B71E647E0059FDFD5B3` |
| `TabTty.dll` | `35ADA7FF31E21BD7D2B1D5162318F9AC2FF4A8F8623E7B555FEF707B5D0708F8` |
| `TabTty.Core.dll` | `DF3578C9CFDBF9434E3454A3CB49BB363D50069FBF14734E579697D95825AAC8` |
| `tabtty_terminal.dll` | `15904A727D8177657931903306D9DC87E3E61B4AD6F2F4BECD4B11D93408F8B4` |

### R10 review cases

* After an unsupported password change request the method stays unavailable
  for that connection attempt. The saved-profile fixture accepted a signed
  key as a partial factor, then offered only password. The credential
  callback was invoked once and the shell stayed closed. The control
  without a change request kept password eligible. The Rust adapter uses
  named ABI identifiers for the authentication methods.
* A user authentication response may involve external approval. With the
  connection wait set to two seconds, both immediate and 3.5-second
  responses succeeded. The session cancellation token applies throughout
  this wait. Connection setup, service negotiation, writes, rekey and
  shell startup retain their own deadlines.
* Interactive responses dispose the source answers once copied. On the
  native path the intermediate writer clears its plaintext immediately
  after encoding, before awaiting the send. This lifetime check is by
  source inspection. The challenge and late-answer tests check observable
  behavior. They do not measure erasure from process memory.
* Both decoders preserve the terminal channel's exit status or signal.
  The controlled peer sent 37 or TERM, then additional output. Connection
  details retained the result after disconnection and Raw contained only
  the later terminal payload. Missing status stays unknown. The signal
  label accepts up to 64 printable non-space ASCII bytes. The remote
  diagnostic and language tag are not displayed or recorded.
* Losing capture cancels queued gesture input independently of the mode.
  The peer received only the four-byte status reply in two capture-loss
  runs and the explicit Stop control. A separate cleanup deadline still
  applies to buttons whose press reached the writer. The reply queue owns
  admission, pending byte accounting and the count waiting for the writer.
* After a confirmed three-byte 日, a zero completion for Z leaves a known
  unsent remainder. The same prefix with no reported write completion
  retains the uncertain disposition. Successful and first-zero controls
  remain distinct.
* English and Japanese status tests cover invalid authentication replies,
  channel frames and malformed Telnet commands. The application localizes
  typed errors and recognizes existing diagnostic text for replayed errors.

See [RFC 4252 section 8](https://www.rfc-editor.org/rfc/rfc4252#section-8)
for password change, [RFC 4254 section 6.10](https://www.rfc-editor.org/rfc/rfc4254#section-6.10)
for remote termination notifications, and the [OWASP secrets management
guidance](https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html)
for secret lifetime. There are no new dependencies or changes to persisted
credentials.

### R11 results and outstanding work

The distribution matched all 25 native source hashes. Both session modes
passed the R10 review probes and all 128 R6–R9 cases, 118 Core tests,
15 Telnet contracts, 16 controlled serial line checks, input and recording
order, 28 WPF broadcast checks, 12 AI checks and seven session profile
scenarios. The latter include all 11 transfer window checks. The desktop
test opened the connection details menu after disconnection and checked
the displayed exit code and signal in separate sessions.

The Rust candidate passed the same twelve independent OpenSSH shell and
SFTP runs as R10, including rekeys. The optimized Rust test build passed
790 tests and all three separately scheduled recording measurements.
These tests used the same compiler settings as the R10 optimized tests.

The local archive `artifacts/abi22-session-r11-tests.zip` has SHA-256
`60B29EC521707EDBA92C4F54AABB72D81245F8DF25326A58523F9182C56C8733`.
All 151 files matched after extraction and all seven verification scripts
passed before and after archiving.

The signing primitive failure case, remaining SSH and SFTP lifecycle
migration, clean Windows distribution check and sustained performance
and memory measurements are still outstanding. No production switch was
made. Physical COM testing remains deferred to #45.

## ABI 22 R12 authentication, exit order and paste results

The Windows x64 candidate keeps the same ABI and default as R11. The
packaged native DLL and all 25 source hashes in its manifest matched.
The managed and Rust connections share the prompt and delivery adapters.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi22-session-r12-win-x64.zip` | `4213DF6534E37F822ECBD0D1C4DD79348D6C3C981143AE23138890D844D65FB1` |
| `TabTty.dll` | `CB5DD7C9D8871F96B7F3A13CC7B6AA9831771FDF1D3B141E688D3ABE3F55C627` |
| `TabTty.Core.dll` | `AA1D55CF036B6A8CE1F87D000C4C51AE6BCEA9FAE3EF57B8547BBC66450D4E7B` |

### R11 review cases

* A password refusal followed by partial key success preserves the three
  password submissions allowed in the next stage. The saved reference
  appeared on request 1 only. Requests 2 through 4 required fresh input.
  A password change request still disabled password for the entire attempt.
  The message decoder and progression adapter share the method identifiers.
* The loopback peer disconnected with the password prompt outstanding.
  Both modes ended the connection and cancelled the request before the
  independent 1.7-second observation. An in-progress packet read passes
  to the protocol loop when a dialog completes. The existing cancellation
  tests also covered late passwords, private keys and interactive answers.
* The peer sent 768 alternating stdout and stderr bytes, exit status 7,
  another 768 bytes and a completion marker. Connection details exposed no
  status at bytes 0, 1 and 767. Status 7 appeared at byte 768 and remained
  visible after reverse input and shutdown. Raw output retained the exact
  payload. Status and signal each use the first valid notification and
  its own count of preceding terminal bytes. Packet replies do not wait
  for terminal consumption.
* Three unpaced serial pastes per mode completed the first 1,024 bytes
  and reported zero on the final write. The WPF report marked the suffix
  unsent. Lost completion remained uncertain. The paced controls agreed.
  In one paced run the other tab stopped at 1,021 body bytes, matching
  1,033 received bytes including both markers.
* Both decoders rejected trailing fields for authentication and channel
  messages. The Japanese UI showed the corresponding localized errors.

### Signing and interoperability

Run `eng/Test-SshSigningFailure.ps1` after building the Release Core tests.
It builds a separate copy of Core under artifacts and advertises zero
Ed25519 output capacity while preserving the actual buffer. OpenSSL
returned 0 from EVP_DigestSign. Both connection modes failed authentication
before shell startup. The distribution has no fault injection hook.
This exercises local signing failure separately from server refusal.

Twelve Rust-mode tests used an independent loopback OpenSSH server with
eight key exchanges, five host key formats, simultaneous shell and SFTP
and repeated rekeying. Each recorded eight received NEWKEYS messages.
The test keys were generated locally. The evidence archive excludes private
keys and server logs.

### R12 verification

Each mode passed all 118 Core checks including SSH and SFTP, 15 Telnet
contracts, 3 SSH transport checks, 16 controlled serial cases, the input
and recording order checks, 28 WPF broadcast checks, 12 AI checks and all
seven profile scenarios including 11 transfer window checks. Each mode
also passed the R6 through R9 controls (128 cases), the R10 controls and
the R11 reproductions. The unchanged optimized Rust test executables
passed 790 cases and three separately scheduled recording measurements.

The archive `artifacts/abi22-session-r12-tests.zip` has SHA-256
`B057DF5749DD450E5F1EDDE5CEA4241D09A44F602ADDA74EF5C55C56BCCA4530`.
All 129 files matched after extraction and Verify-Suites.ps1 passed again.
The 430 files inside the distribution matched the published directory.

Remaining work includes SSH rekey and channel lifecycle migration, SFTP
channel management, clean Windows validation and sustained performance
and memory measurements on the release candidate. Physical COM validation
remains deferred to #45. There was no production switch.

## ABI 23 R13 connection prompts and paste boundaries

Use the matching Core and terminal DLLs. ABI 23 adds a stage-local public
key probe index to the shared authentication state. The cumulative limit
of eight probes still applies to the whole connection. Managed and native
connections use the same saved profile, trust UI and credential callbacks.

| Windows x64 file | SHA-256 |
| --- | --- |
| `artifacts/abi23-session-r13-win-x64.zip` | `3BE47ADD2E2820AA87ADDD9C8782AC6734658479CA3CB70F6E2DA31371825B7D` |
| `TabTty.dll` | `DD18D1304CD2279681E18871D16B6C6F2345AC02958F1BEB19A26909143E5B97` |
| `TabTty.Core.dll` | `93187C67F5738A4B8450A7645F36B4632234FAF8559C3DA94E4BA3664E00DCFA` |
| `tabtty_terminal.dll` | `6E0F652CCB271CCE1F6549D5647BA42F4F9A2DAD1533008519094A11F340AB9D` |

### R12 review cases

* The loopback server ended the connection about 420 ms after the
  handshake. All six blocked host approval, saved credential and password
  callbacks observed cancellation. Connection attempts finished in
  417–468 ms from prompt entry, before the fixture released the reply.
  The test exercised callback invalidation without persisting a host key
  or unlocking a real vault. The monitor shares the initial extension
  window with the service exchange and hands its outstanding packet read
  back to the protocol loop. The established channel pump retains ownership
  during rekey.
* Both peers opened a shell after an initially refused probe, a partially
  successful password and a new probe and signature with the selected key.
  Only the algorithm position resets at the stage boundary. An accepted
  key stays used. The session contract suite exercised the default Ed25519
  fixture and the configured ECDSA P-256, P-384, P-521 and RSA keys in
  both modes. The signing fault fixture explicitly selects Ed25519.
* Each mode completed three named-pipe trials at each line delay (0 and
  1 ms). The receiver got the opening marker, 341 Japanese characters and
  a newline (1,024 body bytes), the closing marker and the next key K.
  BREAK refused Z before submission. A separate controlled test interrupted
  a three-byte character after its first byte and confirmed disconnection
  with no closing marker. Short writes and lost completions remain fatal.
* The 33rd interactive round and eighth partial-success transition yielded
  typed errors and Japanese text. English and Japanese WPF status checks
  also cover server disconnects. Live SSH failures carry a protocol code
  across the UI boundary. Historical text-only reports retain diagnostic
  lookup for compatibility.

Protocol references include [RFC 4252 section 5.1](https://www.rfc-editor.org/rfc/rfc4252#section-5.1)
for partial success, [RFC 4253 section 11.1](https://www.rfc-editor.org/rfc/rfc4253#section-11.1)
for disconnects and [RFC 8308 section 2.4](https://www.rfc-editor.org/rfc/rfc8308#section-2.4)
for the initial extension message.

### R13 results and outstanding work

Both modes passed the R10–R12 reproductions, 118 Core checks, 15 Telnet
contracts, three SSH transport checks, six SSH session contracts, 16
serial controls, input and recording order checks, 28 broadcast checks,
12 AI checks and 11 transfer window checks. The prompt, cancellation,
directional EOF, saved profile and mixed connection scenarios also passed.
The injected signing failure ended authentication in both modes.

The Rust suite passed 790 tests and all three separately run cases.
Twelve independent OpenSSH loopback runs on the Rust path completed shell
and SFTP operations with repeated rekeying. All 430 packaged files matched
the release directory. All 102 files in the local evidence archive matched
after extraction and `Verify-Suites.ps1` passed on the extracted results.

* `artifacts/abi23-session-r13-tests.zip` SHA-256
  `15B0834AC6B905A49FBF620152C23297213B0D993624483F78216540F50E6778`

Managed sessions remain the default. Remaining work includes Rust ownership
of rekeying and channel lifecycles including SFTP, clean Windows validation
and 30-minute load and memory measurements on the release candidate.
Physical COM checks remain deferred to #45.

## ABI 23 R14 rekey approval and serial paste

The managed session adapter coordinates host decisions and incoming SSH
packets in both modes. The R13 native library and ABI remain unchanged.
All 25 Rust inputs matched the manifest.

| Windows x64 file | SHA-256 |
| --- | --- |
| `artifacts/abi23-session-r14-win-x64.zip` | `73AE081BB7B0EB33209A9834B7D3485B8604A1F9E21553DC73A8FC90FB9555A0` |
| `TabTty.dll` | `5A1B3A892FC1514915A2E2C55F60E33DF988278EC78645D3772DE51CFF28ED5E` |
| `TabTty.Core.dll` | `DB334B6A394D351D9FA0BA353549756DE3F1F56729F6938219AF870BB8F759D4` |
| `tabtty_terminal.dll` | `6E0F652CCB271CCE1F6549D5647BA42F4F9A2DAD1533008519094A11F340AB9D` |
| `artifacts/abi23-session-r14-tests.zip` | `4FF10E8985018D85FB47FE43D83D46EAFDDF5828387208ED5CC6DF6B1A4D34D2` |

### R13 review cases

* The saved-profile loopback tests use `eng/Test-SessionProfiles.ps1
  -Scenario ssh-rekey-prompts`. On each path, rejecting the first key
  ended the attempt with one decision. A completed rekey queues its key
  for a decision after the active one. Only the approved fingerprint can
  skip a new decision.
* The peer sent an authentication method list while approval of a changed
  key was pending. Both sessions opened a shell after approval. The service
  scenario also opened a shell after more than three seconds in a prompt
  with a two-second network budget. Only the remaining network time resumes.
* After shell startup the peer disconnected about 420 ms into the rekey
  approval. The callback token was cancelled and the session ended after
  477 ms in managed mode and 434 ms in Rust mode, measured from prompt entry.
  The tests exercise approval callbacks with synthetic keys.
* One encrypted read stays with the session across the prompt boundary.
  Service, authentication and channel packets wait in order for their
  original reader. The hold queue accounts for up to 64 KiB and 128
  packets. At capacity the current packet stays with the reader and
  further reads pause until a decision. Disconnect detection behind a
  saturated queue can therefore wait for that decision.
* With unbracketed UTF-8 input, both line delays (0 and 1 ms) passed
  three times per mode. Each trial confirmed 1,024 bytes, echoed 341
  Japanese characters and delivered K after BREAK without an empty
  closing write. A failed JIS reset remained fatal and reported failure
  to return to ASCII. R12 bracketed controls also passed.
* A peer offering only an unsupported outgoing cipher produced a typed
  diagnostic in both modes. Desktop checks exercised English and Japanese
  negotiation, packet, channel and paste errors.

### R14 regression results

Both modes passed 118 Core checks, 15 Telnet contracts, three SSH transport
checks, six SSH session checks, four rekey scenarios, 16 simulated serial
controls, input and recording order, 28 broadcast checks, 12 AI checks,
11 transfer window checks and the signing fault fixture. All 12 independent
OpenSSH runs exercised Rust-mode shell and SFTP transfers with repeated
rekeying. The managed Core rerun included a missing vault test vector.
The JIS status test used the paste command path after correcting the test
setup. The archive checks matched 430 application files and 87 evidence
files. The extracted evidence passed `Verify-Suites.ps1`.

The default connection path remains managed. Outstanding work includes
Rust ownership of rekeying and channel lifecycles, SFTP channel management,
clean Windows deployment and sustained performance and memory measurements
on the final build. Physical serial verification remains deferred to #45.
The native unit suite was not repeated for this unchanged library.

## ABI 23 R15 prompt cancellation and input completion

The managed session adapter handles these changes for both session modes.
The native ABI remains at 23. All 25 Rust source inputs matched the
manifest. The native library is unchanged and its unit suite was not rerun.

| Windows x64 file | SHA-256 |
| --- | --- |
| `artifacts/abi23-session-r15-win-x64.zip` | `4098546E9AD948D3FDA212A64FC7256FFCDA872B73C99596266E7D570073032F` |
| `TabTty.dll` | `7D1C30725828A0F8BE47C5D5882FCB4F33540B459790FB6BBB107A529ECA027B` |
| `TabTty.Core.dll` | `3EFC2A3F36B74DAC653DD46188D0418487084BF57FD8F458F189FF39697F7DD9` |
| `tabtty_terminal.dll` | `6E0F652CCB271CCE1F6549D5647BA42F4F9A2DAD1533008519094A11F340AB9D` |
| `artifacts/abi23-session-r15-tests.zip` | `B7EEA85FDA7B4B37EFA74CBE4214FD1F19182905CDB09A189D9EA8FE3091069A` |

### SSH approval and receive order

* Cancelling a password prompt discarded queued host decisions. Only the
  initial host decision occurred. Rejecting a host key during a stalled
  exchange ended the attempt as a cancellation within 2 ms of rejection
  in the two recorded trials. These observations are not latency limits.
* The same rekey handler suspends the active startup deadline for trust
  decisions. A shell opened after 2.7 seconds of approval time with a
  two-second network budget during channel open, PTY and shell requests.
* Held data and control messages have separate counters. After 127 and
  128 data packets the client processed a rekey or a disconnect. The
  rekey runs delivered 133 and 134 characters respectively. A 132-packet
  data run delivered 138. The 64 KiB and 128-packet hold limits remain.
  A further data packet can still pause reads until approval and delay a
  disconnect queued behind that packet.
* Both modes classified the invalid identification length and displayed
  the Japanese identification error. Transfer channel errors use the
  channel diagnostic.

### Serial input and broadcast results

* After BREAK interrupted ordinary JIS input at 1,024 confirmed bytes,
  the pipe received `1B 28 42 4B`. Input retained its turn until the
  ASCII reset completed. An unsafe split or a failed required reset
  closes the session.
* Stopping paste at that boundary reported 1,024 confirmed bytes and
  an unsent remainder. Both bracketed and unbracketed reset timeouts
  produced an encoding reset failure. A separate WPF case reported all
  1,012 body bytes sent when only the subsequent terminal reply timed out.

### R15 regression results

Each mode passed 118 Core checks, 15 Telnet contracts, three SSH transport
checks, six SSH session checks, eight rekey scenarios, 16 simulated serial
controls, input and recording order, 29 broadcast checks, 12 AI checks,
11 transfer window checks and the signing failure fixture. The R12 through
R14 review probes passed. Twelve independent OpenSSH runs exercised Rust
shell and SFTP sessions with repeated key changes. The archive comparison
matched 430 application files and 113 evidence files. The extracted
evidence passed `Verify-Suites.ps1`.

The managed path remains the default. Rust ownership of rekeying, channel
lifecycles and SFTP channel management is still incomplete. Clean Windows
deployment, sustained load and memory checks remain pending for the final
candidate. Physical serial measurements are deferred to #45.

## ABI 23 R16 trusted output and text boundaries

Use the final Windows x64 build listed below. It supersedes an intermediate
R16 build that cancelled approval on an established channel close and lost
the last six bytes in the R14 queue test. Only startup close immediately
invalidates a pending channel approval. The final build passed both cases.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi23-session-r16-final-win-x64.zip` | `B984C6FD5EEC03FBCBE4FD5430315FFDEE536F72D6FF5AAC8B031854750F3704` |
| `TabTty.dll` | `BC6F1DF0104949A0E33C1197CEA395CC3DFB65F07A74F44FC9951FB41BADFD60` |
| `TabTty.Core.dll` | `4FA6526C6DE931B8CCB343D6BABECBF882001FE38BABC460B041BDCC3753C081` |
| `tabtty_terminal.dll` | `6E0F652CCB271CCE1F6549D5647BA42F4F9A2DAD1533008519094A11F340AB9D` |
| `artifacts/abi23-session-r16-tests.zip` | `3050AC2D298B21568E5FD8E5F345FED0B3F26CDE2CF1987EC8A3BAF3DEC3F090` |

### R16 acceptance checks

* The SSH receive queue tags held packets with the key generation. The
  pump releases the approved prefix before presenting the next decision.
  With A, B and C presented in sequence, both modes retained 24 bytes
  on screen and in Raw when C was rejected or the server disconnected
  during its prompt. Accepting both changes delivered 30 bytes. A separate
  fixture sent different text under B and C and verified only B's text
  survived rejection of C. The receive limits and backpressure still apply.
* During PTY setup, channel close cancelled the pending prompt in both
  modes. A close on the transfer channel stays separate. Once the shell is
  established, final data and close remain ordered through the trust check.
  The R14 127- and 128-packet rekey trials delivered 133 and 134 characters.
* The startup request now receives the recorded failure from the SSH
  channel. Rejection during channel open, PTY or shell setup returned
  interaction cancellation in four trials per stage and mode. The R15
  review captured the race. Local repetition on R15 did not reproduce it.
* A paste blocked by zero SSH credit expired before submission, with zero
  confirmed bytes and a localized timeout. The deadline test distinguishes
  a timeout from caller cancellation. Both Telnet resource errors now
  carry diagnostic codes and have English and Japanese status messages.
* At the 1,024-byte BREAK boundary, incomplete CP932, UTF-8 and JIS input
  blocked the next key. Complete characters allowed the next key, with an
  ASCII designation first for JIS. Failed ASCII restoration after Stop
  closed both broadcast and AI input before any further keys were sent.
* The AI paste fixture returned `submitted` for a confirmed 1,012-byte
  body and two six-byte markers even when the later terminal reply timed
  out. The interrupted reply still disabled subsequent input.

### R16 regression results

Both modes passed 118 Core checks, 15 Telnet contracts, three SSH transport
checks, six SSH session checks, 11 rekey scenarios, 16 simulated serial
controls, input and recording order, 29 broadcast checks, 12 AI checks
and 11 transfer window checks. The R12 through R15 probes and OpenSSL
signing fault checks passed. Twelve Rust-mode OpenSSH runs exercised
shell and SFTP traffic with repeated key changes. The archive comparison
matched 430 application files and 156 evidence files. The extracted
evidence passed `Verify-Suites.ps1`.

The R13 loopback fixture needed a retry after ssh2 rejected a generated
test key before listening. The test assemblies were rebuilt to match the
updated diagnostic identifiers. All 25 native inputs matched the manifest.
The native library was unchanged and its unit suite was not rerun.

Managed connections remain the default. Rust ownership of rekeying,
channel lifecycles and SFTP channel management remains incomplete.
Clean Windows deployment, sustained load and memory measurements remain
pending. Physical serial verification is deferred to #45.

## ABI 24 R17 approval during exchange and serial completion

Use the final package below. An intermediate build treated a shortened
mouse report as a split text character and prevented another button's
release. Restricting text recovery to encoded text restored the release
in the three-press test. Both modes passed the complete broadcast suite
with the final package. ABI 24 distinguishes the Telnet reply limit from
the metadata limit. Keep the Core and terminal DLLs together.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r17-final-win-x64.zip` | `21B05720AD37CF3231BAA1596CCB30762BAAC3BC2007A73255186F9A904B4C0C` |
| `TabTty.dll` | `A8D21804E25E5090346B2FF32256EC4189F0F7F3D0CF2DCC52C37B63CB90193D` |
| `TabTty.Core.dll` | `10AF6F8804EDBABC462D05F5CBECA3FCC53DB538E397B2B965434484D6B60DFD` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `artifacts/abi24-session-r17-tests.zip` | `7DF705AD98772C36450F69DA2002AB69D5E28E14469754678BB643938B753141` |

### R17 acceptance checks

* If approval of SSH host key B arrives while the exchange for key C is
  waiting, the channel reader can deliver the approved prefix before
  that exchange finishes. Both approval timings retained 24 bytes on
  screen and in Raw when the server abandoned exchange C.
* The same reader now handles OPEN confirmation and startup data.
  During OPEN and PTY startup, rejecting C retained the 24 bytes from B
  in Raw. Accepting both changes yielded 38 bytes including the end
  marker. Closing the startup channel while B was pending cancelled
  approval and admitted zero bytes. The OPEN close test observed no PTY
  request. The earlier 127- and 128-packet rekey cases still delivered
  133 and 134 characters.
* Broadcast and AI Stop tests held the first 1,024 bytes and failed
  the remaining one or two bytes of a CP932, UTF-8 or JIS character.
  All twelve failure cases across both modes refused the following
  keys. All twelve successful completions allowed them. Signal validation
  and BREAK state are shared by the two adapters.
* Plain and bracketed AI paste returned `submitted` when the connection
  ended after all required bytes had been confirmed. A later terminal
  response failure remains separate from input delivery.
* Both Telnet paths accepted 65,520 reply bytes and classified 65,590
  bytes as a control reply limit. The cumulative limit kept all six
  payload markers. The WPF checks exercised English and Japanese
  messages for typed SSH pending approval and host signature errors.
  These display checks did not force an actual server signature failure.

### R17 regression results

Each mode passed 118 Core tests, 15 Telnet contracts, 3 SSH transport
tests, 6 session contracts, 13 rekey prompt scenarios, 16 simulated serial
controls, input and recording order checks, 29 broadcast checks, 12 AI
checks and 11 transfer window checks. The R15 and R16 probes and the
separate OpenSSL signing failure fixture passed. Twelve Rust-mode
OpenSSH runs completed with terminal and SFTP traffic and eight NEWKEYS
events each. Rust tests passed 790 cases with three measurement tests
ignored. All 25 native inputs matched the manifest. The archive checks
matched 430 distribution files and 129 evidence files. Run
`Verify-Suites.ps1` in the extracted evidence directory to validate the
recorded results. The accompanying README describes the replay commands.

The managed transport remains the default. Rust ownership of rekeying,
channel lifecycles and SFTP channel management is still incomplete. Clean
Windows deployment, sustained load and memory checks on this build remain
pending. Physical serial verification is deferred to #45.

## ABI 24 R18 disconnect boundaries and repeated SSH keys

Use the final Windows x64 package below. Its terminal library is unchanged
from R17. During testing, an intermediate build disconnected after a
failed write of a single printable ASCII key. The final version retains
the warning and the connection when every possible prefix consists only
of printable ASCII. The line remains unsafe after an uncertain write
that could split a multibyte character or a shift sequence.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r18-final-win-x64.zip` | `6566AC895BB16D74E0A60101BB5334928A61398641D3950A2B8FA8ED6CEDD346` |
| `TabTty.dll` | `B6A7D48FA42830D0793C3B93B6E81DBD443EE1E89DB77092FF6DEB7393DE7200` |
| `TabTty.Core.dll` | `81AE806CB94BF8A47EB3DB68DBFD0C0DF2F86F7DF8C0F6F25399A523732BF15C` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `artifacts/abi24-session-r18-tests.zip` | `A5D1BA104E6A3FF5AFDFBA71757187BB2F2278611A4EB25E47611778CC041467` |

### R18 acceptance checks

* The first serial write was still pending when broadcast Stop or AI
  takeover occurred. With CP932, UTF-8 and JIS, all twelve interrupted
  cases across both modes refused the next two keys. All twelve completed
  controls allowed them. Zero confirmed bytes can still mean that the
  receiver holds part of the first character.
* Disconnect closes write admission independently of device release. The
  2,048-byte plain text and paste trials issued exactly one 1,024-byte
  write on disconnect. Holding the handle open did not admit the suffix.
  The controls issued two writes. These checks used local named pipes.
* Broadcast results retained complete content counts of 1,024 bytes for
  plain paste and 1,012 for bracketed paste. A confirmed opener alone
  reported zero content bytes. A stopped paced paste preserved the
  confirmed byte and the unsent suffix. A full AI paste still returned
  `submitted`.
* While exchange C stalled, approval covered consecutive exchanges
  with the same fingerprint up to the next different key. The shell
  delivered all 36 bytes to the screen and Raw. OPEN and PTY startup
  retained all 36 bytes in Raw including the 12 bytes of extended data.
  With a one-second liveness interval, the 2.2-second OPEN delay no
  longer triggered a premature global request.
* In both modes the Telnet control limit preserved `41 42 43 0D` and
  column zero regardless of the read boundary. Mouse input at the
  256-unit queue limit produced a Japanese notice and left the session
  connected. Truncated SSH proof and OPEN replies reached the typed
  exchange and channel errors before credentials or PTY requests.
* The native TCP adapter shares its readiness and retry loop. Each SSH
  direction groups its key, IV and MAC key and releases uninstalled
  material on failure.

### R18 regression results

Each mode passed 118 Core tests, 15 Telnet contracts, 4 SSH transport
checks, 7 SSH session checks, 13 rekey scenarios, 16 simulated line
control checks, input and recording order, 29 broadcast checks, 12 AI
checks and 11 transfer window checks. The OpenSSL signing fault and
twelve independent OpenSSH trials also passed. Rust reported 790 passes
and three ignored measurements. The R16 and R17 replay checks passed.
The first R16 startup replay stopped producing valid observations after
a test server key error. The evidence includes the failed run in
`retries` and the complete rerun in `results`.

The archive comparison matched 430 distribution files and 128 evidence
files. All 25 Rust inputs matched the native build record. Run
`Verify-Suites.ps1` from the extracted evidence folder to check the saved
results. Its README explains how to repeat the probes.

Managed sessions remain the default. Moving the remaining SSH rekey,
channel lifecycle and SFTP channel management into Rust is still pending.
Clean Windows deployment and sustained performance and memory measurements
remain open for this package. Physical COM checks are deferred to #45.

## ABI 24 R19 serial echo order and SSH liveness

The Windows x64 package uses the same ABI 24 terminal DLL as R18.
The managed transports remain the default. For the candidate path,
set `TABTTY_RUST_SESSIONS=1` before launching the application.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r19-final-win-x64.zip` | `622AFB6F3FEB9F740967DB4F73E8796BCDC5B589E49D5564E6EF79165C5F1A0F` |
| `TabTty.dll` | `25548834BD5AE995B50230FDAFAE7F68C5B99FAFDA77A66CBFF23E4AFC37B76F` |
| `TabTty.Core.dll` | `59A4320AE35687978C908DDA7BE53E2C4C919DB2A0269151A8222DEDA9BB12AA` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `C9ECEE3D0EA501208F4106C26AB1AC854B4C9A9ED94B64AF7A076BCD345702B8` |
| `artifacts/abi24-session-r19-tests.zip` | `8982722D3E106A507297720FE31A789A6FA08486BAFF9CCA47F2536086B7E67A` |

### R19 focused results

* Stopping the first serial write leaves delivery uncertain. When the
  issued 1,024 bytes contain only printable ASCII, a Japanese character
  in the unissued suffix no longer forces a disconnect. Both modes still
  block further input if an unfinished write could split a CP932 character.
* With the second write held, all 16 combinations of backend, text or
  paste, broadcast or AI, and completion or disconnect showed 512 echoed
  characters before the peer's output. Completion added the remaining
  512 characters once. Disconnect preserved just the confirmed prefix.
* A queued mouse release followed the press exactly once with either
  255 or 256 input slots occupied. Subsequent motion produced no drag.
  The queue drained without disconnecting.
* After three unanswered SSH probes, authenticated output restarted the
  idle count. Three new requests preceded the next liveness timeout.
  A valid channel OPEN refusal produced the same startup refusal as a
  rejected PTY request. Truncated confirmations remained protocol errors.
* Japanese WPF reports identified an ended session separately from the
  confirmed paste range. A truncated first EXT_INFO, a misplaced EXT_INFO
  and a truncated GLOBAL_REQUEST cancelled the pending trust decision
  and displayed a localized SSH control error.

### R19 coverage and limits

Each mode passed 118 Core tests, 15 Telnet contracts, four SSH transport
checks, nine SSH session checks, 13 rekey scenarios, 16 simulated line
checks, input and recording order, 29 broadcast tests and 11 transfer
window tests. The OpenSSL signing fault and 12 independent OpenSSH trials
passed. The R17 and R18 replay checks passed on the package DLLs.

The AI highlight fixture keeps the initial pending blank row check. It
then writes visible text without a match so the evaluated row has a
distinct text revision. All 12 AI checks passed in each of five runs
per mode with the original deadline. The cause of the intermittent
R18 timeout remains unconfirmed.

All 430 distribution files and 153 evidence files matched their archive
entries. All 25 Rust inputs matched the native build manifest. The Rust
test log is from R18 (790 passes and three ignored measurements). Run
`Verify-Suites.ps1` in the extracted evidence directory to check the
captured results. The README lists the local replay commands.

Remaining work includes Rust ownership of the SSH rekey and channel
lifecycle and shared SFTP channel management, clean Windows deployment,
and sustained performance and memory tests on the final candidate.
Physical COM checks remain deferred to #45.

## ABI 24 R20 macro delivery and concurrent SSH channel opens

The Windows x64 build below keeps the R19 ABI. The default uses managed
sessions. Set `TABTTY_RUST_SESSIONS=1` for the Rust session candidate.
The paths share a Rust terminal engine.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r20-verified-win-x64.zip` | `E5B6C3AC4434E1F3F15FED060144C89A5341914D90FEE6C23B6F7D2776857362` |
| `TabTty.dll` | `DC560638A17507F602A6142BEC3EED2D2D5B8C7C1BEC74FACA05AB927E590985` |
| `TabTty.Core.dll` | `9F1D31E65CDCEE11D09439B8FA7481AC1A3A94C8FB0520DEDC02B80D9C8B25EE` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `C9ECEE3D0EA501208F4106C26AB1AC854B4C9A9ED94B64AF7A076BCD345702B8` |
| `artifacts/abi24-session-r20-tests.zip` | `A5A0629F5DBDBB6E473A124259674A2EB9D44EE019E0416E6076A9F07B4DC4BD` |

### R20 focused results

* A serial macro stopped inside a CP932, UTF-8 or JIS character held the
  input turn through cleanup. All six successful controls finished the
  character and any required ASCII reset before the next key. In all
  twelve timeout and zero-completion cases the session blocked the next
  key and reported uncertain delivery.
* For ordinary macro text, the first confirmed 1,024 bytes appeared as
  512 characters before subsequent peer output. Completion appended the
  suffix once. Disconnect preserved the prefix. All 48 broadcast and AI
  mixed-encoding probes also passed. A separate synthetic password test
  confirmed that neither write produced any local echo, including on
  disconnect.
* Unsupported incoming SSH channels received OPEN_FAILURE for the peer's
  channel number before or after the terminal OPEN confirmation. The
  terminal still reached its shell. A second fixture exercised delayed
  liveness replies. All 72 repetitions of OPEN, PTY and shell refusal
  immediately followed by disconnect retained the startup refusal.
* Japanese command feedback reported the closed session as disconnected.
  A misplaced EXT_INFO after host key approval used the localized SSH
  control diagnostic. The command check injected the typed failure
  directly and does not estimate real-world race frequency.

An intermediate build applied text recovery to partially sent mouse
reports. Both modes missed an independent button release in the third
press test. The verified build limits encoding recovery to text. The
evidence keeps the intermediate results separate from the package runs.

### R20 coverage and limits

Each backend passed the 118 Core checks (including the serial macro
assertions), 15 Telnet contracts, four SSH transport checks, ten SSH
session scenarios and 13 rekey cases. Input and recording order, the
16 simulated serial controls, 29 broadcast checks and 11 transfer window
checks passed in both modes. The OpenSSL signing fault was exercised
separately. Twelve independent OpenSSH sessions passed with the Rust
candidate.

The AI highlight fixture waits for the displayed row and the highlight
result to agree on identity and revision. A timeout now reports the
visible range and pending frame state. The original 12-second deadline
remains. Each backend passed all 12 AI tests five times on this package.
The cause of the earlier intermittent timeout is still unconfirmed.

The archive check compared 430 distribution files and 152 evidence
files. All 25 Rust inputs matched the native manifest. The native library
is unchanged and the archived Rust result (790 passes, three ignored)
comes from R18. Extract the evidence ZIP and run `Verify-Suites.ps1`
to check saved observations. Its README covers local replay.

This package has no new sustained load or memory measurements. Rust
ownership of the remaining SSH rekey, channel lifecycle and shared SFTP
channel management, plus clean Windows validation, remain open. Physical
COM validation stays deferred to #45.

## ABI 24 R21 SSH startup ordering and input delivery

The Windows x64 candidate uses the same ABI and native terminal as R20.
Managed sessions remain the default. Use `TABTTY_RUST_SESSIONS=1` for
the Rust transport candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r21-verified-win-x64.zip` | `A0CA62548C530CD8D5901F449061AF0BA08E5F908CD70DA58DC06EFD7E74645A` |
| `TabTty.dll` | `92248AF0A9C944BFB9B687ECACD9C2F8DEAD8FABB39281770EC7A5AE462AFCCF` |
| `TabTty.Core.dll` | `7426C84A0F49AF2BF2D61763E4A87BFD5951B0F1830B6339224E9C18F65ED8E6` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `C9ECEE3D0EA501208F4106C26AB1AC854B4C9A9ED94B64AF7A076BCD345702B8` |
| `artifacts/abi24-session-r21-tests.zip` | `747126983063BEA1CFF4354E973405EEC18A8BDB8BB88BA7C15BC48AE9791C38` |

### R21 results

* The SSH packet pump continued to receive while the initial viewport
  was measured. Neither early OPEN output nor the PTY control overlapped
  that measurement. Startup delivery and resize share the session state
  grant. Output after shell success remained available for normal reads,
  including adjacent DATA on the same stream.
* With a one-second deadline and a 1.55-second local processing delay,
  both modes preserved the server's shell refusal and the earlier Raw
  bytes. The session returned to the history owner contained the early
  stdout and stderr. Startup cancellation and refusal also preserved all
  three recording formats. The Terminal assertion now checks UTF-16LE
  with its BOM. A 500 ms callback after shell success ceased delaying
  readiness. The controlled probe observed readiness at 508 ms and
  522 ms including the first 500 ms callback.
* Direct, prepared, pasted and broadcast-pasted Telnet input echoed
  `Aÿ` before `PEER`. Only a successful suffix added `Z`. The tests
  also cover a write ending between the two wire bytes of an escaped
  IAC. Paste and macro sends share a cursor over complete encoded units.
* A matching mouse release during bracketed paste followed the end
  marker and any deferred replies exactly once. The WPF check covered
  release before, during and after paste. Toggling echo from an open
  menu after disconnect showed the localized disconnected state.

### R21 coverage and limits

Both paths passed the Core suite (118), Telnet contracts (15), SSH
transport (4), SSH session (12), rekey (13), simulated serial controls
(16), broadcast (29), transfer window (11), input and recording order,
and five full AI runs (60 test cases per mode). The separate OpenSSL
signing fault and 12 independent OpenSSH configurations passed.
The archive includes R18 through R20 reproductions against R21.

Initial concurrent rekey runs saw EOF in one case per mode. A subsequent
managed repeat stopped when a loopback peer failed to start. One of 1,000
fresh synthetic keys failed a separate generation and parse check. The
fixture now verifies its generated host keys before use. The original
EOF causes are unconfirmed. Complete rekey runs passed before and after
the fixture change. The evidence includes the initial logs and separate
repeat results.

The archive check compared 430 distribution files and 182 evidence
files. All 25 Rust inputs matched the native manifest. The Rust suite
record of 790 passes and three ignored tests is from R18. Run
`Verify-Suites.ps1` in the extracted evidence directory to check the logs.
Its README describes local replay.

The remaining SSH rekey and channel lifecycle and shared SFTP channel
management still need Rust ownership. This build has no sustained load,
memory or clean Windows acceptance results. Physical COM checks remain
deferred to #45.

## ABI 24 R22 SSH startup replies and Telnet interruption

The Windows x64 candidate uses the same ABI and native terminal as R21.
Managed sessions remain the default. Use `TABTTY_RUST_SESSIONS=1` for
the Rust transport candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r22-verified-win-x64.zip` | `8EA3EBB6C31861D30F2688BA02B6C64ABCC97945B34922D0B2B502585F9EC0D9` |
| `TabTty.dll` | `5C5F53B81EA7D545B6A19EB53486B1198797EE4FE14AE6A6882DC36FD378F52E` |
| `TabTty.Core.dll` | `B713B2CB5FF1FDB97721F45B726AFC07C7AE508B17AF7659D37C468F7505E0D4` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `9244A3AB443DABD2084B81ED9EE41F84B7DC3588EE8F1CCF7D23B7C45D28BA89` |
| `artifacts/abi24-session-r22-tests.zip` | `E3392CCBAFA8C57E8AADE60C4A2961ED26F4F0F09B4356786FF4CB72DB64E43C` |

### R22 results

* During SSH startup, the session queues terminal replies in send order
  before it admits the first key. A peer with zero send credit issued a
  cursor query immediately before or after shell success and sent
  512 KiB of padding. The client returned receive credit, the peer
  reopened the send window and the cursor report arrived. The first
  grant covered 524,292 or 524,297 bytes depending on read boundaries.
  Each Raw file held all 524,301 bytes. The repository test independently
  checks the reply precedes the first key.
* Cancellation during the second viewport measurement retained
  `AFTER` alone and `BEFOREAFTER` when output also preceded shell
  success. The session tracks each completed receive batch. A single
  delivery and a split delivery with 129 terminal queries both retained
  the visible prefix and all 1,540 Raw bytes. Japanese WPF tabs reported
  the reply queue limit and malformed SSH global responses in Japanese.
* When a second write failed or was cancelled midway through doubled
  IAC, the Telnet session stopped accepting input before releasing the
  writer. The peer observed `41 FF` with no appended key. Stopping at
  the safe point before the second write allowed completion and produced
  `41 FF FF 43`. These are controlled wire tests. They cover ordinary,
  broadcast, AI and paste input.

The Windows x64 session runs loaded matching product assemblies and used
the test assemblies and symbols checked in
`artifacts/abi24-session-r22-verified-bin`. The startup ordering fixture
uses peer key changes to signal packet progress during suspended
callbacks. The evidence includes separate test and package hashes.

Both modes passed Core (118), Telnet (15), SSH transport (4), two SSH
session runs (15 each), two rekey runs (13 each), input and recording
order, simulated serial controls (16), broadcast (29), transfer window
(11), and five AI runs (60 cases per mode). The signing failure fixture
and 12 independent OpenSSH configurations passed. The archive also
includes R18 through R21 reproductions against R22.

An initial sandbox run could not validate recording destinations and
failed recording tests. The full Core and transport results above use
the same binaries under the normal Windows user account.

The archive check compared 430 distribution files and 205 evidence
files. All 25 Rust inputs matched the native manifest. The Rust suite
record of 790 passes and three ignored tests is from R18. Run
`Verify-Suites.ps1` in the extracted evidence directory to check the logs.
Its README describes local replay.

Rust ownership of SSH rekey, channel lifecycle and shared SFTP channel
management is still incomplete. This build has no sustained load,
memory or clean Windows acceptance results. Physical COM checks remain
deferred to #45.

## ABI 24 R23 SSH startup failures and interrupted Telnet units

The Windows x64 candidate uses the same ABI and native terminal as R22.
Managed sessions remain the default. Use `TABTTY_RUST_SESSIONS=1` for
the Rust transport candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r23-verified-win-x64.zip` | `8367CC642F919D0F1E182C965351AFED7B9D1AFF7B086D126C023F13E03A6389` |
| `TabTty.dll` | `6B169A2E0FB1BCD3D0EA6915E2A222274C6932D8913B6C98BB7D8180E028B85D` |
| `TabTty.Core.dll` | `BD58DC9D595E5776DB4DD5FF81BEDE9ADE2941B16EA3837820B6D2573D8BCF33` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `9244A3AB443DABD2084B81ED9EE41F84B7DC3588EE8F1CCF7D23B7C45D28BA89` |
| `artifacts/abi24-session-r23-tests.zip` | `DC7D4A8E0CE3D0E37E4AA4F1A1873EBA6C375061E2C4218CDCE5665604E70C92` |

### R23 results

* If the SSH channel closed during the second viewport measurement,
  the attempt failed before the Connected event, both with and without
  a pending cursor query. The tab retained `EARLYLATE` and the Raw log
  held the corresponding 13 or 9 bytes. Failing the first Raw write
  cancelled the channel startup before the peer accepted the PTY.
  Only the successful recording control requested a shell.
* Cancelling during the final drain with 128 status queries completed
  normally. At 129 the WPF tab displayed the localized reply limit,
  retained output, cleared the running state and enabled reconnect.
  The additional close test removed that tab on its first attempt.
* The startup reply remains asynchronous and ordered before the first
  key. With zero send credit and 512 KiB of incoming data, consumption
  returned credit and the peer received the reply. With no new credit
  the two-second deadline produced a connection warning. The tab stayed
  open with automatic closure enabled or disabled. A window grant after
  400 ms allowed the reply and normal closure.
* Controlled Telnet short writes stopped after CR, IAC in AYT, or the
  first byte of a CP932 character. The session blocked the next key when
  completion was uncertain. Macro cancellation also blocked handoff after
  failed character completion or JIS reset. Safe completion and reset
  allowed the following keys. WPF broadcast tests checked both CR LF
  and CP932. The input order suite also checked interrupted Telnet BREAK.

Both modes passed Core (118), Telnet (15), SSH transport (4), two SSH
session runs (16 each), two rekey runs (13 each), input and recording
order, simulated serial controls (16), broadcast (29), transfer window
(11) and five complete AI runs (60 cases per mode). The isolated signing
failure and 12 independent OpenSSH configurations passed.

The local archive contains R18 through R22 reproductions against R23.
Run `Verify-Suites.ps1` in the extracted evidence folder to check the logs.
The README describes local replay. Archive verification compared 430
distribution files and 277 evidence files. All 25 native build inputs
matched the manifest. The Rust result of 790 passes and three ignored
tests is the R18 record for the unchanged native library.

SSH rekey, channel lifecycle and shared SFTP channel management still
need Rust ownership. This candidate has no sustained load, memory or
clean Windows acceptance results. Physical COM tests remain deferred
to #45.

## ABI 24 R24 SSH channel closure and Telnet input boundaries

The Windows x64 candidate uses the same ABI and native terminal as R23.
Managed sessions remain the default. Use `TABTTY_RUST_SESSIONS=1` for
the Rust transport candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r24-verified-win-x64.zip` | `4F89CDBF3123C13656D97A87562B7A5475628B76E395C22155F0577C3477ED2B` |
| `TabTty.dll` | `08845EF07F135995A1FF8D2F2627910CA9929F2BACE6146F43DB6F9D90AE6A54` |
| `TabTty.Core.dll` | `1FBC646A89AC12E5E3F6E52FFB78C12BD9B81D870EDE78EAF4CAB44ABB217014` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `9244A3AB443DABD2084B81ED9EE41F84B7DC3588EE8F1CCF7D23B7C45D28BA89` |
| `artifacts/abi24-session-r24-tests.zip` | `5DEA9FDC8A5AE2CAF9C6FFFDC320B436F5B725A3DBC583325161904A1CD55578` |

### R24 results

* The WPF connection path and its cleanup use the same exception filter.
  During the second startup measurement, peer CLOSE, SSH DISCONNECT
  and TCP EOF all left a stopped, reconnectable tab with the received
  text visible. In the manual removal tests the first attempt succeeded,
  including when DISCONNECT and local cancellation overlapped.
* Terminal work stops on receipt of CLOSE. A controlled packet stream
  held the outgoing CLOSE response. Startup admission already failed
  during that interval. Two peer fixtures observed no window change
  after close. Live controls received the new terminal size.
* With 512 KiB of terminal output, the control server observed a window
  adjustment. An injected write failure during the grant preserved
  the output and surfaced as an I/O failure. The repository SSH session
  test also interrupts a grant after writing the encrypted length.
* An interrupted Up key, CR LF under BINARY or NVT, and partial NAWS
  blocked the next key. Healthy controls accepted it. CP932 recovery
  checks encoded unit boundaries over the issued range. An uncertain
  suffix of one or two single-byte kana allowed continued input while
  retaining the delivery warning. A possible split of a double-byte
  character blocked continuation. These tests use a scripted transport
  and include WPF broadcast operations.

Both modes passed Core (118), Telnet (15), SSH transport (4), two SSH
session runs (17 each), two rekey runs (13 each), input and recording
order, simulated serial controls (16), broadcast (29), transfer window
(11) and five AI runs (60 cases per mode). The isolated signing failure
and 12 independent OpenSSH configurations passed.

The local archive includes R18 through R23 reproductions against R24.
Run `Verify-Suites.ps1` in the extracted evidence folder to check the
logs. The README describes local replay. The archive check compared
430 distribution files and 342 evidence files. The 25 native inputs
matched the manifest. The Rust result of 790 passes and three ignored
tests is the R18 record for the unchanged native library.

SSH rekey, channel lifecycle and shared SFTP channel management still
need Rust ownership. This candidate has no sustained load, memory or
clean Windows acceptance results. Physical COM tests remain deferred
to #45.

## ABI 24 R25 SSH shutdown and Telnet control writes

The Windows x64 candidate keeps the native library and ABI used by R24.
Managed transports remain the default. Set `TABTTY_RUST_SESSIONS=1` for
the Rust transport candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r25-verified-win-x64.zip` | `9355E59A31219222ADD97491886FDAA0BF616C9E6043BDEA7E3877109F2D9919` |
| `TabTty.dll` | `825E6FDCF0EEE7FD4AC7BADA3CE9134A6C01B4334DC7CBFAFF3478D9383EC07C` |
| `TabTty.Core.dll` | `76E79D93548AE1CD750BD09EAA8FD89BFE948207A930C19742B4C9FC9DA94039` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `9244A3AB443DABD2084B81ED9EE41F84B7DC3588EE8F1CCF7D23B7C45D28BA89` |
| `artifacts/abi24-session-r25-tests.zip` | `06A09973031A82F198101C6D49A09E4827EFABAFA991CD9152FD60EA3235275A` |

### R25 results

* After SSH receive EOF and Pause, Resume rejected both overwrite and
  append before file preparation. The four Raw bytes remained intact.
  A separate worker acquired the recording lock and completed disposal
  within the four-second observation period. The live control opened a
  new recording part. Reverse input and SFTP remained available after
  directional EOF, including an actual SFTP open on the same connection.
* A key queued behind resize was rejected after CLOSE. The server received
  exactly one CLOSE reply and no key data. During rekey the close wait
  stayed pending until deferred writes completed. A failed exchange
  faulted that wait. Injected terminal, reverse-input and SFTP OPEN
  packet failures reached the session owner. A final cursor query received
  before normal channel closure left no spurious WPF warning.
* A controlled Telnet writer interrupted mouse reports after ESC [.
  WPF never sent the following C in 40 trials. AI release on takeover
  and explicit release both blocked continuation. In 250 attempts per
  mode and option response (NAWS and unknown-option refusal), no queued
  key entered a broken reply. The control runs delivered the key.
  These counts describe forced interleavings.

Both modes passed Core (118), Telnet (15), SSH transport (4), SSH
session (17 twice), rekey (13 twice), input and recording order,
simulated serial control (16), broadcast (29), transfer window (11)
and AI collaboration (12 five times). All 12 independent OpenSSH
configurations and the isolated OpenSSL signing failure passed.

The initial Core test left the injected SSH failure unobserved during
shutdown. The revised fixture verifies that the original error reaches
the drain or disposal. The R21 and R23 WPF history probes each timed out
once waiting for profile approval and passed on rerun. The cause of
those timeouts is unconfirmed. The product DLLs were unchanged for
all repeats.

The local evidence ZIP includes the R18 through R24 reproductions.
Run `Verify-Suites.ps1` in the extracted evidence folder to check the
captured results. The README describes replay. SHA-256 checks covered
430 distribution files and 432 evidence files. The 25 native build
inputs and library matched the manifest. The 790 Rust passes and three
ignored tests are from the R18 record.

Rust ownership of SSH rekey, channel lifecycle and shared SFTP channel
management remains incomplete. Sustained load, memory and clean Windows
acceptance are outstanding for R25. Physical COM tests remain deferred
to #45.

## ABI 24 R26 recording activation and session closure

The Windows x64 build retains the R25 native library. Managed sessions
remain the default. Set `TABTTY_RUST_SESSIONS=1` to test Rust sessions.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r26-verified-win-x64.zip` | `1D6DF2381A910D4797D73A935415000D8B6C4828EB35C18E435D0AFADD81F7E6` |
| `TabTty.dll` | `481C584BDE0B40E8B7058CD9D406A68734F688016647499266638AD49A8933D9` |
| `TabTty.Core.dll` | `EC0AC6190EAF3C8963238FAC6250B70B50E2F4C7563A0F33E65D7CF00C80C0D5` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `9244A3AB443DABD2084B81ED9EE41F84B7DC3588EE8F1CCF7D23B7C45D28BA89` |
| `artifacts/abi24-session-r26-tests.zip` | `15F4E44EC1BBA467042612A2E09F0536DFF17E8771721FF8D60C18B45333BD68` |

### R26 results

* Recording resume prepares the destination without truncating files
  or writing the terminal header. The ordered activation decision
  authorizes the writer to initialize the files. Receive EOF during
  filename expansion rejected overwrite and append with the original
  four Raw bytes intact. Live overwrite still started a new part.
  The permanent directional EOF contract checks the rejection type
  before peer CLOSE, retains reverse input and compares all three
  formats byte for byte when EOF wins during resume.
* During rekey, terminal CLOSE sealed the receive stream. The screen
  retained `SAFE` and excluded subsequent data and standard error.
  The peer-close wait reported injected partial CLOSE writes with and
  without prior EOF. SFTP refused a queued OPEN and new requests on
  existing channels after terminal close. Directional EOF alone left
  SFTP available.
* WPF handled BREAK and AYT socket failures before and during send.
  All 18 automatic write failures across both modes produced a lost
  connection warning and blocked automatic tab closure. Successful
  controls retained normal closure behavior.
* Manual release, explicit AI release and AI handoff sent no stale
  reports after tracking stopped, including when tracking resumed
  before the writer became available. Unchanged tracking delivered
  the corresponding release.

Run `Verify-Suites.ps1` from the extracted evidence directory. The
README lists the replay commands. The R25 checks fail against the
original observations and pass against the package above. The tests
use controlled timing and injected errors.

Both modes passed Core (118), Telnet (15), SSH transport (4), SSH
session (17 twice), rekey (13 twice), broadcast (29), transfer window
(11), AI collaboration (12 five times), input and recording order,
and simulated serial control (16). All 12 independent OpenSSH
configurations and the isolated signing failure tests passed.
The offline Rust run passed 790 tests with three ignored.

All 58 earlier R18 through R24 probes and 11 new R25 probes ran
against R26. SHA-256 checks covered 430 distribution files,
490 evidence files and 25 native build inputs.

Rust ownership of SSH rekey, channel lifecycle and shared SFTP channel
management remains incomplete. Sustained load, memory and clean Windows
acceptance remain outstanding. Physical COM checks are deferred to #45.

## ABI 24 R27 recording discard and channel admission

Managed sessions remain the default. Set `TABTTY_RUST_SESSIONS=1` to
select Rust sessions. Both use the R26 terminal library and ABI 24.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi24-session-r27-final-win-x64.zip` | `FA9EF2737D3D6D2480FB1DC5085AF1EEC294F18F0F80DF82265EEDA563B8A23B` |
| `TabTty.dll` | `E22DA3FA582D90E9524F3BAE837874E7FD6F67E106B9E522C16AABDC0CD37DB3` |
| `TabTty.Core.dll` | `879A0A41F9231DB95821C4AB4DA6F0B8CBC9599045404F6E42DC023F8BC8EA96` |
| `tabtty_terminal.dll` | `83D4449DC9E67DC6203722EE53753149A7AD82545545970FD65B2A2EA6A93191` |
| `ja/TabTty.resources.dll` | `9244A3AB443DABD2084B81ED9EE41F84B7DC3588EE8F1CCF7D23B7C45D28BA89` |
| `artifacts/abi24-session-r27-tests.zip` | `E2A030517814D657C4431B9256F26E811B6B83101857C33BBF3695D09E1057F7` |

### R27 results

* The scheduled writer checked for explicit discard before initializing
  each log file. The four bytes of `SAFE` survived close and discard while
  initialization was pending. Both live overwrite controls replaced the
  file. A read-only mapping prevented retry from truncating the first
  part. The failed retry stayed incomplete without a recovery notice.
  A successful retry announced part 2.
* Terminal CLOSE and local stop both prevented a reserved SSH send from
  committing. The remote close still received its reply. Transfer startup
  rejected confirmations for the active terminal peer ID and confirmations
  before OPEN commitment. The parser drained a complete MKDIR success
  received before SFTP CLOSE. The two channels retain separate lifetimes.
* A serial short write or uncertain completion of a key or mouse sequence
  blocked subsequent input. Confirmed zero-byte and full writes left input
  available. After a resize from 80 by 24 to 40 by 10, pending manual,
  broadcast and AI handoff releases used column 40 and row 10. Out-of-grid
  presses were skipped.
* Telnet BREAK, AYT and resize write faults produced a connection warning
  and prevented automatic closure. All 18 interrupted WPF mouse reports
  retained the warning. Six forced reply failures during a pending read
  retained the original send error. The R25 WPF replay also retained all
  18 original write errors.

The new serial and recording contracts failed against R26 and passed on
R27. The first WPF broadcast runs on both backends expected another mouse
release after a broken sequence. The updated tests require the stream to
stop there and verify that a confirmed zero-byte release still permits
the next key. These checks exposed a missing outcome for a second held
button when a partial release had already closed the session. The final
WPF build reports that release as unsent and sends no cleanup bytes.
The Core and native DLL hashes match the initial R27 package.

Both modes passed Core (118), Telnet (15), SSH transport (4), SSH
sessions (17 twice), rekey (13 twice), directional EOF, input and
recording order, simulated serial controls (16), broadcast (29),
transfer window (11) and AI collaboration (12 five times). All 12
independent OpenSSH configurations and both isolated signing failure
checks passed.

The first Rust-mode transfer-window run failed at the right-button
drop menu. It passed in isolation on the final build. The cause remains
unconfirmed. The R18 through R25 reviews contributed 69 probes, and
the R26 review contributed eight. The earlier probes used the first
R27 build. The repository WPF suites and R25 and R26 WPF fault probes
were repeated on the final build.

Run `Verify-Suites.ps1` in the extracted evidence directory to verify
the saved results. The README describes replay. SHA-256 checks covered
430 distribution files, 528 evidence files and 25 native inputs.
The unchanged library's Rust test record comes from R26 (790 passed,
three ignored).

Rust ownership of SSH rekey, channel lifecycle and shared SFTP channel
management remains incomplete. Sustained load, memory and clean Windows
acceptance are outstanding. Physical COM checks remain deferred to #45.

## ABI 25 R28 input, recording and SSH key exchange

The managed transport remains the default. Set `TABTTY_RUST_SESSIONS=1`
to select the Rust sessions. Use the matching ABI 25 terminal library.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi25-session-r28-verified-win-x64.zip` | `3B295F42F5D09E6892E7340781E70A943219841CEB6832C7A71A21A94024D86F` |
| `TabTty.dll` | `D957E101A0D9FCA812B17EA8097D53F90EA422A978B7619C2F141050C9B5F02E` |
| `TabTty.Core.dll` | `41106D09DF762CEED1F0B471C12102C4F8A1E502D4EF1862175C70A124CBFDB3` |
| `tabtty_terminal.dll` | `0C04C781541435F976E2C6E928E02EF6907DA86ABCCBD9D8304FD6524766C34E` |
| `ja/TabTty.resources.dll` | `9244A3AB443DABD2084B81ED9EE41F84B7DC3588EE8F1CCF7D23B7C45D28BA89` |
| `artifacts/abi25-session-r28-tests.zip` | `4C6918C8F1857BE445D391C9F98AA5194D2544EC1AB3B67DBE2C58A70C7E626A` |

### R28 implementation scope

* #298 finishes started broadcast mouse reports at a complete operation
  boundary. A zero-byte COM release leaves the session usable. AI can
  release that button explicitly again or on handoff. A failed first
  release does not skip other held buttons when no bytes were issued.
  Partial and uncertain reports are never retried. Serial reply errors
  survive the read cancellation and are visible at terminal close.
* Recording retry publishes recovery only after file initialization and
  only if the new part is still healthy. A blocked retry followed by
  4,097 Raw entries kept the macro on failure hold with two ordered
  failures and no recovery. The permanent recording contract failed
  against R27 and passed against R28.
* The new Rust session transitions own transport readiness, close
  admission, receive EOF, geometry revision and follow-remote echo.
  The adapter retains the operating system I/O tasks and releases.
* #303 uses a Rust exchange state machine to order KEXINIT, guessed
  packets, key agreement, proof verification and directional NEWKEYS.
  Rust enforces strict initial ordering and limits unexpected messages.
  The adapter supplies the offered algorithms, executes I/O and OpenSSL
  operations and asks the user to approve host keys. The two activation
  points follow [RFC 4253 section 7.3](https://www.rfc-editor.org/rfc/rfc4253#section-7.3).
  See also the [OpenSSH strict key exchange notes](https://www.openssh.com/txt/release-9.6).
* #307 dispatches approved data and CLOSE before releasing the writer.
  In 20 loopback trials with 96 DATA messages and CLOSE held over a
  changed-key decision, no queued input reached the peer after CLOSE.
* #308 rejects replies starting before the last request fragment was
  committed. A transfer timeout excludes host confirmation time. MKDIR
  completed with both 250 ms and 2,500 ms confirmation delays at a
  two-second remote deadline. Unsolicited VERSION and premature MKDIR
  responses closed the affected transfer channel.

### R28 validation

Both modes produced 236 PASS lines in 19 invocations each. These include
suite summaries and repeated coverage. Each mode passed Core (118),
Telnet contracts (15), SSH transport (4), SSH sessions (17), rekey (13),
broadcast (29), AI collaboration (12) and transfer window (11). The
first AI test expected a confirmed zero-byte release to be forgotten.
The updated check expects exactly one complete release on handoff and
still forbids replay after partial or uncertain writes.

The R25, R26 and R27 replays cover 11, eight and nine probes respectively.
The R27 SFTP probe now checks for CLOSE after an unsolicited reply.
The Rust tests passed 793 checks with three measurement tests ignored.
All 12 independent OpenSSH runs passed with eight NEWKEYS receipts each.
Run `Verify-Suites.ps1` inside the extracted evidence archive to check
the captured results. The README describes how to replay the probes.
SHA-256 checks covered 430 distribution files, 183 evidence files
and 25 native build inputs.

Authentication orchestration, signed public-key request construction,
connection-wide rekey scheduling, channel routing and lifetimes, and
shared SFTP channel management still have managed owners. Long-running
load, memory and clean Windows verification remain outstanding. Physical
COM and three-transport checks remain deferred to #45.

## ABI 26 R29 recording and session ordering

Use the matching ABI 26 terminal library for both transports. The managed
transport remains the default. Set `TABTTY_RUST_SESSIONS=1` for the Rust
session candidate. This build does not change the production default.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi26-session-r29-release-win-x64.zip` | `288F6C4401F12878883CD3BFED435939A0544163686DCAEDECDA0CA2176EE2C5` |
| `TabTty.dll` | `356B1423EA2AF76BD0492D5F9B3738DED0C04521BC46C125AE0DC815AAB10490` |
| `TabTty.Core.dll` | `CA3D02DCD9930707BB2D9B43CC798AFF2C1D26839FC03625BDB80427EBCAA25E` |
| `tabtty_terminal.dll` | `BFEF78D0C595DA85586A7D7CB36D86D6089610F14D2D6E237CFA56248D1B4FFA` |
| `ja/TabTty.resources.dll` | `CB510FC15A67AD1BA35A9C543D903E02FC3BBEE065788024E74B16C26819590A` |
| `artifacts/abi26-session-r29-tests.zip` | `19B307938858EFF658946DB00B38B7D5872CF942FD9453738C2F4637BA4C017D` |

### Recording and input

* #299 receives original pre-decoding bytes and the owning interval from
  Rust via `tc_record_raw`. The writer takes a separate immutable result
  before decoding or retrying display admission. An attempted duplicate
  start cannot cut off the active part. In each mode Raw-only and combined
  files retained `41 42` after a duplicate start. The split UTF-8 fixture
  saved `41 E3` and `82 FF` in separate parts. Disabling Raw produced no
  Raw files. When file setup paused before the Terminal preamble, the
  part remained inactive for recording. Only `5A` entered the new Raw file.
* Resume authorizes the file operation under the session gate. The writer
  validates cancellation and the receive direction immediately before
  initialization. Only successful initialization allows a new interval
  and recovery notice under a later grant. The R27 retry fixture now
  checks that receives during initialization bypass the recording queue.
  The permanent test holds the first actual write after activation to
  check that queue exhaustion still suspends macro execution. Shutdown
  on another thread also exercises EOF during preparation. Both append
  and overwrite rejected the racing resume, preserved the four saved
  bytes and completed close.
* The session state gate now assigns increasing ordinals on immediate
  and queued admission. Cancellation leaves a gap. A failed nonblocking
  attempt does not consume a number. The input writer has its own gate.
* #298 counts the bytes confirmed during AI handoff. Two bytes of a
  nine-byte release now report two. A terminal reply timeout on serial or
  Telnet retains its cause through read cancellation and EOF. An interim
  build also aborted SSH at this layer, losing the queued failure. The
  final build leaves SSH timeout handling with its ordered reply owner.

### SSH and transfer

* #304–#306 use Rust to select eligible methods, transition on validated
  authentication replies, and encode both the signing input and the
  complete signed public-key request. The proof covers the session ID and
  unsigned request fields per [RFC 4252 section 7](https://www.rfc-editor.org/rfc/rfc4252#section-7).
  The adapter still owns prompts, secret lifetimes and calls to OpenSSL.
* #307 uses a Rust rekey deadline decision, channel routing and one-shot
  close and release grants. Channel payloads are subject to window and
  time limits, independently of the exchange control budget. Both modes
  delivered all 128, 129 and 160 bytes in one-byte DATA messages.
* #308 uses the same admission and routing rules for a transfer channel.
  Each confirmed outgoing fragment refreshes that request's inactivity
  deadline. The 60-byte directory name completed with a two-second
  deadline and eight bytes of credit every 325 ms. Only commitment of
  the last fragment admits a response.

### Verification and limits

Run `Verify-Suites.ps1` from the extracted evidence ZIP to verify the
captured results. The README describes the R25–R28 replay procedures.
Both modes produced 236 PASS lines across 19 invocations each. These
counts include repeated coverage and suite summaries. Each mode passed
118 Core tests, 15 Telnet contracts, 17 SSH session checks, 13 rekey
checks, 29 broadcast checks, 12 AI checks and 11 transfer window checks.
Rust passed 798 tests with three opt-in measurements ignored.
All 12 independent OpenSSH configurations completed with eight NEWKEYS
receipts per run. SHA-256 checks covered 430 distribution files,
219 evidence files, 275 workspace files and 25 native inputs.

The managed adapters still orchestrate the authentication action loop,
host decisions, packet pump, deferred responses, channel tasks and SFTP
request correlation. Full ownership migration and removal of the old
transport remain outstanding. This package was not qualified for
production with long-duration load, memory or clean Windows testing.
Physical COM verification remains deferred to #45.

## ABI 27 R30 SSH and SFTP progression

Use the matching ABI 27 library. The managed transport remains the default.
Set `TABTTY_RUST_SESSIONS=1` before launching the process for the Rust transport.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi27-session-r30-verified-win-x64.zip` | `C60D248F56C1773045921C44DBE7D6846FFEDC72EAC6E02C1FF163AD1AFA8FD2` |
| `TabTty.dll` | `3DE6E6E08501094889F5B7CA939543A22807B1623E8379B9B21F069E7B545DF0` |
| `TabTty.Core.dll` | `3EBC7A47399F09BC37046EBEE581E420C876BC337876EEA3851A2F41E90A6FEF` |
| `tabtty_terminal.dll` | `529CB7669A6B5A948007106C8FF361251E0BB48BBCB92D2D6540041B87625DC3` |
| `ja/TabTty.resources.dll` | `CB510FC15A67AD1BA35A9C543D903E02FC3BBEE065788024E74B16C26819590A` |
| `artifacts/abi27-session-r30-tests.zip` | `AD7D705576BBAFD657D14E748E7B6C35FC38667BFD12AD3EAA05B2EA14091A69` |

### Protocol responsibility

* #304–#306. A session-scoped Rust authentication driver requests the service
  exchange, initial method discovery, password submission, key loading,
  candidate selection, unsigned probe, signing, challenge responses and
  final success. A factor change clears stage-local skips and candidate
  position. It preserves unavailable methods, password-change restrictions
  and the connection-wide password prompt number. No credential bytes
  are retained in the driver. The adapter supplies profile preferences,
  approved key algorithms, UI responses, OpenSSL signatures and packet I/O.
  The proof remains bound to the session and request per
  [RFC 4252 section 7](https://www.rfc-editor.org/rfc/rfc4252#section-7).
* #307. The Rust packet pump prioritizes rekey over an idle probe,
  accounts for unanswered probes separately from consecutive idle periods
  and limits deferred replies separately from data held for approval.
  A committed channel request keeps its reply slot when a caller stops
  waiting. Shell and transfer slots are independent, following the
  [channel request ordering rules](https://www.rfc-editor.org/rfc/rfc4254#section-5.4).
* #308. Rust reserves the transfer channel ID through actual release.
  The SFTP v3 driver matches replies against up to eight file operations
  and two control requests. It checks the first byte of a fragmented
  length prefix against the final send commitment, handles reordered
  replies, rejects duplicates and classifies version, extension, EOF
  and status results. The adapter copies accepted fragments into bounded
  storage, delivers results and refreshes the relevant inactivity timer.
  The packet format follows the
  [SFTP version 3 draft](https://datatracker.ietf.org/doc/html/draft-ietf-secsh-filexfer-02).

### Validation

Verify-Suites.ps1 checks both sets of 19 suite invocations, including
236 PASS lines per mode with repeated tests and summaries. Each includes
118 Core tests, 17 SSH session checks, 13 rekey scenarios, 11 transfer
window checks, 29 broadcast checks and 12 AI checks. R25–R28 reviews
were replayed against this build. The Rust suite passed 806 tests with
three opt-in measurements skipped. The independent OpenSSH matrix
completed 12 configurations with eight NEWKEYS receipts each. In a
separate isolated build, a real Ed25519 signing error ended authentication
in both modes. No signing fault was injected into the distribution.
The R27 held-CLOSE probe saw zero input bytes after CLOSE in 20 runs.
Each R28 rekey run delivered all 128, 129 or 160 one-byte payloads.
The 60-byte MKDIR name completed in both modes with two seconds of
allowed inactivity despite taking over three seconds in total.
Verify-Identity.ps1 checks 279 workspace files, 430 distribution files
and 27 native build inputs. The evidence archive contains 220 files.

### Scope

C# still schedules reads, tasks, timers and trust prompts, coordinates
the publication of approved key generations, builds SFTP operation
fields and decodes file attributes and names. No changes to the vault,
key storage, OpenSSL policy or library dependencies were required.
The managed fallback is retained. Long-duration, memory and clean
Windows acceptance for #309 remain pending. Physical COM stays in #45.

## ABI 28 R31 recording and shared SSH writer

The Windows package uses ABI 28 for both modes. Set
`TABTTY_RUST_SESSIONS=1` to select the Rust transport. The managed
transport remains the default.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi28-session-r31-final-win-x64.zip` | `4E53BD552EB26D74C4014AAFFA682DE4B34F84535C46EB0E54C37F28FAEDB631` |
| `TabTty.dll` | `4837981B113F5DFF1818E32C6BE576547FF8A976B938BE63E435002EDF0DCD3F` |
| `TabTty.Core.dll` | `BA47330C9F58BF08A3D173025BA7EE7639C4D6BE4694B3293B0785AD4CBB5735` |
| `tabtty_terminal.dll` | `882269249D35B0352FD65F9AE4CCD4FFAB13365F24E5885152800BF2D1A285B4` |
| `ja/TabTty.resources.dll` | `CB510FC15A67AD1BA35A9C543D903E02FC3BBEE065788024E74B16C26819590A` |
| `artifacts/abi28-session-r31-tests.zip` | `CE42D749A10FF080B306D0F7916C05964A27A16E34C0A5562C888B7DFD5F503F` |

### Reproduced boundaries

* #299. Receive EOF during the second part's preparation rejects the
  pending activation before any overwrite. The previous saved part
  remains visible and all three files retain their original contents.
  The reader can complete without waiting for the held writer. Both
  reverse input and transfer eligibility stay available. The four-slot
  file preparation budget includes deferred truncation and the UTF-16LE
  terminal preamble. One held initializer and three other preparations
  occupy all four slots. Another preparation waits for release.
  The single Raw delivery API also reports its owning interval.
* #298. When the target disconnects between X and Z during paced paste,
  the first byte remains confirmed and the remainder is unsent. A failed
  closing marker remains a separate result. The WPF probe checks both
  framing modes and both transports over three runs, with twelve
  disconnect cases and twelve stop controls.
* #307. Rust constructs the terminal channel's window-change notification,
  including the peer ID, no-reply flag, cell dimensions and zero pixel
  dimensions. This follows [RFC 4254 section 6.7](https://www.rfc-editor.org/rfc/rfc4254#section-6.7).
  The SSH packet writer selects between two FIFO queues at packet boundaries.
  When both queues remain ready, a waiting SFTP payload gets one turn
  after eight terminal or control packets. This bound is an implementation
  choice. No committed packet is preempted. The shared-writer probe
  observed the key, resize notification and then the 32,056-byte transfer
  packet in both modes.
* #308. For a fragmented reply header, only a single eligible request
  committed before the first byte can claim progress. With multiple
  candidates the parser waits for the ID and leaves unrelated deadlines
  unchanged. The 21-byte MKDIR response delivered one byte every 325 ms
  completed in both modes with a two-second inactivity budget.

### Verification

Run Verify-Suites.ps1 from the extracted evidence directory. Each mode
produced 236 PASS lines across 19 invocations including repeated coverage
and suite summaries. The checks include Core (118), SSH sessions (17),
rekey (13), Telnet (15), broadcast (29), transfer windows (11) and AI (12).
The R25–R28 and R30 regression fixtures are included. The README describes
the changes to the old fixtures. Rust passed 809 tests with three optional
measurements skipped. The isolated Ed25519 signing failure ended authentication
in both modes. All twelve independent OpenSSH configurations completed
with eight NEWKEYS receipts per run.

Verify-Identity.ps1 verifies 279 workspace files, 430 Windows distribution
files and 27 Rust build inputs. The evidence ZIP contains 239 files.
An interim Core run in both modes found a sharing violation on a
rejected resume. The final build waits for the opened files to close
before returning the rejection. One independent OpenSSH trial on the
interim build was cancelled during an SFTP read. The cause was not
isolated. The full matrix was rerun on the final build.

Long-duration load, memory and clean Windows checks for #309 remain
pending. Physical COM validation remains deferred to #45.

## ABI 28 R32 recording admission and concurrent transfer replies

Use the matching Windows x64 package for both paths. Managed transport
remains the default. Set `TABTTY_RUST_SESSIONS=1` to exercise the candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi28-session-r32-final-win-x64.zip` | `853C41D56DF5E64C3EED4EB7C053B7780601BB12956222FBD89A5FD2780B060F` |
| `TabTty.dll` | `7942516EEE9925DEDD77F27597485A971ED2733CFE376599B8F4F083B306BF25` |
| `TabTty.Core.dll` | `038A6544AB1D419A62AA500559122AA906639F007EC5AF096AF711EC5247A311` |
| `tabtty_terminal.dll` | `0D5540F281610F3EF11D6823E6F5AFEF06F263346D76E25FF61CA09EE3E570D9` |
| `ja/TabTty.resources.dll` | `6156B5D072793623E258DF2B695FEBC8A6B1C7C0EA7B92694509045DCFEEDD79` |
| `artifacts/abi28-session-r32-tests.zip` | `3E5054891EBACA398EBDC3B3B5A8D2C77C961BE97FEC7B82D2584A19F3DC1876` |

### Regression checks

* #299. After all four processing slots were taken, receive EOF owned
  the session event before the initializer resumed. The pending overwrite
  was rejected. Part 1 stayed Saved. Raw (5 bytes), Text (22 bytes) and
  Terminal (10 bytes) were identical to their original contents. Reverse
  input and transfer availability were preserved. The WPF check covered
  the receive-only explanation in English and Japanese on both paths.
* The implementation applies the existing 30-second preparation budget
  to resumed file initialization too. A simulated 31-second stall before
  the terminal preamble expired in both modes. The caller had already
  received the timeout when the initializer resumed. Its stop token was
  cancelled. An issued operation retains its file slot until cleanup.
* #298. The ordinary broadcast probe covered 18 stops at complete input
  boundaries and six subsequent zero-byte completions. All reported the
  confirmed prefix and unsent remainder. Six lost completions remained
  uncertain. Six uninterrupted transfers succeeded.
* #308. With READ and LSTAT pending, a five-byte header containing the
  DATA type selected only READ for inactivity progress. Both the five-
  and nine-byte cases completed with a two-second wait and an elapsed
  time above two seconds. Ambiguous prefixes refresh neither deadline.
  A matched MKDIR success survived an injected local send completion
  failure. The test measures behavior under a controlled fault.

### Verification

Each path produced 236 PASS lines in 19 suite invocations, including
overlapping checks and summaries. Core (118), SSH sessions (17), rekey
(13), Telnet (15), broadcast (29), transfer windows (11) and AI (12)
passed. The evidence includes R25–R28, R30 and R31 replays, 810 passing
Rust tests with three optional measurements skipped, isolated signing
failure checks and 12 independent OpenSSH configurations.

The R25 replay checker originally matched the base exception by name.
It now requires RecordingReceiveEndedException for rejected resumes at EOF,
keeps the saved byte checks and also asserts input and transfer availability.

Verify-Identity.ps1 checks 279 workspace files, 430 distribution files
and 27 Rust build inputs. Verify-Suites.ps1 checks the archived results.
The evidence ZIP contains 270 files. Production cutover, sustained
workloads, memory and clean Windows validation remain pending for #309.
Physical COM testing is deferred to #45.

## ABI 28 R33 recording rollback and SFTP reply delivery

Run the same Windows x64 build in both modes. Managed transport is the
default. Set `TABTTY_RUST_SESSIONS=1` for the Rust session path.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi28-session-r33-final-win-x64.zip` | `F23CF2F08F9EE5E04023900F53E3548EF1505C79F69A8DEFCEEB8A70E74C4A0E` |
| `TabTty.dll` | `B276172F5ECDF9FB6F8B00CD08906F817E82E045BB0C47C1E119D62DEDCD1DCC` |
| `TabTty.Core.dll` | `832EE2A20745D37605C675E714C2DC98ECF9629C647D97D7EB90DC1358381E7E` |
| `tabtty_terminal.dll` | `19F54160B7A1E649DCE2F19C94CEF55719FE694A576F2E1AD819135F0BEE8E3D` |
| `ja/TabTty.resources.dll` | `6156B5D072793623E258DF2B695FEBC8A6B1C7C0EA7B92694509045DCFEEDD79` |
| `artifacts/abi28-session-r33-tests.zip` | `EBF2DB120F1FD0AC9FC5DC09C6E9CF7191CAC59BEAD4D73DAC24E44941415BC4` |

### Regression checks

* #299. The writer preserves existing contents during an overwrite resume
  and performs file work outside the terminal event gate. The ordered
  activation commits the interval. Rejection restores the previous bytes
  before returning the saved status. Temporary copies use the log directory
  and may require as much free space as the selected logs. This needs read
  access to existing files and covers orderly cancellation, EOF and close.
  It offers no crash recovery guarantee.
* Across both modes, all ten rejected resumes preserved the four Raw
  bytes, four Text bytes and ten Terminal bytes. During the 500 ms delay,
  snapshots, resize and ordinary receive completed. An EOF observer
  still waits for final file cleanup. After 5.15 seconds with file close
  held, the visible part was saved, release was pending and explicit
  discard was available. All four preparation slots returned on release.
  The recording order suite now covers ownership of a rejected writer.
  Status and part notices share the first recorded failure and its typed
  localization identifiers.
* #308. With concurrent READDIR and READ, both the four-byte length and
  five-byte typed prefix identified the eligible request for a 57,789-byte
  reply. All four trials returned 1,000 entries and the file payload.
  After a local send completion fault, accepted input drained before the
  request was retired. Queued MKDIR success and OPEN permission denial
  survived, including the peer-close cases.
* #298. Six trials per condition covered BREAK, disconnect, one-byte short
  completion, zero completion, lost confirmation before and after receipt,
  and full success. The confirmed prefix was 1,025 bytes for the short
  completion and 1,024 bytes for the other interrupted cases. Only the
  two lost-confirmation cases reported uncertain delivery. WPF displayed
  the short COM write error in both English and Japanese.

### Evidence

Each transport ran 19 suites with 236 PASS lines including repeated
checks and suite summaries. The native suite passed 811 tests with
three optional measurements skipped. The independent OpenSSH matrix
passed all 12 configurations. Both isolated signing failure tests passed.
The evidence includes replays of R25–R28 and R30–R32, and manifests
covering 280 source and build files, 430 distribution files and
27 Rust inputs. Use Verify-Identity.ps1 to match the checkout and the
distribution. Verify-Suites.ps1 checks the archived results.

The evidence ZIP contains 310 files. Production cutover, sustained
workloads, memory and clean Windows validation remain pending for #309.
Physical COM testing is deferred to #45.

## ABI 28 R34 recording ownership and SFTP deadlines

Use the Windows x64 build below for both paths. Managed transport remains
the default. Set `TABTTY_RUST_SESSIONS=1` to exercise the candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi28-session-r34-verified-win-x64.zip` | `6255D13CC2BA9BE4F2ED81B7C54C7C36C3E097B7165F31CFDCD041C1037646CF` |
| `TabTty.dll` | `DBE962ACA539EB88FB4136E71D7EE475C462EC6EB2861A65DA0C64DD8EF50746` |
| `TabTty.Core.dll` | `E9A20529DC7484E97175575E55CDD05F6BEFB66058B29EE3F80F6B5D905C002F` |
| `tabtty_terminal.dll` | `D251C6D297B3B72400DBCE44C6E9967DAC2D6E0B58A510D1B715F877697C11A7` |
| `ja/TabTty.resources.dll` | `1C3DF469287950654DD86B69BB489D0EAC774FD3CE5C6E3AEF6C8E298288D99F` |
| `artifacts/abi28-session-r34-verified-tests.zip` | `73D187EAF9DDEECAF49E221ECE73B4CC7BC61A208BCBD66BFA44670CB886DFF3` |

### Regression checks

* #299. A preparation observer can leave after activation without finishing
  the committed writer. Delaying disposal of the first temporary copy
  and cancelling the wait either before input or after input followed by
  disconnect preserved NEXT in Raw, Text and UTF-16LE Terminal in all six
  runs including controls. The overwrite backup still needs read access and
  temporary space in the log directory. This tests orderly shutdown only.
* Release tracking now starts before file open and follows the file group
  until its actual release. When receive EOF or close protection preceded
  handoff, part 1 remained saved. After 5.15 seconds with the rejected
  group's file close held, explicit discard was available in both modes.
  The preparation slot stayed charged until release. The permanent recording
  order tests cover both open and initialization delays.
* #298. The nine input cases ran three times per mode. An incomplete
  doubled IAC retained one confirmed input byte and uncertain delivery
  of the rest. A two-byte short COM paste reported two confirmed bytes
  and a known unsent suffix. The tests also checked both locales after
  mouse tracking changed while submission was pending.
* #308. Both parsers use the range represented by the available length
  bytes and eligible reply shapes. A 13-byte DATA frame and an 87,789-byte
  NAME frame refreshed the appropriate concurrent request with four and
  two prefix bytes respectively. While the channel delivered accepted
  bytes to its parser, the remote timers preserved their remaining
  budgets. Only matching progress restarted a request timer. Holding local
  parsing for 2.4 seconds under a two-second remote deadline preserved
  successful MKDIR and permission-denied exclusive OPEN.
* The managed authentication fallback no longer offers an unreachable
  native dispatch. Named authentication events cover the service response,
  method-specific replies, success and failure. The native ABI is unchanged.

### Evidence

Each transport ran 19 suites with 236 PASS lines including repeated
checks and suite summaries. The native suite passed 812 tests with
three optional measurements skipped. The independent OpenSSH matrix
passed all 12 configurations. Both isolated signing failure tests passed.
The evidence includes replays of R25–R28 and R30–R33, and manifests
covering 280 source and build files, 430 distribution files and
27 Rust inputs. Use Verify-Identity.ps1 to match the checkout and the
distribution. Verify-Suites.ps1 checks the archived results.

The first managed transfer-window run failed the check for restoring
the previous listing after a cancelled navigation while other tests ran.
Two isolated runs of the same build passed all 11 checks. The cause is
unconfirmed. The original failure is in results/first-attempt-0-transfer-window-close.log.
The suite totals use the first isolated rerun. The second is in
results/isolated-repeat/.

The evidence ZIP contains 356 files. Production cutover, sustained
workloads, memory and clean Windows validation remain pending for #309.
Physical COM testing is deferred to #45.

## ABI 29 R35 recording cleanup and transport progress

Use the Windows x64 package as a unit. The ABI changes from 28 to 29
because `tc_sftp_begin` now accepts the requested READ byte count.
The managed path remains the default. Set `TABTTY_RUST_SESSIONS=1` to
exercise the candidate. Both paths require the matching native library.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi29-session-r35-win-x64.zip` | `1C9CD68978590EB564E3BBE9115B29212861C6DDE2DAD80FABDF91CAA38DF7DD` |
| `TabTty.dll` | `1BB24CEFBA2A129AD44722DAA8C23E40F94DF2C484412B64789A9EADE39F730C` |
| `TabTty.Core.dll` | `5CAE2F32C67464D0A0B8C3DFD41DB596D2519F478F2C1B6B21B464CC46107465` |
| `tabtty_terminal.dll` | `419B96AFC6D3A44F020CE11237F62A497C1613E22CA34A7A1652C28C0E331818` |
| `ja/TabTty.resources.dll` | `1C3DF469287950654DD86B69BB489D0EAC774FD3CE5C6E3AEF6C8E298288D99F` |
| `artifacts/abi29-session-r35-tests.zip` | `56B7DBE61BA5780D69FD489E4DAAB579CC916DC52B0861A7F9CA4FF2D8C5C923` |

### R34 replay results

* #298. With a saved Telnet profile, the receiver held 131,072 filler
  bytes while a broadcast send waited for TCP readiness. Stopping the
  send left no bytes of A or the UTF-8 character on the wire. The next
  key K arrived over the same connection in all six held trials.
  The Core probe reported NotIssued and zero confirmed bytes. This
  result depends on the synchronous native send returning WouldBlock.
  An outstanding operation with an unknown completion stays uncertain.
* Across 48 paced paste scenarios, losing a recipient stopped broadcast
  and preserved the known prefix, including when the source was also
  that recipient. Stop Paste alone kept broadcast active. Trials covered
  both bracket settings and both paths.
* #299. Explicit discard during a stalled directory scan prevented a
  second scan and all three new file opens, with or without caller
  cancellation. Previously saved content stayed intact. A failed file
  close after a rejected resume produced one notice for the candidate.
  Part 1 remained saved. A committed part with a close failure became
  incomplete. The permanent recording-order checks also cover a held
  close before and after file handoff.
* #308. During concurrent READ and LSTAT, a four-byte length prefix
  identified DATA bodies of 10–12 or 14–16 bytes. A 13-byte body can
  still represent attributes. Under concurrent READ and READDIR, an
  8,489-byte reply excluded a four-byte read and its bounded status
  reply. Both prefix lengths (four and five bytes) passed in both
  modes with a two-second deadline and roughly 1.16 seconds between
  fragments. All 28 SFTP cases completed on an open connection.

### Evidence

Each path ran 19 suites with 236 PASS lines including repeated checks
and suite summaries. The Rust suite passed 814 tests and skipped three
optional measurements. All 12 independent OpenSSH configurations and
both isolated signing failure cases passed. The recording, transport and
transfer probes exercise controlled timing. They do not measure the
frequency of these races in deployment.

The evidence ZIP contains 181 files including results from R32,
R33 and R34 replays. Run Verify-Suites.ps1 to check those logs and
Verify-Identity.ps1 to compare 280 workspace files, 27 native
build inputs and 430 distribution files. Both initial WPF transfer
tests timed out waiting for a local listing. Peer teardown also hit
an access restriction in the default temporary directory. The cause of
the timeout is unconfirmed. Both paths passed all 11 transfer checks
with a dedicated writable temporary directory and the same binaries.
Initial WPF profile logs are under results/default-temp.

Production cutover, sustained loads, memory checks and clean Windows
validation remain pending for #309. Physical COM testing is deferred
to #45.

## ABI 29 R36 cancellation, recording recovery and SFTP progress

The Windows x64 binaries keep ABI 29. Use the package as a unit. The
managed transport remains the default and `TABTTY_RUST_SESSIONS=1`
selects the Rust candidate.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi29-session-r36-win-x64.zip` | `BB77084991BE593F76476FB938C14E39628FD9729AC2AB2778CC80D9516E4EB3` |
| `TabTty.dll` | `869834A6A981D0DB6B76F790666EDE2806862D60B86997FBC066DD7857C8BF4F` |
| `TabTty.Core.dll` | `FE8B49CA5BA485A518EB64E3C693F6ABB3DFFFDCF55D89DC29EBBF1EEA0EE70A` |
| `tabtty_terminal.dll` | `91553474DF5BA5644E2D46725D00CE39747B1673DA0747E22DCA6FF954995C0B` |
| `ja/TabTty.resources.dll` | `1C3DF469287950654DD86B69BB489D0EAC774FD3CE5C6E3AEF6C8E298288D99F` |
| `artifacts/abi29-session-r36-tests.zip` | `4F5916685CD9A69C33C7727CFA1AB2744143199B0BD3D7B06B296D96E2FA7597` |

### R35 regression checks

* **#298**. A local TCP peer stopped reading while the Rust client
  waited for write readiness. After cancellation, the peer received
  only the filler and the next manual K in all 15 trials across
  ordinary broadcast, single paste, broadcast paste, AI input and
  AI paste. The AI results confirmed zero bytes. Six more stopped
  paste trials covered ASCII and UTF-8. Successful controls received
  the complete input. Resetting the connection with no accepted
  payload reported Not sent in all six broadcast and paste trials.
  This does not prove that a previously accepted prefix is safe to
  retry. The sender still checks framing and character boundaries.
* **#299**. The first part failed to flush. Cancelling part 2 and
  rejecting part 3 kept part 1 incomplete in all 16 trials. A successful
  third start reported recovery from part 1 in all 16 controls, including
  a failed close of part 2. The 11-second file hold reported a separate
  close timeout in all six rejected starts. The two committed starts
  became incomplete. The recording-order suite also advances a test
  clock during cleanup and checks that a later exception cannot replace
  or duplicate the timeout.
* **#308**. With READ and LSTAT or a directory refresh pending, a
  nine-byte ATTRS body was identified from the four-byte length alone.
  The four-byte and five-byte prefixes passed in both modes, three times
  each for each operation. The wait was two seconds and fragments
  arrived about 1.16 seconds apart. All four invalid empty DATA and
  NAME controls failed as expected. The Rust unit test covers both
  READ and READDIR as competing candidates.

### Validation evidence

The evidence archive has 209 files. Run `Verify-Suites.ps1` on the
extracted logs and `Verify-Identity.ps1` with the checkout and distribution
roots. Identity checks cover 280 workspace files, 430 distribution files
and 27 Rust build inputs. Both paths passed 19 suites each, with 236 PASS
lines per path including duplicate checks and suite summaries. The replay
set covers 25 R32–R34 programs and nine R35 programs. Rust tests reported
815 passes and three optional measurements ignored. The independent
OpenSSH matrix passed all 12 configurations. Both signing failure controls
passed.

Production cutover, sustained load, memory and clean Windows verification
remain pending under #309. Physical COM verification is deferred to #45.

## ABI 29 R37 default Rust sessions and input revocation

This Windows x64 candidate selects Rust when `TABTTY_RUST_SESSIONS`
is absent. Only the explicit value `0` selects the managed comparison
path. The same terminal DLL serves both paths. The change does not alter
ABI 29. The comparison path remains available until the #309 deployment
and workload acceptance gates are met.

| File | SHA-256 |
| --- | --- |
| `artifacts/abi29-session-r37-win-x64.zip` | `DB6108B92A439E61D387D9F118C1AE1A606385EE112EC09FFA7E205B8A24A26A` |
| `TabTty.dll` | `16D42B127E0CB6ADA72C072DA4E32E89AA6D398627E658F7584567FFB3B391DC` |
| `TabTty.Core.dll` | `D3F2C1CAA9B2D2BD7C07D547559A85A2F82DECC85EAB234913D06237913C59C0` |
| `tabtty_terminal.dll` | `91553474DF5BA5644E2D46725D00CE39747B1673DA0747E22DCA6FF954995C0B` |
| `ja/TabTty.resources.dll` | `39BF4AEF71149BC3A551609DE1DF49DC5CCFA8A9EE8EBABCB8FC7A62A19AC658` |
| `artifacts/abi29-session-r37-tests.zip` | `E4279BC6BB7FDB9FA4D7194B25D19C068A68D5899AD17ED551B8480FAC31F6D2` |

### R36 review checks

* **#298**. After native TCP reported WouldBlock, the test revoked
  control and held back linked cancellation callbacks. No peer bytes
  were available before releasing those callbacks in 12 trials across
  text, Tab, plain paste and bracketed paste. Only the subsequent
  manual K reached the peer after the filler. All 12 ordinary revocations
  returned `not_sent` and all 12 live controls returned `submitted`.
  If a scalar or a control sequence has already started, the existing
  boundary rule still allows its completion. A submitted opening marker
  counts as a write even if the body contributes no confirmed bytes.
* **#299**. Cancelling during either Text or Terminal acquisition held
  Raw close for 11.3 seconds. All four runs retained the outstanding
  file, reported the close timeout once and ignored a late exception
  for notification purposes. Both English and Japanese UI resources
  distinguish close and write timeouts. The recording-order suite
  includes a deterministic clock check during partial acquisition.

### Candidate validation

The 240 evidence files include the four R36 review programs,
34 previous programs, both sets of 19 suites (236 PASS lines per path,
including repeated checks and suite summaries), 815 passing Rust tests
and three ignored measurements, 12 independent OpenSSH configurations
and both signing-failure controls. The suite logs with prefix `1-` ran
with the variable unset. The `0-` logs used the managed comparison path.
Identity checks cover 280 workspace files, 430 distribution files
and 27 Rust build inputs.

The background memory fixture previously compared all three files
against the same ASCII bytes. It now checks the Terminal preamble and
UTF-16LE bytes independently. On this host the one- and six-receiver
runs retained the final line and 5,000 rows per receiver and verified
all three files per tab after EOF. Peak private memory was 125,444,096
and 331,538,432 bytes respectively.

Both 20-session SSH runs used two windows, 1 MiB/s aggregate traffic
and concurrent SFTP against the packaged product DLLs. The first equal
run stopped after 238 operations when the WPF menu failed to open. The
failure report remains under `Workload/initial-equal`. Independent
foreground input and mouse capture were unavailable when the other
runs started. The existing workload omitted the 200 menu operations
and returned exit code 1. Its 600-interaction gate remains **unmet**.
The table only describes the operations measured in the two full
30-minute reports. The local figures exclude menus and cannot be
used to claim the local-response acceptance target.

| Distribution | Operations | Observed local p95 | Stop p95 | Peak private memory | SFTP round trips | Raw matches |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Equal | 400 | 67.14 ms | 6.73 ms | 1,694,560,256 bytes | 538 | 20/20 |
| One busy session | 400 | 27.03 ms | 17.99 ms | 217,776,128 bytes | 541 | 20/20 |

Neither full run reported a disconnect. Each produced 20 Text and 20
Terminal files, and the fixture confirmed a rekey while holding an
SFTP response. Rerun both distributions on an interactive desktop
before removing the managed comparison path.

The restricted library search on this host loaded the packaged OpenSSL,
native helper and terminal DLLs and verified the terminal ABI. This
does not replace the clean Windows guest acceptance check. SSH and
Telnet mixed profiles and the SFTP window were exercised. Physical COM
and the live three-transport check remain deferred to #45. Removing
the old comparison path and repeating acceptance after removal remain
outstanding.

## ABI 29 R38 recording shutdown and workload checks

R38b is the Windows x64 candidate for this run. Rust remains the default.
The comparison mode remains available pending the clean Windows check and
the final acceptance run after removal of the managed paths.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi29-session-r38b-win-x64.zip` | `7B1BEA1386194CE9EAA312BD480144ACF871AA5C454E0CBE150B42376E79C648` |
| `TabTty.dll` | `A06C9B5A7DF8966D9D9621BA23F2520BC4760B0F220228D7264B331B35D65371` |
| `TabTty.Core.dll` | `DA6880135FD001093D8156C80993E8268DC201838FAE2D9E3B696E9614815CF5` |
| `tabtty_terminal.dll` | `91553474DF5BA5644E2D46725D00CE39747B1673DA0747E22DCA6FF954995C0B` |
| `ja/TabTty.resources.dll` | `6FEC16110AE7D82776D0141226F1BF9DF9A128D5B67C936CDCB9A96BA297402A` |
| `artifacts/abi29-session-r38-tests.zip` | `B577843EF40CE19D8C72CE687429B85649C251442880005B8C14D0242103676A` |

### Recording shutdown

A pending recording start observes explicit close protection from the
lifecycle even when only a subset of its handles has been acquired.
The preparation worker keeps ownership until the actual close. Its observer
cannot keep previous recording parts alive through the new writer.
With ordinary cancellation, the ten-second deadline still reports a close
failure once. With explicit protection before or during the wait, a slow
successful close produces no failure. A deterministic clock exercises both
paths. The WPF tab stays subscribed through disposal and drains the last
notices on completion. The real-time probes observed one timeout report
before release and still one after release in each mode. Write, flush and
close timeout notices carry failure kinds. The UI retains a fallback for
callers that provide only diagnostic text.

### Verification

The evidence archive contains 256 files. Verify-Identity.ps1 compares
283 workspace files, 27 native inputs and all 430 distribution files.
Verify-Suites.ps1 checks 19 suite invocations per mode, including 236 PASS
lines per mode with overlapping cases and completion markers. It also
checks the R32 through R37 probes, the 815 native tests (three measurement
cases ignored), 12 independent OpenSSH configurations and the two
signature failure controls. The package load check and the one- and
six-tab memory probes ran on the development host.

### Workload measurement

The fixture validates input submission after measuring local acceptance.
Before closing the logs it freezes the producer counts and drains each Raw
stream. The verifier checks each cycle and exact length, including the last
fragment. A separate unrecorded burst offers 1 MiB/s per channel. Disconnect
latency covers dispatcher submission through local acceptance in that phase.
It excludes subsequent transport and file release. Tab selections now carry
UTC submission and dispatcher entry times, foreground availability and GC
pause deltas. No network addresses or account names are needed for correlation.

R37 sample 96 had a 4023.90 ms total with 3892.02 ms of dispatcher wait.
A Windows remote desktop disconnect and reconnect occurred near the
estimated sample time. The R37 trace lacks absolute sample timestamps,
so neither causality nor the contribution of any specific component
can be determined from that run.

Both 30-minute runs used the default Rust mode and a remote desktop.
Each scheduled 200 tab selections, 200 menu operations and 200 inputs.
The local session manager recorded no disconnect or reconnect events
during either measurement interval. This is consistent with the remote
desktop hypothesis but does not isolate its effect.

| Measure | Equal | One busy |
| --- | ---: | ---: |
| Terminal payload bytes/s | 1,048,621 | 1,048,580 |
| Local latency p95 / max (ms) | 58.38 / 224.17 | 24.10 / 100.58 |
| Tab selection max (ms) | 84.18 | 100.58 |
| Tab selections above 100 ms | 0 | 1 |
| Dispatcher wait max on selection (ms) | 6.26 | 40.24 |
| Stop p95 (ms) | 6.47 | 12.24 |
| Disconnect acceptance p95 (ms) | 1.73 | 5.33 |
| Peak private bytes | 1,615,192,064 | 224,878,592 |
| Verified Raw files | 20 | 20 |
| Completed SFTP round trips | 543 | 542 |
| Unexpected disconnects during measurement | 0 | 0 |

Both runs passed the p95 targets. The server logs include socket resets
and aborts with the intentional disconnect phase. The fixture did not
timestamp these messages individually. The JSON reports include declined
AI reads due to busy or changing and evicted ranges. The disconnect
burst was separate from the paced paste stop samples. These tests do
not establish the stop percentile for the same additional burst.
The earlier R37 spike did not recur. The new measurements are not a
controlled comparison between console and remote desktop.

The development host does not establish clean Windows deployment.
Physical COM testing remains deferred to #45.

## ABI 29 R39 recording diagnostics and SSH overload

Rust remains the Windows default. The managed comparison path stays
available with `TABTTY_RUST_SESSIONS=0` until the deployment checks
required by #309 pass.

### Recording diagnostics

Core classifies older recording diagnostics before the UI selects a
resource. Typed and legacy write, flush and close timeouts share the
same translation table. A pending recording operation and a previous
part still releasing files have separate English and Japanese messages.
The WPF regression checks cover both paths. The R38 diagnostic probes
also check Raw recording receipts across interval boundaries.

### Workload method

Each run starts 20 recorded SSH tabs in two windows. It rotates 600
operations over 30 minutes with concurrent SFTP uploads and downloads,
paced broadcast pastes and AI history queries. The local input boundary
excludes remote completion but rejects failed submissions. The workload
checks a rekey while the server holds a transfer acknowledgement.

At the baseline boundary the producer stops and publishes per-channel
byte counts. The test waits for an exact match on every Raw log. The
same terminals then continue the byte cycle from their individual offsets
with recording still active. Each producer offers an additional 1 MiB/s.
The extra phase uses independent producer and receiver counters. Before sampling, every channel must have produced and recorded at least
64 KiB of new data.

The fixture holds the reply to a 32 KiB SFTP WRITE on the shared
connection. Each Stop sample follows a peer receipt of the first byte
of a paced broadcast paste. Each Disconnect sample follows confirmed
progress of a paced paste on the target tab. The shared SFTP connection
closes last. Both timers start off the UI thread and include dispatcher
delay through local acceptance. File close and transport release are
outside this latency. All 20 samples of each operation require an active
recording, an open transfer channel and an outstanding WRITE. This
exercises a stalled transfer rather than measuring transfer throughput
during the burst.

The verifier checks every final Raw byte against the fixture cycle.
After the exact baseline, intentional disconnects can leave additional
bytes in transit. The overload counters establish readiness at sampling time.
Separate negative controls reject zero producer and zero receiver
progress in each distribution. The SFTP quota records a high-water
mark on successful reservations and reports its balance after shutdown.

| Measure | Equal | One busy |
| --- | ---: | ---: |
| Baseline terminal bytes/s | 1,048,633 | 1,048,580 |
| Completed interactions | 600 | 600 |
| Local p95 / max (ms) | 51.80 / 439.58 | 23.47 / 122.74 |
| Baseline Stop p95 (ms) | 3.86 | 12.79 |
| Overload Stop p95 / max (ms) | 8.08 / 9.41 | 11.13 / 12.80 |
| Overload Disconnect p95 / max (ms) | 6.69 / 9.08 | 11.46 / 11.55 |
| Peak private bytes during baseline | 1,288,544,256 | 218,435,584 |
| SFTP reserved bytes before / peak / after | 0 / 2,162,688 / 0 | 0 / 2,162,688 / 0 |
| Completed SFTP round trips | 544 | 542 |
| Additional Raw bytes recorded | 82,775,435 | 70,549,587 |
| Verified Raw streams | 20 | 20 |
| Unexpected disconnects | 0 | 0 |

Both distributions met the p95 gates. Each had one tab selection
over 100 ms. Equal-load sample 219 took 439.58 ms, including 0.07 ms
waiting for dispatcher entry and about 436 ms between layout and
confirmation of the current viewport. The cause remains unresolved.
Neither measurement interval contained a Windows session disconnect
or reconnect event. The reports retain declined AI history reads
for busy, changed and evicted ranges.

### Release checks and remaining gates

Both modes passed 19 suite invocations each (236 PASS lines including
overlapping cases and completion markers), the R32 through R38 checks,
and 20-tab Telnet overload controls. The independent OpenSSH matrix
passed 12 configurations. Both signing failure controls passed.
The native test log is reused from R38b (815 passed, three ignored)
with all 27 Rust inputs and the native DLL unchanged. One- and six-tab
memory checks completed. The evidence archive has 314 files.
Verify-Identity.ps1 checks 284 workspace files and 430 packaged files.

For a fresh x64 Windows PowerShell process, the evidence archive includes
Test-Package.ps1 and its distribution manifest. Pass the extracted
application directory as `-Distribution`. The equivalent repository
script `eng/Test-SessionPackage.ps1` also takes `-EvidenceDirectory`.
It checks packaged runtime files and native loading using only the
library directory and System32 for imports. Windows PowerShell 5.1 and
PowerShell 7 passed on the development host. This does not verify a
clean Windows guest. Clean deployment, old path removal and acceptance
after removal remain open. Live COM and the simultaneous three-transport
check remain deferred to #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi29-session-r39-win-x64.zip` | `AD1E176B1209E90A57D231A2DC49A1FB0B4814D1B70C116FD5C4AF29C58D1F2C` |
| `TabTty.dll` | `2C3E118270FC33F2C2EC1ECBF1C206A672ECBA9484C10B9A5F0F8352D2665379` |
| `TabTty.Core.dll` | `84C52907BAD721ECC928267D1A2623B1620EF3A151A686EC2535A740F29F673D` |
| `tabtty_terminal.dll` | `91553474DF5BA5644E2D46725D00CE39747B1673DA0747E22DCA6FF954995C0B` |
| `ja/TabTty.resources.dll` | `4390FAA68304B1065A186D777293E42BAFD9CA4E4D7CC7223393004D22A68BE0` |
| `artifacts/abi29-session-r39-tests.zip` | `120F037A8FFCA6A298A5D247D3698785002968ED08248EE7A4EBBC1FF8A03BF7` |

## ABI 29 R40 SFTP lifetime and workload checks

The R40 Windows x64 candidate keeps Rust as the default. The VERSION
completion task stores the negotiated replacement capability only. With
the disconnected transfer window still reachable, 5-byte and 262144-byte
replies left no frame body and no channel reservation in either path.
Both rejected 262145 bytes. Per-part and application recording limits,
pending operations and previous-part ownership carry typed failures.
The UI tests exercise changed diagnostics, legacy strings and terminal
engine availability and ABI errors in both languages.

The evidence archive contains 338 files. Verify-Identity.ps1 checks
285 workspace files, 430 packaged files and 27 Rust build inputs.
Verify-Suites.ps1 checks 19 suites per path (236 PASS lines each), the
R32 through R39 regression evidence, 815 native tests with 3 ignored,
12 independent OpenSSH configurations and both signature failure controls.
Both Telnet overload runs held 128 log slots and matched 20 recordings.

### Shared SSH and SFTP runs

Each 30-minute run scheduled 200 tab selections, 200 menu interactions
and 200 inputs on the SSH session sharing SFTP. The fixture received
all 200 on session 18 in the equal run and session 10 in the concentrated
run (zero-based). The two runs used the default Rust path. Raw matched
on all 40 sessions with no unexpected disconnects.

| Measurement | Equal | One busy |
| --- | ---: | ---: |
| Measured terminal payload, B/s | 1048623.61 | 1048563.57 |
| Local interaction p95 / maximum, ms | 53.99 / 319.38 | 27.57 / 1727.12 |
| Shared input p95, ms | 4.22 | 13.01 |
| Paste stop p95, ms | 3.89 | 7.86 |
| Overload stop / disconnect p95, ms | 9.22 / 8.22 | 9.67 / 7.50 |
| Upload and download pairs | 543 | 544 |
| SFTP reservation peak / after close, bytes | 2162688 / 0 | 2162688 / 0 |
| Terminal state peak, bytes | 2879450668 | 2160684816 |
| Receive peak, bytes | 41943040 | 41943040 |
| Recording payload peak, bytes | 1433250 | 967285 |
| History work peak, bytes | 16777216 | 16777216 |
| Sampled private memory peak, bytes | 1298796544 | 264437760 |

Reservation peaks include the overload phase. The live and offline checks
use eng/Assert-ArchitectureLoad.ps1. Raw growth excludes warm-up and
overload. For the 1048576 B/s target, each of the two snapshot boundaries
allows one 4096-byte chunk per active producer and one aggregate 10 ms
tick. This bounds the absolute difference to 184811.52 bytes for equal
load and 29163.52 for one busy producer, independent of run duration.
The check also validates the producer distribution and the per-session
input receipts. Fourteen modified reports were rejected, including
reduced rates, reversed traffic shares and missing extra load.

Short concurrent probes failed during a paste receipt wait and on history
read availability. The initial 45-second equal run missed the original
one-boundary check. The isolated 45-second concentrated probe missed
even the two-boundary rate check by 9649 bytes. Both 1800-second runs
passed the fixed two-boundary check. The equal maximum was a tab switch
with about 316 ms between layout and display. The concentrated maximum
was outside tab selection. Two RDP disconnect or reconnect events were
recorded during that run. The aggregate maximum has no event timestamp,
so the cause remains unresolved.

Windows PowerShell 5.1 and PowerShell 7 passed the package checks on
the development host. Clean Windows validation, managed comparison path
removal and final checks after removal remain open under #309. Physical
COM testing is deferred to #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi29-session-r40-win-x64.zip` | `F3DEB6B966FF9DD9583590320E091BC726E06017BB2B6BA22D908FD31414B94D` |
| `TabTty.dll` | `43866841E8CE5ABBC6ABEB6B0F6138C39BE616A27DD735B394E8ACCAD5724130` |
| `TabTty.Core.dll` | `9FFFB1A81BCB82063A21580C6ACA8E28F98ED12419D74465ACF07F64CC8D267D` |
| `tabtty_terminal.dll` | `91553474DF5BA5644E2D46725D00CE39747B1673DA0747E22DCA6FF954995C0B` |
| `ja/TabTty.resources.dll` | `8AD95A85DE8404044FF8CABDEA03C2BDB52CE12A97A2F7894E2E8628EC249DD6` |
| `artifacts/abi29-session-r40-tests.zip` | `B10C613FAAE96FE84773A73B76DBC3D70319D3F5D63207BA54C6EF907335CAE7` |

## ABI 29 R41b recording refusal and workload evidence

The R41b Windows x64 candidate uses typed recording resource failures and
terminal engine availability or ABI errors. Recording status and notices
share the failure object. The refusal probe calls the registered terminal
callback and checks localization in English and Japanese.

The evidence archive has 453 files. Verify-Identity.ps1 checks
285 workspace inputs, 430 packaged files and 27 Rust build
inputs. Verify-Suites.ps1 checks 19 suites on each path (236 PASS lines
each), R32 through R40 regressions, 815 native tests with three ignored,
12 independent OpenSSH configurations and signing failures on both paths.
The Telnet overload runs each matched 20 recordings with 128 occupied log
I/O slots.

### Workload controls

The live runner and offline verification share eng/Assert-ArchitectureLoad.ps1.
The report records the session backend from the actual transport of each
tab and rejects mixed paths. Each interaction has a submission time,
dispatcher callback time, operation type and total latency. The checks
recompute p95 and maxima and reject incomplete flags, missing or invalid
measurements, wrong backends and inconsistent evidence. All 38 negative
controls failed verification as intended.

The receipt reader retries transient Windows sharing and lock violations
and waits for unpublished markers within a cancellation deadline. An
exclusive lock, cancellation and invalid JSON were tested separately.
Drain, overload setup and each stop and disconnect step have individual
30-second deadlines within an overall limit of the scheduled duration
plus 240 seconds. The shared fixture profile allows 180 seconds for the
deliberately unanswered SFTP WRITE. The product defaults are unchanged.
An injected failure on the tenth stop retained the baseline of 47057440
bytes over 45.0068806 seconds and identified the failed step.

### Timed results

Both 20-session, 30-minute default Rust runs passed the timing and load
checks. The pacing allowances remain those of R40. All 400 measured inputs
arrived on the corresponding SFTP connection, all 40 Raw recordings
matched and no session disconnected unexpectedly. There were no RDP
disconnect or reconnect events in the two measurement windows.

| Measurement | Equal | One busy |
| --- | ---: | ---: |
| Measured terminal payload, B/s | 1048626.54 | 1048571.09 |
| Local interactions | 600 | 600 |
| Local p95 / maximum, ms | 66.57 / 373.57 | 21.75 / 149.41 |
| Slowest operation | Menu, sample 145 | Tab switch, sample 303 |
| Shared input p95, ms | 6.02 | 2.88 |
| Baseline paste stop p95 / maximum, ms | 5.49 / 298.06 | 6.38 / 26.81 |
| Overload stop / disconnect p95, ms | 10.52 / 9.65 | 10.53 / 10.11 |
| SFTP storage peak / final, bytes | 2162688 / 0 | 2162688 / 0 |
| Sampled private memory peak, bytes | 1353560064 | 264609792 |
| Upload and download pairs | 535 | 542 |

The four isolated 45-second probes all completed the two sets of 20
overload actions. With 15 baseline operations, nearest-rank p95 was the
maximum. The concentrated Rust runs recorded 103.14, 149.78 and 92.47 ms.
Each maximum was a tab switch at sample 3. The managed equal probe
recorded 104.42 ms and missed the per-session share bound. The first two
Rust probes and the managed probe failed the short timing check. These
observations are included separately from the formal runs.

Windows PowerShell 5.1 and PowerShell 7 verified the distribution on the
development host. A clean Windows guest, managed comparison path removal
and the final post-removal checks remain outstanding under #309. Live COM
remains deferred to #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi29-session-r41b-win-x64.zip` | `078B9009F66F79B77DDA91EFFD7CF8DF54EB5B791C278C9F4417196AA13FFBD2` |
| `TabTty.dll` | `6DC0AAE7992695F50268DFEC340B417555D9E9CF209D6C134CA22044C43587F9` |
| `TabTty.Core.dll` | `1DF9DB5B51F8C49A122B5C2F4A6DB632C14A8F17BB0DB127CE2D8C2EF1EE332F` |
| `tabtty_terminal.dll` | `91553474DF5BA5644E2D46725D00CE39747B1673DA0747E22DCA6FF954995C0B` |
| `ja/TabTty.resources.dll` | `B6E2EF83CB772F1AC2E6CAA0285C8DB90714A415496FA0D9F5093E1D63A807C0` |
| `artifacts/abi29-session-r41-tests.zip` | `2115A6589854C6150EB82EEBAB7AB9FF3D1896AA1CADF326F6D51E9841BE4B14` |

## ABI 29 R42 Rust-only session validation

The December 15–16, 2026 run used the Windows x64 self-contained package built
from the working tree based on a31e91a. Release builds of the application and
test projects succeeded on Windows 11 Pro with .NET SDK 10.0.404. The native
library and its 27 build inputs match R41b. This candidate removes the managed
comparison transports, protocol and ordering alternatives and the backend
switch. Rust now supplies the sole session implementation. C# still hosts the
UI, approvals, file operations and native adapters.

### Candidate checks

- The two ZIP round trips matched all 430 distribution files and all 474
  evidence files. The verification scripts also matched 300 working tree
  inputs and checked the shipped assemblies for the old selector and types.
  Both Windows PowerShell 5.1 and PowerShell 7 loaded the package. Isolated
  probes rejected a missing library and ABI 28 and accepted ABI 29.
- All 19 functional suites completed with 236 PASS lines including summaries.
  The additional desktop run had 72 PASS lines. Other checks included a
  full-screen Vim process, tab closure and reconnect. The saved-profile mix
  kept SFTP active over SSH during a Telnet reconnect, used a named pipe for
  native serial output and injected serial input at the payload boundary.
  The fixture checked retained screens, transferred contents and four sets
  of Raw, Text and Terminal files.
- The locked offline Rust run passed 815 tests. All three isolated measurements
  passed separately. Twelve independent OpenSSH configurations passed, with
  eight key installations per server log. A separate signing-failure test
  build exercised the OpenSSL error path.
- The 42 R32–R37 regression programs ran against the candidate. Repeated
  groups now exercise the same production path. R38–R40 diagnostics included
  recording limits, VERSION buffer release, malformed SFTP replies and a
  delayed receipt. All 38 negative workload controls were rejected. An
  injected failure at overload stop 10 preserved the 45.0081652 s baseline
  of 47,057,440 bytes.
- The one- through six-tab reference runs verified three recording formats
  for 3,314,821 bytes per receiver, including background operation, EOF and
  drain. Peak private bytes reached 373,014,528 and peak working set reached
  467,779,584. The 20-session Telnet overload occupied all 128 recording
  slots. Paste stop, disconnect and AI takeover p95 were 0.27, 1.97 and
  11.30 ms, respectively. All 20 Raw recordings matched.

### Formal load results

Both 20-session runs passed the existing 1,800-second gates. The equal run
started at 23:37:19 JST on December 15 and the concentrated run at 00:08:24
JST on December 16. Each measured 600 interactions including 200 inputs on
the SSH connection shared with SFTP. The server completed a rekey while
holding a regular SFTP write reply. The separate overload phase combined
recording, additional receive pressure and a stalled SFTP write. Each run
measured 20 stops and 20 disconnects. The local p95 limit was 100 ms and
the overload p95 limit was 250 ms.

| Measurement | Equal | One busy |
| --- | ---: | ---: |
| Receive rate (B/s) | 1,048,627.85 | 1,048,576.80 |
| Local operation p95 / max (ms) | 60.82 / 428.82 | 15.29 / 272.85 |
| Input on shared SSH connection p95 (ms) | 5.83 | 2.06 |
| Tab switch p95 / max (ms) | 71.70 / 117.40 | 23.87 / 70.02 |
| Baseline stop p95 / max (ms) | 4.77 / 15.52 | 5.79 / 19.15 |
| Overload stop p95 / max (ms) | 10.99 / 15.63 | 8.77 / 16.48 |
| Overload disconnect p95 / max (ms) | 8.39 / 8.81 | 7.86 / 8.48 |
| Private bytes peak | 1,665,118,208 | 274,333,696 |
| Working set peak (bytes) | 1,772,679,168 | 371,699,712 |
| SFTP reservation peak / final (bytes) | 2,162,688 / 0 | 2,162,688 / 0 |
| SFTP transfers / bytes | 539 / 282,592,310 | 541 / 283,640,890 |
| Raw recordings matching byte for byte | 20/20 | 20/20 |
| Unexpected disconnects | 0 | 0 |

Both maxima were menu operations. No RDP disconnect or reconnect event was
recorded in either baseline window. The measurements do not establish a
cause for the latency spikes.

### Supplemental timing and scope

The 45-second equal run missed the local p95 gate at 160.44 ms. With 15
samples, nearest-rank p95 selects the maximum. The first tab switch included
65.56 ms waiting for the dispatcher. The next largest sample was 71.65 ms.
The cause remains open. Three concentrated runs passed at 67.05, 64.31 and
60.03 ms. All four runs completed all 20 stops and 20 disconnects and all
80 Raw files matched. The short-run failure remains in the evidence.

The evidence README describes fixture corrections and reproduction commands.
Run Verify-Identity.ps1 with the checkout and distribution, then Verify-Suites.ps1
and Check-R42.ps1 from the extracted evidence. Clean Windows validation was
excluded by request. Physical COM remains deferred to #45. No release or
issue closure is implied.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi29-session-r42-win-x64.zip` | `A0488E8778CF75B176EEF7DFC3186253D68844454566C5217D321CEAC43EC0B7` |
| `TabTty.dll` | `95326D234CE67C5C0B44A394F67B0D7E10926CCBAB7477AC3DDB7243E6C2490E` |
| `TabTty.Core.dll` | `6AC6337F3AFDF18B39D59E4202AD468B09FFD83DCD1F3941048647480232C97D` |
| `tabtty_terminal.dll` | `91553474DF5BA5644E2D46725D00CE39747B1673DA0747E22DCA6FF954995C0B` |
| `ja/TabTty.resources.dll` | `B6E2EF83CB772F1AC2E6CAA0285C8DB90714A415496FA0D9F5093E1D63A807C0` |
| `artifacts/abi29-session-r42-tests.zip` | `73982C9ED42C34970F042CA97C910213E244A29B95BA0DCDFC9BA75ACA7C355F` |

## ABI 30 R43 serial shutdown and SSH control validation

Serial signal admission checks the current session after waiting for the
control slot. Closing a native serial session also revokes a BREAK queued
behind a pending device write. Clearing an already asserted BREAK remains
part of cleanup. The R42 control probe observed BREAK after direct disconnect
and receive failure in all three attempts each. R43 issued no signals in any
of the nine runs, including the three UI-style cancellations. Three direct
post-disconnect DTR and BREAK probes also recorded no driver calls.

The input queue limit now reaches the recording notice as a typed failure.
The WPF tests cover the localized recording and SSH credential length errors.
Rust validates SSH control messages and extensions, selects supported signature
candidates, and builds replies to unsupported requests. The Windows adapter
delivers notices and writes or defers the returned bytes. ABI 30 is required.
Regression tests cover a final extension after 127 ignored messages and an
intervening message during host key approval.

The 19 suites produced 236 PASS lines including summaries. The Rust suite
passed 820 tests and three additional isolated tests. Twelve independent
OpenSSH configurations passed terminal and SFTP checks. The first fixture
attempt offered an incompatible MAC. The corrected CTR cases used the same
encrypt-then-MAC algorithms as R42. The extracted package matched all 430 files
and the build manifest matched 28 Rust inputs. Both PowerShell hosts loaded
the native libraries. Missing and ABI 29 engines were rejected.

The first transfer window suite failed at a combined menu assertion.
Two isolated reruns passed before any test edits. The fixture now inspects
row commands after the menu opens and waits for routed command updates when
testing history. Three consecutive runs passed after this test-only change.
The first failure could not be attributed to a specific product defect.

### Workload checks

The R42 reports were checked offline. The new guards reject excessive
reservations, missing CPU data, an incorrect window count and invalid
interaction timestamps. Both original reports passed and 22 modified
copies failed. The overloaded phase holds an SFTP reply while increasing
receive pressure. The rekey check runs during regular transfer.

| 45-second diagnostic, 20 sessions | Equal | One busy |
| --- | ---: | ---: |
| Local operation p95 (ms) | 87.76 | 80.47 |
| Overload paste stop p95 (ms) | 9.62 | 8.78 |
| Overload disconnect p95 (ms) | 14.13 | 9.91 |
| Matching Raw files | 20/20 | 20/20 |
| Unexpected disconnects | 0 | 0 |

The equal run's first switch took 87.76 ms. These short runs do not establish
the cause of the R42 outliers. The final 30-minute runs were deferred by
request. Clean Windows verification remains with #39 and physical COM with #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi30-session-r43-win-x64.zip` | `931A937F173E3D363A1762BD5B21958C207F18B35E738AD8714D48EBB6853EDC` |
| `artifacts/abi30-session-r43-tests.zip` | `DBEAA69090C2189FEF121F04DEA1BB0DC654817D4B02D940A0BABB056024454D` |

## ABI 31 R44 serial receive faults and SSH approval

### Admission and recovery

The R43 probes reproduced line changes and a queued BREAK after a read
or line status failure, including a blocked receive callback and a full
set of processing slots. The driver adapter now rejects new work when it
observes the fault. The transport closes submission and preserves the first
failure before waiting to deliver the received prefix. Recording and display
can finish that prefix, and a BREAK already asserted can still be cleared.

All 12 R43 fault trials reproduced the bug on R43. On R44 the same trials
observed no DTR, RTS or BREAK activity and no open submission gate. Nine
queued-control checks and three direct driver shutdown checks also passed.
These tests used instrumented drivers and named pipes.

Two further regression tests initially failed during review. A refusal before
driver submission and a cancellation before the worker issued a write both
reported uncertain delivery. ABI 31 reports whether the driver was called.
A refusal or cancellation before that call leaves no unconfirmed bytes.
A prior confirmed prefix remains confirmed. An interrupted driver operation
without a reliable completion count remains uncertain. The serial suite
checks ordinary input and paste.

### SSH and regression coverage

Rust selects packets to hold during an approval, recognizes terminal CLOSE
during startup and validates global replies. It checks PK_OK against both
the offered algorithm and the exact public key. Authentication and
negotiation share name-list validation. Recording and SSH localization
tests run separately from the serial profile test.

All 20 suites passed with 237 PASS lines including summaries. The Rust
suite passed 824 tests plus three isolated checks. The independent local
OpenSSH server passed 12 configurations with terminal, SFTP and rekeying.
PowerShell 7 and Windows PowerShell 5.1 loaded the extracted binaries.
The engine checks rejected a missing library and an ABI 30 library.
Hashes matched 430 packaged files, 308 workspace files and 28 Rust build
inputs.

### Short diagnostics

Private memory peaked at 365,592,576 bytes and working set at 460,959,744
bytes across the one to six receiver runs. The Telnet check occupied 128
recording I/O slots and matched all 20 Raw files. Paste stop, disconnect
and AI control recovery had p95 latencies of 0.19, 0.38 and 1.25 ms.
The offline workload checks accepted both R42 reports and rejected 22
modified copies.

| SSH and SFTP, 45 seconds, 20 sessions | Equal | One busy |
| --- | ---: | ---: |
| Local operation p95 (ms) | 92.49 | 91.38 |
| Overload paste stop p95 (ms) | 9.46 | 10.47 |
| Overload disconnect p95 (ms) | 12.23 | 12.02 |
| Matching Raw files | 20/20 | 20/20 |
| Unexpected disconnects | 0 | 0 |

Each diagnostic covered 15 local operations and 20 samples each for paste
stop and disconnect under pressure. The peer rekeyed during normal transfer.
These short runs do not establish the 30-minute acceptance result. Both
formal runs remain deferred by request. Clean Windows verification remains
with #39 and physical serial equipment with #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi31-session-r44-win-x64.zip` | `C5BDB0F4B11864EAC73DD0BD4477F527AA598EEAFDC258F6180AD0A4B49FDF4F` |
| `artifacts/abi31-session-r44-tests.zip` | `932DFA46850321BB57D835D3FA84297BB59565F80C2DC166859BFFE4B579295D` |

## ABI 32 R45 serial write admission and SSH reply handling

### Serial shutdown

The R44 baseline reproduced a late byte in three of three receive-failure
trials and four of twenty direct disconnects. The fixture pauses the worker
in the memory pin operation after its initial permission check. On R45 a
per-device Rust mutex orders write revocation with the final permission
check and the Windows WriteFile call. It is released before waiting for
overlapped I/O. Existing completion counts and the receive prefix remain
available to the session.

| Named pipe condition | R45 outcome |
| --- | --- |
| Receive failure while the write was still pending submission | 6/6 unissued, no byte received |
| Explicit disconnect before driver submission | 40/40 unissued, no byte received |
| Cancellation of the pending submission | 6/6 unissued |
| Write already issued before the receive failure | 6/6 confirmed and received 1,024 bytes |
| Normal write control | 6/6 delivered |

The R43 fault probes still suppressed DTR, RTS and queued BREAK in all
12 trials. The first version of the new permanent test reached its deadline
on a pipe with default buffers. The fixture now starts the read first,
specifies the buffer sizes and uses an independent cleanup deadline.
The packaged serial suite passed.

### Protocol ownership and review

Rust applies the authentication control limit and determines when EXT_INFO
shares the final success slot. It distinguishes channel success, failure,
standard error and discarded extended data for terminal and transfer traffic.
It also emits channel headers and the global keepalive request. The adapter
handles the returned actions and forwards the application payload.

In English and Japanese, both external macro and ordinary tabs retained
the received text and showed overrun and parity or framing loss. Their
tests share language switching, window setup and cleanup. Further review
found two edge cases. The external macro recording notice now omits driver
details, and a full approval queue takes precedence when the same rekey also
exhausts the control budget. Both cases have regression checks.

### Validation

All 20 suites passed with 237 PASS lines including summaries. Rust passed
827 tests and three isolated tests. Twelve local OpenSSH configurations
passed terminal, SFTP and rekey checks. Both PowerShell hosts loaded the
extracted binaries. The missing engine and ABI 31 engine were rejected.
Hashes matched 430 package files, 308 workspace files and 28 Rust build
inputs. Both R42 workload reports passed offline verification and 22
mutated reports failed as expected.

Across one to six background receivers, private memory peaked at
386,867,200 bytes and working set at 485,175,296 bytes.
All 20 Telnet Raw recordings matched with 128 log I/O slots occupied.
Paste stop, disconnect and AI control recovery p95 latencies were
0.19, 0.42 and 1.38 ms.

| SSH and SFTP, 45 seconds, 20 sessions | Equal | One busy |
| --- | ---: | ---: |
| Local operation p95 (ms) | 94.00 | 77.02 |
| Overload paste stop p95 (ms) | 11.65 | 10.22 |
| Overload disconnect p95 (ms) | 8.33 | 12.05 |
| Matching Raw files | 20/20 | 20/20 |
| Unexpected disconnects | 0 | 0 |

Each diagnostic covered 15 local operations and 20 samples each for paste
stop and disconnect under pressure. The peer rekeyed during normal transfer.
These short runs do not establish the 30-minute acceptance result. Both
formal runs remain deferred by request. Clean Windows verification remains
with #39 and physical serial equipment with #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi32-session-r45-win-x64.zip` | `C2ED9C604434FFF861368BBD4B8D8704547588DB62C69227C2CB1434CC1053AD` |
| `artifacts/abi32-session-r45-tests.zip` | `01684927969119C0ED6B8A19FAB828024E3C9668425AE480191717C3E0D33C19` |

## ABI 33 R46 serial stop and SSH receive boundaries

### Serial submission

The R45 probe held the worker before its first driver call. Both paste stop
trials, both AI paste revocations and both AI text revocations delivered
all eleven bytes and echoed them. On R46 all six left only the follow-up
key K at the peer and in local echo. The control delivered eleven bytes
and K. Both session cancellations also left only K.

A linked token wakes waiters. The Rust write gate also checks the original
AI lease and request events before submitting a write. The pending I/O wait
uses only the device close and lifetime events so a soft stop cannot erase
a confirmed count. The permanent named-pipe tests pause inside memory
pinning, before the native check, and cover independent cancellation sources
and shared event handles. A separate test waited until both 1,024-byte blocks were visible in the
pipe while the second write was still pending. Stopping paste, revoking the
lease or cancelling the request preserved all 1,024 bytes of the pending
write and its confirmed count. No physical COM device was used.

| Named pipe condition | Observed |
| --- | --- |
| Receive fault before issue | 3/3 no output, zero pending bytes |
| Direct disconnect before issue | 20/20 no output, zero pending bytes |
| Lifetime cancellation before issue | 3/3 no output, zero pending bytes |
| Previously issued write | 3/3 confirmed 1,024 bytes |
| Ordinary write | 3/3 succeeded |

### Combined failure reporting

A failed initial Raw write previously hid both receive warnings in all four
combinations of tab type and language. The WPF probe now shows the logging
failure, overrun and parity or framing warning together in English and
Japanese. The four controls with a successful first write also retain both
warnings. Repeated status updates preserve the associated BREAK release
failure on ordinary tabs. External macro tabs suppress driver diagnostics.

### SSH routing and verification

Rust now distinguishes local shutdown, inbound EOF and peer CLOSE for both
the interactive and SFTP channels. EOF disallows further ordinary and
extended data. Peer CLOSE seals the channel even when its reply is pending
during rekey. The managed adapter uses the decoder's target classification.
The new serial submission and route interfaces require ABI 33.

The packaged DLLs passed 20 .NET suites (237 PASS lines including summaries).
Rust passed 829 tests and three isolated checks. Twelve OpenSSH configurations
passed terminal, SFTP and rekey checks. Both PowerShell hosts checked the
extracted package. The missing engine and ABI 32 engine were rejected.
Hashes matched 430 package files, 309 workspace files and 28 Rust build
inputs. Both R42 workload reports passed offline verification and 22
mutated reports failed as expected.

Across one to six background receivers, private memory peaked at
379,539,456 bytes and working set at 477,024,256 bytes.
All 20 Telnet Raw recordings matched with 128 log I/O slots occupied.
Paste stop, disconnect and AI control recovery p95 latencies were
0.32, 0.42 and 4.95 ms.

### Short workload diagnostics

The initial equal-load run exceeded the local p95 target on the first tab
switch. It took 180.73 ms, including 68.34 ms of dispatcher wait. The
initial one-busy run exceeded it on the second switch at 101.77 ms,
including 0.14 ms of dispatcher wait. All four reports have the remote desktop flag cleared.
Neither delay has a confirmed cause. The same package was measured again
once per distribution. Both repeats missed the target on the same respective switches.
All attempts are preserved. The timing verifier returns failure for all
four reports, separately from the successful functional checks. At 15 samples the
nearest-rank p95 is the maximum, so a single slow switch fails this check.

| 45 seconds, 20 sessions | Equal | One busy | Equal repeat | One busy repeat |
| --- | ---: | ---: | ---: | ---: |
| Local operation p95 (ms) | 180.73 | 101.77 | 147.87 | 100.08 |
| Input p95 (ms) | 14.90 | 11.11 | 27.93 | 21.80 |
| Overload paste stop p95 (ms) | 48.56 | 40.93 | 45.27 | 30.17 |
| Overload disconnect p95 (ms) | 45.89 | 44.06 | 43.23 | 44.45 |
| Local target (100 ms) | Fail | Fail | Fail | Fail |
| Matching Raw files | 20/20 | 20/20 | 20/20 | 20/20 |
| Unexpected disconnects | 0 | 0 | 0 | 0 |

Each diagnostic covered 15 local operations and 20 samples each for paste
stop and disconnect under pressure. The peer rekeyed during normal transfer.
These short runs do not establish the 30-minute acceptance result. Both
formal runs remain deferred by request. Clean Windows verification remains
with #39 and physical serial equipment with #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi33-session-r46-win-x64.zip` | `230843A516B3AD0292898F26F557B925877E0A857940E78A0929DDD6FB50DB9D` |
| `artifacts/abi33-session-r46-tests.zip` | `E2B0262035CD5C3B64C16DC5B5373A9A2BE562370AA5571BB75316BAA9725772` |

## ABI 34 R47 AI request cancellation and Telnet framing

### AI request cancellation

An admitted send now carries the original tool request token through the WPF
dispatcher to the final submission check. The control lease independently
covers takeover, end of sharing and peer detach. This matters when CancelAsync
has set the request state but the callbacks for linked tokens are still waiting.
A permanent test holds those callbacks and checks the original request during
both partial and complete delivery. It failed before the fix and passed after it.

The R46 single-worker replay delivered and echoed all eleven bytes on four
cancelled requests. The R46 default-worker control did not reproduce the
race in twelve trials on this host. With the R47 package both worker settings
returned `not_sent` for all 16 cancellations across text and paste. The peer and
local echo remained empty. Four revocations also delivered no bytes and four
normal submissions delivered and echoed the full payload. Separate named-pipe
tests confirmed all 1,024 bytes for each already issued write under paste stop,
lease revocation and request cancellation.

### Protocol ownership and checks

ABI 34 moves the Telnet AYT and BREAK commands and the interruption test
for IAC, CR NUL and CR LF into Rust. The completion boundary uses the
negotiated mode captured at admission. Rust applies the receive window and
packet limits to both SSH channels and reuses the decoded target during
approval. The UI shares the serial receive and BREAK release error extraction.

The package passed all 20 .NET suites (237 PASS lines including summaries).
Rust passed 832 tests plus three isolated checks. The independent OpenSSH
matrix passed all 12 configurations. Both PowerShell hosts checked the
extracted package. The missing engine and the ABI 33 engine were rejected.
Hashes matched 430 distributed files, 311 workspace files and 28 Rust build
inputs. All four product and test PDB source checks matched. The offline
load checks rejected 22 modified reports.

Across one to six background receivers, private memory peaked at
379,375,616 bytes and working set at 476,098,560 bytes.
All 20 Telnet Raw recordings matched with 128 log I/O slots occupied.
Paste stop, disconnect and AI control recovery p95 latencies were
0.20, 0.46 and 5.02 ms.

| SSH and SFTP, 45 seconds, 20 sessions | Equal | One busy | Equal repeat | One busy repeat |
| --- | ---: | ---: | ---: | ---: |
| Local operation p95 (ms) | 148.10 | 107.43 | 156.13 | 99.51 |
| Input p95 (ms) | 20.42 | 14.51 | 30.90 | 9.72 |
| Overload paste stop p95 (ms) | 26.09 | 34.99 | 30.80 | 40.47 |
| Overload disconnect p95 (ms) | 32.26 | 31.39 | 35.95 | 45.29 |
| Local target (100 ms) | Fail | Fail | Fail | Pass |
| Matching Raw files | 20/20 | 20/20 | 20/20 | 20/20 |
| Unexpected disconnects | 0 | 0 | 0 | 0 |

Each diagnostic covered 15 local operations and 20 samples each for paste
stop and disconnect under pressure. The peer rekeyed during normal transfer.
For 15 samples the nearest-rank p95 is the maximum. The initial equal-load
run took 148.10 ms on the first tab change, with 36.16 ms waiting for
the dispatcher and 107.29 ms between layout completion and the viewport
notification. The first one-busy run took 107.43 ms on the second change,
including 0.42 ms waiting for the dispatcher and 102.21 ms after layout.
The interval after layout can include work to capture the new viewport and
wait for its presentation. The measurements do not isolate the root cause.
The same two switches were again the slowest in their respective repeats.
Three of the four runs exceeded the target. Check-Diagnostics.ps1 reports
all runs and fails even if a later retry passes. See tab-switch.csv in the
evidence archive for the timing breakdown.

These short runs do not establish the 30-minute acceptance result. Both
formal runs remain deferred by request. Clean Windows verification remains
with #39 and physical serial equipment with #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi34-session-r47-win-x64.zip` | `9BFB35556470E2737B9894C3AEF11F4F2365403E4FA94A489B72C213C5ADF54B` |
| `artifacts/abi34-session-r47-tests.zip` | `66EDD7E6F106BC83AD84D9A929D0D21273AEE826D6A5FE8F73D2CA2388693267` |

## ABI 35 R48c Telnet negotiation and SSH messages

### Telnet send order

The receiver reserves the negotiation response's place in the writer queue
under the same lock that changes local BINARY mode. Each payload takes its
place and captures its framing together. The actual write happens outside
the lock. A payload preceding WILL BINARY retains CR NUL and one preceding
WONT BINARY retains CR. Later payloads use the negotiated mode. The same
rule applies to AI input, paste, encoding recovery and terminal replies.

The local TCP probes reproduced 18 ordering failures in R47. R48c matched
the exact peer bytes in all 18 overlapping cases and eight controls.
Two new permanent contract tests cover ordering and admission failure.
Review also exposed failures when a negotiation reply could not be queued
or sent. Admission now closes before the next writer can use a mode that
the peer has not accepted. Separate probes covered write failure and expiry
in the queue. An intermediate build (R48b) could replace the original
consumer exception with a refusal during shutdown. A queued reply refused
before issue at shutdown now preserves the original error.

### SSH messages and limits

ABI 35 moves key exchange proposals, the client public value, NEWKEYS,
channel data and window adjustments into Rust. Both channels use the same
message builders. Open control and deferred response admission now report
a localized SSH resource limit separately from malformed frames. Both probes
accepted 128 items and reported the resource limit at 129.

The package passed all 20 .NET suites (239 PASS lines including summaries),
including 17 Telnet contracts. The AI replay verified 16 individual request
cancellations. Rust passed 835 tests plus three isolated checks. Independent
OpenSSH interoperability passed all 12 configurations. Both PowerShell hosts
checked the extracted package. The missing engine and ABI 34 were rejected.
Hashes matched 430 distributed files, 312 workspace files and 28 Rust build
inputs. All four product and test PDB checks matched. The offline workload
checks rejected 22 modified reports.

Across one to six background receivers, private memory peaked at
383,361,024 bytes and working set at 480,681,984 bytes.
All 20 Telnet Raw recordings matched with 128 log I/O slots occupied.
Paste stop, disconnect and AI control recovery p95 latencies were
0.19, 0.42 and 8.43 ms.

| SSH and SFTP, 45 seconds, 20 sessions | Equal | One busy |
| --- | ---: | ---: |
| Local operation p95 (ms) | 133.29 | 104.74 |
| Input p95 (ms) | 18.18 | 6.37 |
| Overload paste stop p95 (ms) | 35.10 | 38.51 |
| Overload disconnect p95 (ms) | 36.19 | 37.25 |
| Local target (100 ms) | Fail | Fail |
| Matching Raw files | 20/20 | 20/20 |
| Unexpected disconnects | 0 | 0 |

Each diagnostic covered 15 local operations and 20 samples each for paste
stop and disconnect under pressure. The peer rekeyed during normal transfer.
Both runs missed the local operation target. The slowest operation in each
was a tab switch. The first switch in the equal run took 133.29 ms, including
34.25 ms of dispatcher wait and 94.88 ms after layout. The second switch in
the concentrated run took 104.74 ms, including 0.15 ms of dispatcher wait and
99.37 ms after layout. The timing samples do not isolate the cause. Each
p95 equals the maximum at this sample size. Verification of the extracted
evidence reproduced both timing failures independently of a shell error
after data collection. All 208 evidence files matched after extraction.

These short runs do not establish the 30-minute acceptance result. Both
formal runs remain deferred by request. Clean Windows verification remains
with #39 and physical serial equipment with #45.

| Artifact | SHA-256 |
| --- | --- |
| `artifacts/abi35-session-r48c-win-x64.zip` | `885AAFE359B728360D43E8ED2F1B3790AB1B8E24CA768C7A06A044A1EDA99BF4` |
| `artifacts/abi35-session-r48c-tests.zip` | `1310A83706DF8EB6D9131417F399B9F4CF7CFF41C14AB94801667280C43A08E5` |

## ABI 47 validation changes

The workload now samples each session's cumulative received payload after
protocol processing and admission to the terminal. Local echo, transport
control bytes and delayed file writes do not contribute to the rate. The
producer's baseline counts must match the drained session counters. After
disconnect the runner checks the complete Raw cycle and file sizes separately.

Every tab must finish with a saved recording and no pending release or
recording failure. The shared live and offline checks require 20 saved
recordings, all three sets of logs, complete Raw data, successful pressure
verification, all pressure and disconnect samples, no unexpected disconnect
and a return to the initial transfer storage reservation.

Historical reports lack the final saved count. The guard regression script
supplies this field on disposable test copies only. Those copies test the
checker and cannot establish a new workload result. Formal acceptance still
requires fresh 1,800-second runs for both traffic distributions.

## ABI 48 validation changes

The workload records the final cumulative received payload for each session
in `finalReceived` after disconnect. For each of the 20 sessions, the Raw
file must match the expected cycle and its length must equal that independent
counter. The portion after the baseline must cover at least the earlier
pressure sample. The live and offline checks reject missing counts and a
truncated tail even when the remaining content matches the cycle. The guard
tests supply missing fields only on disposable historical report copies.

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

The public Telnet decoder can omit ordered ECHO metadata. Sessions still
request bounded ordering information. ABI 48 also removes the unused
`tc_ssh_auth_select` export. Use matching managed and native binaries.

## ABI 49 validation changes

The SSH channel table has nine 32-bit fields, including the reopen waiter
at offset 32. Rust asserts the size at compile time. Both suites check
all nine offsets, including the two nested Rust channel identities. The
managed runtime checks the table size with the native ABI version.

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

The isolated extension check submits 16,384 distinct names through the
SSH reply API and repeats with a duplicate at the end. The duplicate
index stores two 32-bit offsets for each entry of at least nine wire bytes.
It sorts the offsets in place. The index requires 131,072 bytes in this
case and stays smaller than the packet. This check runs separately from
the rekey packet calculation above.
