use std::{mem::MaybeUninit, slice};
use tabtty_terminal::*;

#[path = "support/effects.rs"]
mod effects;
#[path = "support/feed.rs"]
mod feed;
#[path = "support/handle.rs"]
mod handle;
#[path = "support/history.rs"]
mod history;
use handle::Handle;
#[path = "support/formats.rs"]
pub mod formats;
use formats::{ALL_FORMATS, TERMINAL};
#[path = "support/display.rs"]
mod display;
#[path = "support/recording.rs"]
mod recording;
use recording::Session;
#[path = "support/recording_script.rs"]
mod recording_script;
use recording_script::{ExpectedReceive, RecordingScript};

impl Session {
    fn all(columns: i32, rows: i32) -> Self {
        Self::recording(Handle::create(columns, rows, 100, 0, false), ALL_FORMATS)
    }

    #[track_caller]
    fn receive(&self, source: u32, input: &[u8], text: &str) -> u64 {
        self.receive_step(source, 0, ExpectedReceive::new(input, text.as_bytes(), "", b""))
    }

    #[track_caller]
    fn receive_step(&self, source: u32, pending: u32, step: ExpectedReceive) -> u64 {
        let input = step.input;
        unsafe {
            let flags = TERMINAL | pending << 8;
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
            let out = self.display.feed(source, input, flags, &step.replies);
            effects::assert_recording(&out, &step.text, &step.terminal);
            assert_eq!(tc_set_limit(self.display.0, u64::MAX), 0);
            plan.display_bytes
        }
    }

    #[track_caller]
    fn assert_feed_rejected(&self, input: &[u8], flags: u32, expected: i32) {
        assert_ne!(expected, 0);
        effects::expect_empty(expected, |out| unsafe {
            tc_feed(self.display.0, 0, input.as_ptr(), input.len() as u32, flags, out)
        });
    }

    #[track_caller]
    fn receive_split(&self, script: &RecordingScript, split: usize) {
        let len = script.input().len();
        assert!((1..=len).contains(&split));
        for range in [0..split, split..len] {
            if range.is_empty() { continue; }
            self.receive_step(0, 0, script.expected(range));
        }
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
    fn receive_text(&self, input: &[u8], expected: &str) {
        self.receive(0, input, expected);
    }

    #[track_caller]
    fn receive_terminal(&self, input: &[u8], text: &str, terminal: &str) {
        self.receive_step(0, 0, ExpectedReceive::new(input, text.as_bytes(), terminal, b""));
    }
}

#[test]
fn rep_uses_the_bounded_prefix_and_tracks_the_next_boundary_per_source() {
    for count in [255, 256, 257] {
        let cluster = format!("a{}", "\u{301}".repeat(count - 1));
        let prefix = format!("a{}", "\u{301}".repeat(count.min(256) - 1));
        let mut script = RecordingScript::literal(&cluster);
        script.push(b"\x1b[b", "!![[REP]]!!", "");
        script.append_literal(&cluster);
        script.append_text(&[(b"B", "B"), (b"\x1b[b", "!![[REP]]!!")]);
        let len = script.input().len();
        for chunk_size in [len, 17] {
            let session = Session::all(20, 4);
            for step in script.chunks(chunk_size) {
                session.receive_step(0, 0, step);
            }
            session.receive(1, b"Q", "Q");
            let mut charge = 0;
            unsafe {
                assert_eq!(
                    tc_preflight(
                        session.display.0,
                        0,
                        1,
                        b"\x1b[2b".as_ptr(),
                        4,
                        TERMINAL,
                        &mut charge
                    ),
                    0
                );
            }
            let actual = session.receive(0, b"\x1b[2b", "!![[REP:2]]!!");
            assert_eq!(actual, charge);
            session.receive(1, b"\x1b[2b", "!![[REP:2]]!!");
            let expected = format!("{prefix}{prefix}{prefix}BBQBBQQ");
            assert_eq!(session.first_row(), expected);
            session.stop(&expected);
        }
    }
}

#[test]
fn rep_over_budget_rejects_the_whole_edit_and_keeps_the_previous_graphic() {
    let session = Session::all(20, 4);
    session.receive_text(b"A", "A");
    let input = format!("B{}\x1b[1024b\x1b[1024b\x1b[1024b", "\u{301}".repeat(256));
    session.assert_feed_rejected(input.as_bytes(), TERMINAL, 3);
    assert_eq!(session.first_row(), "A");
    session.receive_text(b"\x1b[b", "!![[REP]]!!");
    assert_eq!(session.first_row(), "AA");
    session.stop("AA");
}

#[test]
fn rep_freezes_a_graphic_for_all_copies_and_ignores_an_empty_source() {
    let session = Session::all(20, 4);
    session.receive_text("a\u{301}".as_bytes(), "a\u{301}");
    session.receive(1, b"\x1b[2b", "!![[REP:2]]!!");
    session.receive_text(b"\x1b[2", "");
    session.receive_text(b"b", "!![[REP:2]]!!");
    let expected = "a\u{301}a\u{301}a\u{301}";
    assert_eq!(session.first_row(), expected);
    session.stop(expected);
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
        let script = RecordingScript::text(&[
            (b"A", "A"), (format!("\x1b[{sequence}").as_bytes(), marker), (b"B", "B"),
        ]);
        for split in 1..=script.input().len() {
            let session = Session::all(20, 4);
            session.receive_split(&script, split);
            assert_eq!(session.first_row(), expected);
            session.stop(expected);
        }
    }
}

