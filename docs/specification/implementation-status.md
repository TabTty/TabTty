# Implementation and verification status

[日本語](implementation-status-ja-jp.md) · [Specification map and build](implementation-readiness.md) · [Desktop checks](desktop-acceptance-inventory.md)

TabTty is unreleased. The following describes the source tree. A test in
the repository establishes what can be checked. A passing result applies
only to the identified build, workload and environment.

## Where behavior is implemented

| Area | Implementation | Verification |
| --- | --- | --- |
| Connection and I/O | The [Rust crate](../../src/TabTty.Terminal/src) owns protocol processing for SSH, SFTP, Telnet and serial, and orders session operations. [C# adapters](../../src/TabTty.Core) bind the application to those operations and handle host I/O and approvals. | [Session checks](rust-session-validation.md) |
| Terminal | Rust owns the grid, scrollback, 47 encodings, VT operations, input modes, history queries and reflow. The [.NET adapter](../../src/TabTty.Core/NativeTerminalCore.cs) requires a matching native DLL. WPF draws snapshots with row reuse and batches eligible ASCII runs. | [Terminal contract](native-terminal-core.md) and [rendering evidence](wpf-rendering-validation.md) |
| Recording | Rust selects Raw payload bytes, encodes received Text operations and captures Terminal display results. C# prepares parts and writes separate files. | [Data flow](../drafts/recording-implementation-handoff.md) and [byte, file and deadline tests](../drafts/recording-implementation-verification.md) |
| Windows application | [TabTty.App](../../src/TabTty.App) hosts profile, settings and vault editors, tab groups, split views, broadcast, SSH file transfers, clipboard, language and theme selection. | [Profile trust](profile-trust-validation.md), [storage](file-operations.md) and [desktop inventory](desktop-acceptance-inventory.md) |
| AI collaboration | The [MCP bridge](../../src/TabTty.McpBridge) uses a local channel to access explicitly shared sessions. The application owns consent and control. | [AI checks](ai-collaboration-validation.md) |
| Macros | The repository includes standalone and post-connection execution, constants, trust checks and [VS Code support](../../vscode/tabtty-macro). | [Macro checks](../drafts/macro-validation.md) and [editor latency](../drafts/macro-completion-latency.md) |

## Recorded evidence

The [package report](wpf-rendering-validation.md#package-verification) identifies
the tested source, hashes, environment and commands. Its short checks cover
rendering, recording, session ordering, reconnection, SFTP and simulated serial
I/O. A separate four-configuration rendering comparison reports **21/24** and
**24/24**. The three missed observations on mixed input remain unexplained.
The shipping rendering configuration passed its trials in both runs.

The [formal package measurements](wpf-rendering-validation.md#formal-acceptance)
cover one to six background receivers and two 1,800-second, 20-session SSH
workloads. Local p95 was 68.69 ms with equal traffic and 18.34 ms with one
busy session. All 20 Raw logs matched in each workload. Keep these results
separate from short local checks and from other release criteria.

## Release checks

Exercise standalone macro launch, constants, approval, post-connection
execution and cancellation in the extracted application.

Clean Windows startup of the package ([#39](https://github.com/TabTty/TabTty/issues/39)),
physical serial hardware and simultaneous SSH, Telnet and COM operation
([#45](https://github.com/TabTty/TabTty/issues/45)) remain open in the package
report. Record interactive, accessibility, storage fault and independent
SSH, vault and native secret-handling evidence against the candidate before
declaring [release readiness](resources-and-validation.md#implementation-and-release-gates).
