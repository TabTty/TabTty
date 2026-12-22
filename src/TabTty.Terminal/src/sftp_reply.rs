//! SFTP v3 reply bodies. Name bytes are opaque and belong to the original frame.
use super::sftp_request::{Operation, MAX_BLOCK, MAX_BODY, MAX_HANDLE, MAX_PATH, POSIX_RENAME};
use super::{ssh_channel::number, ssh_transport::field};

// NativeSftp.Result
pub(super) const INVALID: i32 = -1;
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

pub(super) const FXP_VERSION: u8 = 2;
const STATUS: u8 = 101;
const FXP_HANDLE: u8 = 102;
const DATA: u8 = 103;
const NAME: u8 = 104;
const ATTRS: u8 = 105;

pub(super) fn version(number: u32, mut fields: &[u8]) -> i32 {
    if number != 3 {
        return WRONG_VERSION;
    }
    let mut result = VERSION;
    while !fields.is_empty() {
        match (field(&mut fields), field(&mut fields)) {
            (Some(POSIX_RENAME), Some(b"1")) => result = REPLACE,
            (Some(_), Some(_)) => (),
            _ => return INVALID,
        }
    }
    result
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Response {
    Status,
    Handle,
    Data,
    Directory,
    Path,
    Attributes,
}

// Inclusive bounds on the body length. A complete length prefix fixes
// both bounds even when the reply type has not arrived yet.
#[derive(Clone, Copy)]
pub(super) struct ReplyHeader {
    pub low: u32,
    pub high: u32,
    pub kind: Option<u8>,
}

impl Operation {
    // A possible header identifies a candidate, not a validated reply.
    pub(super) fn possible_reply(&self, read_limit: u16, header: ReplyHeader) -> bool {
        let fits = |min, max| header.low <= max && header.high >= min;
        let accepts = |wire| header.kind.is_none() || header.kind == Some(wire);
        // STATUS includes the status code and two length-prefixed strings.
        if accepts(STATUS) && fits(17, if self.file_data() { 4096 } else { MAX_BODY }) {
            return true;
        }
        match self.response {
            Response::Status => false,
            Response::Handle => accepts(FXP_HANDLE) && fits(9, 9 + MAX_HANDLE as u32),
            Response::Data => accepts(DATA) && fits(10, 9 + u32::from(read_limit)),
            // Count, one nonempty name, a long-name length and attribute flags.
            Response::Directory | Response::Path => accepts(NAME) && fits(22, MAX_BODY),
            // Fixed fields come in words. An extension needs a count and two string lengths.
            Response::Attributes => accepts(ATTRS) &&
                (fits(9, 9) || fits(13, 13) || fits(17, 17) || fits(21, MAX_BODY)),
        }
    }
}

impl Response {
    fn status(self, mut fields: &[u8]) -> Option<i32> {
        let code = number(&mut fields)?;
        field(&mut fields)?;
        field(&mut fields)?;
        if !fields.is_empty() {
            return None;
        }
        Some(match code {
            0 if self == Self::Status => OK,
            1 if matches!(self, Self::Data | Self::Directory) => EOF,
            2 => MISSING,
            3 => DENIED,
            8 => UNSUPPORTED,
            0 | 1 => INVALID,
            _ => ERROR,
        })
    }

    // The header matched this request, including the requested READ limit.
    pub(super) fn complete(self, kind: u8, fields: &[u8]) -> i32 {
        match kind {
            STATUS => self.status(fields).unwrap_or(INVALID),
            NAME if names(fields, self == Self::Path).is_some() => PAYLOAD,
            NAME => INVALID,
            _ if scalar(kind, fields).is_none() => INVALID,
            FXP_HANDLE => HANDLE,
            _ => PAYLOAD,
        }
    }
}

fn single_string(mut body: &[u8]) -> Option<&[u8]> {
    let bytes = field(&mut body)?;
    body.is_empty().then_some(bytes)
}

fn attributes(fields: &mut &[u8]) -> Option<Reply> {
    let mut reply = Reply {
        size: -1,
        accessed: -1,
        modified: -1,
        ..Reply::default()
    };
    let flags = number(fields)?;
    if flags & !0x8000000f != 0 {
        return None;
    }
    if flags & 1 != 0 {
        let length = ((number(fields)? as u64) << 32) | number(fields)? as u64;
        reply.size = i64::try_from(length).ok()?;
    }
    if flags & 2 != 0 {
        number(fields)?;
        number(fields)?;
    }
    if flags & 4 != 0 {
        reply.kind = match number(fields)? & 0xf000 {
            0 => 0,
            0x8000 => 1,
            0x4000 => 2,
            0xa000 => 3,
            _ => 4,
        };
    }
    if flags & 8 != 0 {
        reply.accessed = number(fields)? as i64;
        reply.modified = number(fields)? as i64;
    }
    if flags & 0x80000000 != 0 {
        let count = number(fields)? as usize;
        if count > fields.len() / 8 {
            return None;
        }
        for _ in 0..count {
            field(fields)?;
            field(fields)?;
        }
    }
    Some(reply)
}

fn name_count(fields: &mut &[u8]) -> Option<u32> {
    let count = number(fields)?;
    ((1..=50000).contains(&count) && count as usize <= fields.len() / 12).then_some(count)
}

fn name<'a>(fields: &mut &'a [u8]) -> Option<(&'a [u8], Reply)> {
    let value = field(fields)?;
    if value.is_empty() || value.len() > MAX_PATH || value.contains(&0) {
        return None;
    }
    field(fields)?; // Ignore the server's display-only long name.
    Some((value, attributes(fields)?))
}

