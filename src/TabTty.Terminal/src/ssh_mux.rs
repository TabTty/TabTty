//! One reader advances the transport pump. A separate short, serialized
//! ledger correlates channel requests committed by the shared writer.
use super::ssh_channel::{Recipient, OPEN_CONFIRMED, OPEN_NOT_REQUESTED, OPEN_PENDING, OPEN_REFUSED};

const TIMER: u32 = 0;
const RECEIVED: u32 = 2;
const REPLY: u32 = 3;
const DEFER: u32 = 4;
const FLUSH: u32 = 5;
const OPEN_CONTROL: u32 = 6;
const HOLD: u32 = 7;
const DRAIN: u32 = 8;
const READY: u32 = 9;

const STARTING: u32 = 1;
const DUE: u32 = 2;
const CLOSED: u32 = 4;

const INVALID: i32 = -1;
const TIMEOUT: i32 = -2;
const CONTROL_LIMIT: i32 = -3;
const WAIT: i32 = 0;
const PROBE: i32 = 1;
const REKEY: i32 = 2;
const BACKPRESSURE: i32 = 4;

#[repr(C)]
#[derive(Default)]
struct Budget {
    count: u32,
    bytes: u32,
}
impl Budget {
    fn add(&mut self, n: u64, limit: u32) -> bool {
        if self.count >= 128 || n > u64::from(limit - self.bytes) {
            return false;
        }
        self.count += 1;
        self.bytes += n as u32;
        true
    }
    fn remove(&mut self, n: u64) -> bool {
        if self.count == 0 || n > u64::from(self.bytes) {
            return false;
        }
        self.count -= 1;
        self.bytes -= n as u32;
        true
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Pump {
    last: u64,
    outstanding: u64,
    idle: u32,
    opening: u32,
    deferred: Budget,
    held: Budget,
}

impl Pump {
    fn poll(&mut self, event: u32, n: u64, interval: u64, flags: u32) -> i32 {
        match event {
            TIMER | READY if flags & CLOSED != 0 => WAIT,
            TIMER | READY if flags & DUE != 0 => REKEY,
            READY => WAIT,
            TIMER
                if flags & STARTING != 0
                    || interval == 0
                    || n.saturating_sub(self.last) < interval =>
            {
                WAIT
            }
            TIMER if self.idle >= 3 => TIMEOUT,
            TIMER => {
                self.last = n;
                self.idle += 1;
                self.outstanding += 1;
                PROBE
            }
            RECEIVED => {
                self.last = n;
                self.idle = 0;
                WAIT
            }
            REPLY if self.outstanding != 0 => {
                self.outstanding -= 1;
                WAIT
            }
            OPEN_CONTROL if self.opening < 128 => {
                self.opening += 1;
                WAIT
            }
            DEFER if self.deferred.add(n, 262144) => WAIT,
            OPEN_CONTROL | DEFER => CONTROL_LIMIT,
            FLUSH if self.deferred.remove(n) => WAIT,
            HOLD if self.held.add(n, 65536) => WAIT,
            HOLD => BACKPRESSURE,
            DRAIN if self.held.remove(n) => WAIT,
            _ => INVALID,
        }
    }
}

#[no_mangle]
pub extern "C" fn tc_ssh_poll(s: &mut Pump, event: u32, n: u64, interval: u64, flags: u32) -> i32 {
    s.poll(event, n, interval, flags)
}

const RELEASE: u32 = 1;
pub(super) const COMMIT: u32 = 2;
const ROUTE: u32 = 4;
pub(super) const OPEN: u32 = 5;
const LEAVE_WAIT: u32 = 6;

#[derive(Default)]
#[repr(C)]
struct Identity {
    phase: u32,
    peer: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct Channels {
    next: u32,
    active: u32,
    terminal_pending: u32,
    transfer_pending: u32,
    terminal: Identity,
    transfer: Identity,
    waiting: u32,
}

// NativeSshMux.Channels flattens the two identities into four u32 fields.
const _: () = {
    assert!(std::mem::size_of::<Channels>() == 36);
    assert!(std::mem::size_of::<Identity>() == 8);
};

#[test]
fn channel_offsets_match_the_managed_abi() {
    let s = Channels::default();
    let base = &s as *const Channels as usize;
    let fields = [
        &s.next, &s.active, &s.terminal_pending, &s.transfer_pending,
        &s.terminal.phase, &s.terminal.peer, &s.transfer.phase, &s.transfer.peer, &s.waiting,
    ];
    assert_eq!(fields.map(|p| p as *const u32 as usize - base), [0, 4, 8, 12, 16, 20, 24, 28, 32]);
}

struct ResolvedChannel<'a> {
    recipient: Recipient,
    identity: &'a mut Identity,
    pending: &'a mut u32,
}

impl ResolvedChannel<'_> {
    fn commit_request(self) -> bool {
        if self.identity.phase != OPEN_CONFIRMED || *self.pending != 0 {
            return false;
        }
        *self.pending = 1;
        true
    }

    fn take_pending_request(self) -> bool {
        std::mem::take(self.pending) != 0
    }
}

impl Channels {
    fn resolve(&mut self, id: u32) -> Option<ResolvedChannel<'_>> {
        if id == 0 {
            Some(ResolvedChannel {
                recipient: Recipient::Terminal,
                identity: &mut self.terminal,
                pending: &mut self.terminal_pending,
            })
        } else if id == self.active {
            Some(ResolvedChannel {
                recipient: Recipient::Transfer { terminal_peer: self.terminal.peer },
                identity: &mut self.transfer,
                pending: &mut self.transfer_pending,
            })
        } else {
            None
        }
    }
}

