use std::{mem::MaybeUninit, ptr, slice};
use tabtty_terminal::*;

#[path = "support/handle.rs"]
mod handle;
use handle::Handle;
#[path = "support/display.rs"]
mod display;
#[path = "support/recording.rs"]
mod recording;
use recording::Session;

impl Session {
    fn all(columns: i32, rows: i32) -> Self {
        Self::recording(Handle::create(columns, rows, 100, 0, false), 1 | 2 | 8)
    }

    #[track_caller]
    fn receive(&self, source: u32, input: &[u8]) -> (u64, Vec<u8>) {
        let (budget, text, replies) = self.receive_with_replies(source, input, 0);
        assert!(replies.is_empty());
        (budget, text)
    }

    #[track_caller]
    fn receive_with_replies(
        &self,
        source: u32,
        input: &[u8],
        pending: u32,
    ) -> (u64, Vec<u8>, Vec<u8>) {
        unsafe {
            let flags = 1 | pending << 8;
            let mut plan = ReceivePlan::default();
            let mut raw = vec![0; input.len()];
            let len = input.len() as u32;
            assert_eq!(
                tc_receive_plan(
                    self.display.0,
                    source,
                    input.as_ptr(),
                    len,
                    flags,
                    raw.as_mut_ptr(),
                    1,
                    &mut plan
                ),
                0
            );
            assert_eq!(plan.raw_interval, 1);
            assert_eq!(raw, input);
            assert!(plan.display_bytes > 0);
            assert_eq!(tc_set_limit(self.display.0, plan.display_bytes), 0);
            let mut out = MaybeUninit::uninit();
            assert_eq!(
                tc_feed(
                    self.display.0,
                    source,
                    input.as_ptr(),
                    len,
                    flags,
                    out.as_mut_ptr()
                ),
                0
            );
            let out = out.assume_init();
            assert_eq!((out.recording_refused, out.terminal_length), (0, 0));
            let replies = slice::from_raw_parts(out.replies, out.reply_length as usize).to_vec();
            let text = slice::from_raw_parts(out.text, out.text_length as usize).to_vec();
            assert_eq!(tc_set_limit(self.display.0, u64::MAX), 0);
            (plan.display_bytes, text, replies)
        }
    }

    #[track_caller]
    fn assert_feed_status(&self, input: &[u8], flags: u32, expected: i32) {
        let mut out = MaybeUninit::uninit();
        unsafe {
            assert_eq!(
                tc_feed(
                    self.display.0,
                    0,
                    input.as_ptr(),
                    input.len() as u32,
                    flags,
                    out.as_mut_ptr()
                ),
                expected
            );
            if expected != 0 {
                // tc_feed initializes the effects before it checks admission.
                let out = out.assume_init();
                assert_eq!(out.text_length, 0, "rejected input emitted Text");
                assert_eq!(out.terminal_length, 0, "rejected input emitted Terminal");
                assert_eq!(out.reply_length, 0, "rejected input emitted a reply");
            }
        }
    }

    #[track_caller]
    fn receive_split(&self, input: &[u8], split: usize) -> Vec<u8> {
        let mut text = Vec::new();
        for part in split_input(input, split) {
            text.extend(self.receive(0, part).1);
        }
        text
    }

    #[track_caller]
    fn first_snapshot_row(&self) -> RowView {
        let view = self.display.snapshot();
        assert!(view.row_count > 0);
        unsafe { *view.rows }
    }

    fn first_row(&self) -> String {
        let row = self.first_snapshot_row();
        unsafe {
            String::from_utf16(slice::from_raw_parts(row.text, row.text_length as usize)).unwrap()
        }
    }

    #[track_caller]
    fn receive_terminal(&self, input: &[u8], expected: &str) {
        unsafe {
            let mut out = MaybeUninit::uninit();
            assert_eq!(
                tc_feed(self.display.0, 0, input.as_ptr(), input.len() as u32, 1, out.as_mut_ptr()),
                0
            );
            Self::check_terminal(out.assume_init(), expected);
        }
    }

