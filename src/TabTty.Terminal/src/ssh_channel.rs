//! Independent peer credit and outstanding reservations for one SSH channel.

use crate::ssh_writer::Writer;
use std::sync::atomic::{AtomicU64, Ordering};

// SSH channel message bytes, independent of ABI commands and routing results.
pub(super) mod wire {
    pub const OPEN: u8 = 90;
    pub const OPEN_CONFIRMATION: u8 = 91;
    pub const OPEN_FAILURE: u8 = 92;
    pub const WINDOW_ADJUST: u8 = 93;
    pub const DATA: u8 = 94;
    pub const EXTENDED_DATA: u8 = 95;
    pub const EOF: u8 = 96;
    pub const CLOSE: u8 = 97;
    pub const REQUEST: u8 = 98;
    pub const SUCCESS: u8 = 99;
    pub const FAILURE: u8 = 100;
}

const PTY_SENT: u32 = 3;
const SUBSYSTEM_SENT: u32 = 4;
const PTY_ACCEPTED: u32 = 6;
const SHELL_GRANTED: u32 = 7;
const SHELL_SENT: u32 = 8;
const SHELL_ACCEPTED: u32 = 9;
const SHELL_READY: u32 = 10;
const STARTUP_REFUSED: u32 = 11;
const STARTUP_STOPPED: u32 = 12;
const SHELL_ACCEPTED_EOF: u32 = 13;
const FLUSH_PENDING: u32 = 14;
const DRAINING: u32 = 15;
const DRAINED: u32 = 16;

// Each terminal channel binds to one attempt before its OPEN. SFTP uses
// the subsystem path without any terminal delivery fence.
#[repr(C)]
#[derive(Default)]
pub struct Startup {
    phase: u32,
    peer: u32,
    generation: u64,
    fence: u64,
}

#[no_mangle]
pub extern "C" fn tc_ssh_shell_begin(state: &mut Startup) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if state.phase != 0 || state.generation != 0 { return 0; }
    state.generation = NEXT.fetch_add(1, Ordering::Relaxed);
    state.generation
}

#[no_mangle]
pub extern "C" fn tc_ssh_shell_limit(state: &Startup, delivered: u64, available: u32) -> u32 {
    state.fence.saturating_sub(delivered).min(available as u64) as u32
}

// The reply freezes the admitted prefix. Progress counts only completed
// consumer callbacks, including recording admission, never a ring read.
#[no_mangle]
pub extern "C" fn tc_ssh_shell_event(
    state: &mut Startup, generation: u64, event: u32, position: u64, lifetime: u32,
) -> i32 {
    if generation == 0 || generation != state.generation { return -1; }
    match (state.phase, event) {
        (PTY_SENT | SHELL_SENT, 1) if position >= state.fence => {
            state.fence = position;
            state.phase = if state.phase == PTY_SENT {
                PTY_ACCEPTED
            } else if lifetime & RECEIVE_EOF != 0 {
                SHELL_ACCEPTED_EOF
            } else {
                SHELL_ACCEPTED
            };
            0
        }
        (PTY_SENT | SHELL_SENT, 2) if position >= state.fence => {
            state.phase = STARTUP_REFUSED;
            state.fence = position;
            3
        }
        (STARTUP_REFUSED, 3) => 3,
        // EOF alone ends only receive. CLOSE or local stop retires the
        // attempt even if the last consumer callback has just completed.
        (PTY_ACCEPTED | SHELL_ACCEPTED | SHELL_ACCEPTED_EOF, 3) | (FLUSH_PENDING, 5)
            if lifetime & (REQUEST_CLOSE | PEER_CLOSED) != 0 => {
            state.phase = STARTUP_STOPPED;
            5
        }
        (STARTUP_STOPPED, 3) => 5,
        // Only once the packet pump is joined is the final safe prefix known.
        (phase, 4) if phase < DRAINING && position >= state.fence => {
            state.phase = DRAINING;
            state.fence = position;
            0
        }
        (PTY_ACCEPTED | SHELL_ACCEPTED | SHELL_ACCEPTED_EOF | DRAINING, 3) if position < state.fence => 0,
        (DRAINING, 3) if position == state.fence => {
            state.phase = DRAINED;
            4
        }
        (PTY_ACCEPTED, 3) if position == state.fence => {
            state.phase = SHELL_GRANTED;
            1
        }
        // EOF is a distinct, ordered consumer event. A split final character
        // must reach the terminal and recordings before enabling reverse input.
        (SHELL_ACCEPTED_EOF, 3) if position == state.fence => {
            state.phase = FLUSH_PENDING;
            6
        }
        (SHELL_ACCEPTED, 3) | (FLUSH_PENDING, 5) if position == state.fence => {
            state.phase = SHELL_READY;
            2
        }
        _ => -1,
    }
}

impl Writer<'_> {
    fn channel_header(&mut self, kind: u8, peer: u32) -> Result<(), i32> {
        self.bytes(&[kind])?;
        self.number(peer)
    }

    fn request(&mut self, peer: u32, name: &[u8], want_reply: bool) -> Result<(), i32> {
        self.channel_header(wire::REQUEST, peer)?;
        self.string(name)?;
        self.bytes(&[want_reply as u8])
    }

    fn dimensions(&mut self, columns: u32, rows: u32) -> Result<(), i32> {
        for n in [columns, rows, 0, 0] {
            self.number(n)?;
        }
        Ok(())
    }
}

