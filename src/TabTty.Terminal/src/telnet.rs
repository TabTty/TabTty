//! Telnet receive state owned by one native session. The adapter serializes calls.
use std::slice;

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;
const BINARY: u8 = 0;
const ECHO: u8 = 1;
const SGA: u8 = 3;
const TTYPE: u8 = 24;
const TTYPE_SEND: [u8; 2] = [TTYPE, 1];
const NAWS: u8 = 31;
// Our affirmative verb identifies the direction, including when the peer asks first.
const SUPPORTED_OPTIONS: &[(u8, u8)] = &[
    (WILL, TTYPE),
    (WILL, NAWS),
    (DO, ECHO),
    (WILL, SGA),
    (DO, SGA),
    (WILL, BINARY),
    (DO, BINARY),
];
const MAX_STARTUP: usize = 3 * SUPPORTED_OPTIONS.len();
const CONTROL_LIMIT: usize = 64 * 1024;
const MAX_ECHO_CHANGES: usize = 256;
const MAX_EVENTS: usize = MAX_ECHO_CHANGES * 2 + 1;

// tc_telnet_receive status values shared with NativeTelnetNegotiation.
const MALFORMED_COMMAND: i32 = -1;
const METADATA_LIMIT: i32 = -2;
const MALFORMED_SUBNEGOTIATION: i32 = -3;
const SUBNEGOTIATION_LIMIT: i32 = -4;
const REPLY_LIMIT: i32 = -5;
const INCOMPLETE: i32 = -6;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Data,
    Command,
    Option(u8),
    Sub,
    SubCommand,
}
#[derive(Clone, Copy, PartialEq)]
enum OptionState {
    Disabled,
    Requested,
    Enabled,
}
use OptionState::*;

pub struct Protocol {
    state: State,
    local: [OptionState; 256],
    remote: [OptionState; 256],
    terminal_type: Vec<u8>,
    size: [u16; 2],
    sub_len: usize,
    sub_matches_send: bool,
    reply: Vec<u8>,
    pending_cr: bool,
    initiate_binary: bool,
    started: bool,
}

#[repr(C)]
pub struct ResultInfo {
    body: i32,
    event_count: i32,
    reply_len: i32,
    reply: *const u8,
}

#[no_mangle]
pub unsafe extern "C" fn tc_negotiation_new(
    name: *const u8,
    length: i32,
    cols: u16,
    rows: u16,
    binary: i32,
) -> *mut Protocol {
    if !(1..=64).contains(&length) {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(Protocol {
        state: State::Data,
        local: [Disabled; 256],
        remote: [Disabled; 256],
        size: [cols, rows],
        terminal_type: slice::from_raw_parts(name, length as usize).to_vec(),
        sub_len: 0,
        sub_matches_send: false,
        reply: Vec::new(),
        pending_cr: false,
        initiate_binary: binary != 0,
        started: false,
    }))
}

#[no_mangle]
pub unsafe extern "C" fn tc_telnet_start(p: &mut Protocol, buffer: *mut u8, capacity: i32) -> i32 {
    if p.started {
        return 0;
    }
    if capacity < MAX_STARTUP as i32 || buffer.is_null() {
        return -1;
    }
    p.started = true;
    let output = slice::from_raw_parts_mut(buffer, MAX_STARTUP);
    let mut len = 0;
    for &(verb, option) in SUPPORTED_OPTIONS {
        if option == BINARY && !p.initiate_binary {
            continue;
        }
        let state = if verb == WILL {
            &mut p.local
        } else {
            &mut p.remote
        };
        if state[option as usize] == Disabled {
            state[option as usize] = Requested;
            output[len..len + 3].copy_from_slice(&[IAC, verb, option]);
            len += 3;
        }
    }
    len as i32
}

#[no_mangle]
pub unsafe extern "C" fn tc_negotiation_drop(p: *mut Protocol) {
    drop(Box::from_raw(p));
}

fn window_size(size: [u16; 2], reply: &mut Vec<u8>) {
    reply.extend_from_slice(&[IAC, SB, NAWS]);
    for dimension in size {
        for byte in dimension.to_be_bytes() {
            reply.push(byte);
            if byte == IAC {
                reply.push(IAC);
            }
        }
    }
    reply.extend_from_slice(&[IAC, SE]);
}

#[no_mangle]
pub unsafe extern "C" fn tc_negotiation_resize(
    p: &mut Protocol,
    cols: u16,
    rows: u16,
    retry: i32,
    output: *mut u8,
) -> i32 {
    let changed = p.size != [cols, rows];
    p.size = [cols, rows];
    if (!changed && retry == 0) || p.local[NAWS as usize] != Enabled {
        return 0;
    }
    let mut reply = Vec::with_capacity(13);
    window_size(p.size, &mut reply);
    std::ptr::copy_nonoverlapping(reply.as_ptr(), output, reply.len());
    reply.len() as i32
}

