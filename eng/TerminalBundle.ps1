#Requires -Version 7.4

function Get-TerminalBundleFiles {
    $inventory = [xml](Get-Content -LiteralPath (Join-Path $PSScriptRoot 'TerminalBundle.props') -Raw)
    $inventory.Project.ItemGroup.TerminalBundleFile | ForEach-Object { $_.Include }
}

function Get-TerminalSources {
    $crate = Join-Path (Split-Path $PSScriptRoot -Parent) 'src/TabTty.Terminal'
    $files = @(Get-Item -LiteralPath (Join-Path $crate 'Cargo.toml'), (Join-Path $crate 'Cargo.lock'))
    $files += @(Get-ChildItem -LiteralPath (Join-Path $crate 'src') -File -Recurse)
    foreach ($file in ($files | Sort-Object FullName)) {
        [ordered]@{
            path = [IO.Path]::GetRelativePath($crate, $file.FullName).Replace('\', '/')
            sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash
        }
    }
}

function Assert-UniqueTerminalProperties([System.Text.Json.JsonElement]$Element) {
    if ($Element.ValueKind -eq 'Object') {
        $names = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
        foreach ($property in $Element.EnumerateObject()) {
            if (!$names.Add($property.Name)) { throw "Duplicate terminal build field: $($property.Name)" }
            Assert-UniqueTerminalProperties $property.Value
        }
    } elseif ($Element.ValueKind -eq 'Array') {
        foreach ($item in $Element.EnumerateArray()) { Assert-UniqueTerminalProperties $item }
    }
}

function Get-TerminalLibraryHash([IO.Stream]$Stream, [string]$Configuration) {
    # PowerShell's property lookup ignores case and its JSON converter collapses duplicate keys.
    $document = [System.Text.Json.JsonDocument]::Parse($Stream)
    try {
        $record = $document.RootElement
        Assert-UniqueTerminalProperties $record
        if (![string]::Equals($record.GetProperty('target').GetString(), 'x86_64-pc-windows-msvc', [StringComparison]::Ordinal) -or
            ![string]::Equals($record.GetProperty('configuration').GetString(), $Configuration, [StringComparison]::Ordinal)) {
            throw "Invalid terminal-build.json for Windows x64 $Configuration."
        }
        $sources = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
        foreach ($entry in $record.GetProperty('sources').EnumerateArray()) {
            $sources.Add($entry.GetProperty('path').GetString(), $entry.GetProperty('sha256').GetString())
        }
        foreach ($inputFile in Get-TerminalSources) {
            if (![string]::Equals($sources[$inputFile.path], $inputFile.sha256, [StringComparison]::OrdinalIgnoreCase)) {
                throw "Terminal source mismatch: $($inputFile.path)"
            }
            $null = $sources.Remove($inputFile.path)
        }
        if ($sources.Count) { throw 'Unexpected terminal source in build record.' }
        return $record.GetProperty('librarySha256').GetString()
    } finally { $document.Dispose() }
}

function Confirm-TerminalBundle([string]$Directory, [string]$Configuration, [switch]$CheckManaged) {
    foreach ($file in (Get-TerminalBundleFiles)) {
        if (!(Test-Path -LiteralPath (Join-Path $Directory $file) -PathType Leaf)) {
            throw "Missing terminal runtime distribution file: $file"
        }
    }
    $stream = [IO.File]::OpenRead((Join-Path $Directory 'terminal-build.json'))
    try { $expected = Get-TerminalLibraryHash $stream $Configuration }
    finally { $stream.Dispose() }
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $Directory 'tabtty_terminal.dll')).Hash
    if (![string]::Equals($hash, $expected, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'The terminal runtime does not match its build metadata.'
    }
    if ($CheckManaged) {
        $core = [Reflection.Assembly]::Load([IO.File]::ReadAllBytes((Join-Path $Directory 'TabTty.Core.dll')))
        $stream = $core.GetManifestResourceStream('TabTty.Terminal.Build')
        if (!$stream) { throw 'The managed core has no embedded terminal build record.' }
        try { $embedded = Get-TerminalLibraryHash $stream $Configuration }
        finally { $stream.Dispose() }
        if (![string]::Equals($hash, $embedded, [StringComparison]::OrdinalIgnoreCase)) {
            throw 'The terminal runtime does not match the managed core.'
        }
    }
}
