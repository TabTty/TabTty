//! SFTP v3 stream and request ledger. Positions count channel DATA bytes,
//! including the length prefix. No borrowed payload survives a call.
use super::sftp_request::{operation, MAX_BODY};
use super::sftp_reply::{self, ReplyHeader, Response, INVALID};
use std::slice;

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

enum Reply<'a> {
    Version,
    Request(&'a mut Slot, Response),
}

impl Session {
    fn partial_header(&self) -> ReplyHeader {
        // Each missing length byte can still take any value from 0 to 255.
        let shift = 8 * 4u32.saturating_sub(self.used);
        let low = self.size << shift;
        ReplyHeader {
            low,
            high: low | ((1 << shift) - 1),
            kind: (self.used >= 5).then_some(self.kind as u8),
        }
    }

    // The adapter may cancel a request between the last feed and completion.
    // Borrow the matching slot only for the duration of the current call.
    fn matching_request(
        &mut self,
        header: ReplyHeader,
        id: u32,
        id_bytes: u32,
    ) -> Option<(&mut Slot, Response)> {
        let mut candidates = self.slots.iter_mut().filter_map(|slot| {
            if slot.id == 0 || slot.floor > self.start {
                return None;
            }
            if id_bytes != 0 && slot.id >> (8 * (4 - id_bytes)) != id {
                return None;
            }
            let op = operation(i32::from(slot.command))?;
            op.possible_reply(slot.read_limit, header).then_some((slot, op.response))
        });
        let first = candidates.next()?;
        // A complete ID is unique by registration. A prefix may still be ambiguous.
        (id_bytes == 4 || candidates.next().is_none()).then_some(first)
    }