// A parsed reply belongs ahead of every payload which can observe its mode.
// Keep the barrier on allocation failure so the adapter can grow and retry.
#[no_mangle]
pub unsafe extern "C" fn tc_telnet_writer(
    protocol: &mut Protocol, order: &mut crate::session_order::Admission,
    queue: *mut u64, capacity: u32, reply: i32, binary: &mut i32,
) -> i32 {
    if reply != (!protocol.reply.is_empty()) as i32 { return -3; }
    let result = crate::session_order::tc_order_enter(order, queue, capacity, 1);
    if result >= 0 {
        *binary = tc_negotiation_local_binary(protocol);
        if reply != 0 { protocol.reply.clear(); }
    }
    result
}

#[no_mangle]
pub extern "C" fn tc_negotiation_local_binary(p: &Protocol) -> i32 {
    (p.local[0] == Enabled) as i32
}

#[no_mangle]
pub extern "C" fn tc_telnet_remote_echo(p: &Protocol) -> i32 {
    (p.remote[ECHO as usize] == Enabled) as i32
}

#[no_mangle]
pub extern "C" fn tc_telnet_command(command: u32, output: &mut [u8; 2]) -> i32 {
    let code = match command {
        1 => 246, // AYT
        2 => 243, // BRK
        _ => return -1,
    };
    *output = [IAC, code];
    2
}

struct FramedByte {
    byte: u8,
    extra: Option<u8>,
    payload_end: usize,
    wire_start: usize,
    wire_end: usize,
    // Non-BINARY CR LF confirms two input bytes separately but stops as one unit.
    pending_lf: bool,
}

fn framed_bytes(input: &[u8], binary: bool) -> impl Iterator<Item = FramedByte> + '_ {
    input.iter().enumerate().scan(0, move |wire, (i, &byte)| {
        let (extra, pending_lf) = match byte {
            IAC => (Some(IAC), false),
            b'\r' if !binary && input.get(i + 1) == Some(&b'\n') => (None, true),
            b'\r' if !binary => (Some(0), false),
            _ => (None, false),
        };
        let wire_start = *wire;
        *wire += 1 + usize::from(extra.is_some());
        Some(FramedByte { byte, extra, payload_end: i + 1, wire_start, wire_end: *wire, pending_lf })
    })
}

// A failed write may have stopped anywhere in [confirmed, confirmed + pending].
// Return the first complete payload boundary at or after confirmed as well,
// so a soft stop can finish exactly one started unit, including a CR LF pair.
fn boundary(input: &[u8], binary: bool, confirmed: usize, pending: usize) -> Option<(bool, usize)> {
    let limit = confirmed.checked_add(pending)?;
    if limit == 0 {
        return Some((true, 0));
    }
    let mut finish = 0;
    let mut safe = true;
    for part in framed_bytes(input, binary) {
        if (part.extra.is_some() || part.pending_lf) && part.wire_start + 1 >= confirmed {
            safe = false;
        }
        if confirmed > 0 && finish == 0 && part.wire_end >= confirmed {
            finish = part.payload_end + usize::from(part.pending_lf);
        }
        if part.wire_end >= limit {
            return Some((safe, finish));
        }
    }
    None
}

#[no_mangle]
pub unsafe extern "C" fn tc_telnet_boundary(
    input: *const u8,
    length: i32,
    binary: i32,
    confirmed: i32,
    pending: i32,
    finish: &mut i32,
) -> i32 {
    *finish = 0;
    if length < 0 || confirmed < 0 || pending < 0 || (length > 0 && input.is_null()) {
        return -1;
    }
    let input = if length == 0 {
        &[]
    } else {
        slice::from_raw_parts(input, length as usize)
    };
    match boundary(input, binary != 0, confirmed as usize, pending as usize) {
        Some((safe, end)) => {
            *finish = end as i32;
            safe as i32
        }
        None => -1,
    }
}

// The writer captures the negotiated direction once per admitted operation.
// Keep the following byte available when measuring a prefix ending in CR.
#[no_mangle]
pub unsafe extern "C" fn tc_telnet_frame(
    input: *const u8,
    length: i32,
    binary: i32,
    payload_limit: i32,
    wire_limit: i32,
    output: *mut u8,
    capacity: i32,
    ends: *mut i32,
    end_count: i32,
    consumed: &mut i32,
) -> i32 {
    *consumed = 0;
    if length == 0 {
        return 0;
    }
    if input.is_null()
        || length < 0
        || !(0..=length).contains(&payload_limit)
        || wire_limit < 0
        || capacity < 0
        || end_count < 0
        || (end_count != 0 && ends.is_null())
    {
        return -1;
    }
    let input = slice::from_raw_parts(input, length as usize);
    let mut wire = 0;
    let mut end = 0;
    for part in framed_bytes(input, binary != 0).take(payload_limit as usize) {
        if part.wire_end > wire_limit as usize {
            break;
        }
        if !output.is_null() {
            if part.wire_end > capacity as usize {
                return -1;
            }
            *output.add(part.wire_start) = part.byte;
            if let Some(next) = part.extra {
                *output.add(part.wire_start + 1) = next;
            }
        }
        wire = part.wire_end as i32;
        *consumed = part.payload_end as i32;
        if end < end_count && *ends.add(end as usize) == *consumed {
            *ends.add(end as usize) = wire;
            end += 1;
        }
    }
    wire
}