#[no_mangle]
pub extern "C" fn tc_ssh_channels(s: &mut Channels, event: u32, id: u32) -> u32 {
    if event == LEAVE_WAIT && id == 0 && s.waiting == 1 {
        s.waiting = 0;
        return 1;
    }
    let Some(channel) = s.resolve(id) else { return 0 };
    match event {
        OPEN if channel.identity.phase == OPEN_NOT_REQUESTED => channel.identity.phase = OPEN_PENDING,
        RELEASE if matches!(channel.recipient, Recipient::Transfer { .. }) => {
            *channel.identity = Identity::default();
            channel.take_pending_request();
            s.active = 0;
        }
        COMMIT => return u32::from(channel.commit_request()),
        ROUTE => (),
        _ => return 0,
    }
    1
}

// One successor can wait while the old parser, writer and memory lease
// drain. Releasing a channel never hands its local ID to the successor.
#[no_mangle]
pub extern "C" fn tc_ssh_reserve_transfer(s: &mut Channels, closing: i32, waiter: u32) -> i64 {
    if s.waiting != waiter {
        return 0;
    }
    if s.active == 0 {
        if s.next == u32::MAX {
            return 0;
        }
        s.next += 1;
        s.active = s.next;
        return i64::from(s.active);
    }
    if closing == 0 {
        return 0;
    }
    s.waiting = 1;
    -1
}

// Only the channel that committed OPEN can adopt this peer number. Keep a
// cancelled OPEN alive until its late confirmation has received CLOSE.
#[no_mangle]
pub extern "C" fn tc_ssh_mux_route(
    s: &mut Channels,
    kind: u32,
    id: u32,
    value: u32,
    lifetime: u32,
) -> i32 {
    use super::ssh_channel::{CONFIRM, FAILURE, IGNORE, REFUSE, REQUEST_CLOSE, SUCCESS};
    let channel = match s.resolve(id) {
        Some(active) => active,
        // Local IDs are monotone. Retired EOF, CLOSE and request replies
        // cannot refer to the active slot even if its peer number is reused.
        None => return if id <= s.next && matches!(kind, 96 | 97 | 99 | 100) { IGNORE } else { -1 },
    };
    let route = channel.recipient.route(kind, value, channel.identity.phase, lifetime);
    if route == CONFIRM {
        channel.identity.phase = OPEN_CONFIRMED;
        channel.identity.peer = value;
        if matches!(channel.recipient, Recipient::Transfer { .. }) && lifetime & REQUEST_CLOSE != 0 {
            return 13;
        }
    } else if route == REFUSE {
        channel.identity.phase = OPEN_REFUSED;
    } else if matches!(route, SUCCESS | FAILURE) && !channel.take_pending_request() {
        return -1;
    }
    route
}

