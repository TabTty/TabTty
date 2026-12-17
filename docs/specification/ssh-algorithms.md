# SSH transport algorithms

[TabTty's SSH implementation](../adr/0001-own-ssh-client-with-openssl.md)
uses one client proposal for all profiles. The Rust
[proposal builder](../../src/TabTty.Terminal/src/ssh_transport.rs) emits
these ASCII protocol names in preference order. The destination's host
key policy supplies the host signature list.

| Area | Accepted preference order |
| --- | --- |
| Key exchange | `mlkem768x25519-sha256`, `curve25519-sha256`, `curve25519-sha256@libssh.org`, `ecdh-sha2-nistp256`, `ecdh-sha2-nistp384`, `ecdh-sha2-nistp521`, `diffie-hellman-group16-sha512`, `diffie-hellman-group14-sha256` |
| Encryption, independently in each direction | `aes128-gcm@openssh.com`, `aes256-gcm@openssh.com`, `aes128-ctr`, `aes256-ctr` |
| MAC for CTR | `hmac-sha2-256-etm@openssh.com`, `hmac-sha2-512-etm@openssh.com` |
| Compression, independently in each direction | `none` |

GCM authenticates each packet with its own tag. CTR requires an
encrypt-then-MAC algorithm and verifies the MAC before releasing plaintext.
If the server has no permitted choice in a required category, negotiation
fails. The client does not retry with weaker algorithms or a different
transport.

## Extensions and key lifetime

The first proposal also advertises `ext-info-c`, `kex-strict-c` and
`kex-strict-c-v00@openssh.com`. These names signal protocol extensions.
Only a negotiated strict exchange enables the strict ordering and
directional sequence resets. The client also accepts a peer without this
extension under the same AES policy. Such a session continues the packet
sequence across key changes and lacks the extra strict ordering guarantees.
The server version string cannot enable the extension.

Start a new exchange at 1 GiB of protected traffic in either direction or
one hour after completing the exchange, whichever comes first. A peer can
also initiate an exchange. Keep the session and authenticated identity
through a rekey. The [key generation rules](transports-and-authentication.md#ssh-transport-framing-and-key-generations)
define byte accounting, hard limits, host checks and failure handling.

## Protocol references

- [RFC 10042 SSH hybrid KEX](https://www.rfc-editor.org/rfc/rfc10042.html)
- [OpenSSH post-quantum guidance](https://www.openssh.org/pq.html)
- [OpenSSL 3.5 ML-KEM](https://docs.openssl.org/3.5/man7/EVP_KEM-ML-KEM/)
- [OpenSSL 3.5 X25519](https://docs.openssl.org/3.5/man7/EVP_KEYEXCH-X25519/)
- [RFC 9142 KEX recommendations](https://www.rfc-editor.org/rfc/rfc9142.html)
- [OpenSSH algorithm and RekeyLimit configuration](https://man.openbsd.org/ssh_config)
- [OpenSSH protocol extensions](https://raw.githubusercontent.com/openssh/openssh-portable/master/PROTOCOL)
- [Strict KEX draft 02](https://datatracker.ietf.org/doc/html/draft-ietf-sshm-strict-kex-02)
- [OpenSSH 9.6 release](https://www.openssh.org/txt/release-9.6)
- [RFC 4253 compression and rekey](https://www.rfc-editor.org/rfc/rfc4253.html)
- [RFC 4344 packet and key-use limits](https://www.rfc-editor.org/rfc/rfc4344.html)