struct Body<'a> {
    buffer: &'a mut [u8],
    length: usize,
    events: &'a mut [i32],
    event_count: usize,
    changes: usize,
    run_start: usize,
}
impl Body<'_> {
    fn push(&mut self, byte: u8) {
        self.buffer[self.length] = byte;
        self.length += 1;
    }

    fn finish_run(&mut self) {
        if !self.events.is_empty() {
            self.events[self.event_count] = (self.length - self.run_start) as i32;
            self.event_count += 1;
            self.run_start = self.length;
        }
    }

    fn remote_echo(&mut self, enabled: bool) -> Result<(), i32> {
        // A public decode requests only the negotiated state and replies.
        if self.events.is_empty() { return Ok(()); }
        if self.changes == MAX_ECHO_CHANGES { return Err(METADATA_LIMIT); }
        if self.length != self.run_start { self.finish_run(); }
        self.events[self.event_count] = if enabled { -1 } else { -2 };
        self.event_count += 1;
        self.changes += 1;
        Ok(())
    }
}

impl Protocol {
    fn flush_pending_cr(&mut self, body: &mut Body) -> bool {
        let pending = std::mem::take(&mut self.pending_cr);
        if pending {
            body.push(b'\r');
        }
        pending
    }

    fn data(&mut self, byte: u8, body: &mut Body) {
        if self.flush_pending_cr(body) && byte == 0 {
            return;
        }
        if byte == b'\r' && self.remote[BINARY as usize] != Enabled {
            self.pending_cr = true;
        } else {
            body.push(byte);
        }
    }
    fn option(&mut self, verb: u8, option: u8, body: &mut Body) -> Result<(), i32> {
        let local = verb == DO || verb == DONT;
        let enable = verb == DO || verb == WILL;
        let (options, yes, no) = if local {
            (&mut self.local, WILL, WONT)
        } else {
            (&mut self.remote, DO, DONT)
        };
        let entry = &mut options[option as usize];
        let previous = *entry;
        if enable && previous == Disabled {
            let allowed = SUPPORTED_OPTIONS.contains(&(yes, option));
            if allowed {
                *entry = Enabled;
            }
            self.reply
                .extend_from_slice(&[IAC, if allowed { yes } else { no }, option]);
        } else if enable && previous == Requested {
            *entry = Enabled;
        } else if !enable {
            *entry = Disabled;
            if previous == Enabled {
                self.reply.extend_from_slice(&[IAC, no, option]);
            }
        }
        let enabled = *entry == Enabled;
        if enabled == (previous == Enabled) {
            return Ok(());
        }
        match (local, option) {
            (false, ECHO) => body.remote_echo(enabled)?,
            (false, BINARY) if enabled => {
                self.flush_pending_cr(body);
            }
            (true, NAWS) if enabled => window_size(self.size, &mut self.reply),
            _ => (),
        }
        Ok(())
    }
    fn sub_byte(&mut self, value: u8) -> Result<(), i32> {
        if self.sub_len == CONTROL_LIMIT {
            return Err(SUBNEGOTIATION_LIMIT);
        }
        if self.sub_matches_send {
            self.sub_matches_send = TTYPE_SEND.get(self.sub_len) == Some(&value);
        }
        self.sub_len += 1;
        Ok(())
    }
    fn parse(&mut self, input: &[u8], body: &mut Body) -> Result<(), i32> {
        self.reply.clear();
        for &byte in input {
            self.state = match self.state {
                State::Data if byte == IAC => State::Command,
                State::Data => {
                    self.data(byte, body);
                    State::Data
                }
                State::Command => match byte {
                    IAC => {
                        self.data(IAC, body);
                        State::Data
                    }
                    WILL | WONT | DO | DONT => State::Option(byte),
                    SB => {
                        self.sub_len = 0;
                        self.sub_matches_send = true;
                        State::Sub
                    }
                    236..=239 | 241..=249 => State::Data,
                    _ => return Err(MALFORMED_COMMAND),
                },
                State::Option(verb) => {
                    self.option(verb, byte, body)?;
                    if self.reply.len() > CONTROL_LIMIT {
                        return Err(REPLY_LIMIT);
                    }
                    State::Data
                }
                State::Sub if byte == IAC => State::SubCommand,
                State::Sub => {
                    self.sub_byte(byte)?;
                    State::Sub
                }
                State::SubCommand if byte == IAC => {
                    self.sub_byte(IAC)?;
                    State::Sub
                }
                State::SubCommand if byte == SE && self.sub_len != 0 => {
                    if self.sub_matches_send && self.sub_len == TTYPE_SEND.len()
                        && self.local[TTYPE as usize] == Enabled
                    {
                        self.reply.extend_from_slice(&[IAC, SB, TTYPE, 0]);
                        self.reply.extend_from_slice(&self.terminal_type);
                        self.reply.extend_from_slice(&[IAC, SE]);
                        if self.reply.len() > CONTROL_LIMIT {
                            return Err(REPLY_LIMIT);
                        }
                    }
                    State::Data
                }
                State::SubCommand => return Err(MALFORMED_SUBNEGOTIATION),
            };
        }
        Ok(())
    }
}

