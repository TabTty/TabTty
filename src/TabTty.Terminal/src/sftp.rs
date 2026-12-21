//! SFTP v3 stream and request ledger. Positions count channel DATA bytes,
//! including the length prefix. No borrowed payload survives a call.
use super::sftp_request::{operation, Response, MAX_BODY, MAX_HANDLE};
use super::ssh_transport::field;
use std::slice;

const INVALID: i32 = -1;
const WRONG_VERSION: i32 = -2;
const VERSION: i32 = 1;
const REPLACE: i32 = 2;
const OK: i32 = 3;
const EOF: i32 = 4;
const HANDLE: i32 = 5;
const PAYLOAD: i32 = 6;
const MISSING: i32 = 7;
const DENIED: i32 = 8;
const UNSUPPORTED: i32 = 9;
const ERROR: i32 = 10;
const STATUS: u8 = 101;

#[repr(C)]
#[derive(Default)]
struct Slot {
    floor: u64,
    id: u32,
    command: u16,
    read_limit: u16,
}

#[repr(C)]
#[derive(Default)]
pub struct Session {
    slots: [Slot; 10],
    version_floor: u64,
    position: u64,
    start: u64,
    next: u32,
    phase: u32,
    used: u32,
    size: u32,
    kind: u32,
    id: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct Step {
    consumed: u32,
    size: u32,
    offset: u32,
    id: u32,
    complete: u32,
}

const _: () = {
    use std::mem::size_of;
    assert!(size_of::<Session>() == 208);
    assert!(size_of::<Step>() == 20);
    assert!(size_of::<crate::sftp_request::Parameters>() == 40);
    assert!(size_of::<crate::sftp_request::Plan>() == 12);
    assert!(size_of::<crate::sftp_reply::Reply>() == 40);
};

#[no_mangle]
pub extern "C" fn tc_sftp_begin(s: &mut Session, command: i32, read_limit: u16) -> u32 {
    let op = match operation(command) {
        Some(op) if s.phase == 2 => op,
        _ => return 0,
    };
    if !op.valid_read_limit(i32::from(read_limit)) {
        return 0;
    }
    // Request zero is reserved for INIT, including across wrap-around.
    loop {
        s.next = s.next.wrapping_add(1).max(1);
        if !s.slots.iter().any(|r| r.id == s.next) {
            break;
        }
    }
    let slots = if op.file_data() {
        &mut s.slots[..8]
    } else {
        &mut s.slots[8..]
    };
    if let Some(slot) = slots.iter_mut().find(|r| r.id == 0) {
        *slot = Slot {
            floor: u64::MAX,
            id: s.next,
            command: command as u16,
            read_limit,
        };
        s.next
    } else {
        0
    }
}

#[no_mangle]
pub extern "C" fn tc_sftp_commit(s: &mut Session, id: u32, position: u64) -> i32 {
    if id == 0 && s.phase == 0 {
        s.phase = 1;
        s.version_floor = position;
        return 1;
    }
    if let Some(slot) = s
        .slots
        .iter_mut()
        .find(|r| id != 0 && r.id == id && r.floor == u64::MAX)
    {
        slot.floor = position;
        return 1;
    }
    0
}

#[no_mangle]
pub extern "C" fn tc_sftp_retire(s: &mut Session, id: u32) {
    if let Some(slot) = s.slots.iter_mut().find(|r| r.id == id) {
        *slot = Slot::default();
    }
}

fn possible_reply(request: &Slot, low: u32, high: u32, kind: Option<u8>) -> Option<Response> {
    let op = operation(i32::from(request.command))?;
    let fits = |min, max| low <= max && high >= min;
    // STATUS includes the status code and two length-prefixed strings.
    if (kind.is_none() || kind == Some(STATUS)) && fits(17, if op.file_data() { 4096 } else { MAX_BODY }) {
        return Some(op.response);
    }
    let (wire, valid_size) = match op.response {
        Response::Status => return None,
        Response::Handle => (102, fits(9, 9 + MAX_HANDLE as u32)),
        Response::Data => (103, fits(10, 9 + u32::from(request.read_limit))),
        // Count, one nonempty name, a long-name length and attribute flags.
        Response::Directory | Response::Path => (104, fits(22, MAX_BODY)),
        // ATTRS has a flags word and fixed fields in multiples of four.
        // A variable-length extension needs a count and two string lengths.
        Response::Attributes => (105, fits(9, 9) || fits(13, 13) || fits(17, 17) || fits(21, MAX_BODY)),
    };
    (valid_size && (kind.is_none() || kind == Some(wire))).then_some(op.response)
}

enum Reply<'a> {
    Version,
    Request(&'a mut Slot, Response),
}

impl Session {
    // The adapter may cancel a request between the last feed and completion.
    // Borrow the matching slot only for the duration of the current call.
    fn match_reply(&mut self, kind: u8, id: u32, size: u32) -> Option<Reply<'_>> {
        if self.phase != 2 {
            return (self.phase == 1 && kind == 2 && self.start >= self.version_floor)
                .then_some(Reply::Version);
        }
        if id == 0 {
            return None;
        }
        let slot = self.slots.iter_mut().find(|r| r.id == id && r.floor <= self.start)?;
        let response = possible_reply(slot, size, size, Some(kind))?;
        Some(Reply::Request(slot, response))
    }
}

