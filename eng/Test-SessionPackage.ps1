# Run in a fresh x64 PowerShell process. Use the supplied distribution manifest.
param(
    [Parameter(Mandatory)][string]$Distribution,
    [string]$EvidenceDirectory
)
$ErrorActionPreference = 'Stop'
if (!$EvidenceDirectory) { $EvidenceDirectory = $PSScriptRoot }
if (-not [Environment]::Is64BitProcess) { throw 'Use x64 PowerShell.' }
$root = (Resolve-Path -LiteralPath $Distribution).Path
$entries = Get-Content -LiteralPath "$EvidenceDirectory/distribution-hashes.txt"
if (!$entries -or @(Get-ChildItem -LiteralPath $root -Recurse -File -Force).Count -ne $entries.Count) {
    throw 'Unexpected release file count.'
}
foreach($entry in $entries){
    $digest, $name = $entry -split ' ',2
    if ((Get-FileHash -LiteralPath (Join-Path $root $name)).Hash -ne $digest) { throw $name }
}
"PASS $($entries.Count) packaged files"
. (Join-Path $PSScriptRoot 'TerminalBundle.ps1')
Confirm-TerminalBundle $root Release -CheckManaged
"PASS terminal library digest matches the managed core and distribution record"
foreach ($dependency in 'TabTty.exe','TabTty.dll','TabTty.Core.dll','hostfxr.dll','coreclr.dll','PresentationFramework.dll','ja/TabTty.resources.dll'){
    if (!(Test-Path -LiteralPath (Join-Path $root $dependency) -PathType Leaf)) { throw $dependency }
}
"PASS self-contained runtime and localized application files"
Add-Type -TypeDefinition @"
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

public static class CheckSessionLibrary
{
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr LoadLibraryExW(string path, IntPtr file, uint flags);
    [DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
    static extern IntPtr GetProcAddress(IntPtr module, string name);
    [DllImport("kernel32.dll")] static extern bool FreeLibrary(IntPtr module);
    public static void Check(string path, string[] exports)
    {
        // Resolve imports in the library directory and System32 only.
        IntPtr handle = LoadLibraryExW(path, IntPtr.Zero, 0x100 | 0x800);
        if (handle == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error());
        try
        {
            foreach (string name in exports)
                if (GetProcAddress(handle, name) == IntPtr.Zero) throw new EntryPointNotFoundException(name);
        }
        finally { FreeLibrary(handle); }
    }
}
"@
foreach($file in 'libcrypto-3-x64.dll','TabTty.Native.dll'){
    [CheckSessionLibrary]::Check((Join-Path $root $file),@())
    "PASS $file load"
}
[CheckSessionLibrary]::Check((Join-Path $root 'tabtty_terminal.dll'),
    @('tc_create_required','tc_create','tc_receive_plan','tc_part_begin','tc_part_end_required',
      'tc_part_end','tc_telnet_receive','tc_destroy'))
"PASS terminal load and session exports"
