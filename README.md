# TabTty

TabTty runs on Windows 11 x64. Extract the whole folder and run `TabTty.exe`.
Keep its .NET runtime, native libraries and license files together.

To register TabTty file types for your Windows account, open **Tools →
Maintenance** and click **Register** under **Register TabTty file types with Windows**.
This adds TabTty to **Open with** for `.ttty` (connection profiles), `.tttym`
(macros), and `.tttykey` (credential vaults). It also registers Explorer icons
for those types and for `.tttylog` (raw and terminal session logs). Keep the
Assets folder next to the executable. Select **Unregister** in the same row
to remove TabTty's registrations for your Windows account.

To uninstall, close all TabTty windows. Open PowerShell in the extracted
folder using the same Windows account (no administrator rights needed) and run:

```powershell
Unblock-File -LiteralPath .\Uninstall-TabTty.ps1
powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File .\Uninstall-TabTty.ps1
```

Use the script from a ZIP you trust. Add `-WhatIf` to the second command to
preview the registry changes. The script removes TabTty's file type
registrations for the current account, shared by all extracted copies.
Windows default app choices are left alone; change them in **Settings →
Apps → Default apps** if needed. The script keeps application files, settings,
profiles, vaults, macros and logs. After it succeeds, you can delete the
extracted application files manually, keeping any data you saved there.
To register the file types again, use **Register** in Maintenance.

Use the menu button at the right of the tab bar to access File, Edit, View,
Window, Connection and Tools. Drag the empty area of the tab bar to move the
window. Its right edge contains the minimize, maximize and close buttons.
Settings, Maintenance, Connection profile management, Vault management, and
Highlight set management open as tabs. Open **SSH host keys → Manage** in
Maintenance to view and remove saved host keys. Close a tab with its × button.
Use the Tab list button at the left of the tab bar to jump to any tab in that
tab group. A faded edge indicates tabs beyond that edge. When tabs overflow,
use the left and right arrows beside **+** to reveal hidden headers while
keeping the current tab selected. Scroll the mouse wheel over the tab strip
to select the next tab (down) or previous tab (up).
Selection wraps at either end of the list.
Settings, profile editing, and highlight-set editing enable **Save** and
**Discard changes** when the draft differs from its saved or initial values.
Save applies the changes. Discard changes restores those values. Both keep the
editor open. The **Close** button in the same row asks for confirmation with
**OK** and **Cancel** if there are unsaved changes.
TabTty dialogs use the application theme. Windows file pickers use the
appearance supplied by Windows.

## Connections

Open the + menu next to the tabs and select a registered profile by name to
connect. Open **Connection profile management** from the + menu or **Tools**
to create, register, search, edit, duplicate or favorite profiles. Choose
**Create new profile**, select Telnet, SSH or COM and save. TabTty uses the profile name
as the `.ttty` file name and saves it in the folder under **Settings > Save paths**.
The management list selects the newly saved profile and clears the search if it
would hide that profile. New, edited, and duplicated profiles open in a
separate window. Use the category list on the left to move between sections in
the profile editor and Settings. Save keeps the editor open, and closing it
asks before discarding any unsaved changes.

To organize connection profiles, enter a **Group name** in the profile editor
and save. The management page has an **All** tab and tabs for each group,
with a search field above the details list in each tab. Double-click a row to
edit it or right-click it for other actions. Click a column heading to sort
and click the star at the start of a row to change its favorite status.
Profiles with a blank group name appear under **Ungrouped** and directly in
the + menu. Named groups appear as submenus in the + menu.

Choose **Import file** in profile management to add a file to your list. TabTty
copies external files into your configured profile folder and keeps the original.
The default folder is `TabTty\Profiles` in Windows Documents. The filename
without `.ttty` becomes the profile name.

Choose **File → Open profile…** to connect from an existing file. In Windows,
associate `.ttty` and `.tttykey` with TabTty to use these File Explorer commands.