impl Startup {
    fn advance(
        &mut self,
        packet: &mut Writer<'_>,
        event: u32,
        channel: u32,
        window: u32,
        max_packet: u32,
        term: &[u8],
        columns: u32,
        rows: u32,
        utf8: bool,
    ) -> Result<usize, i32> {
        match (self.phase, event) {
            (0, 0 | 1) if (event == 0) == (self.generation != 0) => {
                packet.bytes(&[wire::OPEN])?;
                packet.string(b"session")?;
                for n in [channel, window, max_packet] {
                    packet.number(n)?;
                }
                self.phase = if event == 0 { 1 } else { 2 };
            }
            (1 | 2, 2) => {
                if self.phase == 1 {
                    packet.request(channel, b"pty-req", true)?;
                    packet.string(term)?;
                    packet.dimensions(columns, rows)?;
                    packet.string(if utf8 { &[42, 0, 0, 0, 1, 0] } else { &[0] })?;
                    self.phase = PTY_SENT;
                } else {
                    packet.request(channel, b"subsystem", true)?;
                    packet.string(b"sftp")?;
                    self.phase = SUBSYSTEM_SENT;
                }
                self.peer = channel;
            }
            (SHELL_GRANTED, 3) => {
                packet.request(self.peer, b"shell", true)?;
                self.phase = SHELL_SENT;
            }
            _ => return Err(-1),
        }
        Ok(packet.len())
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_channel_startup(
    state: &mut Startup,
    event: u32,
    channel: u32,
    window: u32,
    max_packet: u32,
    term: *const u8,
    term_len: u32,
    columns: u32,
    rows: u32,
    utf8: u32,
    output: *mut u8,
    capacity: u32,
) -> i32 {
    // The largest packet is a PTY request with a 64-byte name and IUTF8 (111 bytes).
    const STARTUP_CAPACITY: usize = 128;
    if term_len > 64 || output.is_null() || (capacity as usize) < STARTUP_CAPACITY {
        return -1;
    }
    let term = if term_len == 0 {
        &[]
    } else {
        if term.is_null() || (term.addr() < output.addr().saturating_add(capacity as usize)
            && output.addr() < term.addr().saturating_add(term_len as usize))
        {
            return -1;
        }
        std::slice::from_raw_parts(term, term_len as usize)
    };
    let output = std::slice::from_raw_parts_mut(output, STARTUP_CAPACITY);
    match state.advance(
        &mut Writer::new(Some(output)),
        event,
        channel,
        window,
        max_packet,
        term,
        columns,
        rows,
        utf8 != 0,
    ) {
        Ok(size) => size as i32,
        Err(status) => status,
    }
}
#[repr(C)]
#[derive(Default)]
pub struct Window {
    capacity: u32,
    maximum_packet: u32,
    peer_receive: u32,
    consumed: u32,
    pending: u32,
    remaining_send: u32,
    reserved_send: u32,
    peer_maximum: u32,
    generation: u64,
    grant_issued: u32,
}

impl Window {
    fn reserve(&mut self, requested: u32) -> i32 {
        let credit = self.remaining_send - self.reserved_send;
        let count = requested.min(self.maximum_packet).min(self.peer_maximum).min(credit);
        self.reserved_send += count;
        count as i32
    }

    fn settle(&mut self, count: u32, issued: bool) {
        self.reserved_send -= count;
        if issued {
            self.remaining_send -= count;
        }
    }

    fn next_grant(&mut self) -> i32 {
        if self.pending != 0
            || self.grant_issued != 0
            || self.consumed == 0
            || (self.consumed < self.capacity / 2 && self.peer_receive > self.maximum_packet)
        {
            return 0;
        }
        self.pending = std::mem::take(&mut self.consumed);
        self.pending as i32
    }
}

#[no_mangle]
pub extern "C" fn tc_ssh_channel_window(
    s: &mut Window,
    operation: u32,
    amount: u32,
    packet: u32,
) -> i32 {
    match operation {
        0 if packet != 0 && s.generation == 0 => {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            s.generation = NEXT.fetch_add(1, Ordering::Relaxed);
            s.remaining_send = amount;
            s.peer_maximum = packet;
        }
        4 if amount <= u32::MAX - s.remaining_send => s.remaining_send += amount,
        5 if amount <= s.maximum_packet && amount <= s.peer_receive => s.peer_receive -= amount,
        6 => {
            let accounted = u64::from(s.peer_receive) + u64::from(s.consumed) + u64::from(s.pending);
            if accounted + u64::from(amount) > u64::from(s.capacity) {
                return -1;
            }
            s.consumed += amount;
            return s.next_grant();
        }
        7 if s.grant_issued == 0 && amount != 0 && amount == s.pending
            && amount <= s.capacity - s.peer_receive => {
            // Issuance makes the credit spendable. Only the write completion is pending.
            s.peer_receive += std::mem::take(&mut s.pending);
            s.grant_issued = 1;
        }
        8 if s.grant_issued != 0 => {
            s.grant_issued = 0;
            return s.next_grant();
        }
        _ => return -1,
    }
    0
}

use super::session_order::{packet_event, tc_packet_progress, PacketProgress};

#[repr(C)]
#[derive(Default)]
pub struct ChannelSend {
    progress: PacketProgress,
    generation: u64,
    reserved: i32,
    final_packet: i32,
}

const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<ChannelSend>() == 40);
    assert!(offset_of!(ChannelSend, progress) == 0);
    assert!(offset_of!(ChannelSend, generation) == 24);
    assert!(offset_of!(ChannelSend, reserved) == 32);
    assert!(offset_of!(ChannelSend, final_packet) == 36);
};

// Matches SshChannelWindow.SendFlags.
const SEND_REKEY: u32 = 1;
const SEND_CLOSED: u32 = 2;

// Reserve up to an absolute payload boundary. Only a packet admitted by
// the writer consumes credit. Abandoning an unissued packet releases it.
#[no_mangle]
pub extern "C" fn tc_ssh_channel_send(
    window: &mut Window,
    send: &mut ChannelSend,
    total: i32,
    event: i32,
    value: i32,
    flags: u32,
) -> i32 {
    // Channel numbers can be reused. A send remains bound to the exact
    // window that made its first reservation, even after yielding.
    if window.generation == 0 || (send.generation != 0 && send.generation != window.generation) {
        return -1;
    }
    if send.reserved as u32 > window.reserved_send {
        return -1;
    }
    let progress = &mut send.progress;
    let closed = matches!(event, packet_event::RESERVE | packet_event::COMMIT) && flags & SEND_CLOSED != 0;
    if event == packet_event::RESERVE && !closed {
        if send.reserved != 0 || !progress.can_reserve(total, value) {
            return -1;
        }
        if flags & SEND_REKEY != 0 { return -2; }
        let remaining = (value - progress.confirmed) as u32;
        send.generation = window.generation;
        send.reserved = window.reserve(remaining);
        send.final_packet = (send.reserved > 0 && send.reserved == total - progress.confirmed) as i32;
        return send.reserved;
    }
    if !closed {
        if event == packet_event::COMMIT && (send.reserved == 0 || value != send.reserved) {
            return -1;
        }
        if tc_packet_progress(progress, total, event, value) != 0 {
            return -1;
        }
    }
    // Once the packet is issued, a later failure cannot return the credit.
    if send.reserved != 0 {
        let count = std::mem::take(&mut send.reserved);
        send.final_packet = 0;
        window.settle(count as u32, event == packet_event::COMMIT && !closed);
    }
    if closed { -3 } else { 0 }
}

#[cfg(test)]
mod window_op {
    // SshChannelWindow.Operation values expected at the ABI boundary.
    pub const OPEN: u32 = 0;
    pub const UNSUPPORTED_SETTLEMENTS: [u32; 2] = [2, 3];
    pub const ADD_SEND: u32 = 4;
    pub const RECEIVE: u32 = 5;
    pub const CONSUME: u32 = 6;
    pub const COMMIT_GRANT: u32 = 7;
    pub const COMPLETE_GRANT: u32 = 8;
}

#[cfg(test)]
mod send_tests {
    use super::*;

    // Keep the managed packet events and send flags independent of the implementation.
    mod packet {
        pub const RESERVE: i32 = 0;
        pub const COMMIT: i32 = 1;
        pub const SUBMITTED: i32 = 2;
        pub const FAILED: i32 = 3;
        pub const SETTLE: i32 = 4;
    }
    const REKEY: u32 = 1;
    const CLOSED: u32 = 2;

