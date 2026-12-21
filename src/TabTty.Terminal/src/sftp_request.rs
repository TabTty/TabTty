//! SFTP v3 request bodies. The channel adapter owns the framed output.

use crate::sftp_reply::Response;
use crate::ssh_writer::Writer;

#[repr(C)]
#[derive(Default)]
pub struct Parameters {
    command: i32,
    count: i32,
    offset: i64,
    modified: i64,
    accessed: i64,
    has_accessed: i32,
    can_replace: i32,
}

#[repr(C)]
#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Plan {
    read_limit: i32,
    file_data: i32,
    mutation: i32,
}

const INIT: i32 = 0;
const RESOLVE: i32 = 1;
const STAT: i32 = 2;
const OPEN_DIRECTORY: i32 = 3;
const READ_DIRECTORY: i32 = 4;
const OPEN_READ: i32 = 5;
const CREATE_FILE: i32 = 6;
const GET_ATTRIBUTES: i32 = 7;
const READ: i32 = 8;
const WRITE: i32 = 9;
const SET_TIME: i32 = 10;
const CLOSE: i32 = 11;
const CREATE_DIRECTORY: i32 = 12;
const REMOVE_FILE: i32 = 13;
const REMOVE_DIRECTORY: i32 = 14;
const RENAME: i32 = 15;
const REPLACE: i32 = 16;

pub(super) const MAX_BODY: u32 = 262_144;
pub(super) const MAX_HANDLE: usize = 256;
pub(super) const MAX_BLOCK: usize = 32_768;
pub(super) const MAX_PATH: usize = 32_768;

pub(super) const POSIX_RENAME: &[u8] = b"posix-rename@openssh.com";

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Path,
    Handle,
}

#[derive(Clone, Copy, PartialEq)]
enum Tail {
    Words(&'static [u32]),
    SecondPath,
    Times,
    Count,
    Block,
}

pub(super) struct Operation {
    wire: u8,
    target: Target,
    extension: Option<&'static [u8]>,
    tail: Tail,
    mutation: bool,
    pub response: Response,
}

impl Operation {
    pub(super) fn file_data(&self) -> bool {
        matches!(self.tail, Tail::Count | Tail::Block)
    }