// Input is at most one 8192-byte socket read. One deferred CR can precede it.
// The reply pointer is copied by the caller before releasing its protocol lock.
// Each change can have a preceding payload run. The final run, even if empty,
// lets the adapter seal a failed receive at the same recording boundary.
#[no_mangle]
pub unsafe extern "C" fn tc_telnet_receive(
    p: &mut Protocol, input: *const u8, length: i32, output: *mut u8,
    events: *mut i32, result: &mut ResultInfo,
) -> i32 {
    if output.is_null() || !(0..=8192).contains(&length) || (length != 0 && input.is_null()) {
        return MALFORMED_COMMAND;
    }
    let mut body = Body {
        buffer: slice::from_raw_parts_mut(output, length as usize + 1),
        length: 0,
        events: if events.is_null() { &mut [] } else { slice::from_raw_parts_mut(events, MAX_EVENTS) },
        event_count: 0,
        changes: 0,
        run_start: 0,
    };
    let status = if length == 0 {
        if p.state == State::Data { 0 } else { INCOMPLETE }
    } else {
        let parsed = p.parse(slice::from_raw_parts(input, length as usize), &mut body);
        if parsed.is_err() {
            p.state = State::Data;
            p.reply.clear();
        }
        parsed.err().unwrap_or(0)
    };
    if length == 0 || status != 0 {
        p.flush_pending_cr(&mut body);
    }
    body.finish_run();
    *result = ResultInfo {
        body: body.length as i32,
        event_count: body.event_count as i32,
        reply_len: if length == 0 { 0 } else { p.reply.len() as i32 },
        reply: if length == 0 { std::ptr::null() } else { p.reply.as_ptr() },
    };
    status
}

#[cfg(test)]
mod send_tests {
    use super::*;
    use crate::session_order::{tc_session_event, Session};

    // Expected tc_telnet_receive ABI values, independent of the parser constants.
    const RECEIVE_OK: i32 = 0;
    const RECEIVE_MALFORMED_COMMAND: i32 = -1;
    const RECEIVE_METADATA_LIMIT: i32 = -2;
    const RECEIVE_MALFORMED_SUBNEGOTIATION: i32 = -3;
    const RECEIVE_SUBNEGOTIATION_LIMIT: i32 = -4;
    const RECEIVE_INCOMPLETE: i32 = -6;

    struct Received {
        payload: Vec<u8>,
        events: Vec<i32>,
        reply: Vec<u8>,
    }

    fn negotiation(terminal_type: &[u8]) -> Box<Protocol> {
        negotiation_with_binary(terminal_type, false)
    }

    fn negotiation_with_binary(terminal_type: &[u8], initiate: bool) -> Box<Protocol> {
        let length = i32::try_from(terminal_type.len()).unwrap();
        let raw = unsafe { tc_negotiation_new(terminal_type.as_ptr(), length, 80, 24, initiate as i32) };
        assert!(!raw.is_null(), "failed to create Telnet negotiation");
        // tc_negotiation_new transfers ownership of a boxed Protocol to the caller.
        unsafe { Box::from_raw(raw) }
    }

    fn receive(p: &mut Protocol, input: &[u8], status: i32) -> Received {
        let mut payload = vec![0; input.len() + 1];
        let mut events = vec![0; MAX_EVENTS];
        let mut result = ResultInfo { body: 0, event_count: 0, reply_len: 0, reply: std::ptr::null() };
        let mut reply = Vec::new();
        unsafe {
            let bytes = if input.is_empty() { std::ptr::null() } else { input.as_ptr() };
            assert_eq!(tc_telnet_receive(p, bytes, input.len() as i32,
                payload.as_mut_ptr(), events.as_mut_ptr(), &mut result), status);
            assert!(result.body as usize <= payload.len());
            assert!(result.event_count as usize <= events.len());
            assert!(result.reply_len >= 0);
            if result.reply_len > 0 {
                reply.extend_from_slice(slice::from_raw_parts(result.reply, result.reply_len as usize));
            }
        }
        payload.truncate(result.body as usize);
        events.truncate(result.event_count as usize);
        Received { payload, events, reply }
    }

