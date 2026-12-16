#Requires -Version 7.4
# Run after a Release build of TabTty.Core.Tests. Never modify the product
# tree or replace a binary in the distribution or ordinary test directory.
param([string]$Dotnet = 'dotnet')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$work = New-Item -ItemType Directory (Join-Path $root "artifacts/signing-fault-$([guid]::NewGuid().ToString('N'))")
$normal = Join-Path $root 'tests/TabTty.Core.Tests/bin/Release/net10.0'
Copy-Item "$root/src/TabTty.Core/*.cs", "$root/src/TabTty.Core/TabTty.Core.csproj" -Destination $work
$source = Join-Path $work 'OpenSsl.PrivateKey.cs'
$original = Get-Content -LiteralPath $source -Raw
# Supply a real Ed25519 key and a valid buffer, but advertise insufficient
# output capacity. Require an actual failure return from EVP_DigestSign.
$call = 'EVP_DigestSign(operation, output, &size, input, (nuint)message.Length)'
if (!$original.Contains("Require($call == 1 && size == 64);") -or
    !$original.Contains('nuint size = 64;')) { throw 'Review the Ed25519 signing fixture.' }
$changed = $original.Replace('nuint size = 64;', 'nuint size = 0;').Replace(
    "Require($call == 1 && size == 64);",
    "{ int rc = $call; Console.WriteLine(`"Ed25519 EVP_DigestSign returned `" + rc); Require(rc == 1 && size == 64); }")
Set-Content -LiteralPath $source -Value $changed -Encoding utf8NoBOM
& $Dotnet build "$work/TabTty.Core.csproj" -c Release --source $work -p:NuGetAudit=false -p:SkipTerminalCoreBuild=true
if ($LASTEXITCODE) { throw 'Signing fault fixture build failed.' }
$bin = Join-Path $work 'bin/Release/net10.0'
Copy-Item "$normal/TabTty.Core.Tests.dll", "$normal/TabTty.Core.Tests.*.json",
    "$normal/libcrypto-3-x64.dll", "$normal/TabTty.Native.dll" -Destination $bin
$previousKey = $env:TABTTY_INTEROP_USER_KEY
try {
    # This fault targets the Ed25519 operation irrespective of the caller's test key.
    $env:TABTTY_INTEROP_USER_KEY = $null
    $result = & "$PSScriptRoot/Test-SessionProfiles.ps1" -Scenario ssh-signing-failure -Dotnet $Dotnet `
        -CoreTestAssembly "$bin/TabTty.Core.Tests.dll"
    if ($result -notcontains 'Ed25519 EVP_DigestSign returned 0' -or
        $result -notcontains 'PASS SSH signing failure ended authentication') {
        throw "Missing Ed25519 failure evidence ($result)"
    }
    $result
} finally {
    $env:TABTTY_INTEROP_USER_KEY = $previousKey
}
