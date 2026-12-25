param(
    [Parameter(Mandatory)][string]$WorkloadDirectory,
    [ValidateRange(9,1800)][int]$Seconds = 1800
)

# Exercise the same gate as the live runner, without changing its reports.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/Assert-ArchitectureLoad.ps1"

# Each call runs one case. The preparation block gets a fresh $data, its
# second interaction ($second) and disposable receipt files next to $report.
function Test-GuardCase([string]$Name, [ValidateSet('Accept','Reject')][string]$Expected, [scriptblock]$Prepare) {
    foreach ($suffix in '.counts','.counts.inputs') {
        Copy-Item -LiteralPath ($path + $suffix) -Destination ($report + $suffix) -Force
    }
    $data = $original | ConvertFrom-Json
    $second = $data.interactionTiming[1]
    & $Prepare
    $data | ConvertTo-Json -Depth 20 -Compress | Set-Content -LiteralPath $report -Encoding UTF8
    try { Assert-ArchitectureLoad -Report $report -Distribution $kind -Seconds $Seconds }
    catch {
        if ($Expected -ne 'Reject') { throw }
        "PASS $kind rejected $Name ($_)"
        return
    }
    if ($Expected -ne 'Accept') { throw "Invalid $kind report was accepted ($Name)." }
    "PASS $kind $Name"
}

function Set-GuardClockDrift($Data, [int]$DriftMs) {
    # Spread wall-clock drift over the run without changing any elapsed readings.
    $start = [datetimeoffset]$Data.measurementStartUtc
    foreach ($sample in $Data.interactionTiming) {
        $offset = [long]($DriftMs * [TimeSpan]::TicksPerMillisecond * $sample.Sample / ($Data.interactions - 1))
        $sample.SubmittedUtc = $start.AddTicks($sample.SubmittedElapsedTicks + $offset)
        $sample.CallbackUtc = $start.AddTicks($sample.CallbackElapsedTicks + $offset)
    }
    foreach ($tab in $Data.tabSwitchTiming) {
        $tab.SubmittedUtc = $Data.interactionTiming[$tab.Sample].SubmittedUtc
        $tab.CallbackUtc = $Data.interactionTiming[$tab.Sample].CallbackUtc
    }
}

function Set-GuardShortSchedule($Data) {
    # Start with 20 fixed 10 ms interactions. A single outlier still
    # leaves the overall p95 at 10 ms in a 60-second run.
    $ms = [TimeSpan]::TicksPerMillisecond
    foreach ($sample in $Data.interactionTiming) {
        $due = $sample.Sample * 3 * [TimeSpan]::TicksPerSecond
        $sample.SubmittedElapsedTicks = $due + $ms
        $sample.CallbackElapsedTicks = $due + 2 * $ms
        $sample.CompletedElapsedTicks = $due + 10 * $ms
        $sample.TotalMs = 10
    }
    foreach ($tab in $Data.tabSwitchTiming) {
        $callback = $Data.interactionTiming[$tab.Sample].CallbackElapsedTicks
        $tab.SelectionElapsedTicks = $callback + $ms
        $tab.LayoutElapsedTicks = $callback + 2 * $ms
        $tab.DelayBeforeSubmissionMs = $tab.DispatchWaitMs = $tab.SelectionMs = $tab.LayoutMs = 1
        $tab.TotalMs = 10
    }
    $Data.localP95Ms = $Data.localMaxMs = $Data.inputP95Ms = $Data.menuP95Ms = 10
    $Data.tabSwitchP95Ms = $Data.tabSwitchMaxMs = 10
    $Data.tabSwitchOver100Ms = 0
}

