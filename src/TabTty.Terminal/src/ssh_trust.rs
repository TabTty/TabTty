//! One connection owns this state. Consecutive exchanges with the same host
//! key share a decision. Returning to an older key starts a new generation.
const REGISTER: i32 = 0;
const PRESENT: i32 = 1;
const APPROVE: i32 = 2;
const REJECT: i32 = 3;
const ALLOWED: i32 = 4;
const HOLD: i32 = 5;
const DRAIN: i32 = 6;
const DEFER: i32 = 7;
const FLUSH: i32 = 8;
const CANCEL: i32 = 9;

#[derive(Default)]
#[repr(C)]
pub struct Trust {
    current: i64,
    approved: i64,
    prompt: i64,
    held: i64,
    deferred: i64,
    flushed: i64,
    size: usize,
    key: [[u8; 32]; 2],
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_trust(
    state: &mut Trust,
    event: i32,
    id: i64,
    fingerprint: *const u8,
    length: usize,
) -> i64 {
    if state.prompt < 0 {
        return 0;
    }
    match event {
        REGISTER if !fingerprint.is_null() && (1..=64).contains(&length) => {
            let bytes = std::slice::from_raw_parts(fingerprint, length);
            let key = std::slice::from_raw_parts_mut(state.key.as_mut_ptr().cast::<u8>(), 64);
            if length != state.size || bytes != &key[..length] {
                if state.current == i64::MAX {
                    return -1;
                }
                key[..length].copy_from_slice(bytes);
                state.size = length;
                state.current += 1;
            }
            state.current
        }
        PRESENT if id > 0 && id <= state.approved => 0,
        PRESENT
            if state.prompt == 0
                && id <= state.current
                && id == state.approved.saturating_add(1) =>
        {
            state.prompt = id;
            1
        }
        APPROVE if id > 0 && state.prompt == id => {
            state.approved = id;
            state.prompt = 0;
            1
        }
        REJECT if id > 0 && state.prompt == id => {
            state.prompt = -1;
            1
        }
        ALLOWED => (id > 0 && id <= state.approved) as i64,
        HOLD if state.current > 0 && state.held < 129 => {
            state.held += 1;
            state.current
        }
        DRAIN if id > 0 && id <= state.approved && state.held > 0 => {
            state.held -= 1;
            1
        }
        DEFER if state.current > 0 && state.deferred < i64::MAX => {
            state.deferred += 1;
            state.deferred
        }
        FLUSH
            if state.held == 0
                && state.approved == state.current
                && state.flushed < state.deferred
                && id == state.flushed + 1 =>
        {
            state.flushed = id;
            1
        }
        CANCEL => {
            state.prompt = -1;
            1
        }
        APPROVE | REJECT | DRAIN | FLUSH => 0,
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_responses_follow_held_packets_and_stop_on_cancellation() {
        let mut state = Trust::default();
        let mut step = |which, id, key: &[u8]| unsafe {
            tc_ssh_trust(&mut state, which, id, key.as_ptr(), key.len())
        };
        let a = step(REGISTER, 0, b"A");
        step(PRESENT, a, &[]);
        let held = step(HOLD, 0, &[]);
        let one = step(DEFER, 0, &[]);
        let two = step(DEFER, 0, &[]);
        assert_eq!(step(DRAIN, held, &[]), 0);
        assert_eq!(step(FLUSH, one, &[]), 0);
        step(APPROVE, a, &[]);
        assert_eq!(step(FLUSH, one, &[]), 0);
        assert_eq!(step(DRAIN, held, &[]), 1);
        assert_eq!(step(FLUSH, two, &[]), 0);
        assert_eq!(step(FLUSH, one, &[]), 1);
        assert_eq!(step(FLUSH, one, &[]), 0);
        assert_eq!(step(FLUSH, two, &[]), 1);
        let b = step(REGISTER, 0, b"B");
        step(PRESENT, b, &[]);
        let late = step(DEFER, 0, &[]);
        assert_eq!(step(CANCEL, 0, &[]), 1);
        assert_eq!(step(APPROVE, b, &[]), 0);
        assert_eq!(step(FLUSH, late, &[]), 0);
    }

    #[test]
    fn only_the_pending_host_key_can_release_its_packets() {
        let mut state = Trust::default();
        let mut event = |which, id, key: &[u8]| unsafe {
            tc_ssh_trust(&mut state, which, id, key.as_ptr(), key.len())
        };
        let a = event(REGISTER, 0, b"A");
        assert_eq!(a, 1);
        assert_eq!(event(PRESENT, a, b""), 1);
        assert_eq!(event(REGISTER, 0, b"A"), a);
        let b = event(REGISTER, 0, b"B");
        assert_eq!(event(APPROVE, b, b""), 0);
        assert_eq!(event(ALLOWED, a, b""), 0);
        assert_eq!(event(APPROVE, a, b""), 1);
        assert_eq!(event(ALLOWED, a, b""), 1);
        assert_eq!(event(PRESENT, b, b""), 1);
        assert_eq!(event(APPROVE, a, b""), 0);
        assert_eq!(event(ALLOWED, b, b""), 0);
        assert_eq!(event(REJECT, a, b""), 0);
        assert_eq!(event(REJECT, b, b""), 1);
        assert_eq!(event(APPROVE, b, b""), 0);
        assert_eq!(event(ALLOWED, b, b""), 0);
    }
}