- For `.ttty`, choose **Open**, double-click, or press Enter to connect.
  For an unregistered file, choose **Connect once** or **Import and connect**.
  A multi-selection starts one connection tab per file
  in the most recently active terminal window.
- Choose **Edit** for `.ttty` to open one editor window per selected file.
  When you change a profile's name and save, TabTty renames its file in the
  same folder. Look under **Show more options** for Edit.
- For `.tttykey`, choose **Open** or **Edit**, or double-click a single file
  to open its vault editor. The selected vault uses the same unlock state in
  the standalone window, the TabTty management tab, and connections.

For a profile received from someone else, choose **Edit** to inspect its
destination, credential references and recording settings before connecting.
When recording is enabled, TabTty opens the log files before connecting to the
terminal. An absolute UNC log path, or a relative log path in a profile opened
from a network share, can cause Windows to authenticate to that share and save
the terminal output there.

Profile changes take effect on the next connection. Font and retained-row defaults
also apply on the next connection. Language, application theme, bell and saved
highlight rules apply after saving. The terminal uses fixed black and white
defaults while honoring received ANSI colors. Language and theme follow Windows
settings by default. The UI falls back to English if the Windows display
language preferences contain no supported language.

Drag a tab header within its bar or into another window's tab bar. Neighboring
tabs move aside to show where it will land. Release to place it, or press Esc
to keep its original position. Release over the desktop or another application
to open the tab in a new window. Closing an active connection asks for
confirmation. **Automatically close tabs on normal
disconnection** is enabled by default and also applies when you cancel a
reconnect. Turn it off to keep those tabs with a broken-link icon. Failed
connections, timeouts, and communication errors keep the tab open with a
theme-aware `!` warning icon so you can read the cause. Right-click the tab bar and
choose **Close all disconnected tabs** to close completed disconnected tabs
of either kind in the current window. Closing the last tab leaves the window
open for new tabs.
Moving the last tab to another window closes the source window.

## Macros

Choose **File → Run macro** and select a trusted
`.tttym` file. Add each ordinary argument as a separate entry. You can also run
`TabTty.exe --macro "C:\ops\check.tttym" -- "argument with spaces"` or associate
`.tttym` with TabTty through Windows Open With. File association supplies no
arguments. For a new combination of macro source, declared constants files
and ordered arguments, TabTty shows the captured inputs before execution. A macro can send
terminal commands and submit saved passwords. **Cancel** is the default.
You can run it once or remember an allow or block for that exact combination.
Identical copies of the source and its declared constants files use the same
decision with the same arguments. To forget a decision, open **Tools → Maintenance**
and use **Manage macro trust**. Windows protects the local decision file for
your Windows account on this PC.
An external request that could read a remote source requires separate read
permission. A constants file that could require remote access needs read
permission on every launch route. An elevated run also requires explicit approval.

Start the source with `#tttym 1`. A macro opens a new tab and can connect using
one saved profile. Relative profile paths start in the macro's directory.
For example, this script opens a profile and waits for an exact prompt substring:

```text
#tttym 1
Connect(@"profiles\server.ttty");
WaitPrompt(Literal("$ "));
```

To share values across macros, save these declarations in `common.tttyc`.

```csharp
string Prompt = "$ ";
long TimeoutMs = 5000;
```

Add `#constants Common "common.tttyc"` after the version line in each macro.
After connecting, use `WaitPrompt(Literal(Common.Prompt), Common.TimeoutMs)`.
The run keeps the captured values through completion. An edit to a declared
file, including a formatting edit, selects the decision for the new contents.
Keep saved passwords in the vault.

