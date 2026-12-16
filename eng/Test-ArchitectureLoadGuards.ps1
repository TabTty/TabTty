param([Parameter(Mandatory)][string]$WorkloadDirectory)

# Exercise the same gate as the live runner, without changing its reports.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/Assert-ArchitectureLoad.ps1"
$temporary = Join-Path ([IO.Path]::GetTempPath()) ("tabtty-guard-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $temporary | Out-Null
$report = Join-Path $temporary 'report.json'
try {
    foreach ($kind in 'equal','one-busy') {
        $source = @(Get-ChildItem -LiteralPath $WorkloadDirectory -Filter "architecture-$kind-1800-*.json")
        if ($source.Count -ne 1) { throw "Expected one full $kind report." }
        $path = $source[0].FullName
        $original = Get-Content -LiteralPath $path -Raw
        foreach ($suffix in '.counts','.counts.inputs') {
            Copy-Item -LiteralPath ($path + $suffix) -Destination ($report + $suffix) -Force
        }
        foreach ($case in 'baseline','peakState','peakReceive','peakLogs','peakAi','transferStoragePeak',
                          'raw-mismatch','raw-flag','no-text','no-terminal','disconnect','pressure','storage',
                          'raw-tail','raw-minimum','no-final-counts','unsaved','sample-count','one-window',
                          'no-cpu','same-time','reverse','late-callback','shifted') {
            $data = $original | ConvertFrom-Json
            # Historical reports lack independent end counters. Construct a
            # synthetic baseline only on the disposable guard fixture.
            if ($null -eq $data.savedRecordings) { $data | Add-Member savedRecordings 20 }
            if ($null -eq $data.finalReceived) { $data | Add-Member finalReceived @($data.rawLogs.Bytes) }
            $second = $data.interactionTiming[1]
            switch ($case) {
                'peakState' { $data.peakState = 4GB + 1 }
                'peakReceive' { $data.peakReceive = 128MB + 1 }
                'peakLogs' { $data.peakLogs = 256MB + 1 }
                'peakAi' { $data.peakAi = 60MB + 1 }
                'transferStoragePeak' { $data.transferStoragePeak = 32MB + 1 }
                'one-window' { $data.windows = 1 }
                'raw-mismatch' { $data.rawLogs[0].CycleMatches = $false }
                'raw-flag' { $data.rawComplete = $false }
                'raw-tail' {
                    $data.rawLogs[0].Bytes--
                    $data.rawLogs[0].pressureRecorded--
                }
                'raw-minimum' {
                    $data.rawLogs[0].pressureRecorded = 65536
                    $data.rawLogs[0].Bytes = $data.rawLogs[0].baselineBytes + 65536
                    $data.finalReceived[0] = $data.rawLogs[0].Bytes
                    $data.pressureReceived[0] = 65537
                }
                'no-final-counts' { $data.PSObject.Properties.Remove('finalReceived') }
                'no-text' { $data.textLogs = 0 }
                'no-terminal' { $data.terminalLogs = 0 }
                'disconnect' { $data.disconnects = @('unexpected') }
                'pressure' { $data.pressureVerified = $false }
                'storage' { $data.transferStorageReleased = $false }
                'unsaved' { $data.savedRecordings = 19 }
                'sample-count' { $data.disconnectSamples = 19 }
                'no-cpu' { $data.PSObject.Properties.Remove('appCpuSeconds') }
                'same-time' {
                    foreach ($sample in $data.interactionTiming) {
                        $sample.SubmittedUtc = $sample.CallbackUtc = $data.measurementStartUtc
                    }
                }
                'reverse' { $second.CallbackUtc = $data.measurementStartUtc }
                'late-callback' {
                    $second.CallbackUtc = ([datetimeoffset]$second.SubmittedUtc).AddMilliseconds($second.TotalMs + 500)
                }
                'shifted' {
                    $data.measurementStartUtc = ([datetimeoffset]$data.measurementStartUtc).AddSeconds(-60)
                }
            }
            $data | ConvertTo-Json -Depth 20 -Compress | Set-Content -LiteralPath $report -Encoding UTF8
            try { Assert-ArchitectureLoad -Report $report -Distribution $kind }
            catch {
                if ($case -eq 'baseline') { throw }
                "PASS $kind rejected $case ($_)"
                continue
            }
            if ($case -ne 'baseline') { throw "Invalid $kind report was accepted ($case)." }
            "PASS $kind baseline"
        }
    }
}
finally {
    foreach ($file in $report,"$report.counts","$report.counts.inputs") {
        if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    }
    [IO.Directory]::Delete($temporary)
}