    #[test]
    fn only_the_last_sftp_fragment_can_arm_a_reply() {
        let mut window = open(5);
        let mut send = ChannelSend::default();
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 5, packet::RESERVE, 5, 0), 3);
        assert_eq!(send.final_packet, 0);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 5, packet::COMMIT, 3, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 5, packet::SUBMITTED, 0, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 5, packet::RESERVE, 5, 0), 2);
        assert_eq!(send.final_packet, 1);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 5, packet::FAILED, 0, 0), 0);
        assert_eq!(send.final_packet, 0);
    }

    fn open(credit: u32) -> Window {
        let mut window = Window {
            capacity: 8,
            maximum_packet: 4,
            peer_receive: 8,
            ..Window::default()
        };
        assert_eq!(tc_ssh_channel_window(&mut window, window_op::OPEN, credit, 3), 0);
        window
    }

    #[test]
    fn a_partial_send_can_resume_until_settled_or_complete() {
        for (total, outcome) in [(3, 1), (5, 4)] {
            let mut window = open(5);
            let mut send = ChannelSend::default();
            assert_eq!(tc_ssh_channel_send(&mut window, &mut send, total, packet::RESERVE, total, 0), 3);
            assert_eq!(tc_ssh_channel_send(&mut window, &mut send, total, packet::COMMIT, 3, 0), 0);
            assert_eq!(tc_ssh_channel_send(&mut window, &mut send, total, packet::SUBMITTED, 0, 0), 0);
            if total > 3 {
                assert_eq!(send.progress.outcome, 0);
                assert_eq!(tc_ssh_channel_send(&mut window, &mut send, total, packet::RESERVE, total, 0), 2);
            }
            assert_eq!(tc_ssh_channel_send(&mut window, &mut send, total, packet::SETTLE, 0, 0), 0);
            assert_eq!(send.progress.outcome, outcome);
            assert_eq!(window.reserved_send, 0);
            assert_eq!(window.remaining_send, 2);
        }
    }

    #[test]
    fn a_failed_issued_packet_keeps_its_credit_and_stops_at_the_confirmed_prefix() {
        for (total, outcome) in [(5, 3), (6, 2)] {
            let mut window = open(5);
            let mut send = ChannelSend::default();
            let mut step = |event, value| tc_ssh_channel_send(&mut window, &mut send, total, event, value, 0);
            assert_eq!(step(packet::RESERVE, total), 3);
            assert_eq!(step(packet::COMMIT, 3), 0);
            assert_eq!(step(packet::SUBMITTED, 0), 0);
            assert_eq!(step(packet::RESERVE, total), 2);
            assert_eq!(step(packet::COMMIT, 2), 0);
            assert_eq!(step(packet::FAILED, 0), 0);
            assert_eq!(step(packet::RESERVE, total), -1);
            assert_eq!(step(packet::SETTLE, 0), 0);
            assert_eq!(send.progress.confirmed, 3);
            assert_eq!(send.progress.outcome, outcome);
            let mut next = ChannelSend::default();
            assert_eq!(tc_ssh_channel_send(&mut window, &mut next, 1, packet::RESERVE, 1, 0), 0);
        }
    }

    #[test]
    fn only_the_reserving_send_can_spend_or_release_its_credit() {
        let mut window = open(3);
        let mut first = ChannelSend::default();
        let mut next = ChannelSend::default();
        assert_eq!(tc_ssh_channel_send(&mut window, &mut first, 3, packet::RESERVE, 3, 0), 3);
        // The window interface cannot settle a reservation without its owner.
        for operation in window_op::UNSUPPORTED_SETTLEMENTS {
            assert_eq!(tc_ssh_channel_window(&mut window, operation, 3, 0), -1);
        }
        assert_eq!(tc_ssh_channel_send(&mut window, &mut first, 3, packet::COMMIT, 3, CLOSED), -3);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut next, 3, packet::RESERVE, 3, 0), 3);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut first, 3, packet::FAILED, 0, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut first, 3, packet::SETTLE, 0, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut next, 3, packet::COMMIT, 3, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut next, 3, packet::FAILED, 0, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut next, 3, packet::SETTLE, 0, 0), 0);
        let mut later = ChannelSend::default();
        assert_eq!(tc_ssh_channel_send(&mut window, &mut later, 3, packet::RESERVE, 3, 0), 0);
    }

    #[test]
    fn rekey_waits_without_holding_credit_and_close_wins_before_commit() {
        let mut window = open(3);
        let mut send = ChannelSend::default();
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 4, packet::RESERVE, 4, REKEY), -2);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 4, packet::RESERVE, 4, 0), 3);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 4, packet::COMMIT, 3, CLOSED), -3);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 4, packet::RESERVE, 4, REKEY | CLOSED), -3);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 4, packet::SETTLE, 0, 0), 0);
        let mut next = ChannelSend::default();
        assert_eq!(tc_ssh_channel_send(&mut window, &mut next, 4, packet::RESERVE, 4, 0), 3);
    }

    #[test]
    fn consumption_cannot_grant_the_same_received_bytes_twice() {
        let mut window = open(3);
        let mut apply = |event, bytes| tc_ssh_channel_window(&mut window, event, bytes, 0);
        assert_eq!(apply(window_op::RECEIVE, 4), 0);
        assert_eq!(apply(window_op::CONSUME, 4), 4);
        assert_eq!(apply(window_op::CONSUME, 1), -1);
        assert_eq!(apply(window_op::COMMIT_GRANT, 4), 0);
        assert_eq!(apply(window_op::CONSUME, 1), -1);
        assert_eq!(apply(window_op::RECEIVE, 4), 0);
        assert_eq!(apply(window_op::CONSUME, 4), 0);
        assert_eq!(apply(window_op::COMPLETE_GRANT, 0), 4);
    }

    #[test]
    fn window_adjust_is_committed_once_and_only_completed_after_issuance() {
        let mut window = open(3);
        let mut apply = |event, bytes| tc_ssh_channel_window(&mut window, event, bytes, 0);
        assert_eq!(apply(window_op::RECEIVE, 4), 0);
        assert_eq!(apply(window_op::RECEIVE, 4), 0);
        assert_eq!(apply(window_op::CONSUME, 4), 4);
        assert_eq!(apply(window_op::RECEIVE, 1), -1); // Queued credit is still unavailable.
        assert_eq!(apply(window_op::COMMIT_GRANT, 3), -1);
        assert_eq!(apply(window_op::COMPLETE_GRANT, 0), -1);
        assert_eq!(apply(window_op::COMMIT_GRANT, 4), 0);
        assert_eq!(apply(window_op::COMMIT_GRANT, 4), -1);
        assert_eq!(apply(window_op::CONSUME, 4), 0); // The other half consumed during issuance.
        assert_eq!(apply(window_op::CONSUME, 1), -1);
        assert_eq!(apply(window_op::RECEIVE, 4), 0);
        assert_eq!(apply(window_op::RECEIVE, 1), -1);
        assert_eq!(apply(window_op::COMPLETE_GRANT, 0), 4);
        assert_eq!(apply(window_op::COMPLETE_GRANT, 0), -1);
        assert_eq!(apply(window_op::COMMIT_GRANT, 4), 0);
        assert_eq!(apply(window_op::COMPLETE_GRANT, 0), 0);
        assert_eq!(apply(window_op::COMPLETE_GRANT, 0), -1);
    }

    #[test]
    fn an_old_channel_cannot_spend_or_return_a_reopened_channel_reservation() {
        let mut old = open(3);
        let mut current = open(3);
        let mut a = ChannelSend::default();
        let mut b = ChannelSend::default();
        assert_eq!(tc_ssh_channel_send(&mut old, &mut a, 6, packet::RESERVE, 6, 0), 3);
        assert_eq!(tc_ssh_channel_send(&mut current, &mut b, 6, packet::RESERVE, 6, 0), 3);
        assert_eq!(tc_ssh_channel_send(&mut current, &mut a, 6, packet::FAILED, 0, 0), -1);
        assert_eq!(tc_ssh_channel_send(&mut current, &mut a, 6, packet::COMMIT, 3, 0), -1);
        assert_eq!(tc_ssh_channel_send(&mut old, &mut a, 6, packet::FAILED, 0, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut current, &mut a, 6, packet::RESERVE, 6, 0), -1);
        assert_eq!(tc_ssh_channel_send(&mut current, &mut b, 6, packet::COMMIT, 3, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut current, &mut b, 6, packet::COMMIT, 3, 0), -1);
        assert_eq!(tc_ssh_channel_send(&mut current, &mut b, 6, packet::SUBMITTED, 0, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut current, &mut b, 6, packet::RESERVE, 6, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut old, &mut a, 6, packet::RESERVE, 6, 0), 3);
    }

    #[test]
    fn cancelled_reservations_return_credit_and_confirmed_bytes_are_not_replayed() {
        let mut window = open(4);
        let mut send = ChannelSend::default();
        let mut step = |event, value| tc_ssh_channel_send(&mut window, &mut send, 6, event, value, 0);
        assert_eq!(step(packet::RESERVE, 6), 3);
        assert_eq!(step(packet::FAILED, 0), 0);
        assert_eq!(step(packet::RESERVE, 6), 3);
        assert_eq!(step(packet::COMMIT, 3), 0);
        assert_eq!(step(packet::SUBMITTED, 0), 0);
        assert_eq!(step(packet::RESERVE, 6), 1);
        assert_eq!(step(packet::COMMIT, 1), 0);
        assert_eq!(step(packet::SUBMITTED, 0), 0);
        assert_eq!(step(packet::RESERVE, 6), 0);
        assert_eq!(send.progress.confirmed, 4);
        assert_eq!(tc_ssh_channel_window(&mut window, window_op::ADD_SEND, 5, 0), 0);
        assert_eq!(tc_ssh_channel_send(&mut window, &mut send, 6, packet::RESERVE, 6, 0), 2);
    }
}

