# Portable credential vault

The [vault format](../specification/vault-format.md) specifies the encrypted
container, key hierarchy, validation limits and recovery outcomes.
[ADR 0008](../adr/0008-share-vault-ownership-with-file-editors.md) defines
ownership between the main windows and standalone editors.

## Selection and unlock

The selected `.tttykey` file serves all profiles, windows and macro credential
requests. Its master password unlocks it on another PC. Copying a vault and
profile leaves local profile, host-key and macro approvals on their own PC.
Other files opened in standalone vault editors remain independent.

The application shares the selected vault's unlock state across windows.
Locking it or exiting ends that shared state. Switching the selected file
changes the owner used by subsequent lookups. A standalone editor retains its
specific target. A pending lookup must still belong to the selected vault
when its result is used. Opening a tab or displaying lock state cannot itself
unlock or initialize a file.

## Entries and use

- Passwords and private keys share a case-sensitive name space. The SSH username
  belongs to the profile. Lookup uses the exact entry name and expected kind.
  Changing the selected vault or reusing a deleted name changes what a new
  lookup finds. An existing authenticated connection keeps its session.
- Updating or deleting a profile leaves vault entries intact. Renaming an
  entry can update reviewed profiles after verification. Each profile write
  has its own result. See [vault management](../specification/vault-format.md#required-operation-results).
- [Import a private key](../specification/private-key-import.md) from one captured
  file. Keep its source unchanged and store the validated key in the vault.
  Authentication on a second PC needs neither the source path nor its passphrase.
- Minimize the lifetime of master input, derived working keys and temporary
  credentials. Keep the root key only for the unlocked owner. See
  [secret handling](authentication-issue.md#secret-lifetime-and-diagnostics).

## Publication and recovery

Creation, editing, password changes, restore and archive bind user decisions
to inspected file contents. Verify the file before adopting changes. A cancelled
wait can leave work outstanding. Retain its ownership until the result is known.
Block conflicting operations and new secret use when the outcome is uncertain.
Reinspection must never issue the change again.

Check shared unlock and relock, editing a different vault, switching selections,
entry deletion and reuse, backup restore with a different master password,
uncertain replacement, archive, and last-window exit. See
[ownership checks](../specification/architecture-acceptance.md#persistence-and-vault)
and the [verification gate](../specification/vault-format.md#verification-gate).
