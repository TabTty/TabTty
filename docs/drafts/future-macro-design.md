# Macro integration with a terminal session

The application runs [standalone macros](macro-specification.md#loading-launch-and-source-identity)
and [post-connection macros](macro-specification.md#post-connection-macros)
through the same terminal input, receive and recording paths as a manual connection.
The [interpreter](../adr/0004-defined-macro-language-with-csharp-style-control-flow.md)
checks source before execution. A macro can issue remote commands with the
user's authority. Review the source and every declared constants file.

## Launch and connection

- A `.tttym` invocation creates its own run and tab. The run can make one
  connection attempt with a saved `.ttty` profile. It cannot attach to or
  automate a different tab. A connection can also start the profile's own
  embedded body. Each reconnect evaluates the profile for that attempt.
- A standalone launch captures the exact source, declared constants files
  and ordered non-secret arguments. A remembered decision covers those inputs
  on this PC. Check [macro approval](../adr/0009-bind-shared-macro-constants-to-launch-approval.md)
  separately from [profile approval](../specification/profile-trust.md),
  permission to read remote files and [log destination confirmation](../adr/0011-separate-log-destination-confirmation-from-profile-trust.md).
- The approved profile snapshot determines connection and recording settings.
  Host-key decisions, vault unlock and authentication use the normal application
  UI. Telnet readiness means the transport is open. A login prompt remains
  terminal data, available to the user or a macro.

## Input, observation and stop

The [session](../specification/session-and-recording.md) orders all sends.
A running or paused macro owns input. Broadcast and AI control obey that
ownership. Receive observation starts before early terminal data can arrive
and consumes no payload from the terminal or recorder. It is independent
of highlights, tab visibility, screen painting and log files.

A pause preserves history and holds the continuation at a safe boundary.
Already-started operations can finish. Local wait budgets freeze while
network deadlines continue. Explicit actions resolve history loss and recording
failure independently. Stop cancels the run's work and lets issued sends settle.
A disconnect ends the run. Reconnection never replays the interrupted run.
An alternate-screen entry stops automation and leaves a healthy session usable.

## Credentials and recording

- [Credential handling](authentication-issue.md) resolves the captured password
  reference against the selected vault when a send needs it. The SSH default
  refers to the configured password entry, regardless of the authentication
  method that succeeded. Manually entered passwords never become macro values.
- Telnet and serial require an explicit password reference and show the
  unencrypted-transport notice before the first password send of a run.
  Echoed secrets can appear in received data, sharing and logs.
- The recorder owns destinations, file creation, collisions, cutoffs and
  recovery. [Name templates](receive-logging-issue.md#log-filename-templates)
  use explicit naming data. Neither credentials nor the argument array
  automatically enters the name.

See the [language reference](macro-language.md) and [verification cases](macro-validation.md).
