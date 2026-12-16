//! Packet framing and protection for SSH AES-GCM and AES-CTR with ETM.
//! The synchronous primitive callback uses the application's OpenSSL context.
use std::slice;

const MAX_PACKET: usize = 256 * 1024;
const PROTECTION_REQUIRED: i32 = -3;
const CRYPTO_ERROR: i32 = -2;
const INVALID: i32 = -1;

#[repr(C)]
#[derive(Default)]
pub struct Traffic {
    bytes: u64,
    packets: u64,
    blocks: u64,
    sequence: u32,
    due: u32,
    tag_len: u32,
}

// Install one direction immediately after its NEWKEYS. The opposite
// direction may still be processing packets under the previous keys.
#[no_mangle]
pub unsafe extern "C" fn tc_ssh_packet_install(
    state: &mut Traffic,
    strict: i32,
    cipher: *const u8,
    cipher_len: usize,
    mac: *const u8,
    mac_len: usize,
    key_len: u32,
    iv_len: u32,
    mac_key_len: u32,
) -> i32 {
    if cipher.is_null()
        || !(1..=64).contains(&cipher_len)
        || mac_len > 64
        || (mac_len != 0 && mac.is_null())
    {
        return INVALID;
    }
    let cipher = slice::from_raw_parts(cipher, cipher_len);
    // An AEAD cipher ignores the proposed standalone MAC.
    let mac = if mac_len == 0 || !cipher.ends_with(b"-ctr") {
        &[]
    } else {
        slice::from_raw_parts(mac, mac_len)
    };
    if super::ssh_transport::lengths(cipher, mac)
        != Some((iv_len as usize, key_len as usize, mac_key_len as usize))
    {
        return INVALID;
    }
    let tag_len = if mac_key_len == 0 { 16 } else { mac_key_len };
    *state = Traffic {
        sequence: if strict != 0 { 0 } else { state.sequence },
        tag_len,
        ..Traffic::default()
    };
    tag_len as i32
}

// Return the body length without the four-byte header or authentication tag.
#[no_mangle]
pub extern "C" fn tc_ssh_packet_size(n: u32, tag: u32, send: i32, credentials: i32) -> i32 {
    if credentials != 0 && tag == 0 {
        return PROTECTION_REQUIRED;
    }
    if n == 0 || n > MAX_PACKET as u32 || !matches!(tag, 0 | 16 | 32 | 64) {
        return INVALID;
    }
    let block = if tag == 0 {
        8
    } else if credentials != 0 {
        128
    } else {
        16
    };
    let offset = if tag == 0 { 4 } else { 0 };
    let mut size = n as usize;
    if send != 0 {
        size += 1;
        let pad = block - (size + offset) % block;
        size += if pad < 4 { pad + block } else { pad };
    }
    if size < 6 || size + 4 + tag as usize > MAX_PACKET || (size + offset) % block != 0 {
        return INVALID;
    }
    size as i32
}

