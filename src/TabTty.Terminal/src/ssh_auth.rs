//! Per-attempt SSH authentication progression. Secrets stay in their prompt
//! or signing owner and are never retained in this state.
// Shared with SshSessionWire.AuthMessage. These are ABI identifiers,
// separate from the SSH message numbers received over the network.
const NONE: i32 = 0;
const PASSWORD: i32 = 1;
const PUBLIC_KEY: i32 = 2;
const INTERACTIVE: i32 = 3;
const SERVICE: i32 = 4;
const ANSWERS: i32 = 5;
const SIGNED_KEY: i32 = 6;
const SIGNING_INPUT: i32 = 7;
const SIGNED_REQUEST: i32 = 8;

const MAX_PASSWORD: usize = 16_384;
const MAX_ANSWER: usize = 8_192;
const MAX_ANSWERS: usize = 65_536;

#[repr(C)]
#[derive(Default)]
struct Auth {
    passwords: i32,
    probes: i32,
    stage_probe: i32,
    conversations: i32,
    rounds: i32,
    stages: i32,
    password_used: i32,
    key_used: i32,
    change_required: i32,
}

impl Auth {
    fn eligible(&self, method: i32, key_algorithms: i32) -> bool {
        match method {
            PASSWORD => self.change_required == 0 && self.password_used == 0 && self.passwords < 3,
            PUBLIC_KEY => self.key_used == 0 && self.probes < 8 && self.stage_probe < key_algorithms,
            INTERACTIVE => self.conversations < 3,
            _ => false,
        }
    }

    fn accept_factor(&mut self, action: i32) -> bool {
        if self.stages >= 7 { return false; }
        match action {
            PASSWORD => self.password_used = 1,
            SIGNED_KEY => self.key_used = 1,
            INTERACTIVE | ANSWERS => (),
            _ => return false,
        }
        self.stages += 1;
        self.stage_probe = 0;
        self.passwords = 0;
        self.conversations = 0;
        true
    }
}

fn select(s: &Auth, order: &[i32], allowed: i32, keys: i32) -> i32 {
    order.iter().position(|&method| {
        matches!(method, PASSWORD | PUBLIC_KEY | INTERACTIVE)
            && allowed & (1 << (method - 1)) != 0
            && s.eligible(method, keys)
    }).map_or(-1, |index| index as i32)
}

// The wire adapter supplies only validated replies, local availability
// events and the configured preference order. No password or key bytes
// are retained between steps. Positive wire events are SSH message numbers.
const START: i32 = 0;
const PARTIAL: i32 = -1;
const KEY_READY: i32 = -2;
const UNAVAILABLE: i32 = -3;
const SKIP: i32 = -4;
const LOAD_KEY: i32 = 9;
const SUCCESS: i32 = 10;
const EXHAUSTED: i32 = 11;

#[repr(C)]
#[derive(Default)]
pub struct Driver {
    auth: Auth,
    started: i32,
    action: i32,
    offered: i32,
    skipped: i32,
    unavailable: i32,
    keys: i32,
    password_requests: i32,
    index: i32,
    alternative: i32,
    pad_credentials: i32,
}

const _: () = {
    assert!(std::mem::size_of::<Auth>() == 36);
    assert!(std::mem::size_of::<Driver>() == 76);
};

