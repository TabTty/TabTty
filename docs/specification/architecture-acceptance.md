# Ownership and cancellation checks

Use these checks when an operation can outlive the tab, window, file or
connection that started it. A cancelled wait returns control to its caller.
A pending operating-system operation retains its memory, handle and capacity
until it finishes. Late results can settle only the work that issued them.

## Sessions and recording

| Boundary | Check |
| --- | --- |
| Native library | Load a matching application-local library. Reject a missing library and a substituted library even if its external digest also changes. Check layout sizes before the first native operation. |
| Recording part | Delay preparation, a partial write, durable flush and close in turn. Reject partial group activation, retain the original writer through cancellation and admit retry only after release. Inspect the resulting bytes of every enabled format. |
| Receive cutoff | Interleave DATA and stderr, repeated EOF, pause, resume and final disconnect. Confirm one cutoff per part, including generated replies and any pending character. Test reverse SSH input after directional EOF. |
| Recording failure | Distinguish preparation and first payload failures from a later failed write. Keep a failed part incomplete when recording resumes. An old completion cannot stop its replacement. |
| Close | Hold a writer while closing a tab or window. Preserve cleanup ownership, the progress report and the user's choice to wait or accept loss. Verify the other tabs remain usable. |
| Telnet | Change negotiation and local echo inside a read. Keep commands out of payload, including escaped IAC, and preserve geometry and send order. Check failure of a consumer while the transport is still open. |
| Serial | Delay an open, cancel the wait and then finish the open and close. Preserve the device slot until release. Check short writes and overrun without affecting a replacement connection. |
| SSH writer | Interleave control traffic, terminal input and SFTP. Cancel before commitment and during a pending encrypted write. Distinguish the definite prefix, uncertain bytes and unsent suffix. Never replay a committed packet. |
| SSH channels | Supply early data to the bound receiver, interleave stdout and stderr, apply zero window credit and rekey. Keep flow control and close specific to each channel. |
| SFTP | Split frames at arbitrary offsets. Delay parser release, a mutation or local provider work across close and reopen. Keep uncertain final results visible and require fresh pane listings when the outcome is unknown. |

Use the [session checks](rust-session-validation.md), [recording test index](../drafts/recording-implementation-verification.md),
[recording collision fixtures](../../tests/TabTty.Core.Tests/RecordingCollisionContracts.cs),
[transport ownership fixtures](../../tests/TabTty.Core.Tests/ArchitectureOwnershipContracts.cs),
[serial fixtures](../../tests/TabTty.Core.Tests/SerialPendingIo.cs),
[SSH progress tests](../../tests/TabTty.Core.Tests/SshSendProgressTests.cs),
[tab closure](../../tests/TabTty.App.Tests/TerminalTabClose.cs) and
[transfer closure](../../tests/TabTty.App.Tests/TransferWindowClose.cs).
Compare output to the [Raw, Text and Terminal rules](session-and-recording.md#recording-formats)
and the byte examples for [Text](text-log-format.md) and [Terminal](terminal-log-format.md).
Verify [one UTF-16 conversion per ordinary scalar](native-terminal-core.md#verification)
and check the [file encoding and append cases](session-and-recording.md#verification)
independently of the native payloads.

## Persistence and vault

| Boundary | Check |
| --- | --- |
| Profile save | Hold an issued replacement. Keep the editor's draft, original identity and pending result. Reinspect the original operation without issuing a second write. Preserve omitted and unknown fields. |
| JSON stores | Validate the staged format for each store. Change the original or a recovery candidate before publication. Refuse to overwrite an unreviewed revision. Check missing files, occupied names, invalid content, failed cleanup and capacity exhaustion. |
| Vault publication | Keep a partial outcome bound to the exact encrypted image. Block further secret use and conflicting writes while uncertain. Reinspection adopts a verified result once. |
| Unlock | Cancel individual waiters, transfer a pending prompt and retire its original window. Reject changed files and stale consumers. Preserve unrelated valid waiters. |
| Credential changes | Bind edits to the entry and revision. Capture the key source once. Show committed metadata consistently in management and standalone views. |
| Master password | Exhaust input and work budgets, delay replacement and check locked and unlocked outcomes. Keep the proposed generation and its sensitive buffers with the operation until settled. |
| Restore | Change the backup or destination after confirmation. Verify both images before replacement and recover from a delayed or partial result while locked and unlocked. |
| Creation | Distinguish absent, empty and initialized targets. Interrupt before and after staging. A concurrently created file must survive. |
| Archive | Bind consent to the inspected file and a unique sibling path. Reinspect both paths on an uncertain outcome. Never remove an unrelated file that took an earlier path. |
| Selected vault | Change the setting while the destination editor closes. Adopt the verified path and matching owner together. A credential obtained before an A → B → A selection cycle cannot cross that cycle. |

See [file publication](../../tests/TabTty.Core.Tests/PublicationFaults.cs),
[store publication](../../tests/TabTty.App.Tests/StorePublicationFaults.cs),
[vault publication](../../tests/TabTty.Core.Tests/VaultPublicationTests.cs),
[vault file faults](../../tests/TabTty.App.Tests/VaultFileFaults.cs) and
[last-window ownership](../../tests/TabTty.App.Tests/VaultLastWindow.cs).

## Terminal, input and presentation

| Boundary | Check |
| --- | --- |
| Character data | Reproduce the pinned Unicode and emoji tables. Test variants, joined sequences, ambiguous width and clusters exceeding 256 retained scalars across reads. Check the retained spelling and the next grapheme boundary independently. |
| Snapshot | Compare drawing, accessibility, search, selection and AI reads against the same owned spans. Check active and parked views, reflow, eviction and edits that restore earlier text. |
| Paste preparation | Review a shared immutable source and bounded pages. Put an unencodable unit on the last page. No broadcast target may start before all applicable preflights pass. |
| Partial input | Interrupt a multibyte unit on TCP, serial and SSH. Finish the required encoded unit, restore JIS state and close an open paste bracket when safe. Echo only definite complete units. |
| Broadcast lifetime | Cancel during preparation, submission and return of held storage. Keep one source charge and per-target work reservations through actual release. Check each target's delivery facts separately. |
| Clipboard | Exercise UTF-16 source limits, odd byte lengths, CR/LF, supplementary characters and settings changes during review. Confirm the 512 MiB default and that a changed limit applies to subsequent captures. |
| Contention | Combine receive load, generated replies, held file work, cancellation and WPF tab switching. Check visible progress and exact payloads independently of timing. |

Use the [native terminal tests](../../tests/TabTty.Core.Tests/NativeTerminalContracts.cs),
[history checks](../../tests/TabTty.Core.Tests/HistoryProofs.cs),
[broadcast and split tests](../../tests/TabTty.App.Tests/BroadcastAndSplitViews.cs)
and [clipboard workload](../../tests/TabTty.App.Tests/ClipboardWorkload.cs).

## Evidence

Record the build, fixture, environment and result for each run. Distinguish
controlled I/O from a physical COM device, the Windows clipboard and an
independent SSH server. Keep unobserved cases open. See the
[desktop inventory](desktop-acceptance-inventory.md), [package measurements](wpf-rendering-validation.md)
and [resource and release criteria](resources-and-validation.md#implementation-and-release-gates).
