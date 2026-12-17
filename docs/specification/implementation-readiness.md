# Specification map and build

[日本語](implementation-readiness-ja-jp.md) · [Domain glossary](../../GLOSSARY.md) · [Architecture decisions](../README.md) · [Implementation status](implementation-status.md)

## Application architecture

TabTty is a Windows 11 x64 WPF application distributed as a self-contained
ZIP. Each terminal tab uses a saved connection profile. SSH, Telnet and
serial sessions use the Rust library. OpenSSL supplies cryptography. Use
[ADR 0001](../adr/0001-own-ssh-client-with-openssl.md) for the SSH boundary
and [ADR 0007](../adr/0007-complete-terminal-processing-in-rust.md) for
the Rust dependency boundary.

For standalone macro files, shared constants and profile-bound
post-connection macros, see the
[language reference](../drafts/macro-language.md),
[runtime contract](../drafts/macro-specification.md) and
[session constraints](../drafts/future-macro-design.md).

## Specifications

| Subject | Contracts |
| --- | --- |
| Profiles, storage, recovery, activation and windows | [Profiles, settings, paths, and window ownership](persistence-and-windows.md) · [Connection profile registration and trust](profile-trust.md) · [Settings maintenance and ZIP backup](settings-maintenance.md) · [File-operation module design](file-operations.md) |
| Tab closure, splits and broadcast | [Tab and window closure design](tab-and-window-closure.md) · [Broadcast input and split views](broadcast-and-split-views.md) · [Broadcast-input operation module design](broadcast-input-operations.md) |
| Session order, terminal and encoding | [Session, input, and recording contract](session-and-recording.md) · [Rust terminal core](native-terminal-core.md) · [Terminal operations and encodings](terminal-and-encodings.md) |
| Text conversion and Terminal captures | [Text receive-log format](text-log-format.md) · [Terminal display-result log](terminal-log-format.md) |
| Connection protocols, SFTP and credentials | [Transport and authentication contracts](transports-and-authentication.md) · [SFTP file transfer contract](file-transfer.md) · [Credential vault version 1 contract](vault-format.md) |
| AI access and observation | [AI collaboration: terminal and application contract](ai-collaboration.md) · [AI collaboration transport and local counterpart binding](ai-collaboration-transport.md) · [Retained-history observation module design](ai-history-observation.md) · [AI collaboration validation plan](ai-collaboration-validation.md) |
| Notification, resource and testing policies | [User notification policy](notification-policy.md) · [Resource accounting, acceptance, and delivery gates](resources-and-validation.md) · [TabTty TDD seams](tdd-seams.md) |

## Build on Windows

Use PowerShell 7.4 or newer with the .NET 10 SDK and WPF, Visual Studio x64
C++ tools with desktop CRT headers and libraries, Windows SDK, Windows Perl,
and the Rust MSVC toolchain. Make `pwsh.exe` available on `PATH` for MSBuild. From the repository root in a clean checkout,
run each step only if the preceding one succeeds.

```powershell
./eng/Prepare-Native.ps1
pwsh.exe -NoProfile -ExecutionPolicy Bypass -File ./eng/Build-TerminalCore.ps1 -Configuration Release
if ($LASTEXITCODE) { throw 'Rust bundle verification failed' }
dotnet build TabTty.slnx -c Release
if ($LASTEXITCODE) { throw 'Release build failed' }
```

Run `./eng/Publish.ps1` for the Windows ZIP and
`./eng/Publish-MacroExtension.ps1` for the VSIX. Both scripts write to
`artifacts/` by default and verify the embedded and external Rust build
records. See [extension packaging](macro-editor.md#building-the-extension).

Use the [session checks](rust-session-validation.md) and
[desktop inventory](desktop-acceptance-inventory.md) for focused verification.
See [package reproduction](wpf-rendering-validation.md#reproduction) for the
publish sequence, Node-based peer fixture, hash verification and workload
commands. Reserve the full 30-minute workloads for formal review. Record
[release gates](resources-and-validation.md#implementation-and-release-gates)
against the actual distribution.
