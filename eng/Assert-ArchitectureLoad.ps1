# Shared by the live runner and the offline evidence check.
function Assert-ArchitectureLoad {
    param(
        [Parameter(Mandatory)][string]$Report,
        [Parameter(Mandatory)][ValidateSet('equal','one-busy')][string]$Distribution,
        [ValidateRange(3,1800)][int]$Seconds = 1800
    )
    $data = Get-Content -LiteralPath $Report -Raw | ConvertFrom-Json
    function Assert-Measurement($Value, [string]$Name, [switch]$AllowZero) {
        if (($Value -isnot [double] -and $Value -isnot [long] -and $Value -isnot [int] -and $Value -isnot [decimal]) -or
            [double]::IsNaN($Value) -or [double]::IsInfinity($Value) -or $Value -lt 0 -or
            (!$AllowZero -and $Value -eq 0)) {
            throw "Missing or invalid measurement: $Name."
        }
    }
    function Assert-Latency([string]$Name, [int]$Limit, $Values, [int]$Count) {
        $p95 = $data.($Name + 'P95Ms')
        $max = $data.($Name + 'MaxMs')
        $passed = $data.($Name + 'TargetPassed')
        Assert-Measurement $p95 "$Name p95"
        Assert-Measurement $max "$Name maximum"
        if ($Count -lt 1 -or $Values.Count -ne $Count -or $passed -isnot [bool] -or !$passed -or $p95 -gt $Limit) {
            throw "Timing targets missed or incomplete: $Name."
        }
        foreach ($value in $Values) { Assert-Measurement $value "$Name sample" }
        $sorted = @($Values | Sort-Object)
        if ($sorted[[math]::Ceiling($Count * 0.95) - 1] -ne $p95 -or $sorted[-1] -ne $max) {
            throw "Timing summary differs from samples: $Name."
        }
    }
    function Read-UtcTime($Value) {
        if ($Value -is [datetime]) {
            if ($Value.Kind -eq [DateTimeKind]::Unspecified) { throw 'Missing interaction time zone.' }
            return $Value.ToUniversalTime()
        }
        if ($Value -isnot [string] -or $Value -notmatch '(Z|[+-]\d{2}:\d{2})$') {
            throw 'Missing or invalid interaction timestamp.'
        }
        return [DateTimeOffset]::Parse($Value, [Globalization.CultureInfo]::InvariantCulture).UtcDateTime
    }
    if ($data.sessionBackend -isnot [string] -or $data.sessionBackend -cne 'rust' -or
        $data.completed -isnot [bool] -or !$data.completed -or $null -ne $data.failurePhase -or $null -ne $data.failureMessage) {
        throw "Incomplete workload or unexpected session backend. Expected rust."
    }
    # PowerShell can compare strings lexically or convert a nonzero count to $true.
    # Require the runner's integer counters before comparing or adding them.
    foreach ($name in 'windows','sessions','duration','transferIndex','inputSamples','disconnectSamples',
                      'pressureStopSamples','savedRecordings','textLogs','terminalLogs',
                      'transferStorageBefore','transferStorageAfter','transferStoragePeak') {
        if ($data.$name -isnot [long] -or $data.$name -lt 0) { throw "Missing or invalid counter: $name." }
    }
    if ($data.windows -ne 2 -or $data.sessions -ne 20) { throw 'Expected two windows with twenty sessions.' }
    foreach ($flag in 'rawComplete','pressureVerified','transferStorageReleased') {
        if ($data.$flag -isnot [bool] -or !$data.$flag) { throw "Missing or failed evidence: $flag." }
    }
    foreach ($name in 'transfers','pastes','stops') {
        if ($data.$name -isnot [long] -or $data.$name -lt 1) { throw "Missing workload activity: $name." }
    }
    # Each completed transfer uploads and downloads the same 262,145-byte fixture.
    if ($data.transferBytes -isnot [long] -or $data.transferBytes -ne $data.transfers * 2 * 262145) {
        throw 'Inconsistent SFTP transfer byte count.'
    }
    if ($data.acceptedReads -isnot [array] -or $data.acceptedReads.Count -ne 2) {
        throw 'Expected read counts for both history peers.'
    }
    foreach ($count in $data.acceptedReads) {
        if ($count -isnot [long] -or $count -lt 1) { throw 'Missing accepted history reads.' }
    }
    # The peer must hold one full SFTP WRITE while all 20 producers run.
    if ($data.heldTransferBytes -isnot [long] -or $data.heldTransferBytes -ne 32KB -or
        $data.pressureSent -isnot [array] -or $data.pressureSent.Count -ne 20) {
        throw 'Missing or invalid held WRITE or pressure producer counts.'
    }
    if ($data.disconnects -isnot [array] -or $data.disconnects.Count -ne 0 -or
        $data.disconnectSamples -ne 20 -or $data.pressureStopSamples -ne 20 -or
        $data.transferStorageBefore -ne $data.transferStorageAfter -or
        $data.transferStoragePeak -le $data.transferStorageBefore) {
        throw 'Invalid disconnect, pressure or storage release evidence.'
    }
    if ($data.savedRecordings -ne 20 -or $data.textLogs -ne 20 -or $data.terminalLogs -ne 20 -or
        $data.rawLogs.Count -ne 20 -or $data.finalReceived.Count -ne 20 -or $data.pressureReceived.Count -ne 20) {
        throw 'Missing final recording evidence.'
    }
    foreach ($index in 0..19) {
        # Producer and receiver counts are sampled independently.
        if ($data.pressureSent[$index] -isnot [long] -or $data.pressureSent[$index] -lt 65536) {
            throw "Invalid pressure producer count on session $index."
        }
        $file = $data.rawLogs[$index]
        $received = $data.finalReceived[$index]
        $pressure = $data.pressureReceived[$index]
        if ($received -isnot [long] -or $pressure -isnot [long] -or
            $file.Bytes -isnot [long] -or $file.baselineBytes -isnot [long] -or $file.pressureRecorded -isnot [long] -or
            $file.CycleMatches -isnot [bool] -or !$file.CycleMatches -or $pressure -lt 65536 -or
            $file.Bytes -ne $received -or $file.baselineBytes -lt 0 -or $file.Bytes -lt $file.baselineBytes -or
            $file.pressureRecorded -ne ($file.Bytes - $file.baselineBytes) -or $file.pressureRecorded -lt $pressure) {
            throw "Invalid Raw cycle or payload length on session $index."
        }
    }
    foreach ($name in 'appCpuSeconds','actualSeconds','throughputBytesPerSecond','peakState','peakReceive','peakAi',
                       'peakLogs','peakPrivate','peakWorkingSet','transferStoragePeak') {
        Assert-Measurement $data.$name $name
    }
    # These limits apply to reservations, independently of process memory.
    $limits = @{ peakState=4GB; peakReceive=128MB; peakLogs=256MB; peakAi=60MB; transferStoragePeak=32MB }
    foreach ($name in $limits.Keys) {
        if ($data.$name -gt $limits[$name]) { throw "Reservation limit exceeded: $name." }
    }
    $scheduled = [int][math]::Floor($Seconds / 3)
    if ($scheduled -ge 3) {
        if ($data.menuCheckAvailable -isnot [bool] -or !$data.menuCheckAvailable -or
            $data.interactions -isnot [long] -or $data.interactions -ne $scheduled -or
            $data.interactionTiming.Count -ne $scheduled -or
            $data.tabSwitchTiming.Count -ne [math]::Ceiling($scheduled / 3)) { throw 'Incomplete interaction schedule.' }
        $start = Read-UtcTime $data.measurementStartUtc
        $previousCallback = $start
        $previousOffset = 0L
        $previousEndTicks = 0L
        $endTicks = [long]($data.actualSeconds * [TimeSpan]::TicksPerSecond)
        $clockTick = 16 * [TimeSpan]::TicksPerMillisecond
        $utcMargin = 100 * [TimeSpan]::TicksPerMillisecond
        $operations = 'switch','menu','input'
        for ($i = 0; $i -lt $scheduled; $i++) {
            $sample = $data.interactionTiming[$i]
            $submitted = Read-UtcTime $sample.SubmittedUtc
            $callback = Read-UtcTime $sample.CallbackUtc
            # Reconstruct the fixed schedule on the same clock as local acceptance.
            $due = [TimeSpan]::FromSeconds(3 * $i)
            $sentTicks = $sample.SubmittedElapsedTicks
            $callbackTicks = $sample.CallbackElapsedTicks
            $completedTicks = $sample.CompletedElapsedTicks
            Assert-Measurement $sample.TotalMs "interaction $i"
            if ($sentTicks -isnot [long] -or $callbackTicks -isnot [long] -or $completedTicks -isnot [long] -or
                $sentTicks -lt $due.Ticks -or $sentTicks -ge $due.Ticks + 3 * [TimeSpan]::TicksPerSecond -or
                $sentTicks -lt $previousEndTicks -or $callbackTicks -lt $sentTicks -or
                $completedTicks -lt $callbackTicks -or $completedTicks -gt $endTicks -or
                $sample.TotalMs -ne [TimeSpan]::FromTicks($completedTicks - $due.Ticks).TotalMilliseconds) {
                throw "Invalid elapsed interaction timing at sample $i."
            }
            # UTC can repeat within a Windows clock tick but must never go backwards.
            # Consecutive intervals must agree within one tick.
            # Bound accumulated drift throughout the run. Only the stopwatch
            # determines whether submission fell inside its three-second slot.
            $submittedOffset = ($submitted - $start).Ticks - $sentTicks
            $callbackOffset = ($callback - $start).Ticks - $callbackTicks
            if ([math]::Abs($submittedOffset - $previousOffset) -gt $clockTick -or
                [math]::Abs($callbackOffset - $submittedOffset) -gt $clockTick -or
                [math]::Abs($submittedOffset) -gt $utcMargin -or [math]::Abs($callbackOffset) -gt $utcMargin -or
                $submitted -lt $previousCallback -or $callback -lt $submitted) {
                throw "Invalid UTC interaction timing at sample $i."
            }
            $previousCallback = $callback
            $previousOffset = $callbackOffset
            $previousEndTicks = $completedTicks
            if ($sample.Sample -isnot [long] -or $sample.Sample -ne $i -or
                $sample.Operation -isnot [string] -or $sample.Operation -ne $operations[$i % 3]) {
                throw "Invalid interaction $i."
            }
            if ($sample.Operation -eq 'switch') {
                $tab = $data.tabSwitchTiming[$i / 3]
                Assert-Measurement $tab.TotalMs "switch $i total"
                foreach ($field in 'DelayBeforeSubmissionMs','DispatchWaitMs','SelectionMs','LayoutMs','GcPauseMs') {
                    Assert-Measurement $tab.$field "switch $i $field" -AllowZero
                }
                $selectionTicks = $tab.SelectionElapsedTicks
                $layoutTicks = $tab.LayoutElapsedTicks
                if ($tab.Sample -isnot [long] -or $tab.Sample -ne $i -or $tab.TotalMs -ne $sample.TotalMs -or
                    (Read-UtcTime $tab.SubmittedUtc) -ne $submitted -or (Read-UtcTime $tab.CallbackUtc) -ne $callback -or
                    $tab.DelayBeforeSubmissionMs -ne [TimeSpan]::FromTicks($sentTicks - $due.Ticks).TotalMilliseconds -or
                    $tab.DispatchWaitMs -ne [TimeSpan]::FromTicks($callbackTicks - $sentTicks).TotalMilliseconds -or
                    $selectionTicks -isnot [long] -or $layoutTicks -isnot [long] -or
                    $selectionTicks -lt $callbackTicks -or $layoutTicks -lt $selectionTicks -or $layoutTicks -gt $endTicks -or
                    $tab.SelectionMs -ne [TimeSpan]::FromTicks($selectionTicks - $callbackTicks).TotalMilliseconds -or
                    $tab.LayoutMs -ne [TimeSpan]::FromTicks($layoutTicks - $selectionTicks).TotalMilliseconds) {
                    throw "Inconsistent tab switch timing at sample $i."
                }
                # Rendering can occur during layout. The next submission waits for both.
                $previousEndTicks = [math]::Max($completedTicks, $layoutTicks)
            }
        }
        foreach ($operation in $operations) {
            $name = if ($operation -eq 'switch') { 'tabSwitchP95Ms' } else { $operation + 'P95Ms' }
            Assert-Measurement $data.$name $name
            $samplesForKind = @($data.interactionTiming | Where-Object Operation -eq $operation | Sort-Object TotalMs)
            $index = [math]::Ceiling($samplesForKind.Count * 0.95) - 1
            if ($samplesForKind[$index].TotalMs -ne $data.$name) { throw "Inconsistent $name." }
            if ($operation -eq 'switch') {
                Assert-Measurement $data.tabSwitchMaxMs 'switch maximum'
                if ($data.tabSwitchMaxMs -ne $samplesForKind[-1].TotalMs -or $data.tabSwitchOver100Ms -isnot [long] -or
                    $data.tabSwitchOver100Ms -ne @($samplesForKind | Where-Object TotalMs -gt 100).Count) {
                    throw 'Inconsistent tab switch maximum or count over 100 ms.'
                }
            }
        }
        Assert-Latency local 100 $data.interactionTiming.TotalMs $scheduled
        Assert-Latency stop 250 $data.stopLatencies $data.stops
    }
    Assert-Latency pressureStop 250 $data.pressureStops 20
    Assert-Latency disconnect 250 $data.disconnectLatencies 20
    $sent = Get-Content -LiteralPath "$Report.counts" -Raw | ConvertFrom-Json
    $inputs = Get-Content -LiteralPath "$Report.counts.inputs" -Raw | ConvertFrom-Json
    $shared = if ($Distribution -eq 'one-busy') { 10 } else { 18 }
    $samples = [math]::Floor($Seconds / 9)
    if ($data.distribution -isnot [string] -or $data.distribution -ne $Distribution -or $data.duration -ne $Seconds -or
        $data.actualSeconds -lt $Seconds -or $sent.Count -ne 20 -or $inputs.Count -ne 20 -or
        $data.measuredBytes.Count -ne 20 -or $data.rawLogs.Count -ne 20 -or
        $data.transferIndex -ne $shared -or $data.inputSamples -ne $samples) {
        throw "Incomplete $Distribution measurement or missing shared-channel inputs."
    }
    $total = [long]0
    $produced = [long]0
    foreach ($i in 0..19) {
        $expected = if ($i -eq $shared) { $samples } else { 0 }
        $bytes = $data.measuredBytes[$i]
        if ($bytes -isnot [long] -or $sent[$i] -isnot [long] -or $inputs[$i] -isnot [long] -or
            $bytes -lt 0 -or $bytes -gt $sent[$i] -or
            $data.rawLogs[$i].baselineBytes -ne $sent[$i] -or $inputs[$i] -ne $expected) {
            throw "Invalid payload or shared-channel input count on session $i."
        }
        $total += $bytes
        $produced += $sent[$i]
    }
    # Session payload deltas exclude warm-up, drain and extra pressure. The fixture
    # emits whole chunks (up to 4096 bytes) on a 10 ms timer per active peer.
    $rate = 1048576
    $active = if ($Distribution -eq 'equal') { 20 } else { 1 }
    # Allow one pending chunk and timer tick at each of the two session snapshots.
    # This byte allowance does not grow with the duration of the measurement.
    $allowance = 2 * (4096 * $active + 0.010 * $rate)
    if ([math]::Abs($data.throughputBytesPerSecond - $total / $data.actualSeconds) -gt 0.01 -or
        [math]::Abs($total - $rate * $data.actualSeconds) -gt $allowance) {
        throw "Measured $Distribution receive rate differs from the 1 MiB/s fixture."
    }
    foreach ($i in 0..19) {
        if ($active -eq 1 -and $i -ne $shared) {
            if ($sent[$i] -ne 0 -or $data.measuredBytes[$i] -ne 0) { throw "Unexpected busy peer $i." }
        } elseif ([math]::Abs($sent[$i] - $produced / $active) -gt $allowance / $active -or
                  [math]::Abs($data.measuredBytes[$i] - $total / $active) -gt $allowance / $active) {
            throw "Wrong $Distribution traffic share on session $i."
        }
    }
}
