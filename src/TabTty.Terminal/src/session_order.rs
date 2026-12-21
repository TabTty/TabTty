//! FIFO admission for a session operation. The adapter serializes entry
//! and owns the movable ticket storage and the waiters' Windows/.NET wakeups.
use std::slice;

#[repr(C)]
#[derive(Default)]
pub struct Admission {
    current: u64,
    last: u64,
    waiting: u32,
    closed: u32,
    receive: u64,
}

impl Admission {
    fn issue(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    unsafe fn enter(&mut self, tickets: *mut u64, capacity: u32, wait: bool) -> i32 {
        if self.closed != 0 {
            return -2;
        }
        if self.current == 0 {
            self.current = self.issue();
            return 1;
        }
        if wait { self.enqueue(tickets, capacity, None) } else { 0 }
    }

    // A deferred reply takes the receive ticket. Insert a replacement
    // reservation immediately behind it, ahead of any newer input.
    unsafe fn enqueue(&mut self, tickets: *mut u64, capacity: u32, after: Option<u64>) -> i32 {
        if self.waiting >= capacity {
            return -1;
        }
        let n = self.waiting as usize;
        let queue = slice::from_raw_parts_mut(tickets, n + 1);
        let at = match after {
            None => n,
            Some(id) if self.current == id => 0,
            Some(id) => match queue[..n].iter().position(|&ticket| ticket == id) {
                Some(index) => index + 1,
                None => return -2,
            },
        };
        queue.copy_within(at..n, at + 1);
        queue[at] = self.issue();
        self.waiting += 1;
        0
    }

    // Remove a specific waiter, or take the front when handing off a grant.
    // An empty managed array can be pinned as a null pointer.
    unsafe fn remove(&mut self, tickets: *mut u64, id: Option<u64>) -> Option<u64> {
        if self.waiting == 0 {
            return None;
        }
        let queue = slice::from_raw_parts_mut(tickets, self.waiting as usize);
        let at = match id {
            Some(id) => queue.iter().position(|&ticket| ticket == id)?,
            None => 0,
        };
        let ticket = queue[at];
        queue.copy_within(at + 1.., at);
        self.waiting -= 1;
        Some(ticket)
    }

    unsafe fn finish(&mut self, tickets: *mut u64, id: u64) -> u64 {
        if id == 0 {
            return 0;
        }
        if id != self.current {
            self.remove(tickets, Some(id));
            return 0;
        }
        self.current = self.remove(tickets, None).unwrap_or(0);
        // A receive reservation has no registered writer to notify.
        if self.current == self.receive { 0 } else { self.current }
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_order_enter(
    state: &mut Admission,
    tickets: *mut u64,
    capacity: u32,
    wait: u64,
) -> i32 {
    state.enter(tickets, capacity, wait != 0)
}

// The in-flight writer still owns its result. No queued operation was issued.
#[no_mangle]
pub extern "C" fn tc_order_close(state: &mut Admission) {
    state.closed = 1;
    state.waiting = 0;
    state.receive = 0;
}

// Reserve the position at receipt, before parsing can publish a bell or other
// observation. Earlier input keeps its grant. No actual write waits for parsing.
#[no_mangle]
pub unsafe extern "C" fn tc_order_receive(
    state: &mut Admission,
    tickets: *mut u64,
    capacity: u32,
) -> i32 {
    let result = state.enter(tickets, capacity, true);
    if result >= 0 {
        state.receive = state.last;
    }
    result
}

// A paste may finish between receive batches. A detached reply can use
// this turn, but the remaining bytes still precede later input.
#[no_mangle]
pub unsafe extern "C" fn tc_order_deferred_reply(
    state: &mut Admission,
    tickets: *mut u64,
    capacity: u32,
) -> u64 {
    let id = state.receive;
    if id == 0 {
        return 0;
    }
    match state.enqueue(tickets, capacity, Some(id)) {
        -1 => u64::MAX,
        0 => {
            state.receive = state.last;
            id
        }
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn tc_order_reply(state: &mut Admission) -> u64 {
    std::mem::take(&mut state.receive)
}

// No reply, deferred paste reply, or failed receive. Discard only this
// reservation and notify a successor if the reservation held the grant.
#[no_mangle]
pub unsafe extern "C" fn tc_order_received(state: &mut Admission, tickets: *mut u64) -> u64 {
    let id = std::mem::take(&mut state.receive);
    state.finish(tickets, id)
}

// Return the successor to notify if cancellation raced a grant.
#[no_mangle]
pub unsafe extern "C" fn tc_order_cancel(state: &mut Admission, tickets: *mut u64, id: u64) -> u64 {
    state.finish(tickets, id)
}

#[no_mangle]
pub unsafe extern "C" fn tc_order_release(state: &mut Admission, tickets: *mut u64) -> u64 {
    state.finish(tickets, state.current)
}

#[repr(C)]
#[derive(Default)]
pub struct PacketProgress {
    pub(super) confirmed: i32,
    pending: i32,
    uncertain: i32,
    settled: i32,
    pub(super) outcome: i32,
}

const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<PacketProgress>() == 20);
    assert!(offset_of!(PacketProgress, confirmed) == 0);
    assert!(offset_of!(PacketProgress, pending) == 4);
    assert!(offset_of!(PacketProgress, uncertain) == 8);
    assert!(offset_of!(PacketProgress, settled) == 12);
    assert!(offset_of!(PacketProgress, outcome) == 16);
};

// Matches SshSendProgress.PacketEvent at both packet and channel entry points.
pub(super) mod packet_event {
    pub const RESERVE: i32 = 0;
    pub const COMMIT: i32 = 1;
    pub const SUBMITTED: i32 = 2;
    pub const FAILED: i32 = 3;
    pub const SETTLE: i32 = 4;
}

impl PacketProgress {
    // Shared with SshSendProgress.Outcome and the SFTP reply decision.
    pub(super) const RESUME: i32 = 0;
    pub(super) const COMPLETE: i32 = 1;
    const UNCERTAIN: i32 = 2;
    pub(super) const FINAL_UNCERTAIN: i32 = 3;
    const INTERRUPTED: i32 = 4;

    pub(super) fn can_reserve(&self, total: i32, end: i32) -> bool {
        self.pending == 0 && self.uncertain == 0 && self.settled == 0
            && self.confirmed < end && end <= total
    }

    fn classify(&self, total: i32) -> i32 {
        if self.uncertain != 0 {
            if self.confirmed + self.uncertain == total {
                Self::FINAL_UNCERTAIN
            } else {
                Self::UNCERTAIN
            }
        } else if self.confirmed == total {
            Self::COMPLETE
        } else if self.settled != 0 && self.confirmed > 0 {
            Self::INTERRUPTED
        } else {
            Self::RESUME
        }
    }
}

// A failed SSH packet cannot be split into a known prefix and a retry.
// A failure before commitment, on the other hand, consumes no payload.
#[no_mangle]
pub extern "C" fn tc_packet_progress(
    send: &mut PacketProgress,
    total: i32,
    event: i32,
    count: i32,
) -> i32 {
    match event {
        packet_event::SETTLE if send.pending == 0 => send.settled = 1,
        _ if send.settled != 0 || send.uncertain != 0 => return -1,
        packet_event::COMMIT if count > 0
            && send.pending == 0
            && total >= send.confirmed
            && count <= total - send.confirmed =>
        {
            send.pending = count
        }
        packet_event::SUBMITTED if send.pending > 0 => send.confirmed += std::mem::take(&mut send.pending),
        packet_event::FAILED => send.uncertain = std::mem::take(&mut send.pending),
        _ => return -1,
    }
    send.outcome = send.classify(total);
    0
}

// One state per admitted paste. Framing is frozen at reservation and only
// a confirmed marker allows the next transition.
#[no_mangle]
pub unsafe extern "C" fn tc_paste_event(
    state: &mut u32, event: u32, value: i32, marker: *mut u8,
) -> i32 {
    const PLAIN: u32 = 1;
    const OPENING: u32 = 2;
    const OPEN: u32 = 3;
    const CLOSING: u32 = 4;
    const RELEASE: u32 = 5;
    const DONE: u32 = 6;
    const BROKEN: u32 = 7;
    if marker.is_null() { return -1; }
    match (*state, event) {
        (0, 1) if (0..=3).contains(&value) => {
            if value == 3 {
                *state = OPENING;
                marker.copy_from_nonoverlapping(b"\x1b[200~".as_ptr(), 6);
                6
            } else {
                *state = PLAIN;
                0
            }
        }
        (PLAIN | OPENING, 2) => ((*state == OPENING) == (value == 3)) as i32,
        (_, 2) => 0,
        (PLAIN | OPENING, 3) if value == 0 => { *state = RELEASE; 0 }
        (OPENING, 3) if value == 6 => { *state = OPEN; 1 }
        (OPENING, 3) => { *state = BROKEN; -1 }
        (OPEN, 4) => {
            *state = CLOSING;
            marker.copy_from_nonoverlapping(b"\x1b[201~".as_ptr(), 6);
            6
        }
        (PLAIN, 4) => { *state = RELEASE; 0 }
        (CLOSING, 5) if value == 6 => { *state = DONE; 1 }
        (RELEASE, 5) if value == 0 => { *state = DONE; 1 }
        (OPEN | PLAIN, 6) => {
            // No request issued, or BREAK refused a new write after a complete unit.
            const SUBMISSION_MASK: i32 = 7;
            const PARTIAL: i32 = 2;
            const BREAK_REFUSAL: i32 = 8;
            const COMPLETE_UNIT: i32 = 16;
            let safe = value & SUBMISSION_MASK == 0 || value == (PARTIAL | BREAK_REFUSAL | COMPLETE_UNIT);
            if !safe { *state = BROKEN; }
            safe as i32
        }
        _ => -1,
    }
}

// A boundary equal to the prefix allows a fresh unit. An unfinished unit
// must be completed on its own, even if Stop arrived during the write.
#[no_mangle]
pub extern "C" fn tc_write_limit(
    prefix: i32,
    total: i32,
    boundary: i32,
    stop: i32,
    uncertain: i32,
) -> i32 {
    if uncertain != 0 || boundary < prefix || boundary > total {
        prefix
    } else if stop != 0 || prefix != boundary {
        boundary
    } else {
        total
    }
}

// Run at both the transport and encoded-input seams. Each reports the
// boundaries it can prove from the actual frame or original encoded text.
#[no_mangle]
pub extern "C" fn tc_write_reusable(
    prefix: i32,
    total: i32,
    pending: i32,
    indivisible: i32,
    prefix_boundary: i32,
    all_boundaries: i32,
) -> i32 {
    (prefix >= 0
        && prefix <= total
        && pending >= 0
        && pending <= total - prefix
        && prefix_boundary != 0
        && (pending == 0 || all_boundaries != 0)
        && (indivisible == 0 || pending == 0 && (prefix == 0 || prefix == total))) as i32
}

#[repr(C)]
pub struct WriteFailure {
    status: i32,
    pending: i32,
}

// Fact: 0 outstanding operation, 1 rejected before issuance, 2 synchronous
// TCP send did not accept bytes, 3 explicit zero-byte serial completion.
#[no_mangle]
pub extern "C" fn tc_write_failed(prefix: i32, request: i32, fact: i32) -> WriteFailure {
    let pending = if fact == 0 { request } else { 0 };
    let status = if pending > 0 {
        3 // Uncertain
    } else if prefix > 0 {
        2 // Partial
    } else if fact == 3 {
        4 // ZeroByteCompletion
    } else {
        0 // NotIssued
    };
    WriteFailure { status, pending }
}

#[repr(C)]
pub struct WriteCompletion {
    confirmed: i32,
    action: i32,
}

#[no_mangle]
pub extern "C" fn tc_write_complete(
    prefix: i32,
    requested: i32,
    count: i32,
    serial: i32,
) -> WriteCompletion {
    if prefix < 0 || count < 0 || count > requested || count > i32::MAX - prefix {
        return WriteCompletion {
            confirmed: prefix,
            action: -1,
        };
    }
    let action = if serial != 0 && count != requested {
        1 // A short COM completion is a timeout, even with a nonempty prefix.
    } else if count == 0 {
        2
    } else {
        0
    };
    WriteCompletion {
        confirmed: prefix + count,
        action,
    }
}

// A caller serializes these short transitions, never file or wire I/O.
#[repr(C)]
#[derive(Default)]
pub struct Session {
    revision: i64,
    phase: u32,
    receive_ended: u32,
    remote_echo: u32,
    directional: u32,
    tail_taken: u32,
    released: u32,
    columns: i32,
    rows: i32,
    notice: u32,
}

const OPENED: u32 = 1;
const EOF: u32 = 2;
const CLOSE: u32 = 3;
const READY: u32 = 4;
const RECEIVE_ENDED: u32 = 5;
const CURRENT: u32 = 7;
const ECHO: u32 = 8;
const LOCAL_ECHO: u32 = 9;
const ADMIT: u32 = 10;
const BIND: u32 = 11;
const DRAIN: u32 = 12;
const REVERSE: u32 = 13;
const CLAIM_TAIL: u32 = 14;
const RELEASE: u32 = 15;
const NOTICE_SENT: u32 = 16;
const NOTICE_FAILED: u32 = 17;
const RETRY_NOTICE: u32 = 18;
const PENDING: u32 = 1;
const RETRY: u32 = 2;

#[no_mangle]
pub extern "C" fn tc_session_event(session: &mut Session, event: u32, value: i64) -> i64 {
    match event {
        OPENED => {
            // Each attempt owns its session from creation through release.
            // An I/O completion cannot revive a cancelled or retired attempt.
            if value != 0 {
                session.phase = 2;
            } else if session.phase == 0 {
                session.phase = 1;
            }
            return (session.phase == 1) as i64;
        }
        EOF => session.receive_ended = 1,
        CLOSE => session.phase = 2,
        READY => return (session.phase == 1 && value != 0) as i64,
        RECEIVE_ENDED => return session.receive_ended as i64,
        CURRENT => return (session.revision == value && session.notice == PENDING) as i64,
        RETRY_NOTICE => return (session.notice == RETRY) as i64,
        NOTICE_SENT | NOTICE_FAILED => {
            if session.revision == value && session.notice == PENDING {
                session.notice = if event == NOTICE_SENT { 0 } else { RETRY };
            }
        }
        ECHO => session.remote_echo = (value != 0) as u32,
        LOCAL_ECHO => return (value == 1 || value == 2 && session.remote_echo == 0) as i64,
        // Admission includes startup control traffic, before OPENED.
        ADMIT => return (session.phase != 2) as i64,
        BIND if session.phase == 0 => session.directional = (value != 0) as u32,
        DRAIN => return session.directional as i64,
        REVERSE => return (session.directional != 0 && session.phase != 2 && value != 0) as i64,
        CLAIM_TAIL => return (std::mem::replace(&mut session.tail_taken, 1) == 0) as i64,
        RELEASE => {
            if session.phase != 2 || session.receive_ended == 0 {
                return 0;
            }
            return (std::mem::replace(&mut session.released, 1) == 0) as i64;
        }
        _ => return -1,
    }
    0
}

// Commit the dimensions and notification choice together. A duplicate
// measurement must not supersede an outstanding notification for that size.
#[no_mangle]
pub extern "C" fn tc_session_geometry(
    session: &mut Session,
    columns: i32,
    rows: i32,
    naws: i32,
    revision: &mut i64,
) -> i32 {
    *revision = session.revision;
    if session.notice != RETRY && session.columns == columns && session.rows == rows {
        return 0;
    }
    session.columns = columns;
    session.rows = rows;
    session.revision = session.revision.wrapping_add(1);
    *revision = session.revision;
    let target = if session.directional != 0 { 2 } else if naws != 0 { 1 } else { 0 };
    session.notice = if target != 0 { PENDING } else { 0 };
    target
}

#[cfg(test)]
mod session_contracts {
    use super::*;

    #[test]
    fn stop_finishes_only_a_started_unit_with_known_progress() {
        // A, a three-byte unit and Z. At offset two the middle unit is open.
        assert_eq!(tc_write_limit(0, 5, 0, 1, 0), 0);
        assert_eq!(tc_write_limit(2, 5, 4, 1, 0), 4);
        assert_eq!(tc_write_limit(2, 5, 4, 1, 1), 2);
        assert_eq!(tc_write_limit(4, 5, 4, 1, 0), 4);
        assert_eq!(tc_write_limit(4, 5, 4, 0, 0), 5);
    }

    #[test]
    fn paste_failure_never_sends_a_closer_inside_a_unit() {
        for (facts, outcome) in [(0, 1), (2, 0), (2 | 8, 0), (2 | 8 | 16, 1), (3 | 8 | 16, 0)] {
            let mut frame = 0;
            let mut marker = [0; 6];
            let mut step = |op, value| unsafe {
                super::tc_paste_event(&mut frame, op, value, marker.as_mut_ptr())
            };
            assert_eq!(step(1, 3), 6);
            assert_eq!(step(3, 6), 1);
            assert_eq!(step(6, facts), outcome);
            assert_eq!(step(4, 0), if outcome == 1 { 6 } else { -1 });
        }
    }

    #[test]
    fn paste_holds_replies_until_its_one_required_closer_is_confirmed() {
        let mut frame = 0u32;
        let mut marker = [0; 6];
        let action = |state: &mut u32, op, value, bytes: &mut [u8; 6]| unsafe {
            super::tc_paste_event(state, op, value, bytes.as_mut_ptr())
        };
        assert_eq!(action(&mut frame, 1, 3, &mut marker), 6);
        assert_eq!(&marker, b"\x1b[200~");
        let mut declined = frame;
        assert_eq!(action(&mut declined, 3, 0, &mut marker), 0);
        assert_eq!(action(&mut declined, 5, 0, &mut marker), 1);
        assert_eq!(action(&mut declined, 2, 3, &mut marker), 0);
        let mut broken = frame;
        assert_eq!(action(&mut broken, 3, 2, &mut marker), -1);
        assert_eq!(action(&mut broken, 5, 0, &mut marker), -1);
        assert_eq!(action(&mut frame, 2, 1, &mut marker), 0);
        assert_eq!(action(&mut frame, 3, 6, &mut marker), 1);
        assert_eq!(action(&mut frame, 5, 0, &mut marker), -1);
        assert_eq!(action(&mut frame, 4, 0, &mut marker), 6);
        assert_eq!(&marker, b"\x1b[201~");
        assert_eq!(action(&mut frame, 4, 0, &mut marker), -1);
        assert_eq!(action(&mut frame, 5, 6, &mut marker), 1);
        assert_eq!(action(&mut frame, 5, 6, &mut marker), -1);
    }

    #[test]
    fn full_queue_retries_once_and_cancelling_a_grant_hands_off_once() {
        let mut order = Admission::default();
        let mut storage = [0; 4];
        let queue = storage.as_mut_ptr();
        unsafe {
            assert_eq!(tc_order_enter(&mut order, queue, 0, 0), 1);
            assert_eq!(tc_order_enter(&mut order, queue, 0, 0), 0);
            assert_eq!(tc_order_receive(&mut order, queue, 0), -1);
            assert_eq!(tc_order_receive(&mut order, queue, 1), 0);
            assert_eq!(tc_order_enter(&mut order, queue, 1, 1), -1);
            assert_eq!(tc_order_enter(&mut order, queue, 2, 1), 0);
            assert_eq!(tc_order_deferred_reply(&mut order, queue, 2), u64::MAX);
            assert_eq!(tc_order_deferred_reply(&mut order, queue, 4), 2);
            assert_eq!(tc_order_reply(&mut order), 4);
            assert_eq!(tc_order_release(&mut order, queue), 2);
            assert_eq!(tc_order_cancel(&mut order, queue, 2), 4);
            assert_eq!(tc_order_cancel(&mut order, queue, 2), 0);
            assert_eq!(tc_order_release(&mut order, queue), 3);
            assert_eq!(tc_order_release(&mut order, queue), 0);
        }
    }

    #[test]
    fn an_unclaimed_receive_wakes_no_writer_and_close_leaves_the_grant_in_flight() {
        let mut order = Admission::default();
        let mut storage = [0; 3];
        let queue = storage.as_mut_ptr();
        unsafe {
            assert_eq!(tc_order_enter(&mut order, queue, 3, 1), 1);
            assert_eq!(tc_order_receive(&mut order, queue, 3), 0);
            assert_eq!(tc_order_enter(&mut order, queue, 3, 1), 0);
            assert_eq!(tc_order_release(&mut order, queue), 0);
            assert_eq!(tc_order_enter(&mut order, queue, 3, 0), 0);
            assert_eq!(tc_order_received(&mut order, queue), 3);
            assert_eq!(tc_order_enter(&mut order, queue, 3, 1), 0);
            tc_order_close(&mut order);
            assert_eq!(order.current, 3); // SessionOrderGate.CurrentOrdinal
            assert_eq!(tc_order_enter(&mut order, queue, 3, 1), -2);
            assert_eq!(tc_order_release(&mut order, queue), 0);
            assert_eq!(order.current, 0);
        }
    }

    #[test]
    fn ending_a_paste_mid_receive_keeps_the_later_query_ahead_of_new_input() {
        unsafe {
            let mut order: Admission = std::mem::zeroed();
            let mut storage = [0u64; 5];
            let queue = storage.as_mut_ptr();
            assert_eq!(tc_order_enter(&mut order, queue, 5, 0), 1);
            assert_eq!(tc_order_receive(&mut order, queue, 5), 0);
            assert_eq!(tc_order_enter(&mut order, queue, 5, 1), 0);
            assert_eq!(tc_order_enter(&mut order, queue, 5, 1), 0);
            assert_eq!(tc_order_cancel(&mut order, queue, 3), 0);
            let deferred = tc_order_deferred_reply(&mut order, queue, 5);
            assert_eq!(tc_order_release(&mut order, queue), deferred);
            let later_query = tc_order_reply(&mut order);
            assert_ne!(later_query, 0);
            assert_eq!(tc_order_received(&mut order, queue), 0);
            assert_eq!(tc_order_release(&mut order, queue), later_query);
            assert_eq!(tc_order_release(&mut order, queue), 4);
        }
    }

    #[test]
    fn failed_committed_packet_is_never_returned_to_the_unsent_tail() {
        let mut send = PacketProgress::default();
        for (event, count) in [(1, 3), (2, 0), (1, 2), (3, 0), (4, 0)] {
            assert_eq!(tc_packet_progress(&mut send, 9, event, count), 0);
        }
        assert_eq!(
            (send.confirmed, send.pending, send.uncertain, send.settled),
            (3, 0, 2, 1)
        );
        assert_ne!(tc_packet_progress(&mut send, 9, 1, 2), 0);
    }

    #[test]
    fn reuse_requires_a_complete_unit_at_every_possible_cutoff() {
        // A plain prefix is safe. An interrupted key, half an IAC or any
        // possible partial scalar makes subsequent input ambiguous.
        assert_eq!(tc_write_reusable(1, 3, 1, 0, 1, 1), 1);
        assert_eq!(tc_write_reusable(1, 3, 0, 1, 1, 1), 0);
        assert_eq!(tc_write_reusable(1, 3, 0, 0, 0, 1), 0);
        assert_eq!(tc_write_reusable(0, 3, 2, 0, 1, 0), 0);
        assert_eq!(tc_write_reusable(0, 3, 0, 1, 1, 1), 1);
    }

    #[test]
    fn a_failed_write_only_marks_the_outstanding_request_uncertain() {
        // A two-byte prefix was confirmed. A cancellation at the next
        // driver call has a different outcome on either side of issuance.
        let issued = tc_write_failed(2, 3, 0);
        let refused = tc_write_failed(2, 3, 1);
        let would_block = tc_write_failed(2, 3, 2);
        assert_eq!((issued.status, issued.pending), (3, 3));
        assert_eq!((refused.status, refused.pending), (2, 0));
        assert_eq!((would_block.status, would_block.pending), (2, 0));
        assert_eq!(tc_write_failed(0, 3, 1).status, 0);
        assert_eq!(tc_write_failed(0, 3, 3).status, 4);
    }

    #[test]
    fn a_short_write_preserves_the_prefix_and_only_tcp_can_continue() {
        // The first 1024 bytes completed. The next call accepts 2 of 4.
        let serial = tc_write_complete(1024, 4, 2, 1);
        assert_eq!((serial.confirmed, serial.action), (1026, 1));
        let tcp = tc_write_complete(1024, 4, 2, 0);
        assert_eq!((tcp.confirmed, tcp.action), (1026, 0));
    }

    #[test]
    fn cancelled_attempt_cannot_affect_a_directional_replacement() {
        let mut old = Session::default();
        let mut replacement = Session::default();
        tc_session_event(&mut old, BIND, 0);
        tc_session_event(&mut old, CLOSE, 0);
        tc_session_event(&mut replacement, BIND, 1);
        assert_eq!(tc_session_event(&mut replacement, OPENED, 0), 1);
        assert_eq!(tc_session_event(&mut old, OPENED, 0), 0);
        assert_eq!(tc_session_event(&mut old, DRAIN, 0), 0);
        assert_eq!(tc_session_event(&mut old, RELEASE, 0), 0);
        tc_session_event(&mut old, EOF, 0);
        assert_eq!(tc_session_event(&mut old, RELEASE, 0), 1);
        assert_eq!(tc_session_event(&mut old, RELEASE, 0), 0);
        assert_eq!(tc_session_event(&mut old, CLAIM_TAIL, 0), 1);
        assert_eq!(tc_session_event(&mut old, CLAIM_TAIL, 0), 0);
        assert_eq!(tc_session_event(&mut replacement, RECEIVE_ENDED, 0), 0);
        assert_eq!(tc_session_event(&mut replacement, DRAIN, 0), 1);
        tc_session_event(&mut replacement, EOF, 0);
        assert_eq!(tc_session_event(&mut replacement, REVERSE, 1), 1);
        assert_eq!(tc_session_event(&mut replacement, REVERSE, 0), 0);
        tc_session_event(&mut replacement, CLOSE, 0);
        assert_eq!(tc_session_event(&mut replacement, REVERSE, 1), 0);
        assert_eq!(tc_session_event(&mut replacement, RELEASE, 0), 1);
    }

    #[test]
    fn ssh_input_survives_directional_eof_but_not_close_or_a_late_open() {
        let mut session = Session::default();
        assert_eq!(tc_session_event(&mut session, READY, 1), 0);
        tc_session_event(&mut session, OPENED, 0);
        tc_session_event(&mut session, EOF, 0);
        assert_eq!(tc_session_event(&mut session, RECEIVE_ENDED, 0), 1);
        assert_eq!(tc_session_event(&mut session, READY, 1), 1);
        tc_session_event(&mut session, CLOSE, 0);
        tc_session_event(&mut session, OPENED, 0);
        assert_eq!(tc_session_event(&mut session, READY, 1), 0);
    }
}
