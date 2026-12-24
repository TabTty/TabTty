# Short recording comparison

These are local Windows x64 Release diagnostics. The reviewer owns the two
30-minute, 20-session SSH workloads. This comparison cannot establish either
formal result.

## Results

All nine invocations used the same binaries from an in-progress working
tree based on `9b9dfd2d46abd5635d2f8d378caa2f8c115d91d8`. The JSON reports
identify the WPF runner, app, core and Rust DLL by SHA-256. The build
included the shared writer, profile encoding and conversion changes available
at measurement time. These figures apply only to those binaries. Other
builds were running on the same machine during the comparison.

Each invocation received 2,807,052 bytes and submitted 42 local inputs.
Throughput varied enough for the order of the three modes to change between
trials. The data do not establish a faster encoding. Managed allocation grew
by about 31 MB with recording enabled. UTF-8 saved 5,147,076 file bytes on
this input. Three first input samples exceeded 100 ms, including the slowest
sample at 143.865 ms.

| Raw report in run order | Payload B/s | CPU s | Managed bytes allocated | GC 0/1/2 | Peak charged bytes | Peak items | Input p95 / max ms |
| --- | ---: | ---: | ---: | --- | ---: | ---: | ---: |
| [Off 1](off.json) | 2,037,208 | 2.109 | 154,266,008 | 25/15/6 | 0 | 0 | 18.604 / 89.630 |
| [UTF-16 LE 1](utf-16le.json) | 1,356,611 | 3.313 | 185,201,640 | 31/18/6 | 261,826 | 232 | 15.393 / 143.865 |
| [UTF-8 1](utf-8.json) | 1,710,676 | 2.594 | 185,227,936 | 31/18/6 | 207,703 | 188 | 11.562 / 98.179 |
| [UTF-16 LE 2](utf-16le-2.json) | 1,849,381 | 2.313 | 185,332,184 | 31/18/6 | 282,270 | 263 | 11.626 / 83.605 |
| [UTF-8 2](utf-8-2.json) | 1,481,010 | 2.984 | 185,142,744 | 30/17/5 | 222,836 | 201 | 18.200 / 74.339 |
| [Off 2](off-2.json) | 1,754,750 | 2.328 | 154,251,096 | 24/14/6 | 0 | 0 | 22.118 / 107.397 |
| [UTF-8 3](utf-8-3.json) | 1,922,546 | 2.719 | 185,273,752 | 31/18/6 | 239,238 | 218 | 12.931 / 66.579 |
| [Off 3](off-3.json) | 1,753,693 | 2.219 | 154,229,304 | 24/13/4 | 0 | 0 | 10.324 / 131.214 |
| [UTF-16 LE 3](utf-16le-3.json) | 1,860,197 | 2.156 | 185,293,040 | 31/18/6 | 243,198 | 230 | 15.524 / 92.601 |

| Recording | Raw bytes | Text setup + body bytes | Terminal setup + body bytes | Total written |
| --- | ---: | ---: | ---: | ---: |
| Off | 0 | 0 | 0 | 0 |
| All, UTF-16 LE | 2,807,052 | 2 + 6,531,448 | 2 + 4,483,720 | 13,822,224 |
| All, UTF-8 | 2,807,052 | 0 + 3,445,980 | 0 + 2,422,116 | 8,675,148 |

Every file matched the independent expectations. The [exact 529,731-byte
cycle](cycle.bin.gz) is compressed with gzip. The uncompressed SHA-256 is
`60de481a2dec1f4446b0773e64a5c18e43311defd4d86cd48702779a50581ec9`.

## Reproduction

Run from the repository root in the Windows build environment. Keep the
same binaries for all three invocations. Each uses a fresh WPF process and
a temporary directory. Preserve the generated cycle with the reports.