    #[test]
    fn startup_reserves_the_maximum_before_proposing_options_in_wire_order() {
        let expected = [
            255, 251, 24, 255, 251, 31, 255, 253, 1, 255, 251, 3, 255, 253, 3,
            255, 251, 0, 255, 253, 0,
        ];
        for (initiate, length) in [(false, 15), (true, 21)] {
            let mut p = negotiation_with_binary(b"x", initiate);
            let mut out = [42; 21];
            let mut start = |size| unsafe { tc_telnet_start(&mut p, out.as_mut_ptr(), size) };
            assert_eq!(start(20), -1);
            assert_eq!(start(21), length);
            assert_eq!(start(21), 0);
            assert_eq!(out[..length as usize], expected[..length as usize]);
            assert!(out[length as usize..].iter().all(|&b| b == 42));
        }
    }

    #[test]
    fn peer_can_renew_binary_in_either_direction_after_refusal() {
        for initiate in [false, true] {
            let mut p = negotiation_with_binary(b"x", initiate);
            let mut out = [0; 21];
            unsafe { tc_telnet_start(&mut p, out.as_mut_ptr(), 21) };
            let mut command = |verb, option, expected: &[u8]| {
                for byte in [255, verb] {
                    assert!(receive(&mut p, &[byte], RECEIVE_OK).reply.is_empty());
                }
                assert_eq!(receive(&mut p, &[option], RECEIVE_OK).reply, expected);
            };
            for (request, refuse, accept, reject, wrong) in [
                (253, 254, 251, 252, 1), (251, 252, 253, 254, 24),
            ] {
                command(request, 99, &[255, reject, 99]);
                command(request, wrong, &[255, reject, wrong]);
                command(refuse, 0, &[]);
                command(request, 0, &[255, accept, 0]);
                command(request, 0, &[]);
                command(refuse, 0, &[255, reject, 0]);
                command(refuse, 0, &[]);
                command(request, 0, &[255, accept, 0]);
            }
            assert_eq!(tc_negotiation_local_binary(&p), 1);
            assert_eq!(receive(&mut p, b"\r\0", RECEIVE_OK).payload, b"\r\0");
        }
    }

    #[test]
    fn carriage_returns_and_binary_nuls_survive_every_read_split() {
        // Local BINARY leaves CR NUL decoding intact. Remote BINARY flushes the
        // pending CR before the next NUL and preserves subsequent binary CR NUL.
        let bytes = b"\r\0\r\n\r\rA\r\xff\xfd\0\0\xff\xfb\x01\r\xff\xfb\0\0\r\0\xff\xff\xff\xfc\x01Z";
        for split in 0..=bytes.len() {
            let mut p = negotiation(b"x");
            let mut payload = Vec::new();
            let mut replies = Vec::new();
            let mut changes = Vec::new();
            for part in [&bytes[..split], &bytes[split..]] {
                if part.is_empty() { continue; }
                let data = receive(&mut p, part, RECEIVE_OK);
                let mut position = payload.len();
                for event in data.events {
                    if event < 0 {
                        changes.push((position, event));
                    } else {
                        position += event as usize;
                    }
                }
                payload.extend(data.payload);
                assert_eq!(position, payload.len());
                replies.extend(data.reply);
            }
            assert_eq!(payload, b"\r\r\n\r\rA\r\r\0\r\0\xffZ", "split {split}");
            assert_eq!(replies, b"\xff\xfb\0\xff\xfd\x01\xff\xfd\0\xff\xfe\x01");
            assert_eq!(changes, [(7, REMOTE_ECHO_ON), (12, REMOTE_ECHO_OFF)]);
            assert_eq!(tc_negotiation_local_binary(&p), 1);
            assert_eq!(tc_telnet_remote_echo(&p), 0);
            assert!(receive(&mut p, &[], RECEIVE_OK).payload.is_empty());
        }
    }

    #[test]
    fn naws_replies_once_and_a_pending_cr_precedes_the_first_binary_byte() {
        let mut p = negotiation(b"x");
        let mut startup = [0; 21];
        assert_eq!(unsafe { tc_telnet_start(&mut p, startup.as_mut_ptr(), 21) }, 15);
        let size = receive(&mut p, &[255, 253, 31], RECEIVE_OK);
        assert_eq!(size.reply, [255, 250, 31, 0, 80, 0, 24, 255, 240]);
        assert!(receive(&mut p, &[255, 253, 31], RECEIVE_OK).reply.is_empty());
        assert!(receive(&mut p, &[13], RECEIVE_OK).payload.is_empty());
        let binary = receive(&mut p, &[255, 251, 0, 0], RECEIVE_OK);
        assert_eq!(binary.reply, [255, 253, 0]);
        assert_eq!(binary.payload, [13, 0]);
        assert_eq!(tc_negotiation_local_binary(&p), 0);
    }