    fn finish(&self, expected: &str) {
        Self::check_terminal(self.end_interval(), expected);
    }

    #[track_caller]
    fn check_terminal(out: Effects, expected: &str) {
        let bytes = unsafe { slice::from_raw_parts(out.terminal, out.terminal_length as usize) };
        assert_eq!(
            bytes,
            expected
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn rep_uses_the_bounded_prefix_and_tracks_the_next_boundary_per_source() {
    for count in [255, 256, 257] {
        let cluster = format!("a{}", "\u{301}".repeat(count - 1));
        let prefix = format!("a{}", "\u{301}".repeat(count.min(256) - 1));
        for split in [false, true] {
            let session = Session::all(20, 4);
            let input = format!("{cluster}\x1b[b{cluster}B\x1b[b");
            let mut text = Vec::new();
            for part in input
                .as_bytes()
                .chunks(if split { 17 } else { input.len() })
            {
                text.extend(session.receive(0, part).1);
            }
            assert_eq!(
                text,
                format!("{cluster}!![[REP]]!!{cluster}B!![[REP]]!!").as_bytes()
            );
            assert_eq!(session.receive(1, b"Q").1, b"Q");
            let mut charge = 0;
            unsafe {
                assert_eq!(
                    tc_preflight(
                        session.display.0,
                        0,
                        1,
                        b"\x1b[2b".as_ptr(),
                        4,
                        1,
                        &mut charge
                    ),
                    0
                );
            }
            let (actual, marker) = session.receive(0, b"\x1b[2b");
            assert_eq!(marker, b"!![[REP:2]]!!");
            assert_eq!(actual, charge);
            assert_eq!(session.receive(1, b"\x1b[2b").1, marker);
            let expected = format!("{prefix}{prefix}{prefix}BBQBBQQ");
            assert_eq!(session.first_row(), expected);
            session.finish(&expected);
        }
    }
}

#[test]
fn rep_over_budget_rejects_the_whole_edit_and_keeps_the_previous_graphic() {
    let session = Session::all(20, 4);
    assert_eq!(session.receive(0, b"A").1, b"A");
    let input = format!("B{}\x1b[1024b\x1b[1024b\x1b[1024b", "\u{301}".repeat(256));
    session.assert_feed_status(input.as_bytes(), 1, 3);
    assert_eq!(session.first_row(), "A");
    assert_eq!(session.receive(0, b"\x1b[b").1, b"!![[REP]]!!");
    session.finish("AA");
}

#[test]
fn csi_spelling_and_action_eligibility_survive_every_split() {
    for (sequence, marker, expected) in [
        ("003C", "!![[CUF:003]]!!", "A   B"),
        ("9J", "!![[ED:9]]!!", "AB"),
        (">5m", "!![[UNK:hex=1B5B3E356D]]!!", "AB"),
        ("H", "!![[CUP]]!!", "B"),
        ("f", "!![[HVP]]!!", "B"),
        (";3H", "!![[CUP:;3]]!!", "A B"),
        ("000s", "!![[CSI:\"000s\"]]!!", "AB"),
    ] {
        let input = format!("A\x1b[{sequence}B");
        for split in 1..=input.len() {
            let session = Session::all(20, 4);
            let text = session.receive_split(input.as_bytes(), split);
            assert_eq!(
                text,
                format!("A{marker}B").as_bytes(),
                "{sequence} at {split}"
            );
            assert_eq!(session.first_row(), expected);
            session.finish(expected);
        }
    }
}

#[test]
fn queries_reserve_reply_slots_before_any_display_edit() {
    let session = Session::all(20, 4);
    let input = b"X\x1b[005n";
    for (pending, input) in [(128, input.as_slice()), (127, b"X\x1b[6n\x1b[005n")] {
        let flags = 1 | (pending << 8);
        unsafe {
            let mut plan = ReceivePlan::default();
            let mut raw = vec![0; input.len()];
            let len = input.len() as u32;
            assert_eq!(
                tc_receive_plan(
                    session.display.0,
                    0,
                    input.as_ptr(),
                    len,
                    flags,
                    raw.as_mut_ptr(),
                    1,
                    &mut plan
                ),
                4
            );
            assert_eq!((plan.raw_interval, raw.as_slice()), (1, input));
        }
        session.assert_feed_status(input, flags, 4);
        let view = session.display.snapshot();
        assert_eq!((view.row_count, view.cursor_column), (0, 0));
    }
    let (_, text, replies) = session.receive_with_replies(0, input, 127);
    assert_eq!(text, b"X!![[DSR:005]]!!");
    assert_eq!(replies, b"\x04\x1b[0n");
    session.finish("X");
}

#[test]
fn decimal_queries_reply_once_and_keep_the_received_spelling_at_every_split() {
    for (sequence, marker, expected) in [
        ("005n", "DSR:005", "\x04\x1b[0n"),
        ("5n", "DSR:5", "\x04\x1b[0n"),
        ("006n", "DSR:006", "\x06\x1b[3;7R"),
        ("6n", "DSR:6", "\x06\x1b[3;7R"),
        ("?006n", "DSR:?006", "\x07\x1b[?3;7R"),
        ("?6n", "DSR:?6", "\x07\x1b[?3;7R"),
        ("000c", "DA:000", "\x07\x1b[?1;2c"),
        ("0c", "DA:0", "\x07\x1b[?1;2c"),
        ("c", "DA", "\x07\x1b[?1;2c"),
        ("?005n", "DSR:?005", ""),
        ("?000c", "DA:?000", ""),
        ("0;0c", "DA:0;0", ""),
        ("6;n", "DSR:6;", ""),
        ("0?6n", "UNK:hex=1B5B303F366E", ""),
        (">0c", "UNK:hex=1B5B3E3063", ""),
        ("5 n", "UNK:hex=1B5B35206E", ""),
        ("4294967301n", "DSR:4294967301", ""),
        ("4294967296c", "DA:4294967296", ""),
    ] {
        let input = format!("\x1b[{sequence}");
        for split in 1..=input.len() {
            let session = Session::all(20, 4);
            session.receive(0, b"\x1b[3;7H");
            let mut text = Vec::new();
            let mut replies = Vec::new();
            for part in split_input(input.as_bytes(), split) {
                let (_, chunk, reply) = session.receive_with_replies(0, part, 0);
                text.extend(chunk);
                replies.extend(reply);
            }
            assert_eq!(replies, expected.as_bytes(), "{sequence} at {split}");
            assert_eq!(text, format!("!![[{marker}]]!!").as_bytes());
            session.finish("");
        }
    }
}

fn split_input(input: &[u8], split: usize) -> impl Iterator<Item = &[u8]> {
    let (first, second) = input.split_at(split);
    [first, second].into_iter().filter(|part| !part.is_empty())
}

fn state(session: &Session) -> ScreenState {
    unsafe {
        let mut out = MaybeUninit::uninit();
        assert_eq!(tc_screen_state(session.display.0, out.as_mut_ptr()), 0);
        out.assume_init()
    }
}

fn up(session: &Session) -> Vec<u8> {
    let mut wire = [0; 32];
    let mut echo = [0; 32];
    let mut lengths = [0; 2];
    let modes = (state(session).flags >> 2) & 3;
    assert_eq!(
        unsafe {
            tc_input_key(
                5,
                0,
                0,
                modes,
                0,
                0,
                wire.as_mut_ptr(),
                echo.as_mut_ptr(),
                lengths.as_mut_ptr(),
            )
        },
        0
    );
    wire[..lengths[0] as usize].to_vec()
}

#[test]
fn decimal_modes_apply_in_order_only_after_validating_the_whole_list() {
    let session = Session::all(20, 4);
    assert_eq!(up(&session), b"\x1b[A");
    session.receive(0, b"\x1b[?001;?025h\x1b[?4294967297h\x1b[1h");
    assert_eq!(up(&session), b"\x1b[A");
    session.receive(0, b"\x1b[?0001h");
    assert_eq!(up(&session), b"\x1bOA");
    session.receive(0, b"\x1b[?0001l");
    assert_eq!(up(&session), b"\x1b[A");
    session.receive(0, b"\x1b[003C\x1b[?001;09999;01049h");
    assert_ne!(state(&session).flags & 2, 0);
    assert_eq!(up(&session), b"\x1bOA");
    session.receive(0, b"\x1b[?01049l");
    assert_eq!(state(&session).flags & 2, 0);
    assert_eq!(state(&session).cursor_column, 3);
    session.receive(0, b"\x1b[s\x1b[3C\x1b[000s\x1b[3C\x1b[000u");
    assert_eq!(state(&session).cursor_column, 9);
    session.receive(0, b"\x1b[u");
    assert_eq!(state(&session).cursor_column, 3);
    session.finish("");
}

#[test]
fn all_supported_modes_set_and_reset_at_every_split() {
    for mode in [
        1, 4, 6, 7, 9, 20, 25, 47, 1000, 1002, 1003, 1006, 1047, 1048, 1049, 2004,
    ] {
        let prefix = if matches!(mode, 4 | 20) { "" } else { "?" };
        for padding in ["", "00"] {
            let param = format!("{prefix}{padding}{mode}");
            for set in [true, false] {
                let (before, command, name) = if set {
                    ('l', 'h', "SM")
                } else {
                    ('h', 'l', "RM")
                };
                let input = format!("\x1b[{param}{command}");
                for split in 1..=input.len() {
                    let session = Session::all(20, 4);
                    if mode == 6 {
                        session.receive(0, b"\x1b[2;4r");
                    }
                    session.receive(0, b"\x1b[3C");
                    if mode != 1048 || !set {
                        session.receive(0, format!("\x1b[{prefix}{mode}{before}").as_bytes());
                    }
                    if mode == 1048 {
                        session.receive(0, b"\x1b[2C");
                    }
                    let text = session.receive_split(input.as_bytes(), split);
                    assert_eq!(text, format!("!![[{name}:{param}]]!!").as_bytes());
                    verify_mode(&session, mode, set);
                }
            }
        }
    }
}

fn verify_mode(session: &Session, mode: u32, set: bool) {
    let screen = state(session);
    match mode {
        1 => assert_eq!(screen.flags & 4 != 0, set),
        25 => assert_eq!(screen.flags & 1 != 0, set),
        2004 => assert_eq!(screen.flags & 16 != 0, set),
        9 | 1000 | 1002 | 1003 => {
            assert_eq!(screen.mouse_tracking, if set { mode } else { 0 })
        }
        1006 => assert_eq!(screen.mouse_tracking >> 31, u32::from(set)),
        47 | 1047 | 1049 => {
            assert_eq!(screen.flags & 2 != 0, set);
            if mode == 1049 && !set {
                assert_eq!(screen.cursor_column, 3);
            }
        }
        1048 => {
            if set {
                session.receive(0, b"\x1b[2C\x1b[?1048l");
                assert_eq!(state(session).cursor_column, 5);
            } else {
                assert_eq!(screen.cursor_column, 3);
            }
        }
        6 => assert_eq!(screen.cursor_row, i32::from(set)),
        4 => {
            session.receive(0, b"\rAB\rX");
            let expected = if set { "XAB" } else { "XB" };
            assert_eq!(session.first_row(), expected);
            session.finish(expected);
            return;
        }
        7 => {
            session.receive(0, b"\x1b[20GAB");
            assert_eq!(state(session).cursor_row, i32::from(set));
            session.finish(if set { "AB" } else { "B" });
            return;
        }
        20 => {
            unsafe {
                let mut out = MaybeUninit::uninit();
                assert_eq!(
                    tc_feed(session.display.0, 0, b"\n".as_ptr(), 1, 1, out.as_mut_ptr()),
                    0
                );
                let out = out.assume_init();
                assert_eq!(
                    slice::from_raw_parts(out.terminal, out.terminal_length as usize),
                    b"\n\0"
                );
            }
            assert_eq!(state(session).cursor_column, if set { 0 } else { 3 });
        }
        _ => unreachable!(),
    }
    session.finish("");
}

#[test]
fn extended_colors_preserve_group_boundaries_and_following_attributes() {
    for (selector, color) in [
        (";5;196", 0x01ff0000),
        (";05;196", 0x01ff0000),
        (":5:196", 0x01ff0000),
        (":05:0196", 0x01ff0000),
        (";2;1;2;3", 0x01010203),
        (";02;01;02;03", 0x01010203),
        (":2:0:1:2:3", 0x01010203),
        (":02:00:1:2:3", 0x01010203),
        (":02::1:2:3", 0x01010203),
        (":02:1:2:3", 0x01010203),
        (":02:00:0:0:0", 0x01000000),
        (";05;00", 0x01000000),
        (":02:01:1:2:3", 0),
        (":02:00:1::3", 0),
        (";02;1;;3", 0),
        (";02;256;2;3", 0),
        (":05:256", 0),
        (":05:", 0),
        (":05:1:2", 0),
        (":02:4294967296:1:2:3", 0),
        (":4294967301:196", 0),
        (";05;4294967296", 0),
    ] {
        for (key, reset, pair) in [(38, 39, (color, 0)), (48, 49, (0, color))] {
            let input = format!("\x1b[{key}{selector};1mX\x1b[{reset}mY\x1b[mZ");
            let marker = format!("!![[SGR:{key}{selector};1]]!!X!![[SGR:{reset}]]!!Y!![[SGR]]!!Z");
            for split in 1..=input.len() {
                let session = Session::all(20, 4);
                let text = session.receive_split(input.as_bytes(), split);
                assert_eq!(text, marker.as_bytes());
                let row = session.first_snapshot_row();
                assert!(row.cell_count >= 3);
                let cells = unsafe { slice::from_raw_parts(row.cells, 3) };
                for (cell, (colors, bold)) in
                    cells.iter().zip([(pair, 1), ((0, 0), 1), ((0, 0), 0)])
                {
                    assert_eq!(
                        (cell.foreground, cell.background),
                        colors,
                        "{input:?} at {split}"
                    );
                    assert_eq!(cell.flags & 1, bold);
                }
                session.finish("XYZ");
            }
        }
    }
}

#[test]
fn all_csi_commands_reject_excess_groups_fields_and_leading_digits_atomically() {
    for parameters in [
        format!("{}H", ";".repeat(32)),
        format!("{}J", ":".repeat(16)),
        format!("{} q", ";".repeat(32)),
        format!("?1;?{}h", ";".repeat(32)),
        format!("{}5n", "0".repeat(4096)),
        format!("?{}1h", "0".repeat(4095)),
        format!("38;{}5;196m", "0".repeat(4089)),
    ] {
        let session = Session::all(20, 4);
        let input = format!("X\x1b[5n\x1b[{parameters}");
        session.assert_feed_status(input.as_bytes(), 1, 2);
        assert_eq!(session.display.snapshot().row_count, 0);
        session.finish("");
    }
    let session = Session::all(20, 4);
    let query = format!("\x1b[{}5n", "0".repeat(4095));
    assert_eq!(
        session.receive_with_replies(0, query.as_bytes(), 0).2,
        b"\x04\x1b[0n"
    );
    session.receive(0, format!("\x1b[?{}1h", "0".repeat(4094)).as_bytes());
    assert_eq!(up(&session), b"\x1bOA");
    session.receive(0, format!("\x1b[38;{}5;196mA", "0".repeat(4088)).as_bytes());
    let row = session.first_snapshot_row();
    assert!(row.cell_count > 0);
    assert_eq!(unsafe { (*row.cells).foreground }, 0x01ff0000);
    session.finish("A");
}

#[test]
fn mixed_mode_lists_preserve_the_original_marker_and_primary_cursor_at_every_split() {
    for (sequence, marker, applied) in [
        ("?1;9999;1049h", "SM:?1;9999;1049", true),
        ("?001;09999;01049h", "SM:?001;09999;01049", true),
        ("?001;?025h", "UNK:hex=1B5B3F3030313B3F30323568", false),
        ("?4294967297h", "SM:?4294967297", false),
    ] {
        let input = format!("\x1b[{sequence}");
        for split in 1..=input.len() {
            let session = Session::all(20, 4);
            session.receive(0, b"\x1b[3;7H");
            let text = session.receive_split(input.as_bytes(), split);
            assert_eq!(text, format!("!![[{marker}]]!!").as_bytes());
            assert_eq!(state(&session).flags & 6, if applied { 6 } else { 0 });
            if applied {
                session.receive(0, b"\x1b[?01049l");
            }
            let primary = state(&session);
            assert_eq!(
                (primary.flags & 2, primary.cursor_row, primary.cursor_column),
                (0, 2, 6)
            );
            session.finish("");
        }
    }
}

#[test]
fn escape_limits_count_parameter_and_intermediate_bytes_only() {
    for (introducer, fill, final_byte) in
        [("\x1b[", "0", "m"), ("\x1b[", " ", "q"), ("\x1b", "(", "B")]
    {
        for body_len in 4093..=4097 {
            let session = Session::all(20, 4);
            let input = format!("{introducer}{}{final_byte}", fill.repeat(body_len));
            let status = if body_len <= 4096 { 0 } else { 2 };
            let mut estimate = 0;
            unsafe {
                let (data, len) = (input.as_ptr(), input.len() as u32);
                assert_eq!(
                    tc_preflight(session.display.0, 0, 0, data, len, 1, &mut estimate),
                    status
                );
            }
            session.assert_feed_status(input.as_bytes(), 1, status);
        }
    }
}

#[test]
fn csi_limits_reject_before_editing_the_prefix() {
    for (byte, limit) in [("0", 4096), (";", 31), (":", 15)] {
        let session = Session::all(20, 4);
        let params = byte.repeat(limit);
        let input = format!("X\x1b[{params}{byte}m");
        session.assert_feed_status(input.as_bytes(), 1, 2);
        assert_eq!(session.display.snapshot().row_count, 0);
        let input = format!("A\x1b[{params}mB");
        assert_eq!(
            session.receive(0, input.as_bytes()).1,
            format!("A!![[SGR:{params}]]!!B").as_bytes()
        );
        session.finish("AB");
    }
}

#[test]
fn sgr_distinguishes_empty_zero_padded_and_overflowing_fields() {
    let session = Session::all(20, 4);
    let input =
        b"\x1b[31mA\x1b[38;5;mB\x1b[38;5;00mC\x1b[0031mD\x1b[4294967328mE\x1b[38;05;196mF\x1b[mG";
    session.receive(0, input);
    let row = session.first_snapshot_row();
    assert!(row.cell_count >= 7);
    let cells = unsafe { slice::from_raw_parts(row.cells, 7) };
    let red = 0x01cd0000;
    assert_eq!(
        cells.iter().map(|cell| cell.foreground).collect::<Vec<_>>(),
        [red, red, 0x01000000, red, red, 0x01ff0000, 0]
    );
    session.finish("ABCDEFG");
}

fn check_retained(display: &Handle) {
    let expected = [
        ("a       界", 0, 1),
        ("Z", 9, 0),
        ("123456789", 0, 1),
        ("界", 9, 0),
    ];
    check_history(display, 1, &expected);
}

#[track_caller]
fn check_history(display: &Handle, history: i32, expected: &[(&str, i64, u32)]) {
    unsafe {
        let view = display.snapshot();
        assert_eq!((view.screen_start, view.row_count as usize), (history, expected.len()));
        let rows = slice::from_raw_parts(view.rows, view.row_count as usize);
        for (row, &(text, offset, soft)) in rows.iter().zip(expected) {
            let actual = slice::from_raw_parts(row.text, row.text_length as usize);
            assert_eq!(String::from_utf16(actual).unwrap(), text);
            assert_eq!((row.logical_offset, row.soft_wrap), (offset, soft));
        }
        let mut built = 0;
        assert_eq!(tc_history_prepare(display.0, 31, 37, 1, &mut built), 0);
        let mut fragments = [const { MaybeUninit::uninit() }; 32];
        let mut page = Default::default();
        assert_eq!(
            tc_history_read(
                display.0,
                ptr::null(),
                ptr::null(),
                32,
                65536,
                65536,
                fragments.as_mut_ptr(),
                &mut page
            ),
            0
        );
        assert_eq!(page.count as usize, expected.len());
        for (slot, &(text, offset, _)) in fragments.iter().zip(expected) {
            let f = slot.assume_init_ref();
            let actual = slice::from_raw_parts(f.text, f.length as usize);
            assert_eq!(String::from_utf16(actual).unwrap(), text);
            assert_eq!((f.position.offset, f.cluster_offset), (offset, offset));
        }
    }
}

#[test]
fn line_and_full_display_erases_and_invalid_margins_leave_wrap_pending() {
    for (edit, body) in [
        ("K", "ABCX"),
        ("1K", "X"),
        ("2K", "X"),
        ("2J", "X"),
        ("3;2r", "ABCDX"),
    ] {
        let session = Session::all(4, 3);
        session.receive(0, b"ABCD");
        session.receive(0, format!("\x1b[{edit}").as_bytes());
        let (_, _, replies) = session.receive_with_replies(0, b"X\x1b[6n", 0);
        assert_eq!(replies, b"\x06\x1b[2;2R", "CSI {edit}");
        session.finish(body);
    }
}

#[test]
fn column_edits_at_either_scroll_margin_keep_wrapped_history_and_unwritten_output_in_sync() {
    for (row, edit, changed) in [
        (2, "@", "E FG"), (2, "P", "EGH "), (2, "X", "E GH"),
        (3, "@", "I JK"), (3, "P", "IKL "), (3, "X", "I KL"),
    ] {
        for line_ending in [false, true] {
            let session = Session::all(4, 4);
            session.receive(0, b"ABCDEFGHIJKLMNOP\x1b[2;3r");
            session.receive(0, format!("\x1b[{row};2H\x1b[{edit}").as_bytes());
            let mut expected = [("ABCD", 0, 1), ("EFGH", 4, 1), ("IJKL", 8, 1), ("MNOP", 12, 0)];
            expected[row - 1].0 = changed;
            check_history(&session.display, 0, &expected);
            let body = expected.map(|(text, _, _)| text).concat();
            if line_ending {
                session.receive_terminal(b"\x1b[4;4H\r\n", &format!("{body}\r\n"));
                session.finish("");
            } else {
                session.finish(&body);
            }
        }
    }
}

#[test]
fn wide_tabs_and_erasure_keep_history_positions_and_terminal_bytes_on_round_trip() {
    for width in [3, 5, 13] {
        let session = Session::all(10, 3);
        session.receive_terminal("a\t界Z\r\n".as_bytes(), "a\t界Z\r\n");
        session.receive(0, "123456789界Q\x1b[D\x1b[K".as_bytes());
        check_retained(&session.display);
        for columns in [width, 10] {
            let out = session.display.prepare_resize(columns, 3).apply(0);
            assert_eq!(out.terminal_length, 0);
        }
        check_retained(&session.display);
        session.finish("123456789界");
    }
}

#[test]
fn rep_tracks_emoji_joiners_beyond_the_stored_prefix() {
    let prefix = format!("👩{}", "\u{301}".repeat(255));
    let suffix = "\u{200d}💻";
    let session = Session::all(20, 4);
    assert_eq!(session.receive(0, prefix.as_bytes()).1, prefix.as_bytes());
    assert_eq!(session.receive(0, suffix.as_bytes()).1, suffix.as_bytes());
    assert_eq!(session.receive(0, b"\x1b[b").1, b"!![[REP]]!!");
    let expected = prefix.repeat(2);
    assert_eq!(session.first_row(), expected);
    session.finish(&expected);
}
