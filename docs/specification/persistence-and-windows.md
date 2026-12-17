# Profiles, settings, paths, and window ownership

Specification baseline, 2026-11-10. Completes the internal contracts under
Q109-Q116/Q155-Q158. The [profile trust specification](profile-trust.md)
supersedes the original activation rules. It specifies a future implementation.
The File Explorer and editor decisions accepted on 2026-11-16 supersede the
earlier profile-editor tab and terminal-only activation descriptions.
The [settings maintenance specification](settings-maintenance.md) defines the
current backup, recovery and trust-store design.

## Common JSON rules

Use UTF-8 objects, `schemaVersion: 1`, case-sensitive English property names,
and canonical lowercase hyphenated UUID strings for IDs. New writes have no
BOM; accept one initial UTF-8 BOM on these user-editable JSON files. Reject
invalid UTF-8, duplicate properties, duplicate IDs where uniqueness is required,
comments, trailing non-whitespace, unsupported schema versions/required features,
wrong types, missing required fields, and unknown enum values. No automatic
load-time repair with new-profile defaults. Nullable fields explicitly contain
null; inheritance is explicit rather than inferred from omission.

Each root also has `requiredFeatures`, an array of unique strings, empty for
v1. Reject unknown required features. Preserve unknown optional properties at
each object level as bounded JSON when saving the same supported version;
never execute them or downgrade a newer schema. Field order is not significant;
array order is significant. Pretty-printing need not preserve whitespace.

Structural checks and resource/type bounds apply on every load. Detailed
settings consistency, regex validity, and configuration guidance apply on every
editor open, edit, and save. Apply the profile trust decision at connection
time, before preparing the log or starting the transport. A permitted
connection also checks port availability, supported limits, credentials and
file access.

## Profile v1 fields

