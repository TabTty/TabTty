# Authentication and secret handling

Use the [SSH boundary](../adr/0001-own-ssh-client-with-openssl.md),
[transport and authentication contract](../specification/transports-and-authentication.md)
and [vault format](../specification/vault-format.md) together.

## Permission and identity

1. Review the [profile location and contents](../specification/profile-trust.md)
   for this connection, including its credential references, logging settings
   and executable post-connection body. A standalone [macro approval](macro-specification.md#remembered-macro-trust)
   does not grant permission to connect to an arbitrary profile.
2. Verify the SSH exchange signature and match the destination, port and host
   key. Ask about first-seen, additional or changed keys as specified in
   [host records](../specification/transports-and-authentication.md#destination-and-host-records).
   Reject a bad signature before prompting for trust. Recheck changed keys on
   rekey. The local host-key store is independent of the portable vault.
3. Enter SSH user authentication only after protection and host verification.
   Use the profile username and try the offered, configured password and
   public-key methods in profile order. If enabled, keyboard-interactive is
   the lowest-priority eligible method at each stage. It can be the only
   eligible method. A partial success changes the next stage.
4. Look up a saved credential by exact name and kind when needed. Handle
   missing entries, kind mismatches, cancellation and rejected authentication
   distinctly. Keep password, key passphrase and keyboard-interactive input
   specific to the request. Display server text as remote content.

Telnet and serial sessions treat remote login prompts as terminal data.
A user or a [macro](future-macro-design.md) can respond after connection.
The application provides no transport encryption on those connections.

## Secret lifetime and diagnostics

- Keep persisted secrets in the encrypted portable vault. Retrieve the selected
  credential when needed. Report storage/read/deletion failures accurately; never silently
  substitute plaintext files, improvised cryptographic algorithms, or retention
  beyond the specified lifetimes.
  An explicit operation may continue without saving when appropriate, but the
  UI must not report a failed save as successful.
- Minimize plaintext lifetime and copies through input controls, encoding,
  native interop, and SSH message construction. Define ownership and cleanup of
  secret buffers, clearing buffers under application control before releasing
  them. Localize unavoidable immutable-string use; neither SecureString nor
  garbage collection is evidence of complete erasure or dump resistance.
- End use of source-key passphrases and import buffers when import finishes,
  fails, or is cancelled. End use of temporary passwords, decrypted authentication keys,
  and their working buffers when authentication succeeds, fails, is cancelled,
  or disconnects. Apply this to temporary copies of persisted credentials too.
  SSH traffic keys have a different required lifetime during an active session
  or rekey; clear obsolete traffic keys at the end of that lifetime. Vault unlock
  keys follow the selected vault’s unlock lifetime.
- Exclude application-managed secret values from diagnostic logs, exception
  details, telemetry, command-line arguments, environment variables, settings,
  generated macro source, and exports. Authentication-event diagnostics may
  describe results without storing passwords, private-key material, or arbitrary
  challenge responses.
- Complete SSH host-key trust and cryptographic verification before sending
  user-authentication requests or proofs. Delay secret retrieval or key decryption
  until needed after that decision where possible. Require SSH encryption and
  integrity protection before password authentication.
- Keep credentials behind the vault API. A macro can request a password send
  by reference. It cannot retrieve the value as a variable. Limit plaintext
  to the send and its necessary cleanup. Check the caller's authority again
  before submission. Vault encryption protects the file at rest.
- Check actual temporary copies and cleanup paths. Immutable strings, process
  dumps and operating-system copies limit what cleanup can guarantee.

## Terminal recording

Application-managed secrets and SSH authentication exchanges stay out of
generated local echo and terminal recording. [Raw and Text](../specification/session-and-recording.md#recording-formats)
exclude local echo. [Terminal](../specification/terminal-log-format.md)
can include visible manual input when local echo is enabled. A peer can
echo a password back into any format or a shared terminal. Do not retain
credentials for redaction or change Raw payload bytes to mask output.

## Verification

Check malformed host proofs, first and changed keys, authentication priority
and partial success, cancellation during shared unlock, deleted or renamed
entries, remote echo and error reports in both UI languages. Review changes
to authentication, secret handling and dependencies against the guidance
in [AGENTS.md](../../AGENTS.md#authentication-and-secrets). Document material
deviations and their rationale. See the [session fixtures](../specification/rust-session-validation.md)
and [key import checks](../specification/private-key-import.md).

## References

- [Microsoft file activation validation](https://learn.microsoft.com/en-us/windows/apps/develop/launch/handle-file-activation#remarks)
- [OWASP safe parsing and input validation](https://cheatsheetseries.owasp.org/cheatsheets/Input_Validation_Cheat_Sheet.html)
- [OWASP authorization principles](https://cheatsheetseries.owasp.org/cheatsheets/Authorization_Cheat_Sheet.html)

- [OpenSSL PEM and private-key reading](https://docs.openssl.org/3.5/man3/PEM_read_bio_PrivateKey/)
- [OpenSSH private-key format](https://github.com/openssh/openssh-portable/blob/master/PROTOCOL.key)
- [OpenSSH bcrypt_pbkdf implementation](https://github.com/openssh/openssh-portable/blob/master/openbsd-compat/bcrypt_pbkdf.c)
- [OpenBSD bcrypt_pbkdf manual](https://man.openbsd.org/bcrypt_pbkdf.3)
- [OpenSSL SSHKDF](https://docs.openssl.org/3.5/man7/EVP_KDF-SSHKDF/)
- [OpenSSL 3.5 default-provider algorithms](https://github.com/openssl/openssl/blob/openssl-3.5/providers/defltprov.c)
- [Microsoft SecureString guidance](https://learn.microsoft.com/en-us/dotnet/api/system.security.securestring?view=net-10.0)
- [Microsoft ZeroMemory](https://learn.microsoft.com/en-us/dotnet/api/system.security.cryptography.cryptographicoperations.zeromemory)
- [OpenSSL memory allocation and clearing](https://docs.openssl.org/3.5/man3/OPENSSL_malloc/)
- [OWASP secrets in memory](https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html#25-handling-secrets-in-memory)
- [OWASP data to exclude from logs](https://cheatsheetseries.owasp.org/cheatsheets/Logging_Cheat_Sheet.html#data-to-exclude)
- [OWASP fail-safe principle](https://devguide.owasp.org/en/02-foundations/03-security-principles/#fail-safe)
- [Microsoft command-line audit logging](https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-admx-auditsettings#includecmdline)
- [Credential Guard scope and limitations](https://learn.microsoft.com/en-us/windows/security/identity-protection/credential-guard/considerations-known-issues)
- [RFC 4252 authentication security](https://datatracker.ietf.org/doc/html/rfc4252#section-11)
- [RFC 2946 Telnet security considerations](https://www.rfc-editor.org/rfc/rfc2946.html#section-4)
- [RFC 854 Telnet protocol](https://www.rfc-editor.org/rfc/rfc854.html)
- [RFC 2941 optional Telnet authentication](https://www.rfc-editor.org/rfc/rfc2941.html)
