# SSH private-key import

The [importer](../../src/TabTty.Core/SshPrivateKey.cs) reads one private
key. The supported key types are Ed25519, ECDSA on NIST P-256, P-384 or
P-521, and two-prime RSA from 2048 through 8192 bits.

| Source | Unencrypted | Encrypted |
| --- | --- | --- |
| OpenSSH private key in PEM armor | `none` cipher and KDF | `aes256-ctr` with `bcrypt_pbkdf` |
| PKCS#8 in PEM or DER | PrivateKeyInfo | PBES2 with PBKDF2, HMAC-SHA-1/256/384/512 and AES-128/192/256-CBC |
| Traditional RSA or EC PEM | One key of the named type | AES-128/192/256-CBC |

The [vault import limits](vault-format.md#imported-keys) bound the file,
decoded object and KDF parameters. Check the key and the correspondence
between its private and public material before saving. The import leaves
the source file untouched. The vault retains canonical PKCS#8 DER and
public metadata. Using the key on another PC requires the vault and its
master password, with no dependency on the original key file.

## Source passphrases

Use strict UTF-8 for every attempt. Preserve spaces and the exact Unicode
sequence, including combining characters. Reject invalid Unicode and NUL.
Do not trim, normalize, add a BOM or append a terminator to the KDF input.
The terminal encoding, Windows code page and UI language have no effect.
A source passphrase has no vault creation minimum. The [vault master
password](vault-format.md#key-hierarchy-and-master-input) has its own
normalization and length rules.

Report unsupported formats and resource limits when they can be identified.
Decryption failure alone cannot distinguish a damaged key from different
passphrase bytes. Let the user retry. Never try another encoding or save
the passphrase. Release temporary secret material after completion,
including failure or cancellation.

## Verification

Use independently generated fixtures. Cover ASCII and non-ASCII UTF-8,
leading and trailing spaces, canonically equivalent but distinct input,
invalid Unicode, NUL and a corrected retry. Include CP932, EUC-JP and
Windows-1252 fixtures with bytes that differ from the UTF-8 input. They
must fail without changing the vault. Check that no encoding selector
is offered and that a change of terminal encoding has no effect.

For the treatment of passphrase bytes, see [OpenSSL passphrase encoding](https://docs.openssl.org/3.5/man7/passphrase-encoding/),
[RFC 8018](https://www.rfc-editor.org/rfc/rfc8018.html) and
[OpenSSH key-file handling](https://github.com/openssh/openssh-portable/blob/master/sshkey.c).
