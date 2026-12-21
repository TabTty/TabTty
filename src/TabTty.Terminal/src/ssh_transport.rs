//! SSH transport operations. The adapter supplies cancellable stream I/O.
use super::ssh_channel::wire;
use std::slice;

fn identification(line: &[u8]) -> i32 {
    if !line.starts_with(b"SSH-") {
        return 0;
    }
    if line.len() > 255 || line.last() != Some(&b'\n') {
        return -1;
    }
    let raw = &line[..line.len() - 1];
    let id = raw.strip_suffix(b"\r").unwrap_or(raw);
    let version = id
        .strip_prefix(b"SSH-2.0-")
        .or_else(|| id.strip_prefix(b"SSH-1.99-"));
    if version.map_or(true, |v| v.is_empty() || v[0] == b' ')
        || !id.iter().all(|b| (32..=126).contains(b))
    {
        return -1;
    }
    id.len() as i32
}

const CLIENT_ID: &[u8] = b"SSH-2.0-TabTty";

#[repr(C)]
pub struct Greeting {
    total: u32,
    lines: u32,
    used: u32,
    line: [u8; 256],
}

impl Default for Greeting {
    fn default() -> Self {
        Self {
            total: 0,
            lines: 0,
            used: 0,
            line: [0; 256],
        }
    }
}

// -2 starts an exchange. Consume a single octet per read so the packet
// reader keeps ownership of every byte following the identification.
#[no_mangle]
pub unsafe extern "C" fn tc_ssh_greeting(state: *mut Greeting, event: i32) -> i32 {
    let s = match state.as_mut() {
        Some(s) => s,
        None => return -1,
    };
    if event == -2 {
        *s = Greeting::default();
        s.line[..CLIENT_ID.len()].copy_from_slice(CLIENT_ID);
        s.line[CLIENT_ID.len()..CLIENT_ID.len() + 2].copy_from_slice(b"\r\n");
        return CLIENT_ID.len() as i32 + 2;
    }
    if !(0..=255).contains(&event) || s.used >= 65536 || s.total > 65536 {
        return -1;
    }
    if let Some(byte) = s.line.get_mut(s.used as usize) {
        *byte = event as u8;
    }
    s.used += 1;
    // Count complete preamble lines separately. A partial SSH- prefix
    // may still start an identification after either limit is reached.
    let prefix = &s.line[..s.used.min(4) as usize];
    if b"SSH-".starts_with(prefix) {
        if s.used > 255 {
            return -1;
        }
        if event == 10 {
            return identification(&s.line[..s.used as usize]);
        }
    } else {
        if s.lines >= 256 || s.total + s.used > 65536 {
            return -1;
        }
        if event == 10 {
            s.total += s.used;
            s.used = 0;
            s.lines += 1;
        }
    }
    0
}

// Hashes, key agreement and signature primitives run in the application's
// private OpenSSL context. No secret or callback survives this call.
type Agree = unsafe extern "C" fn(i32, *const u8, usize, *mut u8, usize) -> i32;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HashPart {
    data: *const u8,
    len: usize,
}

impl HashPart {
    fn new(bytes: &[u8]) -> Self {
        Self { data: bytes.as_ptr(), len: bytes.len() }
    }
}

type Hash = unsafe extern "C" fn(*const HashPart, usize, *mut u8, usize) -> i32;
type Verify = unsafe extern "C" fn(*const u8, usize, *const u8, usize, *const u8, usize) -> i32;

struct Secret(Vec<u8>);
impl Drop for Secret {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

pub(super) fn field<'a>(remaining: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = u32::from_be_bytes(remaining.get(..4)?.try_into().ok()?) as usize;
    let field = remaining.get(4..)?.get(..n)?;
    *remaining = &remaining[4 + n..];
    Some(field)
}

pub(super) fn put_string(buffer: &mut Vec<u8>, value: &[u8]) {
    buffer.extend_from_slice(&(value.len() as u32).to_be_bytes());
    buffer.extend_from_slice(value);
}