#[test]
fn queries_reserve_reply_slots_before_any_display_edit() {
    let session = Session::all(20, 4);
    let input = b"X\x1b[005n";
    for (pending, input) in [(128, input.as_slice()), (127, b"X\x1b[6n\x1b[005n")] {
        let flags = TERMINAL | (pending << 8);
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
        session.assert_feed_rejected(input, flags, 4);
        let view = session.display.snapshot();
        assert_eq!((view.row_count, view.cursor_column), (0, 0));
    }
    session.receive_step(0, 127, ExpectedReceive::new(input, b"X!![[DSR:005]]!!", "", b"\x04\x1b[0n"));
    session.stop("X");
}

#[track_caller]
fn check_positioned_csi_splits(sequence: &str, marker: &str, replies: &[u8], check: impl Fn(&Session)) {
    let text = format!("!![[{marker}]]!!");
    let mut script = RecordingScript::new(&[]);
    script.push_with_reply(format!("\x1b[{sequence}").as_bytes(), &text, "", replies);
    for split in 1..=script.input().len() {
        let session = Session::all(20, 4);
        session.receive_text(b"\x1b[3;7H", "!![[CUP:3;7]]!!");
        session.receive_split(&script, split);
        check(&session);
        session.stop("");
    }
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
        check_positioned_csi_splits(sequence, marker, expected.as_bytes(), |session| {
            let screen = state(session);
            assert_eq!((screen.cursor_row, screen.cursor_column), (2, 6));
        });
    }
}