    #[test]
    fn terminal_type_requires_enabled_exact_send_across_reads() {
        let mut p = negotiation(b"ansi");
        let send = [IAC, SB, TTYPE, 1, IAC, SE];
        assert!(receive(&mut p, &send, RECEIVE_OK).reply.is_empty());
        assert_eq!(receive(&mut p, &[IAC, DO, TTYPE], RECEIVE_OK).reply, b"\xff\xfb\x18");
        for bytes in [&[TTYPE][..], &[TTYPE, 0], &[SGA, 1], &[TTYPE, 1, IAC, IAC]] {
            let mut request = vec![IAC, SB];
            request.extend(bytes);
            request.extend([IAC, SE]);
            assert!(receive(&mut p, &request, RECEIVE_OK).reply.is_empty());
        }
        for split in 1..send.len() {
            assert!(receive(&mut p, &send[..split], RECEIVE_OK).reply.is_empty());
            assert_eq!(receive(&mut p, &send[split..], RECEIVE_OK).reply, b"\xff\xfa\x18\x00ansi\xff\xf0");
        }
    }

    #[test]
    fn eof_or_invalid_negotiation_delivers_a_pending_cr_once() {
        for (prefix, last, status, eof_status) in [
            (&b"\r"[..], &b""[..], RECEIVE_OK, RECEIVE_OK),
            (b"\r\xff\xfb", b"", RECEIVE_INCOMPLETE, RECEIVE_INCOMPLETE),
            (b"\r", b"\xff\x01", RECEIVE_MALFORMED_COMMAND, RECEIVE_OK),
            (b"\r\xff\xfa", b"\xff\xf0", RECEIVE_MALFORMED_SUBNEGOTIATION, RECEIVE_OK),
        ] {
            let mut p = negotiation(b"x");
            assert!(receive(&mut p, prefix, RECEIVE_OK).payload.is_empty());
            let end = receive(&mut p, last, status);
            assert_eq!(end.payload, b"\r");
            assert_eq!(end.events, [1]);
            assert!(end.reply.is_empty());
            for _ in 0..2 {
                let eof = receive(&mut p, &[], eof_status);
                assert!(eof.payload.is_empty());
                assert_eq!(eof.events, [0]);
                assert!(eof.reply.is_empty());
            }
        }
    }

    #[test]
    fn subnegotiation_limit_counts_unescaped_bytes_and_flushes_pending_cr_on_error() {
        let mut p = negotiation(b"x");
        for overflow in [false, true] {
            receive(&mut p, &[13, IAC, SB], RECEIVE_OK);
            for _ in 0..7 { receive(&mut p, &[0; 8192], RECEIVE_OK); }
            receive(&mut p, &[0; 8191], RECEIVE_OK);
            receive(&mut p, &[IAC], RECEIVE_OK);
            receive(&mut p, &[IAC], RECEIVE_OK);
            if overflow {
                assert_eq!(receive(&mut p, &[1], RECEIVE_SUBNEGOTIATION_LIMIT).payload, b"\r");
            } else {
                assert_eq!(receive(&mut p, &[IAC, SE, b'A'], RECEIVE_OK).payload, b"\rA");
            }
        }
        receive(&mut p, &[IAC, SB, IAC, SE], RECEIVE_MALFORMED_SUBNEGOTIATION);
        receive(&mut p, &[IAC, SB, TTYPE, 1, IAC], RECEIVE_OK);
        receive(&mut p, &[], RECEIVE_INCOMPLETE);
    }

    #[test]
    #[ignore = "process-wide allocation counter; run alone with --ignored --test-threads=1"]
    fn full_subnegotiation_does_not_allocate_body_storage() {
        unsafe {
            let mut p = negotiation(b"x");
            let mut output = [0; 8193];
            let mut result = ResultInfo { body: 0, event_count: 0, reply_len: 0, reply: std::ptr::null() };
            let mut receive = |bytes: &[u8]| {
                assert_eq!(tc_telnet_receive(&mut p, bytes.as_ptr(), bytes.len() as i32,
                    output.as_mut_ptr(), std::ptr::null_mut(), &mut result), RECEIVE_OK);
                assert_eq!((result.body, result.reply_len), (0, 0));
            };
            receive(&[IAC, SB]);
            let fragment = [0; 8192];
            let bytes = crate::model::recording_work::measure("Telnet subnegotiation", || {
                for _ in 0..8 { receive(&fragment); }
                receive(&[IAC, SE]);
            });
            assert_eq!(bytes, 0);
        }
    }

    const REMOTE_ECHO_ON: i32 = -1;
    const REMOTE_ECHO_OFF: i32 = -2;

    fn collect_echo_decisions(session: &mut Session, events: &[i32], decisions: &mut Vec<i64>) {
        const SET_REMOTE_ECHO: u32 = 8;
        const QUERY_LOCAL_ECHO: u32 = 9;
        const FOLLOW_REMOTE: i64 = 2;
        for &event in events {
            let enabled = match event {
                REMOTE_ECHO_ON => true,
                REMOTE_ECHO_OFF => false,
                0.. => {
                    decisions.push(tc_session_event(session, QUERY_LOCAL_ECHO, FOLLOW_REMOTE));
                    continue;
                }
                _ => panic!("unexpected Telnet event {event}"),
            };
            tc_session_event(session, SET_REMOTE_ECHO, i64::from(enabled));
        }
    }