Macro-enabled builds accept the optional root object `postConnectionMacro` with
integer `version: 1` and string `source`. The string contains the editable
statement body. An omitted object or a blank body leaves an ordinary connection.
The editor removes the object when the body is cleared. Its normal save, discard
and validation behavior applies to the new page. See
[post-connection macros](#post-connection-macros).

All fields in this table are emitted by the editor and required unless stated
otherwise. Defaults describe newly created profiles, not missing-field repair.

| Object | Fields and interpretation |
| --- | --- |
| Root | `schemaVersion`, `requiredFeatures`, `profileId`, optional `groupName`, `connection`, `terminal`, `logging`. The retired `displayName` property is unsupported. |
| connection | `type`: `ssh`, `telnet`, or `serial`; `waitSeconds`: 30, allowed 1-300; exactly the applicable transport fields below |
| SSH | `host`, `port`: 22, `username`, `authentication`, `liveness` |
| authentication | `methods`: one or two distinct values in priority order from `publicKey` and `password`, initially `[password]`; `allowKeyboardInteractive`: boolean, initially true; `privateKey` and `password`: null or credential reference; request unsaved input during authentication when needed |
| Credential reference | A string containing the exact entry name in the selected vault, such as `"privateKey": "Production SSH key"`. The field determines the kind. |
| liveness | `enabled`: false; `intervalSeconds`: 30, range 1-3600; `unansweredWindows`: 3, fixed in v1 |
| Telnet | `host`, `port`: 23, `initiateBinary`: false; no username, credential, or login-matching fields |
| Serial | `portName`, `baudRate`: 9600, `dataBits`: 8 (7/8), `parity`: `none` (`odd/even/mark/space`), `stopBits`: 1 (1/2), `flowControl`: `none` (`xonXoff/rtsCts/dsrDtr`), `dtr`: true, `rts`: true |
| terminal | `advertisedType`: `xterm`; `receiveEncoding`: `utf-8`; `sameEncoding`: true; `transmitEncoding`: `utf-8`; `jis`; `ambiguousWidth`: 1 (1/2); `enter`; `backspace`; `localEcho`; `font`; `retainedRows`; `highlightSetId`: null or UUID |
| jis | `kanjiIn`: `B` (`@/B`); `kanjiOut`: `B` (`B/J`); both are retained in existing files as inert fields. `receiveKana`: `eightBit` (`eightBit/soSi`); `transmitKana`: `eightBit` (`eightBit/soSi`); applicability is fixed by the codec contract |
| font | `mode`: `inherit` or `override`; `family`: null when inherited, otherwise requested installed-font name; `sizePoints`: null when inherited, otherwise 6-72 |
| retainedRows | `mode`: `inherit` or `override`; `value`: null when inherited, otherwise integer 100-100000 |
| logging | `raw`: false, `text`: false, `terminal`: false, `directory`: `Logs`. Optional `collision` accepts `error` (default), `overwrite`, or `append`. |

The optional JSON integer `logging.terminalUnwrittenCellThreshold` defaults to
10,240 when omitted, including in existing v1 profiles. Zero disables this
Terminal capture trigger. A positive value enables it when the total unwritten
cell count exceeds the configured value. Reject negative, fractional and
non-numeric values. Preserve an explicit zero on save. An unrelated edit can
leave an omitted field absent. Connect and reconnect capture the saved value
for that connection, including its later recording parts. See the
[Terminal counting and capture rules](terminal-log-format.md#unwritten-cell-threshold).

A profile belongs to one group when `groupName` is set. Trim surrounding
whitespace and compare group names ordinally without case. Accept at most 256
Unicode scalar values and reject embedded control characters. An omitted,
null, or blank value means ungrouped. The editor omits the field when cleared.
Registration caches the group name for navigation on startup. It is refreshed
on registration, verified profile edits, or a connection using the profile.
The group tabs meet the top edge of one rectangular frame containing the
search field and the details list.
The list shows the registered name, connection protocol, destination and file
path and fills the available space below the search field. Double-click a row
to edit its profile. The single-row context menu provides Connect, Edit, Duplicate,
favorite, Unregister and Delete profile file actions. The star in the first column
toggles favorite status. Clicking a column header sorts the displayed rows
and clicking the same header again reverses the order. The new-tab menu shows
named groups as submenus and ungrouped profiles at the root. Both the menu
and the list support [connecting multiple profiles](#connecting-multiple-profiles).
Right-clicking empty space in the profile list, including when it has no rows,
offers **New**. It opens the same editor as **Create new profile**.

The connection profile manager and every profile editor reserve a single-line
status bar at the bottom of the view, below the controls and outside the
scrollable content. The bar keeps its height when the message field is empty.
Showing, changing or clearing a message keeps the list, fields and buttons in
place. The manager's message field starts empty. The main window continues to
show the [selected vault's state](#vault-selection-and-operation-hosting) on the right.

In the editor, leave the progress field empty during ordinary input, credential
selection and confirmation prompts. If a save or a recheck is still running 500 ms after
the work begins, show **Saving changes…** or **Checking the previous save…**
respectively. Clear the progress message when the work ends. On a save or
recheck failure, show the reason in the editor's upper-right floating notice
until the user acknowledges it with **OK**. Keep the draft and any applicable
recovery action available. [Notification policy](notification-policy.md)

The selected vault's rename dialog can update reviewed registered profiles. The update uses the ordinary verified edit path and changes the matching name field. Connection trust is evaluated for the resulting file revision. See [Vault format and operations](vault-format.md).

When SSH is selected, the profile editor shows an **Authentication** page
for the username, method order, and saved credential references.
`connection.username` is required. It must
contain a non-whitespace character, contain no control characters, and fit
within 1,024 bytes of strict UTF-8. Preserve it without trimming, case folding,
or Unicode normalization. Selecting a credential changes only its reference.
[Saved SSH credentials](transports-and-authentication.md#authentication-and-user-facing-messages)

Always show **First authentication method** and **Second authentication
method**. Use **Password authentication** and **Public-key authentication**
for the method names and the corresponding credential field labels. A new
profile starts with **Password authentication** first and **None** second.
Offer **None** and the other method in the second selector. If both methods
are selected, choosing the second method in the first selector swaps their
order. Save only the selected methods, in order.

Show each selected method's credential settings immediately below its
selector. The first method's settings appear before the second selector.
When the second selector is **None**, omit its credential settings. Changing
or swapping the methods keeps draft credential references attached to their
methods, including while their settings are hidden.

Place **Allow keyboard-interactive authentication** below the second selector
and its settings, if shown, as a standalone checkbox.

Place **Select** and **Reset** side by side to the right of each credential
field, in that order. **Select** opens the picker for that credential type.
Choosing a vault entry sets or replaces the reference in the draft and displays
the entry name in the field. Cancelling either picker preserves the draft.

**Reset** clears the corresponding reference in the editor draft without
accessing or changing the vault. With an empty reference, the password field
shows **Ask at connection** and the saved profile asks for password entry when
that method is used. The private-key field shows **No key selected** when its
reference is empty.

When an SSH draft selects **Public-key authentication** as either method,
require a private-key reference before saving. If the reference is empty,
stop before writing the profile or updating its registration and show
**Choose a private key to use public-key authentication.** The draft stays
editable. If neither method is public-key authentication, an empty reference
is valid. The editor can still open existing profiles with an empty reference.

`enter` is `cr` (SSH/serial default), `lf`, or `crlf` (Telnet default).
`backspace` is `del` (SSH/Telnet default) or `bs` (serial default), as accepted
in `../drafts/terminal-interaction-issue.md`. `localEcho` is `off` for SSH,
`followRemote` or `off` for Telnet (default followRemote), and `off` or `on` for
serial (default off). Inapplicable stored terminal fields remain inert and
editable only when relevant. With sameEncoding=true the effective transmit
encoding equals receiveEncoding; keep the explicit saved transmit selection for
later use rather than interpreting it as a live override.

Encoding IDs: `utf-8`, `cp932`, `euc-jp`, `jis`, `cp949`, `cp936`, `cp950`,
`koi8-r`, lowercase `cp` plus the accepted OEM/Windows number, or `iso-8859-`
plus one of 1-11, 13-15. These are the 47 supported identities.
Profile IDs are content identifiers, distinct from local registration identity.

## Post-connection macros

The approved snapshot supplies both the connection settings and the complete
macro body. Validate the body before preparing logs or opening the transport.
Configure observation before startup output arrives. In a manual connection
attempt, run the body once after shell/PTY readiness for SSH, TCP terminal
readiness for Telnet, or successful port open/configuration for COM. An explicit
reconnect starts a fresh run using the newly admitted snapshot. Moving a tab
preserves its current session and run. Stop, a timeout or an ordinary macro
failure releases input after cleanup and leaves a healthy terminal connected.

The body accepts line and password-line sends, finite prompt waits, named prompt
alternatives, literal/regex patterns, initialized locals, boolean conditions,
blocks and early return. It uses the terminal's Enter and encoding settings.
Source diagnostics point into the body, starting at line one. The existing
macro input ownership, receive bounds, pause and recording rules apply.

Each password send resolves the named entry in the selected vault when reached.
The no-argument form uses the SSH profile's saved reference. Telnet and COM
use explicit names and display the existing plaintext notice. Profile files
carry the source and its references. Vault encryption and secret handling
follow the [authentication contract](transports-and-authentication.md).

An external macro's `Connect` runs the approved body before returning. The
body has its own locals and uses the same terminal, recording, input owner and
receive cursor. The caller sees the unread suffix and later output, and matches
stay consumed. Stop, failure and timeout in the body end the entire run. A
healthy terminal becomes available for manual input after cleanup. An empty
body lets `Connect` return at terminal readiness with the original receive
history available.

**Insert routine** puts editable statements at the caret. It can generate a
prompt-paced command sequence, Linux `sudo -i`, or switch `enable`. The
command sequence waits before each command, leaving the final prompt for the
next routine. Privilege routines confirm the privileged prompt. Set the next
routine's initial wait according to whether that prompt was already matched.

The profile editor uses the shared macro parser for completion, argument hints
and live source checks. Candidates depend on the caret position, the embedded
language subset and the locals in scope. An unfinished call shows its current
argument. An error is underlined in the body and explained below it with its
one-based line and column. Editing and checking require no session or vault.

Immediately after `==` or `!=`, use the shared type checker on the complete
left operand in its current scope, even when the right operand is empty. Offer
values that can start a compatible right operand. With an integer `n` and a
Boolean `flag` in scope, the right side of `(n == 1) ==` or `!flag !=` offers
`false`, `flag` and `true` both before and after the author fills in `false`
at that position. For a string comparison, a wait result named `reply` is
also a valid start because `reply.AlternativeName` yields a string. At the
start of an `if` condition, still offer `n` to start a comparison such as
`n == 1`.

When the left operand is unresolved, invalid, or has a type that the
comparison does not support, leave the right-side value suggestions empty.
For example, `n.AlternativeName ==` has no value suggestions. Correcting
`n` to the wait result `reply` immediately restores string-compatible
suggestions. Keep completion independent of diagnostics. An empty right
operand still reports the missing expression. Completing it in
`n.AlternativeName == "ok"` exposes the invalid member on the integer.

## Connecting multiple profiles

Implementation is tracked in [issue #83](https://github.com/TabTty/TabTty/issues/83).

In the **[+]** menu, show the number of profiles beside each named group,
for example **Production (5) ▸**. Clicking the group name or pressing Enter
on it opens every profile in the group immediately, without a separate group
confirmation. Hovering over the group, clicking its arrow or pressing Right
Arrow opens the submenu. Choosing a profile there opens that profile alone.

In the profile list, Ctrl+click toggles individual rows, Shift+click selects a
range and Ctrl+A selects every visible row while the list has focus. The
**All** tab allows selection across profile groups. When a search or group
filter changes, keep selected rows that remain visible and drop hidden rows.
Right-clicking a selected row preserves the selection. With multiple rows
selected, the context menu offers only the connection action and shows its
count, for example **Connect to 3 selected profiles**. Right-clicking an
unselected row selects that row alone and opens its single-row menu.
Double-clicking a row edits that profile.

With keyboard focus in the profile list and exactly one row selected, pressing
Delete on its own passes that row to the same function as the **Delete profile
file** menu command (`RecycleAsync`). That function owns confirmation and
deletion. Its confirmation shows the selected file's path and defaults to
**No**. On approval, move the `.ttty` file to the Windows Recycle Bin,
then remove its registration and the
trust for that location. If recycling fails, report the error and keep the
registration. With zero or multiple rows selected, Delete has no effect.
In the search field, Delete edits text. Holding the key starts at most one
deletion per press.

On each `Loaded`, the profile list subscribes once to profile saves, changes
to the selected profile folder, and registration updates from connections.
It reads the current registrations and loads their details. On `Unloaded`,
detach all three subscriptions and cancel the list's pending detail read.
A later load reads the current folder again. Ignore late results from an
earlier load. Each window's loaded list follows changes in group and last-used
time and shares its registration data with the new-tab menu.

When the list is loaded again for the same folder, a connection updates a
registration, or a detail read finishes, keep the current group tab selected
even if its last row moved elsewhere. Keep the search text, sort column and
direction, and the selected registration IDs that are still visible. If saving an
explicit edit moves the only selected profile while its list is displayed,
a group-filtered list follows that row to its new group. Creating a profile
still selects and scrolls to the new registration, switching groups or clearing
a search when needed to show it. See [#200](https://github.com/TabTty/TabTty/issues/200).

An open **[+]** menu keeps the displayed connection targets, group counts
and order until it closes. Registrations that join a group while it is open
appear the next time the menu opens. On a group command, check that every
displayed target is still registered under the same registration ID in that
group. If a displayed target has been unregistered or moved out, refresh the
menu with the current groups and counts and let the user choose again before
starting any connection. Additions alone do not invalidate the command.

When either command runs, capture the targets in their current submenu or
list order, including any column sort. Append one new terminal tab per target
to the tab group containing the **[+]** button or the profile list. Select
the first new tab. Opening a profile that already has a tab starts a separate
session. Completion order cannot reorder the tabs or change the selection.

Each attempt follows the ordinary [manual connection decision](profile-trust.md)
and authentication workflow. While one attempt waits for user input, the
others can proceed. If an attempt fails or the user cancels it, continue the
unrelated attempts. Report failures in the affected tabs. Attempts waiting
for the same vault unlock share its result under the
[existing unlock rules](#windows-activation-and-modal-order).

### Acceptance cases

| Action | Expected result |
| --- | --- |
| Select A and B in a group and connect from another window. Change the last-used time of B, then move B out of the displayed group through a connection update. | Usage sorting reflects the new time and a name sort keeps its chosen order. A reordering preserves both selections. Once B leaves the group, only A remains selected. The filter and search text stay in place. |
| Open **Production (3)**. In one run add a fourth member, and in another replace one of the three with a different registration so the count stays three. | In the first run the command opens the displayed three in order. Reopening shows four. In the second run the obsolete command opens no tabs and the updated menu lets the user choose from the current members. |
| Hover over **Production (5)**, then choose one profile. Repeat using the arrow and the keyboard. | Each navigation gesture opens the submenu. Choosing a child starts one connection. Clicking the group name or pressing Enter on it starts five. |
| In **All**, select rows from two groups, sort the list, then filter out one selected row. | The selected rows still visible remain selected. Right-clicking one shows their current count. The command opens them in the displayed sort order. |
| Select A and B, then right-click unselected C. | The single-row menu applies to C alone. Double-clicking C opens its editor. |
| Right-click empty space in the profile list while rows are selected, then repeat with an empty list. | Both menus offer **New** and open the ordinary editor for a new profile. |
| From one split, open A, B and C in that order while B already has a tab. Leave A's host-key prompt open until C connects, then cancel A. | Three new tabs appear in that split in A, B, C order, with A initially selected. C can connect while A waits. B's original tab stays open, and cancelling A ends only A's attempt. |

## Highlight set management

### Management tab

The management tab contains **Create new highlight set** at the top, one
compact framed list and a fixed one-line status bar at the bottom. Use the
themed controls and row height from connection profile and vault management.
Show each set's name and **Enabled** checkbox in its row. The set editor
contains the rule details and the editing buttons.

Double-click a row to open its editor. Clicking its checkbox toggles the set.
The row context menu offers **Edit…**, **Duplicate…** and **Delete…**. Right-clicking
empty space, including when the list has no rows, offers **New**, which takes the
same path as **Create new highlight set**. **Duplicate…** opens a new editor with
the source set's contents and fresh set and rule IDs. Saving creates the copy.

Save a checkbox change directly to `highlighting.json`. Publish the checked
state and its terminal effect after a verified write. On failure, restore the
last committed check state and show the reason. Each open management list
follows the shared committed catalog. Serialize catalog writes and apply each
operation to its target set in the latest committed catalog.

**Delete…** confirms the target and lists the affected terminal tabs. Explain
that profiles referring to the deleted set will open without highlighting and
show the missing-set warning. Keep their saved reference so the user can
resolve it in the profile editor. If the set editor has unsaved changes, have
the user save or discard them before deletion can proceed. A verified deletion
removes the row and the set's overlays and closes its editor if open.

### Set editor

Use a standalone, non-modal window with the themed heading, compact list and
fixed status bar used by the management and profile editor views. One editor
per saved set ID can be open. Reopening that set brings its editor to the
front with its draft. Keep the set name and **Enabled** fields in the editor.
Place **Create new rule** directly below **Enabled** and above the rule list.

The footer contains **Save**, **Discard changes** and **Close**. **Save** commits
one set and keeps the editor open. After a verified save, use the committed
state as the new editing baseline and update the management lists and terminal
tabs immediately. Report a failed save in the editor and keep the draft for
correction or retry. **Discard changes** restores the last saved values while
leaving the editor open. For an unsaved new set or copy, it restores the values
present when the editor opened. **Close** and the window close control ask for
confirmation when there are unsaved changes.

If a management checkbox save succeeds while this editor is open, update its
**Enabled** field and saved baseline to the committed value. Carry forward the
draft's other fields and ordered rules. Subsequent saves and discards use the
updated baseline.

Before saving a set edit or confirming a deletion, show known affected terminal
tabs across all windows, including disconnected tabs with retained output.
Identify them by their captured set ID and list each tab once, including when
it has multiple panes. After a verified change, follow the existing
[highlight reevaluation schedule](resources-and-validation.md#scheduling-and-immutable-results)
for retained and incoming output. A disabled set uses the underlying terminal
attributes. A deleted set also produces the existing missing-set warning.

### Rule list and priority

Show rules in evaluation order, with the first applicable rule winning. Align
the top of the `▲` button and the bottom of the `▼` button with the top and
bottom edges of the rule list frame. Place **High** directly below `▲`, **Low**
directly above `▼`, and **Priority** at the vertical midpoint. Connect **Priority**
to **High** with an upward arrow and to **Low** with a downward arrow. Both
arrows stretch with the height of the list. Give the buttons localized
accessible names and tooltips. They move the selected rule by one position
and are enabled when a move in that direction is possible.

On a rule row, the context menu offers **Edit…**, **Copy** and **Delete**.
Double-click a rule to edit it. **Copy** duplicates the rule's fields with a
fresh ID and inserts it immediately below the source. The empty-space context
menu offers **New**, which opens the same rule editor as **Create new rule**.
Either entry point appends a rule after the rule editor accepts it. Keep empty
list space reachable below the rows even when they fill the list. All rule
edits, copies, deletions and reorderings are part of the set draft.

Dragging a rule within its list shows the insertion position between rows or
at either end and indicates whether the drop will move or copy. A move keeps
the rule ID. A copy keeps the source and inserts a new rule with a fresh ID.
Apply the effect for the modifier keys at drop time. Only a valid drop applies
an edit. Keep the existing 100-rule limit for both menu and drag copies and
for creation.

| Modifier keys | Drop action |
| --- | --- |
| None, Shift, Shift+Alt, Ctrl+Alt, Ctrl+Shift+Alt | Move |
| Ctrl | Copy |
| Alt, Ctrl+Shift | Drop unavailable |

### Acceptance cases

| Action | Expected result |
| --- | --- |
| Open the manager and editor in English and Japanese and in both themes. Right-click a set row and the list's empty space. Double-click the same set from two lists. | The manager shows the compact list and checkbox. The row offers the three set commands and empty space offers **New**. Both double-clicks activate the same editor, with its draft and the three editor footer buttons. |
| Change a rule, save, then edit again and discard. Close once with a clean editor and once with a dirty editor. | The first save reaches all lists and affected tabs. The discard returns to the saved revision. Only the dirty close asks for confirmation. |
| Change a rule in an editor, then toggle that set in another window and save the draft. Repeat with a failing checkbox save. | A successful toggle reaches both views, updates the terminal and survives the later draft save. On failure, the checkbox returns to its committed state, the reason is visible, and the rule edit is still available. |
| Attempt to delete a set with an unsaved editor. Then discard the changes and confirm deletion with a split terminal tab and a disconnected tab using the set. | The first attempt requires resolving the draft. The confirmation lists each affected tab once. Verified deletion removes the row and styles, closes the editor and shows the missing-set warning on the affected tabs. |
| Create a rule from the button below **Enabled**, then create another from the empty area of a full list. Right-click a rule row and copy a rule. Move rules using the arrows and valid drops at both ends. Try the unavailable modifiers and copy at the rule limit. | Both creation paths open the same editor and append to the draft. The row menu shows its three commands. Each copy gets a new ID and each move keeps its ID. Evaluation uses the resulting order after save. The unavailable operations preserve the draft order and count. |

## Application stores

| File | Required payload besides common version fields |
| --- | --- |
| settings.json | `language`: `system` (`en/ja/system`), `theme`: `system` (`system/light/dark`), `bell`: `visual` (`visual/off`), `defaultTerminalFont`: family Consolas and sizePoints 11, `defaultRetainedRows`: 5000, optional `autoCloseDisconnectedTabs`: boolean, default `true`, optional `credentialVaultPath`: absolute `.tttykey` path or null for the default, optional `broadcastAcrossWindows`: boolean, default `false` (broadcast extension), optional `maxPasteTextBytes`: positive integer byte count, default `536870912` (512 MiB) |
| highlighting.json | `sets`: ordered array, initially empty; each has `setId`, `name`, `enabled`, `rules`; each rule has `ruleId`, `name`, `enabled`, `pattern`, `ignoreCase`, `style` |
| style | Nullable `foreground`/`background` as `#RRGGBB`; nullable booleans `bold` and `underline`; null inherits terminal attributes, never a lower-priority rule |
| profile-catalog.json | `registrations`. |
| state.json | `lastWindow` and optional `recordingMappings` for local log drive confirmations. Local to this PC and excluded from backup and restore. |
| registration | Independent `registrationId`, normalized opened location in `path`, optional `name`, `favorite`, nullable UTC `lastUsed`; missing status is observed locally |
| lastWindow | Normal bounds in DIPs, monitor identity/work-area/DPI observations, maximized flag; never restore minimized |
| Protected trust files | Three independent Windows-protected stores for profile trust, macro trust and SSH host keys. The [transport contract](transports-and-authentication.md#destination-and-host-records) defines the host records. |

Store one path per registration. The catalog opens the file at `path` and
derives its list name from the filename without the `.ttty` extension. New
registrations omit `displayPath`. If present, preserve it under the common
rule for unknown optional properties. An in-app rename updates only `path`
for the file location. Normal loading and recovery accept an otherwise valid
registration with no `displayPath`. After an in-app rename and restart,
verify the registration ID, favorite and last-used time before reconnecting.
Opening the editor from the new list name must open the renamed file.

A settings draft retains the revision at which editing began. Callers supply
only the preferences they change. One explicit **Save** validates all edits
from the settings form together. The form parses input text, and both draft
validation and file loading use the same value ranges. An invalid value keeps
all edits in the draft and leaves the effective settings intact. If another
window has saved a newer revision, preserve the stale draft and require review
before saving. The existing settings file operation verifies the write before
the application adopts the revision and applies effects such as a theme or
selected vault change.

Normal Save and settings recovery use the same adoption step. Once the file
outcome is verified, adopt the settings revision and any reserved selected
vault change together before notifying open views. A change of the effective
profile folder is the only settings change that triggers a profile detail
reread. When the folder changes, each open profile
list switches to the new folder's registrations and loads their details.
When it stays the same, let any detail read continue. Restoring a backup that
changes only the theme updates the appearance and preserves the list's group,
search, sort order and visible selection. External edits to a profile file
appear through the usual detail reads, such as when the list is opened again.

Preserve omitted optional fields and unknown optional properties at every
object level when saving a supported version. For example, an omitted **Copy**
shortcut uses the default binding. Saving a theme change leaves the shortcut
omitted. Explicitly disabling **Copy** records that choice and preserves the
other shortcut properties, including unknown ones. Continue to perform
documented save-time migrations such as the legacy log filename options.

Clarified whole-codebase architecture Q26 retains `maxPasteTextBytes` as an
application-wide user setting independent of connection profiles, alongside
shared immutable source storage in the existing resource budgets. It measures
one paste's actual selected Unicode text before target encoding at two bytes
per UTF-16 code unit, including unchanged CR/LF but excluding the terminating
NUL, allocation padding, metadata and other clipboard formats. Older supported
files without this optional field resolve to 536,870,912 bytes. Accept a positive
finite whole-byte integer with checked representation; zero, negative,
fractional or overflowing values are invalid, not an unlimited sentinel. Unit
presentation must not silently round the saved byte value. Use existing validated
Save/Cancel and persistence-failure behavior, with English/Japanese resources
explaining the source-size measure and per-operation scope.

A successful save changes subsequently started paste operations. Existing
capture, preview and send operations retain the limit captured at their start;
lowering it cannot truncate or cancel those operations. Cancel or failed save
changes no effective value. Text within the configured limit still requires
ordinary validation and [resource admission](resources-and-validation.md).
Q28-Q29's independent aggregate policy is superseded: add no aggregate-limit or
memory-percentage field/control. Paste delays/Remember remain application-run-only
as below. Candidate 6's final Q23 review was accepted on 2026-11-18; this
documentation change implements no file migration.

Language/theme/bell and saved rule content apply live after successful save.

Context menus and their submenus open without animation. This includes menus
opened from the tab strip or anchored to a button.

Drop-down controls in settings and other forms use the application's WPF
Fluent appearance, including the closed field, expanded list, selected row,
and keyboard focus. Apply the effective Light or Dark theme to the entire
control. Verify fixed-choice and editable drop-downs in an already open form
after changing the application theme or the Windows app theme in system mode.
Preserve the selected value or editable text through the change.

Open settings and profile editors share fixed-choice relabeling. Use stable
IDs for selection, change tracking, discard and save, including language,
theme, bell and profile inherit/override choices. Changing the display language
updates the selected label and the available labels wherever localized.
Protocol names keep their defined spelling. The draft values, their saved
baseline and Save and Discard availability stay intact. The SSH editor derives
second-method choices from the first method. A language change preserves both
selections and their credential fields. Changing the first method recomputes
the second method's choices, retaining whether a second method was enabled.
See [#201](https://github.com/TabTty/TabTty/issues/201).

Application logging defaults are stored as the optional strings
`defaultLogDirectory`, `defaultLogFilenameTemplate`, and
`defaultMacroLogFilenameTemplate` in `settings.json`. Legacy filename component
booleans migrate to text templates on save. The profile editor offers **If a log
file already exists** with **Error**, **Overwrite**, and **Append**. It saves
the selection in `logging.collision`. An omitted field means `error`. The
former `logging.allowOverwrite` Boolean has no effect. A macro can override
the policy for its connection through `logCollision`.
[Recording naming policy](../drafts/receive-logging-issue.md#log-filename-template-redesign)

The auto-close preference applies to subsequent ordinary disconnections and
cancelled reconnects after saving. Label it **Automatically close tabs on
normal disconnection**. Use this help text: “This also applies when you
cancel a reconnect. If a connection fails, times out, or ends with a
communication error, its tab stays open so you can see the cause.” Persist the
selection under the existing `autoCloseDisconnectedTabs` key.
Broadcast scope is captured at Start under Q181, while Q187's broadened
ordinary Stop command follows the saved global preference immediately. Q197
resets selection to all-selected when the scope mode changes; its next-Start
timing is confirmed in Q199. Never persist active
broadcast modes, target checks, per-window first-use/pending-reset state, or
split layouts. See [broadcast and split views](broadcast-and-split-views.md).
The terminal tab owns the outcome of its current connection attempt. Opening a
new tab starts an initial connection. Choosing Reconnect in an existing tab
starts a reconnect, including after a failed initial attempt. A disconnected
tab has neither a live connection nor an ongoing attempt. Its attempt ended
in an ordinary disconnection, cancellation, or failure. Use the recorded
outcome and whether the attempt reached [Connected](session-and-recording.md#ownership-and-lifecycle)
to select the displayed reason and automatic-close behavior.
Starting a reconnect clears the previous attempt's icon.
A previous connection name can supply the tab caption. A late notification from
an earlier attempt cannot mark or close the tab for the new attempt.

Offer **Reconnect** in the header context menu of a disconnected terminal tab
that can start another connection. The action reconnects that tab, even when
another tab is selected, using the ordinary manual reconnect workflow.

| Outcome | With automatic closure on | With automatic closure off |
| --- | --- | --- |
| Initial connection or reconnect fails or times out before Connected | Keep the tab with a warning icon | Keep the tab with a warning icon |
| A communication error ends an established connection | Keep the tab with a warning icon | Keep the tab with a warning icon |
| An established connection ends normally, locally or through an orderly peer close | Close the tab | Keep the tab with a broken-link icon |
| The user cancels a reconnect before Connected | Close the tab | Keep the tab with a broken-link icon |
| The user cancels an initial connection before Connected | Close the tab | Close the tab |

For either failure, retain the available output and the specific failure
reason. If an SSH reconnect ends before Connected and the tab has a previous
screen or a queued final frame, keep that output in the main pane. When the
new attempt received terminal data, the status bar points to **SSH messages**
in the terminal context menu. Show the new attempt's terminal output there
in a separate read-only view until the next connection attempt or tab removal.
Place the caption above a flat rectangular frame and associate it with the
output for assistive technology. Keep the terminal colors inside the frame.
Enable **Copy** on that view's context menu and through Ctrl+C when text
is selected. Copy only the selection in that view. Tab and Shift+Tab
between the output surface and its input control must preserve this
shortcut. Clearing the selection disables both ways of copying.
Keep that output separate from SSH banners and from the AI sharing target.
When no previous screen exists, show startup output in the main pane.

Show an exclamation mark in the header's connection indicator position
before the tab name. In the light theme, use a dark background and a light mark.
In the dark theme, use a light background and a dark mark.
The tooltip and accessible tab name distinguish a failed connection attempt
from an established connection lost to an error, in the selected language.
An error that leaves the connection live does not qualify the tab for closure.

Cancellation ends the affected attempt without a second connection-ending
confirmation. An individual cancellation leaves other attempts running. If
the user cancels a shared vault-unlock prompt, apply the initial or reconnect
rule separately to each affected tab. Tab removal follows the
[tab closure procedure](tab-and-window-closure.md).

Tabs retained after an ordinary disconnection or a cancelled reconnect show
the broken-link icon before the name. Their tooltip and accessible tab name
include the localized disconnected status.
The tab bar context menu's **Close all disconnected tabs** command
applies across every tab group in the current window, with either value of
the automatic-close preference. A terminal tab qualifies once its attempt
has ended in failure (including timeout), cancellation, or disconnection and
it has no live connection. This includes tabs with a warning icon
after failure or communication loss and retained tabs with a broken-link icon.
A live connection or an ongoing
attempt, including one waiting for authentication or other user input, stays
open. Settings tabs, editors, and other windows stay open. With no eligible
tabs the command is disabled.
Accepted architecture Q10, amended on 2026-11-16, makes both this user-invoked
bulk command and automatic disconnected-tab removal close the affected tabs'
associated transfer windows under the same cleanup/reporting policy as explicit
tab/window closure. Already disconnected targets have no connection warning;
existing necessary cleanup, reporting, and wait/loss choices still apply.
Disconnect or peer loss retains transfer results while the terminal tab is
retained. See the [closure design](tab-and-window-closure.md).
Closing the last terminal or settings/editor tab leaves its window open. This
applies to manual closure, automatic closure on disconnect, and the bulk close
command. A single-group window returns to its welcome screen. A window with
split groups retains its layout. The new-tab button remains available.
Font/retention defaults and profile-resolved values are captured at next
connection. Store selected values such as `system`, not only resolved OS values.
Keep paste delays/remember checkbox, temporary zoom/echo, unlock state, and tab
contents out of all persistent stores. Translations are locale resources with
stable identifiers, initially English/Japanese; system language uses Windows
display-language preference order with English fallback. Theme follows the
Windows app preference live and affects only surrounding UI.
Active window borders follow the Windows setting for accent colors on title
bars and window borders.

Limits: profile 1 MiB; settings 64 KiB; highlighting, profile catalog, local
state and decoded host records 16 MiB
each; JSON depth 16; host 253 ASCII bytes after IDNA,
paths 32760 UTF-16 units, advertised terminal type 64 printable ASCII bytes;
1000 highlight sets, 100 rules/set, 4096 pattern UTF-16 units; 10000 profile
registrations/host destinations; 32 required features of at most 64 ASCII bytes.
Unknown-property content counts toward the same size/depth limits. These are
internal bounded-loading limits, not promises of usable performance at all maxima.

Open the local state, profile catalog, highlight rule set and SSH host-key stores directly. One
bounded read checks the file length, reads exactly that many bytes, and checks
for EOF before schema validation. An absent path on open permits first-use
defaults. Empty, oversized, unreadable or invalid files, including a directory
where the file should be, take the existing store-specific failure path.
At startup, a damaged profile catalog, local state or highlight store can
offer a temporary read-only mode. An unusable host-key store ends the SSH attempt before any first-seen
key approval. Validate ZIP entries with the corresponding ordinary format
reader before publishing restored data. Preserve each store's publication and
recovery rules. [Settings maintenance](settings-maintenance.md)
See [#184](https://github.com/TabTty/TabTty/issues/184) and
[Microsoft's `File.Exists` behavior](https://learn.microsoft.com/en-us/dotnet/api/system.io.file.exists).

## Opening locations and registration

Resolve local app data through Windows. Unpackaged stores live under its
`TabTty` directory. Settings > Save paths includes the vault path and the
connection profile folder. The optional `profileSaveDirectory` setting in
`settings.json` accepts an absolute folder path or null for the default
`TabTty\Profiles` under the Windows Documents known folder. Creating or
duplicating a profile saves it as `<profile name>.ttty` in that folder. The editor
requires a name usable as a Windows file name and refuses to overwrite an
existing file. New saves and imports use the currently configured folder.

The profile name is the opened file's name without the `.ttty` extension.
Use it in the editor, registration list, connection menu, terminal tab and
profile-name placeholders in log filenames. Capture it when a connection
starts and keep it for that connection. The revised pre-release format derives
the name from the path and omits `displayName`. There is no migration from
pre-release profile or catalog data.

Open external profiles in place until the user chooses to import. Resolve the
log directory relative to the profile's opening directory. Accept ordinary absolute DOS/UNC paths and
ordinary relative log paths, normalizing separators and dot components. Reject
drive-relative `C:Logs`, root-relative `\Logs`, device namespaces, alternate
data streams, and embedded NUL. Do not expand environment variables or a tilde.
Long-path handling may use an internal extended prefix; it is not a new path
syntax exposed to users.

The profile editor explains that enabled recording opens the log destination
before the terminal connection starts. A UNC path, a mapped drive, or a relative
path beside a profile on a share can cause Windows to authenticate to that
share and store received output there. Explorer's Edit command opens the profile
for inspection without starting its connection or recording.

Registration identifies the normalized opened location, not the final link
target, file ID, or serialized profile UUID. Preserve case-sensitive-directory
distinctions; compare names using the owning directory's Windows semantics,
not unconditional lowercasing. Resolve equivalent short/long spellings when
the filesystem supplies them without merging distinct link paths. If location
equivalence cannot be established, keep separate registrations rather than
silently join histories. Relative logs continue to use the opened location.

Only files directly in the configured folder qualify for active registration.
Switching the folder switches the catalog shown in the list and connection
menu. It neither moves files nor registers files found on disk. Returning to
a previous folder restores its registrations, favorites and usage history.

For manual open and reconnect, use one local-state snapshot to look up the
registration at the opened location and decide whether to save usage. For a
registered attempt, update its UTC last-used time and current group, even if
a subsequent step such as authentication fails. Notify observers after the
save succeeds. This applies to **Connect once** at a registered location and
to **Import and connect** at the registered destination. An unregistered
attempt skips the usage save. Verify that neither the main state file nor its
backup is created or modified, including modification times. Pending publication
and temporary read-only state still govern writes.
See [#178](https://github.com/TabTty/TabTty/issues/178).

Saving a changed name in the editor renames the file within its current
directory, including when editing an external file. A registered rename
preserves the registration ID, favorites and usage history. If the requested
name would overwrite another file, keep the draft and let the user choose
another name. An external move or copy can be brought into the catalog as a
new registration with its own ID and history. An inaccessible old path can
remain visibly missing until removed. Use file identity and digest to detect
edit conflicts. Registration follows the opened location independently of
any matching serialized profile ID.

### Importing profile files

The profile manager offers **Import file**. The unregistered connection review
offers **Import and connect** for **Open profile…**, Explorer and other manual
opens and eligible reconnects. If the source is already directly in the
configured folder, register the file in place. For an existing registration,
**Import file** selects the existing entry without renewing its trust.

For other sources, create the configured folder if needed and copy the exact
validated bytes there. Preserve the source name if available. If it collides,
append the first available suffix starting at ` (2)` before the extension,
using the entire original stem. For example, a collision with
`server (2).ttty` when importing that name produces `server (2) (2).ttty`
if available. Check all occupied names, including unregistered entries, under
the destination directory's Windows comparison rules. Publish without
overwriting. A concurrent collision uses the next available name. Each
successful import from outside the folder creates a separate registration.
The source remains at its original path with its original contents.

Verify the destination version before completing its registration and
automatic trust. **Import file** ends there. **Import and connect** then
starts the connection with the verified bytes at the registered destination.
Relative log paths use that directory. The connection review explains the
change of base directory before the user chooses to import.

An incomplete or uncertain import cannot start the connection or be reported
as successful. Reconcile publication, registration and trust before reporting
the result. On failure, remove an owned copy only when it can be safely
identified and removed. Report the path of any copy left behind and how to
retry. A connection or authentication failure after a completed import leaves
the copy, registration and trust in place.
[Profile trust and reconnect decisions](profile-trust.md)

## Save and recovery

Keep an editor draft and original file identity/digest. Save validates, compares
the original snapshot, writes and flushes a same-directory candidate, replaces or
non-overwriting-creates, inspects actual outcome, then publishes the effective
revision. Profile edits use a `.bak` for verification and remove the owned
backup after the replacement is verified, including after successful reinspection.
Keep backups needed for unresolved saves and report cleanup failures without
undoing a verified save. Settings, highlights and the profile catalog preserve
their previous validated generations. For `state.json`, keep temporary artifacts
only while verifying a save or recreation. Protected trust stores use the scoped recovery
rules in [Settings maintenance](settings-maintenance.md#separate-stores-and-local-recovery).
Detected external changes require reload/review, never
merge/overwrite automatically. A failure
keeps the draft and last effective settings, reports actual outcome, and must
not falsely label Saved. File replacement is not a multi-file transaction.

If replacement reports an ambiguous outcome, compare target/candidate/backup
against expected bytes; freeze affected writes until the publication and required
preservation are resolved under the contract below. Never assume every error left
names/content unchanged. Corrupt files stay intact for explicit ZIP restore
where supported, recreation, temporary defaults, or exit. Temporary defaults keep
that store read-only until deliberate recovery or recreation. Preserve the
original under a noncolliding name as required by that store's recovery rules.
Treat a newer schema as its own error. Missing first-use files use defaults. Highlight failure
remains nonfatal; local-state save errors are coalesced and do not disconnect.

Temporary read-only defaults apply to application settings, highlighting, the
profile catalog and local state. A missing, corrupt, or unsupported profile
cannot start or reconnect a session; restore or explicitly save a valid profile
first. Host-store failures follow explicit recovery and must not silently turn
known hosts into unrecognized hosts eligible for fresh first-use approval.

### Completing a profile save after reopening the editor

The profile catalog coordinates save and recovery for all profile editors. It
uses the existing file operation to write the profile or recheck an uncertain
file outcome. Once the saved revision is verified, the catalog owns completion
of the original registration or rename request. The editor owns the current
draft.

When an actionable save recovery is pending, show its message and button side
by side in the editor footer, immediately above the row containing **Save**.
Keep the notice visible on every editor page. Show it after the interrupted
save and on reopening while the editor can still resume that request. Update
the message and button when the pending state changes. Remove the notice when
the request completes or can no longer be resumed. The status bar below the
buttons continues to show operation progress.

| Pending state | Message | Button |
| --- | --- | --- |
| File save outcome could not be verified | The file save result could not be verified. | **Check save result** |
| The file was saved and registration remains pending | The file was saved. Registration in the profile list is incomplete. | **Retry registration** |
| The file was saved and a requested file name change remains pending | The file was saved. The file name change is incomplete. | **Retry file name change** |

Save and recheck requests share the catalog's existing serialization across
profiles. A request for profile B waits while the catalog is processing one
for profile A. If A returns with registration pending, B can proceed while
A awaits the user's explicit recheck.

When the profile file is verified but its requested registration or rename is
unfinished, report both outcomes. For this application run, retain the saved
location, verified revision and outstanding part of the original request.
Closing a quiescent editor leaves that information available to an editor
reopened for the same file. Reopening alone performs no registration or rename.

When the user selects the recovery action, check the file against the original
save's location and revision and recheck the applicable registration and rename
conditions. If they still hold, finish only the outstanding work. Recognize a
step that already completed and leave the verified file contents intact.
If the file has been replaced or edited externally, report the difference
and leave the new revision untouched. Rechecking preserves any later edits in
the form as an unsaved draft. The original request's trust rules still apply,
including invalidation by a subsequent trust reset or unregistration.
Pending completion information expires when the application exits.

### Verified file operations

One shared module owns the complete physical operation for profile, application
store and encrypted vault publication: same-directory staging, access rules,
writer exclusion where required, write/flush, original-basis recheck, publication,
target/candidate/backup inspection and owned-artifact cleanup. Its interface
accepts complete typed requests for non-overwriting creation, existing-file
update or explicitly authorized restore. Format owners retain serialization,
schema validation, unknown properties, allowed locations, preservation policy
and effective revision adoption; the vault owner retains all cryptography,
secret ownership and credential-use decisions. Streaming logs and SFTP file
operations retain their own contracts. A profile save and registration/settings
save remain separate outcomes, without a multi-file transaction.

Admission is synchronous and does not wait on filesystem I/O. It reserves bounded
capacity and returns an operation ID with a read-only operation view before a
caller can cancel observation. Rejection transfers no ownership and changes no
files. Identity resolution, verification and I/O run in owned execution after
admission; acceptance alone does not permit mutation. Bind each accepted
request to its original editing basis and immutable candidate bytes, with
format-owner evidence of rules, identity/revision, length and digest. Neither
later draft edits nor another save may change that basis. Required copies and
buffers count against the limits. Do not expose a caller-managed staging or
cleanup protocol or a second public per-file owner. An ordinary caller awaits
one initial observation; bounded current status, reconciliation and actual
resource release can be observed separately without a required monitoring loop.
Discarding the operation view does not end owned work or impose a cleanup duty
on the caller.

Coordinate the normalized opened location, parent namespace and final name
before mutation, retaining the reservation through replacement and unresolved
outcomes. Coordinate known aliases and observed physical identities without
merging registrations or changing opening-path semantics. Track old and
installed identities separately; replacement can change the file ID. If safe
coordination of potentially conflicting work cannot be established, refuse or
defer mutation. Keep existing directory case/short-name semantics and per-format
access, lock and location rules. This provides no atomic compare-and-swap
against arbitrary external writers.

Compare each artifact using one bounded acquired image for its digest and
validation; do not combine facts from different reads into a single observation.
The three files do not form an atomic snapshot. Detected changes invalidate
the affected evidence. Equality with a previously authenticated encrypted image
can establish that vault generation without another unlock; independently
selected restore content needs its own authentication and schema validation.
The common module receives no keys, master password or plaintext credentials.
Verification and domain result handling do not run under a mutex they may need
to reacquire; logical operation admission remains held.

Report target evidence, required preservation, overall outcome and remaining
resources/artifacts separately, with the operation ID and a monotonically
increasing observation revision. Owners ignore obsolete observations rather
than reverse newer effective state. Filesystem return codes alone do not decide
whether publication occurred.

| Evidence after relevant issued work settles | Outcome and adoption |
| --- | --- |
| Candidate verified at target; all required preservation verified | Complete publication; the format owner may adopt the effective revision. Cleanup may still be pending. |
| Candidate verified at target; required backup/recovery copy missing or different | Known partial publication; retain prior effective state/draft and freeze ordinary writes. Report that the target changed and preservation failed. |
| Candidate verified at target; required preservation unreadable/unverified | Target publication is known, preservation unresolved; retain the same adoption restriction without hiding the known target fact. |
| Original update/restore target verified intact, or create destination verified absent | No effective publication by this operation; distinguish an intact original from a new file that was never created. Report candidate/backup side effects separately. |
| Unexpected revision or detected external change | Conflict; preserve observed external data and required owned recovery material. No automatic merge or overwrite. |
| Target missing/damaged or evidence unavailable | Distinguish absence/damage from inability to inspect; retain freeze/recovery restrictions. No automatic restore or empty reset. |
| Only cleanup fails or remains pending | Keep the verified publication result; report retained artifacts and actual-resource lifetime. Do not describe it as unchanged or nothing saved. |

Ordinary backup preservation concerns the previous validated generation. An
explicit restore instead preserves the exact observed original bytes, even if
damaged, under a unique recovery name; that copy is not a validated backup.
Partial publication is neither ordinary success nor an unchanged file. Reinspect
unavailable evidence, but do not loop or recreate a known missing artifact.
Explicit recovery or the next application run must establish the next usable
state; ordinary reopening cannot clear a partial/unresolved restriction.
Recovery is a new authorized operation. Transfer the target reservation without
a gap only once earlier potentially mutating work ends and the domain owner
selects recovery with the required evidence/artifacts still owned. Failed
recovery cannot clear the prior restriction. A later run validates actual files
normally; it does not retroactively make the previous save successful.

Observation cancellation ends only that wait. Serialize cancellation of work
against issuing publication: cancellation alone proves no publication only
when issue was prevented. Once mutation may have been issued, retain actual
work and inspect its result. Seeing an old/absent target is not final while issued
work could still change it. Concurrent reconciliation joins the same inspection pass
and never republishes, rebases or restores implicitly. Later reconciliation may
admit another pass; release of an earlier pass's I/O and verification resources
is not proof of current quiescence. Only retirement ends inspection admission.

Keep operation/close guards while actual I/O or owner-dependent verification is
pending. Once both have ended, allow editor closure or application exit with
partial/unresolved facts and target/recovery paths visible in the existing close
decision. Serialize this quiescence check and owner termination against further
inspection/verification admission. Late callbacks cannot use a released owner.
Leaving does not mark the draft saved, delete recovery files or approve degraded
adoption. If the application continues, compact evidence and write restrictions
survive view closure; later inspection uses retained non-secret proof or an
ordinarily authorized live domain owner. On exit, domain secret lifetimes end
normally. Operation IDs are not durable, and no journal, automatic recovery,
hidden process lifetime or post-process cleanup guarantee is introduced. The
recording five-/ten-second rules do not apply to these file operations.

The [paired profile-registration and trust update](profile-trust.md#trust-removal-and-pending-operations)
keeps its own durable evidence to resolve or undo a partial update. That
evidence does not extend the lifetime of a general file operation.

Set finite, versioned internal limits on operation records, owned bytes and
retained artifact count/bytes. Reserve capacity before admission/allocation;
reject or defer new work without effects when full. One conflicting target has
at most one potentially mutating/unresolved operation, apart from the explicit
recovery handover. Release large buffers after actual work ends when compact
evidence is sufficient. Never evict unresolved restrictions by TTL, cancellation
or memory pressure. Account for recovery ownership transfers explicitly; normal
user files and validated `.bak` files are distinct from transient/unresolved
artifacts. Delete only files whose ownership is established, not a replacement
at a reused candidate path. Retire only resolved, resource-free records; unknown
or retired IDs cannot replay publication and completed history stays bounded.
Existing preparation limits are not the entire commit/artifact budget. Fix exact
new limits in internal policy at implementation start and test at/beyond them;
no deadline can guarantee completion of unresponsive OS I/O.

The [accepted 15-case verification plan](../drafts/whole-codebase-architecture-deepening.md#candidate-3-verification-plan)
exercises the ordinary interface with real format/cryptographic validation,
controlled filesystem/time adapters and real-file integration, including UNC
only for formats supporting it. It is required future verification, not executed
evidence. Q7-Q11 of that review establish implementation readiness for this
design; implementation and prototyping still require a separate user request.

## Windows, activation, and modal order

One Windows-user application instance of `TabTty.exe` owns terminal and
standalone editor windows. Use an authenticated same-user local activation
channel with bounded operation kinds and paths for the profile and vault
actions, and generation-checked dispatch. Reject invalid operation/path
combinations. An invalid Edit request must never fall through to connection.
Before forwarding or accepting file paths or arguments, both processes verify
the installed TabTty peer and match its user, logon SID, Windows session,
elevation state and mandatory integrity SID. A mismatch or an unreadable token
ends forwarding before either process discloses paths or dispatches actions.

Admit file activations FIFO up to the [pending-open capacity](resources-and-validation.md).
While a blocking modal is active, queue without starting file-preparation
deadlines. Route profile connection requests to the last active surviving
terminal window, restoring it if minimized. Create a terminal window when none
exists and exit is uncommitted. Reserve tabs in the order received before
asynchronous loading. Apply the connection decision to each file and continue
preparation only for a permitted connection. Display its failure in its own tab. Q158's separate
profile and log 30-second deadlines begin when their respective stages run.
Standalone editors do not take part in last-active terminal routing.

On initial editor-only activation, display the requested editor windows. If
only editors are open, a normal launch without a file opens a terminal window
with profile selection. The application exits after the last terminal or
standalone editor window closes.
Only terminal and standalone editor windows count toward this lifetime.

Share one pending unlock interaction per vault file. All waiters for that file
observe its result. Cancellation or failure ends those attempts without prompt
loops. If the dialog owner closes, resolve or transfer the interaction to a
surviving window through the same coordinator. See
[vault ownership and cleanup](vault-format.md#secret-owners-and-cleanup).

Each terminal or form tab belongs to one tab group and its window. This
committed location stays at the source until destination insertion commits.
Commit changes only visual hosting. The profile list directs a connection to
its form tab's committed group. A failed insertion or cancelled drag preserves
the source placement, order and selection. Remove an empty source window only
after a successful insertion. A transfer guard prevents last-window
exit between hosts. File activation/close/transfer commits run in coordinator
order. Each session has one containing terminal tab. Multiple panes
inside the same tab are views of that session, not additional tab/group owners
(accepted Q165/Q170/Q172, 2026-11-13). Close confirmation cancellation resumes
deferred opens. Committed final exit rejects new opens and cancels pending
requests, without a hidden tray run. See [#203](https://github.com/TabTty/TabTty/issues/203).

Keep the identity of the tab when scheduling tab-specific work. At delivery,
use that tab's current committed window and group. For example, if a terminal
disconnects after its tab moves, the destination window applies the automatic
close setting to that tab. A cancelled or failed move leaves the source
responsible. A command directed at a particular window or group keeps its
original scope. A queued request to return focus to the source group can run
only while its original focus conditions still hold there.

The terminal's `WindowTab` subscribes once to caption changes and disconnects
for the lifetime of the tab. Moving the tab keeps those subscriptions. After
a move to another window and completion of queued work, the subscriptions
must hold no reference to the former host. Before applying a queued
disconnect, check that it still belongs to the tab's current connection
generation.

Use the same committed placement when presenting a pending SSH question. If
the tab moves from A to B while waiting to present it, show the question once
in B after a successful move or in A after a failed or cancelled move. If the
user is typing in another tab, keep keyboard focus there.

An unread reconnect destination-change notice follows its terminal tab when
a move commits. Even if the source window closes, the same notice appears
once in the destination tab's upper-right stack, where the user can read the
old and new destinations and select **OK**. When the tab is inactive, mark
it unread and announce the change once in a modeless window that identifies
the affected tab and leaves keyboard focus in place. The window and the
tab notice share one acknowledgement. Moving the tab preserves that state.
[Notification policy](notification-policy.md)

The [transfer window](file-transfer.md#transfer-window-and-operation-ownership)
is associated with its SSH terminal tab and current connection generation.
Detaching or moving that tab preserves its transfer window and work. Include
active file work in the owning tab or terminal window's close confirmation.
Disconnect or peer loss retains the transfer result while the terminal tab
is retained. Actual tab removal, including automatic removal, closes its
associated transfer window under the closure policy above.

Use per-monitor DPI-aware WPF windows. Keep normal bounds in DIPs and map to the
target monitor's current scale/work area, clamping on-screen. Initial normal
size is 1000x700 DIPs, minimum 480x320 where the monitor permits; reduce to the
work area if needed. Restore maximized separately. Detached windows use source
normal size near the drop. Coalesce layout notifications to the final grid per
layout transaction; changed grids go through the session resize contract.

### Restoring from the title bar

In a maximized main window, double-clicking empty title-bar space restores the
same position and size as the **Restore window** button. The title-bar hit area includes
the topmost visible pixel row wherever the pointer is over empty title-bar
space. Tab headers and window controls keep their own hit areas. A normal
window retains its resizable edges. [WPF title-bar hit areas](https://learn.microsoft.com/en-us/dotnet/api/system.windows.shell.windowchrome.captionheight?view=windowsdesktop-10.0)

Start with a visible normal window at a known position and size. Maximize it
and use the mouse to double-click the topmost visible row in empty title-bar
space. Verify that the window returns to its original bounds. Repeat at 100%
and at a higher display scale, including on a secondary monitor when available.
Check that normal-window edge resizing, tab and button clicks, and taskbar
access while maximized still work.

### Dragging a tab

Once a drag starts on a tab header, the header follows the pointer. In the
source tab bar, or in another group's tab bar in the same or another TabTty
terminal window, neighboring headers shift to leave one tab-sized space at
the proposed position. Moving back across a neighbor reverses the preview.
The space stays stable while the pointer is still and clears as soon as the
pointer leaves that bar. Releasing the button places the tab exactly where
the preview shows it, including first, last,
or as the first tab of an empty group. Unused space after the last header
accepts an append. Tab-bar command buttons keep their own hit areas.
Starting a drag on blank title-bar space still moves the whole window.

The tab list arrow and application menu button retain their normal click and
keyboard actions. When a primary-button press on either button crosses the
Windows drag threshold, dismiss any open menu and start a native title-bar move.
The move also restores a maximized window as a title-bar drag does.

TabTty handles a tab drag inside the application. Over the desktop, File
Explorer or another application, keep the ordinary arrow and the floating
tab header. External windows receive no drag or drop notifications. Explorer
items therefore stay free of drop highlighting and the pointer shows no
copy, move or prohibited-drop badge. If detaching is allowed, releasing there
moves the tab into one new window near the pointer. Passing over another
application on the way to a visible TabTty tab bar resumes the insertion
preview on entry. Only
the exposed window under the pointer can be a destination.

Previewing an order leaves the tabs in their current groups and keeps
reception and recording running in their existing states. Use the existing
[tab movement rules](broadcast-and-split-views.md#moves-closure-and-scope-boundaries)
to determine eligible destinations. Escape, loss of the drag or release over
an ineligible area inside TabTty clears the preview and keeps the original
placement. If the previewed destination disappears before commit, report the
failed move and keep the tab in its source.

Verify these cases with the mouse. [Implementation issue #148](https://github.com/TabTty/TabTty/issues/148)

| Gesture | Expected result |
| --- | --- |
| Drag B past C in A B C, then back before A. | The bar shows A C B, then B A C, before release. Release gives B A C. Repeating the drag and pressing Escape keeps that starting order. |
| Drag the only tab in a window between D and E in another window. | D and E make room before release. The source stays open until insertion succeeds. The same tab and session appear between D and E. |
| Drag across Explorer, pause over a folder, then enter an empty TabTty group on a second monitor. Repeat and release over the folder instead. | Explorer gives no drop feedback in either run. The first release places the tab in the empty group. The second opens one detached window near the release point and leaves the folder untouched. |

### Scrolling an overflowing tab bar

For each tab group, check whether all its headers fit with the scroll buttons
hidden. When they overflow, show the left arrow between the tab list and the
tabs, and the right arrow immediately to the left of the **+** button. Keep both
arrows in fixed positions while the headers scroll. Each press reveals more
headers in that direction and keeps the current tab selected. The tab bar's
mouse wheel still selects the previous or next tab.

The tab group under the pointer becomes current even on a partial wheel turn.
Each tab bar accumulates its own wheel delta. Every +120 selects the previous
tab and every −120 selects the next one, wrapping at either end. Reversing
direction discards that bar's previous remainder. A wheel event over a bar
with fewer than two tabs clears only that bar's remainder. A newly created
group starts at zero. Moving a tab leaves the remainder with its group, and
removing the group discards it.

Verify with two tabs in each of two groups. For left +60, right +60, right
+60, left +60, the first two events keep both selections, the third changes
only the right selection, and the fourth changes only the left selection.
When a wheel step selects a terminal tab, focus its terminal pane as usual.

| Tab bar position | Left button | Right button | Faded edges |
| --- | --- | --- | --- |
| All headers fit, including an exact fit | Hidden | Hidden | None |
| Left end | Disabled | Enabled | Right |
| Between the ends | Enabled | Enabled | Both |
| Right end | Enabled | Disabled | Left |

Recheck after a group is resized or its tab headers change. Verify that closing
or moving a tab, or widening the group just enough to fit all headers without
the buttons, hides both buttons and returns their space to the headers.
In a split window, scrolling one group affects only that group's tab bar.

Use the committed headers to decide whether the arrows and edge fades are
needed. When the headers fit exactly, dragging a tab from another group over
the bar shows the insertion gap and keeps both arrows and fades hidden.
Recheck with the added header when the drop commits.

Within each group, the latest explicit selection or scroll command determines
which headers are visible. For example, select the rightmost tab from the tab
list, then press the left scroll arrow. Keep the rightmost tab selected and
the bar at the position reached by the arrow, even if the earlier request to
reveal the selected header finishes later. A resize keeps that position
within the new scroll range. Choosing the rightmost tab from the list again
brings its header back into view.

## File Explorer and editors

In the unpackaged Windows 11 distribution, use **Register** or **Unregister**
under **Register TabTty file types with Windows** in the **Maintenance** tab to
change TabTty's Explorer registrations for the current account. Report results
in a dialog. [Settings maintenance](settings-maintenance.md#windows-file-types)

Register distinct Open and Edit verbs for `.ttty` and `.tttykey`. Windows
controls the default handler for each extension. The verbs below apply when
TabTty is that handler.
The **Show more options** context menu is sufficient for Edit. For multi-select
use the items Explorer delivers under its desktop verb selection limits.

| File type | Open, double-click, or Enter | Edit |
| --- | --- | --- |
| `.ttty` | Apply the manual connection decision to each delivered file. Register its opened location if the user chooses registration. Start a connection only for a permitted file. | Open one profile editor window per delivered file. Support multi-selection. |
| `.tttykey` | Open the vault editor for a single existing file. | Open the same vault editor for a single existing file. |

Process all admitted profile files independently. A file that fails to load
reports a file-specific error and does not cancel the other files' editor opens
or connection attempts. Preserve order as received, including when Explorer
starts separate invocations. Apply the single-file rule to each vault invocation.

TabTty's profile creation and editing use top-level windows. Edit from Explorer
uses the same profile form, layout, validation, and explicit save workflow as
TabTty's existing-file editor. An Explorer edit saves in the original directory,
including when it renames the file. It leaves import and connection to the
explicit connection workflow. Selecting a saved
credential explicitly may unlock the selected vault and select a reference.
Keep the SSH username editable with or without selected vault entries.
Opening or saving the profile does not unlock a vault. When
the user opens the password or private-key picker and the selected vault path
is missing or zero bytes, show master password setup first. After verified
initialization, open the ordinary picker with its empty list. Cancellation
returns to the editor with its draft intact.
[Vault initialization](vault-format.md#complete-vault-management-operations)

The connection profile editor uses the same full-width heading background as
the Settings tab in both light and dark themes.

In both profile credential pickers, show **Manage vault** with any number of
entries. Choosing it closes the picker, preserves the profile draft, and
opens or activates the management tab in an available main window. If only
the profile editor is open, show the standalone vault editor for the selected
vault. When the user returns to the profile and opens the picker again, load
the latest committed entries so they can explicitly select the intended one.

Use one standalone editor window per normalized opened location within each
file type. Repeat requests restore and activate that window, preserving its
draft. Profile edits from Explorer and the profile catalog use the same
location rules as profile registration. Copies at different locations can
open separate editors even when their serialized IDs match. Keep each window
bound to its opening location.

The vault management tab and standalone vault editor share one form and
management operations. The tab uses the selected vault. An Explorer-launched
window opens the requested file with its master password when needed. If the
file is the selected vault, both views share its unlock and committed revisions
with connections. A different file uses its own unlock and operations, leaving
the selected vault setting intact. Report missing, empty, malformed, and
unsupported files without initializing them on Explorer launch. Valid encrypted
manual backups with the `.tttykey` extension open as ordinary files.

The credential list and search field share one frame. Show sortable columns for name, type (including
the public-key algorithm), and fingerprint. Double-click a row to edit it. The
row context menu offers edit, delete, and the password entry's macro-reference
copy action. The Vault file section displays the absolute path as plain text
and contains file-level operations.

In both vault views, pressing Delete on its own with keyboard focus in the
credential list and exactly one entry selected passes that entry through the
same command handler as the **Delete…** menu item, including the call to
`VaultFileController.DeleteEntryAsync`. The handler presents the usual
confirmation, including the impact on referring profiles, with **No**
selected by default. Cancellation keeps the entry.
An empty selection or an unavailable command does nothing. Holding Delete
starts at most one deletion per press. In search and editor fields, Delete
edits text.

Reserve a single-line status bar at the bottom of the vault management tab,
standalone vault editor and credential edit dialog, outside the scrolling
content and below the controls. Use the view's message field for file-operation
progress and keep its height reserved when empty. Showing,
changing or clearing status text keeps the list, fields and buttons in place.

Leave the progress fields empty while the user edits a credential or answers a
confirmation. After **OK** and any required confirmation, show **Saving
changes…** in the edit dialog's status bar only if the vault save is still
pending after 500 ms. Keep progress for this edit in the dialog. Clear
the progress message when the save ends. A save failure appears in an
upper-right **OK** notice in the credential editor. Acknowledging it leaves
the failed save available for correction or recovery.

When the user chooses **Manage vault** and the selected file is missing or zero
bytes, prompt for a master password before opening the tab. Show the tab after
verified creation or guarded initialization. On cancellation, keep the current
view. The tab has no separate create command. If archive or a settings change
leaves the open management tab with a missing or zero-byte target, show that
state. The next **Manage vault** command offers setup. Keep
**Restore vault backup** available in the vault menu so a backup can be restored
before creating a new vault.

When **Unlock vault** creates or initializes the file, open or activate the
management tab in the issuing main window after success. The shared status
shows a successful unlock or initialization without requiring acknowledgement.

When Settings changes the selected vault, any open vault editor keeps its
target; the management tab and subsequent connections use the new selection.
Reuse the newly selected file's unlocked owner if its editor is open. Reject
the settings change as Busy before saving while affected work is active; a
later explicit save can apply it once that work has settled, as detailed below.
Show the target path for Restore and Archive confirmations. After an Archive
initiated in a standalone editor succeeds, show the archived path and close
the editor after acknowledgment. Restore and password changes keep the editor
open at the same path and refresh its state.

### Vault selection and operation hosting

Every main window shows the selected vault's state once on the right of its
status bar, starting with its first display. Keep it visible on the welcome
screen with no tabs, on terminal, settings and management tabs, and across
split views. A new window immediately shows the current shared state.

Show **Vault lock: Unlocked** whenever the selected vault is unlocked in this
application run, whether through the menu, a connection, a credential picker,
management, initialization, or its standalone editor. Otherwise show
**Vault lock: Not unlocked**, including at startup before first use and when the
selected file is missing or uninitialized. Reading the shared state for display
does not open, create or unlock the file. Relocking or changing the selected
vault updates every main window immediately. A standalone vault editor shows
the state of the file it opened. Unlocking another file there leaves the main
windows showing the selected vault's state. [Notification policy](notification-policy.md)

The vault menu shows **Unlock vault** while the selected vault is locked and
**Relock vault** while it is unlocked. Manual lock ends the shared unlock in all
main windows and the selected file's editor. The next use of its saved
credentials requires the master password again. Established sessions continue.
While dependent vault work is active, report Busy and let the user retry after
it finishes.

In the vault unlock prompt, show the localized **Credential vault path:**
label above the master password field. Start the full path of the file being
unlocked on the next line. Wrap long paths within the available width and
make both the label and the full path available to assistive technology.
Align the path text with the target-tab notice when shown. Leave vertical
space between the end of the path and the master password label.
Verify the layout in English and Japanese, including a long path.

For Restore and Archive, the main menu, management tab and standalone editor
each call the same file-bound operation for the requested action. The menu
and management tab target the selected vault at invocation. A standalone
editor targets its opened file. The target's owner admits the request once,
checks for conflicting work and reports the verified outcome to the initiating
view. That view hosts the prompts and presents the result.

Management tabs and standalone editors use the vault module's named complete
operations on a non-secret file-bound context. UI owners provide localized
forms, input, file pickers, required confirmation/impact display and window
hosting. They do not acquire an unlocked owner, wrap a mutation in serialization,
or call a separate refresh after saving. The shared vault owner publishes
committed metadata with its effective snapshot/root/revision; views can observe
current state after a notification failure without repeating the operation.
Contexts, subscriptions and operation views neither own roots nor prolong their
lifetime. A context is bound to its opening location and selected/editor role
epoch. Switching A-to-B-to-A does not revive the first A context; closing an
editor invalidates its context even if another role retains the file owner.

Keep the current Busy rejection before settings save when a requested selected-
path change affects active old/new vault work. Retain the settings draft and
effective selection; do not queue an automatic later settings apply. Once the
affected work has settled, reserve its role transition and validate the settings
revision before allowing the settings owner to publish. The reservation excludes
new conflicting work through completion. An unchanged selected path does not
create a role transition merely because other settings are saved.

The settings owner retains serialization, file outcomes and effective settings
adoption. Failure or partial settings publication keeps the prior effective
selected role and the settings store's restrictions. Verified settings adoption
and the reserved in-memory role/selection-epoch update form one ordered visibility
transition for new credential requests: no new effective path with an old
credential owner is observable. Once adoption occurs, UI closure or cancelled
observation cannot abandon the role transfer. Settings and vault files still
have separate physical outcomes; this is not a cross-file transaction.

Use the same coordination for settings restore/default recovery and later
adoption after settings reconciliation, not just the normal Save Settings action.
Initial startup loading is distinct from changing roles of existing owners.
Keep non-secret transition evidence if the settings outcome remains unresolved;
later adoption must reacquire valid ordinary roles rather than use an expired
owner. An admitted transition retains the old/new owner references needed by
actual work if an editor closes meanwhile. Promote a usable existing editor
owner on success; on failure, reevaluate release under the unchanged roles.
Quiescent unresolved metadata alone cannot extend an editor-only secret lifetime.
Preserve stale-location restrictions across switching away/back and keep every
standalone editor's original target.

Shared unlock participation belongs to admitted operations/connections, not
their observers. Cancelling an observation or disposing a subscription does not
remove that consumer. A consumer's explicit stop does not cancel other consumers.
The interaction coordinator may transfer a prompt to a surviving host or end it,
preserving the operation/target identity and invalidating old-host replies.
Shared prompt failure or cancellation ends its participants without a prompt
loop. Late/duplicate input replies have one cleanup owner and are never consent
for another target. Do not hold a reentrant physical mutex or occupy the expensive
KDF/import worker while waiting for UI input or confirmation.

The selected credential resolver checks exact references, role epoch and current
eligibility immediately before handoff. It clears a result invalidated before
handoff rather than retrying against a different vault. A valid handoff transfers
the credential to the existing authentication owner and lifetime; selection
change does not wait for all established terminal sessions to end or disconnect
them. Vault input and actual native-work cleanup remain under the
[vault operation contract](vault-format.md#complete-vault-management-operations).

Editor/application termination coordinates prompt hosting, operation-stop
requests, actual I/O/native/owner-dependent verification and new inspection
admission. Pending work retains required owners; quiescent partial/unresolved
outcomes may use the existing visible close decision, with paths and retained
artifacts reported. Context release alone never disposes a live root. While the
application continues, non-secret outcome/restriction records survive closed
views. Archive success ends the old usable owner after dependent work settles;
display failure after a verified archive does not undo it or authorize another
move. Keep the established acknowledgement/standalone-editor closure and normal
final-exit rules. No hidden lifetime or session-recording timeout is introduced.

### Editor acceptance cases

| Scenario | Expected behavior |
| --- | --- |
| Select two `.ttty` files and choose Open or press Enter | Evaluate each file independently. Connecting or registering one file does not decide the other. Use distinct tabs for permitted connections. |
| Select two `.ttty` files and choose Edit | Two editable windows and independent saves. With no running TabTty, the first launch shows only editors. Editing creates neither a registration nor a connection. |
| Reopen a profile under edit from the other entry point | Restore and activate the existing editor with its draft. A copy at a different location opens separately. |
| Open an editor with no resumable save, or complete a normal save | The editor footer shows no recovery message or button. |
| Leave the file save outcome unverified and switch editor pages | The message and **Check save result** stay together above **Save** on every page. Once the request is resolved, the notice disappears. |
| Reopen a verified profile whose registration failed, then choose **Retry registration** | The notice identifies pending registration. Opening alone leaves registration pending. Retrying completes registration once for the verified revision and preserves later draft edits. Retrying after external replacement reports the changed file. A trust reset cannot be undone by the old request. |
| Finish writing a profile but fail to complete its requested file name change | The notice offers **Retry file name change**. It checks the saved revision and finishes only the remaining work if the original request is still valid. |
| Start a save for B while the catalog is processing a save for A, then let A's registration update fail after its file is verified | B waits for A's catalog operation to return. B can then save independently while A's verified revision awaits explicit recheck. |
| One profile in a multi-selection fails to load | Report that path's error. The other admitted file actions proceed. |
| Open or edit one `.tttykey`, or select multiple vault files | Single-file verbs open one editor. A vault invocation carrying multiple paths is rejected before opening or unlocking a file. |
| Choose **Manage vault** with a missing or zero-byte target | Cancelling setup keeps the current view. Verified initialization opens the management tab. The backup restore command remains available in the vault menu before setup. |
| Archive the selected vault or switch to a missing or zero-byte target while its management tab is open | Show the resulting state without prompting. The next **Manage vault** command offers setup. |
| Start with a missing or locked selected vault and open a second main window | Each window shows **Vault lock: Not unlocked** on the right from its first display, including before any terminal opens. Displaying the state leaves the file untouched and does not prompt. |
| Choose **Unlock vault** with a missing, zero-byte, or existing valid target | Verified creation or initialization opens the management tab in the issuing window. After success, every main window shows **Vault lock: Unlocked** without requiring acknowledgement. |
| Unlock during a connection, then relock from another window | The right-hand state in every main window changes to **Vault lock: Unlocked**, then to **Vault lock: Not unlocked**, including in a window showing Settings. |
| Choose **Manage vault** in the profile password or key picker | The action is present with an empty or populated list. Preserve the draft, close the picker, and use the standalone vault editor if no main window is open. Reopening the picker shows current committed entries. |
| Change a selected vault entry in a standalone window | The in-app management view and the next credential lookup see the same committed revision without another unlock. |
| Edit a copy of the selected vault at another path | Save to the copy. Connections keep using the selected file. Closing the copy's editor releases its unlock. |
| Switch the selected vault from A to B while both are open | Each standalone editor keeps its target. Every main window shows B's existing unlock state. The management tab and subsequent connections use B. |
| Close the last terminal window with a profile editor open | Preserve the editor and its draft. A later normal launch opens profile selection. Exiting after the last editor closes ends the shared unlock. |
| Open an empty or missing vault via Explorer, or archive a valid vault in its editor | The empty or missing target produces an error. Successful archive shows the new location and closes its editor after acknowledgment. |
| With vault A selected, restore vault B in its standalone editor, then archive B from that editor | Restore refreshes the editor at B's path. Archive displays B's verified destination and closes that editor after acknowledgment. A stays selected and its file is untouched. |

Verify later: all save/recovery outcomes, unknown fields, duplicate IDs/keys,
same-ID copies, missing/removable profiles, relative paths through links, case-
sensitive folders, modal activation, last-tab transfer/close races, minimized
activation, and monitor/DPI removal. No such runtime validation has run.

Primary basis: [Windows paths](https://learn.microsoft.com/en-us/dotnet/standard/io/file-path-formats),
[case-sensitive directories](https://learn.microsoft.com/en-us/windows/wsl/case-sensitivity),
[final-path limitations](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getfinalpathnamebyhandlew),
[replacement outcomes](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew),
[Explorer verb selection model](https://learn.microsoft.com/en-us/windows/win32/shell/how-to-employ-the-verb-selection-model),
[Windows default apps](https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/default-apps-platform).