Use the macro controls to pause, resume, or stop. A stopped macro leaves a
healthy connection available for manual input. After a recording failure,
retry recording and then explicitly resume the macro. If receive history was
lost, the tab offers a choice to continue or stop. To send a saved password,
pass its exact vault entry name to `WritePassword` or `WritePasswordLine`.
Right-click a password entry and choose **Copy macro reference** in vault management
to copy the quoted name. See the
[macro language reference](https://github.com/TabTty/TabTty/blob/main/docs/drafts/macro-language.md).

### Post-connection macros

Open **Post-connection macro** in a connection profile and enter the statements to run in that tab. Leave the field blank for an ordinary connection. SSH starts the macro once the shell is ready. Telnet and COM start it when the transport is usable, so the body can wait for a login prompt or explicitly send an initial Enter.

Start typing a name, or press **Ctrl+Space** to see completions at the caret.
Choose with **↑** or **↓**, insert with **Tab** or **Enter**, and dismiss with
**Esc**. For example, type `WaitPrompt(` to see its arguments. After the pattern
and comma, the hint highlights the timeout argument. If the body contains an
error, the editor underlines its location and shows the reason, line and column
below the field. You can check and correct the draft before connecting.

Review the body before trusting or importing a received profile. The `.ttty` contains the full body. On another PC, prepare any password entries it names in the selected vault. While the macro owns input, use **Pause** or **Stop** in the terminal tab. A timeout ends the macro and returns a healthy terminal to manual input. An explicit reconnect starts the body again after profile review.

Choose **Insert routine → Run commands in sequence**, enter `sw01>` and put
`show clock` and `terminal length 0` on separate lines. At the end of the
generated text, choose **Insert routine → Switch enable**. Enter `sw01>`,
`sw01#`, `Password:` and the vault entry name `Switch enable`. Use the
prompts from your switch. The command sequence leaves the final prompt for
the enable routine. If you append a routine after a preceding block has
already matched the required prompt, clear **Wait for the initial prompt**.

The following hand-written body performs the same sequence.

```csharp
var prompt = Literal("sw01>");
var privileged = Literal("sw01#");
var timeout = 10000;

WaitPrompt(prompt, timeout);
WriteLine("show clock", markReceiveBoundary: true);
WaitPrompt(prompt, timeout);
WriteLine("terminal length 0", markReceiveBoundary: true);
WaitPrompt(prompt, timeout);
WriteLine("enable", markReceiveBoundary: true);

var reply = WaitAnyPrompt([password: Literal("Password:"), ready: privileged], timeout);
if (reply.AlternativeName == "password")
{
    WritePasswordLine("Switch enable");
    WaitPrompt(privileged, timeout);
}
```

For Linux `sudo -i`, use the same conditional pattern with the user's shell prompt, the sudo password prompt, and the root prompt. On SSH, `WritePasswordLine()` uses the profile's saved password reference. An explicit name selects a separate vault password. Telnet and COM require an explicit name and display the unencrypted-transport notice before a password send.

The body uses the [macro language](https://github.com/TabTty/TabTty/blob/main/docs/drafts/macro-language.md) subset for line sends, prompt waits with timeouts, local declarations and `if` branches. It starts at line 1 with a statement or comment. Connection settings and shared constants are available in external macros.

An external macro's `Connect` returns after the post-connection macro succeeds.
The caller shares its receive cursor, so it can match unread text after the
last match. Stop, a timeout or any embedded error ends both phases. The tab
reports the embedded location and a healthy connection returns to manual use.

## Broadcast input

Right-click a terminal tab and choose **Broadcast Input → Start Broadcast**, or
use the same command under **Connection**. Check each terminal tab that should
receive input. The status shows the effective scope and how many selected
connections are ready. A terminal tab can supply input even when its own check
is cleared. Enter, terminal keys, committed text, paste and remote mouse
reports use each selected session's settings. Local scroll, selection and search
operate on the current view. Settings and profile editors have no target checkbox.

The first Start selects the existing terminal tabs in scope. Use **Select All
Targets** or **Clear All Targets** to change the selection. Stopping and restarting
with the same setting keeps the selection. Newly opened terminal tabs start checked,
and moving a tab to another window checks it for subsequent operations.
Reconnecting a tab preserves your selection. If the destination changes, the tab
shows both destinations in an upper-right notice until you select **OK**. If you
are working in another tab, a separate notification also offers **Show tab** and
keeps keyboard focus where you are typing.
Hover over a recipient checkbox to see its transport and destination.

To broadcast across windows, enable **Allow broadcast input across windows**
in **Settings → Tab behavior**. The next Start applies the new scope and resets
selection to all connection tabs in that scope. An active broadcast continues
using its current scope until stopped. While the all-window preference is saved,
**Stop Broadcast** ends broadcasts in every window.

A paste that needs confirmation lists each recipient’s destination and tab name in one prompt. During
paste or a remote mouse drag, the recipients stay fixed. **Stop Paste** ends the
remaining paste across all recipients. If sending fails, read the upper-right
report for each recipient's outcome before deciding whether to send again.

During a window-local paste or remote drag, tabs can move between groups in that
window. Wait for the operation to finish before moving a tab across that window's
boundary. All-window broadcast allows moves between windows during the operation.

## Tab groups and terminal panes

Use the icons at the right end of a tab bar to split its group top/bottom or
left/right, or to remove the group. An empty group closes immediately.
Removing a group with tabs moves them directly to the only remaining group
or asks for a destination if several remain.
The same commands are available under **Window → Tab Groups**.
Each group has its own tab bar. Drag an existing tab to a group's tab bar, or
use **Window → Move Tab** to choose a destination. A group's + menu opens a
connection from a saved profile.

Open **Window → Terminal Panes** or a terminal pane's context menu to split the
selected terminal view. Panes show the same connection. Each has its own scroll
position, selection and current search result. The search query, case setting,
and zoom are shared. Removing a pane keeps the session connected.

Drag a divider to resize adjacent regions. You can also focus a divider and use
the arrow keys. The group and pane menus provide commands to move focus between
regions. If the window becomes too small for an existing split, scroll the layout
to reach the other regions. Each application run starts with one group and no
inner splits.

## Credentials and host keys

The shared `.tttykey` vault stores named passwords and imported private keys.
Set its path in Settings, then choose Credential vault →
Unlock vault or Vault management from the Tools menu. If the file is missing or
zero bytes, these commands open master password setup and show the management
tab after creation. Set a password of 14–1024 Unicode scalars and choose Save
to create or initialize the vault. Unlocking applies
across all profiles and windows until TabTty exits or you change or archive
the selected vault. Copy the vault
with profile files when moving to another PC. Profiles refer to vault entries
by their exact, case-sensitive names.
Use encrypted backups before changing credentials. A backup retains the master
password used when that backup was made. Open **Vault management** to add or import
credentials. Search the list or click a column heading to sort. Double-click
an entry to edit it or right-click
for its actions. Use the Vault file section for backups, restore, and
master-password changes.
When renaming an entry, you can also update the registered profiles that use it.

The profile's saved-credential picker also opens **Vault management**. Reopen the
picker after adding an entry. Set the SSH username in each connection profile.
Multiple profiles can use the same vault entry with their own usernames.
During a connection, TabTty reports a missing or zero-byte vault or a missing
key and continues only if a permitted authentication method is still available.

Private-key import supports the agreed OpenSSH, PKCS#8, RSA and EC envelopes.
Encrypted source-key passphrases use UTF-8 and are discarded after import.
Import leaves the source file in place. Keep the master password and backups
available separately. The application cannot recover a forgotten master password.

To start over, choose Credential vault → Archive vault and start over. TabTty
moves the existing vault to a unique sibling file. The next unlock or management
request initializes a new vault at the configured path. Select new credential
entries in any profiles that referenced the archived vault.

Before trusting a new or changed SSH host key, compare its fingerprint with one
obtained independently from the server administrator. During keyboard-interactive
authentication, the SSH server shown above the questions receives your answers.
Use the TabTty vault master password only in a local vault dialog.
Manage saved host keys separately from credentials.

New profiles start with SSH selected. Telnet uses manual login and sends passwords,
commands and output in clear text. The connected tab identifies Telnet as unencrypted.

## File transfer over SSH

Right-click the header of a connected SSH tab and choose **File transfer**.
The left pane starts in Windows Documents. The right pane starts in the
server's default folder for the SSH account shown in the window. Edit either
folder path and press Enter to navigate, or use **Parent folder** and **Refresh**.
Select files or folders and use **Upload** or **Download**, or drag the selection
between panes. Dropping onto a folder copies inside it. Dropping on a file or
blank space copies into the displayed folder.

TabTty merges matching folders and preserves items that exist only at the
destination. For a matching file, compare the names, sizes, and last-modified
times, then choose **Overwrite**, **Skip**, or **Cancel**. Cancelling keeps files
already saved. Use **Retry failed items** to start those items from the beginning
while the original connection remains available. Remote file names use the tab's
effective transmit encoding when the transfer window opens.

TabTty marks files downloaded through SFTP with the Windows Internet zone
(Mark of the Web). Choose a destination that supports named streams, such as
NTFS. If the mark cannot be saved, the download fails before replacing or
creating the final file.
Only your Windows account receives access to downloaded files, including
temporary files and replacements in shared folders. To share a completed
download, grant access through the file's Windows Security properties.
Uploads request owner-only read/write access (0600) from the server when
creating a file. The server controls the resulting access permissions.

Both panes can create folders and rename or delete files and folders. Deleting
a folder includes its contents. Remote deletion is permanent. Windows recycling
is used for local deletion where available. If the tab disconnects, check the
results in the transfer window and reopen file transfer after reconnecting.
The server must support the SFTP v3 subsystem. Remote overwrite also requires
safe replacement support.

## Recording and terminal input

Select any combination of formats in the profile before connecting. Leave
all three unchecked to disable recording for the connection. A relative
profile directory for logs starts at the folder containing the opened profile.

| Choose | File | What it saves |
| --- | --- | --- |
| [Raw](https://github.com/TabTty/TabTty/blob/main/docs/specification/session-and-recording.md#receive-and-display-operations) | `.raw.tttylog` | Received terminal bytes after protocol processing, including controls and malformed sequences. |
| [Text](https://github.com/TabTty/TabTty/blob/main/docs/specification/text-log-format.md) | `.log` | Characters and controls in receive order. TAB, CR and LF pass through. Other controls use markers such as `!![[SGR:31]]!!` for red text. |
| [Terminal](https://github.com/TabTty/TabTty/blob/main/docs/specification/terminal-log-format.md) | `.term.tttylog` | Display results. The normal screen contributes surviving unwritten content. The alternate screen contributes its full contents on exit or orderly recording stop. |

In **Session logs**, choose one **Log file encoding** for Text and Terminal.
The default is **UTF-16 LE (with BOM)**. Choose **UTF-8 (without BOM)** for
tools that expect UTF-8. Turning off both formats disables the selector and
keeps your choice. Raw and the terminal's receive and transmit encodings are
independent of this setting. Manual and macro connections use the reviewed
profile. Resume and retry keep that choice. Reconnect reads the profile again.

**Append** requires read and write access to each Text and Terminal file,
including new and empty files. TabTty [checks the start and end](https://github.com/TabTty/TabTty/blob/main/docs/specification/session-and-recording.md#appending-to-an-existing-log)
of each nonempty file in these formats. Raw needs no read access or encoding
check. If a required read fails or TabTty detects an incompatible encoding
or a partial final character, recording cannot start. Check the file and its
permissions or choose a new filename.

Raw and Text exclude local echo. Terminal includes it when enabled. Text
returned by the peer can appear in every format, including echoed passwords.

Pause finishes the current part for all selected formats while reception
continues. Resume opens another part using the connection's filename template
and collision policy. Failure to prepare a part or write a format's first
payload prevents connection or disconnects the session. A later write failure
stops the group and leaves the connection usable. Retry starts a new part
without replaying uncertain writes. A slow close offers continued waiting or
explicit close with possible loss of pending data.

Paste shows a preview for text containing CR or LF or exceeding 1 KiB in
UTF-16. Set the character and line delays separately from 0 to 10,000 ms.
Remembering delays applies across windows for that application run.
Stop Paste preserves completed input boundaries and finishes an active bracketed
paste wrapper when the connection remains usable. The initial defaults are zero
delay with remembering disabled.

Use the terminal context menu and keyboard shortcuts for copy, paste and literal
search. Search covers normal retained output. To select text while the host
receives mouse input, right-click the tab and choose **Use the mouse in TabTty**.
To return mouse input to the host, use the tab or terminal context menu.
Named highlight sets style only regex matches, with earlier rules taking
precedence. If a rule times out while evaluating visible lines, TabTty suspends
it for that tab. You can resume it explicitly.

## AI collaboration

Open a terminal tab's context menu and choose **Set up AI collaboration**.
Register the supplied executable and its stdio argument in your external MCP
host. Start TabTty before the host connects its integration. Under **Share
output with AI**, match the pairing code to the one shown by your host and
check the executable path and process ID that Windows reports for the process
that launched the bridge. Some hosts use a helper process. The host's display
name is self-reported. The launcher details identify a local process and do
not authenticate the AI product, model or individual chat.

Permissions apply to the selected bridge connection. A second connection starts
with no shared tabs, even if it reports the same name. Restarting the bridge
requires fresh sharing and a new input grant. Several chats using one bridge
connection may use its permissions.

Sharing starts in read-only mode. The AI can inspect the live terminal and the
text the tab still retains. Choose **Give control to AI** to allow terminal input.
An eye marks read-only sharing, and a terminal with a play symbol marks AI
control. The status bar shows the counterpart. **Take control from AI** stops
new AI input and keeps sharing active. If terminal input needs cleanup, wait for
**Taking control** to clear. **End AI sharing** revokes reading and input. Data
the integration already received remains with that integration.

An attached integration keeps its granted access when you lock Windows, switch
users, or disconnect Remote Desktop. To stop access before stepping away,
choose **End AI sharing** in the tab's status bar.

Choose **End AI sharing** before entering a password or one-time code in the
terminal. Whenever you share a tab, the integration can read its current screen
and retained history, including output from before sharing and from intervals
when sharing was off. This includes text echoed locally or by the remote system
and text hidden by terminal conceal styling. If sensitive text reached the
screen or history, keep that tab unshared and use a fresh terminal session for AI
collaboration.

Shared tabs cannot be broadcast targets. An active or paused macro keeps its own
input authority while the AI can inspect its shared output.

For closed-network operation, provision the AI host, its inference runtime, and
the model before use. Configure the host to use local inference or a server
allowed by that network. The TabTty package contains its stdio bridge and
runtime.

## Application files

Unpackaged application data resides under `%LOCALAPPDATA%\TabTty`. Settings,
highlight sets, profile registrations and local state use separate JSON stores.
Windows protects the separate files for profile trust, macro trust and SSH host
keys. In **Tools → Maintenance**, use **Manage application settings** to back up,
verify or restore a ZIP with settings, highlights, profile files and their
registrations. Save the vault separately from **Manage vault**. Local state and
trust records stay on this PC. Removing a registration preserves the profile
file. Deleting a profile file requests the Windows Recycle Bin.

TabTty sends no telemetry and provides no automatic updater.
Updates replace the extracted application folder while
profile, vault and application data remain in their chosen locations.

[Architecture and specifications](https://github.com/TabTty/TabTty/blob/main/docs/README.md)