    fn match_reply(&mut self, kind: u8, id: u32, size: u32) -> Option<Reply<'_>> {
        if self.phase != 2 {
            return (self.phase == 1 && kind == sftp_reply::FXP_VERSION && self.start >= self.version_floor)
                .then_some(Reply::Version);
        }
        let header = ReplyHeader { low: size, high: size, kind: Some(kind) };
        let (slot, response) = self.matching_request(header, id, 4)?;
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
        let id_bytes = s.used.saturating_sub(5);
        if let Some((slot, _)) = s.matching_request(s.partial_header(), s.id, id_bytes) {
            out.id = slot.id;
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
    let fields = &frame[5..];
    match reply {
        Reply::Version => {
            let result = sftp_reply::version(id, fields);
            if result > 0 {
                s.phase = 2;
            }
            result
        }
        Reply::Request(slot, response) => {
            // A valid header consumes the request even if the body proves malformed.
            *slot = Slot::default();
            response.complete(frame[0], fields)
        }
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
pub(crate) mod test_replies {
    // SFTP v3 STATUS frame and status codes.
    pub(crate) const STATUS: u8 = 101;
    pub(crate) const FX_OK: u8 = 0;
    pub(crate) const FX_EOF: u8 = 1;
    pub(crate) const FX_NO_SUCH_FILE: u8 = 2;
    pub(crate) const FX_PERMISSION_DENIED: u8 = 3;
    pub(crate) const FX_OP_UNSUPPORTED: u8 = 8;
    pub(crate) const UNKNOWN_STATUS: u8 = 42;

    // NativeSftp.Result and the adapter's invalid-reply sentinel.
    pub(crate) const INVALID: i32 = -1;
    pub(crate) const OK: i32 = 3;
    pub(crate) const EOF: i32 = 4;
    pub(crate) const MISSING: i32 = 7;
    pub(crate) const DENIED: i32 = 8;
    pub(crate) const UNSUPPORTED: i32 = 9;
    pub(crate) const ERROR: i32 = 10;
}

#[cfg(test)]
pub(crate) mod test_session {
    use super::*;

    pub(crate) fn ready() -> Session {
        let mut session = Session::default();
        assert_eq!(tc_sftp_commit(&mut session, 0, 0), 1);
        assert_eq!(complete(&mut session, &[2, 0, 0, 0, 3]), 1);
        session
    }

    #[track_caller]
    pub(crate) fn request(session: &mut Session, command: i32, limit: u16, id: u32) {
        assert_eq!(tc_sftp_begin(session, command, limit), id);
        assert_eq!(tc_sftp_commit(session, id, 0), 1);
    }

    #[track_caller]
    pub(crate) fn receive(session: &mut Session, bytes: &[u8]) -> Step {
        let mut step = Step::default();
        assert_eq!(unsafe { tc_sftp_feed(session, bytes.as_ptr(), bytes.len(), &mut step) }, 1);
        assert!((1..=bytes.len()).contains(&(step.consumed as usize)));
        step
    }

    pub(crate) fn complete(session: &mut Session, frame: &[u8]) -> i32 {
        unsafe { tc_sftp_finish(session, frame.as_ptr(), frame.len()) }
    }
}

#[cfg(test)]
mod tests {
    use super::test_commands::*;
    use super::test_replies::{EOF, FX_EOF, FX_OK, INVALID, OK, STATUS};
    use super::test_session::*;
    use super::{tc_sftp_begin, tc_sftp_commit, tc_sftp_feed, tc_sftp_retire, Session, Step};

    const WRONG_VERSION: i32 = -2;
    const REPLACE: i32 = 2;
    const PAYLOAD: i32 = 6;

    #[test]
    fn reads_and_writes_share_eight_slots_independent_of_both_control_slots() {
        for committed in [false, true] {
            let mut s = ready();
            assert_eq!(tc_sftp_begin(&mut s, WRITE, 1), 0);
            for id in 1..=8 {
                let (command, limit) = if id % 2 == 0 { (WRITE, 0) } else { (READ, 32_768) };
                assert_eq!(tc_sftp_begin(&mut s, command, limit), id);
                if committed {
                    assert_eq!(tc_sftp_commit(&mut s, id, 0), 1);
                }
            }
            assert_eq!(tc_sftp_begin(&mut s, READ, 1), 0);
            assert_eq!(tc_sftp_begin(&mut s, WRITE, 0), 0);
            assert_ne!(tc_sftp_begin(&mut s, READ_DIRECTORY, 0), 0);
            assert_ne!(tc_sftp_begin(&mut s, CREATE_DIRECTORY, 0), 0);
            assert_eq!(tc_sftp_begin(&mut s, STAT, 0), 0);
            tc_sftp_retire(&mut s, 2);
            assert_eq!(tc_sftp_commit(&mut s, 2, 0), 0);
            assert_ne!(tc_sftp_begin(&mut s, READ, 1), 0);
            assert_eq!(tc_sftp_begin(&mut s, WRITE, 0), 0);
        }
    }

    #[test]
    fn only_reads_carry_a_limit_and_invalid_data_never_completes_readdir() {
        let mut s = ready();
        assert_eq!(tc_sftp_begin(&mut s, 0, 0), 0);
        assert_eq!(tc_sftp_begin(&mut s, READ_DIRECTORY, 4), 0);
        assert_eq!(tc_sftp_begin(&mut s, READ, 0), 0);
        assert_eq!(tc_sftp_begin(&mut s, READ, 32769), 0);
        request(&mut s, READ_DIRECTORY, 0, 1);
        let read = tc_sftp_begin(&mut s, READ, 4);
        assert_eq!(read, 2);
        let data = b"g\0\0\0\x02\0\0\0\x04data";
        assert_eq!(complete(&mut s, data), INVALID);
        assert_eq!(tc_sftp_commit(&mut s, read, 0), 1);
        for invalid in [
            b"g\0\0\0\x02\0\0\0\x05data!".as_slice(),
            b"g\0\0\0\x02\0\0\0\0",
            b"g\0\0\0\x03\0\0\0\x04data",
        ] {
            assert_eq!(complete(&mut s, invalid), INVALID);
        }
        assert_eq!(complete(&mut s, data), PAYLOAD);
        assert_eq!(complete(&mut s, data), INVALID);
        // The header fits this READ, so even a bad inner length retires it.
        request(&mut s, READ, 4, 3);
        assert_eq!(complete(&mut s, b"g\0\0\0\x03\0\0\0\x03data"), INVALID);
        assert_eq!(complete(&mut s, b"g\0\0\0\x03\0\0\0\x04data"), INVALID);
        let mut eof = [0; 17];
        eof[0] = STATUS;
        eof[4] = 1;
        eof[8] = FX_EOF;
        assert_eq!(complete(&mut s, &eof), EOF);
    }

    #[test]
    fn impossible_empty_name_header_cannot_refresh_a_directory_request() {
        let mut s = ready();
        request(&mut s, READ_DIRECTORY, 0, 1);
        // A 21-byte body can hold STATUS but not a single nonempty name.
        assert_eq!(receive(&mut s, &[0, 0, 0, 21]).id, 1);
        assert_eq!(receive(&mut s, &[104]).id, 0);
    }

    #[test]
    fn version_must_follow_init_and_never_matches_a_numbered_request() {
        let mut session = Session::default();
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
        request(&mut session, READ, 4, 1);
        let body = b"g\0\0\0\x01\0\0\0\x04data";
        receive(&mut session, &[0, 0, 0, 13]);
        receive(&mut session, &body[..12]);
        let step = receive(&mut session, &body[12..]);
        assert_eq!((step.id, step.complete), (1, 1));
        tc_sftp_retire(&mut session, 1);
        request(&mut session, READ, 4, 2);
        assert_eq!(complete(&mut session, body), INVALID);
        let replacement = b"g\0\0\0\x02\0\0\0\x04data";
        assert_eq!(complete(&mut session, replacement), PAYLOAD);
        assert_eq!(complete(&mut session, replacement), INVALID);
    }

    #[test]
    fn readdir_and_read_complete_in_both_orders_at_every_split() {
        let mut data = vec![103, 0, 0, 0, 2, 0, 0, 128, 0];
        data.resize(32_777, 0x55);
        let mut names = vec![104, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0x7f, 0xf5];
        names.resize(32_770, b'z');
        names.extend_from_slice(&[0; 8]);
        assert_eq!(names.len(), 32_778);
        check_splits([&data, &names], 32_768);
        check_splits([&names, &data], 32_768);
        let data = b"g\0\0\0\x02\0\0\0\x04data";
        let names = b"h\0\0\0\x01\0\0\0\x01\0\0\0\x01z\0\0\0\0\0\0\0\0";
        check_splits([data, names], 4);
        check_splits([names, data], 4);
    }

    fn check_splits(replies: [&[u8]; 2], limit: u16) {
        let mut frames = Vec::new();
        for body in replies {
            frames.extend_from_slice(&(body.len() as u32).to_be_bytes());
            frames.extend_from_slice(body);
        }
        let mut body = Vec::new();
        for split in 0..=frames.len() {
            let mut session = ready();
            request(&mut session, READ_DIRECTORY, 0, 1);
            request(&mut session, READ, limit, 2);
            let mut completed = 0;
            for mut bytes in [&frames[..split], &frames[split..]] {
                while !bytes.is_empty() {
                    let step = receive(&mut session, bytes);
                    let (part, rest) = bytes.split_at(step.consumed as usize);
                    let expected = replies[completed];
                    if step.size != 0 {
                        assert_eq!(step.size as usize, expected.len());
                        let id = u32::from_be_bytes(expected[1..5].try_into().unwrap());
                        assert_eq!(step.id, id, "split {split}");
                        assert_eq!(step.offset as usize, body.len());
                        body.extend_from_slice(part);
                    }
                    if step.complete != 0 {
                        assert!(body == expected, "wrong body at split {split}");
                        let result = complete(&mut session, &body);
                        assert_eq!(result, PAYLOAD, "split {split}");
                        completed += 1;
                        body.clear();
                    }
                    bytes = rest;
                }
            }
            assert_eq!(completed, 2, "split {split}");
        }
    }

    #[test]
    fn one_byte_fragments_and_coalesced_frames_preserve_ids_and_offsets() {
        let mut s = ready();
        let mut stream = Vec::new();
        for id in 1..=2 {
            request(&mut s, READ, 32_768, id);
            stream.extend_from_slice(&[0, 0, 0, 10, 103]);
            stream.extend_from_slice(&id.to_be_bytes());
            stream.extend_from_slice(&[0, 0, 0, 1, 42]);
        }
        let mut body = [0; 10];
        let mut count = 0;
        let mut remaining = &stream[..];
        while !remaining.is_empty() {
            let n = if count == 0 { 1 } else { remaining.len() };
            let step = receive(&mut s, &remaining[..n]);
            let used = step.consumed as usize;
            if step.size != 0 {
                let start = step.offset as usize;
                body[start..start + used].copy_from_slice(&remaining[..used]);
            }
            if step.complete != 0 {
                count += 1;
                assert_eq!(step.id, count);
                assert_eq!(complete(&mut s, &body), PAYLOAD);
            }
            remaining = &remaining[used..];
        }
        assert_eq!(count, 2);
    }

    #[test]
    fn third_id_byte_distinguishes_reads_with_the_same_low_byte() {
        let mut s = ready();
        request(&mut s, READ, 1, 1);
        for id in 2..=256 {
            assert_eq!(tc_sftp_begin(&mut s, READ, 1), id);
            tc_sftp_retire(&mut s, id);
        }
        request(&mut s, READ, 1, 257);

        let high = [103, 0, 0, 1, 1, 0, 0, 0, 1, 42];
        assert_eq!(receive(&mut s, &[0, 0, 0, 10]).id, 0);
        assert_eq!(receive(&mut s, &high[..3]).id, 0);
        let prefix = receive(&mut s, &high[3..4]);
        assert_eq!((prefix.id, prefix.offset, prefix.complete), (257, 3, 0));
        let end = receive(&mut s, &high[4..]);
        assert_eq!((end.id, end.offset, end.complete), (257, 4, 1));
        assert_eq!(complete(&mut s, &high), PAYLOAD);
        assert_eq!(complete(&mut s, &high), INVALID);

        let low = [103, 0, 0, 0, 1, 0, 0, 0, 1, 43];
        assert_eq!(receive(&mut s, &[0, 0, 0, 10]).id, 1);
        let end = receive(&mut s, &low);
        assert_eq!((end.id, end.complete), (1, 1));
        assert_eq!(complete(&mut s, &low), PAYLOAD);
        assert_eq!(complete(&mut s, &low), INVALID);
    }

    #[test]
    fn matches_reordered_replies_once_and_checks_eof_by_operation() {
        let mut s = ready();
        request(&mut s, READ, 32_768, 1);
        request(&mut s, CREATE_DIRECTORY, 0, 2);
        let mut status = [0; 17];
        status[0] = STATUS;
        status[4] = 2;
        status[8] = FX_OK;
        assert_eq!(complete(&mut s, &status), OK);
        assert_eq!(complete(&mut s, &status), INVALID);
        status[4] = 1;
        status[8] = FX_EOF;
        assert_eq!(complete(&mut s, &status), EOF);
    }

    #[test]
    fn fragmented_header_progress_belongs_only_to_an_eligible_request() {
        let mut s = ready();
        request(&mut s, CREATE_DIRECTORY, 0, 1);
        let second = tc_sftp_begin(&mut s, CREATE_DIRECTORY, 0);
        assert_eq!(second, 2);
        assert_eq!(receive(&mut s, &[0]).id, 1);
        assert_eq!(tc_sftp_commit(&mut s, second, 1), 1);
        // Repeating the commitment cannot move it back to this frame's start.
        assert_eq!(tc_sftp_commit(&mut s, second, 0), 0);
        for byte in [0, 0, 17, STATUS, 0, 0, 0, 1] {
            assert_eq!(receive(&mut s, &[byte]).id, 1);
        }
        let step = receive(&mut s, &[0; 12]);
        assert_eq!((step.id, step.complete), (1, 1));
        // Both IDs are still pending until the caller completes the first reply.
        assert_eq!(receive(&mut s, &[0]).id, 0);
    }

    #[test]
    fn partial_id_must_match_even_when_only_one_request_is_pending() {
        let mut s = ready();
        request(&mut s, READ, 4, 1);
        assert_eq!(receive(&mut s, &[0, 0, 0, 13]).id, 1);
        assert_eq!(receive(&mut s, &[103, 0, 0]).id, 1);
        assert_eq!(receive(&mut s, &[1]).id, 0);
    }

    #[test]
    fn length_bounds_identify_short_data_and_large_directory_before_type() {
        for (prefix, expected_id) in [
            (&[0, 0, 0, 13][..], 1),
            (&[0, 0, 128, 9][..], 0), // 32,777 bytes, either reply possible.
            (&[0, 0, 128, 10][..], 2),
            (&[0, 0, 225, 189][..], 2),
            (&[0, 1][..], 2),
            (&[0, 1, 86][..], 2),
            (&[0, 0, 0, 17][..], 0),
            (&[0, 0, 0, 9][..], 0),
        ] {
            let mut s = ready();
            request(&mut s, READ, 32_768, 1);
            request(&mut s, READ_DIRECTORY, 0, 2);
            assert_eq!(receive(&mut s, prefix).id, expected_id);
        }
    }

    #[test]
    fn only_directory_progress_is_possible_above_the_file_status_cap_for_short_reads_and_writes() {
        for (command, limit) in [(READ, 4), (WRITE, 0)] {
            for (size, expected_id) in [(4096_u32, 0), (4097, 2), (8489, 2)] {
                let mut s = ready();
                request(&mut s, command, limit, 1);
                request(&mut s, READ_DIRECTORY, 0, 2);
                assert_eq!(receive(&mut s, &size.to_be_bytes()).id, expected_id);
            }
        }
    }

    #[test]
    fn oversized_headers_leave_the_matching_request_available_at_its_limit() {
        let mut s = ready();
        request(&mut s, OPEN_READ, 0, 1);
        // HANDLE containing a 257-byte string, then exactly 256 bytes.
        let mut handle = vec![102, 0, 0, 0, 1, 0, 0, 1, 1];
        handle.resize(266, b'h');
        assert_eq!(complete(&mut s, &handle), INVALID);
        handle.pop();
        handle[8] = 0;
        assert_eq!(complete(&mut s, &handle), 5);

        request(&mut s, WRITE, 0, 2);
        // STATUS with an empty message and a language tag filling the rest.
        let mut status = vec![101, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 15, 240];
        status.resize(4097, b'a');
        assert_eq!(complete(&mut s, &status), INVALID);
        status.pop();
        status[16] = 239;
        assert_eq!(complete(&mut s, &status), OK);
    }

    #[test]
    fn frame_prefix_accepts_at_most_256_kib() {
        for (prefix, result) in [([0, 4, 0, 0], 1), ([0, 4, 0, 1], 0)] {
            let mut s = ready();
            request(&mut s, READ_DIRECTORY, 0, 1);
            let mut step = Step::default();
            assert_eq!(unsafe { tc_sftp_feed(&mut s, prefix.as_ptr(), 4, &mut step) }, result);
        }
    }

    #[test]
    fn read_progress_excludes_impossible_attribute_lengths() {
        for size in 10u32..=21 {
            let mut s = ready();
            request(&mut s, READ, 32_768, 1);
            request(&mut s, STAT, 0, 2);
            let step = receive(&mut s, &size.to_be_bytes());
            let unique = matches!(size, 10..=12 | 14..=16);
            assert_eq!(step.id, u32::from(unique), "size {size}");
        }
    }

    #[test]
    fn minimal_attrs_length_excludes_empty_data_and_name() {
        for (command, limit) in [(READ, 32_768), (READ_DIRECTORY, 0)] {
            let mut s = ready();
            request(&mut s, command, limit, 1);
            request(&mut s, STAT, 0, 2);
            assert_eq!(receive(&mut s, &9u32.to_be_bytes()).id, 2, "command {command}");
        }
    }

    #[test]
    fn response_kind_distinguishes_read_from_stat_before_the_id_arrives() {
        let mut s = ready();
        request(&mut s, READ, 32_768, 1);
        request(&mut s, STAT, 0, 2);
        assert_eq!(receive(&mut s, &[0, 0, 0, 13]).id, 0);
        assert_eq!(receive(&mut s, &[103]).id, 1);
        let step = receive(&mut s, &[0, 0, 0, 1, 0, 0, 0, 4, 1, 2, 3, 4]);
        assert_eq!((step.id, step.complete), (1, 1));
        receive(&mut s, &[0, 0, 0, 17]);
        assert_eq!(receive(&mut s, &[STATUS]).id, 0);
    }

    #[test]
    fn first_prefix_byte_precedes_commit_even_if_reply_header_arrives_later() {
        let mut s = ready();
        let id = tc_sftp_begin(&mut s, READ, 4);
        assert_eq!(id, 1);
        assert_eq!(receive(&mut s, &[0]).id, 0);
        assert_eq!(tc_sftp_commit(&mut s, id, 1), 1);
        assert_eq!(receive(&mut s, &[0, 0, 13]).id, 0);
        let data = b"g\0\0\0\x01\0\0\0\x04data";
        let mut step = Step::default();
        assert_eq!(unsafe { tc_sftp_feed(&mut s, data.as_ptr(), data.len(), &mut step) }, 0);
        assert_eq!(complete(&mut s, data), INVALID);
    }
}