// Independent ScreenState ABI values. SnapshotView uses a different flag layout.
mod screen_flags {
    pub const CURSOR_VISIBLE: u32 = 1;
    pub const ALTERNATE_SCREEN: u32 = 2;
    pub const APPLICATION_CURSOR: u32 = 4;
    pub const APPLICATION_KEYPAD: u32 = 8;
    pub const BRACKETED_PASTE: u32 = 16;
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
    let key_modes = screen_flags::APPLICATION_CURSOR | screen_flags::APPLICATION_KEYPAD;
    let modes = (state(session).flags & key_modes) >> screen_flags::APPLICATION_CURSOR.trailing_zeros();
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
    session.receive_text(b"\x1b[?001;?025h\x1b[?4294967297h\x1b[1h",
        "!![[UNK:hex=1B5B3F3030313B3F30323568]]!!!![[SM:?4294967297]]!!!![[SM:1]]!!");
    assert_eq!(up(&session), b"\x1b[A");
    session.receive_text(b"\x1b[?0001h", "!![[SM:?0001]]!!");
    assert_eq!(up(&session), b"\x1bOA");
    session.receive_text(b"\x1b[?0001l", "!![[RM:?0001]]!!");
    assert_eq!(up(&session), b"\x1b[A");
    session.receive_text(b"\x1b[003C\x1b[?001;09999;01049h", "!![[CUF:003]]!!!![[SM:?001;09999;01049]]!!");
    assert_ne!(state(&session).flags & screen_flags::ALTERNATE_SCREEN, 0);
    assert_eq!(up(&session), b"\x1bOA");
    session.receive_text(b"\x1b[?01049l", "!![[RM:?01049]]!!");
    assert_eq!(state(&session).flags & screen_flags::ALTERNATE_SCREEN, 0);
    assert_eq!(state(&session).cursor_column, 3);
    session.receive_text(b"\x1b[s\x1b[3C\x1b[000s\x1b[3C\x1b[000u",
        r#"!![[CSI:"s"]]!!!![[CUF:3]]!!!![[CSI:"000s"]]!!!![[CUF:3]]!!!![[CSI:"000u"]]!!"#);
    assert_eq!(state(&session).cursor_column, 9);
    session.receive_text(b"\x1b[u", r#"!![[CSI:"u"]]!!"#);
    assert_eq!(state(&session).cursor_column, 3);
    session.stop("");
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
                let text = format!("!![[{name}:{param}]]!!");
                let script = RecordingScript::text(&[(format!("\x1b[{param}{command}").as_bytes(), &text)]);
                for split in 1..=script.input().len() {
                    let session = Session::all(20, 4);
                    if mode == 6 {
                        session.receive_text(b"\x1b[2;4r", r#"!![[CSI:"2;4r"]]!!"#);
                    }
                    session.receive_text(b"\x1b[3C", "!![[CUF:3]]!!");
                    if mode != 1048 || !set {
                        let prepare = if set { "RM" } else { "SM" };
                        session.receive_text(format!("\x1b[{prefix}{mode}{before}").as_bytes(),
                            &format!("!![[{prepare}:{prefix}{mode}]]!!"));
                    }
                    if mode == 1048 {
                        session.receive_text(b"\x1b[2C", "!![[CUF:2]]!!");
                    }
                    session.receive_split(&script, split);
                    verify_mode(&session, mode, set);
                }
            }
        }
    }
}

fn verify_mode(session: &Session, mode: u32, set: bool) {
    let screen = state(session);
    match mode {
        1 => assert_eq!(screen.flags & screen_flags::APPLICATION_CURSOR != 0, set),
        25 => assert_eq!(screen.flags & screen_flags::CURSOR_VISIBLE != 0, set),
        2004 => assert_eq!(screen.flags & screen_flags::BRACKETED_PASTE != 0, set),
        9 | 1000 | 1002 | 1003 => {
            assert_eq!(screen.mouse_tracking, if set { mode } else { 0 })
        }
        1006 => assert_eq!(screen.mouse_tracking >> 31, u32::from(set)),
        47 | 1047 | 1049 => {
            assert_eq!(screen.flags & screen_flags::ALTERNATE_SCREEN != 0, set);
            if mode == 1049 && !set {
                assert_eq!(screen.cursor_column, 3);
            }
        }
        1048 => {
            if set {
                session.receive_text(b"\x1b[2C\x1b[?1048l", "!![[CUF:2]]!!!![[RM:?1048]]!!");
                assert_eq!(state(session).cursor_column, 5);
            } else {
                assert_eq!(screen.cursor_column, 3);
            }
        }
        6 => assert_eq!(screen.cursor_row, i32::from(set)),
        4 => {
            session.receive_text(b"\rAB\rX", "\rAB\rX");
            let expected = if set { "XAB" } else { "XB" };
            assert_eq!(session.first_row(), expected);
            session.stop(expected);
            return;
        }
        7 => {
            session.receive_text(b"\x1b[20GAB", "!![[CHA:20]]!!AB");
            assert_eq!(state(session).cursor_row, i32::from(set));
            session.stop(if set { "AB" } else { "B" });
            return;
        }
        20 => {
            session.receive_terminal(b"\n", "\n", "\n");
            assert_eq!(state(session).cursor_column, if set { 0 } else { 3 });
        }
        _ => unreachable!(),
    }
    session.stop("");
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
            let color_text = format!("!![[SGR:{key}{selector};1]]!!");
            let reset_text = format!("!![[SGR:{reset}]]!!");
            let script = RecordingScript::text(&[
                (format!("\x1b[{key}{selector};1m").as_bytes(), &color_text), (b"X", "X"),
                (format!("\x1b[{reset}m").as_bytes(), &reset_text), (b"Y", "Y"),
                (b"\x1b[m", "!![[SGR]]!!"), (b"Z", "Z"),
            ]);
            for split in 1..=script.input().len() {
                let session = Session::all(20, 4);
                session.receive_split(&script, split);
                let row = session.first_snapshot_row();
                assert!(row.cell_count >= 3);
                let cells = unsafe { slice::from_raw_parts(row.cells, 3) };
                for (cell, (colors, bold)) in
                    cells.iter().zip([(pair, 1), ((0, 0), 1), ((0, 0), 0)])
                {
                    assert_eq!(
                        (cell.foreground, cell.background),
                        colors,
                        "SGR {key}{selector} at {split}"
                    );
                    assert_eq!(cell.flags & 1, bold);
                }
                session.stop("XYZ");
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
        session.assert_feed_rejected(input.as_bytes(), TERMINAL, 2);
        assert_eq!(session.display.snapshot().row_count, 0);
        session.stop("");
    }
    let session = Session::all(20, 4);
    let zeros = "0".repeat(4095);
    let query = format!("\x1b[{zeros}5n");
    session.receive_step(0, 0, ExpectedReceive::new(query.as_bytes(),
        format!("!![[DSR:{zeros}5]]!!").as_bytes(), "", b"\x04\x1b[0n"));
    let mode = format!("?{}1", "0".repeat(4094));
    session.receive_text(format!("\x1b[{mode}h").as_bytes(), &format!("!![[SM:{mode}]]!!"));
    assert_eq!(up(&session), b"\x1bOA");
    let color = format!("38;{}5;196", "0".repeat(4088));
    session.receive_text(format!("\x1b[{color}mA").as_bytes(), &format!("!![[SGR:{color}]]!!A"));
    let row = session.first_snapshot_row();
    assert!(row.cell_count > 0);
    assert_eq!(unsafe { (*row.cells).foreground }, 0x01ff0000);
    session.stop("A");
}

