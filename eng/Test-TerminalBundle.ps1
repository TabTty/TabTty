#Requires -Version 7.4
# Exercise the prebuilt path without changing any of the original build outputs.
param([Parameter(Mandatory)][string]$Directory)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'TerminalBundle.ps1')
$root = Split-Path $PSScriptRoot -Parent
$project = Join-Path $root 'src/TabTty.Core/TabTty.Core.csproj'
$probe = Join-Path $root "artifacts/terminal-probe-$([guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $probe | Out-Null
foreach ($file in Get-TerminalBundleFiles) {
    Copy-Item -LiteralPath (Join-Path $Directory $file) -Destination $probe
}
$manifest = Join-Path $probe 'terminal-build.json'
$original = Get-Content -LiteralPath $manifest -Raw
$build = @('msbuild', $project, '-t:PrepareForBuild', '-p:Configuration=Release',
    '-p:SkipTerminalCoreBuild=true', "-p:TabTtyTerminalDirectory=$probe")
& dotnet @build
if ($LASTEXITCODE) { throw 'A matching prebuilt terminal bundle was rejected.' }

$stale = $original | ConvertFrom-Json
$stale.sources[0].sha256 = '0' * 64
$stale | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $manifest -Encoding utf8
$output = & dotnet @build 2>&1
if (!$LASTEXITCODE -or ($output -join ' ') -notmatch 'Terminal source mismatch') {
    throw "Expected the managed build to reject stale Rust sources. $output"
}
Write-Output 'PASS prebuilt terminal source verification'

function Assert-Rejected([string]$Case, [string]$Reason, [scriptblock]$Check) {
    try { & $Check }
    catch {
        if (![string]::Equals($_.Exception.Message, $Reason, [StringComparison]::Ordinal)) { throw }
        Write-Output "PASS rejected $Case"
        return
    }
    throw "Accepted $Case"
}

function Assert-RejectedRecord([string]$Case, [string]$Reason, [string]$Json) {
    Set-Content -LiteralPath $manifest -Value $Json -Encoding utf8
    Assert-Rejected $Case $Reason { Confirm-TerminalBundle $probe Release }
}
$invalidBuild = 'Invalid terminal-build.json for Windows x64 Release.'
Assert-RejectedRecord 'incorrect field case' 'Missing librarySha256.' $original.Replace('"librarySha256"', '"LibrarySha256"')
Assert-RejectedRecord 'invalid configuration' $invalidBuild $original.Replace('"Release"', '"Relea\u0000se"')
Assert-RejectedRecord 'invalid target' $invalidBuild $original.Replace('"x86_64-pc-windows-msvc"', '"x86_64-pc-win\u0000dows-msvc"')
Assert-RejectedRecord 'duplicate field' 'Duplicate terminal build field: librarySha256' $original.Replace('"librarySha256"', '"librarySha256":"", "librarySha256"')
Assert-RejectedRecord 'duplicate source field' 'Duplicate terminal build field: path' $original.Replace('"path"', '"path":"", "path"')
$missing = $original | ConvertFrom-Json
$missingPath = $missing.sources[0].path
$missing.sources = @($missing.sources | Select-Object -Skip 1)
Assert-RejectedRecord 'incomplete source inventory' "Terminal source mismatch: $missingPath" ($missing | ConvertTo-Json -Depth 5)
$record = $original | ConvertFrom-Json -AsHashtable
$record.Remove('unicode')
Assert-RejectedRecord 'missing Unicode inventory' 'Missing Unicode inventory.' ($record | ConvertTo-Json -Depth 5)
$record = $original | ConvertFrom-Json -AsHashtable
$record.unicode.inputs['emoji-test.txt'].sha256 = '0' * 64
Assert-RejectedRecord 'incorrect Emoji source hash' 'Terminal Unicode input mismatch.' ($record | ConvertTo-Json -Depth 5)
$record = $original | ConvertFrom-Json -AsHashtable
$record.unicode.inputs['EastAsianWidth.txt'].url = 'https://www.unicode.org/Public/latest/ucd/EastAsianWidth.txt'
Assert-RejectedRecord 'unversioned Unicode source' 'Terminal Unicode input mismatch.' ($record | ConvertTo-Json -Depth 5)