    #[test]
    fn only_remote_echo_enabled_transitions_split_delivery_across_reads() {
        let mut p = negotiation(b"x");
        let mut start = [0; 21];
        assert!(unsafe { tc_telnet_start(&mut p, start.as_mut_ptr(), 21) } > 0);
        let initial = receive(&mut p, &[IAC, WONT, ECHO, IAC, DO, ECHO, IAC, WILL, SGA], RECEIVE_OK);
        assert_eq!(initial.events, [0]);

        let mut session = Session::default();
        let mut decisions = Vec::new();
        let mut ordered = Vec::new();
        for input in [
            &[b'A', IAC, WILL][..],
            &[ECHO, IAC, WILL, ECHO, b'B', IAC, IAC, IAC, WONT],
            &[ECHO, IAC, WONT, ECHO, b'C'],
        ] {
            let events = receive(&mut p, input, RECEIVE_OK).events;
            collect_echo_decisions(&mut session, &events, &mut decisions);
            ordered.extend(events);
        }
        assert_eq!(ordered, [1, REMOTE_ECHO_ON, 2, REMOTE_ECHO_OFF, 1]);
        assert_eq!(decisions, [1, 0, 1]);
    }

    #[test]
    fn ordered_events_keep_echo_boundaries_and_flush_cr_even_on_truncated_iac() {
        let mut p = negotiation(b"x");
        let bytes = b"A\xff\xfb\x01B\xff\xff\xff\xfc\x01C\r\xff";
        let data = receive(&mut p, bytes, RECEIVE_OK);
        assert_eq!(data.events, [1, REMOTE_ECHO_ON, 2, REMOTE_ECHO_OFF, 1]);
        assert_eq!(data.payload, b"AB\xffC");
        // Negotiation has finished, but delivery reaches each run separately.
        assert_eq!(tc_telnet_remote_echo(&p), 0);
        let mut session = Session::default();
        let mut local_echo = Vec::new();
        collect_echo_decisions(&mut session, &data.events, &mut local_echo);
        assert_eq!(local_echo, [1, 0, 1]);
        let eof = receive(&mut p, &[], RECEIVE_INCOMPLETE);
        assert_eq!(eof.events, [1]);
        assert_eq!(eof.payload, b"\r");
        assert!(receive(&mut p, &[], RECEIVE_INCOMPLETE).payload.is_empty());
    }

    #[test]
    fn ordered_receive_counts_changes_independently_of_payload_runs() {
        for interleaved in [false, true] {
            for overflow in [false, true] {
                let mut p = negotiation(b"x");
                let mut input = Vec::new();
                let mut expected = Vec::new();
                for _ in 0..128 {
                    for (verb, event) in [(WILL, REMOTE_ECHO_ON), (WONT, REMOTE_ECHO_OFF)] {
                        if interleaved {
                            input.push(b'A');
                            expected.push(1);
                        }
                        input.extend([IAC, verb, ECHO]);
                        expected.push(event);
                    }
                }
                if overflow { input.extend([13, IAC, WILL, ECHO]); }
                expected.push(if overflow { 1 } else { 0 });
                let data = receive(&mut p, &input, if overflow { RECEIVE_METADATA_LIMIT } else { RECEIVE_OK });
                assert_eq!(data.events, expected);
                assert_eq!(data.reply.len(), if overflow { 0 } else { 768 });
                let mut payload = vec![b'A'; if interleaved { 256 } else { 0 }];
                if overflow { payload.push(13); }
                assert_eq!(data.payload, payload);

                // An EOF without an event buffer must report no events, even an empty run.
                let mut result = ResultInfo { body: -1, event_count: -1, reply_len: -1, reply: std::ptr::null() };
                assert_eq!(unsafe { tc_telnet_receive(&mut p, std::ptr::null(), 0,
                    &mut 0, std::ptr::null_mut(), &mut result) }, RECEIVE_OK);
                assert_eq!((result.body, result.event_count, result.reply_len), (0, 0, 0));
            }
        }
    }

    #[test]
    fn binary_order_reserves_the_reply_before_exposing_the_new_payload_mode() {
        use crate::session_order::{Admission, tc_order_release};
        unsafe {
            let mut p = negotiation(b"x");
            let mut state = Admission::default();
            let mut tickets = [0; 4];
            let mut binary = -1;
            let mut admit = |p: &mut Protocol, reply, capacity| {
                let granted = tc_telnet_writer(p, &mut state, tickets.as_mut_ptr(),
                    capacity, reply, &mut binary);
                (granted, binary)
            };
            assert_eq!(admit(&mut p, 0, 4), (1, 0));
            let mut body = [0; 4];
            let mut result = ResultInfo { body: 0, event_count: 0, reply_len: 0, reply: std::ptr::null() };
            for (command, mode) in [(253, 1), (254, 0)] {
                assert_eq!(tc_telnet_receive(&mut p, [255, command, 0].as_ptr(), 3,
                    body.as_mut_ptr(), std::ptr::null_mut(), &mut result), RECEIVE_OK);
                assert_eq!(admit(&mut p, 0, 4).0, -3);
                assert_eq!(admit(&mut p, 1, 0).0, -1);
                assert_eq!(admit(&mut p, 0, 4).0, -3);
                assert_eq!(admit(&mut p, 1, 4).0, 0);
                assert_eq!(admit(&mut p, 0, 4), (0, mode));
            }
            for id in 2..=5 {
                assert_eq!(tc_order_release(&mut state, tickets.as_mut_ptr()), id);
            }
            tc_negotiation_drop(Box::into_raw(p));
        }
    }