pub(super) fn put_mpint(out: &mut Vec<u8>, raw: &[u8]) -> Option<()> {
    let raw = &raw[raw.iter().position(|b| *b != 0)?..];
    let sign = raw[0] >= 128;
    out.extend_from_slice(&(raw.len() as u32 + sign as u32).to_be_bytes());
    if sign {
        out.push(0);
    }
    out.extend_from_slice(raw);
    Some(())
}

pub(super) fn positive(encoded: &[u8], maximum: usize) -> Option<&[u8]> {
    let value = match encoded {
        [0, tail @ ..] if *tail.first()? >= 128 => tail,
        [1..=127, ..] => encoded,
        _ => return None,
    };
    (value.len() <= maximum).then_some(value)
}

fn kex_public(method: &[u8], key: &[u8], kem: &[u8]) -> Option<Vec<u8>> {
    if method == b"mlkem768x25519-sha256" {
        return (key.len() == 32 && kem.len() == 1184).then(|| [kem, key].concat());
    }
    if !kem.is_empty() {
        return None;
    }
    match method {
        b"diffie-hellman-group14-sha256" | b"diffie-hellman-group16-sha512" => {
            let mut value = Vec::new();
            put_mpint(&mut value, key)?;
            let limit = if method.ends_with(b"sha256") {
                256
            } else {
                512
            };
            positive(&value[4..], limit)?;
            Some(value[4..].to_vec())
        }
        b"curve25519-sha256" | b"curve25519-sha256@libssh.org" if key.len() == 32 => {
            Some(key.to_vec())
        }
        b"ecdh-sha2-nistp256" if key.len() == 65 => Some(key.to_vec()),
        b"ecdh-sha2-nistp384" if key.len() == 97 => Some(key.to_vec()),
        b"ecdh-sha2-nistp521" if key.len() == 133 => Some(key.to_vec()),
        _ => None,
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_kex_public(
    method: *const u8,
    len: usize,
    key: *const u8,
    size: usize,
    kem: *const u8,
    kem_len: usize,
    out: *mut u8,
    cap: usize,
) -> i32 {
    if method.is_null()
        || key.is_null()
        || out.is_null()
        || len > 64
        || size > 512
        || kem_len > 1184
        || (kem_len > 0 && kem.is_null())
    {
        return -1;
    }
    let extra = if kem_len > 0 {
        slice::from_raw_parts(kem, kem_len)
    } else {
        &[]
    };
    match kex_public(
        slice::from_raw_parts(method, len),
        slice::from_raw_parts(key, size),
        extra,
    ) {
        Some(blob) if blob.len() <= cap => {
            std::ptr::copy_nonoverlapping(blob.as_ptr(), out, blob.len());
            blob.len() as i32
        }
        _ => -1,
    }
}

pub(super) fn lengths(encryption: &[u8], mac: &[u8]) -> Option<(usize, usize, usize)> {
    let (key, ctr) = match encryption {
        b"aes128-gcm@openssh.com" => (16, false),
        b"aes256-gcm@openssh.com" => (32, false),
        b"aes128-ctr" => (16, true),
        b"aes256-ctr" => (32, true),
        _ => return None,
    };
    match (ctr, mac) {
        (false, b"") => Some((12, key, 0)),
        (true, b"hmac-sha2-256-etm@openssh.com") => Some((16, key, 32)),
        (true, b"hmac-sha2-512-etm@openssh.com") => Some((16, key, 64)),
        _ => None,
    }
}

fn digest_size(method: &[u8]) -> Option<usize> {
    Some(match method {
        b"mlkem768x25519-sha256" | b"curve25519-sha256" | b"curve25519-sha256@libssh.org"
        | b"ecdh-sha2-nistp256" | b"diffie-hellman-group14-sha256" => 32,
        b"ecdh-sha2-nistp384" => 48,
        b"ecdh-sha2-nistp521" | b"diffie-hellman-group16-sha512" => 64,
        _ => return None,
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_kex_digest(name: *const u8, length: usize) -> i32 {
    if name.is_null() || length > 64 {
        return 0;
    }
    digest_size(slice::from_raw_parts(name, length)).unwrap_or(0) as i32
}

fn exchange(
    mut request: &[u8],
    server_init: &[u8],
    mut reply: &[u8],
    output: &mut [u8],
    agree: Agree,
    hash: Hash,
    verify: Verify,
) -> Option<usize> {
    let server_id = field(&mut request)?;
    let client_init = field(&mut request)?;
    let client_public = field(&mut request)?;
    let previous = field(&mut request)?;
    if !request.is_empty()
        || reply.first() != Some(&31)
        || !matches!(previous.len(), 0 | 32 | 48 | 64)
    {
        return None;
    }
    let mut names = [super::ssh_negotiation::Name::default(); 6];
    let mut flags = 0;
    super::ssh_negotiation::choose(client_init, server_init, &mut names, &mut flags).ok()?;
    let selected = |i: usize| names[i].value(client_init);
    let digest = digest_size(selected(0))?;
    let (a, c, e) = lengths(selected(2), selected(4))?;
    let (b, d, f) = lengths(selected(3), selected(5))?;
    reply = &reply[1..];
    let host = field(&mut reply)?;
    let server_public = field(&mut reply)?;
    let mut signature = field(&mut reply)?;
    let algorithm = selected(1);
    let format: &[u8] = if algorithm.starts_with(b"rsa-sha2-") {
        b"ssh-rsa"
    } else {
        algorithm
    };
    let mut blob = host;
    if !reply.is_empty() || field(&mut blob)? != format || field(&mut signature)? != algorithm {
        return None;
    }
    let proof = field(&mut signature)?;
    if !signature.is_empty() || proof.is_empty() || host.is_empty() {
        return None;
    }

    // The original server field stays intact in the exchange hash. Only
    // primitive inputs are normalized and no secret Vec grows after use.
    let mut encoded = Secret(Vec::with_capacity(517));
    let derive = |op, peer: &[u8], result: &mut [u8]| unsafe {
        (agree(
            op,
            peer.as_ptr(),
            peer.len(),
            result.as_mut_ptr(),
            result.len(),
        ) == 1)
            .then_some(())
    };
    if selected(0) == b"mlkem768x25519-sha256" {
        if server_public.len() != 1120 {
            return None;
        }
        let (ciphertext, x) = server_public.split_at(1088);
        let mut combined = Secret(vec![0; 64]);
        derive(1, ciphertext, &mut combined.0[..32])?;
        derive(0, x, &mut combined.0[32..])?;
        let mut digest = Secret(vec![0; 32]);
        if unsafe { hash(&HashPart::new(&combined.0), 1, digest.0.as_mut_ptr(), 32) } != 1 {
            return None;
        }
        put_string(&mut encoded.0, &digest.0);
    } else {
        let (peer, size) = match selected(0) {
            b"diffie-hellman-group14-sha256" => (positive(server_public, 256)?, 256),
            b"diffie-hellman-group16-sha512" => (positive(server_public, 512)?, 512),
            b"ecdh-sha2-nistp521" => (server_public, 66),
            _ => (server_public, digest),
        };
        let mut value = Secret(vec![0; size]);
        derive(0, peer, &mut value.0)?;
        put_mpint(&mut encoded.0, &value.0)?;
    }
    let shared = &encoded.0[..];
    let fields = [
        CLIENT_ID,
        server_id,
        client_init,
        server_init,
        host,
        client_public,
        server_public,
    ];
    // Hash the original fields in wire order. Do not duplicate a maximum
    // server proposal or reply while the caller still owns both packets.
    let lengths = fields.map(|value| (value.len() as u32).to_be_bytes());
    let mut transcript = [HashPart::new(shared); 15];
    for (i, field) in fields.iter().enumerate() {
        transcript[2 * i] = HashPart::new(&lengths[i]);
        transcript[2 * i + 1] = HashPart::new(field);
    }
    let calculate = |input: &[HashPart], output: &mut [u8]| unsafe {
        (hash(
            input.as_ptr(),
            input.len(),
            output.as_mut_ptr(),
            output.len(),
        ) == 1)
            .then_some(())
    };
    let mut h = Secret(vec![0; digest]);
    calculate(&transcript, &mut h.0)?;
    if unsafe {
        verify(
            host.as_ptr(),
            host.len(),
            proof.as_ptr(),
            proof.len(),
            h.0.as_ptr(),
            digest,
        )
    } != 1
    {
        return None;
    }

    // RFC 4253 section 7.2. The first exchange hash stays fixed across rekeys.
    let id = if previous.is_empty() {
        &h.0[..]
    } else {
        previous
    };
    let sizes = [a, b, c, d, e, f];
    let mut keys = Secret(Vec::with_capacity(
        4 * 7 + digest + sizes.iter().sum::<usize>(),
    ));
    put_string(&mut keys.0, &h.0);
    for (index, length) in sizes.iter().enumerate() {
        keys.0.extend_from_slice(&(*length as u32).to_be_bytes());
        let start = keys.0.len();
        while keys.0.len() - start < *length {
            let mut material = Secret(Vec::with_capacity(shared.len() + digest + 65));
            material.0.extend_from_slice(shared);
            material.0.extend_from_slice(&h.0);
            if keys.0.len() == start {
                material.0.push(b'A' + index as u8);
                material.0.extend_from_slice(id);
            } else {
                material.0.extend_from_slice(&keys.0[start..]);
            }
            let mut block = Secret(vec![0; digest]);
            calculate(&[HashPart::new(&material.0)], &mut block.0)?;
            let take = digest.min(*length - (keys.0.len() - start));
            keys.0.extend_from_slice(&block.0[..take]);
        }
    }
    output.get_mut(..keys.0.len())?.copy_from_slice(&keys.0);
    Some(keys.0.len())
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_exchange_parts(
    request: *const u8,
    len: usize,
    proposal: *const u8,
    proposal_len: usize,
    reply: *const u8,
    reply_len: usize,
    output: *mut u8,
    capacity: usize,
    agree: Agree,
    hash: Hash,
    verify: Verify,
) -> i32 {
    if request.is_null() || output.is_null() || len > 1024 * 1024 || capacity != 320
        || proposal.is_null() || reply.is_null() || proposal_len > 262144 || reply_len > 262144
    {
        return -1;
    }
    std::panic::catch_unwind(|| {
        exchange(
            slice::from_raw_parts(request, len),
            slice::from_raw_parts(proposal, proposal_len),
            slice::from_raw_parts(reply, reply_len),
            slice::from_raw_parts_mut(output, capacity),
            agree,
            hash,
            verify,
        )
    })
    .ok()
    .flatten()
    .map_or(-1, |n| n as i32)
}
// A zero-length event acknowledges the requested adapter action.
// Packet events are accepted only when the exchange requested a read.
#[no_mangle]
pub extern "C" fn tc_ssh_rekey_due(elapsed_ms: i64, packet_limit: i32) -> i32 {
    (packet_limit != 0 || elapsed_ms >= 3_600_000) as i32
}

const INITIAL: u32 = 4;
const STRICT: u32 = 1;
const DISCARD_GUESS: u32 = 2;
const ALLOW_IN_FLIGHT: u32 = 8;
const SEND_INIT: i32 = 1;
const READ: i32 = 2;
const NEGOTIATE: i32 = 3;
const SEND_PUBLIC: i32 = 4;
const VERIFY: i32 = 5;
const SEND_NEWKEYS: i32 = 6;
const INSTALL_TX: i32 = 7;
const INSTALL_RX: i32 = 8;
const DISPATCH: i32 = 9;
const DONE: i32 = 10;

// The application supplies the random cookie and the host signature order
// chosen for this destination. The same proposal bytes feed negotiation and H.
fn kex_message(
    action: i32,
    flags: u32,
    cookie: Option<&[u8; 16]>,
    input: &[u8],
) -> Option<Vec<u8>> {
    const KEX: &[u8] = b"mlkem768x25519-sha256,curve25519-sha256,curve25519-sha256@libssh.org,\
        ecdh-sha2-nistp256,ecdh-sha2-nistp384,ecdh-sha2-nistp521,\
        diffie-hellman-group16-sha512,diffie-hellman-group14-sha256";
    const CIPHERS: &[u8] = b"aes128-gcm@openssh.com,aes256-gcm@openssh.com,aes128-ctr,aes256-ctr";
    const MACS: &[u8] = b"hmac-sha2-256-etm@openssh.com,hmac-sha2-512-etm@openssh.com";

    match action {
        SEND_INIT if !input.is_empty() && super::ssh_negotiation::valid_names(input) => {
            let mut packet = vec![20];
            packet.extend_from_slice(cookie?);
            let mut exchanges = KEX.to_vec();
            if flags & INITIAL != 0 {
                exchanges
                    .extend_from_slice(b",ext-info-c,kex-strict-c,kex-strict-c-v00@openssh.com");
            }
            for list in [
                exchanges.as_slice(),
                input,
                CIPHERS,
                CIPHERS,
                MACS,
                MACS,
                b"none",
                b"none",
                b"",
                b"",
            ] {
                put_string(&mut packet, list);
            }
            packet.extend_from_slice(&[0; 5]);
            Some(packet)
        }
        SEND_PUBLIC if !input.is_empty() => {
            let mut packet = vec![30];
            put_string(&mut packet, input);
            Some(packet)
        }
        SEND_NEWKEYS if input.is_empty() => Some(vec![21]),
        _ => None,
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_kex_message(
    action: i32,
    flags: u32,
    cookie: *const [u8; 16],
    input: *const u8,
    length: usize,
    output: *mut u8,
    capacity: usize,
) -> i32 {
    if output.is_null() || length > 65536 || (length > 0 && input.is_null()) {
        return -1;
    }
    let input = if length == 0 {
        &[]
    } else {
        slice::from_raw_parts(input, length)
    };
    match kex_message(action, flags, cookie.as_ref(), input) {
        Some(message) if message.len() <= capacity => {
            std::ptr::copy_nonoverlapping(message.as_ptr(), output, message.len());
            message.len() as i32
        }
        _ => -1,
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Exchange {
    action: i32,
    expected: u32,
    flags: u32,
    remaining: u32,
}

impl Exchange {
    fn expect(&mut self, message: u32) -> i32 {
        self.expected = message;
        self.remaining = 128;
        READ
    }

    fn receive(&mut self, packet: u32, length: u32) -> i32 {
        let invalid = if self.expected == 20 { -1 } else { -2 };
        let Ok(kind) = u8::try_from(packet) else { return invalid; };
        if self.remaining == 0 || length == 0 || length > 262144 {
            return invalid;
        }
        // Payload is bounded by channel windows and the exchange deadline.
        // Charge empty data and controls, never a positive-length payload.
        let data = (kind == wire::DATA && length > 9) || (kind == wire::EXTENDED_DATA && length > 13);
        if !data {
            self.remaining -= 1;
        }
        if self.flags & DISCARD_GUESS != 0 {
            self.flags &= !DISCARD_GUESS;
            return SEND_PUBLIC;
        }
        if packet == self.expected {
            return match packet {
                20 => NEGOTIATE,
                31 => VERIFY,
                21 if length == 1 => INSTALL_RX,
                _ => invalid,
            };
        }
        if self.remaining == 0 {
            return invalid;
        }
        match kind {
            2 | 4 if self.flags & (INITIAL | STRICT) != (INITIAL | STRICT) => READ,
            80..=wire::FAILURE if self.expected == 20 && self.flags & ALLOW_IN_FLIGHT != 0 => DISPATCH,
            _ => invalid,
        }
    }
}

#[no_mangle]
pub extern "C" fn tc_ssh_kex_step(
    flow: &mut Exchange,
    packet: u32,
    length: u32,
    received_sequence: u32,
    flags: u32,
) -> i32 {
    flow.action = if flow.action == READ {
        flow.receive(packet, length)
    } else if length != 0 || packet != 0 {
        -1
    } else {
        match flow.action {
            0 => {
                flow.flags = flags & (INITIAL | STRICT | ALLOW_IN_FLIGHT);
                SEND_INIT
            }
            SEND_INIT => flow.expect(20),
            DISPATCH => READ,
            NEGOTIATE => {
                if flow.flags & INITIAL != 0 {
                    flow.flags |= flags & STRICT;
                }
                if flow.flags & (INITIAL | STRICT) == (INITIAL | STRICT) && received_sequence != 1 {
                    -1
                } else if flags & DISCARD_GUESS != 0 {
                    flow.flags |= DISCARD_GUESS;
                    flow.expect(0)
                } else {
                    SEND_PUBLIC
                }
            }
            SEND_PUBLIC => flow.expect(31),
            VERIFY => SEND_NEWKEYS,
            SEND_NEWKEYS => INSTALL_TX,
            INSTALL_TX => flow.expect(21),
            INSTALL_RX => DONE,
            _ => -2,
        }
    };
    flow.action
}

#[cfg(test)]
mod exchange_tests {
    use super::*;

    #[test]
    fn exchange_hash_binds_unsigned_dh_and_fixed_length_hybrid_secrets() {
        unsafe extern "C" fn derive(
            kem: i32,
            p: *const u8,
            n: usize,
            z: *mut u8,
            cap: usize,
        ) -> i32 {
            let raw = slice::from_raw_parts(p, n);
            let out = slice::from_raw_parts_mut(z, cap);
            match (kem, raw, cap) {
                (0, [128], 256) => out[255] = 128,
                (1, _, 32) if raw == [3; 1088] => out.fill(5),
                (0, _, 32) if raw == [7; 32] => out.fill(9),
                _ => return 0,
            }
            1
        }
        unsafe extern "C" fn digest(p: *const HashPart, count: usize, z: *mut u8, cap: usize) -> i32 {
            let data: Vec<u8> = slice::from_raw_parts(p, count).iter()
                .flat_map(|part| slice::from_raw_parts(part.data, part.len)).copied().collect();
            let n = data.len();
            let out = slice::from_raw_parts_mut(z, cap);
            out.fill(42);
            if n == 64 {
                if data[..32] != [5; 32] || data[32..] != [9; 32] {
                    return 0;
                }
                out[0] = 0;
            } else if data.starts_with(b"\0\0\0\x0eSSH-2.0-TabTty")
                && !data.ends_with(&[0, 0, 0, 2, 0, 128])
                && !(data.ends_with(&[42; 31])
                    && data.get(n - 36..n - 31) == Some(&[0, 0, 0, 32, 0]))
            {
                return 0;
            }
            1
        }
        unsafe extern "C" fn verify(
            _: *const u8,
            _: usize,
            _: *const u8,
            _: usize,
            _: *const u8,
            _: usize,
        ) -> i32 {
            1
        }
        let run = |method: &[u8], peer: &[u8]| {
            let pack = |fields: &[&[u8]]| {
                let mut b = vec![];
                for f in fields {
                    b.extend_from_slice(&(f.len() as u32).to_be_bytes());
                    b.extend_from_slice(f);
                }
                b
            };
            let name = b"ssh-ed25519";
            let gcm = b"aes128-gcm@openssh.com";
            let mut init = vec![20; 17];
            init.extend(pack(&[
                method, name, gcm, gcm, b"", b"", b"none", b"none", b"", b"",
            ]));
            init.extend([0; 5]);
            let mut reply = vec![31];
            reply.extend(pack(&[
                &pack(&[name, &[1; 32]]),
                peer,
                &pack(&[name, &[2; 64]]),
            ]));
            let request = pack(&[b"SSH-2.0-peer", &init, &[4], b""]);
            let mut output = [0; 320];
            unsafe {
                tc_ssh_exchange_parts(
                    request.as_ptr(),
                    request.len(),
                    init.as_ptr(),
                    init.len(),
                    reply.as_ptr(),
                    reply.len(),
                    output.as_mut_ptr(),
                    320,
                    derive,
                    digest,
                    verify,
                ) > 0
            }
        };
        let dh = b"diffie-hellman-group14-sha256";
        assert!(run(dh, &[0, 128]));
        assert!(!run(dh, &[128]));
        let hybrid = b"mlkem768x25519-sha256";
        let peer = [&[3; 1088][..], &[7; 32]].concat();
        assert!(run(hybrid, &peer));
        assert!(!run(hybrid, &peer[1..]));
    }

    #[test]
    fn client_exchange_preserves_hybrid_components_and_dh_sign() {
        let encode = |method: &[u8], public: &[u8], kem: &[u8]| {
            let mut out = [0; 1216];
            let n = unsafe {
                tc_ssh_kex_public(
                    method.as_ptr(),
                    method.len(),
                    public.as_ptr(),
                    public.len(),
                    kem.as_ptr(),
                    kem.len(),
                    out.as_mut_ptr(),
                    out.len(),
                )
            };
            (n >= 0).then(|| out[..n as usize].to_vec())
        };
        let dh = b"diffie-hellman-group14-sha256";
        assert_eq!(encode(dh, &[0, 0, 128], &[]), Some(vec![0, 128]));
        assert_eq!(encode(dh, &[0, 127], &[]), Some(vec![127]));
        assert_eq!(encode(dh, &[1; 257], &[]), None);
        let hybrid = b"mlkem768x25519-sha256";
        let pubkey = encode(hybrid, &[7; 32], &[3; 1184]).unwrap();
        assert_eq!(pubkey[..1184], [3; 1184]);
        assert_eq!(pubkey[1184..], [7; 32]);
        assert_eq!(encode(hybrid, &[7; 31], &[3; 1185]), None);
    }

    #[test]
    fn exchange_digest_sizes_match_the_provider_contract() {
        for (method, expected) in [
            ("curve25519-sha256", 32), ("curve25519-sha256@libssh.org", 32),
            ("mlkem768x25519-sha256", 32), ("diffie-hellman-group14-sha256", 32),
            ("diffie-hellman-group16-sha512", 64), ("ecdh-sha2-nistp256", 32),
            ("ecdh-sha2-nistp384", 48), ("ecdh-sha2-nistp521", 64), ("unsupported", 0),
        ] {
            assert_eq!(unsafe { tc_ssh_kex_digest(method.as_ptr(), method.len()) }, expected);
        }
    }

    #[test]
    fn greeting_stops_at_the_first_packet_even_at_the_preamble_limits() {
        let read = |bytes: &[u8]| {
            let mut state = Greeting::default();
            let next = |s: &mut Greeting, b| unsafe { tc_ssh_greeting(s, b) };
            let sent = next(&mut state, -2);
            assert_eq!(&state.line[..sent as usize], b"SSH-2.0-TabTty\r\n");
            for (i, &b) in bytes.iter().enumerate() {
                let n = next(&mut state, b as i32);
                if n > 0 {
                    return Some((state.line[..n as usize].to_vec(), i + 1));
                }
                if n < 0 {
                    return None;
                }
            }
            assert!(next(&mut state, -1) < 0);
            None
        };
        let id = format!("SSH-2.0-{}", "x".repeat(245));
        let wire = format!("{}\n{}{}\r\n\0\0", "a".repeat(65280), "\n".repeat(255), id);
        assert_eq!(read(wire.as_bytes()), Some((id.into_bytes(), 65536 + 255)));
        assert_eq!(read(format!("a{}", wire).as_bytes()), None);
        assert_eq!(
            read(format!("{}SSH-2.0-x\n", "\n".repeat(257)).as_bytes()),
            None
        );
        assert_eq!(
            read(format!("SSH-2.0-{}\r\n", "x".repeat(246)).as_bytes()),
            None
        );
        assert_eq!(read(b"hello\r\nSSH-1.5-test\n"), None);
        assert_eq!(read(b"SSH-2.0-test\r"), None);
    }

    #[test]
    fn outbound_exchange_messages_preserve_transcript_fields() {
        for flags in [INITIAL, STRICT] {
            let packet = kex_message(SEND_INIT, flags, Some(&[7; 16]), b"ssh-ed25519").unwrap();
            assert_eq!(packet[0], 20);
            assert_eq!(&packet[1..17], &[7; 16]);
            let mut rest = &packet[17..];
            let kex = field(&mut rest).unwrap();
            assert_eq!(
                kex.ends_with(b"kex-strict-c-v00@openssh.com"),
                flags == INITIAL
            );
            assert_eq!(field(&mut rest).unwrap(), b"ssh-ed25519");
            for _ in 0..4 {
                assert_eq!(field(&mut rest).unwrap(), field(&mut rest).unwrap());
            }
            assert_eq!(rest, &[0; 5]);
        }
        assert_eq!(
            kex_message(SEND_PUBLIC, 0, None, &[9, 8]).unwrap(),
            [30, 0, 0, 0, 2, 9, 8]
        );
        assert_eq!(kex_message(SEND_NEWKEYS, 0, None, &[]).unwrap(), [21]);
        assert!(kex_message(READ, 0, None, &[]).is_none());
    }

    #[test]
    fn channel_payload_does_not_spend_the_rekey_control_budget() {
        let mut flow = Exchange::default();
        let mut step =
            |packet, length| tc_ssh_kex_step(&mut flow, packet, length, 1, ALLOW_IN_FLIGHT);
        assert_eq!(step(0, 0), SEND_INIT);
        assert_eq!(step(0, 0), READ);
        for i in 0..160 {
            assert_eq!(step(94 + i % 2, 16), DISPATCH);
            assert_eq!(step(0, 0), READ);
        }
        assert_eq!(step(20, 64), NEGOTIATE);
    }

    #[test]
    fn strict_exchange_rejects_prior_noise_and_extended_newkeys() {
        let mut flow = Exchange::default();
        for (kind, len, flags) in [(0, 0, INITIAL), (0, 0, 0), (2, 5, 0), (20, 90, 0)] {
            assert!(tc_ssh_kex_step(&mut flow, kind, len, 2, flags) > 0);
        }
        assert_eq!(tc_ssh_kex_step(&mut flow, 0, 0, 2, STRICT), -1);

        let mut flow = Exchange::default();
        for (kind, len, flags) in [
            (0, 0, STRICT | ALLOW_IN_FLIGHT),
            (0, 0, 0),
            (94, 20, 0),
            (0, 0, 0),
            (20, 96, 0),
            (0, 0, DISCARD_GUESS),
            (31, 10, 0),
            (0, 0, 0),
            (31, 96, 0),
            (0, 0, 0),
            (0, 0, 0),
            (0, 0, 0),
        ] {
            assert!(tc_ssh_kex_step(&mut flow, kind, len, 5, flags) > 0);
        }
        assert_eq!(tc_ssh_kex_step(&mut flow, 21, 2, 6, 0), -2);
    }

    #[test]
    fn keys_switch_only_on_their_own_newkeys_boundary() {
        let mut flow = Exchange::default();
        let mut step = |packet, length, flags| tc_ssh_kex_step(&mut flow, packet, length, 1, flags);
        assert_eq!(step(0, 0, INITIAL), SEND_INIT);
        assert_eq!(step(0, 0, 0), READ);
        assert_eq!(step(20, 64, 0), NEGOTIATE);
        assert_eq!(step(0, 0, STRICT), SEND_PUBLIC);
        assert_eq!(step(0, 0, 0), READ);
        assert_eq!(step(31, 96, 0), VERIFY);
        assert_eq!(step(0, 0, 0), SEND_NEWKEYS);
        assert_eq!(step(0, 0, 0), INSTALL_TX);
        assert_eq!(step(0, 0, 0), READ);
        assert_eq!(step(21, 1, 0), INSTALL_RX);
        assert_eq!(step(0, 0, 0), DONE);
    }
}