// One channel can receive EOF without closing the reverse stream. Closing,
// emitting CLOSE, and releasing resources each have a separate one-shot grant.
const RECEIVE_EOF: u32 = 1;
const REQUEST_CLOSE: u32 = 2;
const SEND_CLOSE: u32 = 4;
const RELEASE: u32 = 8;
const PEER_CLOSED: u32 = 16;

#[no_mangle]
pub extern "C" fn tc_ssh_channel_lifetime(state: &mut u32, event: u32) -> i32 {
    if !matches!(event, RECEIVE_EOF | REQUEST_CLOSE | SEND_CLOSE | RELEASE | PEER_CLOSED) {
        return -1;
    }
    let first = *state & event == 0;
    *state |= event;
    if event == PEER_CLOSED {
        *state |= RECEIVE_EOF;
    }
    first as i32
}

// An exit request is metadata at a position in the terminal stream. It
// neither consumes receive credit nor ends either direction of the channel.
#[repr(C)]
pub struct ExitFacts {
    status_at: u64,
    signal_at: u64,
    status: u32,
    has_status: u32,
    signal_len: u32,
    signal: [u8; 64],
}

impl Default for ExitFacts {
    fn default() -> Self {
        Self {
            status_at: 0, signal_at: 0, status: 0, has_status: 0, signal_len: 0, signal: [0; 64],
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_exit_record(
    facts: &mut ExitFacts, frame: &ChannelFrame, packet: *const u8, size: usize, admitted: u64,
) -> i32 {
    if frame.kind != u32::from(wire::REQUEST) || frame.recipient != 0 { return 0; }
    if frame.exit == EXIT_STATUS && facts.has_status == 0 {
        facts.status = frame.value;
        facts.status_at = admitted;
        facts.has_status = 1;
        return 1;
    }
    if frame.exit != EXIT_SIGNAL || facts.signal_len != 0 || packet.is_null()
        || !(1..=64).contains(&frame.length) || size > 262144
    {
        return 0;
    }
    let offset = frame.offset as usize;
    let n = frame.length as usize;
    if offset > size || n > size - offset { return 0; }
    let name = std::slice::from_raw_parts(packet.add(offset), n);
    if !name.iter().all(u8::is_ascii_graphic) { return 0; }
    facts.signal[..n].copy_from_slice(name);
    facts.signal_len = frame.length;
    facts.signal_at = admitted;
    1
}

#[no_mangle]
pub extern "C" fn tc_ssh_exit_read(
    facts: &ExitFacts, delivered: u64, status: &mut i64, signal: &mut [u8; 64],
) -> u32 {
    *status = if facts.has_status != 0 && delivered >= facts.status_at {
        facts.status as i64
    } else {
        -1
    };
    if delivered < facts.signal_at || facts.signal_len > 64 { return 0; }
    let n = facts.signal_len as usize;
    signal[..n].copy_from_slice(&facts.signal[..n]);
    facts.signal_len
}

const CONFIRM: i32 = 1;
const REFUSE: i32 = 2;
const CREDIT: i32 = 3;
const PAYLOAD: i32 = 4;
const DISCARD: i32 = 5;
const EOF: i32 = 6;
const CLOSE: i32 = 7;
const REQUEST: i32 = 8;
const SUCCESS: i32 = 9;
const FAILURE: i32 = 10;
const STDERR: i32 = 11;
pub(super) const IGNORE: i32 = 12;
const CONFIRM_AND_CLOSE: i32 = 13;

// The channel table shares these u32 values with SshSessionWire.OpenState.
const OPEN_NOT_REQUESTED: u32 = 0;
const OPEN_PENDING: u32 = 1;
const OPEN_CONFIRMED: u32 = 2;
const OPEN_REFUSED: u32 = 3;

#[derive(Default)]
#[repr(C)]
pub(super) struct Identity {
    pub phase: u32,
    pub peer: u32,
}

pub(super) enum Recipient {
    Terminal,
    Transfer { terminal_peer: u32 },
}

pub(super) struct ResolvedChannel<'a> {
    pub recipient: Recipient,
    pub identity: &'a mut Identity,
    pub pending: &'a mut u32,
}

impl ResolvedChannel<'_> {
    pub(super) fn request_open(self) -> bool {
        if self.identity.phase != OPEN_NOT_REQUESTED {
            return false;
        }
        self.identity.phase = OPEN_PENDING;
        true
    }

    pub(super) fn release_transfer(self) -> bool {
        if !matches!(self.recipient, Recipient::Transfer { .. }) {
            return false;
        }
        *self.identity = Identity::default();
        *self.pending = 0;
        true
    }

    pub(super) fn commit_request(self) -> bool {
        if self.identity.phase != OPEN_CONFIRMED || *self.pending != 0 {
            return false;
        }
        *self.pending = 1;
        true
    }

    pub(super) fn dispatch(self, kind: u32, value: u32, lifetime: u32) -> i32 {
        // The reply to a peer CLOSE may still be queued during key exchange.
        if lifetime & PEER_CLOSED != 0 { return IGNORE; }
        let Ok(kind) = u8::try_from(kind) else { return -1; };
        if lifetime & RECEIVE_EOF != 0 && matches!(kind, wire::DATA | wire::EXTENDED_DATA) { return -1; }
        match (self.identity.phase, kind) {
            (OPEN_PENDING, wire::OPEN_CONFIRMATION) => {
                if matches!(self.recipient, Recipient::Transfer { terminal_peer } if value == terminal_peer) {
                    return -1;
                }
                *self.identity = Identity { phase: OPEN_CONFIRMED, peer: value };
                // A cancelled transfer still needs CLOSE addressed to this peer.
                if matches!(self.recipient, Recipient::Transfer { .. }) && lifetime & REQUEST_CLOSE != 0 {
                    CONFIRM_AND_CLOSE
                } else {
                    CONFIRM
                }
            }
            (OPEN_PENDING, wire::OPEN_FAILURE) => {
                self.identity.phase = OPEN_REFUSED;
                REFUSE
            }
            (OPEN_CONFIRMED, wire::WINDOW_ADJUST) => CREDIT,
            (OPEN_CONFIRMED, wire::DATA) => PAYLOAD,
            (OPEN_CONFIRMED, wire::EXTENDED_DATA) => match self.recipient {
                Recipient::Terminal if value == 1 => STDERR,
                _ => DISCARD,
            },
            (OPEN_CONFIRMED, wire::EOF) => EOF,
            (OPEN_CONFIRMED, wire::CLOSE) => CLOSE,
            (OPEN_CONFIRMED, wire::REQUEST) => REQUEST,
            (OPEN_CONFIRMED, wire::SUCCESS | wire::FAILURE) if *self.pending != 0 => {
                *self.pending = 0;
                if kind == wire::SUCCESS { SUCCESS } else { FAILURE }
            }
            _ => -1,
        }
    }
}

// The ABI describes intent. Only this module maps it to SSH wire numbers.
const DATA: u32 = 1;
const ADJUST: u32 = 2;
const END: u32 = 3;
const ACCEPT: u32 = 4;
const REJECT: u32 = 5;
const KEEPALIVE: u32 = 6;

fn write_message(command: u32, peer: u32, grant: u32, data: &[u8], buffer: &mut [u8]) -> Result<usize, i32> {
    let capacity = buffer.len();
    if capacity < 32 { return Err(-1); }
    let mut packet = Writer::new(Some(buffer));
    match (command, data, grant) {
        (DATA, [_, ..], 0) if data.len() <= capacity - 9 => {
            packet.channel_header(wire::DATA, peer)?;
            packet.string(data)?;
        }
        (ADJUST, [], 1..) => {
            packet.channel_header(wire::WINDOW_ADJUST, peer)?;
            packet.number(grant)?;
        }
        (END, [], 0) => packet.channel_header(wire::CLOSE, peer)?,
        (ACCEPT, [], 0) => packet.channel_header(wire::SUCCESS, peer)?,
        (REJECT, [], 0) => packet.channel_header(wire::FAILURE, peer)?,
        (KEEPALIVE, [], 0) => {
            packet.bytes(&[80])?;
            packet.string(b"keepalive@openssh.com")?;
            packet.bytes(&[1])?;
        }
        _ => return Err(-1),
    }
    Ok(packet.len())
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_channel_message(
    command: u32,
    peer: u32,
    grant: u32,
    input: *const u8,
    length: usize,
    output: *mut u8,
    capacity: usize,
) -> i32 {
    if output.is_null()
        || capacity > i32::MAX as usize
        || length > capacity
        || (length > 0 && input.is_null())
    {
        return -1;
    }
    let data = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(input, length)
    };
    let buffer = std::slice::from_raw_parts_mut(output, capacity);
    match write_message(command, peer, grant, data, buffer) {
        Ok(size) => size as i32,
        Err(status) => status,
    }
}

// RFC 4254 section 6.7. A notification never takes a want-reply slot.
#[no_mangle]
pub extern "C" fn tc_ssh_resize(peer: u32, columns: u32, rows: u32, packet: &mut [u8; 39]) -> i32 {
    if columns == 0 || rows == 0 { return 0; }
    let mut packet = Writer::new(Some(packet));
    let written = packet.request(peer, b"window-change", false)
        .and_then(|_| packet.dimensions(columns, rows));
    i32::from(written.is_ok())
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use crate::ssh_mux::{
        channel_msg as msg, route_result as outcome, tc_ssh_channels, tc_ssh_mux_route,
        tc_ssh_reserve_transfer, Channels, COMMIT, OPEN,
    };

    fn live_channels() -> Channels {
        let mut s = Channels::default();
        assert_eq!(tc_ssh_channels(&mut s, OPEN, 0), 1);
        assert_eq!(tc_ssh_mux_route(&mut s, msg::OPEN_CONFIRMATION, 0, 7, 0), outcome::CONFIRM);
        assert_eq!(tc_ssh_reserve_transfer(&mut s, 0, 0), 1);
        assert_eq!(tc_ssh_channels(&mut s, OPEN, 1), 1);
        assert_eq!(tc_ssh_mux_route(&mut s, msg::OPEN_CONFIRMATION, 1, 3, 0), outcome::CONFIRM);
        s
    }

    #[test]
    fn receive_rejects_oversize_without_consuming_credit() {
        let mut window = Window {
            capacity: 65536, maximum_packet: 32768, peer_receive: 65536,
            ..Window::default()
        };
        assert_eq!(tc_ssh_channel_window(&mut window, window_op::RECEIVE, 32769, 0), -1);
        assert_eq!(window.peer_receive, 65536);
        assert_eq!(tc_ssh_channel_window(&mut window, window_op::RECEIVE, 32768, 0), 0);
        assert_eq!(window.peer_receive, 32768);
    }

    #[test]
    fn resize_targets_peer_without_requesting_a_reply() {
        let mut packet = [0xff; 39];
        assert_eq!(tc_ssh_resize(0x12345678, 132, 50, &mut packet), 1);
        assert_eq!(&packet[..10], &[98,0x12,0x34,0x56,0x78,0,0,0,13,b'w']);
        assert_eq!(&packet[9..23], b"window-change\0");
        assert_eq!(&packet[23..], &[0,0,0,132,0,0,0,50,0,0,0,0,0,0,0,0]);
    }

    #[test]
    fn closing_is_idempotent_and_eof_is_directional() {
        let mut state = 0;
        assert_eq!(tc_ssh_channel_lifetime(&mut state, RECEIVE_EOF), 1);
        assert_eq!(state, RECEIVE_EOF);
        assert_eq!(tc_ssh_channel_lifetime(&mut state, REQUEST_CLOSE), 1);
        assert_eq!(tc_ssh_channel_lifetime(&mut state, SEND_CLOSE), 1);
        assert_eq!(tc_ssh_channel_lifetime(&mut state, SEND_CLOSE), 0);
        assert_eq!(tc_ssh_channel_lifetime(&mut state, RELEASE), 1);
        assert_eq!(tc_ssh_channel_lifetime(&mut state, RELEASE), 0);
    }

    #[test]
    fn eof_rejects_payload_but_allows_control_on_both_channels() {
        for local in [0, 1] {
            let mut s = live_channels();
            let mut route = |kind| tc_ssh_mux_route(&mut s, kind, local, 1, RECEIVE_EOF);
            assert_eq!(route(msg::DATA), outcome::INVALID);
            assert_eq!(route(msg::EXTENDED_DATA), outcome::INVALID);
            assert_eq!(route(msg::WINDOW_ADJUST), outcome::CREDIT);
            assert_eq!(route(msg::CLOSE), outcome::CLOSE);
        }
    }

    #[test]
    fn peer_close_seals_both_channels_even_without_eof() {
        for local in [0, 1] {
            let mut s = live_channels();
            let mut state = REQUEST_CLOSE;
            assert_eq!(tc_ssh_mux_route(&mut s, msg::DATA, local, 1, state), outcome::PAYLOAD);
            assert_eq!(tc_ssh_channel_lifetime(&mut state, PEER_CLOSED), 1);
            assert_ne!(state & RECEIVE_EOF, 0);
            for kind in msg::WINDOW_ADJUST..=msg::FAILURE {
                assert_eq!(tc_ssh_mux_route(&mut s, kind, local, 1, state), outcome::IGNORE);
            }
            assert_eq!(tc_ssh_mux_route(&mut s, msg::DATA, 2, 1, state), outcome::INVALID);
        }
    }

    #[test]
    fn only_pending_opens_accept_confirmation_and_peer_ids_cannot_collide() {
        let s = &mut Channels::default();
        assert_eq!(tc_ssh_channels(s, OPEN, 0), 1);
        assert_eq!(tc_ssh_mux_route(s, msg::OPEN_CONFIRMATION, 0, 7, 0), outcome::CONFIRM);
        assert_eq!(tc_ssh_reserve_transfer(s, 0, 0), 1);
        assert_eq!(tc_ssh_mux_route(s, msg::OPEN_CONFIRMATION, 1, 3, 0), outcome::INVALID);
        assert_eq!(tc_ssh_channels(s, OPEN, 1), 1);
        assert_eq!(tc_ssh_mux_route(s, msg::OPEN_CONFIRMATION, 1, 7, 0), outcome::INVALID);
        assert_eq!(tc_ssh_mux_route(s, msg::OPEN_CONFIRMATION, 1, 3, 0), outcome::CONFIRM);
        assert_eq!(tc_ssh_mux_route(s, msg::OPEN_CONFIRMATION, 1, 3, 0), outcome::INVALID);
        assert_eq!(tc_ssh_mux_route(s, msg::DATA, 1, 0, 0), outcome::PAYLOAD);
        assert_eq!(tc_ssh_mux_route(s, msg::EXTENDED_DATA, 1, 1, 0), outcome::DISCARD);
        assert_eq!(tc_ssh_mux_route(s, msg::EXTENDED_DATA, 0, 1, 0), outcome::STDERR);
        assert_eq!(tc_ssh_mux_route(s, msg::EXTENDED_DATA, 0, 2, 0), outcome::DISCARD);
    }

    fn message(command: u32, peer: u32, grant: u32, data: &[u8], out: &mut [u8]) -> i32 {
        unsafe {
            tc_ssh_channel_message(command, peer, grant, data.as_ptr(), data.len(), out.as_mut_ptr(), out.len())
        }
    }

    #[test]
    fn data_and_credit_are_complete_messages() {
        let mut out = [0; 32];
        assert_eq!(message(DATA, 42, 0, b"AB", &mut out), 11);
        assert_eq!(&out[..11], &[94, 0, 0, 0, 42, 0, 0, 0, 2, 65, 66]);
        assert_eq!(message(ADJUST, 7, 1024, &[], &mut out), 9);
        assert_eq!(&out[..9], &[93, 0, 0, 0, 7, 0, 0, 4, 0]);
        assert_eq!(message(DATA, 42, 0, &[9; 23], &mut out), 32);
        assert_eq!(&out[5..9], &[0, 0, 0, 23]);
        assert_eq!(&out[9..], &[9; 23]);
        let before = out;
        assert_eq!(message(DATA, 0, 0, &[], &mut out), -1);
        assert_eq!(message(DATA, 0, 0, &[9; 24], &mut out), -1);
        assert_eq!(message(ADJUST, 0, 0, &[], &mut out), -1);
        assert_eq!(message(ADJUST, 0, 1, b"x", &mut out), -1);
        assert_eq!(message(KEEPALIVE, 0, 1, &[], &mut out), -1);
        assert_eq!(message(END, 0, 0, &[], &mut out[..31]), -1);
        assert_eq!(message(0, 0, 0, &[], &mut out), -1);
        assert_eq!(out, before);
    }

    #[test]
    fn channel_reply_routes_and_headers_agree() {
        let mut channels = live_channels();
        let mut bytes = [0; 32];
        for (command, expected) in [
            (ACCEPT, outcome::SUCCESS),
            (REJECT, outcome::FAILURE),
            (END, outcome::CLOSE),
        ] {
            if command != END {
                assert_eq!(tc_ssh_channels(&mut channels, COMMIT, 1), 1);
            }
            assert_eq!(message(command, 1, 0, &[], &mut bytes), 5);
            let mut frame = ChannelFrame::default();
            assert_eq!(decode(&bytes[..5], &mut frame), Some(1));
            assert_eq!(tc_ssh_mux_route(&mut channels, frame.kind, frame.recipient, frame.value, 0), expected);
        }
        assert_eq!(message(KEEPALIVE, 0, 0, &[], &mut bytes), 27);
        assert_eq!(&bytes[..5], &[80, 0, 0, 0, 21]);
        assert_eq!(&bytes[5..26], b"keepalive@openssh.com");
        assert_eq!(bytes[26], 1);
    }
}

// The adapter keeps the payload alive until the terminal or SFTP consumer
// takes ownership. The frame contains no pointers and no copied channel data.
#[repr(C)]
#[derive(Default)]
pub struct ChannelFrame {
    recipient: u32,
    value: u32,
    window: u32,
    maximum: u32,
    offset: u32,
    length: u32,
    response: u32,
    exit: u32,
    kind: u32,
}

const EXIT_STATUS: u32 = 1;
const EXIT_SIGNAL: u32 = 2;

pub(super) fn number(bytes: &mut &[u8]) -> Option<u32> {
    let value = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
    *bytes = &bytes[4..];
    Some(value)
}

pub(super) fn targets_terminal(packet: &[u8]) -> Option<bool> {
    let mut frame = ChannelFrame::default();
    decode(packet, &mut frame).map(|target| target == TERMINAL)
}

const TERMINAL: i32 = 0;
const TRANSFER: i32 = 1;

fn decode(packet: &[u8], frame: &mut ChannelFrame) -> Option<i32> {
    use super::ssh_transport::field;
    let (&kind, mut rest) = packet.split_first()?;
    frame.kind = kind.into();
    frame.recipient = number(&mut rest)?;
    let terminal = frame.recipient == 0;
    match kind {
        wire::OPEN_CONFIRMATION => {
            frame.value = number(&mut rest)?;
            frame.window = number(&mut rest)?;
            frame.maximum = number(&mut rest)?;
        }
        wire::OPEN_FAILURE => {
            number(&mut rest)?;
            field(&mut rest)?;
            field(&mut rest)?;
        }
        wire::WINDOW_ADJUST => frame.value = number(&mut rest)?,
        wire::DATA | wire::EXTENDED_DATA => {
            if kind == wire::EXTENDED_DATA {
                frame.value = number(&mut rest)?;
            }
            let payload = field(&mut rest)?;
            frame.offset = (payload.as_ptr() as usize - packet.as_ptr() as usize) as u32;
            frame.length = payload.len() as u32;
        }
        wire::EOF | wire::CLOSE | wire::SUCCESS | wire::FAILURE => (),
        wire::REQUEST => {
            let name = field(&mut rest)?;
            let reply = *rest.first()? != 0;
            rest = &rest[1..];
            let supported = match (terminal, name) {
                (true, b"exit-status") => {
                    frame.exit = EXIT_STATUS;
                    frame.value = number(&mut rest)?;
                    true
                }
                (true, b"exit-signal") => {
                    let signal = field(&mut rest)?;
                    frame.exit = EXIT_SIGNAL;
                    frame.offset = (signal.as_ptr() as usize - packet.as_ptr() as usize) as u32;
                    frame.length = signal.len() as u32;
                    rest = rest.get(1..)?;
                    field(&mut rest)?;
                    field(&mut rest)?;
                    true
                }
                _ => {
                    rest = &[];
                    false
                } // Unknown requests may have arbitrary fields.
            };
            if reply {
                frame.response = if supported { ACCEPT } else { REJECT };
            }
        }
        _ => return None,
    }
    rest.is_empty().then_some(if terminal { TERMINAL } else { TRANSFER })
}

#[no_mangle]
pub unsafe extern "C" fn tc_ssh_channel_decode(
    data: *const u8,
    length: usize,
    frame: &mut ChannelFrame,
) -> i32 {
    if data.is_null() || length > 262144 {
        return -1;
    }
    *frame = ChannelFrame::default();
    decode(std::slice::from_raw_parts(data, length), frame).unwrap_or(-1)
}

#[cfg(test)]
mod shell_tests {
    use super::*;