# Change the source and its build record together. Comparing the two alone must not pass.
$eng = New-Item -ItemType Directory -Path (Join-Path $probe 'eng')
$crate = New-Item -ItemType Directory -Path (Join-Path $probe 'src/TabTty.Terminal') -Force
foreach ($file in 'Build-TerminalCore.ps1', 'TerminalBundle.ps1', 'TerminalBundle.props', 'UnicodeInputs.json') {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot $file) -Destination $eng
}
foreach ($file in 'Cargo.toml', 'Cargo.lock', 'src') {
    Copy-Item -LiteralPath (Join-Path $root "src/TabTty.Terminal/$file") -Destination $crate -Recurse
}
$verify = Join-Path $eng 'Build-TerminalCore.ps1'
$inventory = Join-Path $eng 'UnicodeInputs.json'
Set-Content -LiteralPath $manifest -Value $original -Encoding utf8
& $verify -VerifyOnly -OutputDirectory $probe

function Assert-RejectedUnicodeSource([string]$Case, [string]$Reason, [scriptblock]$Change) {
    $record = $original | ConvertFrom-Json -AsHashtable
    & $Change $record
    $record.unicode | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $inventory -Encoding utf8
    $record | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $manifest -Encoding utf8
    Assert-Rejected $Case $Reason { & $verify -VerifyOnly -OutputDirectory $probe }
}
$invalidVersion = 'Unexpected Unicode, Emoji or annex version.'
Assert-RejectedUnicodeSource 'missing PropList' 'Incomplete or unexpected Unicode input inventory.' {
    param($r) $r.unicode.inputs.Remove('PropList.txt')
}
Assert-RejectedUnicodeSource 'incorrect Unicode version' $invalidVersion { param($r) $r.unicode.version = '16.0.0' }
Assert-RejectedUnicodeSource 'incorrect UAX revision' $invalidVersion { param($r) $r.unicode.uax29Revision = 46 }
Assert-RejectedUnicodeSource 'invalid input hash' 'Invalid Unicode input record for ucd/emoji/emoji-data.txt' {
    param($r) $r.unicode.inputs['emoji-data.txt'].sha256 = 'x' * 64
}
Assert-RejectedUnicodeSource 'incorrect source path' 'Invalid Unicode input record for ucd/PropList.txt' {
    param($r) $r.unicode.inputs['PropList.txt'].url += '.old'
}
Assert-RejectedUnicodeSource 'missing output pin' 'Invalid Unicode output inventory.' {
    param($r) $r.unicode.outputs.Remove('Emoji17.bin')
}
Assert-RejectedUnicodeSource 'wrong output pin' 'Generated Unicode table mismatch: Unicode17.bin' {
    param($r) $r.unicode.outputs['Unicode17.bin'] = '0' * 64
}
foreach ($name in 'Unicode17.bin', 'Emoji17.bin') {
    $mismatch = "Generated Unicode table mismatch: $name"
    Assert-RejectedUnicodeSource "uppercase output pin for $name" $mismatch {
        param($r)
        $r.unicode.outputs[$name] = $r.unicode.outputs[$name].ToUpperInvariant()
    }
    $binary = Join-Path $crate "src/$name"
    $bytes = [IO.File]::ReadAllBytes($binary)
    $bytes[-1] = $bytes[-1] -bxor 1
    [IO.File]::WriteAllBytes($binary, $bytes)
    Assert-RejectedUnicodeSource "corrupt $name with matching source hash" $mismatch {
        param($r)
        $source = $r.sources | Where-Object { $_.path -ceq "src/$name" }
        $source.sha256 = (Get-FileHash -LiteralPath $binary).Hash
    }
    Copy-Item -LiteralPath (Join-Path $root "src/TabTty.Terminal/src/$name") -Destination $binary
}