// Choose only between uncommitted packets. Preserve FIFO within a class
// and grant a waiting transfer one turn after eight interactive packets.
#[no_mangle]
pub extern "C" fn tc_ssh_choose_bulk(burst: &mut u32, interactive: u32, bulk: u32) -> u32 {
    if bulk == 0 {
        *burst = 0;
        return 0;
    }
    if interactive == 0 || *burst >= 8 {
        *burst = 0;
        return 1;
    }
    *burst += 1;
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_transfer_ids_never_wrap_or_consume_terminal_replies() {
        let s = &mut Channels { next: u32::MAX - 1, ..Channels::default() };
        assert_eq!(tc_ssh_channels(s, OPEN, 0), 1);
        assert_eq!(tc_ssh_mux_route(s, 91, 0, 7, 0), 1);
        assert_eq!(tc_ssh_channels(s, COMMIT, 0), 1);
        assert_eq!(tc_ssh_channels(s, 0, 0), 0); // Retired generic reservation.
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 0), i64::from(u32::MAX));
        assert_eq!(tc_ssh_channels(s, RELEASE, u32::MAX), 1);
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 0), 0);
        assert_eq!(tc_ssh_mux_route(s, 99, 0, 0, 0), 9);
    }

    #[test]
    fn readiness_and_timer_share_rekey_priority_without_peer_notifications() {
        let pump = &mut Pump::default();
        assert_eq!(tc_ssh_poll(pump, 1, 0, 0, 0), INVALID);
        for event in [TIMER, READY] {
            assert_eq!(tc_ssh_poll(pump, event, 0, 0, CLOSED | DUE), WAIT);
            assert_eq!(tc_ssh_poll(pump, event, 0, 0, DUE), REKEY);
            assert_eq!(tc_ssh_poll(pump, event, 0, 0, 0), WAIT);
        }
    }

    #[test]
    fn retired_channel_replies_do_not_tear_down_the_replacement() {
        let s = &mut Channels::default();
        assert_eq!(tc_ssh_channels(s, OPEN, 0), 1);
        assert_eq!(tc_ssh_mux_route(s, 91, 0, 7, 0), 1);
        let old = tc_ssh_reserve_transfer(s, 0, 0) as u32;
        assert_eq!(tc_ssh_channels(s, OPEN, old), 1);
        assert_eq!(tc_ssh_mux_route(s, 91, old, 11, 0), 1);
        assert_eq!(tc_ssh_channels(s, COMMIT, old), 1);
        assert_eq!(tc_ssh_mux_route(s, 97, old, 0, 0), 7);
        assert_eq!(tc_ssh_channels(s, RELEASE, old), 1);
        let next = tc_ssh_reserve_transfer(s, 0, 0) as u32;
        assert_eq!(tc_ssh_channels(s, OPEN, next), 1);
        assert_eq!(tc_ssh_mux_route(s, 91, next, 11, 0), 1);
        assert_eq!(tc_ssh_channels(s, ROUTE, next), 1);
        assert_eq!(tc_ssh_channels(s, ROUTE, old), 0);
        assert_eq!(tc_ssh_channels(s, COMMIT, old), 0);
        assert_eq!(tc_ssh_mux_route(s, 99, next, 0, 0), -1);
        assert_eq!(tc_ssh_channels(s, ROUTE, next + 1), 0);
        for local in [0, next] {
            assert_eq!(tc_ssh_channels(s, COMMIT, local), 1);
        }
        for kind in 91..=100 {
            let expected = if matches!(kind, 96 | 97 | 99 | 100) { 12 } else { -1 };
            assert_eq!(tc_ssh_mux_route(s, kind, old, 11, 0), expected);
            assert_eq!(tc_ssh_mux_route(s, kind, next + 1, 11, 0), -1);
        }
        for local in [0, next] {
            assert_eq!(tc_ssh_mux_route(s, 99, local, 0, 0), 9);
            assert_eq!(tc_ssh_mux_route(s, 100, local, 0, 0), -1);
            assert_eq!(tc_ssh_mux_route(s, 93, local, 12, 0), 3);
        }
        assert_eq!(tc_ssh_mux_route(s, 94, next, 0, 0), 4);
    }

    #[test]
    fn reopening_waits_for_cleanup_and_cancellation_returns_the_waiter_slot() {
        let s = &mut Channels::default();
        let first = tc_ssh_reserve_transfer(s, 0, 0);
        assert_eq!(first, 1);
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 0), 0);
        assert_eq!(tc_ssh_reserve_transfer(s, 1, 0), -1);
        assert_eq!(tc_ssh_reserve_transfer(s, 1, 0), 0);
        assert_eq!(tc_ssh_channels(s, LEAVE_WAIT, 0), 1);
        assert_eq!(tc_ssh_reserve_transfer(s, 1, 0), -1);
        assert_eq!(tc_ssh_channels(s, RELEASE, first as u32), 1);
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 0), 0);
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 1), 2);
        assert_eq!(tc_ssh_channels(s, LEAVE_WAIT, 0), 1);
        assert_eq!(tc_ssh_channels(s, RELEASE, first as u32), 0);
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 0), 0);
    }

    #[test]
    fn a_late_confirmation_only_closes_its_original_peer_channel() {
        let s = &mut Channels::default();
        assert_eq!(tc_ssh_channels(s, OPEN, 0), 1);
        assert_eq!(tc_ssh_mux_route(s, 91, 0, 5, 0), 1);
        let first = tc_ssh_reserve_transfer(s, 0, 0) as u32;
        assert_eq!(tc_ssh_mux_route(s, 91, first, 10, 0), -1);
        assert_eq!(tc_ssh_channels(s, OPEN, first), 1);
        assert_eq!(tc_ssh_mux_route(s, 91, first, 5, 2), -1);
        assert_eq!(tc_ssh_mux_route(s, 91, first, 10, 2), 13);
        assert_eq!(s.transfer.peer, 10);
        assert_eq!(s.terminal.peer, 5);
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 0) as u32, 0);
        assert_eq!(tc_ssh_mux_route(s, 97, first, 0, 2), 7);
        assert_eq!(tc_ssh_channels(s, RELEASE, first), 1);
        let next = tc_ssh_reserve_transfer(s, 0, 0) as u32;
        assert_ne!(first, next);
        assert_eq!(tc_ssh_channels(s, OPEN, next), 1);
        assert_eq!(tc_ssh_mux_route(s, 91, next, 10, 0), 1);
        assert_eq!(tc_ssh_channels(s, RELEASE, first), 0);
        assert_eq!(tc_ssh_mux_route(s, 93, first, 111, 0), -1);
        assert_eq!(tc_ssh_mux_route(s, 93, next, 111, 0), 3);
        assert_eq!(tc_ssh_mux_route(s, 94, 0, 0, 0), 4);
    }

    #[test]
    fn control_capacity_is_distinct_from_invalid_input() {
        let mut pump = Pump::default();
        for event in [OPEN_CONTROL, DEFER] {
            for _ in 0..128 {
                assert_eq!(pump.poll(event, 1, 0, 0), WAIT);
            }
            assert_eq!(pump.poll(event, 1, 0, 0), CONTROL_LIMIT);
        }
        assert_eq!(pump.poll(FLUSH, 1, 0, 0), WAIT);
        assert_eq!(pump.poll(DEFER, 1, 0, 0), WAIT);
        assert_eq!(pump.poll(REPLY, 0, 0, 0), INVALID);
        assert_eq!(pump.poll(FLUSH, 129, 0, 0), INVALID);
    }

    #[test]
    fn writer_bounds_bulk_wait_without_penalizing_an_idle_transfer() {
        let mut burst = 0;
        for _ in 0..8 {
            assert_eq!(tc_ssh_choose_bulk(&mut burst, 1, 1), 0);
        }
        assert_eq!(tc_ssh_choose_bulk(&mut burst, 1, 1), 1);
        assert_eq!(tc_ssh_choose_bulk(&mut burst, 1, 1), 0);
        assert_eq!(tc_ssh_choose_bulk(&mut burst, 1, 0), 0);
        assert_eq!(burst, 0);
        assert_eq!(tc_ssh_choose_bulk(&mut burst, 0, 1), 1);
    }

    #[test]
    fn rekey_and_input_take_priority_over_idle_probes() {
        let mut s = Pump::default();
        assert_eq!(s.poll(RECEIVED, 0, 10, 0), WAIT);
        assert_eq!(s.poll(TIMER, 10, 10, STARTING), WAIT);
        assert_eq!(s.poll(TIMER, 11, 10, DUE), REKEY);
        for t in [20, 30, 40] {
            assert_eq!(s.poll(TIMER, t, 10, 0), PROBE);
        }
        assert_eq!(s.poll(RECEIVED, 41, 10, 0), WAIT);
        assert_eq!(s.poll(TIMER, 50, 10, 0), WAIT);
        assert_eq!(s.poll(TIMER, 51, 10, 0), PROBE);
        for _ in 0..4 {
            assert_eq!(s.poll(REPLY, 51, 0, 0), WAIT);
        }
        assert_eq!(s.poll(REPLY, 51, 0, 0), INVALID);
    }

    #[test]
    fn commitment_requires_open_confirmation_for_both_channels() {
        for decision in [91, 92] {
            let s = &mut Channels::default();
            assert_eq!(tc_ssh_reserve_transfer(s, 0, 0), 1);
            for id in [0, 1] {
                assert_eq!(tc_ssh_channels(s, COMMIT, id), 0);
                assert_eq!(tc_ssh_channels(s, OPEN, id), 1);
                assert_eq!(tc_ssh_channels(s, COMMIT, id), 0);
                assert_eq!(tc_ssh_mux_route(s, 99, id, 0, 0), -1);
                assert_eq!(tc_ssh_mux_route(s, decision, id, 7 + id, 0), if decision == 91 { 1 } else { 2 });
                assert_eq!(tc_ssh_channels(s, COMMIT, id), u32::from(decision == 91));
            }
        }
    }

    #[test]
    fn dispatch_consumes_only_the_matching_pending_request_once() {
        let s = &mut Channels::default();
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 0), 1);
        for id in [0, 1] {
            assert_eq!(tc_ssh_channels(s, OPEN, id), 1);
            assert_eq!(tc_ssh_mux_route(s, 91, id, 7 + id, 0), 1);
            assert_eq!(tc_ssh_mux_route(s, 99, id, 0, 0), -1);
            assert_eq!(tc_ssh_mux_route(s, 100, id, 0, 0), -1);
            assert_eq!(tc_ssh_channels(s, COMMIT, id), 1);
            assert_eq!(tc_ssh_channels(s, 3, id), 0); // Retired COMPLETE event.
            assert_eq!(tc_ssh_channels(s, COMMIT, id), 0);
        }
        assert_eq!(tc_ssh_mux_route(s, 100, 1, 0, 0), 10);
        assert_eq!(tc_ssh_mux_route(s, 100, 1, 0, 0), -1);
        assert_eq!(tc_ssh_mux_route(s, 99, 1, 0, 0), -1);
        assert_eq!(tc_ssh_channels(s, COMMIT, 0), 0);
        assert_eq!(tc_ssh_channels(s, COMMIT, 1), 1);
        assert_eq!(tc_ssh_mux_route(s, 99, 0, 0, 0), 9);
        assert_eq!(tc_ssh_mux_route(s, 99, 0, 0, 0), -1);
        assert_eq!(tc_ssh_mux_route(s, 99, 1, 0, 0), 9);
    }

    #[test]
    fn deferred_close_waits_for_the_new_keys_and_cannot_be_lost() {
        let mut s = Pump::default();
        assert_eq!(s.poll(DEFER, 5, 0, 0), WAIT);
        assert_eq!(s.poll(DEFER, 262140, 0, 0), CONTROL_LIMIT);
        assert_eq!(s.poll(FLUSH, 5, 0, 0), WAIT);
        assert_eq!(s.poll(FLUSH, 5, 0, 0), INVALID);
    }
}