function Set-GuardAdjacentUtc($Data) {
    Set-GuardShortSchedule $Data
    # The input finishes before the next switch. Its callback and the
    # switch submission are 1.1 ms apart but share a UTC clock tick.
    $key = $Data.interactionTiming[2]
    $key.CallbackElapsedTicks = [TimeSpan]::FromMilliseconds(8999).Ticks
    $key.CompletedElapsedTicks = [TimeSpan]::FromMilliseconds(8999.2).Ticks
    $key.TotalMs = $Data.inputP95Ms = $Data.localMaxMs = 2999.2
    $next = $Data.interactionTiming[3]
    $next.SubmittedElapsedTicks = [TimeSpan]::FromMilliseconds(9000.1).Ticks
    $Data.tabSwitchTiming[1].DelayBeforeSubmissionMs = 0.1
    $Data.tabSwitchTiming[1].DispatchWaitMs = 1.9
    Set-GuardClockDrift $Data 0
    $key.CallbackUtc = ([datetimeoffset]$Data.measurementStartUtc).AddSeconds(9)
    $next.SubmittedUtc = $Data.tabSwitchTiming[1].SubmittedUtc = $key.CallbackUtc
}

function Set-GuardRawPressure($Data, [long]$Received) {
    $Data.rawLogs[0].pressureRecorded = 65536
    $Data.rawLogs[0].Bytes = $Data.rawLogs[0].baselineBytes + 65536
    $Data.finalReceived[0] = $Data.rawLogs[0].Bytes
    $Data.pressureReceived[0] = $Received
}

function Set-GuardLayoutReturn($Data, [long]$ReturnTicks) {
    # Rendering may precede the return from UpdateLayout, but the next submission cannot.
    $tab = $Data.tabSwitchTiming[0]
    $tab.SelectionElapsedTicks = $Data.interactionTiming[0].CallbackElapsedTicks
    $tab.SelectionMs = 0
    $tab.LayoutElapsedTicks = $ReturnTicks
    $tab.LayoutMs = [TimeSpan]::FromTicks($ReturnTicks - $tab.SelectionElapsedTicks).TotalMilliseconds
}

