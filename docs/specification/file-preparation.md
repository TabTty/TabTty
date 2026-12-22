# Connection file preparation

A new connection or reconnect prepares its files before opening the
transport. A remote share or a cloud placeholder can block even when the
location looks local. Keep provider calls off the UI thread. The app has
four shared slots for file preparation.

| Stage | Deadline | Completion condition |
| --- | --- | --- |
| Profile | 30 seconds | The requested profile has been read and validated. When the caller already reviewed a snapshot, use that snapshot. |
| Initial recording, when enabled | 30 seconds in total | Resolve the destination, check approval, claim names, open every selected file, complete the [append checks](session-and-recording.md#appending-to-an-existing-log) and write any required BOMs. |

Charge slot waits and provider time to the corresponding stage. No selected
format or filename retry starts a fresh clock. Time spent waiting for an
explicit destination decision is excluded. Recheck the mapping after
approval within the remaining time. Profile trust, log destination consent
and SSH host verification are independent decisions.

Expiry, cancellation and closure invalidate the attempt. Keep the slot for
outstanding OS work until it returns and cleanup finishes. Discard late
results and close any acquired handles. A late completion cannot start the
transport or take over a reconnected tab.

See [profile approval](profile-trust.md), the
[recording deadline example](session-and-recording.md#initial-recording-preparation)
and [profile and path rules](persistence-and-windows.md). A drive-relative
path such as `C:Logs` and a current-drive path such as `\Logs` are not
fully qualified destinations. Path normalization alone never implies
environment-variable expansion.

## Platform references

- [Microsoft I/O cancellation and responsive-worker examples](https://learn.microsoft.com/en-us/windows/win32/fileio/canceling-pending-i-o-operations)
- [.NET Task.WaitAsync contract](https://learn.microsoft.com/en-us/dotnet/api/system.threading.tasks.task.waitasync?view=net-10.0)
- [Cloud file placeholder hydration](https://learn.microsoft.com/en-us/windows/win32/cfapi/build-a-cloud-file-sync-engine)
- [Windows path formats](https://learn.microsoft.com/en-us/dotnet/standard/io/file-path-formats)
- [Explicit-base path resolution](https://learn.microsoft.com/en-us/dotnet/api/system.io.path.getfullpath?view=net-10.0)
- [Explicit environment-variable expansion](https://learn.microsoft.com/en-us/dotnet/api/system.environment.expandenvironmentvariables?view=net-10.0)