fn feed(s: &mut Session, input: &[u8], out: &mut Step) -> bool {
    if input.is_empty() {
        return false;
    }
    *out = Step::default();
    if s.used == 0 {
        s.start = s.position;
    }
    if s.used < 4 {
        let n = input.len().min(4 - s.used as usize);
        for b in &input[..n] {
            s.size = (s.size << 8) | u32::from(*b);
        }
        out.consumed = n as u32;
        if s.used + out.consumed == 4 && !(5..=MAX_BODY).contains(&s.size) {
            return false;
        }
    } else {
        out.size = s.size;
        out.offset = s.used - 4;
        out.consumed = (s.size - out.offset).min(input.len() as u32);
        for (i, b) in input[..out.consumed as usize]
            .iter()
            .take(5usize.saturating_sub(out.offset as usize))
            .enumerate()
        {
            if out.offset == 0 && i == 0 {
                s.kind = u32::from(*b);
            } else {
                s.id = (s.id << 8) | u32::from(*b);
            }
        }
        if out.offset + out.consumed >= 5 {
            match s.match_reply(s.kind as u8, s.id, s.size) {
                Some(Reply::Version) => (),
                Some(Reply::Request(slot, _)) => out.id = slot.id,
                None => return false,
            }
        }
    }
    s.used += out.consumed;
    // A partial header can only advance a unique request already committed
    // when this frame started. Never refresh unrelated concurrent requests.
    if s.phase == 2 && s.used < 9 {
        // Each missing length byte can still take any value from 0 to 255.
        let shift = 8 * 4u32.saturating_sub(s.used);
        let low = s.size << shift;
        let high = low | ((1 << shift) - 1);
        let mut candidates = s.slots.iter().filter(|r| {
            r.id != 0
                && r.floor <= s.start
                && possible_reply(r, low, high, (s.used >= 5).then_some(s.kind as u8)).is_some()
                && (s.used <= 5 || r.id >> (8 * (9 - s.used)) == s.id)
        });
        if let Some(only) = candidates.next() {
            if candidates.next().is_none() {
                out.id = only.id;
            }
        }
    }
    s.position += u64::from(out.consumed);
    if s.used == 4 + s.size {
        s.used = 0;
        s.size = 0;
        s.id = 0;
        out.complete = 1;
    }
    true
}