    #[test]
    fn local_commands_are_not_escaped_as_input() {
        let mut bytes = [0; 2];
        assert_eq!(tc_telnet_command(1, &mut bytes), 2);
        assert_eq!(bytes, [255, 246]);
        assert_eq!(tc_telnet_command(2, &mut bytes), 2);
        assert_eq!(bytes, [255, 243]);
        assert_eq!(tc_telnet_command(0, &mut bytes), -1);
    }

    #[test]
    fn partial_writes_distinguish_payload_progress_from_interruptible_stops() {
        // Wire offsets after each input byte, then positions where interruption is unsafe.
        for binary in [false, true] {
            check_send(b"A\xffZ", binary, b"A\xff\xffZ", &[1, 3, 4], &[2]);
        }
        check_send(b"A\r\nZ", false, b"A\r\nZ", &[1, 2, 3, 4], &[2]);
        check_send(b"A\r\nZ", true, b"A\r\nZ", &[1, 2, 3, 4], &[]);
        check_send(b"A\r\0Z", false, b"A\r\0\0Z", &[1, 3, 4, 5], &[2]);
        check_send(b"A\r\0Z", true, b"A\r\0Z", &[1, 2, 3, 4], &[]);
        check_send(b"\r\r\n\xff\r", false, b"\r\0\r\n\xff\xff\r\0", &[2, 3, 4, 6, 8], &[1, 3, 5, 7]);
        check_send(b"\r\r\n\xff\r", true, b"\r\r\n\xff\xff\r", &[1, 2, 3, 5, 6], &[4]);
    }

    fn check_send(input: &[u8], binary: bool, wire: &[u8], ends: &[usize], unsafe_stops: &[usize]) {
        let frame = |payload: &[u8], limit: usize, budget: usize, out, positions, count| {
            let mut consumed = -1;
            let length = unsafe {
                tc_telnet_frame(payload.as_ptr(), payload.len() as i32, binary as i32, limit as i32,
                    budget as i32, out, budget as i32, positions, count, &mut consumed)
            };
            (length as usize, consumed as usize)
        };
        for confirmed in 0..=wire.len() {
            let progress = ends.partition_point(|&end| end <= confirmed);
            for limit in 0..=input.len() {
                let count = progress.min(limit);
                let length = if count == 0 { 0 } else { ends[count - 1] };
                let size = frame(input, limit, confirmed, std::ptr::null_mut(), std::ptr::null_mut(), 0);
                assert_eq!(size, (length, count));
                let mut bytes = vec![0; confirmed];
                let mut positions: Vec<_> = (1..=input.len() as i32).collect();
                let sent = frame(input, limit, confirmed, bytes.as_mut_ptr(),
                    positions.as_mut_ptr(), positions.len() as i32);
                assert_eq!(sent, size);
                assert_eq!(bytes[..length], wire[..length]);
                assert!(positions[..count].iter().zip(ends).all(|(&a, &b)| a as usize == b));
            }

            let finish = progress + usize::from(unsafe_stops.contains(&confirmed));
            for pending in 0..=wire.len() + 1 - confirmed {
                let mut stop = -1;
                let safe = unsafe {
                    tc_telnet_boundary(input.as_ptr(), input.len() as i32, binary as i32,
                        confirmed as i32, pending as i32, &mut stop)
                };
                if confirmed + pending > wire.len() {
                    assert_eq!((safe, stop), (-1, 0));
                } else {
                    let interrupted = unsafe_stops.iter().any(|p| (confirmed..=confirmed + pending).contains(p));
                    assert_eq!((safe, stop), ((!interrupted) as i32, finish as i32));
                }
            }

            // Drain the current unit before resuming from the next input byte.
            let mut resumed = vec![0; wire.len()];
            let (cut, sent) = frame(input, finish, wire.len(), resumed.as_mut_ptr(), std::ptr::null_mut(), 0);
            assert_eq!(sent, finish);
            assert!(cut >= confirmed);
            let rest = &input[finish..];
            assert_eq!(frame(rest, rest.len(), wire.len() - cut, resumed[cut..].as_mut_ptr(),
                std::ptr::null_mut(), 0), (wire.len() - cut, rest.len()));
            assert_eq!(resumed, wire);
        }
    }
}
