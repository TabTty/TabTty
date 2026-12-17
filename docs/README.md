# TabTty documentation

[User guide](../README.md) · [利用ガイド](../README-ja-jp.md) · [Glossary](../GLOSSARY.md) · [Technical references](references.md)

The [specification map](specification/implementation-readiness.md)
([日本語](specification/implementation-readiness-ja-jp.md)) links to the
behavior of each feature and the build instructions. The [verification map](specification/implementation-status.md)
([日本語](specification/implementation-status-ja-jp.md)) separates checks
available in source from evidence for a particular package.

## Architecture decisions

Read the decisions for a topic together. Each explains why the named component
owns the work and what that responsibility requires.

| Topic | Decisions | Detailed behavior |
| --- | --- | --- |
| Session and terminal | [0006 · Order session operations in Rust](adr/0006-order-session-operations-in-rust.md) · [0007 · Keep terminal processing and retained state in Rust](adr/0007-complete-terminal-processing-in-rust.md) | [Session](specification/session-and-recording.md) · [Terminal core](specification/native-terminal-core.md) · [Encodings](specification/terminal-and-encodings.md) |
| Recording | [0012 · Separate received bytes, received text and display results](adr/0012-record-payload-text-and-display-results.md) · [0011 · Confirm log destinations separately from profile trust](adr/0011-separate-log-destination-confirmation-from-profile-trust.md) | [Raw, Text and Terminal](specification/session-and-recording.md#recording-formats) · [Text examples](specification/text-log-format.md) · [Terminal examples](specification/terminal-log-format.md) · [File names](drafts/receive-logging-issue.md#log-filename-templates) |
| SSH and SFTP | [0001 · Implement SSH with OpenSSL cryptography](adr/0001-own-ssh-client-with-openssl.md) · [0003 · Open SFTP on the tab's SSH connection](adr/0003-reuse-the-tabs-ssh-connection-for-sftp.md) | [Transport and authentication](specification/transports-and-authentication.md) · [SSH algorithms](specification/ssh-algorithms.md) · [Key import](specification/private-key-import.md) · [File transfer](specification/file-transfer.md) |
| Profiles and credentials | [0008 · Share selected vault ownership with the editor](adr/0008-share-vault-ownership-with-file-editors.md) | [Profile lifecycle](drafts/connection-profiles-issue.md) · [Settings and windows](specification/persistence-and-windows.md) · [File preparation](specification/file-preparation.md) · [Profile trust](specification/profile-trust.md) · [Vault](specification/vault-format.md) |
| Views and input | [0002 · Keep one session per tab](adr/0002-two-level-splits-with-one-session-per-tab.md) · [0005 · Share selected sessions over local MCP](adr/0005-expose-existing-terminal-sessions-over-local-mcp.md) | [Broadcast and splits](specification/broadcast-and-split-views.md) · [AI collaboration](specification/ai-collaboration.md) |
| Macros | [0004 · Define a language with C#-style control flow](adr/0004-defined-macro-language-with-csharp-style-control-flow.md) · [0009 · Bind shared constants to approval](adr/0009-bind-shared-macro-constants-to-launch-approval.md) · [0010 · Share the parser with VS Code](adr/0010-share-macro-parser-with-vs-code.md) | [Language](drafts/macro-language.md) · [言語リファレンス](drafts/macro-language-ja-jp.md) · [Execution and trust](drafts/macro-specification.md) · [VS Code editor](specification/macro-editor.md) |

## Verification

- [Session and native boundary](specification/rust-session-validation.md)
- [Terminal interaction checks](specification/terminal-interaction-checks.md)
- [Recording tests](drafts/recording-implementation-verification.md)
- [Ownership and cancellation](specification/architecture-acceptance.md)
- [Desktop checks](specification/desktop-acceptance-inventory.md) · [デスクトップ検証](specification/desktop-acceptance-inventory-ja-jp.md)
- [Resource limits and release criteria](specification/resources-and-validation.md)
- [Rendering measurements](specification/wpf-rendering-validation.md)

## Supporting material

- [Research notes](research/README.md)
- [Serial testing in Hyper-V](drafts/hyper-v-serial-validation.md)
