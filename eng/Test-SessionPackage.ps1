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
$manifest=Get-Content -LiteralPath (Join-Path $root 'terminal-build.json') -Raw | ConvertFrom-Json
$abi = [uint32]$manifest.abiVersion
if (!$abi) { throw 'Missing ABI version.' }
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
    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    delegate uint AbiVersion();

    public static void Check(string path, uint abi)
    {
        // Resolve imports in the library directory and System32 only.
        IntPtr handle = LoadLibraryExW(path, IntPtr.Zero, 0x100 | 0x800);
        if (handle == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error());
        try
        {
            if (abi == 0) return;
            IntPtr address = GetProcAddress(handle, "tc_abi_version");
            if (address == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error());
            if (((AbiVersion)Marshal.GetDelegateForFunctionPointer(address, typeof(AbiVersion)))() != abi)
                throw new InvalidOperationException("Unexpected terminal ABI.");
        }
        finally { FreeLibrary(handle); }
    }
}
"@
foreach($file in 'libcrypto-3-x64.dll','TabTty.Native.dll','tabtty_terminal.dll'){
    $version = if ($file -eq 'tabtty_terminal.dll') { $abi } else { 0 }
    [CheckSessionLibrary]::Check((Join-Path $root $file),$version)
    "PASS $file load"
}
"PASS terminal ABI $abi"