#[test]
fn mixed_mode_lists_preserve_the_original_marker_and_primary_cursor_at_every_split() {
    for (sequence, marker, applied) in [
        ("?1;9999;1049h", "SM:?1;9999;1049", true),
        ("?001;09999;01049h", "SM:?001;09999;01049", true),
        ("?001;?025h", "UNK:hex=1B5B3F3030313B3F30323568", false),
        ("?4294967297h", "SM:?4294967297", false),
    ] {
        check_positioned_csi_splits(sequence, marker, b"", |session| {
            let modes = screen_flags::ALTERNATE_SCREEN | screen_flags::APPLICATION_CURSOR;
            assert_eq!(state(session).flags & modes, if applied { modes } else { 0 });
            if applied {
                session.receive_text(b"\x1b[?01049l", "!![[RM:?01049]]!!");
            }
            let primary = state(session);
            assert_eq!(
                (primary.flags & screen_flags::ALTERNATE_SCREEN, primary.cursor_row, primary.cursor_column),
                (0, 2, 6)
            );
        });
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
                    tc_preflight(session.display.0, 0, 0, data, len, TERMINAL, &mut estimate),
                    status
                );
            }
            if status == 0 {
                let marker = match final_byte {
                    "m" => format!("!![[SGR:{}]]!!", "0".repeat(body_len)),
                    "q" => format!("!![[UNK:hex=1B5B{}71]]!!", "20".repeat(body_len)),
                    "B" => format!("!![[UNK:hex=1B{}42]]!!", "28".repeat(body_len)),
                    _ => unreachable!(),
                };
                session.receive_text(input.as_bytes(), &marker);
            } else {
                session.assert_feed_rejected(input.as_bytes(), TERMINAL, status);
            }
            session.stop("");
        }
    }
}

#[test]
fn csi_limits_reject_before_editing_the_prefix() {
    for (byte, limit) in [("0", 4096), (";", 31), (":", 15)] {
        let session = Session::all(20, 4);
        let params = byte.repeat(limit);
        let input = format!("X\x1b[{params}{byte}m");
        session.assert_feed_rejected(input.as_bytes(), TERMINAL, 2);
        assert_eq!(session.display.snapshot().row_count, 0);
        let input = format!("A\x1b[{params}mB");
        session.receive_text(input.as_bytes(), &format!("A!![[SGR:{params}]]!!B"));
        session.stop("AB");
    }
}