// Operation, header, input, output, size, tag. All pointers are
// borrowed for this call only. Verification fails closed on any adapter error.
type Primitive = unsafe extern "C" fn(i32, *const u8, *const u8, *mut u8, usize, *mut u8) -> i32;
const RANDOM: i32 = 0;
const CTR: i32 = 1;
const SIGN: i32 = 2;
const VERIFY: i32 = 3;
const SEAL: i32 = 4;
const OPEN: i32 = 5;

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_packet(
    state: &mut Traffic,
    header: *mut u8,
    body: *mut u8,
    size: u32,
    wire: *mut u8,
    wire_size: u32,
    payload: u32,
    nonce: *mut u8,
    crypto: Primitive,
) -> i32 {
    if header.is_null() || body.is_null() || wire.is_null() || wire_size < size {
        return INVALID;
    }
    let tag_len = wire_size - size;
    if tag_len != state.tag_len || tc_ssh_packet_size(size, tag_len, 0, 0) < 0 {
        return INVALID;
    }
    let n = size as usize;
    let sending = payload != 0;
    let tag = wire.add(n);
    let total = wire_size as u64 + 4;
    let blocks = (n / 16) as u64;
    let mut invocation = 0;
    if tag_len == 16 {
        if nonce.is_null() {
            return INVALID;
        }
        invocation = u64::from_be_bytes(nonce.add(4).cast::<[u8; 8]>().read_unaligned());
        if invocation == u64::MAX {
            return CRYPTO_ERROR;
        }
    }
    if tag_len != 0
        && (state.bytes > (2 << 30) - total
            || state.packets >= 1 << 31
            || state.blocks > (1 << 32) - blocks)
    {
        return CRYPTO_ERROR;
    }
    let seq = state.sequence;
    if sending {
        if payload as usize + 5 > n || n - payload as usize - 1 > 255 {
            return INVALID;
        }
        let pad = n - payload as usize - 1;
        header.cast::<[u8; 4]>().write_unaligned(size.to_be_bytes());
        *body = pad as u8;
        if crypto(RANDOM, header, body, body.add(n - pad), pad, tag) != 1 {
            return CRYPTO_ERROR;
        }
    } else if header.cast::<[u8; 4]>().read_unaligned() != size.to_be_bytes() {
        return INVALID;
    }
    let (src, dst) = if sending { (body, wire) } else { (wire, body) };
    let ok = match tag_len {
        0 => {
            std::ptr::copy(src, dst, n);
            true
        }
        16 => crypto(if sending { SEAL } else { OPEN }, header, src, dst, n, tag) == 1,
        _ => {
            if sending && crypto(CTR, header, src, dst, n, tag) != 1 {
                return CRYPTO_ERROR;
            }
            // OpenSSH ETM authenticates the clear length and the ciphertext.
            // Receiving must verify the tag before advancing the CTR stream.
            let mut message = Vec::with_capacity(8 + n);
            message.extend_from_slice(&seq.to_be_bytes());
            message.extend_from_slice(&size.to_be_bytes());
            message.extend_from_slice(slice::from_raw_parts(wire, n));
            let action = if sending { SIGN } else { VERIFY };
            crypto(action, header, message.as_ptr(), dst, message.len(), tag) == 1
                && (sending || crypto(CTR, header, src, dst, n, tag) == 1)
        }
    };
    if !ok {
        if !sending {
            // Even a provider that decrypts before checking the tag must
            // leave no provisional plaintext in the caller's output.
            for byte in slice::from_raw_parts_mut(body, n) {
                std::ptr::write_volatile(byte, 0);
            }
        }
        return CRYPTO_ERROR;
    }
    if tag_len != 0 {
        state.bytes += total;
        state.packets += 1;
        state.blocks += blocks;
        if tag_len == 16 {
            invocation += 1;
            nonce
                .add(4)
                .cast::<[u8; 8]>()
                .write_unaligned(invocation.to_be_bytes());
        }
        state.due = (state.bytes >= 1 << 30
            || state.packets >= (1 << 31) - 512
            || state.blocks >= (1 << 32) - 65536
            || invocation >= u64::MAX - 512) as u32;
    }
    state.sequence = seq.wrapping_add(1);
    let padding = slice::from_raw_parts(body, n)[0] as usize;
    if padding < 4 || padding + 1 >= n {
        return INVALID;
    }
    (n - padding - 1) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "uses the process allocation counter, run with --test-threads=1"]
    fn maximum_rekey_receive_buffers_fit_while_the_proposal_is_held() {
        unsafe extern "C" fn open(
            action: i32, _: *const u8, input: *const u8, output: *mut u8, n: usize, _: *mut u8,
        ) -> i32 {
            if action == VERIFY { return 1; }
            if !matches!(action, CTR | OPEN) || input != output || n == 0 { return 0; }
            *output = 4;
            1
        }
        for tag in [16, 32, 64] {
            let body = MAX_PACKET - tag - 16;
            let mut header = (body as u32).to_be_bytes();
            let mut wire = vec![0u8; body + tag];
            let mut nonce = [0u8; 12];
            let mut state = Traffic { tag_len: tag as u32, ..Traffic::default() };
            let mut result = 0;
            let scratch = crate::model::recording_work::measure("SSH packet scratch", || unsafe {
                let p = wire.as_mut_ptr();
                result = tc_ssh_packet(&mut state, header.as_mut_ptr(), p, body as u32,
                    p, wire.len() as u32, 0, nonce.as_mut_ptr(), open);
            });
            assert_eq!(result as usize, body - 5);
            // Wire, ring, source bitmap, transport read space, approval queue
            // and a maximum retained proposal. The MAC scratch is gone before
            // the managed caller copies the authenticated payload.
            let retained = 1048576 + 131072 + 65536 + 65536 + MAX_PACKET;
            let mac = if tag == 16 { 0 } else { tag };
            let peak = retained + header.len() + wire.len() + (scratch + mac).max(result as usize);
            println!("SSH receive tag={tag} peak buffer bytes={peak}");
            assert!(peak <= 2 * 1024 * 1024);
        }
    }

    #[test]
    fn credentials_require_protection_before_the_first_write() {
        assert_eq!(tc_ssh_packet_size(5, 0, 1, 1), -3);
        assert_eq!(tc_ssh_packet_size(5, 16, 1, 1), 128);
    }

    #[test]
    fn failed_open_never_returns_tentative_plaintext_or_advances_the_nonce() {
        unsafe extern "C" fn reject(
            _: i32,
            _: *const u8,
            _: *const u8,
            output: *mut u8,
            n: usize,
            _: *mut u8,
        ) -> i32 {
            // A provider can produce plaintext before detecting a bad tag.
            output.write_bytes(0x41, n);
            0
        }
        let cipher = b"aes256-gcm@openssh.com";
        let mut rx = Traffic::default();
        let mut header = 16u32.to_be_bytes();
        let mut body = [0; 16];
        let mut wire = [0; 32];
        let mut nonce = [7; 12];
        unsafe {
            assert_eq!(
                tc_ssh_packet_install(
                    &mut rx,
                    1,
                    cipher.as_ptr(),
                    cipher.len(),
                    std::ptr::null(),
                    0,
                    32,
                    12,
                    0
                ),
                16
            );
            assert_eq!(
                tc_ssh_packet(
                    &mut rx,
                    header.as_mut_ptr(),
                    body.as_mut_ptr(),
                    16,
                    wire.as_mut_ptr(),
                    32,
                    0,
                    nonce.as_mut_ptr(),
                    reject
                ),
                CRYPTO_ERROR
            );
        }
        assert_eq!(body, [0; 16]);
        assert_eq!(nonce, [7; 12]);
        assert_eq!(rx.sequence, 0);
    }

    #[test]
    fn newkeys_rejects_an_unprotected_frame_in_that_direction() {
        let mut rx = Traffic::default();
        let cipher = b"aes128-gcm@openssh.com";
        let mut header = 12u32.to_be_bytes();
        let mut body = [0; 12];
        let mut wire = [0; 12];
        wire[..2].copy_from_slice(&[10, 21]);
        unsafe {
            assert_eq!(
                tc_ssh_packet_install(
                    &mut rx,
                    1,
                    cipher.as_ptr(),
                    cipher.len(),
                    std::ptr::null(),
                    0,
                    16,
                    12,
                    0,
                ),
                16
            );
            assert_eq!(
                tc_ssh_packet(
                    &mut rx,
                    header.as_mut_ptr(),
                    body.as_mut_ptr(),
                    12,
                    wire.as_mut_ptr(),
                    12,
                    0,
                    std::ptr::null_mut(),
                    check_etm,
                ),
                INVALID
            );
        }
    }

    #[test]
    fn newkeys_restarts_traffic_limits_and_resets_only_strict_sequences() {
        let cipher = b"aes256-ctr";
        let mac = b"hmac-sha2-512-etm@openssh.com";
        for (strict, sequence) in [(0, 23), (1, 0)] {
            let mut state = Traffic {
                bytes: 1 << 30,
                packets: 23,
                blocks: 17,
                sequence: 23,
                due: 1,
                ..Traffic::default()
            };
            let tag = unsafe {
                tc_ssh_packet_install(
                    &mut state,
                    strict,
                    cipher.as_ptr(),
                    cipher.len(),
                    mac.as_ptr(),
                    mac.len(),
                    32,
                    16,
                    64,
                )
            };
            assert_eq!(tag, 64);
            assert_eq!((state.sequence, state.due), (sequence, 0));
            assert_eq!((state.bytes, state.packets, state.blocks), (0, 0, 0));
        }
    }

    // A deterministic adapter at the OpenSSL boundary. Accept only the
    // OpenSSH ETM input for packet 1 with a 16-byte ciphertext body.
    unsafe extern "C" fn check_etm(
        action: i32,
        _: *const u8,
        input: *const u8,
        output: *mut u8,
        len: usize,
        _: *mut u8,
    ) -> i32 {
        match action {
            RANDOM => output.write_bytes(0, len),
            CTR => output.write_bytes(0xab, len),
            SIGN | VERIFY => {
                return (slice::from_raw_parts(input, len)
                    == [
                        0, 0, 0, 1, 0, 0, 0, 16, 0xab, 0xab, 0xab, 0xab, 0xab, 0xab, 0xab, 0xab,
                        0xab, 0xab, 0xab, 0xab, 0xab, 0xab, 0xab, 0xab,
                    ]) as i32
            }
            _ => return 0,
        }
        1
    }

    #[test]
    fn etm_signs_sequence_length_and_ciphertext_as_one_message() {
        let mut tx = Traffic::default();
        let mut header = [0; 4];
        let mut body = [0; 16];
        let mut wire = [0; 48];
        let mut send = |state: &mut Traffic, size, total| unsafe {
            tc_ssh_packet(
                state,
                header.as_mut_ptr(),
                body.as_mut_ptr(),
                size,
                wire.as_mut_ptr(),
                total,
                1,
                std::ptr::null_mut(),
                check_etm,
            )
        };
        assert_eq!(send(&mut tx, 12, 12), 1);
        let cipher = b"aes128-ctr";
        let mac = b"hmac-sha2-256-etm@openssh.com";
        let tag = unsafe {
            tc_ssh_packet_install(
                &mut tx,
                0,
                cipher.as_ptr(),
                cipher.len(),
                mac.as_ptr(),
                mac.len(),
                16,
                16,
                32,
            )
        };
        assert_eq!(tag, 32);
        assert_eq!(send(&mut tx, 16, 48), 1);
    }
}