    #[test]
    fn eof_before_shell_success_requires_decoder_flush_before_reverse_input() {
        for stop in [0, 16] {
            let (mut state, attempt) = pty();
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 1, 0, 0), 0);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 0, 0), 1);
            assert!(packet(&mut state, 3, 0).is_some());
            // "early " on stdout, "stderr" and an unfinished byte on stderr, then EOF.
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 1, 13, 1), 0);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 6, 1), 0);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 13, 1), 6);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 5, 13, 1 | stop),
                if stop == 0 { 2 } else { 5 });
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 5, 13, 1), -1);
        }
    }

    #[test]
    fn late_completion_never_enables_a_stopped_or_replacement_shell() {
        for stopped in [2, 16] {
            let (mut old, retired) = pty();
            assert_eq!(tc_ssh_shell_event(&mut old, retired, 1, 0, 0), 0);
            assert_eq!(tc_ssh_shell_event(&mut old, retired, 3, 0, 0), 1);
            assert!(packet(&mut old, 3, 0).is_some());
            assert_eq!(tc_ssh_shell_event(&mut old, retired, 1, 5, 0), 0);
            assert_eq!(tc_ssh_shell_event(&mut old, retired, 3, 5, stopped), 5);
            assert_eq!(tc_ssh_shell_event(&mut old, retired, 3, 5, 0), 5);
            assert_eq!(tc_ssh_shell_event(&mut old, retired, 4, 7, stopped), 0);
            assert_eq!(tc_ssh_shell_event(&mut old, retired, 3, 7, stopped), 4);
            let (mut next, current) = pty();
            assert_ne!(retired, current);
            assert_eq!(tc_ssh_shell_event(&mut next, current, 1, 3, 0), 0);
            assert_eq!(tc_ssh_shell_event(&mut next, retired, 3, 3, 0), -1);
            assert_eq!(tc_ssh_shell_event(&mut next, current, 3, 3, 0), 1);
            assert!(packet(&mut next, 3, 0).is_some());
            assert_eq!(tc_ssh_shell_event(&mut next, current, 1, 8, 0), 0);
            assert_eq!(tc_ssh_shell_event(&mut next, retired, 3, 8, 0), -1);
            // Directional EOF preserves reverse input after successful prior delivery.
            assert_eq!(tc_ssh_shell_event(&mut next, current, 3, 5, 1), 0);
            assert_eq!(tc_ssh_shell_event(&mut next, current, 3, 8, 1), 2);
        }
    }

    #[test]
    fn refusal_at_either_request_retains_prior_output_without_enabling_input() {
        for shell in [false, true] {
            let (mut state, attempt) = pty();
            if shell {
                assert_eq!(tc_ssh_shell_event(&mut state, attempt, 1, 0, 0), 0);
                assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 0, 0), 1);
                assert!(packet(&mut state, 3, 0).is_some());
            }
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 2, 6, 0), 3);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 4, 16), 3);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 4, 6, 16), 0);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 4, 16), 0);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 6, 16), 4);
            assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 6, 16), -1);
            assert!(packet(&mut state, 3, 0).is_none());
        }
    }

    #[test]
    fn startup_rejects_short_or_overlapping_storage_before_advancing() {
        for utf8 in [0, 1] {
            let mut state = Startup::default();
            assert_ne!(tc_ssh_shell_begin(&mut state), 0);
            assert_eq!(packet(&mut state, 0, 1).unwrap(),
                b"\x5a\0\0\0\x07session\0\0\0\x01\0\x01\0\0\0\0\x80\0");
            let term = [b'T'; 64];
            let mut bytes = [0x55; 192];
            let mut request = |name, output, capacity| unsafe {
                tc_ssh_channel_startup(&mut state, 2, 7, 0, 0, name, 64, 80, 24, utf8, output, capacity)
            };
            let out = bytes.as_mut_ptr();
            assert_eq!(request(term.as_ptr(), out, 127), -1);
            assert_eq!(request(out.wrapping_add(127), out, 128), -1);
            assert_eq!(request(out, out.wrapping_add(63), 128), -1);
            assert_eq!(bytes, [0x55; 192]);
            let mut expected = b"\x62\0\0\0\x07\0\0\0\x07pty-req\x01\0\0\0\x40".to_vec();
            expected.extend_from_slice(&term);
            expected.extend_from_slice(b"\0\0\0\x50\0\0\0\x18\0\0\0\0\0\0\0\0");
            expected.extend_from_slice(if utf8 == 1 {
                b"\0\0\0\x06\x2a\0\0\0\x01\0"
            } else {
                b"\0\0\0\x01\0"
            });
            assert_eq!(request(term.as_ptr(), out, 128), expected.len() as i32);
            assert_eq!(&bytes[..expected.len()], expected);
            assert!(bytes[expected.len()..].iter().all(|b| *b == 0x55));
            assert_eq!(packet(&mut state, 2, 7), None);
        }
    }

    fn packet(state: &mut Startup, event: u32, peer: u32) -> Option<Vec<u8>> {
        let mut bytes = [0; 128];
        assert_eq!(unsafe {
            tc_ssh_channel_startup(state, event, peer, 65536, 32768, b"xterm".as_ptr(),
                5, 80, 24, 1, bytes.as_mut_ptr(), 127)
        }, -1);
        assert_eq!(bytes, [0; 128]);
        let size = unsafe {
            tc_ssh_channel_startup(state, event, peer, 65536, 32768, b"xterm".as_ptr(),
                5, 80, 24, 1, bytes.as_mut_ptr(), 128)
        };
        (size >= 0).then(|| bytes[..size as usize].to_vec())
    }

    fn pty() -> (Startup, u64) {
        let mut state = Startup::default();
        let attempt = tc_ssh_shell_begin(&mut state);
        assert_ne!(attempt, 0);
        assert_eq!(packet(&mut state, 0, 0).unwrap()[0], 90);
        assert_eq!(&packet(&mut state, 2, 7).unwrap()[9..17], b"pty-req\x01");
        (state, attempt)
    }

    #[test]
    fn sftp_startup_ends_with_the_subsystem_request() {
        let mut state = Startup::default();
        assert_eq!(packet(&mut state, 1, 1).unwrap()[0], 90);
        assert_eq!(
            packet(&mut state, 2, 11).unwrap(),
            b"\x62\0\0\0\x0b\0\0\0\x09subsystem\x01\0\0\0\x04sftp"
        );
        assert_eq!(packet(&mut state, 2, 11), None);
        assert_eq!(packet(&mut state, 3, 0), None);
    }

    #[test]
    fn each_reply_waits_for_prior_payload_only_before_shell_and_readiness() {
        let (mut state, attempt) = pty();
        // stdout "open" and stderr "!" precede PTY success.
        assert_eq!(tc_ssh_shell_event(&mut state, attempt, 1, 5, 0), 0);
        assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 4, 0), 0);
        assert_eq!(packet(&mut state, 3, 0), None);
        assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 5, 0), 1);
        assert_eq!(packet(&mut state, 3, 0).unwrap(), b"\x62\0\0\0\x07\0\0\0\x05shell\x01");
        assert_eq!(tc_ssh_shell_event(&mut state, attempt, 1, 10, 0), 0);
        // Bytes after the reply wait for the regular receive consumer.
        assert_eq!(tc_ssh_shell_limit(&state, 7, 8192), 3);
        assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 7, 0), 0);
        assert_eq!(tc_ssh_shell_limit(&state, 10, 8192), 0);
        assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 10, 0), 2);
        assert_eq!(tc_ssh_shell_event(&mut state, attempt, 3, 10, 0), -1);
    }
}

