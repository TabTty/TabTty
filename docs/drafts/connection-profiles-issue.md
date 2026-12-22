# Connection profiles, windows and recording

[Profile settings](../specification/persistence-and-windows.md#connection-profile-fields) · [Trust decisions](../specification/profile-trust.md) · [Session operation](../specification/session-and-recording.md)

## What belongs to a profile

A `.ttty` file describes one SSH, Telnet or serial connection. Its filename
without the extension is its display name. A saved file can be used directly
or registered in the profile catalog. The catalog records locations. The
profile holds the connection, terminal, recording and optional post-connection
macro settings. SSH usernames are profile fields. Saved password and key
references resolve by exact name and kind in the [selected vault](credential-vault-issue.md).

A connection uses a validated snapshot of the opened file. Review the
location and file contents as specified in [profile trust](../specification/profile-trust.md#connection-decisions).
Opening, registering, approving a version and confirming a log location have
distinct effects. **Connect once** leaves registration and persistent trust
unchanged. A manual open can import a copy. A macro's `Connect` preserves
registration. Changes made while connected take effect on a new attempt.

## Opening and editing

[Activation](../specification/persistence-and-windows.md#windows-activation-and-modal-order)
routes requests to the active application instance. Open each connection in
its own tab, in request order. A cancelled or failed request cannot retarget
another file. An edit request opens the editor without connecting. Drafts
and file identities remain with their editor until save or discard. Detect
external changes before publishing an edit. Reinspect uncertain saves before
allowing conflicting writes.

## Tab and connection lifetime

- A tab owns one session. Splitting the terminal adds views of that session.
  Moving the tab preserves the session and recording. A new connection
  attempt has a new generation. Completed work from the old attempt cannot
  mutate the new one.
- [Connection preparation](../specification/file-preparation.md) includes
  profile loading, trust review and preparation of selected recordings.
  SSH readiness requires the interactive channel. Telnet readiness requires
  an open connection and serial readiness a configured port. Prompts sent
  by a remote program are terminal data. A [post-connection macro](macro-specification.md#post-connection-macros)
  can respond to them.
- A retained disconnected tab keeps its display for search and copy.
  Reconnect reads the profile again and never replays terminal input.
  A cancelled new connection, a cancelled reconnect and a failed attempt
  have different [closure outcomes](../specification/tab-and-window-closure.md).
- Closing the last tab leaves its window open. Moving the last tab out of a
  window can close that source window. Terminal and standalone editor windows
  participate in application lifetime. The selected vault's unlock state
  survives tab moves.

## Recording

All formats default to off. The profile independently selects
[Raw, Text and Terminal](../specification/session-and-recording.md#recording-formats).
It selects one [log file encoding](../specification/session-and-recording.md#log-file-encoding)
for Text and Terminal. Raw retains the original payload bytes.
A connection with no selected format cannot start recording midway. A pause
keeps reception and display active. Resume and retry start new parts. All
selected files share the same interval. The formats share a
[base name and collision policy](receive-logging-issue.md#log-filename-templates)
and use distinct suffixes. [Destination approval](../adr/0011-separate-log-destination-confirmation-from-profile-trust.md)
applies before the first write.

## Checks

Exercise multi-file activation, edits during an active session, cancelled
review, reconnect to changed contents, profile import, transfer of the last
tab, closing a disconnected tab and saving a settings draft with omitted
fields. Check the retained screen and exact files at each recording cutoff.
See [profile review cases](../specification/profile-trust-validation.md)
and [desktop checks](../specification/desktop-acceptance-inventory.md).