$temporary = Join-Path ([IO.Path]::GetTempPath()) ("tabtty-guard-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $temporary | Out-Null
$report = Join-Path $temporary 'report.json'
try {
    foreach ($kind in 'equal','one-busy') {
        $source = @(Get-ChildItem -LiteralPath $WorkloadDirectory -Filter "architecture-$kind-$Seconds-*.json")
        if ($source.Count -ne 1) { throw "Expected one $Seconds-second $kind report." }
        $path = $source[0].FullName
        $original = Get-Content -LiteralPath $path -Raw
        # Losing a fast switch can leave the reported percentiles unchanged.
        $fastestSwitch = (($original | ConvertFrom-Json).tabSwitchTiming | Sort-Object TotalMs | Select-Object -First 1).Sample

        Test-GuardCase 'baseline' Accept { }
        Test-GuardCase 'clock-drift' Accept { Set-GuardClockDrift $data 25 }
        Test-GuardCase 'clock-skew' Reject { Set-GuardClockDrift $data 1000 }
        if ($Seconds -eq 60) {
            Test-GuardCase 'adjacent-utc-equal' Accept { Set-GuardAdjacentUtc $data }
            Test-GuardCase 'adjacent-utc-reversed' Reject {
                Set-GuardAdjacentUtc $data
                $key = $data.interactionTiming[2]
                $key.CallbackUtc = $key.CallbackUtc.AddTicks(1)
            }
            Test-GuardCase 'adjacent-utc-overlap' Reject {
                Set-GuardAdjacentUtc $data
                $key = $data.interactionTiming[2]
                $key.CompletedElapsedTicks = [TimeSpan]::FromMilliseconds(9000.2).Ticks
                $key.TotalMs = $data.inputP95Ms = $data.localMaxMs = 3000.2
            }
            Test-GuardCase 'boundary-menu' Accept {
                Set-GuardShortSchedule $data
                $menu = $data.interactionTiming[19]
                $menu.SubmittedElapsedTicks = [TimeSpan]::FromMilliseconds(59980).Ticks
                $menu.CallbackElapsedTicks = [TimeSpan]::FromMilliseconds(59985).Ticks
                $menu.CompletedElapsedTicks = [TimeSpan]::FromMilliseconds(59990).Ticks
                $menu.TotalMs = $data.localMaxMs = $data.menuP95Ms = 2990
                Set-GuardClockDrift $data 25
            }
            Test-GuardCase 'boundary-menu-late' Reject {
                Set-GuardShortSchedule $data
                $menu = $data.interactionTiming[19]
                $boundary = [TimeSpan]::FromSeconds(60).Ticks
                $menu.SubmittedElapsedTicks = $menu.CallbackElapsedTicks = $menu.CompletedElapsedTicks = $boundary
                $menu.TotalMs = $data.localMaxMs = $data.menuP95Ms = 3000
                Set-GuardClockDrift $data -25
            }
        }
        Test-GuardCase 'peakState' Reject { $data.peakState = 4GB + 1 }
        Test-GuardCase 'peakReceive' Reject { $data.peakReceive = 128MB + 1 }
        Test-GuardCase 'peakLogs' Reject { $data.peakLogs = 256MB + 1 }
        Test-GuardCase 'peakAi' Reject { $data.peakAi = 60MB + 1 }
        Test-GuardCase 'transferStoragePeak' Reject { $data.transferStoragePeak = 32MB + 1 }
        Test-GuardCase 'operation-empty' Reject { $data.interactionTiming[$fastestSwitch].Operation = @() }
        Test-GuardCase 'operation-boolean' Reject { $data.interactionTiming[$fastestSwitch].Operation = $true }
        Test-GuardCase 'backend-boolean' Reject { $data.sessionBackend = $true }
        Test-GuardCase 'distribution-empty' Reject { $data.distribution = @() }
        Test-GuardCase 'raw-mismatch' Reject { $data.rawLogs[0].CycleMatches = $false }
        Test-GuardCase 'raw-flag' Reject { $data.rawComplete = $false }
        Test-GuardCase 'no-text' Reject { $data.textLogs = 0 }
        Test-GuardCase 'no-terminal' Reject { $data.terminalLogs = 0 }
        Test-GuardCase 'disconnect' Reject { $data.disconnects = @('unexpected') }
        Test-GuardCase 'pressure' Reject { $data.pressureVerified = $false }
        Test-GuardCase 'storage' Reject { $data.transferStorageReleased = $false }
        Test-GuardCase 'held-empty' Reject { $data.heldTransferBytes = 0 }
        Test-GuardCase 'held-short' Reject { $data.heldTransferBytes = 32767 }
        Test-GuardCase 'pressure-missing' Reject { $data.pressureSent = @() }
        Test-GuardCase 'pressure-short' Reject { $data.pressureSent[19] = 65535 }
        Test-GuardCase 'pressure-string' Reject { $data.pressureSent[19] = '9000' }
        Test-GuardCase 'pressure-minimum' Accept { $data.pressureSent[19] = 65536 }
        Test-GuardCase 'no-transfers' Reject { $data.transfers = $data.transferBytes = 0 }
        Test-GuardCase 'transfer-size' Reject { $data.transferBytes-- }
        Test-GuardCase 'no-pastes' Reject { $data.pastes = 0 }
        Test-GuardCase 'no-stops' Reject { $data.stops = 0 }
        Test-GuardCase 'readers-missing' Reject { $data.PSObject.Properties.Remove('acceptedReads') }
        Test-GuardCase 'readers-first' Reject { $data.acceptedReads[0] = 0 }
        Test-GuardCase 'readers-second' Reject { $data.acceptedReads[1] = 0 }
        Test-GuardCase 'raw-tail' Reject {
            $data.rawLogs[0].Bytes--
            $data.rawLogs[0].pressureRecorded--
        }
        Test-GuardCase 'raw-exact' Accept { Set-GuardRawPressure $data 65536 }
        Test-GuardCase 'raw-minimum' Reject { Set-GuardRawPressure $data 65537 }
        Test-GuardCase 'raw-short-string' Reject {
            # The final count agrees with the short file. Only the
            # independent pressure sample exposes the missing bytes.
            $data.rawLogs[0].pressureRecorded = '9000'
            $data.rawLogs[0].Bytes = $data.rawLogs[0].baselineBytes + 9000
            $data.finalReceived[0] = $data.rawLogs[0].Bytes
            $data.pressureReceived[0] = 65536
        }
        Test-GuardCase 'raw-bytes-boolean' Reject { $data.rawLogs[0].Bytes = $true }
        Test-GuardCase 'no-final-counts' Reject { $data.PSObject.Properties.Remove('finalReceived') }
        Test-GuardCase 'unsaved' Reject { $data.savedRecordings = 19 }
        Test-GuardCase 'sample-count' Reject { $data.disconnectSamples = 19 }
        Test-GuardCase 'one-window' Reject { $data.windows = 1 }
        Test-GuardCase 'measured-bytes-string' Reject { $data.measuredBytes[0] = [string]$data.measuredBytes[0] }
        Test-GuardCase 'producer-string' Reject {
            $sent = Get-Content -LiteralPath "$report.counts" -Raw | ConvertFrom-Json
            $sent[0] = [string]$sent[0]
            $sent | ConvertTo-Json -Compress | Set-Content -LiteralPath "$report.counts" -Encoding UTF8
        }
        Test-GuardCase 'input-boolean' Reject {
            $inputs = Get-Content -LiteralPath "$report.counts.inputs" -Raw | ConvertFrom-Json
            $inputs[$data.transferIndex] = $true
            $inputs | ConvertTo-Json -Compress | Set-Content -LiteralPath "$report.counts.inputs" -Encoding UTF8
        }
        Test-GuardCase 'saved-boolean' Reject { $data.savedRecordings = $true }
        Test-GuardCase 'storage-boolean' Reject {
            $data.transferStorageBefore = $true
            $data.transferStorageAfter = 2
        }
        Test-GuardCase 'sample-boolean' Reject { $data.interactionTiming[2].Sample = $true }
        Test-GuardCase 'switch-boolean' Reject { $data.tabSwitchTiming[0].Sample = $false }
        Test-GuardCase 'no-cpu' Reject { $data.PSObject.Properties.Remove('appCpuSeconds') }
        Test-GuardCase 'same-time' Reject {
            foreach ($sample in $data.interactionTiming) {
                $sample.SubmittedUtc = $sample.CallbackUtc = $data.measurementStartUtc
            }
        }
        Test-GuardCase 'reverse' Reject { $second.CallbackUtc = $data.measurementStartUtc }
        Test-GuardCase 'late-callback' Reject {
            $second.CallbackUtc = ([datetimeoffset]$second.SubmittedUtc).AddMilliseconds($second.TotalMs + 500)
        }
        Test-GuardCase 'shifted' Reject {
            $data.measurementStartUtc = ([datetimeoffset]$data.measurementStartUtc).AddSeconds(-60)
        }
        Test-GuardCase 'utc-jump' Reject {
            $second.SubmittedUtc = ([datetimeoffset]$second.SubmittedUtc).AddMilliseconds(50)
            $second.CallbackUtc = ([datetimeoffset]$second.CallbackUtc).AddMilliseconds(50)
        }
        Test-GuardCase 'no-callback-ticks' Reject { $second.PSObject.Properties.Remove('CallbackElapsedTicks') }
        Test-GuardCase 'early' Reject { $second.SubmittedElapsedTicks = 3 * [TimeSpan]::TicksPerSecond - 1 }
        Test-GuardCase 'omitted-wait' Reject { $second.CallbackElapsedTicks = $second.CompletedElapsedTicks + 1 }
        Test-GuardCase 'short-total' Reject { $second.CompletedElapsedTicks++ }
        Test-GuardCase 'switch-wait' Reject { $data.tabSwitchTiming[0].DispatchWaitMs++ }
        Test-GuardCase 'negative-selection' Reject { $data.tabSwitchTiming[0].SelectionMs = -1 }
        Test-GuardCase 'selection-duration' Reject { $data.tabSwitchTiming[0].SelectionMs += 1000 }
        Test-GuardCase 'layout-duration' Reject { $data.tabSwitchTiming[0].LayoutMs += 1000 }
        Test-GuardCase 'paint-during-layout' Accept {
            Set-GuardLayoutReturn $data ($data.interactionTiming[0].CompletedElapsedTicks + 1)
        }
        Test-GuardCase 'layout-overlap' Reject { Set-GuardLayoutReturn $data ($second.SubmittedElapsedTicks + 1) }
        Test-GuardCase 'switch-maximum' Reject { $data.tabSwitchMaxMs++ }
        Test-GuardCase 'switch-tail' Reject { $data.tabSwitchOver100Ms++ }
    }
}
finally {
    foreach ($file in $report,"$report.counts","$report.counts.inputs") {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    }
    [IO.Directory]::Delete($temporary)
}