#[test]
fn sgr_distinguishes_empty_zero_padded_and_overflowing_fields() {
    let script = RecordingScript::text(&[
        (b"\x1b[31m", "!![[SGR:31]]!!"), (b"A", "A"),
        (b"\x1b[38;5;m", "!![[SGR:38;5;]]!!"), (b"B", "B"),
        (b"\x1b[38;5;00m", "!![[SGR:38;5;00]]!!"), (b"C", "C"),
        (b"\x1b[0031m", "!![[SGR:0031]]!!"), (b"D", "D"),
        (b"\x1b[4294967328m", "!![[SGR:4294967328]]!!"), (b"E", "E"),
        (b"\x1b[38;05;196m", "!![[SGR:38;05;196]]!!"), (b"F", "F"),
        (b"\x1b[3?m", "!![[UNK:hex=1B5B333F6D]]!!"), (b"G", "G"),
        (b"\x1b[m", "!![[SGR]]!!"), (b"H", "H"),
    ]);
    for size in [script.input().len(), 1] {
        let session = Session::all(20, 4);
        for step in script.chunks(size) {
            session.receive_step(0, 0, step);
        }
        let row = session.first_snapshot_row();
        assert!(row.cell_count >= 8);
        let cells = unsafe { slice::from_raw_parts(row.cells, 8) };
        let red = 0x01cd0000;
        assert_eq!(
            cells.iter().map(|cell| cell.foreground).collect::<Vec<_>>(),
            [red, red, 0x01000000, red, red, 0x01ff0000, 0x01ff0000, 0]
        );
        session.stop("ABCDEFGH");
    }
}