fn advance(s: &mut Driver, event: i32, value: i32, order: &[i32]) -> i32 {
    if s.started == 0 {
        if event != START { return -1; }
        s.started = 1;
        s.keys = -1;
        s.action = SERVICE;
        return SERVICE;
    }
    match (s.action, event) {
        (SERVICE, 6) => { s.action = NONE; return NONE; }
        (LOAD_KEY, KEY_READY) if (0..=2).contains(&value) => s.keys = value,
        (LOAD_KEY | PASSWORD | INTERACTIVE, SKIP | UNAVAILABLE) => {
            let method = if s.action == LOAD_KEY { PUBLIC_KEY } else { s.action };
            let bit = 1 << (method - 1);
            if event == UNAVAILABLE { s.unavailable |= bit; } else { s.skipped |= bit; }
        }
        // A probe accepts only rejection or a validated PK_OK (RFC 4252 §7).
        (PUBLIC_KEY, 60) => {
            s.action = SIGNED_KEY;
            return SIGNED_KEY;
        }
        (PASSWORD, 60) => s.auth.change_required = 1,
        (INTERACTIVE | ANSWERS, 60) if (0..=32).contains(&value) => {
            if s.auth.rounds >= 32 { return -3; }
            s.auth.rounds += 1;
            s.index = value;
            s.action = ANSWERS;
            return ANSWERS;
        }
        (NONE | SIGNED_KEY | PASSWORD | INTERACTIVE | ANSWERS, 52) => {
            s.action = SUCCESS;
            return SUCCESS;
        }
        (NONE | PUBLIC_KEY | SIGNED_KEY | PASSWORD | INTERACTIVE | ANSWERS, 51 | PARTIAL) => {
            if event == PARTIAL {
                if !s.auth.accept_factor(s.action) { return -2; }
                s.skipped = 0;
            }
            s.offered = value;
        }
        _ => return -1,
    }
    let allowed = s.offered & !(s.unavailable | s.skipped);
    let keys = if s.keys < 0 { 1 } else { s.keys };
    let index = select(&s.auth, order, allowed, keys);
    if index < 0 { s.action = EXHAUSTED; return EXHAUSTED; }
    let chosen = order[index as usize];
    s.action = match chosen {
        PASSWORD => {
            s.auth.passwords += 1;
            s.password_requests += 1;
            s.index = s.password_requests;
            PASSWORD
        }
        PUBLIC_KEY if s.keys < 0 => {
            s.alternative = (select(&s.auth, order, allowed & !2, keys) >= 0) as i32;
            LOAD_KEY
        }
        PUBLIC_KEY => {
            s.index = s.auth.stage_probe;
            s.auth.stage_probe += 1;
            s.auth.probes += 1;
            PUBLIC_KEY
        }
        INTERACTIVE => {
            s.auth.conversations += 1;
            s.auth.rounds = 0;
            INTERACTIVE
        }
        _ => return -1,
    };
    s.action
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_auth_step(
    s: &mut Driver, event: i32, value: i32, order: *const i32, n: usize,
) -> i32 {
    if n == 0 || n > 3 || order.is_null() { return -1; }
    let action = advance(s, event, value, slice::from_raw_parts(order, n));
    s.pad_credentials = matches!(action, PASSWORD | ANSWERS) as i32;
    action
}

// Validate the current prompt before the adapter copies any secret bytes.
// The result includes each SSH string length prefix.
#[no_mangle]
pub unsafe extern "C" fn tc_ssh_auth_credential_size(
    state: &Driver,
    lengths: *const i32,
    count: usize,
) -> i32 {
    if count > 32 || (count > 0 && lengths.is_null()) {
        return -1;
    }
    let (limit, error) = match state.action {
        PASSWORD if count == 1 => (MAX_PASSWORD, -2),
        ANSWERS if state.index == count as i32 => (MAX_ANSWER, -3),
        _ => return -1,
    };
    let mut total = 0;
    for i in 0..count {
        let length = *lengths.add(i);
        if length < 0 { return -1; }
        if length as usize > limit { return error; }
        total += length as usize;
        if total > MAX_ANSWERS { return error; }
    }
    (total + count * 4) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authentication_layout_matches_the_managed_driver() {
        let s = Driver::default();
        let base = &s as *const Driver as usize;
        let a = &s.auth;
        assert_eq!(std::mem::size_of::<Auth>(), 36);
        assert_eq!(std::mem::size_of::<Driver>(), 76);
        let fields = [
            &a.passwords, &a.probes, &a.stage_probe, &a.conversations, &a.rounds,
            &a.stages, &a.password_used, &a.key_used, &a.change_required,
            &s.started, &s.action, &s.offered, &s.skipped, &s.unavailable, &s.keys,
            &s.password_requests, &s.index, &s.alternative, &s.pad_credentials,
        ];
        assert_eq!(fields.map(|p| p as *const i32 as usize - base),
            [0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 44, 48, 52, 56, 60, 64, 68, 72]);
    }

    #[test]
    fn driver_preserves_prompt_history_and_requires_final_success() {
        let mut s = Driver::default();
        let order = [PUBLIC_KEY, PASSWORD, INTERACTIVE];
        assert_eq!(advance(&mut s, START, 0, &order), SERVICE);
        assert_eq!(advance(&mut s, 6, 0, &order), NONE);
        assert_eq!(advance(&mut s, 51, 7, &order), LOAD_KEY);
        assert_eq!(s.alternative, 1);
        assert_eq!(advance(&mut s, KEY_READY, 1, &order), PUBLIC_KEY);
        assert_eq!(advance(&mut s, 51, 7, &order), PASSWORD);
        assert_eq!(s.index, 1);
        assert_eq!(advance(&mut s, 51, 7, &order), PASSWORD);
        assert_eq!(s.index, 2);
        assert_eq!(advance(&mut s, PARTIAL, 6, &order), PUBLIC_KEY);
        assert_eq!(advance(&mut s, 60, 0, &order), SIGNED_KEY);
        assert_eq!(advance(&mut s, PARTIAL, 7, &order), INTERACTIVE);
        assert_eq!(advance(&mut s, 60, 0, &order), ANSWERS);
        assert_eq!(advance(&mut s, 60, 0, &order), ANSWERS);
        assert_eq!(advance(&mut s, 52, 0, &order), SUCCESS);
        assert!(advance(&mut s, 52, 0, &order) < 0);
    }

    #[test]
    fn password_change_and_unavailable_keys_survive_partial_success() {
        let mut s = Driver::default();
        let order = [PASSWORD, PUBLIC_KEY, INTERACTIVE];
        advance(&mut s, START, 0, &order);
        advance(&mut s, 6, 0, &order);
        assert_eq!(advance(&mut s, 51, 7, &order), PASSWORD);
        assert_eq!(advance(&mut s, 60, 0, &order), LOAD_KEY);
        assert_eq!(advance(&mut s, UNAVAILABLE, 0, &order), INTERACTIVE);
        assert_eq!(advance(&mut s, PARTIAL, 3, &order), EXHAUSTED);
        assert_eq!(s.auth.change_required, 1);
    }

    #[test]
    fn stage_changes_reset_password_limit_but_keep_attempt_history() {
        let mut state = Driver::default();
        let order = [PASSWORD, PUBLIC_KEY];
        let step = |s: &mut Driver, event, value| unsafe {
            tc_ssh_auth_step(s, event, value, order.as_ptr(), order.len())
        };
        assert_eq!(step(&mut state, START, 0), SERVICE);
        assert_eq!(step(&mut state, 6, 0), NONE);
        assert_eq!(step(&mut state, 51, 3), PASSWORD);
        assert_eq!(state.index, 1);
        assert_eq!(step(&mut state, 51, 2), LOAD_KEY);
        assert_eq!(step(&mut state, KEY_READY, 1), PUBLIC_KEY);
        assert_eq!(step(&mut state, 60, 0), SIGNED_KEY);
        assert_eq!(step(&mut state, PARTIAL, 3), PASSWORD);
        assert_eq!(state.index, 2);
        assert_eq!(step(&mut state, 51, 3), PASSWORD);
        assert_eq!(state.index, 3);
        assert_eq!(step(&mut state, 51, 3), PASSWORD);
        assert_eq!(state.index, 4);
        assert_eq!(step(&mut state, 51, 3), EXHAUSTED);
    }

    #[test]
    fn signed_request_binds_session_and_signs_the_exact_unsigned_prefix() {
        let mut proof = [0; 128];
        let mut request = [0; 128];
        let common = b"\x00\x00\x00\x01u\x00\x00\x00\x01a\x00\x00\x00\x01k";
        let preimage = [&b"\x00\x00\x00\x01s"[..], common].concat();
        let fields = [&common[..], b"\x00\x00\x00\x01x"].concat();
        let prefix = encode(SIGNING_INPUT, &preimage, &mut proof).unwrap();
        let total = encode(SIGNED_REQUEST, &fields, &mut request).unwrap();
        assert_eq!(&proof[..5], &preimage[..5]);
        assert_eq!(&proof[5..prefix], &request[..total - 14]);
        assert_eq!(&request[total - 14..total], b"\x00\x00\x00\x0a\x00\x00\x00\x01a\x00\x00\x00\x01x");
    }
}

// Inputs are borrowed SSH strings. In particular password and challenge
// responses are written straight into a caller-owned, wipe-on-dispose buffer.
use super::{ssh_negotiation::valid_names, ssh_transport::field};
use std::slice;

fn encode(kind: i32, mut fields: &[u8], output: &mut [u8]) -> Option<usize> {
    let mut used = 0;
    let mut emit = |data: &[u8], prefixed: bool| -> Option<()> {
        if prefixed {
            output
                .get_mut(used..used + 4)?
                .copy_from_slice(&(data.len() as u32).to_be_bytes());
            used += 4;
        }
        output
            .get_mut(used..used + data.len())?
            .copy_from_slice(data);
        used += data.len();
        Some(())
    };
    if kind == SERVICE {
        emit(&[5], false)?;
        emit(b"ssh-userauth", true)?;
    } else if kind == ANSWERS {
        let mut total = 0;
        let mut count = 0u32;
        let answers = fields;
        while !fields.is_empty() {
            let answer = field(&mut fields)?;
            total += answer.len();
            count += 1;
            if count > 32
                || answer.len() > MAX_ANSWER
                || total > MAX_ANSWERS
                || std::str::from_utf8(answer).is_err()
            {
                return None;
            }
        }
        emit(&[61], false)?;
        emit(&count.to_be_bytes(), false)?;
        emit(answers, false)?;
    } else {
        if kind == SIGNING_INPUT {
            emit(field(&mut fields)?, true)?;
        }
        emit(&[50], false)?;
        emit(field(&mut fields)?, true)?;
        emit(b"ssh-connection", true)?;
        match kind {
            NONE => emit(b"none", true)?,
            PASSWORD => {
                let secret = field(&mut fields)?;
                if secret.len() > MAX_PASSWORD || std::str::from_utf8(secret).is_err() {
                    return None;
                }
                emit(b"password", true)?;
                emit(&[0], false)?;
                emit(secret, true)?;
            }
            PUBLIC_KEY | SIGNED_KEY | SIGNING_INPUT | SIGNED_REQUEST => {
                emit(b"publickey", true)?;
                emit(&[(kind != PUBLIC_KEY) as u8], false)?;
                let algorithm = field(&mut fields)?;
                emit(algorithm, true)?;
                emit(field(&mut fields)?, true)?;
                if kind == SIGNED_REQUEST {
                    let signature = field(&mut fields)?;
                    let length = (8 + algorithm.len() + signature.len()) as u32;
                    emit(&length.to_be_bytes(), false)?;
                    emit(algorithm, true)?;
                    emit(signature, true)?;
                }
            }
            INTERACTIVE => {
                emit(b"keyboard-interactive", true)?;
                emit(&[], true)?;
                emit(&[], true)?;
            }
            _ => return None,
        }
    }
    fields.is_empty().then_some(used)
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_auth_encode(
    kind: i32,
    input: *const u8,
    n: usize,
    output: *mut u8,
    size: usize,
) -> i32 {
    if (input.is_null() && n != 0) || output.is_null() || n > 262144 || size > 262144 {
        return -1;
    }
    let fields = if n == 0 {
        &[][..]
    } else {
        slice::from_raw_parts(input, n)
    };
    encode(kind, fields, slice::from_raw_parts_mut(output, size)).map_or(-1, |n| n as i32)
}

// Return typed fields as offsets into the authenticated packet. The SSH
// message number 60 has different grammar for each method.
fn decode(
    method: i32,
    packet: &[u8],
    probe: Option<(&[u8], &[u8])>,
    info: &mut [i32; 104],
) -> Option<i32> {
    let (&kind, mut rest) = packet.split_first()?;
    let mut total = 0;
    let mut prompt = |bytes: &[u8], index: usize, echo: u8| -> Option<()> {
        total += bytes.len();
        if bytes.len() > 8192 || total > 65536 || std::str::from_utf8(bytes).is_err() {
            return None;
        }
        info[2 + index * 3] = (bytes.as_ptr() as usize - packet.as_ptr() as usize) as i32;
        info[3 + index * 3] = bytes.len() as i32;
        info[4 + index * 3] = echo as i32;
        Some(())
    };
    match (method, kind) {
        (SERVICE, 6) if field(&mut rest)? == b"ssh-userauth" => (),
        (SERVICE, _) => return None,
        (_, 52) => (),
        (_, 51) => {
            let names = field(&mut rest)?;
            if !valid_names(names) {
                return None;
            }
            for name in names.split(|&b| b == b',') {
                info[0] |= match name {
                    b"password" => 1,
                    b"publickey" => 2,
                    b"keyboard-interactive" => 4,
                    _ => 0,
                };
            }
            info[1] = (*rest.first()? != 0) as i32;
            rest = &rest[1..];
        }
        (PUBLIC_KEY, 60) => {
            let (algorithm, key) = probe?;
            if field(&mut rest)? != algorithm || field(&mut rest)? != key {
                return None;
            }
        }
        (PASSWORD, 60) => {
            for index in 0..2 {
                let value = field(&mut rest)?;
                info[2 + index * 3] = (value.as_ptr() as usize - packet.as_ptr() as usize) as i32;
                info[3 + index * 3] = value.len() as i32;
            }
        }
        (INTERACTIVE, 60) => {
            prompt(field(&mut rest)?, 0, 0)?;
            prompt(field(&mut rest)?, 1, 0)?;
            prompt(field(&mut rest)?, 2, 0)?; // language tag
            let count = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
            if count > 32 {
                return None;
            }
            rest = &rest[4..];
            for i in 0..count {
                let text = field(&mut rest)?;
                prompt(text, i + 2, *rest.first()?)?;
                rest = &rest[1..];
            }
            info[0] = count as i32;
        }
        _ => return None,
    }
    rest.is_empty().then_some(kind as i32)
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_auth_decode_reply(
    state: &Driver,
    input: *const u8,
    n: usize,
    algorithm: *const u8,
    algorithm_len: usize,
    key: *const u8,
    key_len: usize,
    info: &mut [i32; 104],
) -> i32 {
    // A signed key request (6) admits success or failure but no second
    // PK_OK. Answers (5) resume the interactive conversation (3).
    let method = match state.action {
        ANSWERS => INTERACTIVE,
        action => action,
    };
    if state.started == 0
        || input.is_null()
        || n > 262144
        || !matches!(
            method,
            NONE | PASSWORD | PUBLIC_KEY | INTERACTIVE | SERVICE | SIGNED_KEY
        )
    {
        return -1;
    }
    info.fill(0);
    let probe = if method == PUBLIC_KEY {
        if algorithm.is_null()
            || key.is_null()
            || !(1..=64).contains(&algorithm_len)
            || !(1..=262144).contains(&key_len)
        {
            return -1;
        }
        Some((
            slice::from_raw_parts(algorithm, algorithm_len),
            slice::from_raw_parts(key, key_len),
        ))
    } else {
        None
    };
    match decode(method, slice::from_raw_parts(input, n), probe, info) {
        Some(52) if method == PUBLIC_KEY => -1,
        Some(51) if method == PUBLIC_KEY && info[1] != 0 => -2,
        reply => reply.unwrap_or(-1),
    }
}

#[cfg(test)]
mod reply_tests {
    use super::*;

    fn step(state: &mut Driver, event: i32, value: i32, order: &[i32]) -> i32 {
        unsafe { tc_ssh_auth_step(state, event, value, order.as_ptr(), order.len()) }
    }

    fn reply(state: &Driver, packet: &[u8]) -> i32 {
        unsafe {
            tc_ssh_auth_decode_reply(
                state, packet.as_ptr(), packet.len(), std::ptr::null(), 0,
                std::ptr::null(), 0, &mut [0; 104],
            )
        }
    }

    fn credential_bytes(state: &Driver, lengths: &[i32]) -> i32 {
        unsafe { tc_ssh_auth_credential_size(state, lengths.as_ptr(), lengths.len()) }
    }

    #[test]
    fn an_unsigned_key_probe_cannot_complete_a_factor() {
        let order = [PUBLIC_KEY, PASSWORD];
        for event in [52, PARTIAL] {
            let mut state = Driver::default();
            assert_eq!(step(&mut state, START, 0, &order), SERVICE);
            assert_eq!(step(&mut state, 6, 0, &order), NONE);
            assert_eq!(step(&mut state, 51, 3, &order), LOAD_KEY);
            assert_eq!(step(&mut state, KEY_READY, 1, &order), PUBLIC_KEY);
            assert!(step(&mut state, event, 1, &order) < 0);
        }
    }

    #[test]
    fn passwords_and_even_zero_prompt_answers_use_coarse_padding() {
        let mut state = Driver::default();
        let order = [PASSWORD, INTERACTIVE];
        let mut packet = |event, value, size| {
            let action = step(&mut state, event, value, &order);
            let n = crate::ssh_packet::tc_ssh_packet_size(size, 16, 1, state.pad_credentials);
            (action, n)
        };
        assert_eq!(packet(START, 0, 17), (SERVICE, 32));
        assert_eq!(packet(6, 0, 32), (NONE, 48));
        assert_eq!(packet(51, 5, 124), (PASSWORD, 256));
        assert_eq!(packet(PARTIAL, 5, 55), (INTERACTIVE, 64));
        assert_eq!(packet(60, 0, 5), (ANSWERS, 128));
        assert_eq!(packet(60, 1, 123), (ANSWERS, 128));
        assert_eq!(packet(51, 5, 55), (INTERACTIVE, 64));
    }

    #[test]
    fn credential_bytes_are_bounded_for_each_method_before_copying() {
        let mut state = Driver::default();
        let order = [PASSWORD, INTERACTIVE];
        assert_eq!(step(&mut state, START, 0, &order), SERVICE);
        assert_eq!(step(&mut state, 6, 0, &order), NONE);
        assert_eq!(step(&mut state, 51, 5, &order), PASSWORD);
        assert_eq!(credential_bytes(&state, &[16384]), 16388);
        assert_eq!(credential_bytes(&state, &[16385]), -2);
        assert_eq!(step(&mut state, PARTIAL, 5, &order), INTERACTIVE);
        assert_eq!(step(&mut state, 60, 8, &order), ANSWERS);
        assert_eq!(credential_bytes(&state, &[8192; 8]), 65568);
        assert_eq!(credential_bytes(&state, &[8193, 0, 0, 0, 0, 0, 0, 0]), -3);
        assert_eq!(step(&mut state, 60, 9, &order), ANSWERS);
        assert_eq!(credential_bytes(&state, &[8192; 9]), -3);
    }

    #[test]
    fn answer_count_matches_only_the_current_challenge_even_for_empty_answers() {
        let mut state = Driver::default();
        let order = [INTERACTIVE];
        assert_eq!(step(&mut state, START, 0, &order), SERVICE);
        assert_eq!(step(&mut state, 6, 0, &order), NONE);
        assert_eq!(step(&mut state, 51, 4, &order), INTERACTIVE);
        assert_eq!(credential_bytes(&state, &[]), -1);
        assert_eq!(step(&mut state, 60, 2, &order), ANSWERS);
        assert_eq!(credential_bytes(&state, &[3]), -1);
        assert_eq!(credential_bytes(&state, &[3, 0]), 11);
        assert_eq!(credential_bytes(&state, &[3, 0, 1]), -1);
        assert_eq!(step(&mut state, 60, 0, &order), ANSWERS);
        assert_eq!(credential_bytes(&state, &[0]), -1);
        assert_eq!(credential_bytes(&state, &[]), 0);
    }

    #[test]
    fn each_round_expects_the_reply_for_the_pending_authentication_action() {
        let mut state = Driver::default();
        let order = [PASSWORD, INTERACTIVE];
        let question = b"\x3c\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        assert_eq!(reply(&state, &[52]), -1);
        assert_eq!(step(&mut state, START, 0, &order), SERVICE);
        assert_eq!(reply(&state, &[52]), -1);
        assert_eq!(step(&mut state, 6, 0, &order), NONE);
        assert_eq!(step(&mut state, 51, 5, &order), PASSWORD);
        assert_eq!(reply(&state, question), -1);
        assert_eq!(step(&mut state, 51, 5, &order), PASSWORD);
        assert_eq!(step(&mut state, PARTIAL, 5, &order), INTERACTIVE);
        assert_eq!(reply(&state, question), 60);
        assert_eq!(step(&mut state, 60, 0, &order), ANSWERS);
        assert_eq!(reply(&state, question), 60);
        assert_eq!(reply(&state, &[52, 0]), -1);
        assert_eq!(step(&mut state, 52, 0, &order), SUCCESS);
        assert_eq!(reply(&state, &[52]), -1);
    }

    #[test]
    fn pk_ok_requires_the_exact_unsigned_probe() {
        let order = [PUBLIC_KEY, PASSWORD];
        let packet = b"\x3c\0\0\0\x03alg\0\0\0\x03k\0y";
        let decode_reply = |state: &Driver, input: &[u8]| unsafe {
            tc_ssh_auth_decode_reply(
                state, input.as_ptr(), input.len(), b"alg".as_ptr(), 3,
                b"k\0y".as_ptr(), 3, &mut [0; 104],
            )
        };
        for (event, expected) in [(52, SUCCESS), (51, PASSWORD), (PARTIAL, PASSWORD)] {
            let mut state = Driver::default();
            assert_eq!(step(&mut state, START, 0, &order), SERVICE);
            assert_eq!(step(&mut state, 6, 0, &order), NONE);
            assert_eq!(step(&mut state, 51, 3, &order), LOAD_KEY);
            assert_eq!(step(&mut state, KEY_READY, 1, &order), PUBLIC_KEY);
            assert_eq!(decode_reply(&state, &[52]), -1);
            assert_eq!(decode_reply(&state, &[51, 0, 0, 0, 0, 1]), -2);
            assert_eq!(decode_reply(&state, &[51, 0, 0, 0, 0, 0]), 51);
            assert_eq!(reply(&state, packet), -1);
            for i in 0..packet.len() {
                let mut altered = *packet;
                altered[i] ^= 1;
                assert_eq!(decode_reply(&state, &altered), -1);
            }
            assert_eq!(decode_reply(&state, &[&packet[..], &[0]].concat()), -1);
            assert_eq!(decode_reply(&state, packet), 60);
            assert_eq!(step(&mut state, 60, 0, &order), SIGNED_KEY);
            assert_eq!(decode_reply(&state, packet), -1);
            assert_eq!(reply(&state, &[52]), 52);
            assert_eq!(step(&mut state, event, 3, &order), expected);
        }
    }

    #[test]
    fn failure_methods_allow_an_empty_list_but_not_empty_items() {
        let mut info = [0; 104];
        assert_eq!(decode(NONE, b"3\0\0\0\0\0", None, &mut info), Some(51));
        assert_eq!(
            decode(NONE, b"3\0\0\0\x09password,\0", None, &mut info),
            None
        );
        assert_eq!(
            decode(NONE, b"3\0\0\0\x08password\x01", None, &mut info),
            Some(51)
        );
        assert_eq!(&info[..2], &[1, 1]);
    }
}