    pub(super) fn valid_read_limit(&self, limit: i32) -> bool {
        match self.tail {
            Tail::Count => (1..=MAX_BLOCK as i32).contains(&limit),
            _ => limit == 0,
        }
    }
}

// Keep the adapter command in the ledger. OPEN has two meanings on the wire.
// Only namespace mutations require an unknown-outcome decision on a lost reply.
pub(super) fn operation(command: i32) -> Option<Operation> {
    use Response::*;
    use Tail::*;
    let path = |words| (Target::Path, None, Words(words));
    let handle = |tail| (Target::Handle, None, tail);
    let one_handle = handle(Words(&[]));
    let rename = |extension| (Target::Path, extension, SecondPath);
    let (wire, (target, extension, tail), mutation, response) = match command {
        RESOLVE => (16, path(&[]), false, Path),
        STAT => (7, path(&[]), false, Attributes),
        OPEN_DIRECTORY => (11, path(&[]), false, Handle),
        READ_DIRECTORY => (12, one_handle, false, Directory),
        OPEN_READ => (3, path(&[1, 0]), false, Handle), // READ, no attributes
        CREATE_FILE => (3, path(&[2 | 8 | 32, 4, 0o600]), true, Handle), // WRITE | CREAT | EXCL
        GET_ATTRIBUTES => (8, one_handle, false, Attributes),
        READ => (5, handle(Count), false, Data),
        WRITE => (6, handle(Block), false, Status),
        SET_TIME => (10, handle(Times), false, Status),
        CLOSE => (4, one_handle, false, Status),
        CREATE_DIRECTORY => (14, path(&[4, 0o700]), true, Status),
        REMOVE_FILE => (13, path(&[]), true, Status),
        REMOVE_DIRECTORY => (15, path(&[]), true, Status),
        RENAME => (18, rename(None), true, Status),
        REPLACE => (200, rename(Some(POSIX_RENAME)), true, Status),
        _ => return None,
    };
    Some(Operation { wire, target, extension, tail, mutation, response })
}

// A size pass reserves no request ID and holds no file or path bytes.
// The second pass writes directly into the caller's bounded buffer.
fn build(
    args: &Parameters,
    operation: Option<Operation>,
    id: u32,
    target: &[u8],
    data: &[u8],
    body: &mut Writer<'_>,
    plan: &mut Plan,
) -> Result<(), i32> {
    if args.command == INIT {
        if !target.is_empty() || !data.is_empty() || id != 0 {
            return Err(-1);
        }
        body.bytes(&[1])?;
        return body.number(3);
    }
    let op = operation.ok_or(-1)?;
    use Tail::*;
    if op.extension.is_some() && args.can_replace != 1 {
        return Err(-3);
    }
    plan.mutation = op.mutation as i32;
    plan.file_data = op.file_data() as i32;
    match op.target {
        Target::Path if target.contains(&0) => return Err(-2),
        Target::Handle if target.len() > MAX_HANDLE => return Err(-1),
        _ => {}
    }
    // Validate the second input before touching the output. File offsets
    // and counts are checked only after their preceding fields fit.
    let header = |body: &mut Writer<'_>| {
        body.bytes(&[op.wire])?;
        if id == 0 && !body.is_measuring() {
            return Err(-1);
        }
        body.number(id)?;
        if let Some(name) = op.extension {
            body.string(name)?;
        }
        body.string(target)
    };
    let file_header = |body: &mut Writer<'_>| {
        header(body)?;
        if args.offset < 0 {
            return Err(-4);
        }
        body.bytes(&args.offset.to_be_bytes())
    };
    match op.tail {
        SecondPath => {
            if data.contains(&0) {
                return Err(-2);
            }
            header(body)?;
            body.string(data)
        }
        Block => {
            file_header(body)?;
            if data.is_empty() {
                return Err(-5);
            }
            body.string(data)
        }
        _ if !data.is_empty() => Err(-1),
        Count => {
            file_header(body)?;
            if !op.valid_read_limit(args.count) {
                return Err(-5);
            }
            plan.read_limit = args.count;
            body.number(args.count as u32)
        }
        Words(words) => {
            header(body)?;
            for &word in words {
                body.number(word)?;
            }
            Ok(())
        }
        Times => {
            header(body)?;
            let accessed = if args.has_accessed != 0 {
                args.accessed
            } else {
                args.modified
            };
            body.number(8)?; // SSH_FILEXFER_ATTR_ACMODTIME
            body.number(u32::try_from(accessed).map_err(|_| -6)?)?;
            body.number(u32::try_from(args.modified).map_err(|_| -6)?)
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_sftp_request(
    args: &Parameters,
    id: u32,
    target: *const u8,
    target_len: usize,
    data: *const u8,
    data_len: usize,
    output: *mut u8,
    capacity: usize,
    plan: &mut Plan,
) -> i32 {
    let op = operation(args.command);
    if op.as_ref().is_some_and(|o| o.tail == Tail::Block) {
        if data_len > MAX_BLOCK {
            return -5;
        }
    } else if data_len > MAX_PATH {
        return -2;
    }
    if target_len > MAX_PATH {
        return -2;
    }
    if (target.is_null() && target_len != 0)
        || (data.is_null() && data_len != 0)
        || (output.is_null() && capacity != 0)
        || capacity > MAX_BODY as usize
    {
        return -1;
    }
    let target = if target_len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(target, target_len)
    };
    let data = if data_len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(data, data_len)
    };
    let buffer = (!output.is_null()).then(|| std::slice::from_raw_parts_mut(output, capacity));
    let mut body = Writer::new(buffer);
    *plan = Plan::default();
    match build(args, op, id, target, data, &mut body, plan) {
        Ok(()) => body.len() as i32,
        Err(code) => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNWRITTEN_PLAN: Plan = Plan { read_limit: -1, file_data: -1, mutation: -1 };
    const CONTROL_PLAN: Plan = Plan { read_limit: 0, file_data: 0, mutation: 0 };
    const MUTATION_PLAN: Plan = Plan { mutation: 1, ..CONTROL_PLAN };

    fn request(args: Parameters, target: &[u8], data: &[u8]) -> Result<(Plan, Vec<u8>), i32> {
        let make = |id, output, capacity, plan: &mut Plan| unsafe {
            tc_sftp_request(
                &args,
                id,
                target.as_ptr(),
                target.len(),
                data.as_ptr(),
                data.len(),
                output,
                capacity,
                plan,
            )
        };
        let mut measured = UNWRITTEN_PLAN;
        let mut plan = UNWRITTEN_PLAN;
        let length = make(0, std::ptr::null_mut(), 0, &mut measured);
        let id = if args.command == INIT { 0 } else { 0x01020304 };
        if length < 0 {
            let mut out = vec![0; MAX_BODY as usize];
            assert_eq!(make(id, out.as_mut_ptr(), out.len(), &mut plan), length);
            return Err(length);
        }
        let mut out = vec![0x55; length as usize];
        assert_eq!(make(id, out.as_mut_ptr(), out.len() - 1, &mut plan), -1);
        assert_eq!(out.last(), Some(&0x55));
        out.fill(0);
        plan = UNWRITTEN_PLAN;
        assert_eq!(make(id, out.as_mut_ptr(), out.len(), &mut plan), length);
        assert_eq!(plan, measured);
        Ok((plan, out))
    }

    #[test]
    fn realpath_listing_stat_and_close_preserve_the_original_path_or_opaque_handle() {
        for (command, operation, raw) in [
            (1, 16, b"/\xff"),
            (2, 7, b"/\xff"),
            (3, 11, b"/\xff"),
            (4, 12, b"\0h"),
            (7, 8, b"\0h"),
            (11, 4, b"\0h"),
        ] {
            let (plan, out) = request(
                Parameters {
                    command,
                    ..Parameters::default()
                },
                raw,
                &[],
            )
            .unwrap();
            assert_eq!(plan, CONTROL_PLAN);
            assert_eq!(
                out,
                [operation as u8, 1, 2, 3, 4, 0, 0, 0, 2, raw[0], raw[1]]
            );
        }
    }

    #[test]
    fn exclusive_file_and_directory_creation_set_owner_permissions_in_the_request() {
        let read = request(
            Parameters {
                command: 5,
                ..Parameters::default()
            },
            b"a",
            &[],
        )
        .unwrap();
        assert_eq!(
            read.1,
            [3, 1, 2, 3, 4, 0, 0, 0, 1, 97, 0, 0, 0, 1, 0, 0, 0, 0]
        );
        assert_eq!(read.0, CONTROL_PLAN);
        let file = request(
            Parameters {
                command: 6,
                ..Parameters::default()
            },
            b"a",
            &[],
        )
        .unwrap();
        assert_eq!(
            file.1,
            [3, 1, 2, 3, 4, 0, 0, 0, 1, 97, 0, 0, 0, 42, 0, 0, 0, 4, 0, 0, 1, 128]
        );
        assert_eq!(file.0, MUTATION_PLAN);
        let dir = request(
            Parameters {
                command: 12,
                ..Parameters::default()
            },
            b"a",
            &[],
        )
        .unwrap();
        assert_eq!(
            dir.1,
            [14, 1, 2, 3, 4, 0, 0, 0, 1, 97, 0, 0, 0, 4, 0, 0, 1, 192]
        );
        assert_eq!(dir.0, MUTATION_PLAN);
    }

    #[test]
    fn read_and_write_use_the_full_offset_and_a_bounded_file_slot() {
        let read = Parameters {
            command: 8,
            offset: 0x0102030405060708,
            count: 256,
            ..Parameters::default()
        };
        let (plan, out) = request(read, b"h", &[]).unwrap();
        assert_eq!(
            out,
            [5, 1, 2, 3, 4, 0, 0, 0, 1, 104, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 1, 0]
        );
        assert_eq!(plan, Plan { read_limit: 256, file_data: 1, mutation: 0 });
        let write = Parameters {
            command: 9,
            offset: 0x100000000,
            ..Parameters::default()
        };
        let (plan, out) = request(write, b"h", &[0, 255]).unwrap();
        assert_eq!(
            out,
            [6, 1, 2, 3, 4, 0, 0, 0, 1, 104, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 255]
        );
        assert_eq!(plan, Plan { read_limit: 0, file_data: 1, mutation: 0 });
    }

    #[test]
    fn fsetstat_preserves_explicit_access_time_or_uses_modification_time() {
        for (has_accessed, expected) in [(0, 2), (1, 1)] {
            let time = Parameters {
                command: 10,
                modified: 2,
                accessed: 1,
                has_accessed,
                ..Parameters::default()
            };
            let (plan, out) = request(time, b"h", &[]).unwrap();
            assert_eq!(plan, CONTROL_PLAN);
            assert_eq!(
                out,
                [10, 1, 2, 3, 4, 0, 0, 0, 1, 104, 0, 0, 0, 8, 0, 0, 0, expected, 0, 0, 0, 2]
            );
        }
        for modified in [-1, 0x100000000] {
            assert!(request(
                Parameters {
                    command: 10,
                    modified,
                    ..Parameters::default()
                },
                b"h",
                &[]
            )
            .is_err());
        }
    }

    #[test]
    fn removal_and_non_replacing_rename_use_standard_v3_mutations() {
        for command in [13, 14] {
            let (plan, out) = request(
                Parameters {
                    command,
                    ..Parameters::default()
                },
                b"a",
                &[],
            )
            .unwrap();
            assert_eq!(
                out,
                [
                    if command == 13 { 13 } else { 15 },
                    1,
                    2,
                    3,
                    4,
                    0,
                    0,
                    0,
                    1,
                    97
                ]
            );
            assert_eq!(plan, MUTATION_PLAN);
        }
        let (plan, out) = request(
            Parameters {
                command: 15,
                ..Parameters::default()
            },
            b"a",
            b"b",
        )
        .unwrap();
        assert_eq!(out, [18, 1, 2, 3, 4, 0, 0, 0, 1, 97, 0, 0, 0, 1, 98]);
        assert_eq!(plan, MUTATION_PLAN);
    }

    #[test]
    fn replacement_requires_the_negotiated_posix_rename_extension() {
        let absent = Parameters {
            command: 16,
            ..Parameters::default()
        };
        assert_eq!(request(absent, b"a", b"b").err(), Some(-3));
        let allowed = Parameters {
            command: 16,
            can_replace: 1,
            ..Parameters::default()
        };
        let (plan, out) = request(allowed, b"a", b"b").unwrap();
        assert_eq!(
            out,
            b"\xc8\x01\x02\x03\x04\0\0\0\x18posix-rename@openssh.com\0\0\0\x01a\0\0\0\x01b"
        );
        assert_eq!(plan, MUTATION_PLAN);
    }

    #[test]
    fn single_path_requests_preserve_paths_up_to_32_kib() {
        for (command, wire, plan, trailing_words) in [
            (RESOLVE, 16, CONTROL_PLAN, &[] as &[u32]),
            (STAT, 7, CONTROL_PLAN, &[]),
            (OPEN_DIRECTORY, 11, CONTROL_PLAN, &[]),
            (OPEN_READ, 3, CONTROL_PLAN, &[1, 0]),
            (CREATE_FILE, 3, MUTATION_PLAN, &[42, 4, 0o600]),
            (CREATE_DIRECTORY, 14, MUTATION_PLAN, &[4, 0o700]),
            (REMOVE_FILE, 13, MUTATION_PLAN, &[]),
            (REMOVE_DIRECTORY, 15, MUTATION_PLAN, &[]),
        ] {
            let run = |path: &[u8]| request(Parameters { command, ..Parameters::default() }, path, &[]);
            for len in [32_767, 32_768] {
                let path = vec![1; len];
                let (actual_plan, body) = run(&path).unwrap();
                assert_eq!(actual_plan, plan);
                let mut expected = vec![wire, 1, 2, 3, 4];
                expected.extend_from_slice(&(len as u32).to_be_bytes());
                expected.extend_from_slice(&path);
                for word in trailing_words {
                    expected.extend_from_slice(&word.to_be_bytes());
                }
                assert!(body == expected, "command {command}, path length {len}");
            }
            assert_eq!(run(&vec![1; 32_769]).err(), Some(-2));
            assert_eq!(run(b"a\0b").err(), Some(-2));
        }
    }

    #[test]
    fn rename_paths_share_the_path_bound_and_reject_nul() {
        for command in [RENAME, REPLACE] {
            let run = |target: &[u8], data: &[u8]| {
                request(Parameters { command, can_replace: 1, ..Parameters::default() }, target, data)
            };
            for len in [32767, 32768, 32769] {
                let path = vec![b'p'; len];
                for (a, b) in [(&path[..], &b"b"[..]), (&b"a"[..], &path[..])] {
                    let result = run(a, b);
                    if len <= 32768 {
                        let (_, out) = result.unwrap();
                        assert!(out.ends_with(b));
                        assert!(out[..out.len() - b.len() - 4].ends_with(a));
                    } else {
                        assert_eq!(result.err(), Some(-2));
                    }
                }
            }
            assert_eq!(run(b"a\0x", b"b").err(), Some(-2));
            assert_eq!(run(b"a", b"b\0x").err(), Some(-2));
        }
    }

    #[test]
    fn read_and_write_preserve_block_lengths_at_the_boundaries() {
        for count in [1, 32_767, 32_768] {
            let read = Parameters { command: READ, count, ..Parameters::default() };
            let (plan, body) = request(read, b"h", &[]).unwrap();
            assert_eq!(plan, Plan { read_limit: count, file_data: 1, mutation: 0 });
            let mut expected = vec![5, 1, 2, 3, 4, 0, 0, 0, 1, b'h'];
            expected.extend_from_slice(&0u64.to_be_bytes());
            expected.extend_from_slice(&count.to_be_bytes());
            assert_eq!(body, expected);

            let mut header = vec![6, 1, 2, 3, 4, 0, 0, 0, 3, b'h', 0, b'x'];
            header.extend_from_slice(&0u64.to_be_bytes());
            header.extend_from_slice(&count.to_be_bytes());
            let pattern = (0..count).map(|i| (i + 1) as u8).collect();
            for data in [vec![0; count as usize], pattern] {
                // WRITE takes its length from the payload, regardless of the READ count.
                let write = Parameters { command: WRITE, count: 1, ..Parameters::default() };
                let (plan, body) = request(write, b"h\0x", &data).unwrap();
                assert_eq!(plan, Plan { read_limit: 0, file_data: 1, mutation: 0 });
                assert_eq!(body.len(), header.len() + data.len());
                assert_eq!(body[..header.len()], header);
                assert!(body.ends_with(&data), "WRITE changed the {count}-byte payload");
            }
        }
    }

    #[test]
    fn read_and_write_reject_empty_and_oversized_blocks() {
        for count in [0, 32_769] {
            let read = Parameters { command: READ, count, ..Parameters::default() };
            assert_eq!(request(read, b"h", &[]).err(), Some(-5));
            let write = Parameters { command: WRITE, ..Parameters::default() };
            assert_eq!(request(write, b"h\0x", &vec![0; count as usize]).err(), Some(-5));
        }
    }

    #[test]
    fn file_offsets_are_checked_after_the_handle_and_before_count_or_empty_block() {
        for command in [READ, WRITE] {
            let run = |target: &[u8], data: &[u8]| {
                request(Parameters { command, offset: -1, ..Parameters::default() }, target, data)
            };
            assert_eq!(run(&[0; 257], &[]).err(), Some(-1));
            assert_eq!(run(b"h", &[]).err(), Some(-4));
            let expected = if command == READ { -1 } else { -4 };
            assert_eq!(run(b"h", b"data").err(), Some(expected));
        }
    }

    #[test]
    fn handle_block_and_argument_errors_keep_their_precedence() {
        let run = |command, target: &[u8], data: &[u8]| {
            request(Parameters { command, count: 1, ..Parameters::default() }, target, data)
        };
        for command in [READ_DIRECTORY, GET_ATTRIBUTES, READ, WRITE, SET_TIME, CLOSE] {
            let data: &[u8] = if command == WRITE { &[0] } else { &[] };
            for len in [255, 256, 257] {
                let result = run(command, &vec![0; len], data);
                assert_eq!(result.err(), (len > 256).then_some(-1));
            }
        }
        let long = vec![1; 32_769];
        assert_eq!(run(WRITE, &long, &long).err(), Some(-5));
        assert_eq!(run(REPLACE, b"\0", &long).err(), Some(-2));
        assert_eq!(run(REPLACE, b"\0", b"\0").err(), Some(-3));
        assert_eq!(run(STAT, b"x\0y", b"extra").err(), Some(-2));
        assert_eq!(run(STAT, b"x", b"extra").err(), Some(-1));
        assert_eq!(run(CLOSE, b"h", b"extra").err(), Some(-1));
        assert_eq!(run(READ, b"h", b"extra").err(), Some(-1));
        assert_eq!(run(INIT, b"x", &[]).err(), Some(-1));
    }

    #[test]
    fn measuring_a_numbered_request_needs_no_id_and_writing_uses_current_input() {
        use std::ptr::{null, null_mut};

        let mut plan = UNWRITTEN_PLAN;
        let mut body = [0; 10];
        let mut call = |command, id, path, len, output, capacity| unsafe {
            tc_sftp_request(
                &Parameters { command, ..Parameters::default() },
                id, path, len, null(), 0, output, capacity, &mut plan,
            )
        };
        let mut path = [b'a'];
        assert_eq!(call(STAT, 0, path.as_ptr(), 1, null_mut(), 0), 10);
        path[0] = b'b';
        assert_eq!(call(STAT, 0, path.as_ptr(), 1, body.as_mut_ptr(), 10), -1);
        assert_eq!(call(INIT, 1, null(), 0, body.as_mut_ptr(), 10), -1);
        assert_eq!(call(STAT, 1, null(), 1, body.as_mut_ptr(), 10), -1);
        assert_eq!(call(STAT, 1, path.as_ptr(), 1, null_mut(), 10), -1);
        assert_eq!(call(STAT, 1, path.as_ptr(), 1, body.as_mut_ptr(), 10), 10);
        assert_eq!(body, [7, 0, 0, 0, 1, 0, 0, 0, 1, b'b']);
    }

    #[test]
    fn init_offers_v3_without_a_request_id() {
        let (plan, out) = request(Parameters::default(), &[], &[]).unwrap();
        assert_eq!(plan, CONTROL_PLAN);
        assert_eq!(out, [1, 0, 0, 0, 3]);
    }

    #[test]
    fn init_accepts_null_empty_spans_for_measurement_and_encoding() {
        use std::ptr::{null, null_mut};

        // NativeSftpRequest pins both empty input spans as null.
        let init = |output, capacity, plan: &mut Plan| unsafe {
            tc_sftp_request(
                &Parameters::default(), 0, null(), 0, null(), 0, output, capacity, plan,
            )
        };
        let mut measured = UNWRITTEN_PLAN;
        assert_eq!(init(null_mut(), 0, &mut measured), 5);
        assert_eq!(measured, CONTROL_PLAN);
        let mut body = [0x55; 5];
        let mut encoded = UNWRITTEN_PLAN;
        assert_eq!(init(body.as_mut_ptr(), body.len(), &mut encoded), 5);
        assert_eq!(encoded, CONTROL_PLAN);
        assert_eq!(body, [1, 0, 0, 0, 3]);
    }
}