#[cfg(test)]
mod exit_tests {
    use super::*;

    #[test]
    fn only_first_safe_signal_survives_packet_reuse_and_waits_for_its_own_prefix() {
        let signal = |name: &[u8]| {
            let mut packet = b"\x62\0\0\0\0\0\0\0\x0bexit-signal\x01".to_vec();
            packet.extend_from_slice(&(name.len() as u32).to_be_bytes());
            packet.extend_from_slice(name);
            packet.extend_from_slice(&[0; 9]); // No core dump, error message or language tag.
            packet
        };
        let mut facts = ExitFacts::default();
        let status = b"\x62\0\0\0\0\0\0\0\x0bexit-status\0\0\0\0\x07";
        assert_eq!(record(&mut facts, status, 4), 1);
        for name in [&b""[..], b"\x1b[2J", b"BAD NAME", b"BAD\x7f", &[b'A'; 65]] {
            assert_eq!(record(&mut facts, &signal(name), 5), 0);
        }
        let mut packet = signal(b"TERM");
        assert_eq!(record(&mut facts, &packet, 8), 1);
        packet.fill(0);
        assert_eq!(record(&mut facts, &signal(b"KILL"), 9), 0);
        assert_eq!(visible(&facts, 7), (7, vec![]));
        assert_eq!(visible(&facts, 8), (7, b"TERM".to_vec()));
        assert_eq!(visible(&facts, 12), (7, b"TERM".to_vec()));
        let mut replacement = ExitFacts::default();
        assert_eq!(record(&mut replacement, &signal(&[b'X'; 64]), 0), 1);
        assert_eq!(visible(&replacement, 0), (-1, vec![b'X'; 64]));
    }