fn finish(s: &mut Session, frame: &[u8]) -> i32 {
    if frame.len() < 5 {
        return INVALID;
    }
    let id = u32::from_be_bytes(frame[1..5].try_into().unwrap());
    let Some(reply) = s.match_reply(frame[0], id, frame.len() as u32) else {
        return INVALID;
    };
    let mut fields = &frame[5..];
    let Reply::Request(slot, response) = reply else {
        if id != 3 {
            return WRONG_VERSION;
        }
        let mut result = VERSION;
        while !fields.is_empty() {
            match (field(&mut fields), field(&mut fields)) {
                (Some(b"posix-rename@openssh.com"), Some(b"1")) => result = REPLACE,
                (Some(_), Some(_)) => (),
                _ => return INVALID,
            }
        }
        s.phase = 2;
        return result;
    };
    // A valid header consumes the request even if the body proves malformed.
    let read_limit = std::mem::take(slot).read_limit;
    match frame[0] {
        STATUS if fields.len() >= 4 => {
            let status = u32::from_be_bytes(fields[..4].try_into().unwrap());
            fields = &fields[4..];
            if field(&mut fields).is_none() || field(&mut fields).is_none() || !fields.is_empty() {
                return INVALID;
            }
            match status {
                0 if response == Response::Status => OK,
                1 if matches!(response, Response::Data | Response::Directory) => EOF,
                2 => MISSING,
                3 => DENIED,
                8 => UNSUPPORTED,
                0 | 1 => INVALID,
                _ => ERROR,
            }
        }
        STATUS => INVALID,
        _ if !super::sftp_reply::valid_reply(response, read_limit, fields) => INVALID,
        _ if response == Response::Handle => HANDLE,
        _ => PAYLOAD,
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_sftp_feed(
    s: &mut Session,
    bytes: *const u8,
    n: usize,
    out: &mut Step,
) -> i32 {
    if bytes.is_null() || n > u32::MAX as usize {
        return 0;
    }
    feed(s, slice::from_raw_parts(bytes, n), out) as i32
}
#[no_mangle]
pub unsafe extern "C" fn tc_sftp_finish(s: &mut Session, bytes: *const u8, n: usize) -> i32 {
    if bytes.is_null() || n > MAX_BODY as usize {
        return INVALID;
    }
    finish(s, slice::from_raw_parts(bytes, n))
}

#[cfg(test)]
pub(crate) mod test_commands {
    // SftpCommand values at the adapter boundary, independent of the v3 wire types.
    pub(crate) const RESOLVE: i32 = 1;
    pub(crate) const STAT: i32 = 2;
    pub(crate) const OPEN_DIRECTORY: i32 = 3;
    pub(crate) const READ_DIRECTORY: i32 = 4;
    pub(crate) const OPEN_READ: i32 = 5;
    pub(crate) const GET_ATTRIBUTES: i32 = 7;
    pub(crate) const READ: i32 = 8;
    pub(crate) const WRITE: i32 = 9;
    pub(crate) const CREATE_DIRECTORY: i32 = 12;
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::test_commands::*;

    fn begin(session: &mut Session, command: i32) -> u32 {
        let read_limit = if command == READ { 32_768 } else { 0 };
        let id = tc_sftp_begin(session, command, read_limit);
        assert_ne!(id, 0);
        id
    }

    fn ready() -> Session {
        let mut s = Session::default();
        assert_eq!(tc_sftp_commit(&mut s, 0, 0), 1);
        assert_eq!(finish(&mut s, &[2, 0, 0, 0, 3]), VERSION);
        s
    }

    #[test]
    fn reads_and_writes_share_eight_slots_independent_of_both_control_slots() {
        let mut s = ready();
        assert_eq!(tc_sftp_begin(&mut s, WRITE, 1), 0);
        for id in 1..=8 {
            assert_eq!(begin(&mut s, if id % 2 == 0 { WRITE } else { READ }), id);
        }
        assert_eq!(tc_sftp_begin(&mut s, READ, 1), 0);
        assert_eq!(tc_sftp_begin(&mut s, WRITE, 0), 0);
        begin(&mut s, READ_DIRECTORY);
        begin(&mut s, CREATE_DIRECTORY);
        assert_eq!(tc_sftp_begin(&mut s, STAT, 0), 0);
        tc_sftp_retire(&mut s, 2);
        assert_ne!(tc_sftp_begin(&mut s, READ, 1), 0);
    }

    #[test]
    fn only_reads_carry_a_limit_and_invalid_data_never_completes_readdir() {
        let finish = |s: &mut Session, bytes: &[u8]| unsafe {
            tc_sftp_finish(s, bytes.as_ptr(), bytes.len())
        };
        let mut s = ready();
        assert_eq!(tc_sftp_begin(&mut s, 0, 0), 0);
        assert_eq!(tc_sftp_begin(&mut s, READ_DIRECTORY, 4), 0);
        assert_eq!(tc_sftp_begin(&mut s, READ, 0), 0);
        assert_eq!(tc_sftp_begin(&mut s, READ, 32769), 0);
        let directory = begin(&mut s, READ_DIRECTORY);
        let read = tc_sftp_begin(&mut s, READ, 4);
        assert_eq!((directory, read), (1, 2));
        assert_eq!(tc_sftp_commit(&mut s, directory, 0), 1);
        let data = b"g\0\0\0\x02\0\0\0\x04data";
        assert_eq!(finish(&mut s, data), INVALID);
        assert_eq!(tc_sftp_commit(&mut s, read, 0), 1);
        for invalid in [
            b"g\0\0\0\x02\0\0\0\x05data!".as_slice(),
            b"g\0\0\0\x02\0\0\0\0",
            b"g\0\0\0\x03\0\0\0\x04data",
        ] {
            assert_eq!(finish(&mut s, invalid), INVALID);
        }
        assert_eq!(finish(&mut s, data), PAYLOAD);
        assert_eq!(finish(&mut s, data), INVALID);
        // The header fits this READ, so even a bad inner length retires it.
        let next = tc_sftp_begin(&mut s, READ, 4);
        assert_eq!(next, 3);
        assert_eq!(tc_sftp_commit(&mut s, next, 0), 1);
        assert_eq!(finish(&mut s, b"g\0\0\0\x03\0\0\0\x03data"), INVALID);
        assert_eq!(finish(&mut s, b"g\0\0\0\x03\0\0\0\x04data"), INVALID);
        let mut eof = [0; 17];
        eof[0] = STATUS;
        eof[4] = 1;
        eof[8] = 1;
        assert_eq!(finish(&mut s, &eof), EOF);
    }

    #[test]
    fn impossible_empty_name_header_cannot_refresh_a_directory_request() {
        let mut s = ready();
        let id = begin(&mut s, READ_DIRECTORY);
        assert_eq!(tc_sftp_commit(&mut s, id, 0), 1);
        let mut step = Step::default();
        // 21 bytes would leave no space for a single nonempty filename.
        let size = 21_u32.to_be_bytes();
        assert_eq!(unsafe { tc_sftp_feed(&mut s, size.as_ptr(), size.len(), &mut step) }, 1);
        assert_eq!(step.id, id); // A STATUS is still possible.
        assert_eq!(unsafe { tc_sftp_feed(&mut s, &104, 1, &mut step) }, 1);
        assert_eq!(step.id, 0);
    }

    #[test]
    fn version_must_follow_init_and_never_matches_a_numbered_request() {
        let mut session = Session::default();
        let complete = |s: &mut Session, bytes: &[u8]| unsafe {
            tc_sftp_finish(s, bytes.as_ptr(), bytes.len())
        };
        let version = b"\x02\0\0\0\x03\0\0\0\x18posix-rename@openssh.com\0\0\0\x011";
        assert_eq!(complete(&mut session, version), INVALID);
        assert_eq!(tc_sftp_commit(&mut session, 0, 0), 1);
        assert_eq!(complete(&mut session, &[2, 0, 0, 0, 4]), WRONG_VERSION);
        assert_eq!(complete(&mut session, &version[..version.len() - 1]), INVALID);
        assert_eq!(complete(&mut session, version), REPLACE);
        assert_eq!(complete(&mut session, version), INVALID);
    }

    #[test]
    fn cancellation_after_the_last_fragment_cannot_retire_the_replacement_read() {
        let mut session = ready();
        let cancelled = tc_sftp_begin(&mut session, READ, 4);
        assert_eq!(cancelled, 1);
        assert_eq!(tc_sftp_commit(&mut session, cancelled, 0), 1);
        let mut body = *b"g\0\0\0\x01\0\0\0\x04data";
        let mut step = Step::default();
        for bytes in [&[0, 0, 0, 13][..], &body] {
            assert_eq!(unsafe {
                tc_sftp_feed(&mut session, bytes.as_ptr(), bytes.len(), &mut step)
            }, 1);
        }
        assert_eq!((step.id, step.complete), (cancelled, 1));
        tc_sftp_retire(&mut session, cancelled);
        let replacement = tc_sftp_begin(&mut session, READ, 4);
        assert_eq!(replacement, 2);
        assert_eq!(tc_sftp_commit(&mut session, replacement, 0), 1);
        let mut complete = |bytes: &[u8]| unsafe {
            tc_sftp_finish(&mut session, bytes.as_ptr(), bytes.len())
        };
        assert_eq!(complete(&body), INVALID);
        body[4] = replacement as u8;
        assert_eq!(complete(&body), PAYLOAD);
        assert_eq!(complete(&body), INVALID);
    }

    #[test]
    fn readdir_and_read_complete_in_reverse_order_at_every_split() {
        let frames = b"\0\0\0\x0dg\0\0\0\x02\0\0\0\x04data\0\0\0\x16h\0\0\0\x01\0\0\0\x01\0\0\0\x01z\0\0\0\0\0\0\0\0";
        for split in 0..=frames.len() {
            let mut session = ready();
            for (command, limit, id) in [(READ_DIRECTORY, 0, 1), (READ, 4, 2)] {
                assert_eq!(tc_sftp_begin(&mut session, command, limit), id);
                assert_eq!(tc_sftp_commit(&mut session, id, 0), 1);
            }
            let mut results = Vec::new();
            let mut body = Vec::new();
            for mut bytes in [&frames[..split], &frames[split..]] {
                while !bytes.is_empty() {
                    let mut step = Step::default();
                    assert_eq!(unsafe {
                        tc_sftp_feed(&mut session, bytes.as_ptr(), bytes.len(), &mut step)
                    }, 1);
                    let (part, rest) = bytes.split_at(step.consumed as usize);
                    if step.size != 0 {
                        assert_eq!(step.offset as usize, body.len());
                        body.extend_from_slice(part);
                    }
                    if step.complete != 0 {
                        assert_eq!(body, if results.is_empty() { &frames[4..17] } else { &frames[21..] });
                        let result = unsafe { tc_sftp_finish(&mut session, body.as_ptr(), body.len()) };
                        results.push((step.id, result));
                        body.clear();
                    }
                    bytes = rest;
                }
            }
            assert_eq!(results, [(2, PAYLOAD), (1, PAYLOAD)]);
        }
    }

    #[test]
    fn one_byte_fragments_and_coalesced_frames_preserve_ids_and_offsets() {
        let mut s = ready();
        let mut stream = Vec::new();
        for _ in 0..2 {
            let id = begin(&mut s, READ);
            assert_eq!(tc_sftp_commit(&mut s, id, 0), 1);
            stream.extend_from_slice(&[0, 0, 0, 10, 103, 0, 0, 0, id as u8, 0, 0, 0, 1, 42]);
        }
        let mut body = [0; 10];
        let mut count = 0;
        let mut remaining = &stream[..];
        while !remaining.is_empty() {
            let mut step = Step::default();
            let n = if count == 0 { 1 } else { remaining.len() };
            assert!(feed(&mut s, &remaining[..n], &mut step));
            let used = step.consumed as usize;
            if step.size != 0 {
                let start = step.offset as usize;
                body[start..start + used].copy_from_slice(&remaining[..used]);
            }
            if step.complete != 0 {
                count += 1;
                assert_eq!(step.id, count);
                assert_eq!(finish(&mut s, &body), PAYLOAD);
            }
            remaining = &remaining[used..];
        }
        assert_eq!(count, 2);
    }

    #[test]
    fn matches_reordered_replies_once_and_checks_eof_by_operation() {
        let mut s = ready();
        let read = begin(&mut s, READ);
        let mkdir = begin(&mut s, CREATE_DIRECTORY);
        assert_eq!((read, mkdir), (1, 2));
        assert_eq!(tc_sftp_commit(&mut s, read, 0), 1);
        assert_eq!(tc_sftp_commit(&mut s, mkdir, 0), 1);
        let mut status = [0; 17];
        status[0] = 101;
        status[4] = 2;
        assert_eq!(finish(&mut s, &status), OK);
        assert_eq!(finish(&mut s, &status), INVALID);
        status[4] = 1;
        status[8] = 1;
        assert_eq!(finish(&mut s, &status), EOF);
    }

    #[test]
    fn fragmented_header_progress_belongs_only_to_an_eligible_request() {
        let mut s = ready();
        let first = begin(&mut s, CREATE_DIRECTORY);
        let second = begin(&mut s, CREATE_DIRECTORY);
        tc_sftp_commit(&mut s, first, 0);
        let mut step = Step::default();
        for byte in [0, 0, 0, 17, STATUS, 0, 0, 0, 1] {
            assert!(feed(&mut s, &[byte], &mut step));
            assert_eq!(step.id, first);
            tc_sftp_commit(&mut s, second, 1);
        }
        assert!(feed(&mut s, &[0; 12], &mut step));
        // Both IDs are still pending until the caller completes the first reply.
        assert!(feed(&mut s, &[0], &mut step));
        assert_eq!(step.id, 0);
    }

    #[test]
    fn reply_length_excludes_read_before_the_type_arrives() {
        for (size, unique) in [(32777_u32, false), (32778, true), (57789, true)] {
            let mut s = ready();
            let read = begin(&mut s, READ);
            let list = begin(&mut s, READ_DIRECTORY);
            tc_sftp_commit(&mut s, read, 0);
            tc_sftp_commit(&mut s, list, 0);
            let mut step = Step::default();
            assert!(feed(&mut s, &size.to_be_bytes(), &mut step));
            assert_eq!(step.id, if unique { list } else { 0 });
        }
    }

    #[test]
    fn length_bounds_identify_short_data_and_large_directory_before_type() {
        for (prefix, expected_id) in [
            (&[0, 0, 0, 13][..], 1),
            (&[0, 1][..], 2),
            (&[0, 1, 86][..], 2),
            (&[0, 0, 0, 17][..], 0),
            (&[0, 0, 0, 9][..], 0),
        ] {
            let mut s = ready();
            for command in [READ, READ_DIRECTORY] {
                let id = begin(&mut s, command);
                tc_sftp_commit(&mut s, id, 0);
            }
            let mut step = Step::default();
            assert!(feed(&mut s, prefix, &mut step));
            assert_eq!(step.id, expected_id);
        }
    }

    #[test]
    fn only_directory_progress_is_possible_above_the_file_status_cap_for_short_reads_and_writes() {
        for (command, limit) in [(READ, 4), (WRITE, 0)] {
            for (size, expected_id) in [(4096_u32, 0), (4097, 2), (8489, 2)] {
                let mut s = ready();
                let file = tc_sftp_begin(&mut s, command, limit);
                let list = begin(&mut s, READ_DIRECTORY);
                assert_eq!(tc_sftp_commit(&mut s, file, 0), 1);
                assert_eq!(tc_sftp_commit(&mut s, list, 0), 1);
                let mut step = Step::default();
                let prefix = size.to_be_bytes();
                assert_eq!(unsafe { tc_sftp_feed(&mut s, prefix.as_ptr(), prefix.len(), &mut step) }, 1);
                assert_eq!(step.id, expected_id);
            }
        }
    }

    #[test]
    fn read_progress_excludes_impossible_attribute_lengths() {
        for size in 10u32..=21 {
            let mut s = ready();
            for command in [READ, STAT] {
                let id = begin(&mut s, command);
                tc_sftp_commit(&mut s, id, 0);
            }
            let mut step = Step::default();
            assert!(feed(&mut s, &size.to_be_bytes(), &mut step));
            let unique = matches!(size, 10..=12 | 14..=16);
            assert_eq!(step.id, u32::from(unique), "size {size}");
        }
    }

    #[test]
    fn minimal_attrs_length_excludes_empty_data_and_name() {
        for command in [READ, READ_DIRECTORY] {
            let mut s = ready();
            let other = begin(&mut s, command);
            let stat = begin(&mut s, STAT);
            tc_sftp_commit(&mut s, other, 0);
            tc_sftp_commit(&mut s, stat, 0);
            let mut step = Step::default();
            assert!(feed(&mut s, &9u32.to_be_bytes(), &mut step));
            assert_eq!(step.id, stat, "command {command}");
        }
    }

    #[test]
    fn response_kind_distinguishes_read_from_stat_before_the_id_arrives() {
        let mut s = ready();
        let read = begin(&mut s, READ);
        let stat = begin(&mut s, STAT);
        tc_sftp_commit(&mut s, read, 0);
        tc_sftp_commit(&mut s, stat, 0);
        let mut step = Step::default();
        assert!(feed(&mut s, &[0, 0, 0, 13], &mut step));
        assert_eq!(step.id, 0);
        assert!(feed(&mut s, &[103], &mut step));
        assert_eq!(step.id, read);
        assert!(feed(
            &mut s,
            &[0, 0, 0, 1, 0, 0, 0, 4, 1, 2, 3, 4],
            &mut step
        ));
        assert_eq!(step.complete, 1);
        assert!(feed(&mut s, &[0, 0, 0, 17], &mut step));
        assert!(feed(&mut s, &[STATUS], &mut step));
        assert_eq!(step.id, 0);
    }

    #[test]
    fn first_prefix_byte_precedes_commit_even_if_reply_header_arrives_later() {
        let mut s = ready();
        let id = begin(&mut s, READ);
        let mut step = Step::default();
        assert!(feed(&mut s, &[0], &mut step));
        assert_eq!(tc_sftp_commit(&mut s, id, 1), 1);
        assert!(feed(&mut s, &[0, 0, 9], &mut step));
        assert!(!feed(&mut s, &[103, 0, 0, 0, 1], &mut step));
    }
}