```powershell
node tests/fixtures/generate-workload.cjs artifacts/performance/cycle
dotnet build tests/TabTty.App.Tests -c Release -m:1 -p:UseSharedCompilation=false
$runner = 'tests/TabTty.App.Tests/bin/Release/net10.0-windows/TabTty.App.Tests.exe'
$modes = 'off','utf-16le','utf-8'
foreach ($round in 0,1,2) {
    $suffix = '', '-2', '-3'
    foreach ($i in 0,1,2) {
        $mode = $modes[($round + $i) % 3]
        $output = "artifacts/performance/$mode$($suffix[$round]).json"
        & $runner --recording-comparison $mode artifacts/performance/cycle.bin $output
        if ($LASTEXITCODE) { throw "Recording comparison failed for $mode" }
    }
}
```

The [fixture](../../../../tests/TabTty.App.Tests/RecordingComparison.cs)
feeds one 120 × 40 terminal with 5,000 retained rows through a synthetic
serial wire. It opens no physical port. Each of four passes delivers the
[specified cycle](../../resources-and-validation.md#deterministic-performance-workload)
then 4,096 numbered UTF-8 lines with Japanese, a supplementary character,
an unnormalized combining sequence, SGR, absolute and relative cursor
movement and an overwrite. Read sizes cycle through 1, 7, 64 and 4,096 bytes.
The test checks the input cycle digest before starting.

The timer includes receive, WPF snapshot publication, local input and EOF
through writer drain. It excludes fixture generation, opening files and
checking their contents. CPU is process time. Allocation counts cover managed
allocations across threads. GC counts use generations 0, 1 and 2 in order.
Private bytes and working set are sampled after each 64 KiB of received
payload. Queue peaks include held writes and the UTF-8 workspace in the byte
charge. Each UI sample starts before submitting work at WPF input priority
and ends when the dispatcher callback returns after local input submission.
The test separately checks delivery to the synthetic wire. Samples exclude
remote round trips and do not measure pixel presentation.

The runner rejects missing or extra files. Raw must equal the complete
generated payload. Text replaces SGR and cursor operations with their literal
markers and retains both versions of a progress update. Terminal retains the
final progress value and the edited suffix `aZ`. Both textual expectations
are encoded independently of the writer. Each JSON file gives the full file
digest and separates setup and body lengths after a byte-for-byte comparison.

## Mixed reference

The [separate run](mixed.json) used commit
`9b9dfd2d46abd5635d2f8d378caa2f8c115d91d8` with pre-existing edits to
the two native terminal specifications, `TerminalAutomationPeer.cs`,
`NativeTerminalCore.cs`, `TerminalSnapshot.cs` and the WPF test
`Program.cs`. SHA-256 identifies its actual binaries.

| File | SHA-256 |
| --- | --- |
| TabTty.App.Tests.dll | AE99A2523217DA381C564787F5C2E9B466271DE4B2061D049FF7361B705FEF14 |
| TabTty.dll | D2443EC9BE131DA9C1F1AF93235AD6CE0B9630B85E1CC0ADF87A6428C706AFB6 |
| TabTty.Core.dll | A61A99598B375D6A01542F7601254A0C9AD208D4F8D3B68798F8EB337B34A9C3 |
| tabtty_terminal.dll | 71795B4D9D8DC65B6F25B8A04A4C29E516228B99D78F591474A10546170DD989 |

This [architecture workload](../../../../tests/TabTty.App.Tests/ArchitectureWorkload.cs)
ran 20 equally loaded SSH sessions in two WPF windows. Its 12.013 s
measurement delivered 1,047,798 bytes/s using 23.438 CPU seconds. One
of four interactions exceeded 100 ms. Both p95 and maximum were 129.969 ms,
so this run missed the latency target. The final totals include warmup and
overload. All 313,771,155 Raw bytes matched the cycle. The report counted
321,042,561 Text bytes in UTF-8 and 581,462,338 Terminal bytes in UTF-16 LE.
It did not verify the textual files byte-for-byte or capture allocations,
GC counts or peak queue items. Its workload and build differ from the short
comparison above.