fn names(mut fields: &[u8], resolve: bool) -> Option<()> {
    let count = name_count(&mut fields)?;
    if resolve && count != 1 {
        return None;
    }
    for _ in 0..count {
        let (bytes, _) = name(&mut fields)?;
        if !resolve && bytes.contains(&b'/') {
            return None;
        }
    }
    fields.is_empty().then_some(())
}

// Completion and subsequent views parse single values identically.
// A DATA string must occupy the entire body, so it cannot exceed a matched READ.
fn scalar(kind: u8, mut body: &[u8]) -> Option<Reply> {
    if kind == ATTRS {
        let attrs = attributes(&mut body)?;
        return body.is_empty().then_some(attrs);
    }
    let bytes = single_string(body)?;
    match kind {
        FXP_HANDLE if bytes.len() <= MAX_HANDLE => (),
        DATA if (1..=MAX_BLOCK).contains(&bytes.len()) => (),
        _ => return None,
    }
    Some(Reply {
        offset: 9,
        length: bytes.len() as u32,
        ..Reply::default()
    })
}

#[repr(C)]
#[derive(Default)]
pub struct Reply {
    offset: u32,
    length: u32,
    size: i64,
    accessed: i64,
    modified: i64,
    kind: u32,
    next: u32,
}

// A view borrows only offsets. The caller retains the same validated frame
// until it has copied the requested handle, data or original name bytes.
#[no_mangle]
pub unsafe extern "C" fn tc_sftp_reply_view(
    bytes: *const u8,
    size: usize,
    cursor: u32,
    output: &mut Reply,
) -> i32 {
    if bytes.is_null() || !(5..=MAX_BODY as usize).contains(&size) {
        return -1;
    }
    let frame = std::slice::from_raw_parts(bytes, size);
    let mut body = &frame[5..];
    match frame[0] {
        NAME => {
            let count = match name_count(&mut body) {
                Some(count) => count,
                None => return -1,
            };
            if cursor != 0 {
                if cursor < 9 || cursor as usize >= size {
                    return -1;
                }
                body = &frame[cursor as usize..];
            }
            match name(&mut body) {
                Some((value, mut row)) => {
                    row.offset = (value.as_ptr() as usize - frame.as_ptr() as usize) as u32;
                    row.length = value.len() as u32;
                    row.next = (size - body.len()) as u32;
                    *output = row;
                    count as i32
                }
                None => -1,
            }
        }
        kind if cursor == 0 => match scalar(kind, body) {
            Some(value) => {
                *output = value;
                1
            }
            None => -1,
        },
        _ => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::super::sftp::*;

    use super::super::sftp::test_commands::*;
    use super::super::sftp::test_replies::*;

    #[test]
    fn status_success_and_end_of_file_depend_on_the_original_request() {
        for (command, limit, ok, eof) in [
            (WRITE, 0, OK, INVALID), (CREATE_DIRECTORY, 0, OK, INVALID),
            (READ, 1, INVALID, EOF), (READ_DIRECTORY, 0, INVALID, EOF),
            (OPEN_READ, 0, INVALID, INVALID), (STAT, 0, INVALID, INVALID), (RESOLVE, 0, INVALID, INVALID),
        ] {
            let mut session = ready();
            for (code, result) in [
                (FX_OK, ok), (FX_EOF, eof),
                (FX_NO_SUCH_FILE, MISSING), (FX_PERMISSION_DENIED, DENIED),
                (FX_OP_UNSUPPORTED, UNSUPPORTED), (UNKNOWN_STATUS, ERROR),
            ] {
                let mut status = [0; 17];
                status[0] = STATUS;
                status[4] = request(&mut session, command, limit) as u8;
                status[8] = code;
                assert_eq!(complete(&mut session, &status), result, "command {command}, code {code}");
                assert_eq!(complete(&mut session, &status), INVALID);
            }
        }
    }

    #[test]
    fn fragmented_listing_preserves_non_utf8_names_and_skips_display_only_long_names() {
        let mut session = ready();
        assert_eq!(request(&mut session, READ_DIRECTORY, 0), 1);
        let mut frame =
            b"\x68\0\0\0\x01\0\0\0\x02\0\0\0\x02\xff\x80\0\0\0\x03tmp\0\0\0\x04\0\0\x40\0".to_vec();
        frame.extend_from_slice(b"\0\0\0\x01z\0\0\0\0\0\0\0\0");
        let mut step = Step::default();
        for b in (frame.len() as u32).to_be_bytes().iter().chain(&frame) {
            assert_eq!(unsafe { tc_sftp_feed(&mut session, b, 1, &mut step) }, 1);
        }
        assert_eq!(complete(&mut session, &frame), 6);
        let view = |cursor| {
            let mut row = super::Reply::default();
            let count =
                unsafe { super::tc_sftp_reply_view(frame.as_ptr(), frame.len(), cursor, &mut row) };
            (count, row)
        };
        let (count, first) = view(0);
        assert_eq!(count, 2);
        assert_eq!((first.offset, first.length, first.kind), (13, 2, 2));
        let (_, second) = view(first.next);
        assert_eq!((second.offset, second.length, second.kind), (34, 1, 0));
        assert_eq!(view(0).1.offset, 13);
        assert_eq!(view(first.next).1.offset, 34);
        assert_eq!(view(second.next).0, -1);
        assert_eq!(view(u32::MAX).0, -1);
    }

    #[test]
    fn directory_entries_and_resolved_paths_apply_different_name_rules() {
        let names = |op, count: u32, entries: &[&[u8]], tail: &[u8]| {
            let mut session = ready();
            let mut frame = vec![104, 0, 0, 0, request(&mut session, op, 0) as u8];
            frame.extend_from_slice(&count.to_be_bytes());
            for name in entries {
                frame.extend_from_slice(&(name.len() as u32).to_be_bytes());
                frame.extend_from_slice(name);
                frame.extend_from_slice(&[0; 8]);
            }
            frame.extend_from_slice(tail);
            complete(&mut session, &frame)
        };
        assert_eq!(names(READ_DIRECTORY, 1, &[b"bad/path"], &[]), -1);
        assert_eq!(names(RESOLVE, 1, &[b"/dir/file"], &[]), 6);
        assert_eq!(names(RESOLVE, 2, &[b"one", b"two"], &[]), -1);
        assert_eq!(names(READ_DIRECTORY, 2, &[b".", b".."], &[]), 6);
        for op in [READ_DIRECTORY, RESOLVE] {
            assert_eq!(names(op, 0, &[b"a"], &[]), -1);
            assert_eq!(names(op, u32::MAX, &[b"a"], &[]), -1);
            assert_eq!(names(op, 1, &[b""], &[]), -1);
            assert_eq!(names(op, 1, &[b"a\0b"], &[]), -1);
            assert_eq!(names(op, 1, &[&[b'a'; 32769]], &[]), -1);
            assert_eq!(names(op, 1, &[b"file"], &[0]), -1);
        }
    }

    #[test]
    fn file_attributes_keep_absent_values_distinct_from_zero_and_unsigned_times() {
        let mut session = ready();
        let attrs = |session: &mut Session, body: &[u8]| {
            let id = request(session, GET_ATTRIBUTES, 0);
            let mut frame = vec![105, 0, 0, 0, id as u8];
            frame.extend_from_slice(body);
            assert_eq!(complete(session, &frame), 6);
            let mut view = super::Reply::default();
            assert_eq!(
                unsafe { super::tc_sftp_reply_view(frame.as_ptr(), frame.len(), 0, &mut view) },
                1
            );
            (view.kind, view.size, view.accessed, view.modified)
        };
        assert_eq!(attrs(&mut session, &[0; 4]), (0, -1, -1, -1));
        assert_eq!(
            attrs(
                &mut session,
                &[
                    0, 0, 0, 15, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 5, 0, 0, 129, 128, 0,
                    0, 0, 0, 255, 255, 255, 255
                ]
            ),
            (1, 4294967299, 0, 4294967295)
        );
        for (mode, kind) in [(0, 0), (64, 2), (160, 3), (16, 4)] {
            assert_eq!(
                attrs(&mut session, &[0, 0, 0, 4, 0, 0, mode, 0]),
                (kind, -1, -1, -1)
            );
        }
    }

    #[test]
    fn invalid_attribute_flags_sizes_extensions_and_trailing_bytes_are_rejected() {
        let mut session = ready();
        let mut attrs = |body: &[u8]| {
            let id = request(&mut session, STAT, 0);
            let mut packet = vec![105, 0, 0, 0, id as u8];
            packet.extend_from_slice(body);
            complete(&mut session, &packet)
        };
        assert_eq!(attrs(&[0, 0, 0, 16]), -1);
        assert_eq!(attrs(&[0, 0, 0, 1, 128, 0, 0, 0, 0, 0, 0, 1]), -1);
        assert_eq!(attrs(&[0, 0, 0, 8, 0, 0, 0, 2]), -1);
        assert_eq!(attrs(&[0, 0, 0, 0, 0, 0, 0, 0]), -1);
        assert_eq!(attrs(&[128, 0, 0, 0, 255, 255, 255, 255]), -1);
        assert_eq!(
            attrs(&[128, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1]),
            -1
        );
        assert_eq!(attrs(&[0, 0, 0, 0]), 6);
        assert_eq!(
            attrs(&[128, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 2]),
            6
        );
    }

    #[test]
    fn read_data_obeys_the_matching_limit_and_returns_only_the_original_bytes() {
        let mut session = ready();
        let short = request(&mut session, READ, 1);
        let long = request(&mut session, READ, 8);
        let mut data = [103, 0, 0, 0, long as u8, 0, 0, 0, 2, 0, 255];
        assert_eq!(complete(&mut session, &data), 6);
        let mut view = super::Reply::default();
        let read = |frame: &[u8], view: &mut super::Reply| unsafe {
            super::tc_sftp_reply_view(frame.as_ptr(), frame.len(), 0, view)
        };
        assert_eq!(read(&data, &mut view), 1);
        assert_eq!((view.offset, view.length), (9, 2));
        data[4] = short as u8;
        assert_eq!(complete(&mut session, &data), -1);
        let third = request(&mut session, READ, 8);
        data[4] = third as u8;
        data[8] = 1;
        assert_eq!(complete(&mut session, &data), -1);
        assert_eq!(read(&data, &mut view), -1);
        let fourth = request(&mut session, READ, 8);
        data[4] = fourth as u8;
        data[8] = 3;
        assert_eq!(complete(&mut session, &data), -1);
        assert_eq!(read(&[102, 0, 0, 0, 1, 0, 0, 0, 0], &mut view), 1);
        assert_eq!((view.offset, view.length), (9, 0));
        assert_eq!(read(&[103, 0, 0, 0, 1, 0, 0, 0, 0], &mut view), -1);
    }

    fn ready() -> Session {
        let mut session = Session::default();
        assert_eq!(tc_sftp_commit(&mut session, 0, 0), 1);
        assert_eq!(complete(&mut session, &[2, 0, 0, 0, 3]), 1);
        session
    }

    fn request(session: &mut Session, operation: i32, limit: u16) -> u32 {
        let id = tc_sftp_begin(session, operation, limit);
        assert_ne!(id, 0);
        assert_eq!(tc_sftp_commit(session, id, 0), 1);
        id
    }

    fn complete(session: &mut Session, frame: &[u8]) -> i32 {
        unsafe { tc_sftp_finish(session, frame.as_ptr(), frame.len()) }
    }

    #[test]
    fn malformed_handle_cannot_claim_another_open_even_with_reordered_replies() {
        let mut session = ready();
        let open = request(&mut session, OPEN_READ, 0);
        let directory = request(&mut session, OPEN_DIRECTORY, 0);
        assert_eq!((open, directory), (1, 2));
        let malformed = [102, 0, 0, 0, 2, 0, 0, 0, 1, 9, 8];
        let mut step = Step::default();
        for b in (malformed.len() as u32)
            .to_be_bytes()
            .iter()
            .chain(&malformed)
        {
            assert_eq!(unsafe { tc_sftp_feed(&mut session, b, 1, &mut step) }, 1);
        }
        assert_eq!(complete(&mut session, &malformed), -1);
        assert_eq!(complete(&mut session, &[102, 0, 0, 0, 1, 0, 0, 0, 1, 7]), 5);
        assert_eq!(
            complete(&mut session, &[102, 0, 0, 0, 1, 0, 0, 0, 1, 7]),
            -1
        );
    }
}
