# Shared by the live runner and the offline evidence check.
function Assert-ArchitectureLoad {
    param(
        [Parameter(Mandatory)][string]$Report,
        [Parameter(Mandatory)][ValidateSet('equal','one-busy')][string]$Distribution,
        [ValidateRange(3,1800)][int]$Seconds = 1800
    )
    $data = Get-Content -LiteralPath $Report -Raw | ConvertFrom-Json
    function Assert-Measurement($Value, [string]$Name) {
        if (($Value -isnot [double] -and $Value -isnot [long] -and $Value -isnot [int] -and $Value -isnot [decimal]) -or
            [double]::IsNaN($Value) -or [double]::IsInfinity($Value) -or $Value -le 0) {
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
    if ($data.sessionBackend -cne 'rust' -or $data.completed -isnot [bool] -or !$data.completed -or
        $null -ne $data.failurePhase -or $null -ne $data.failureMessage) {
        throw "Incomplete workload or unexpected session backend. Expected rust."
    }
    if ($data.windows -ne 2 -or $data.sessions -ne 20) { throw 'Expected two windows with twenty sessions.' }
    foreach ($flag in 'rawComplete','pressureVerified','transferStorageReleased') {
        if ($data.$flag -isnot [bool] -or !$data.$flag) { throw "Missing or failed evidence: $flag." }
    }
    if ($data.disconnects -isnot [array] -or $data.disconnects.Count -ne 0 -or
        $data.disconnectSamples -ne 20 -or $data.pressureStopSamples -ne 20 -or
        $null -eq $data.transferStorageBefore -or $data.transferStorageBefore -ne $data.transferStorageAfter -or
        $data.transferStoragePeak -le $data.transferStorageBefore) {
        throw 'Invalid disconnect, pressure or storage release evidence.'
    }
    if ($data.savedRecordings -ne 20 -or $data.textLogs -ne 20 -or $data.terminalLogs -ne 20 -or
        $data.rawLogs.Count -ne 20 -or $data.finalReceived.Count -ne 20 -or $data.pressureReceived.Count -ne 20) {
        throw 'Missing final recording evidence.'
    }
    foreach ($index in 0..19) {
        $file = $data.rawLogs[$index]
        $received = $data.finalReceived[$index]
        $pressure = $data.pressureReceived[$index]
        if ($received -isnot [long] -or $pressure -isnot [long] -or
            $file.CycleMatches -isnot [bool] -or !$file.CycleMatches -or $pressure -lt 65536 -or
            $file.pressureRecorded -lt $pressure -or $file.Bytes -ne $received -or
            $file.Bytes -ne ($file.baselineBytes + $file.pressureRecorded)) {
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
        if ($data.menuCheckAvailable -isnot [bool] -or !$data.menuCheckAvailable -or $data.interactions -ne $scheduled -or
            $data.interactionTiming.Count -ne $scheduled) { throw 'Incomplete interaction schedule.' }
        $start = Read-UtcTime $data.measurementStartUtc
        $previous = $null
        $operations = 'switch','menu','input'
        for ($i = 0; $i -lt $scheduled; $i++) {
            $sample = $data.interactionTiming[$i]
            $submitted = Read-UtcTime $sample.SubmittedUtc
            $callback = Read-UtcTime $sample.CallbackUtc
            # One operation is due every three seconds. Allow small drift
            # between the wall clock and Stopwatch, never a collapsed schedule.
            $due = $start.AddSeconds(3 * $i)
            $lag = ($submitted - $due).TotalMilliseconds
            Assert-Measurement $sample.TotalMs "interaction $i"
            # Allow for one Windows clock tick between UTC and monotonic measurements.
            if (($callback - $due).TotalMilliseconds -gt $sample.TotalMs + 16) {
                throw "Reported latency excludes dispatcher wait at sample $i."
            }
            if ($lag -lt -100 -or $lag -ge 3000 -or ($null -ne $previous -and $submitted -le $previous) -or
                $callback -lt $submitted -or $callback -gt $start.AddSeconds($data.actualSeconds + 0.1)) {
                throw "Invalid interaction timing at sample $i."
            }
            $previous = $callback
            if ($sample.Sample -ne $i -or $sample.Operation -ne $operations[$i % 3]) { throw "Invalid interaction $i." }
        }
        foreach ($operation in $operations) {
            $name = if ($operation -eq 'switch') { 'tabSwitchP95Ms' } else { $operation + 'P95Ms' }
            Assert-Measurement $data.$name $name
            $samplesForKind = @($data.interactionTiming | Where-Object Operation -eq $operation | Sort-Object TotalMs)
            $index = [math]::Ceiling($samplesForKind.Count * 0.95) - 1
            if ($samplesForKind[$index].TotalMs -ne $data.$name) { throw "Inconsistent $name." }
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
    if (!$data.completed -or $data.distribution -ne $Distribution -or $data.duration -ne $Seconds -or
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
        if ($null -eq $bytes -or $bytes -lt 0 -or $bytes -gt $sent[$i] -or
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
