# Notification inventory

[Notification policy](../specification/notification-policy.md) · [日本語版](notification-inventory-ja-jp.md)

| Event | Where to look or respond |
| --- | --- |
| Connection progress, success, disconnection or error | Tab status and, for a disconnected or failed retained tab, its header. A missing or mismatched saved credential produces one report with the reason. |
| Reconnect to a different destination | Acknowledge the report showing both destinations. Typing can continue. |
| SSH host key, authentication, vault unlock | A decision or input dialog names the destination or vault. |
| Profile, recording destination or macro approval | Review the requested operation and its targets before continuing. Acknowledging an unrelated report grants no permission. |
| Closing a connected tab or window | A dialog requests consent. Cleanup status and possible loss remain visible until settled. |
| Telnet, local echo, font or highlight warning | Independent tab indicators cover clear-text transport, echo, fallback font and missing or suspended highlight rules. |
| Host mouse tracking or bell | The tab shows routing and a six-second hint on switching to the host. A visual bell flashes the visible status bar. |
| Paste or uncertain delivery | Review the text and targets when prompted. The source tab shows paste progress. Uncertain delivery retains the known extent and targets. |
| Recording | Tab status gives the part and state. A start failure fails the connection. A later failure stops the part and retains a report, including its recovery if available. |
| Broadcast | The right side shows scope, counts, cleanup and results once per participating window. Acknowledgement clears a report in all windows. |
| AI sharing and control | A dialog requests permission. The tab shows the sharing state and counterpart. Floating actions end sharing or take control. Report expired permission and delivery uncertainty. |
| Macro execution | Run-specific controls accompany the status and location. A macro question opens a dialog for that run. |
| Form work and validation | Show validation beside the field, progress after 500 ms in the owning bar and recovery actions with the draft. Keep important failures until acknowledged. |
| Vault and maintenance | The selected lock state appears at the right of every main window. Archive paths remain available. File associations and settings archive results use the maintenance dialog. |
| SFTP | Keep progress, failures and per-file results in the transfer window. Ask before overwrite or deletion. Show unresolved outcomes before closing. |
| Search, connection details or SSH message history | The user opens these views. Search has its own overlay and feedback. Details and history are read-only. |
| Startup with no owning window | A startup error uses an ownerless dialog. |
