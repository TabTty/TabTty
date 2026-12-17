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

function Assert-RejectedRecord([string]$Name, [string]$Json) {
    Set-Content -LiteralPath $manifest -Value $Json -Encoding utf8
    try { Confirm-TerminalBundle $probe Release }
    catch { Write-Output "PASS rejected $Name"; return }
    throw "Accepted $Name"
}
Assert-RejectedRecord 'incorrect field case' $original.Replace('"librarySha256"', '"LibrarySha256"')
Assert-RejectedRecord 'invalid configuration' $original.Replace('"Release"', '"Relea\u0000se"')
Assert-RejectedRecord 'invalid target' $original.Replace('"x86_64-pc-windows-msvc"', '"x86_64-pc-win\u0000dows-msvc"')
Assert-RejectedRecord 'duplicate field' $original.Replace('"librarySha256"', '"librarySha256":"", "librarySha256"')
Assert-RejectedRecord 'duplicate source field' $original.Replace('"path"', '"path":"", "path"')
$missing = $original | ConvertFrom-Json
$missing.sources = @($missing.sources | Select-Object -Skip 1)
Assert-RejectedRecord 'incomplete source inventory' ($missing | ConvertTo-Json -Depth 5)
