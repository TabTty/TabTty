# Terminal drawing under continuous output

[The four-way comparison](https://github.com/TabTty/TabTty/tree/4d525f54cacf9db53b2149ea39784bc3e32f926b)
is frozen at `4d525f5`. Use that commit to repeat [#313](https://github.com/TabTty/TabTty/issues/313).
The final Windows application always uses row reuse and eligible ASCII batching.
It includes no renderer selector, comparison counters or alternate managed terminal.
Single glyphs and text that requires shaping still use individual WPF drawing.
A row outside the cache is drawn again.

## Windows verification on December 17, 2026 JST

We fetched the published comparison commit into an empty worktree on the same
Windows x64 host. Both builds used the pinned OpenSSL 3.5.9 sources, the
repository's bcrypt helper, Rust 1.63.0 for the MSVC target, .NET SDK 10.0.404,
.NET 10.0.15 and Node 24.24.0. The host reported Windows build 26300 and eight
logical processors. The WPF run used the default rendering mode, tier 2,
Consolas 11 pt, 96 DPI, a 120 by 40 grid and 5,000 retained rows.

The host had a partial MSVC installation. We verified the matching CRT headers
and x64 libraries against Microsoft's Visual Studio catalog and used them in the
build process with the installed x64 tools and Windows SDK 10.0.19041.0.
The first local build needed its final link resumed with the installed x64
`oldnames.lib`. The clean checkout ran `Prepare-Native.ps1` to completion with
those prerequisites. Native third-party compilation emitted MSVC warnings,
including size conversions, source encoding and OpenBSD initializer warnings.
The Release solution and the independent comparison build each reported zero
warnings and zero errors. No existing application, Rust, crypto or helper DLLs
were used to build the comparison. Clean Windows startup remains outstanding
under [#39](https://github.com/TabTty/TabTty/issues/39). Physical COM and
simultaneous three-transport verification remain with
[#45](https://github.com/TabTty/TabTty/issues/45).

## Evidence and scope

| Build | Results | Trial records |
| --- | --- | --- |
| ABI 49 before removing the DLL exports | [24/24 passed](evidence/wpf-20261217/abi49/measurements.md) | [Raw samples](evidence/wpf-20261217/abi49/trials.json) |
| ABI 50 clean checkout, first run | [21/24 passed](evidence/wpf-20261217/first/measurements.md) | [All trials including failures](evidence/wpf-20261217/first/trials.json) |
| ABI 50, complete repeat | [24/24 passed](wpf-rendering-measurements.md) | [All trials](evidence/wpf-20261217/repeat/trials.json) |

The first ABI 50 comparison exited with code 1. On mixed input, the second
reference trial painted through 3,503,423 bytes at the End request. The
required lower bound was 3,508,543 bytes. The tail had changed and no stale
drawings were counted. The third reuse-only and reference trials retained the
search match at the top of the visible viewport, at rows 3072 and 3084
respectively. Neither proved that a subsequent snapshot showed the match
before End. The search-to-End schedule was 500 ms. These checks failed.
The first run's mixed performance comparison is inconclusive. The cause of
the missed observations remains undetermined. The local checkout path in
failure stack traces was replaced with a relative path.

We repeated the entire plan once using the same binaries, generators, order,
timing and checks. All 24 trials passed, including the four checkpoints, Raw,
Text and Terminal comparisons, scroll freshness, search retention and the
layout budget. The combined configuration passed all 12 trials across both
runs. The negative tests and regeneration of the tables also passed. No failed
trial was replaced. Timing results are host observations and do not establish
a fixed speedup or a guarantee of repeatability.

### Complete repeat

Full ASCII redraws submitted 40 text runs with batching and 4,800 without.
All warm one-row scrolls with reuse retained 39 row bodies and rebuilt one.
The entries below are the median of three active-interval medians in ms.
Drawing and scroll timing end at a WPF callback. Pixel presentation was
outside the measurement.

| Input | Follow drawing, reference | Follow drawing, both | Scroll, reference | Scroll, both |
| --- | ---: | ---: | ---: | ---: |
| Repeating | 7.51 | 2.53 | 41.45 | 23.61 |
| Mixed | 7.23 | 5.87 | 45.71 | 34.78 |

The combined mixed browsing snapshot median increased from 3.76 to 3.87 ms.
Reuse alone added 1.34 ms to repeating scroll and 0.40 ms to mixed input
acceptance with inconsistent directions across repetitions. Mixed drawing
remains slower than the older 4.10 ms observation with a different drawing
path. See the [previous observations and failed attempts](https://github.com/TabTty/TabTty/blob/4d525f54cacf9db53b2149ea39784bc3e32f926b/docs/specification/wpf-rendering-validation.md)
for context. The separate mixed full-replacement check recorded medians of
5.587 ms for the reference and 5.395 ms combined.

## Final package

The [final source](https://github.com/TabTty/TabTty/tree/cef8a9fc5e01903e23478b0f0d45f9cc6276f2c6) retains
ordinary regression tests. The test runner checks the WPF visual tree and
row cache identities without switching off optimizations. Internal callbacks
let tests pause tab startup, resize or snapshot delivery, and capture Copy
without changing the system clipboard. They do not select a renderer.

The package verifier checked 430 extracted files and loaded the native
dependencies. All 33 Rust input digests matched the package manifest.
The two builds used identical Rust sources after normalizing line endings
in two files.

| Artifact | SHA-256 |
| --- | --- |
| Comparison TabTty.dll | `FFEAF6D911FAF8BD6DF3C0A663486081BA95B25CE02548D274D93979D4FBA25D` |
| Comparison Rust DLL | `A0E2569F1A93C1101521F20B32F5A06E05CECDAA1F29A4CC2FE0D2F3EA4170FA` |
| Final distribution ZIP | `26CD74F3FC0A3EE5E17F017BAF4A0B6790959C9D167FE2755064A2A163B22219` |
| Final TabTty.dll | `ECC6734D6270D9FDD5DEE5C85A229B6E9ED2F160A55AA82994C097A17E33BD3B` |
| Final TabTty.Core.dll | `BD26F96AB46AAB4648D518B769A793B94A072FBCE194869D04AB86318B971061` |
| Final Rust DLL | `6943E6D5E22687F30951AA5A532BB05C0578AF9913E536ED43FC7CC1722F42C6` |

The package uses terminal ABI 50. The Rust DLL no longer exports
`tc_begin_recording`, `tc_cutoff_recording`, `tc_record_raw` or
`tc_negotiation_finish`. The live paths use `tc_part_begin`, `tc_part_end`,
`tc_receive_plan` and `tc_telnet_receive`. A startup probe with the former
terminal selection variable set to `off` accepted the current DLL, failed on a missing DLL
and rejected ABI 49. No managed terminal was created.

### Short checks

The Rust suite passed 916 tests plus five isolated tests. The two affected
integration suites passed all 65 cases again after fixture cleanup.
The packaged application and Core test runners used the DLLs extracted from
the ZIP. Rendering, all 19 restoration cases, 100% and 125% scroll and
eviction, copy, IME, search, broadcast, split views, SSH reconnect output,
recording formats and ordering, and simulated serial checks passed.
The mixed network profiles, SFTP window closure and extended Core run
reported 130 passed checks. The SSH messages view follows the separate
[retained output requirement](persistence-and-windows.md?plain=1#L549).

### Formal acceptance

All six [background memory cases](evidence/wpf-20261217/package) passed
with 3,314,821 bytes per receiver. Peak private bytes reached 404,877,312
and peak working set reached 496,656,384. Both stayed below the 1 GB limit
for this matrix. The 20-session workloads below have separate resource limits.

Each packaged SSH run used 20 sessions across two windows for 1,800 seconds
with 600 scheduled actions. All 20 Raw logs matched in each run. No unexpected
disconnect occurred. Both observed rekey with an SFTP reply held. All local
p95 values were under 100 ms. Pressure-stop and disconnect p95 values were
under 250 ms. Latencies below are p95 in ms. Counts above 100 ms refer to
tab switches.

| Distribution | Local | Switch | Above 100 ms | Menu | Pressure stop | Disconnect |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Equal](evidence/wpf-20261217/package/equal.json) | 68.69 | 81.11 | 3 | 42.22 | 9.54 | 5.76 |
| [One busy](evidence/wpf-20261217/package/one-busy.json) | 18.34 | 22.64 | 1 | 18.80 | 3.84 | 11.73 |

Equal-traffic menu p95 remained above the earlier 39.30 ms baseline.
The [pre-removal workloads](evidence/wpf-20261217/abi49) measured local
p95 of 64.76 and 18.17 ms. These are separate observations. Differences
between builds cannot be attributed to removal of the unused exports.

## Reproduction

Use separate directories for the two commits. Each needs an interactive
Windows x64 desktop, Consolas, the .NET 10 SDK with WPF, Visual Studio C++
x64 build tools with the desktop CRT and Windows SDK, native Windows Perl,
the Rust MSVC toolchain, PowerShell 7.4 or newer, and Node 24 with npm.

We verified the published final checkout independently. All 391 files in
the source, tests, build tools, targets and solution matched the tested
checkout after line-ending normalization. For this second build we used
the OpenSSL and bcrypt outputs built from the identical sources in the
comparison checkout. The fresh Rust and Release builds and the ordinary
rendering checks passed.

This host required a shorter process PATH so MSBuild could find Windows
PowerShell. Its nested shell also failed to resolve `Get-FileHash`. We
included the Windows PowerShell system modules in the process module path
and ran the terminal build script directly before building the solution.
The same explicit step can be used before the archived comparison build.

For the archived comparison, check out
`4d525f54cacf9db53b2149ea39784bc3e32f926b` and follow the
[original instructions](https://github.com/TabTty/TabTty/blob/4d525f54cacf9db53b2149ea39784bc3e32f926b/docs/specification/wpf-rendering-validation.md#reproduce-on-windows).
Use a new output directory for each attempt. The comparison returns 2 and
reports `NOT RUN` when the required desktop is unavailable. It returns 1
for failed or incomplete trials. To verify the saved measurements offline,
run the following from the comparison checkout. Set `$final` to the path
of the checkout containing this report.

```powershell
$evidence = Join-Path $final 'docs/specification/evidence/wpf-20261217'
New-Item -ItemType Directory -Force artifacts | Out-Null
foreach ($run in 'abi49','first','repeat') {
    node tests/fixtures/summarize-rendering.cjs "$evidence/$run/trials.json" "artifacts/$run.md"
    $expected = if ($run -eq 'first') { 1 } else { 0 }
    if ($LASTEXITCODE -ne $expected) { throw $run }
}
```

For the final package, run these commands in a clean checkout of the
[final source](https://github.com/TabTty/TabTty/tree/cef8a9fc5e01903e23478b0f0d45f9cc6276f2c6).

```powershell
./eng/Prepare-Native.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File ./eng/Build-TerminalCore.ps1 -Configuration Release
if ($LASTEXITCODE) { throw 'Rust bundle verification failed' }
dotnet build TabTty.slnx -c Release
$release = 'artifacts/TabTty-win-x64'
./eng/Publish.ps1 -OutputDirectory $release
$dist = (Resolve-Path $release).Path
Get-ChildItem $dist -Recurse -File -Force | Sort-Object FullName | ForEach-Object {
    (Get-FileHash -LiteralPath $_.FullName).Hash + ' ' + [IO.Path]::GetRelativePath($dist, $_.FullName)
} | Set-Content artifacts/distribution-hashes.txt -Encoding utf8
Expand-Archive "$dist.zip" artifacts/extracted
$package = 'artifacts/extracted/TabTty-win-x64'
pwsh -NoProfile -File ./eng/Test-SessionPackage.ps1 -Distribution $package -EvidenceDirectory artifacts
if ($LASTEXITCODE) { throw 'Package verification failed' }
$runner = 'artifacts/runner'
Copy-Item tests/TabTty.App.Tests/bin/Release/net10.0-windows $runner -Recurse
foreach ($name in 'TabTty.dll','TabTty.Core.dll','ja/TabTty.resources.dll','ja/TabTty.Core.resources.dll',
                  'libcrypto-3-x64.dll','TabTty.Native.dll','tabtty_terminal.dll') {
    Copy-Item -LiteralPath "$package/$name" -Destination "$runner/$name" -Force
    if ((Get-FileHash "$package/$name").Hash -ne (Get-FileHash "$runner/$name").Hash) { throw $name }
}
$product = "$runner/TabTty.App.Tests.dll"
dotnet $product --render-check
if ($LASTEXITCODE) { throw 'Rendering checks failed' }
New-Item -ItemType Directory -Path artifacts/interop-ssh,artifacts/performance -Force | Out-Null
Copy-Item tests/fixtures/prepare-ssh-peer.cjs artifacts/interop-ssh
Push-Location artifacts/interop-ssh
npm install --ignore-scripts --save-exact ssh2@1.17.0
node prepare-ssh-peer.cjs
node -e "require('node:fs').writeFileSync('fixture_host',require('ssh2').utils.generateKeyPairSync('ed25519').private,{flag:'wx'})"
Pop-Location
foreach ($n in 1..6) {
    dotnet $product --background-memory $n "artifacts/memory-$n.json"
    if ($LASTEXITCODE) { throw "Memory run $n" }
}
foreach ($mode in 'equal','one-busy') {
    pwsh -NoProfile -File ./eng/Test-ArchitectureWorkload.ps1 -Distribution $mode -Seconds 1800 -TestAssembly $product
    if ($LASTEXITCODE) { throw "Workload $mode" }
}
```

The local run used cached JavaScript sources for the SSH peer at the same
version and a new disposable fixture key. Keep keys and captures local.
The JSON reports identify the packaged application DLL in `packageSha256`.
The ZIP has its own digest above. Keep each JSON file alongside its
`.counts` and `.counts.inputs` files for the per-session payload and
input checks. To check the packaged reports offline,
run from the final checkout containing this document.

```powershell
. ./eng/Assert-ArchitectureLoad.ps1
foreach ($mode in 'equal','one-busy') {
    $report = "docs/specification/evidence/wpf-20261217/package/$mode.json"
    Assert-ArchitectureLoad -Report $report -Distribution $mode -Seconds 1800
}
```
