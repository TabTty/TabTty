# Connection profile trust validation

Use the [connection matrix](profile-trust.md#connection-decisions) and
[acceptance cases](profile-trust.md#acceptance-cases) with an isolated test
account. Build the [Release solution](implementation-readiness.md#build-on-windows).
Run the App test executable with `--profile-trust`, `--macro-profile-connect`
and `--post-connection-macro` separately.

## Coverage

| Check | Coverage |
| --- | --- |
| Windows Release solution build | App, Core, MCP bridge, and test assemblies |
| App profile-trust acceptance | Source-read cancellation, manual and macro choices, registration of the reviewed bytes, re-review after an external edit, main-window and standalone editor saves, registration removal, reset across registered and unregistered locations, a stale reply after reset, and Japanese actions |
| Windows recording destination acceptance | Real Windows drive reassignment using a temporary test drive, recording retention at the reviewed location, rejection of a changed location at open and resume, and retry after restoring the mapping |
| Core and App suites | Saved profiles, terminal connections and input, recording, SSH and vault interactions, macro launch and allow/block reset, and window behavior |
| Desktop integration | Editor file publication and recovery, terminal close, broadcast and splits, and AI collaboration |
| Loopback SSH fixture | SFTP batch copying and transfer-window close |
| Packaged MCP smoke test | Separate attachments, discovery, GUI activation, and failure reporting when the GUI is absent |

For import, compare the copied bytes and effective location with the
reviewed source. Exercise name conflicts, registration failure, repeated
opening and reconnect after a move, edit or unregistration. For a profile
with an automatic macro, verify that the complete body is reviewed before
approval. Check that approving a standalone macro does not by itself authorize
a profile. When removing trust, delay a pending answer and confirm it cannot
restore the removed record.

## External checks

Use real COM hardware for bidirectional transfer after profile approval.
Use a disposable SMB share for network source consent and two targets for
drive reassignment. Fail the remap while the connection decision is pending,
at open and on resume. Keep these checks distinct from the local drive fixture.

See the Microsoft references for
[WNetGetConnectionW](https://learn.microsoft.com/en-us/windows/win32/api/winnetwk/nf-winnetwk-wnetgetconnectionw)
and [CredDeleteW](https://learn.microsoft.com/en-us/windows/win32/api/wincred/nf-wincred-creddeletew).
