---
status: accepted
---

# Implement the SSH client in Rust with OpenSSL cryptography

TabTty owns the SSH protocol and session layer so it can deliver terminal
payload bytes in order, negotiate the PTY and control each channel's lifetime.
The [Rust session](0006-order-session-operations-in-rust.md) handles transport,
key exchange, authentication messages and channels. OpenSSL supplies the
cryptographic operations through TabTty's adapters.

The application supplies the saved profile, checks host trust for the
destination and key presented on this attempt, and owns credential prompts
and vault access. [SFTP](0003-reuse-the-tabs-ssh-connection-for-sftp.md)
uses a separate channel on the authenticated connection.

TabTty is responsible for protocol correctness, interoperability and security
maintenance. For encrypted OpenSSH key files only, the dependency policy permits
OpenSSH/OpenBSD `bcrypt_pbkdf` and its required Blowfish and helper sources.
The [authentication contract](../specification/transports-and-authentication.md)
defines supported algorithms, key imports and validation.