    fn record(state: &mut ExitFacts, packet: &[u8], admitted: u64) -> i32 {
        let mut frame = ChannelFrame::default();
        unsafe {
            assert!(tc_ssh_channel_decode(packet.as_ptr(), packet.len(), &mut frame) >= 0);
            tc_ssh_exit_record(state, &frame, packet.as_ptr(), packet.len(), admitted)
        }
    }

    fn visible(state: &ExitFacts, delivered: u64) -> (i64, Vec<u8>) {
        let mut status = 0;
        let mut signal = [0u8; 64];
        let n = tc_ssh_exit_read(state, delivered, &mut status, &mut signal);
        (status, signal[..n as usize].to_vec())
    }

    #[test]
    fn first_terminal_status_waits_for_its_prefix_without_ending_payload_delivery() {
        let mut facts = ExitFacts::default();
        let mut packet = b"\x62\0\0\0\0\0\0\0\x0bexit-status\x01\xff\xff\xff\xff".to_vec();
        assert_eq!(visible(&facts, 0), (-1, vec![]));
        assert_eq!(record(&mut facts, &packet, 7), 1);
        packet[21..].fill(0);
        assert_eq!(record(&mut facts, &packet, 9), 0);
        assert_eq!(visible(&facts, 6), (-1, vec![]));
        assert_eq!(visible(&facts, 7), (4294967295, vec![]));
        assert_eq!(visible(&facts, 12), (4294967295, vec![]));
        let mut replacement = ExitFacts::default();
        packet[4] = 1;
        assert_eq!(record(&mut replacement, &packet, 0), 0);
        assert_eq!(visible(&replacement, 0), (-1, vec![]));
        packet[4] = 0;
        assert_eq!(record(&mut replacement, &packet, 0), 1);
        assert_eq!(visible(&replacement, 0), (0, vec![]));
    }
}
