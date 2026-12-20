#Requires -Version 7.4
param(
    [ValidateSet('ssh-profile-dialogs', 'mixed-network-profiles', 'transfer-window-close', 'sftp-batch', 'sftp-names', 'transfer-followups', 'ssh-session-contracts', 'ssh-send-progress',
        'ssh-directional-eof', 'ssh-trust-cancel', 'ssh-prompt-cancel', 'ssh-prompt-disconnect', 'ssh-rekey-prompts', 'ssh-signing-failure', 'full-core')]
    [string[]]$Scenario = @('ssh-profile-dialogs', 'mixed-network-profiles', 'transfer-window-close',
        'ssh-session-contracts', 'ssh-directional-eof', 'ssh-trust-cancel', 'ssh-prompt-cancel', 'ssh-prompt-disconnect', 'ssh-rekey-prompts'),
    [string]$TestAssembly,
    [string]$CoreTestAssembly,
    [string]$NodeModules,
    [string]$Dotnet
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$TestAssembly) { $TestAssembly = Join-Path $root 'tests/TabTty.App.Tests/bin/Release/net10.0-windows/TabTty.App.Tests.dll' }
if (!$CoreTestAssembly) { $CoreTestAssembly = Join-Path $root 'tests/TabTty.Core.Tests/bin/Release/net10.0/TabTty.Core.Tests.dll' }
if (!$NodeModules) { $NodeModules = Join-Path $root 'artifacts/interop-ssh/node_modules' }
if (!$Dotnet) { $Dotnet = (Get-Command dotnet).Source }
$modules = (Resolve-Path -LiteralPath $NodeModules).Path
$node = (Get-Command node).Source
$fixture = Join-Path $root 'tests/fixtures/ssh-peer.cjs'
if (!(Test-Path -LiteralPath (Join-Path $modules 'ssh2/package.json'))) {
    throw 'Provide a node_modules directory containing the ssh2 test dependency.'
}
$cases = foreach ($name in $Scenario) {
    if ($name -eq 'ssh-rekey-prompts') {
        'ssh-rekey-initial', 'ssh-rekey-stalled', 'ssh-rekey-service', 'ssh-rekey-auth', 'ssh-rekey-disconnect',
        'ssh-rekey-cancel', 'ssh-rekey-pty', 'ssh-rekey-shell', 'ssh-rekey-open-history', 'ssh-rekey-open-close',
        'ssh-rekey-history', 'ssh-rekey-close', 'ssh-rekey-reject'
    }
    else { $name }
}
foreach ($case in $cases) {
    $isDesktop = $case -in @('ssh-profile-dialogs', 'mixed-network-profiles', 'transfer-window-close', 'sftp-batch', 'transfer-followups')
    $assembly = if ($isDesktop) { $TestAssembly } else { $CoreTestAssembly }
    $assembly = (Resolve-Path -LiteralPath $assembly).Path
    $portFile = Join-Path ([IO.Path]::GetTempPath()) ("tabtty-peer-" + [guid]::NewGuid().ToString('N') + ".port")
    $peerEnvironment = @{
        NODE_PATH = $modules
        TABTTY_INTEROP_EPHEMERAL_HOST = '1'
    }
    $rotationFile = "$portFile.rotate"
    if ($case -eq 'ssh-profile-dialogs') { $peerEnvironment.TABTTY_INTEROP_ROTATION_FILE = $rotationFile }
    if ($case -eq 'full-core') { $peerEnvironment.TABTTY_INTEROP_SFTP_FRAGMENTS = '1' }
    if ($case -eq 'transfer-followups') { $peerEnvironment.TABTTY_TRANSFER_FOLLOWUPS = '1' }
    if ($case -eq 'ssh-prompt-disconnect') { $peerEnvironment.TABTTY_INTEROP_CLOSE_PROMPT = '1' }
    if ($case -like 'ssh-rekey-*') { $peerEnvironment.TABTTY_INTEROP_REKEY_PROMPTS = $case }
    $peer = Start-Process -FilePath $node -WindowStyle Hidden -PassThru -Environment $peerEnvironment `
        -ArgumentList @(('"' + $fixture + '"'), ('"' + $portFile + '"'))
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(20)
        do {
            if ($peer.HasExited -or [DateTime]::UtcNow -ge $deadline) { throw 'The loopback SSH peer did not start.' }
            Start-Sleep -Milliseconds 50
            $peerPort = if (Test-Path -LiteralPath $portFile) { Get-Content -Raw -LiteralPath $portFile }
        } until ($peerPort -match '^\d+$')
        if ($case -eq 'full-core') {
            $settings = @{ TABTTY_INTEROP_SSH_PORT = $peerPort; TABTTY_INTEROP_SFTP = '1'; TABTTY_INTEROP_OWNERSHIP = '1' }
            $original = @{}
            try {
                foreach ($name in $settings.Keys) {
                    $original[$name] = [Environment]::GetEnvironmentVariable($name)
                    [Environment]::SetEnvironmentVariable($name, $settings[$name])
                }
                & $Dotnet $assembly
                if ($LASTEXITCODE -ne 0) { throw 'The Core suite with SSH interoperability failed.' }
            }
            finally {
                foreach ($name in $original.Keys) { [Environment]::SetEnvironmentVariable($name, $original[$name]) }
            }
        }
        elseif ($case -eq 'ssh-prompt-cancel') {
            foreach ($method in @('password', 'publicKey', 'keyboardInteractive')) {
                & $Dotnet $assembly "--$case" $peerPort $method
                if ($LASTEXITCODE -ne 0) { throw "Session profile scenario failed: $case ($method)" }
            }
        }
        elseif ($case -eq 'ssh-profile-dialogs') {
            & $Dotnet $assembly "--$case" $peerPort $rotationFile
            if ($LASTEXITCODE -ne 0) { throw "Session profile scenario failed: $case" }
        }
        else {
            & $Dotnet $assembly "--$case" $peerPort
            if ($LASTEXITCODE -ne 0) { throw "Session profile scenario failed: $case" }
        }
    }
    finally {
        if (!$peer.HasExited) { $peer.Kill(); $peer.WaitForExit() }
        $peer.Dispose()
        if (Test-Path -LiteralPath $portFile) { Remove-Item -LiteralPath $portFile }
    }
}
