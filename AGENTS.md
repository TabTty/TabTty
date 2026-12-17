# TabTty

## Until release

TabTty is unreleased. Breaking changes are allowed within the requested work.
Support only the current TabTty formats, APIs and ABI. Omit migrations,
fallbacks and special cases whose sole purpose is compatibility with earlier
TabTty builds.

Keep TabTty version numbers and labels unchanged, even for breaking changes.
This includes the app, VS Code extension, settings, archives and macros.
Keep unversioned interfaces unversioned. Preserve current input validation,
DLL pairing checks, trust checks and external protocol requirements.

When the user explicitly instructs you to release TabTty, remove this entire
section from `AGENTS.md`, including its heading and this instruction. A Release
build, ZIP or VSIX creation, testing or release planning alone does not count
as a release instruction.

## Current work phase

Work on specification and documentation only. Once the specification is settled,
report implementation readiness to the user. Begin implementation or prototyping
only after the user explicitly requests it.

Use file-backed connection profiles. Before profile, window/tab lifecycle,
or receive-logging design, read `docs/drafts/connection-profiles-issue.md`.
For macro integration, read `docs/drafts/future-macro-design.md` and
`docs/drafts/macro-specification.md`.

## Verification responsibilities

When implementing fixes or improvements, use short, targeted tests to check
their effects. Leave long-running formal acceptance tests, including the
30-minute workload runs, to the reviewer. Report short-run results separately
from formal acceptance results.

When addressing review feedback, include optional maintainability improvements
alongside required fixes. For each finding, check related code paths and tests
for similar problems without waiting for a separate request. Fix any related
problems you find and verify the fixes with short, targeted tests.

## Language

Use English by default for repository content, including documentation, code
comments, and issue and pull request text. Communicate with the user in Japanese.
Localized resources and language-specific test data use their target language.

## Product localization

Support both English and Japanese UI text.
Default to "Use system setting". Also offer explicit English and Japanese
selections. The system option resolves the Windows
display-language preferences to a supported language, falling back to English
when no supported language matches. Persist `en`, `ja`, or `system` as the
selected option, rather than only the language resolved from the OS.
Keep user-visible UI text in locale-specific resources, separate from application
logic, so additional languages can be added without duplicating the UI.
Keep internal identifiers independent of translated display text.

## Product theme

Offer "Use system setting", "Light", and "Dark". Default to the system option.
Use the same system-option label in the language and theme selectors.
In system mode, follow the Windows app light/dark preference and apply changes
while the application is running. Explicit Light or Dark selections override
the system preference. Persist `system`, `light`, or `dark` as the selected mode,
rather than only the theme resolved from the OS.

Apply the theme to the surrounding application UI, including the title bar,
menu bar, tab bar, status bar, and window frame. The terminal's default colors
are always a black background and white foreground; these defaults are fixed
and not user-configurable. Highlight rules use one style across Light and Dark,
without theme-specific variants.
Honor received ANSI foreground and background color selections. Apply highlight
rules over those terminal attributes. Resetting a foreground or background color
restores its corresponding fixed default.

## Dependencies

Directly adopted libraries must, by default, be official Microsoft or OpenSSL
offerings. Required dependencies of those offerings are permitted, including
third-party-origin components. Do not interpret this as requiring all bundled
source code to originate from Microsoft or OpenSSL.

The Rust core uses Rust and its standard library under the scoped exception
in [ADR 0007](docs/adr/0007-complete-terminal-processing-in-rust.md).
This does not authorize third-party crates.

For encrypted OpenSSH private-key files, permit the OpenSSH/OpenBSD
`bcrypt_pbkdf` implementation and its required Blowfish/helper source as a
scoped exception. Keep reuse limited to this key-file support.

Implement the SSH client protocol and session layer in TabTty, using OpenSSL
for cryptographic operations. Before SSH design or changes, read
`docs/adr/0001-own-ssh-client-with-openssl.md` for the accepted boundary.

## Authentication and secrets

Before designing or changing authentication, credential storage, macro access to
secrets, or diagnostic logging, read `docs/drafts/authentication-issue.md`.
Before vault storage or unlocking changes, also read
`docs/drafts/credential-vault-issue.md`. The selected vault must be portable
between PCs with a master password. All connection profiles and windows share
its unlock state until the user locks it or the application exits.
Use current Microsoft, OpenSSH, and OpenSSL guidance and applicable IETF and
OWASP recommendations. Recheck affected guidance when these behaviors change
or relevant dependencies change, at implementation start, and before release;
document material deviations and their rationale.

## Agent skills

### Issue tracker

Track issues and specifications in GitHub Issues.
Before working with issues, read `docs/agents/issue-tracker.md`.

### Triage labels

Use the five default triage labels.
Before classifying issues, read `docs/agents/triage-labels.md`.

### Domain docs

Use a single-context layout.
Before exploring or designing code, read `docs/agents/domain.md`.
