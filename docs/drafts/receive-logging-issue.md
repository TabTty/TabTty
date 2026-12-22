# Recording settings and file names

Choose any combination of Raw, Text and Terminal in a connection profile.
All selected formats share a part number, a base name and an ordered recording
interval. Each format has its own file and first payload write. All three can
contain secrets, including data returned by a remote peer.

| Format | File contents | Selection boundary |
| --- | --- | --- |
| Raw | Terminal payload bytes after protocol processing, before decoding | Bytes received while recording |
| [Text](../specification/text-log-format.md) | Received characters with printable control markers and literal TAB, CR and LF | The same received bytes as Raw, tracked through decoding and control parsing |
| [Terminal](../specification/terminal-log-format.md) | Display results, including enabled local echo | Surviving unwritten normal-screen content and whole alternate-screen captures |

The profile's optional `logging.encoding` selects one
[log file encoding](../specification/session-and-recording.md#log-file-encoding)
for Text and Terminal. The default is `utf-16le` with a BOM on an empty file.
The other choice is `utf-8` without an added BOM. Rust supplies both payloads
in UTF-16 LE without a preamble. The C# writer applies the selected encoding.
Raw preserves the original bytes. Application settings and macros cannot
override the encoding.

The [session contract](../specification/session-and-recording.md) defines
cutoffs, pause, orderly completion, retry and writer failures. See
[ADR 0012](../adr/0012-record-payload-text-and-display-results.md) for the
reason these boundaries differ.

## Log filename templates

- Use separate application templates for ordinary and macro connections.
  Application settings also supply a default destination. Resolve each field independently from the macro connection's
  nonblank value, the connection profile's nonblank value, then the application
  default. Ordinary connections start at the profile.
- The default macro filename begins with the captured macro basename, a hyphen,
  and the connection profile name. The default for ordinary connections begins
  with the connection profile name. Use the opened profile's filename without
  `.ttty`, captured when the connection starts. After **Import and connect**,
  use the registered destination's name and directory.
  The built-in templates are `<cpname>_<datetime:yyyy-MM-dd>_<serial:0,4>` and
  `<macroname>-<cpname>_<datetime:yyyy-MM-dd>_<serial:0,4>`, respectively.
- Anchor a relative destination supplied by a macro to that run's base directory
  at `Connect`. Anchor a relative destination supplied by the profile or the
  application default to the directory containing the opened profile. When all
  destination fields are blank, use `Logs` relative to the profile.
- Use one template for the shared base name. Append `.log` for Text,
  `.raw.tttylog` for Raw, and `.term.tttylog` for Terminal. Treat a suffix entered
  in the template as literal text. For example, `backup.log` produces
  `backup.log.log` for Text. Share all placeholder values across formats.
- Required recordings must start successfully on ordinary connect, reconnect,
  macro `Connect`, resume, and recording retry. A failure to start any selected
  format fails the connection. This includes template expansion, invalid or
  unavailable paths, destination confirmation, name collisions, permissions,
  timeouts, cancellation, file opens, append checks and BOM writes.
  A full disk or another I/O error on a format's first data write in the
  part also counts as a start failure.
- Open every selected file before starting transport. If a start failure is
  detected after transport has started, close the session through the normal
  disconnect path and report the recording failure. An intentionally paused
  recording leaves the session connected until a later start is requested.
- `Connect(profilePath)` accepts
  [named recording options](macro-language.md#connection-recording-options)
  in any order. Directory and template are strings and may be blank to inherit.
  The optional `logCollision` argument follows the [log collision policy](#log-collision-policy).
  The profile selects Text, Raw, and Terminal and controls whether recording is
  enabled for the macro's connection.
- Report an initial recording preparation failure directly through macro
  `Connect`. A recording start failure detected after macro connection
  establishment follows the ordinary disconnect behavior for a macro. Later
  failures writing to a format that has already accepted its first data write
  in the current part end recording while leaving the connection active.
- Support `<cpname>`, `<macroname>`, `<datetime:format>`, `<uuid>`, and
  `<serial:start,width>`. Reject unknown placeholders, a directory in the
  template, a second serial placeholder, and `<macroname>` in an ordinary
  connection. Replace Windows-invalid characters in profile and macro name
  substitutions with `_`. Reject invalid literal text and an invalid final
  filename. Generate a fresh lowercase, hyphenated UUID per part and share it
  across the part's formats.
- Pass the contents of `<datetime:format>` directly as the format argument to
  `DateTime.ToString(format, CultureInfo.InvariantCulture)` on the local time
  captured when opening the part. Accept .NET standard and custom formats whose
  expansion is valid in the filename.
  [DateTime formatting](https://learn.microsoft.com/en-us/dotnet/api/system.datetime.tostring)
- Allocate a serial number in the destination directory among filenames with the
  same fully expanded text except for the serial. Start at the supplied number;
  if matching numbers at or above that starting value already exist, advance
  from the highest. Pad to the minimum width and allow more digits when needed.
  Use Windows filename comparison and include matching files of every recording
  format. Concurrent allocations use distinct base names.
  The built-in templates count per date. An included time or UUID that changes
  starts a distinct sequence. The [recording part allocation contract](../specification/session-and-recording.md#allocating-a-serial-for-a-recording-part)
  specifies how to match existing serial spellings and when to stop a cancelled
  directory scan.
- A nonblank profile destination such as `Logs` is explicit. Clear it to
  inherit the application setting. See [stored fields](../specification/persistence-and-windows.md).
- Capture the effective logging settings, including the file encoding and
  collision policy, on connect or reconnect. Resume and retry use that
  snapshot and expand placeholders again when opening each new part.
- Scope profile trust to the normalized profile file location and the SHA-256
  of its exact bytes. Logging fields saved in a profile are part of those bytes.
  Resolve and verify the effective log destination and drive mapping separately
  during recording preparation. Changes to effective values from application
  settings or macro arguments leave the profile trust decision valid. See
  [ADR 0011](../adr/0011-separate-log-destination-confirmation-from-profile-trust.md).
- If a mapped log path such as `Z:\Logs` resolves to a different location from
  its previously confirmed mapping, show the new effective destination and ask
  for approval before accessing it. Maintain that confirmation separately from
  profile trust. Treat declining or cancelling as a recording start failure.
  Recheck the captured mapping when opening files and stop recording if a
  changed mapping would redirect writes.

### Log collision policy

In the profile editor, label this choice **If a log file already exists**
(**同名のログがある場合**). Offer **Error** (エラー), **Overwrite** (上書き),
and **Append** (追記).
The optional profile field `logging.collision` accepts the exact strings
`error`, `overwrite`, and `append`. Its default is `error` when absent.

The macro argument `logCollision` accepts the same exact strings.
An explicit argument takes precedence. If it is omitted, a macro that inherits
both the directory and the template also inherits the profile's policy. A
macro that supplies either nonblank field defaults to `error` for that call.
Application settings supply only naming and directory defaults.

Apply one policy to all selected formats after resolving the destination and
expanding the part's filename template.

| Policy | Selected file is missing | Selected file already exists and is available for writing |
| --- | --- | --- |
| `error` | Create it. | Fail to start the whole part. |
| `overwrite` | Create it. | Truncate it before recording the new part. |
| `append` | Create it. | After the required checks, preserve every existing byte and write new eligible bytes at the end. |

An active writer or a failure to obtain a writable handle for any selected
file fails the whole start under every policy. Open every selected file before
truncating or writing any of them. For a mixture of closed existing and missing
files, apply the chosen row to each. If preparation fails during open, release
the opened handles and preserve existing contents. Newly created empty files
can remain. A later I/O failure can leave different amounts of data in the
selected files.

On `append`, apply the [log file encoding rules](../specification/session-and-recording.md#log-file-encoding)
to each nonempty Text and Terminal file. Check its length and read up to four
bytes at each end through the open handle. Leave Raw uninspected. Complete
all checks before writing to any selected file. A failed check or read fails
the entire start and preserves existing contents. Never repair a file or
switch encodings to match it.

Prepare each empty Text and Terminal file according to the selected encoding,
including after truncation. The BOM is separate from the first payload
write. Add no BOM, separator, newline, timestamp or reset between parts in
a nonempty file. A Text file ending in `abc` followed by `def` contains
`abcdef`. Raw appends eligible bytes and Terminal appends the next eligible
display results.

On reconnect, resume, or retry, a fixed template such as `console` can resolve
to the same closed files. The policy then determines whether the new part
fails, replaces those files' contents, or appends to them. A template such as
`console_<serial:0,4>` takes the next available serial even with `append`.
If a changed date or a new UUID produces a different name, the part opens
the newly resolved name. A retry uses a new writer and records only newly
eligible output. Never replay a failed batch or fill a recording gap.

### Acceptance cases

- Resolve destination and template independently across macro, profile, and
  application settings. Check blank inheritance and the source directory used
  to resolve each relative path. Verify that an explicit profile directory
  overrides the application default even when the value is `Logs`.
- For a profile set to `append`, omit `logCollision` and check inheritance
  with both macro path fields blank. Override just the directory, just the
  template, then both and verify `error` in each case. Supply `logCollision`
  explicitly and verify its policy applies to the resolved filenames.
- Check that ordinary and macro defaults use the expected base names, and that
  all selected formats share the expanded name plus their own suffix. Check
  invariant .NET date formats, a format that yields an invalid Windows name,
  correct serial padding and rollover, a fresh UUID on reopening, and concurrent
  serial allocation.
- Verify each policy and both encodings with missing, closed existing and
  mixed selected files. Check the BOM on each empty UTF-16 LE file even
  when no payload follows. Check that UTF-8 adds no BOM. Append to a Text
  tail without LF, a Terminal file ending in a supplementary character and
  a Raw file with arbitrary bytes. Compare all original and appended bytes.
  Resume a fixed name and a serial template and verify the names and contents.
- Change the profile encoding while paused. Resume into the same files using
  the captured setting. Reconnect with the changed setting and the same fixed
  names. A nonempty file in the other encoding fails the whole append before
  any write. Repeat with an unreadable file and an incomplete final character.
  Check that another selected empty file remains empty and that a failed
  inspection during resume or retry disconnects the session.
- Exercise recording start failures on ordinary connect, reconnect, macro
  `Connect`, resume, and retry. Include a collision with `error`, an active
  writer under each policy, an invalid expansion, an unavailable folder, and a
  full disk when opening or first writing a file in a multi-format recording.
  If a later selected file cannot open, verify the original bytes in an
  earlier existing file under both `append` and `overwrite`.
  Verify that preparation faults leave transport unopened and that faults first
  detected after transport startup disconnect it. An initial macro preparation
  failure returns the `Connect` error immediately.
- Map the same requested log path to another share without changing the `.ttty`
  bytes. Verify that profile trust still matches and log preparation asks about
  the new destination before using it. Decline and verify no transport startup.
  Accept and verify the selected logs open at the approved destination. Change
  the mapping while preparation is pending and verify that no write is redirected.
- Fail a later write to a file that has already started receiving data. Verify
  that the established connection remains usable after the error and that a successful retry records only new eligible data.