#[test]
fn cursor_style_requires_an_explicit_in_range_field() {
    let session = Session::all(20, 4);
    for (parameter, shape) in [("5", 2), ("", 2), ("4294967296", 2), ("00", 0)] {
        session.receive_text(format!("\x1b[{parameter} q").as_bytes(),
            &format!(r#"!![[CSI:"{parameter} q"]]!!"#));
        assert_eq!(state(&session).cursor_shape, shape);
    }
    session.stop("");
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
    let logical_ids = unsafe {
        let view = display.snapshot();
        assert_eq!((view.screen_start, view.row_count as usize), (history, expected.len()));
        let rows = slice::from_raw_parts(view.rows, view.row_count as usize);
        for (row, &(text, offset, soft)) in rows.iter().zip(expected) {
            let actual = slice::from_raw_parts(row.text, row.text_length as usize);
            assert_eq!(String::from_utf16(actual).unwrap(), text);
            assert_eq!((row.logical_offset, row.soft_wrap), (offset, soft));
        }
        for pair in rows.windows(2) {
            assert_eq!(pair[0].logical_id == pair[1].logical_id, pair[0].soft_wrap != 0,
                "only a soft wrap continues the same logical line");
        }
        rows.iter().map(|row| row.logical_id).collect::<Vec<_>>()
    };
    let page = display.history();
    assert_eq!(page.view.count as usize, expected.len());
    for (index, (fragment, &(text, offset, _))) in page.fragments.iter().zip(expected).enumerate() {
        assert_eq!(fragment.at.line, logical_ids[index], "logical line at row {index}");
        assert_eq!(fragment.text, text);
        assert_eq!((fragment.at.offset, fragment.stored), (offset, offset));
    }
}

#[test]
fn index_stops_at_the_screen_edge_below_a_partial_region_and_wrap_reuses_the_row() {
    let session = Session::all(3, 5);
    session.receive_text(b"\x1b[1;2r\x1b[4;1H", r#"!![[CSI:"1;2r"]]!!!![[CUP:4;1]]!!"#);
    for _ in 0..2 {
        session.receive_step(0, 0, ExpectedReceive::new(
            b"\x1bD\x1b[6n", br#"!![[ESC:"D"]]!!!![[DSR:6]]!!"#, "", b"\x06\x1b[5;1R",
        ));
    }
    session.receive_terminal(b"ABCX\r\n", "ABCX\r\n", "XBC\r\n");
    session.stop("");
}

#[test]
fn display_controls_cancel_wrap_and_break_the_grapheme_at_the_right_margin() {
    for (control, text, replaced, combining) in [
        (b'\t', "\t", "ABCX", "ABC\u{301}"),
        (8, "!![[BS]]!!", "ABXD", "AB\u{301}D"),
        (b'\r', "\r", "XBCD", "\u{301}BCD"),
    ] {
        for (next, expected) in [("X", replaced), ("\u{301}", combining)] {
            let session = Session::all(4, 3);
            session.receive_text(b"ABCD", "ABCD");
            session.receive_text(&[control], text);
            session.receive_text(next.as_bytes(), next);
            assert_eq!(session.first_row(), expected);
            session.stop(expected);
        }
    }
}

#[test]
fn cursor_tab_commands_move_between_stops_without_recording_tabs() {
    let session = Session::all(20, 3);
    session.receive_text(b"A\x1b[2I\x1b[ZX", "A!![[CHT:2]]!!!![[CBT]]!!X");
    assert_eq!(session.first_row(), "A       X");
    session.stop("A       X");
}

#[test]
fn pending_wrap_after_erases_and_invalid_margins() {
    let right_margin = b"\x06\x1b[1;4R";
    let wrapped = b"\x06\x1b[2;2R";
    for (edit, marker, cursor, body) in [
        ("J", "ED", right_margin, "ABCX"),
        ("0J", "ED:0", right_margin, "ABCX"),
        ("1J", "ED:1", right_margin, "X"),
        ("K", "EL", wrapped, "ABCX"),
        ("1K", "EL:1", wrapped, "X"),
        ("2K", "EL:2", wrapped, "X"),
        ("2J", "ED:2", wrapped, "X"),
        ("3;2r", r#"CSI:"3;2r""#, wrapped, "ABCDX"),
    ] {
        let session = Session::all(4, 3);
        session.receive_text(b"ABCD", "ABCD");
        session.receive_text(format!("\x1b[{edit}").as_bytes(), &format!("!![[{marker}]]!!"));
        session.receive_step(0, 0, ExpectedReceive::new(b"X\x1b[6n", b"X!![[DSR:6]]!!", "", cursor));
        session.stop(body);
    }
}

#[test]
fn column_edits_at_either_scroll_margin_keep_wrapped_history_and_unwritten_output_in_sync() {
    for (row, edit, marker, changed) in [
        (2, "@", "ICH", "E FG"), (2, "P", "DCH", "EGH "), (2, "X", "ECH", "E GH"),
        (3, "@", "ICH", "I JK"), (3, "P", "DCH", "IKL "), (3, "X", "ECH", "I KL"),
    ] {
        for line_ending in [false, true] {
            let session = Session::all(4, 4);
            session.receive_text(b"ABCDEFGHIJKLMNOP\x1b[2;3r", r#"ABCDEFGHIJKLMNOP!![[CSI:"2;3r"]]!!"#);
            session.receive_text(format!("\x1b[{row};2H\x1b[{edit}").as_bytes(),
                &format!("!![[CUP:{row};2]]!!!![[{marker}]]!!"));
            let mut expected = [("ABCD", 0, 1), ("EFGH", 4, 1), ("IJKL", 8, 1), ("MNOP", 12, 0)];
            expected[row - 1].0 = changed;
            check_history(&session.display, 0, &expected);
            let body = expected.map(|(text, _, _)| text).concat();
            if line_ending {
                session.receive_terminal(b"\x1b[4;4H\r\n", "!![[CUP:4;4]]!!\r\n", &format!("{body}\r\n"));
                session.stop("");
            } else {
                session.stop(&body);
            }
        }
    }
}

#[test]
fn wide_tabs_and_erasure_keep_history_positions_and_terminal_bytes_on_round_trip() {
    for width in [3, 5, 13] {
        let session = Session::all(10, 3);
        session.receive_terminal("a\t界Z\r\n".as_bytes(), "a\t界Z\r\n", "a\t界Z\r\n");
        session.receive_text("123456789界Q\x1b[D\x1b[K".as_bytes(), "123456789界Q!![[CUB]]!!!![[EL]]!!");
        check_retained(&session.display);
        for columns in [width, 10] {
            let out = session.display.prepare_resize(columns, 3).apply(0);
            effects::assert_empty(&out);
        }
        check_retained(&session.display);
        session.stop("123456789界");
    }
}

#[test]
fn rep_tracks_emoji_joiners_beyond_the_stored_prefix() {
    let prefix = format!("👩{}", "\u{301}".repeat(255));
    let suffix = "\u{200d}💻";
    let session = Session::all(20, 4);
    session.receive_text(prefix.as_bytes(), &prefix);
    session.receive_text(suffix.as_bytes(), &suffix);
    session.receive_text(b"\x1b[b", "!![[REP]]!!");
    let expected = prefix.repeat(2);
    assert_eq!(session.first_row(), expected);
    session.stop(&expected);
}
