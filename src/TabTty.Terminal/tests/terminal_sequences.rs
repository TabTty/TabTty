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
use formats::{ALL_FORMATS, ERASE_BACKGROUNDS, TERMINAL};
#[path = "support/display.rs"]
mod display;
#[path = "support/recording.rs"]
mod recording;
#[path = "support/receive.rs"]
mod receive;
use recording::Session;
#[path = "support/recording_script.rs"]
mod recording_script;
use recording_script::{ExpectedReceive, RecordingScript};

impl Session {
    fn all(columns: i32, rows: i32) -> Self {
        Self::recording(Handle::create(columns, rows, 100, 0, false), ALL_FORMATS)
    }

    #[track_caller]
    fn resize_normal_at_limit(&self, width: i32, height: i32, parked: bool, on_park: &str) {
        if parked {
            self.receive_terminal(b"\x1b[?47h", "!![[SM:?47]]!!", on_park);
        }
        self.display.resize_at_advertised_limit(width, height);
        if parked { self.receive_text(b"\x1b[?47l", "!![[RM:?47]]!!"); }
    }

    #[track_caller]
    fn receive(&self, source: u32, input: &[u8], text: &str) -> u64 {
        self.receive_step(source, 0, ExpectedReceive::new(input, text.as_bytes(), "", b""))
    }

    #[track_caller]
    fn receive_step(&self, source: u32, pending: u32, step: ExpectedReceive) -> u64 {
        let input = step.input;
        let flags = TERMINAL | pending << 8;
        self.display.with_receive_plan(source, input, flags, 1, |_, _| {
            let out = self.display.feed(source, input, flags, &step.replies);
            unsafe { effects::assert_recording(&out, &step.text, &step.terminal); }
        })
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

    fn first_row(&self) -> String {
        let view = self.display.snapshot();
        assert!(view.row_count > 0);
        unsafe {
            let row = &*view.rows;
            String::from_utf16(slice::from_raw_parts(row.text, row.text_length as usize)).unwrap()
        }
    }

    fn first_row_identity(&mut self) -> (i64, i64) {
        let (row, _) = self.snapshot_rows().next().unwrap();
        (row.id, row.display_revision)
    }

    fn snapshot_rows(&mut self) -> impl Iterator<Item = (&RowView, &[CellView])> {
        let view = self.display.snapshot();
        // The exclusive session borrow prevents another native operation
        // from invalidating the rows or their cells while slices are live.
        unsafe {
            slice::from_raw_parts(view.rows, view.row_count as usize).iter()
                .map(|row| (row, slice::from_raw_parts(row.cells, row.cell_count as usize)))
        }
    }

    #[track_caller]
    fn first_cells(&mut self) -> &[CellView] {
        self.snapshot_rows().next().expect("missing first row").1
    }

    #[track_caller]
    fn receive_text(&self, input: &[u8], expected: &str) {
        self.receive(0, input, expected);
    }

    #[track_caller]
    fn receive_terminal(&self, input: &[u8], text: &str, terminal: &str) {
        self.receive_step(0, 0, ExpectedReceive::new(input, text.as_bytes(), terminal, b""));
    }

    #[track_caller]
    fn repaint_right_margin(&self, colored: bool) {
        if colored { self.receive_text(b"\x1b[44m", "!![[SGR:44]]!!"); }
        self.receive_text(b"\x1b[J\x1b[m\x1b[J", "!![[ED]]!!!![[SGR]]!!!![[ED]]!!");
    }

    #[track_caller]
    fn check_painted_blanks(&mut self, color: u32, expected: &[&[usize]]) {
        let actual: Vec<Vec<_>> = self.snapshot_rows().map(|(_, cells)| {
            cells.iter().enumerate().filter_map(|(column, cell)| {
                if cell.background == 0 { return None; }
                assert_eq!((cell.width, cell.foreground, cell.background, cell.flags), (0, 0, color, 0));
                Some(column + 1)
            }).collect()
        }).collect();
        assert_eq!(actual, expected);
    }

    #[track_caller]
    fn fill_history_with_index(&self, repetitions: usize) {
        let lines = format!("Z\x1bE{}", "Q\x1bE".repeat(repetitions));
        let text = format!(r#"Z!![[ESC:"E"]]!!{}"#, r#"Q!![[ESC:"E"]]!!"#.repeat(repetitions));
        self.receive_text(lines.as_bytes(), &text);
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
fn rep_and_display_retain_256_supplementary_scalars_in_one_cluster() {
    let prefix = format!("😀{}", "\u{e0100}".repeat(255));
    let received = format!("{prefix}\u{e0101}");
    let session = Session::all(20, 4);
    session.receive_text(received.as_bytes(), &received);
    session.receive_text(b"\x1b[b", "!![[REP]]!!");
    let expected = prefix.repeat(2);
    assert_eq!(session.first_row(), expected);
    session.stop(&expected);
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
        session.display.plan_receive(0, input, flags, 1, 4);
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
                let mut session = Session::all(20, 4);
                session.receive_split(&script, split);
                let cells = &session.first_cells()[..3];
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
    let mut session = Session::all(20, 4);
    let zeros = "0".repeat(4095);
    let query = format!("\x1b[{zeros}5n");
    session.receive_step(0, 0, ExpectedReceive::new(query.as_bytes(),
        format!("!![[DSR:{zeros}5]]!!").as_bytes(), "", b"\x04\x1b[0n"));
    let mode = format!("?{}1", "0".repeat(4094));
    session.receive_text(format!("\x1b[{mode}h").as_bytes(), &format!("!![[SM:{mode}]]!!"));
    assert_eq!(up(&session), b"\x1bOA");
    let color = format!("38;{}5;196", "0".repeat(4088));
    session.receive_text(format!("\x1b[{color}mA").as_bytes(), &format!("!![[SGR:{color}]]!!A"));
    assert_eq!(session.first_cells()[0].foreground, 0x01ff0000);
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
        let mut session = Session::all(20, 4);
        for step in script.chunks(size) {
            session.receive_step(0, 0, step);
        }
        let cells = &session.first_cells()[..8];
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
    check_history_with_unused_rows(display, history, expected, 0);
}

#[track_caller]
fn check_history_with_unused_rows(display: &Handle, history: i32, expected: &[(&str, i64, u32)], unused_rows: usize) {
    let logical_ids = check_display_rows(display, history, expected, unused_rows);
    check_history_text(display, &logical_ids, expected);
}

#[track_caller]
fn check_display_rows(display: &Handle, history: i32, expected: &[(&str, i64, u32)], unused_rows: usize) -> Vec<i64> {
    unsafe {
        let view = display.snapshot();
        assert_eq!((view.screen_start, view.row_count as usize), (history, expected.len() + unused_rows));
        let rows = slice::from_raw_parts(view.rows, view.row_count as usize);
        let (rows, unused) = rows.split_at(expected.len());
        for row in unused {
            assert_eq!((row.display_only, row.text_length, row.soft_wrap), (1, 0, 0));
        }
        for (row, &(text, offset, soft)) in rows.iter().zip(expected) {
            assert_eq!(row.display_only, 0);
            let actual = slice::from_raw_parts(row.text, row.text_length as usize);
            assert_eq!(String::from_utf16(actual).unwrap(), text);
            assert_eq!((row.logical_offset, u32::from(row.soft_wrap)), (offset, soft));
        }
        for pair in rows.windows(2) {
            assert_eq!(pair[0].logical_id == pair[1].logical_id, pair[0].soft_wrap != 0,
                "only a soft wrap continues the same logical line");
        }
        rows.iter().map(|row| row.logical_id).collect()
    }
}

#[track_caller]
fn check_history_text(display: &Handle, logical_ids: &[i64], expected: &[(&str, i64, u32)]) {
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

const RED: u32 = 0x01cd0000;
const BLUE: u32 = 0x010000ee;

fn erase_session(columns: i32, alternate: bool) -> Session {
    let session = Session::all(columns, 3);
    if alternate {
        session.receive_text(b"\x1b[?47h", "!![[SM:?47]]!!");
    }
    session
}

#[test]
fn erased_blanks_keep_only_the_background_before_inverse() {
    for alternate in [false, true] {
        for (edit, marker, blank) in [
            ("2J", "ED:2", 1), ("K", "EL", 1), ("2X", "ECH:2", 1),
            ("2@", "ICH:2", 1), ("P", "DCH", 3), ("L", "IL", 1),
        ] {
            let mut session = erase_session(4, alternate);
            session.receive_text(b"\x1b[1;4;7;31;44m", "!![[SGR:1;4;7;31;44]]!!");
            session.receive_text(format!("\x1b[{edit}X\x1b[m").as_bytes(), &format!("!![[{marker}]]!!X!![[SGR]]!!"));
            let cells = session.first_cells();
            let erased = cells[blank];
            assert_eq!((erased.width, erased.background, erased.foreground, erased.flags), (0, BLUE, 0, 0), "{edit}");
            let x = cells[0];
            assert_eq!((x.foreground, x.background, x.flags), (0x01cd0000, BLUE, 1 | 8 | 16));
            session.stop("X");
        }
    }
}

#[test]
fn line_and_character_erases_clear_and_paint_wide_glyphs_without_recording() {
    for screen in ["", "\x1b[?47h"] {
        for edit in ["K", "X"] {
            let display = Handle::create(3, 2, 100, 0, false);
            let input = format!("{screen}A界\x1b[3G\x1b[44m\x1b[{edit}");
            effects::assert_empty(&display.feed(0, input.as_bytes(), 0, b""));
            let view = display.snapshot();
            assert_eq!(view.row_count, 1);
            let row = unsafe { &*view.rows };
            assert_eq!((row.text_length, row.cell_count), (1, 3));
            assert_eq!(unsafe { *row.text }, b'A' as u16);
            let cells = unsafe { slice::from_raw_parts(row.cells, row.cell_count as usize) };
            for cell in &cells[1..] {
                assert_eq!((cell.width, cell.background), (0, BLUE));
            }
        }
    }
}

#[test]
fn insertion_at_the_margin_paints_the_clipped_wide_glyph_with_the_erase_background() {
    for alternate in [false, true] {
        let mut session = erase_session(4, alternate);
        session.receive_text("\x1b[1;7;31;44mab界\x1b[H\x1b[@".as_bytes(),
            "!![[SGR:1;7;31;44]]!!ab界!![[CUP]]!!!![[ICH]]!!");
        assert_eq!(session.first_row(), " ab");
        let blank = session.first_cells()[3];
        assert_eq!((blank.width, blank.foreground, blank.background, blank.flags), (0, 0, BLUE, 0));
        session.stop("ab");
    }
}

#[test]
fn shifts_erase_both_halves_when_an_edit_boundary_splits_a_wide_glyph() {
    for alternate in [false, true] {
        for (text, edit, marker, visible, blanks, logged) in [
            ("界Z", "P", "!![[DCH]]!!", " Z", &[0, 3][..], "Z"),
            ("a界Z", "P", "!![[DCH]]!!", "a Z", &[1, 3], "a Z"),
            ("界界", "2P", "!![[DCH:2]]!!", "", &[0, 1, 2, 3], ""),
            ("界Z", "@", "!![[ICH]]!!", "   Z", &[0, 1, 2], "Z"),
            ("界Z", "4hX", "!![[SM:4]]!!X", " X Z", &[0, 2], "X Z"),
            ("ab界", "4hX", "!![[SM:4]]!!X", "aXb", &[3], "aXb"),
        ] {
            let mut session = erase_session(4, alternate);
            session.receive_text(b"\x1b[1;4;7;31;44m", "!![[SGR:1;4;7;31;44]]!!");
            session.receive_text(format!("{text}\x1b[2G\x1b[{edit}").as_bytes(),
                &format!("{text}!![[CHA:2]]!!{marker}"));
            assert_eq!(session.first_row(), visible);
            let cells = session.first_cells();
            for &i in blanks {
                let cell = cells[i];
                assert_eq!((cell.width, cell.foreground, cell.background, cell.flags),
                    (0, 0, BLUE, 0), "{text} {edit} at cell {i}");
            }
            session.stop(logged);
        }
    }
}

const BLANK_EDITS: [(&str, &str); 5] = [("K", "EL"), ("X", "ECH"), ("@", "ICH"), ("P", "DCH"), ("J", "ED")];

#[test]
fn editing_blanks_on_an_unused_row_never_adds_text_or_scrollback() {
    for (edit, marker) in BLANK_EDITS {
        let mut session = Session::all(8, 3);
        session.receive_text(b"A\x1b[44m\x1b[J\x1b[3;1H", "A!![[SGR:44]]!!!![[ED]]!!!![[CUP:3;1]]!!");
        session.receive_text(format!("\x1b[{edit}").as_bytes(), &format!("!![[{marker}]]!!"));
        check_history_with_unused_rows(&session.display, 0, &[("A", 0, 0)], 2);
        let full = &[1, 2, 3, 4, 5, 6, 7, 8];
        session.check_painted_blanks(BLUE, &[&full[1..], full, full]);
        session.display.resize_at_advertised_limit(8, 2);
        check_history_with_unused_rows(&session.display, 0, &[("A", 0, 0)], 1);
        session.stop("A");
    }
}

#[test]
fn editing_an_unallocated_row_does_not_use_it_until_text_arrives() {
    for alternate in [false, true] {
        for (edit, marker) in BLANK_EDITS {
            let mut session = erase_session(8, alternate);
            session.receive_text(format!("A\x1b[3;1H\x1b[{edit}").as_bytes(),
                &format!("A!![[CUP:3;1]]!!!![[{marker}]]!!"));
            assert_eq!(session.snapshot_rows().map(|(row, _)| row.display_only).collect::<Vec<_>>(), [0, 1, 1]);
            session.receive_text(b" ", " ");
            assert_eq!(session.snapshot_rows().map(|(row, _)| row.display_only).collect::<Vec<_>>(), [0, 0, 0]);
            if !alternate { check_history(&session.display, 0, &[("A", 0, 0), ("", 0, 0), (" ", 0, 0)]); }
            session.stop("A\r\n ");
        }
    }
}

#[test]
fn erase_display_paints_the_inclusive_page_range_without_recording_blanks() {
    for alternate in [false, true] {
        for (edit, marker, home, interior) in [
            ("J", "ED", 0..24, 11..24), ("0J", "ED:0", 0..24, 11..24),
            ("1J", "ED:1", 0..1, 0..12), ("2J", "ED:2", 0..24, 0..24),
        ] {
            for (cursor, painted) in [((0, 0), home), ((1, 3), interior)] {
                let mut session = erase_session(8, alternate);
                if cursor != (0, 0) {
                    session.receive_text(b"\x1b[2;4H", "!![[CUP:2;4]]!!");
                }
                session.receive_text(format!("\x1b[44m\x1b[{edit}").as_bytes(),
                    &format!("!![[SGR:44]]!!!![[{marker}]]!!"));
                let view = session.display.snapshot();
                assert_eq!((view.cursor_row, view.cursor_column), cursor);
                assert_eq!(view.screen_start, 0);
                let mut blue = Vec::new();
                for (i, (row, cells)) in session.snapshot_rows().enumerate() {
                    assert_eq!(row.text_length, 0);
                    for (j, cell) in cells.iter().enumerate() {
                        assert_eq!(cell.width, 0);
                        if cell.background == BLUE { blue.push(8 * i + j); }
                        else { assert_eq!(cell.background, 0); }
                    }
                }
                assert_eq!(blue, painted.collect::<Vec<_>>(), "{edit} at {cursor:?}");
                session.stop("");
            }
        }
    }
}

impl Handle {
    #[track_caller]
    fn resize_without_output(&self, columns: i32, rows: i32) {
        effects::assert_empty(&self.prepare_resize(columns, rows).apply(0));
    }

    #[track_caller]
    fn resize_widths_without_output(&self, widths: &[i32], rows: i32) {
        for &width in widths {
            self.resize_without_output(width, rows);
        }
    }

    #[track_caller]
    fn resize_at_advertised_limit(&self, columns: i32, rows: i32) {
        let mut required = 0;
        unsafe {
            assert_eq!(tc_resize_required(self.0, columns, rows, &mut required), 0);
            assert_eq!(tc_set_limit(self.0, required), 0);
            self.resize_without_output(columns, rows);
            let charged = tc_quota_bytes(self.0);
            assert!(charged <= required, "{columns}x{rows} charged {charged}, reserved {required}");
            assert_eq!(tc_set_limit(self.0, required), 0);
            assert_eq!(tc_set_limit(self.0, u64::MAX), 0);
        }
    }
}

#[test]
fn height_shrink_reserves_painted_cells_on_reused_narrow_rows() {
    for columns in [64, 240, 1024] {
        let display = Handle::create(2, 3, 100, 0, false);
        effects::assert_empty(&display.feed(0, &[b'A'; 201], 0, b""));
        display.resize_at_advertised_limit(columns, 3);
        effects::assert_empty(&display.feed(0, b"\x1b[1;2H\x1b[44m\x1b[K\x1b[m\r\nB\r\nC", 0, b""));
        display.resize_at_advertised_limit(columns, 2);
    }
}

#[test]
fn height_changes_keep_the_page_background_when_history_rows_move() {
    for parked in [false, true] {
        let mut session = Session::all(8, 3);
        session.receive_terminal(b"A\x1b[41m\x1b[J\x1b[m\r\nB\x1b[44m\x1b[J\x1b[m\r\nC",
            "A!![[SGR:41]]!!!![[ED]]!!!![[SGR]]!!\r\nB!![[SGR:44]]!!!![[ED]]!!!![[SGR]]!!\r\nC", "A\r\nB\r\n");
        for (height, colors) in [(2, &[RED, BLUE][..]), (3, &[RED, BLUE, BLUE][..])] {
            let first = 3 - height;
            check_history(&session.display, if height == 2 { 0 } else { 1 },
                &[("A", 0, 0), ("B", 0, 0), ("C", 0, 0)]);
            session.resize_normal_at_limit(8, height, parked, if height == 2 { "C" } else { "" });
            check_history(&session.display, first, &[("A", 0, 0), ("B", 0, 0), ("C", 0, 0)]);
            for ((_, cells), &color) in session.snapshot_rows().skip(first as usize).zip(colors) {
                assert_eq!(cells.len(), 8);
                assert_eq!(cells[0].background, 0);
                assert!(cells[1..].iter().all(|cell| cell.width == 0 && cell.background == color),
                    "height {height}, parked {parked}, expected {color:x}");
            }
        }
        session.stop(if parked { "" } else { "C" });
    }
}

#[test]
fn resize_prefers_page_blanks_explicitly_erased_to_default_over_moved_colors() {
    for (start, edit, marker, clear) in [
        (4, "X", "ECH", 4..5), (4, "2X", "ECH:2", 4..6), (7, "2X", "ECH:2", 7..9),
        (2, "7X", "ECH:7", 2..9), (4, "K", "EL", 4..9), (4, "J", "ED", 4..9),
        (4, "@", "ICH", 4..5), (4, "P", "DCH", 8..9),
    ] {
        for parked in [false, true] {
            for width in [8, 7, 9] {
                let mut session = Session::all(8, 3);
                session.receive_text(b"A\x1b[41m\x1b[J\x1b[m", "A!![[SGR:41]]!!!![[ED]]!!!![[SGR]]!!");
                session.receive_text(format!("\x1b[{start}G\x1b[{edit}").as_bytes(),
                    &format!("!![[CHA:{start}]]!!!![[{marker}]]!!"));
                session.receive_terminal(b"\r\nB\x1b[44m\x1b[J\x1b[m\r\nC",
                    "\r\nB!![[SGR:44]]!!!![[ED]]!!!![[SGR]]!!\r\nC", "A\r\nB\r\n");
                for (step, height) in [2, 3, 2].into_iter().enumerate() {
                    session.resize_normal_at_limit(width, height, parked, if step == 0 { "C" } else { "" });
                    let first = 3 - height;
                    check_history(&session.display, first, &[("A", 0, 0), ("B", 0, 0), ("C", 0, 0)]);
                    let (_, cells) = session.snapshot_rows().nth(first as usize).unwrap();
                    for column in 2..=width.min(8) {
                        let expected = if clear.contains(&column) { 0 } else { RED };
                        assert_eq!(cells.get(column as usize - 1).map_or(0, |cell| cell.background), expected,
                            "{width}x{height} parked={parked} {marker} at {start}, column={column}");
                    }
                }
                session.stop(if parked { "" } else { "C" });
            }
        }
    }
}

#[test]
fn resize_prefers_the_default_erase_on_both_sides_of_a_split_wide_glyph() {
    for (edit, text, first, logged, backgrounds) in [
        ("A界\x1b[3G\x1b[P", "A界!![[CHA:3]]!!!![[DCH]]!!", "A", "A", [0, BLUE, 0]),
        ("A界\x1b[2G\x1b[P", "A界!![[CHA:2]]!!!![[DCH]]!!", "A", "A", [0, BLUE, 0]),
        ("AB界\x1b[H\x1b[@", "AB界!![[CUP]]!!!![[ICH]]!!", " AB", "AB", [BLUE, BLUE, 0]),
        ("A界\x1b[3G\x1b[@", "A界!![[CHA:3]]!!!![[ICH]]!!", "A", "A", [0, 0, 0]),
    ] {
        for parked in [false, true] {
            for width in [4, 5, 3] {
                let mut session = Session::all(4, 3);
                session.receive_text(edit.as_bytes(), text);
                session.receive_terminal(b"\r\nB\x1b[44m\x1b[J\x1b[m\r\nC",
                    "\r\nB!![[SGR:44]]!!!![[ED]]!!!![[SGR]]!!\r\nC", &format!("{logged}\r\nB\r\n"));
                session.resize_normal_at_limit(width, 2, parked, "C");
                check_history(&session.display, 1, &[(first, 0, 0), ("B", 0, 0), ("C", 0, 0)]);
                let (_, cells) = session.snapshot_rows().nth(1).unwrap();
                for (column, expected) in (2..=width).zip(backgrounds) {
                    assert_eq!(cells.get(column as usize - 1).map_or(0, |cell| cell.background), expected,
                        "{edit:?} width={width} parked={parked} column={column}");
                }
                session.stop(if parked { "" } else { "C" });
            }
        }
    }
}

#[test]
fn height_growth_paints_a_returning_plain_row_at_the_advertised_limit() {
    let mut session = Session::all(8, 2);
    session.receive_terminal(b"A\r\nB\x1b[44m\x1b[K\x1b[m\r\nC",
        "A\r\nB!![[SGR:44]]!!!![[EL]]!!!![[SGR]]!!\r\nC", "A\r\nB\r\n");
    check_history(&session.display, 1, &[("A", 0, 0), ("B", 0, 0), ("C", 0, 0)]);
    session.display.resize_at_advertised_limit(8, 3);
    session.check_painted_blanks(BLUE, &[&[2, 3, 4, 5, 6, 7, 8], &[2, 3, 4, 5, 6, 7, 8], &[]]);
    check_history(&session.display, 0, &[("A", 0, 0), ("B", 0, 0), ("C", 0, 0)]);
    session.stop("C");
}

#[test]
fn widening_preserves_erased_backgrounds_without_extending_history() {
    for (edit, marker, expected) in [
        ("J", "ED", [7, 8, 8]), ("K", "EL", [7, 0, 0]), ("3X", "ECH:3", [3, 0, 0]),
    ] {
        let mut session = Session::all(8, 3);
        session.receive_text(format!("A\x1b[44m\x1b[{edit}\x1b[m").as_bytes(),
            &format!("A!![[SGR:44]]!!!![[{marker}]]!!!![[SGR]]!!"));
        for (width, parked) in [(8, false), (9, false), (12, true)] {
            if width != 8 { session.resize_normal_at_limit(width, 3, parked, "A"); }
            let mut blue = [0; 3];
            for (i, (_, cells)) in session.snapshot_rows().enumerate() {
                for (j, cell) in cells.iter().enumerate() {
                    if cell.background == BLUE {
                        assert_eq!(j, blue[i] + usize::from(i == 0));
                        assert_eq!((cell.width, cell.foreground, cell.flags), (0, 0, 0));
                        blue[i] += 1;
                    } else { assert_eq!(cell.background, 0); }
                }
            }
            assert_eq!(blue, expected, "{edit} width {width}");
            let history = session.display.history();
            assert_eq!(history.fragments.len(), 1);
            assert_eq!(history.fragments[0].text, "A");
        }
        session.stop("");
    }
}

#[test]
fn repainting_the_inserted_margin_moves_no_cursor_or_recorded_space_on_reflow() {
    for (erase, save, width, cursor, expected) in [
        (true, false, 7, (1, 7), "ABCDEFQ"),
        (true, true, 7, (1, 7), "ABCDEFQ"),
        (false, false, 8, (2, 3), "ABCDEFG  Q"),
    ] {
        for (color, marker) in ERASE_BACKGROUNDS {
            let session = Session::all(8, 3);
            session.receive_text(format!("ABCDEFGH{color}\x1b[@\x1b[m界\x1b[2K").as_bytes(),
                &format!("ABCDEFGH{marker}!![[ICH]]!!!![[SGR]]!!界!![[EL:2]]!!"));
            session.display.resize_without_output(3, 3);
            if erase { session.receive_text(b"\x1b[J", "!![[ED]]!!"); }
            if save { session.receive_text(b"\x1b7\x1b[H", r#"!![[ESC:"7"]]!!!![[CUP]]!!"#); }
            session.display.resize_without_output(width, 3);
            if save { session.receive_text(b"\x1b8", r#"!![[ESC:"8"]]!!"#); }
            let view = session.display.snapshot();
            assert_eq!((view.cursor_row - view.screen_start + 1, view.cursor_column + 1),
                cursor, "erase={erase} save={save} color={color:?}");
            session.receive_text(b"Q", "Q");
            session.display.assert_history_lines(&[expected],
                format_args!("erase={erase} save={save} color={color:?}"));
            session.stop(expected);
        }
    }
}

#[test]
fn widening_keeps_page_paint_after_the_live_prefix_of_an_erased_wrap() {
    for input in ["ABCDE", "ABCDEFGH", "ABCDEFGHI", "ABCDEFGHIJKL"] {
        let mut session = Session::all(4, 3);
        session.receive_text(format!("{input}\x1b[2;2H\x1b[44m\x1b[J\x1b[m").as_bytes(),
            &format!("{input}!![[CUP:2;2]]!!!![[SGR:44]]!!!![[ED]]!!!![[SGR]]!!"));
        session.display.resize_at_advertised_limit(8, 3);
        assert_eq!(session.first_row(), "ABCDE");
        let (_, cells) = session.snapshot_rows().nth(1).expect("missing page paint on row two");
        for column in 1..4 {
            assert_eq!(cells.get(column).map(|cell| cell.background), Some(BLUE),
                "{input} at column {}", column + 1);
        }
        session.display.assert_history_lines(&["ABCDE"], format_args!("{input}"));
        session.stop("ABCDE");
    }
}

#[test]
fn widening_keeps_margin_paint_before_an_erased_wide_continuation() {
    for (edit, marker) in [("K", "EL"), ("X", "ECH")] {
        let mut session = Session::all(4, 3);
        session.receive_text("ABC界\x1b[2;1H\x1b[K\x1b[1;4H\x1b[44m".as_bytes(),
            "ABC界!![[CUP:2;1]]!!!![[EL]]!!!![[CUP:1;4]]!!!![[SGR:44]]!!");
        session.receive_text(format!("\x1b[{edit}\x1b[m").as_bytes(), &format!("!![[{marker}]]!!!![[SGR]]!!"));
        for width in [4, 5] {
            if width == 5 { session.display.resize_without_output(width, 3); }
            if width == 4 { session.check_painted_blanks(BLUE, &[&[4], &[]]); }
            else { session.check_painted_blanks(BLUE, &[&[4]]); }
            session.display.assert_history_lines(&["ABC"], format_args!("{marker} at width {width}"));
        }
        session.stop("ABC");
    }
}

#[test]
fn widening_keeps_the_original_margin_color_over_a_continuation_tail() {
    for (edit, marker) in [("K", "EL"), ("X", "ECH")] {
        for (tail, margin, expected, fallback) in [(41, 44, BLUE, RED), (44, 41, RED, BLUE)] {
            let mut session = Session::all(4, 3);
            session.receive_text(format!("ABC界\x1b[2;1H\x1b[{tail}m\x1b[K\x1b[1;4H\x1b[{margin}m").as_bytes(),
                &format!("ABC界!![[CUP:2;1]]!!!![[SGR:{tail}]]!!!![[EL]]!!!![[CUP:1;4]]!!!![[SGR:{margin}]]!!"));
            session.receive_text(format!("\x1b[{edit}\x1b[m").as_bytes(), &format!("!![[{marker}]]!!!![[SGR]]!!"));
            session.display.resize_without_output(5, 3);
            let colors: Vec<_> = session.first_cells().iter().map(|cell| cell.background).collect();
            assert_eq!(colors, [0, 0, 0, expected, fallback], "{edit} margin {margin}");
            check_history(&session.display, 0, &[("ABC", 0, 0)]);
            session.stop("ABC");
        }
    }
}

#[test]
fn explicit_page_resets_survive_intermediate_widths_without_adding_snapshot_rows() {
    for (edit, marker, red) in [
        ("J", "ED", &[][..]), ("K", "EL", &[]), ("2X", "ECH:2", &[3, 4]),
    ] {
        for (widths, parked) in [
            (&[4][..], false), (&[9, 4], false), (&[9, 10, 8, 4], false),
            (&[9, 4], true), (&[1024, 4], true),
        ] {
            let mut session = Session::all(8, 3);
            session.receive_text(b"ABCDE\x1b[41m\x1b[K\x1b[m\x1b[2;1H",
                "ABCDE!![[SGR:41]]!!!![[EL]]!!!![[SGR]]!!!![[CUP:2;1]]!!");
            session.receive_text(format!("\x1b[{edit}").as_bytes(), &format!("!![[{marker}]]!!"));
            for (step, &width) in widths.iter().enumerate() {
                session.resize_normal_at_limit(width, 3, parked, if step == 0 { "ABCDE" } else { "" });
                if width == 4 {
                    check_history(&session.display, 0, &[("ABCD", 0, 1), ("E", 4, 0)]);
                    session.check_painted_blanks(RED, &[&[], red]);
                } else {
                    check_history(&session.display, 0, &[("ABCDE", 0, 0)]);
                    session.check_painted_blanks(RED, &[&[6, 7, 8]]);
                }
            }
            session.stop(if parked { "" } else { "ABCDE" });
        }
    }
}

#[test]
fn repainting_page_resets_after_reflow_exposes_only_visible_rows_until_written() {
    let mut session = Session::all(8, 3);
    session.receive_text(b"A\x1b[2;1H\x1b[J", "A!![[CUP:2;1]]!!!![[ED]]!!");
    session.display.resize_at_advertised_limit(9, 3);
    check_history(&session.display, 0, &[("A", 0, 0)]);
    session.receive_text(b"\x1b[44m\x1b[J\x1b[m", "!![[SGR:44]]!!!![[ED]]!!!![[SGR]]!!");
    let blue = &[1, 2, 3, 4, 5, 6, 7, 8, 9];
    session.check_painted_blanks(BLUE, &[&[], blue, blue]);
    session.display.resize_at_advertised_limit(9, 2);
    session.check_painted_blanks(BLUE, &[&[], blue]);
    check_history_with_unused_rows(&session.display, 0, &[("A", 0, 0)], 1);
    session.receive_text(b" ", " ");
    check_history(&session.display, 0, &[("A", 0, 0), (" ", 0, 0)]);
    session.stop("A\r\n ");
}

#[test]
fn wrapping_text_only_replaces_the_background_under_the_moved_glyph() {
    for (tail, page, expected) in [(None, 44, BLUE), (Some(41), 44, BLUE), (Some(44), 41, RED)] {
        let mut session = Session::all(8, 3);
        session.receive_text(b"ABCDE", "ABCDE");
        if let Some(tail) = tail {
            session.receive_text(format!("\x1b[{tail}m\x1b[K\x1b[m").as_bytes(),
                &format!("!![[SGR:{tail}]]!!!![[EL]]!!!![[SGR]]!!"));
        }
        session.receive_text(format!("\x1b[2;1H\x1b[{page}m\x1b[J\x1b[m").as_bytes(),
            &format!("!![[CUP:2;1]]!!!![[SGR:{page}]]!!!![[ED]]!!!![[SGR]]!!"));
        session.display.resize_without_output(4, 3);
        session.check_painted_blanks(expected, &[&[], &[2, 3, 4], &[1, 2, 3, 4]]);
        check_history_with_unused_rows(&session.display, 0, &[("ABCD", 0, 1), ("E", 4, 0)], 1);
        session.stop("ABCDE");
    }
}

#[test]
fn unwrapping_text_preserves_unused_background_at_its_page_coordinates() {
    let mut session = Session::all(4, 3);
    session.receive_text(b"ABCDE\x1b[44m\x1b[J\x1b[m", "ABCDE!![[SGR:44]]!!!![[ED]]!!!![[SGR]]!!");
    for width in [4, 5, 4] {
        session.display.resize_without_output(width, 3);
        session.check_painted_blanks(BLUE, &[&[], &[2, 3, 4], &[1, 2, 3, 4]]);
        assert_eq!(session.display.snapshot().screen_start, 0);
        let page = session.display.history();
        let lines: Vec<_> = page.fragments.iter().map(|line| line.text.as_str()).collect();
        if width == 5 { assert_eq!(lines, ["ABCDE"]); }
        else { assert_eq!(lines, ["ABCD", "E"]); }
    }
    session.stop("ABCDE");
}

#[test]
fn an_empty_continuation_reserves_its_row_without_adding_history_text() {
    let mut session = Session::all(3, 6);
    session.receive_text(b"AAAAAAA\x1b[2;1H\x1b[44m\x1b[J\x1b[3;2H\x1b[s\x1b[H",
        r#"AAAAAAA!![[CUP:2;1]]!!!![[SGR:44]]!!!![[ED]]!!!![[CUP:3;2]]!!!![[CSI:"s"]]!!!![[CUP]]!!"#);
    session.display.resize_widths_without_output(&[8, 2, 7, 3], 6);
    session.check_painted_blanks(BLUE, &[&[], &[1, 2, 3], &[], &[], &[1, 2], &[1, 2]]);
    let mut retained = 0;
    assert_eq!(unsafe { tc_history_prepare(session.display.0, 31, 37, 1, &mut retained) }, 0);
    assert_eq!(retained, 3);
    let page = session.display.history();
    assert_eq!(page.fragments.len(), 1);
    assert_eq!(page.fragments[0].text, "AAA");
    session.receive_text(b"\x1b[u", r#"!![[CSI:"u"]]!!"#);
    let view = session.display.snapshot();
    assert_eq!((view.screen_start, view.cursor_row + 1, view.cursor_column + 1), (0, 3, 2));
    session.stop("AAA");
}

#[test]
fn only_received_spaces_extend_a_line_through_reflow() {
    for (edit, marker) in [("J", "ED"), ("K", "EL"), ("5X", "ECH:5")] {
        let mut session = Session::all(8, 3);
        session.receive_text(format!("AB \x1b[44m\x1b[{edit}").as_bytes(),
            &format!("AB !![[SGR:44]]!!!![[{marker}]]!!"));
        session.display.resize_without_output(2, 3);
        let painted = edit == "J";
        check_history_with_unused_rows(&session.display, 0, &[("AB", 0, 1), (" ", 2, 0)], usize::from(painted));
        if painted {
            let (_, cells) = session.snapshot_rows().nth(2).unwrap();
            assert_eq!(cells.len(), 2);
            assert!(cells.iter().all(|cell| cell.width == 0 && cell.background == BLUE));
        }
        session.stop("AB ");
    }
}

#[test]
fn erasing_from_a_wide_trailing_cell_keeps_the_preceding_tab_and_following_column() {
    for (edit, marker) in [("X", "ECH"), ("3X", "ECH:3"), ("K", "EL")] {
        let mut session = Session::all(13, 3);
        session.receive_text("a\t界\x1b[1;13HZ\x1b[1;10H".as_bytes(),
            "a\t界!![[CUP:1;13]]!!Z!![[CUP:1;10]]!!");
        session.receive_text(format!("\x1b[{edit}").as_bytes(), &format!("!![[{marker}]]!!"));
        let cells = session.first_cells();
        assert!(cells.iter().skip(8).take(2).all(|cell| cell.width == 0));
        session.display.resize_widths_without_output(&[7, 13], 3);
        if edit == "K" {
            let ids = check_display_rows(&session.display, 0, &[("a       ", 0, 0)], 0);
            check_history_text(&session.display, &ids, &[("a", 0, 0)]);
            session.stop("a\t");
        } else {
            check_history(&session.display, 0, &[("a           Z", 0, 0)]);
            session.stop("a\t    Z");
        }
    }
}

#[test]
fn repeated_erasure_after_a_tab_keeps_only_marks_outside_the_erased_columns() {
    for (edit, marker, painted) in [("X", "ECH", &[9, 10][..]), ("K", "EL", &[9, 10, 11, 12][..])] {
        let mut session = Session::all(12, 3);
        session.receive_text("A\t界\u{feff}Z".as_bytes(), "A\t界\u{feff}Z");
        session.receive_text(b"\x1b[10G\x1b[44m", "!![[CHA:10]]!!!![[SGR:44]]!!");
        for _ in 0..2 {
            session.receive_text(format!("\x1b[{edit}").as_bytes(), &format!("!![[{marker}]]!!"));
            session.check_painted_blanks(BLUE, &[painted]);
            assert_eq!(session.display.snapshot().cursor_column, 9);
        }
        session.display.resize_widths_without_output(&[6, 12], 3);
        if edit == "X" {
            check_history(&session.display, 0, &[("A         \u{feff}Z", 0, 0)]);
            session.stop("A\t  \u{feff}Z");
        } else {
            // The second row retains only the background carried to it at width six.
            let ids = check_display_rows(&session.display, 0, &[("A       ", 0, 0)], 1);
            check_history_text(&session.display, &ids, &[("A", 0, 0)]);
            session.stop("A\t");
        }
    }
}

#[test]
fn rejected_display_erasure_preserves_the_page_and_pending_wrap() {
    for alternate in [false, true] {
        let session = erase_session(4, alternate);
        session.receive_text(b"ABCD", "ABCD");
        let input = b"\x1b[44m\x1b[J";
        let before = state(&session);
        let (required, _) = session.display.plan_receive(0, input, TERMINAL, 1, 0);
        assert_eq!(unsafe { tc_set_limit(session.display.0, required - 1) }, 0);
        session.assert_feed_rejected(input, TERMINAL, 2);
        assert_eq!(unsafe { tc_set_limit(session.display.0, u64::MAX) }, 0);
        assert_eq!(state(&session).revision, before.revision);
        assert_eq!(session.first_row(), "ABCD");
        session.receive_step(0, 0, ExpectedReceive::new(b"X\x1b[6n", b"X!![[DSR:6]]!!", "", b"\x06\x1b[2;2R"));
        session.stop("ABCDX");
    }
}

#[test]
fn erasing_the_page_clears_format_marks_after_the_last_cell() {
    for alternate in [false, true] {
        let session = erase_session(4, alternate);
        let line = "ABCD\u{feff}";
        session.receive_text(line.as_bytes(), line);
        assert_eq!(session.first_row(), line);
        session.receive_text(b"\x1b[2J", "!![[ED:2]]!!");
        assert_eq!(session.first_row(), "");
        session.stop("");
        if !alternate {
            let page = session.display.history();
            assert_eq!(page.fragments.len(), 1);
            assert!(page.fragments[0].text.is_empty());
        }
    }
}

#[test]
fn whole_rows_inside_partial_display_erases_include_the_pending_wrap_boundary() {
    for alternate in [false, true] {
        for (edit, marker, kept) in [
            ("J", "ED", "ABCD\u{feff}"), ("0J", "ED:0", "ABCD\u{feff}"),
            ("1J", "ED:1", "WXYZ\u{feff}"),
        ] {
            let session = erase_session(4, alternate);
            session.receive_text("ABCD\u{feff}\x1b[3;1HWXYZ\u{feff}".as_bytes(),
                "ABCD\u{feff}!![[CUP:3;1]]!!WXYZ\u{feff}");
            session.receive_text(format!("\x1b[2;2H\x1b[{edit}").as_bytes(),
                &format!("!![[CUP:2;2]]!!!![[{marker}]]!!"));
            session.stop(kept);
        }
    }
}

#[test]
fn erasing_either_half_of_a_wide_margin_removes_the_same_wrap_padding() {
    for alternate in [false, true] {
        for (color, marker) in ERASE_BACKGROUNDS {
            for column in [3, 4] {
                let session = erase_session(4, alternate);
                session.receive_text("AB界Z\x1b[2;1H\x1b[J".as_bytes(), "AB界Z!![[CUP:2;1]]!!!![[ED]]!!");
                session.receive_text(format!("\x1b[1;{column}H{color}\x1b[1J\x1b[m").as_bytes(),
                    &format!("!![[CUP:1;{column}]]!!{marker}!![[ED:1]]!!!![[SGR]]!!"));
                assert_eq!(session.first_row(), "");
                for width in [2, 5] {
                    session.display.resize_without_output(width, 3);
                    assert_eq!(session.first_row(), "");
                }
                session.stop("");
            }
        }
    }
}

#[test]
fn display_erasure_expanded_to_a_whole_wide_glyph_includes_the_row_end_mark() {
    for alternate in [false, true] {
        for (line, column, erase, marker) in [
            ("界AB", 2, "J", "ED"), ("界AB", 2, "0J", "ED:0"), ("AB界", 3, "1J", "ED:1"),
        ] {
            let session = erase_session(4, alternate);
            let marked = format!("{line}\u{feff}");
            session.receive_text(marked.as_bytes(), &marked);
            session.receive_text(format!("\x1b[{column}G\x1b[{erase}").as_bytes(),
                &format!("!![[CHA:{column}]]!!!![[{marker}]]!!"));
            assert_eq!(session.first_row(), "");
            session.stop("");
            if !alternate { assert!(session.display.history().fragments[0].text.is_empty()); }
        }
    }
}

#[test]
fn partial_display_erasure_preserves_format_marks_beyond_the_cursor() {
    for alternate in [false, true] {
        let session = erase_session(4, alternate);
        let line = "ABCD\u{feff}";
        session.receive_text(line.as_bytes(), line);
        session.receive_text(b"\x1b[2G\x1b[1J", "!![[CHA:2]]!!!![[ED:1]]!!");
        assert_eq!(session.first_row(), "  CD\u{feff}");
        session.stop("CD\u{feff}");
    }
}

#[test]
fn reflow_keeps_the_gap_before_a_positioned_format_after_repainting() {
    for resize in [false, true] {
        for colored in [false, true] {
            let session = Session::all(8, 3);
            session.receive_text(b"ABCDEFGHI\x1b[1;2H", "ABCDEFGHI!![[CUP:1;2]]!!");
            if colored { session.receive_text(b"\x1b[44m", "!![[SGR:44]]!!"); }
            session.receive_text("\x1b[J\x1b[m\x1b[8G\x1b[@\u{feff}\x1b[2;2H".as_bytes(),
                "!![[ED]]!!!![[SGR]]!!!![[CHA:8]]!!!![[ICH]]!!\u{feff}!![[CUP:2;2]]!!");
            if resize { session.display.resize_without_output(2, 3); }
            session.stop("A      \u{feff}");
        }
    }
}

#[test]
fn erasing_the_last_continuation_removes_only_the_unwritten_gap() {
    for (erase, marker) in [("J", "ED"), ("K", "EL"), ("2X", "ECH:2"), ("2P", "DCH:2")] {
        for (color, sgr) in ERASE_BACKGROUNDS {
            let session = Session::all(4, 3);
            session.receive_text(format!("A{color}\x1b[J\x1b[4G界\x1b[2;1H\x1b[{erase}\x1b[m").as_bytes(),
                &format!("A{sgr}!![[ED]]!!!![[CHA:4]]!!界!![[CUP:2;1]]!!!![[{marker}]]!!!![[SGR]]!!"));
            assert_eq!(session.first_row(), "A", "{marker} {color:?}");
            session.display.assert_history_lines(&["A"], format_args!("{marker} {color:?}"));
            for width in [5, 4, 2, 4] {
                session.display.resize_without_output(width, 3);
                assert_eq!(session.first_row(), "A", "{marker} {color:?} at width {width}");
                session.display.assert_history_lines(&["A"], format_args!("{marker} {color:?} at width {width}"));
            }
            session.stop("A");
        }
    }
}

#[test]
fn reusing_an_erased_wrap_publishes_a_new_revision_for_the_restored_gap() {
    let mut session = Session::all(4, 3);
    session.receive_text("A\x1b[4G界\x1b[2;1H\x1b[J".as_bytes(),
        "A!![[CHA:4]]!!界!![[CUP:2;1]]!!!![[ED]]!!");
    assert_eq!(session.first_row(), "A");
    let (id, revision) = session.first_row_identity();

    session.receive_text("\x1b[1;4H界".as_bytes(), "!![[CUP:1;4]]!!界");
    assert_eq!(session.first_row(), "A  ");
    let (after, restored) = session.first_row_identity();
    assert_eq!(after, id);
    assert!(restored > revision, "stale revision {revision} for row {id}");
    session.display.assert_history_lines(&["A  界"], format_args!("restored gap"));
    session.stop("A  界");
}

#[test]
fn repainting_a_wrapped_glyph_preserves_the_preceding_row_until_the_wrap_breaks() {
    let mut session = Session::all(4, 3);
    session.receive_text("A\x1b[4G界".as_bytes(), "A!![[CHA:4]]!!界");
    let (id, revision) = session.first_row_identity();
    session.receive_text("\x1b[1;4H\x1b[31m界".as_bytes(), "!![[CUP:1;4]]!!!![[SGR:31]]!!界");
    assert_eq!(session.first_row_identity(), (id, revision));
    check_history(&session.display, 0, &[("A  ", 0, 1), ("界", 3, 0)]);

    session.receive_text(b"\x1b[H\x1bD", r#"!![[CUP]]!!!![[ESC:"D"]]!!"#);
    let (after, unwrapped) = session.first_row_identity();
    assert_eq!(after, id);
    assert!(unwrapped > revision);
    check_history(&session.display, 0, &[("A", 0, 0), ("界", 0, 0)]);
    session.stop("A\r\n界");
}

#[test]
fn a_partially_erased_wrap_shows_only_surviving_input() {
    for (prefix, column, expected) in [("ABCDE", 2, "A"), ("A  DE", 4, "A  "), ("界 BC", 4, "界 ")] {
        for (color, marker) in ERASE_BACKGROUNDS {
            let session = Session::all(4, 3);
            session.receive_text(format!("{prefix}\x1b[1;{column}H{color}\x1b[J\x1b[m").as_bytes(),
                &format!("{prefix}!![[CUP:1;{column}]]!!{marker}!![[ED]]!!!![[SGR]]!!"));
            assert_eq!(session.first_row(), expected);
            for width in [5, 4] {
                session.display.resize_without_output(width, 3);
                assert_eq!(session.first_row(), expected);
            }
            session.stop(expected);
        }
    }
}

#[test]
fn deleting_before_a_format_on_the_next_row_keeps_the_wrap_gap_with_and_without_reflow() {
    for (prefix, visible, recorded) in [("ABCDE", "BCD ", "BCD "), ("A\t界", "   ", "\t ")] {
        for (color, sgr) in ERASE_BACKGROUNDS {
            for widths in [&[][..], &[2], &[3], &[5], &[8], &[5, 4]] {
                let session = Session::all(4, 3);
                session.receive_text(format!("{prefix}\r{color}\x1b[J\u{feff}\x1b[H\x1b[P").as_bytes(),
                    &format!("{prefix}\r{sgr}!![[ED]]!!\u{feff}!![[CUP]]!!!![[DCH]]!!"));
                session.display.resize_widths_without_output(widths, 3);
                session.display.assert_history_lines(&[&format!("{visible}\u{feff}")],
                    format_args!("{prefix:?} {color:?} widths={widths:?}"));
                session.stop(&format!("{recorded}\u{feff}"));
            }
        }
    }
}

#[test]
fn a_positioned_mark_shifted_to_a_reflow_boundary_keeps_the_preceding_spaces() {
    for (erase, marker) in [("J", "ED"), ("K", "EL")] {
        for (color, sgr) in ERASE_BACKGROUNDS {
            for widths in [&[][..], &[5], &[4], &[8], &[2, 5]] {
                let session = Session::all(4, 3);
                session.receive_text(format!("AAAAA\x1b[2;1H{color}\x1b[{erase}\x1b[4G\u{feff}").as_bytes(),
                    &format!("AAAAA!![[CUP:2;1]]!!{sgr}!![[{marker}]]!!!![[CHA:4]]!!\u{feff}"));
                session.display.resize_without_output(3, 3);
                session.receive_text(b"\x1b[3;1H\x1b[P", "!![[CUP:3;1]]!!!![[DCH]]!!");
                session.display.resize_widths_without_output(widths, 3);
                session.display.assert_history_lines(&["AAAA  \u{feff}"],
                    format_args!("{marker} {color:?} widths={widths:?}"));
                session.stop("AAAA  \u{feff}");
            }
        }
    }
}

#[test]
fn a_mark_received_after_deleting_the_continuation_keeps_the_erased_gap() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (erase, text) in [("K", "EL"), ("3X", "ECH:3")] {
            for widths in [&[][..], &[3], &[2], &[2, 4], &[3, 5, 2]] {
                let session = Session::all(4, 3);
                session.receive_text(
                    format!("AAAAA\x1b[1;2H{color}\x1b[{erase}\x1b[2;1H\x1b[P\u{feff}").as_bytes(),
                    &format!("AAAAA!![[CUP:1;2]]!!{marker}!![[{text}]]!!!![[CUP:2;1]]!!!![[DCH]]!!\u{feff}"));
                session.display.resize_widths_without_output(widths, 3);
                session.display.assert_history_lines(&["A   \u{feff}"],
                    format_args!("{color:?} {erase} widths={widths:?}"));
                session.stop("A   \u{feff}");
            }
        }
    }
}

#[test]
fn early_wrap_keeps_the_same_gap_for_received_and_shifted_marks() {
    for (input, text) in [
        ("\u{feff}", "\u{feff}"),
        ("\x1b[2G\u{feff}\r\x1b[P", "!![[CHA:2]]!!\u{feff}\r!![[DCH]]!!"),
    ] {
        for widths in [&[][..], &[5], &[7], &[8], &[5, 4], &[2, 5]] {
            let session = Session::all(4, 3);
            session.receive_text(format!("AAAAA\r\x1b[J\x1b[4G界\r\x1b[P{input}").as_bytes(),
                &format!("AAAAA\r!![[ED]]!!!![[CHA:4]]!!界\r!![[DCH]]!!{text}"));
            session.display.resize_widths_without_output(widths, 3);
            session.display.assert_history_lines(&["AAAA   \u{feff}"], format_args!("{input:?} {widths:?}"));
            session.stop("AAAA   \u{feff}");
        }
    }
}

#[test]
fn wide_wrap_preserves_the_distance_between_marks_after_margin_edits() {
    for widths in [&[][..], &[2, 6], &[8]] {
        let session = Session::all(6, 3);
        session.receive_text(b"AAAAAAAAAAAAAAAAAAA\x1b[1;2H\x1b[J", "AAAAAAAAAAAAAAAAAAA!![[CUP:1;2]]!!!![[ED]]!!");
        session.receive_text("\x1b[2;6H\u{feff}\x1b[2;6H界\r\x1b[2P\x1b[3;1H\u{feff}\x1b[2;2H\x1b[P".as_bytes(),
            "!![[CUP:2;6]]!!\u{feff}!![[CUP:2;6]]!!界\r!![[DCH:2]]!!!![[CUP:3;1]]!!\u{feff}!![[CUP:2;2]]!!!![[DCH]]!!");
        session.display.resize_widths_without_output(widths, 3);
        let expected = "AAAAAAA         \u{feff} \u{feff}";
        session.display.assert_history_lines(&[expected], format_args!("{widths:?}"));
        session.stop(expected);
    }
}

#[test]
fn wide_wrap_keeps_the_gap_after_clearing_the_outgoing_row() {
    for widths in [&[][..], &[2, 4], &[8]] {
        let session = Session::all(4, 3);
        session.receive_text(b"AAAAAAAAAAAAA\r\x1b[K", "AAAAAAAAAAAAA\r!![[EL]]!!");
        session.receive_text("\x1b[1;4H界\r\x1b[K\x1b[1;3H\x1b[2K\x1b[2;1H\u{feff}".as_bytes(),
            "!![[CUP:1;4]]!!界\r!![[EL]]!!!![[CUP:1;3]]!!!![[EL:2]]!!!![[CUP:2;1]]!!\u{feff}");
        session.display.resize_widths_without_output(widths, 3);
        session.display.assert_history_lines(&["AAAA    \u{feff}"], format_args!("{widths:?}"));
        session.stop("AAAA    \u{feff}");
    }
}

#[test]
fn new_mark_keeps_the_gap_after_a_replaced_wide_continuation() {
    for widths in [&[][..], &[2], &[2, 8, 5]] {
        let session = Session::all(8, 3);
        let prefix = "A".repeat(25);
        session.receive_text(format!("{prefix}\x1b[2J\x1b[2;5H\u{feff}").as_bytes(),
            &format!("{prefix}!![[ED:2]]!!!![[CUP:2;5]]!!\u{feff}"));
        session.display.resize_without_output(6, 3);
        session.receive_text("\x1b[2;6H界\r\x1b[K\x1b[3;2HX".as_bytes(),
            "!![[CUP:2;6]]!!界\r!![[EL]]!!!![[CUP:3;2]]!!X");
        session.display.resize_without_output(5, 3);
        session.receive_text("\x1b[3;3H\u{feff}".as_bytes(), "!![[CUP:3;3]]!!\u{feff}");
        session.display.resize_widths_without_output(widths, 3);
        let expected = "AAAAAAAA          X   \u{feff}";
        session.display.assert_history_lines(&[expected], format_args!("{widths:?}"));
        session.stop(expected);
    }
}

#[test]
fn editing_an_occupied_wide_margin_keeps_the_position_of_the_following_mark() {
    for widths in [&[][..], &[2], &[2, 9, 5]] {
        let session = Session::all(3, 3);
        session.receive_text(b"AAAAAAAAAA\x1b[2J", "AAAAAAAAAA!![[ED:2]]!!");
        session.display.resize_without_output(5, 3);
        session.receive_text("\x1b[2;5HX\x1b[2;5H界\r\x1b[K\x1b[3;1H\u{feff}\x1b[2;5H\x1b[@".as_bytes(),
            "!![[CUP:2;5]]!!X!![[CUP:2;5]]!!界\r!![[EL]]!!!![[CUP:3;1]]!!\u{feff}!![[CUP:2;5]]!!!![[ICH]]!!");
        session.display.resize_widths_without_output(widths, 3);
        session.display.assert_history_lines(&["AAA       \u{feff}"], format_args!("{widths:?}"));
        session.stop("AAA       \u{feff}");
    }
}

#[test]
fn wide_wrap_positions_input_across_a_scrolled_fragment() {
    for suffix in ["\u{feff}", "\t", "\u{feff}X", "X"] {
        for widths in [&[][..], &[2], &[2, 6, 7]] {
            let session = Session::all(6, 3);
            session.receive_text("AAAAAAAAAAAAAAAAAAA\x1b[2J\x1b[2;2H\u{feff}".as_bytes(),
                "AAAAAAAAAAAAAAAAAAA!![[ED:2]]!!!![[CUP:2;2]]!!\u{feff}");
            session.display.resize_without_output(13, 3);
            session.receive_text("\x1b[1;13H界\r\x1b[K\x1b[3;2HX".as_bytes(),
                "!![[CUP:1;13]]!!界\r!![[EL]]!!!![[CUP:3;2]]!!X");
            session.display.resize_without_output(7, 3);
            session.receive_text(format!("\x1b[2;1H{suffix}").as_bytes(), &format!("!![[CUP:2;1]]!!{suffix}"));
            session.display.resize_widths_without_output(widths, 3);
            session.stop(&format!("AAAAAA        {suffix}\r\nX"));
        }
    }
}

#[test]
fn splitting_cursor_padding_does_not_move_a_later_tab_in_history() {
    let session = Session::all(9, 3);
    let prefix = "A".repeat(28);
    session.receive_text(format!("{prefix}\x1b[1;2H\x1b[J\x1b[1;2H\t").as_bytes(),
        &format!("{prefix}!![[CUP:1;2]]!!!![[ED]]!!!![[CUP:1;2]]!!\t"));
    session.display.resize_without_output(10, 3);
    session.receive_text("\x1b[1;10H界".as_bytes(), "!![[CUP:1;10]]!!界");
    session.display.resize_without_output(3, 3);
    session.receive_text(b"\x1b[3;1H\x1b[J\t ", "!![[CUP:3;1]]!!!![[ED]]!!\t ");
    session.display.assert_history_lines(&["AAAAAAAAAA界            "], format_args!("split cursor padding"));
    session.stop("AAAAAAAAAA界         \t ");
}

#[test]
fn an_erased_wide_continuation_keeps_the_gap_exposed_by_a_margin_mark() {
    for widths in [&[][..], &[2, 8]] {
        let session = Session::all(9, 3);
        let prefix = "A".repeat(28);
        session.receive_text(format!("{prefix}\x1b[2;1H\x1b[J\x1b[3;6H\t").as_bytes(),
            &format!("{prefix}!![[CUP:2;1]]!!!![[ED]]!!!![[CUP:3;6]]!!\t"));
        session.display.resize_without_output(11, 3);
        session.receive_text("\x1b[2;11H\u{feff}\x1b[2;11H界\r\x1b[J".as_bytes(),
            "!![[CUP:2;11]]!!\u{feff}!![[CUP:2;11]]!!界\r!![[ED]]!!");
        session.display.resize_without_output(8, 3);
        session.receive_text("\x1b[3;1H\x1b[J\u{feff}".as_bytes(),
            "!![[CUP:3;1]]!!!![[ED]]!!\u{feff}");
        session.display.resize_widths_without_output(widths, 3);
        session.stop("AAAAAAAAAAAAAAAAAA     \u{feff}");
    }
}

#[track_caller]
fn erase_and_mark_third_row_then_reflow(session: &Session, widths: &[i32]) {
    session.display.resize_without_output(3, 3);
    session.receive_text("\x1b[3;1H\x1b[K\u{feff}".as_bytes(),
        "!![[CUP:3;1]]!!!![[EL]]!!\u{feff}");
    session.display.resize_widths_without_output(widths, 3);
}

#[test]
fn splitting_a_cleared_wide_glyph_keeps_recorded_and_display_only_gaps_separate() {
    for widths in [&[][..], &[2, 8, 3]] {
        let session = Session::all(9, 3);
        let prefix = "A".repeat(28);
        session.receive_text(format!("{prefix}\x1b[2J\x1b[3;8H\t").as_bytes(),
            &format!("{prefix}!![[ED:2]]!!!![[CUP:3;8]]!!\t"));
        session.display.resize_without_output(7, 3);
        session.receive_text("\x1b[1;7H界\r\x1b[X".as_bytes(),
            "!![[CUP:1;7]]!!界\r!![[ECH]]!!");
        erase_and_mark_third_row_then_reflow(&session, widths);
        session.stop("AAAAAAAAA      \u{feff}");
    }
}

#[test]
fn a_wrapped_wide_glyph_and_its_deletion_keep_the_gap_to_a_later_mark() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for first in ["\t", "\u{feff}"] {
            for (edit, text, remaining) in [("\r\x1b[P", "\r!![[DCH]]!!", ""), ("", "", "界")] {
                for widths in [&[][..], &[2], &[2, 8], &[2, 8, 3], &[2, 3], &[2, 4]] {
                    let session = Session::all(7, 3);
                    let prefix = "A".repeat(22);
                    session.receive_text(format!("{prefix}{color}\x1b[2J\x1b[3;6H{first}").as_bytes(),
                        &format!("{prefix}{marker}!![[ED:2]]!!!![[CUP:3;6]]!!{first}"));
                    session.display.resize_without_output(4, 3);
                    session.receive_text(format!("\x1b[1;4HX\x1b[1;4H界{edit}").as_bytes(),
                        &format!("!![[CUP:1;4]]!!X!![[CUP:1;4]]!!界{text}"));
                    erase_and_mark_third_row_then_reflow(&session, widths);
                    // Without deletion the first mark survives beyond the glyph.
                    let mark = if first == "\u{feff}" && edit.is_empty() { first } else { "" };
                    let expected = format!("AAAAAAA            X{remaining} {mark}   \u{feff}");
                    session.display.assert_history_lines(&[&expected], format_args!("{color:?} {first:?} {edit:?} {widths:?}"));
                    session.stop(&expected);
                }
            }
        }
    }
}

#[test]
fn a_trailing_tab_restores_recording_columns_without_adding_history_spaces() {
    let session = Session::all(9, 3);
    let prefix = "A".repeat(28);
    session.receive_text(format!("{prefix}\x1b[2J\x1b[3;2H\u{feff}").as_bytes(),
        &format!("{prefix}!![[ED:2]]!!!![[CUP:3;2]]!!\u{feff}"));
    session.display.resize_without_output(14, 3);
    session.receive_text("\x1b[2;14H界\r\x1b[2KX".as_bytes(), "!![[CUP:2;14]]!!界\r!![[EL:2]]!!X");
    session.display.resize_without_output(6, 3);
    session.receive_text(b"\x1b[3;2H\x1b[K\t", "!![[CUP:3;2]]!!!![[EL]]!!\t");
    session.display.assert_history_lines(&["AAAAAAAAA"], format_args!("before reflow"));
    for width in [2, 8, 6] {
        session.display.resize_without_output(width, 3);
        session.display.assert_history_lines(&["AAAAAAAAA"], format_args!("width={width}"));
    }
    session.stop("AAAAAAAAA                \t");
}

#[test]
fn a_format_at_a_wrap_inside_an_intact_tab_preserves_the_tab() {
    for marks in ["\u{feff}", "\u{feff}\u{feff}"] {
        for widths in [&[][..], &[3], &[3, 8], &[2, 3], &[5, 3, 2]] {
            let session = Session::all(3, 3);
            session.receive_text(format!("AAA{marks}\r\x1b[K").as_bytes(),
                &format!("AAA{marks}\r!![[EL]]!!"));
            session.display.resize_without_output(8, 3);
            session.receive_text(b"\x1b[H\t", "!![[CUP]]!!\t");
            session.display.resize_widths_without_output(widths, 3);
            session.stop(&format!("\t{marks}"));
        }
    }
}

#[test]
fn displaced_padding_does_not_shorten_an_independent_erased_gap() {
    for widths in [&[][..], &[8, 4, 9], &[3, 6, 7], &[3, 2, 9, 4]] {
        let session = Session::all(6, 3);
        session.receive_text("AAAAAAAAAAAAA\x1b[H\x1b[2J界".as_bytes(),
            "AAAAAAAAAAAAA!![[CUP]]!!!![[ED:2]]!!界");
        session.display.resize_without_output(4, 3);
        session.receive_text("\x1b[2;2H界\r\x1b[2@\x1b[3;1H ".as_bytes(),
            "!![[CUP:2;2]]!!界\r!![[ICH:2]]!!!![[CUP:3;1]]!! ");
        session.display.resize_without_output(2, 3);
        session.receive_text("\x1b[2;1H\x1b[2P\u{feff}".as_bytes(),
            "!![[CUP:2;1]]!!!![[DCH:2]]!!\u{feff}");
        session.display.resize_widths_without_output(widths, 3);
        session.display.assert_history_lines(&["界      \u{feff}"], format_args!("widths={widths:?}"));
        session.stop("界      \u{feff}");
    }
}

#[test]
fn insertion_before_an_erased_row_preserves_the_gap_to_a_format_mark() {
    for columns in [4, 6] {
        let width = columns as usize;
        let prefix = "A".repeat(3 * width + 1);
        let expected = format!("{} {}{}\u{feff}", "A".repeat(width), "A".repeat(width - 1), " ".repeat(width));
        for widths in [&[][..], &[2], &[2, columns], &[3, columns]] {
            let session = Session::all(columns, 3);
            session.receive_text(format!("{prefix}\x1b[2;1H\x1b[K\x1b[H\x1b[@\x1b[3;1H\x1b[X\u{feff}").as_bytes(),
                &format!("{prefix}!![[CUP:2;1]]!!!![[EL]]!!!![[CUP]]!!!![[ICH]]!!!![[CUP:3;1]]!!!![[ECH]]!!\u{feff}"));
            session.display.resize_widths_without_output(widths, 3);
            session.display.assert_history_lines(&[&expected], format_args!("columns={columns} widths={widths:?}"));
            session.stop(&expected);
        }
    }
}

#[test]
fn rejoining_erased_wide_wraps_does_not_record_display_padding() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (columns, restored_spaces) in [(5, 6), (6, 8)] {
            let shifted = format!("{}\u{feff}", " ".repeat(restored_spaces));
            for (input, text, expected) in [
                ("\u{feff}", "\u{feff}", "\u{feff}"),
                ("\t", "\t", "\t"),
                ("X\u{feff}\r\x1b[P", "X\u{feff}\r!![[DCH]]!!", shifted.as_str()),
            ] {
                for widths in [&[][..], &[12], &[6, 2], &[6], &[4], &[12, 2], &[3, 5, 12, 2]] {
                    let session = Session::all(columns, 3);
                    let prefix = "A".repeat(3 * columns as usize + 1);
                    session.receive_text(format!("{prefix}{color}\x1b[2J").as_bytes(),
                        &format!("{prefix}{marker}!![[ED:2]]!!"));
                    let wide = columns + 1;
                    session.display.resize_without_output(wide, 3);
                    session.receive_text(format!("\x1b[1;{wide}H界\r\x1b[J").as_bytes(),
                        &format!("!![[CUP:1;{wide}]]!!界\r!![[ED]]!!"));
                    session.display.resize_without_output(2, 3);
                    session.receive_text(format!("\x1b[3;1H{input}").as_bytes(), &format!("!![[CUP:3;1]]!!{text}"));
                    session.display.resize_widths_without_output(widths, 3);
                    session.stop(&format!("{}{expected}", "A".repeat(columns as usize)));
                }
            }
        }
    }
}

#[test]
fn a_mark_after_a_received_space_keeps_the_blank_continuation() {
    for widths in [&[][..], &[2], &[2, 7, 3]] {
        let session = Session::all(6, 3);
        let prefix = "A".repeat(19);
        session.receive_text(format!("{prefix}\x1b[2J\x1b[2;2H\u{feff}").as_bytes(),
            &format!("{prefix}!![[ED:2]]!!!![[CUP:2;2]]!!\u{feff}"));
        session.display.resize_without_output(10, 3);
        session.receive_text("\x1b[1;10HX\x1b[1;10H界\r\x1b[J ".as_bytes(),
            "!![[CUP:1;10]]!!X!![[CUP:1;10]]!!界\r!![[ED]]!! ");
        session.display.resize_without_output(3, 3);
        session.receive_text("\x1b[3;1H\x1b[K\x1b[3;1H\u{feff}".as_bytes(),
            "!![[CUP:3;1]]!!!![[EL]]!!!![[CUP:3;1]]!!\u{feff}");
        session.display.resize_widths_without_output(widths, 3);
        let expected = "AAAAAA   X     \u{feff}";
        session.display.assert_history_lines(&[expected], format_args!("{widths:?}"));
        session.stop(expected);
    }
}

#[test]
fn tab_after_a_surviving_format_keeps_only_the_addressed_gap() {
    for widths in [&[][..], &[2], &[2, 9], &[2, 9, 5]] {
        let session = Session::all(4, 3);
        session.receive_text("AAAAAAAAAAAAA\x1b[2J\x1b[2;3H\u{feff}".as_bytes(),
            "AAAAAAAAAAAAA!![[ED:2]]!!!![[CUP:2;3]]!!\u{feff}");
        session.display.resize_without_output(2, 3);
        session.receive_text("\x1b[1;2H界\r\x1b[2K X".as_bytes(), "!![[CUP:1;2]]!!界\r!![[EL:2]]!! X");
        session.display.resize_without_output(5, 3);
        session.receive_text(b"\x1b[3;3H\t", "!![[CUP:3;3]]!!\t");
        session.display.resize_widths_without_output(widths, 3);
        session.stop("AAAA    X\u{feff}  \t");
    }
}

#[test]
fn tab_after_a_cleared_wide_continuation_does_not_restore_padding() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (erase, operation) in [("J", "ED"), ("K", "EL")] {
            for widths in [&[][..], &[7], &[2, 7, 3]] {
                let session = Session::all(7, 3);
                let prefix = "A".repeat(22);
                session.receive_text(format!("{prefix}{color}\x1b[2J\x1b[3;2H\u{feff}").as_bytes(),
                    &format!("{prefix}{marker}!![[ED:2]]!!!![[CUP:3;2]]!!\u{feff}"));
                session.display.resize_without_output(4, 3);
                session.receive_text(format!("\x1b[2;4H界\r\x1b[{erase}").as_bytes(),
                    &format!("!![[CUP:2;4]]!!界\r!![[{operation}]]!!"));
                session.display.resize_without_output(3, 3);
                session.receive_text(b"\x1b[J\x1b[H\t", "!![[ED]]!!!![[CUP]]!!\t");
                session.display.resize_widths_without_output(widths, 3);
                session.stop("AAAAAAA\t");
            }
        }
    }
}

#[test]
fn mark_after_a_blank_wrapped_fragment_keeps_the_recorded_margin() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for widths in [&[][..], &[7], &[2, 7, 3]] {
            let session = Session::all(8, 3);
            let prefix = "A".repeat(25);
            session.receive_text(format!("{prefix}{color}\x1b[1;2H\x1b[J").as_bytes(),
                &format!("{prefix}{marker}!![[CUP:1;2]]!!!![[ED]]!!"));
            session.display.resize_without_output(4, 3);
            session.receive_text("\x1b[2;4H界\r".as_bytes(), "!![[CUP:2;4]]!!界\r");
            session.display.resize_without_output(3, 3);
            session.receive_text("\x1b[J\x1b[H\u{feff}".as_bytes(), "!![[ED]]!!!![[CUP]]!!\u{feff}");
            session.display.resize_widths_without_output(widths, 3);
            let expected = "AAAAAAAAA      \u{feff}";
            session.display.assert_history_lines(&[expected], format_args!("{color:?} {widths:?}"));
            session.stop(expected);
        }
    }
}

#[test]
fn mark_at_the_start_of_a_reflowed_wide_continuation_keeps_exposed_columns() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for widths in [&[][..], &[4], &[3], &[6], &[8], &[4, 2], &[3, 6, 4]] {
            let session = Session::all(4, 3);
            session.receive_text(format!("AAAAAAAAAAAAA{color}\x1b[2J\x1b[3;2H\u{feff}").as_bytes(),
                &format!("AAAAAAAAAAAAA{marker}!![[ED:2]]!!!![[CUP:3;2]]!!\u{feff}"));
            session.display.resize_without_output(3, 3);
            session.receive_text("\x1b[2;3H界".as_bytes(), "!![[CUP:2;3]]!!界");
            session.display.resize_without_output(2, 3);
            session.receive_text("\x1b[J\x1b[H\u{feff}".as_bytes(), "!![[ED]]!!!![[CUP]]!!\u{feff}");
            session.display.resize_widths_without_output(widths, 3);
            let expected = "AAAA    \u{feff}";
            session.display.assert_history_lines(&[expected], format_args!("{color:?} {widths:?}"));
            session.stop(expected);
        }
    }
}

#[test]
fn reflowed_wide_wrap_positions_new_input_after_erasure() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (suffix, history) in [
            ("\u{feff}X", "AAAA  \u{feff}X"), ("\u{feff}", "AAAA  \u{feff}"),
            ("X", "AAAA  X"), ("\t", "AAAA"),
        ] {
            for widths in [&[][..], &[2], &[2, 4, 6], &[8]] {
                let session = Session::all(4, 3);
                session.receive_text(format!("AAAAAAAAAAAAA{color}\x1b[2J\x1b[2;2H\u{feff}").as_bytes(),
                    &format!("AAAAAAAAAAAAA{marker}!![[ED:2]]!!!![[CUP:2;2]]!!\u{feff}"));
                session.display.resize_without_output(8, 3);
                session.receive_text("\x1b[1;8H界\r\x1b[K".as_bytes(), "!![[CUP:1;8]]!!界\r!![[EL]]!!");
                session.display.resize_without_output(6, 3);
                session.receive_text(format!("\x1b[2;1H{suffix}").as_bytes(), &format!("!![[CUP:2;1]]!!{suffix}"));
                session.display.resize_widths_without_output(widths, 3);
                let expected = format!("AAAA  {suffix}");
                session.display.assert_history_lines(&[history], format_args!("{color:?} {suffix:?} {widths:?}"));
                session.stop(&expected);
            }
        }
    }
}

#[test]
fn wide_wrap_reclaims_the_gap_before_replacement_input() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (edit, command) in [("K", "EL"), ("J", "ED"), ("P", "DCH"), ("2X", "ECH:2")] {
            for widths in [&[][..], &[2], &[17], &[2, 16]] {
                let session = Session::all(8, 3);
                let prefix = "A".repeat(25);
                session.receive_text(format!("{prefix}{color}\x1b[2J\x1b[2;1H\u{feff}").as_bytes(),
                    &format!("{prefix}{marker}!![[ED:2]]!!!![[CUP:2;1]]!!\u{feff}"));
                session.display.resize_without_output(16, 3);
                session.receive_text(format!("\x1b[1;16H界\r\x1b[{edit}X").as_bytes(),
                    &format!("!![[CUP:1;16]]!!界\r!![[{command}]]!!X"));
                session.display.resize_widths_without_output(widths, 3);
                session.display.assert_history_lines(&["AAAAAAAA       X"],
                    format_args!("{color:?} {edit} {widths:?}"));
                session.stop("AAAAAAAA       X");
            }
        }
    }
}

#[test]
fn wide_wrap_reclaims_the_gap_across_erased_fragments() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for widths in [&[][..], &[5], &[2, 6, 4]] {
            let session = Session::all(4, 3);
            session.receive_text(format!("AAAAAAAAAAAAA{color}\x1b[2J\x1b[2;4H\u{feff}").as_bytes(),
                &format!("AAAAAAAAAAAAA{marker}!![[ED:2]]!!!![[CUP:2;4]]!!\u{feff}"));
            session.display.resize_without_output(5, 3);
            session.receive_text("\x1b[2;5HX\x1b[J\x1b[3;1H\u{feff}".as_bytes(),
                "!![[CUP:2;5]]!!X!![[ED]]!!!![[CUP:3;1]]!!\u{feff}");
            session.display.resize_without_output(4, 3);
            session.receive_text("\x1b[2;4H界".as_bytes(), "!![[CUP:2;4]]!!界");
            session.display.resize_widths_without_output(widths, 3);
            session.display.assert_history_lines(&["AAAA   界\u{feff}"], format_args!("{color:?} {widths:?}"));
            session.stop("AAAA   界\u{feff}");
        }
    }
}

#[test]
fn early_wrap_keeps_the_gap_before_a_tab_after_erasing_positioned_marks() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (erase, text) in [("", ""), ("\x1b[K", "!![[EL]]!!")] {
            for widths in [&[][..], &[8], &[3], &[8, 3, 6]] {
                let session = Session::all(4, 3);
                session.receive_text(format!("AAAAAAAAAAAAA\x1b[1;2H{color}\x1b[J\x1b[m\x1b[3;2H\u{feff}").as_bytes(),
                    &format!("AAAAAAAAAAAAA!![[CUP:1;2]]!!{marker}!![[ED]]!!!![[SGR]]!!!![[CUP:3;2]]!!\u{feff}"));
                session.display.resize_without_output(6, 3);
                session.receive_text(format!("\x1b[2;6H\u{feff}\x1b[J\x1b[3;5H\t{erase}").as_bytes(),
                    &format!("!![[CUP:2;6]]!!\u{feff}!![[ED]]!!!![[CUP:3;5]]!!\t{text}"));
                session.display.resize_widths_without_output(widths, 3);
                session.stop("AAAAA     \t");
            }
        }
    }
}

#[test]
fn deleting_a_blank_at_an_early_wrap_keeps_the_gap_through_reflow() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (item, history) in [("\u{feff}", "A        \u{feff}"), ("\t", "A")] {
            let expected = format!("A        {item}");
            for widths in [&[][..], &[4], &[4, 6], &[7], &[2, 4, 6]] {
                let session = Session::all(3, 3);
                session.receive_text(format!("AAAAAAA\x1b[1;2H{color}\x1b[J\x1b[m").as_bytes(),
                    &format!("AAAAAAA!![[CUP:1;2]]!!{marker}!![[ED]]!!!![[SGR]]!!"));
                session.display.resize_without_output(6, 3);
                session.receive_text(format!("\x1b[1;6H界\r\x1b[X\x1b[1;5H\x1b[P\x1b[2;5H{item}").as_bytes(),
                    &format!("!![[CUP:1;6]]!!界\r!![[ECH]]!!!![[CUP:1;5]]!!!![[DCH]]!!!![[CUP:2;5]]!!{item}"));
                session.display.resize_widths_without_output(widths, 3);
                session.display.assert_history_lines(&[history], format_args!("{color:?} {item:?} widths={widths:?}"));
                session.stop(&expected);
            }
        }
    }
}

#[test]
fn a_pending_margin_mark_keeps_the_preceding_wrap_after_deletion() {
    for (erase, text) in [("K", "EL"), ("X", "ECH")] {
        for widths in [&[][..], &[5], &[5, 4], &[2, 4]] {
            let session = Session::all(4, 3);
            session.receive_text(format!("AAAAA\x1b[2;1H\x1b[J\x1b[2;4HX\u{feff}\x1b[{erase}\x1b[H\x1b[P").as_bytes(),
                &format!("AAAAA!![[CUP:2;1]]!!!![[ED]]!!!![[CUP:2;4]]!!X\u{feff}!![[{text}]]!!!![[CUP]]!!!![[DCH]]!!"));
            session.display.resize_widths_without_output(widths, 3);
            session.display.assert_history_lines(&["AAA     \u{feff}"], format_args!("{erase} {widths:?}"));
            session.stop("AAA     \u{feff}");
        }
    }
}

#[test]
fn deleting_across_a_wide_wrap_preserves_the_gap_to_later_input() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (item, history) in [("\u{feff}", "AAAAA     \u{feff}"), ("\t", "AAAAA")] {
            let expected = format!("AAAAA     {item}");
            for widths in [&[][..], &[4], &[4, 9], &[2, 5, 9]] {
                let session = Session::all(6, 3);
                session.receive_text(format!("AAAAAAAAAAAAA\x1b[2;1H{color}\x1b[J\x1b[m").as_bytes(),
                    &format!("AAAAAAAAAAAAA!![[CUP:2;1]]!!{marker}!![[ED]]!!!![[SGR]]!!"));
                session.display.resize_without_output(9, 3);
                session.receive_text(format!("\x1b[1;9H界\r\x1b[X\x1b[H\x1b[P\x1b[2;3H{item}").as_bytes(),
                    &format!("!![[CUP:1;9]]!!界\r!![[ECH]]!!!![[CUP]]!!!![[DCH]]!!!![[CUP:2;3]]!!{item}"));
                session.display.resize_widths_without_output(widths, 3);
                session.display.assert_history_lines(&[history], format_args!("{color:?} {item:?} widths={widths:?}"));
                session.stop(&expected);
            }
        }
    }
}

#[test]
fn deleting_across_an_erased_wrap_preserves_the_gap_to_a_shifted_mark() {
    for widths in [&[][..], &[4], &[2], &[4, 3]] {
        let session = Session::all(3, 3);
        session.receive_text("AAAA\x1b[2J\x1b[2;3HX\u{feff}\x1b[P\x1b[1;3HX\r\x1b[P".as_bytes(),
            "AAAA!![[ED:2]]!!!![[CUP:2;3]]!!X\u{feff}!![[DCH]]!!!![[CUP:1;3]]!!X\r!![[DCH]]!!");
        session.display.resize_widths_without_output(widths, 3);
        session.display.assert_history_lines(&[" X   \u{feff}"], format_args!("widths={widths:?}"));
        session.stop("X   \u{feff}");
    }
}

#[test]
fn page_paint_in_a_wrapped_gap_does_not_shorten_the_recorded_distance_to_a_mark() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for (erase, text) in [("\r\x1b[2X", "\r!![[ECH:2]]!!"), ("\x1b[2G\x1b[1K", "!![[CHA:2]]!!!![[EL:1]]!!")] {
            let session = Session::all(3, 3);
            session.receive_text(format!("AAAAAAAAAA{color}\x1b[2J\x1b[m").as_bytes(),
                &format!("AAAAAAAAAA{marker}!![[ED:2]]!!!![[SGR]]!!"));
            session.display.resize_without_output(6, 3);
            session.receive_text(format!("\x1b[3;3H\u{feff}\x1b[2;6H界{erase}").as_bytes(),
                &format!("!![[CUP:3;3]]!!\u{feff}!![[CUP:2;6]]!!界{text}"));
            session.display.resize_without_output(4, 3);
            check_history(&session.display, 1, &[
                ("AAA ", 0, 1), ("    ", 4, 1), ("   ", 8, 1), ("  \u{feff}", 11, 0),
            ]);
            session.stop("AAA          \u{feff}");
        }
    }
}

#[test]
fn erasing_a_wrapped_wide_glyph_keeps_the_gap_to_a_positioned_mark() {
    let expected = "AAA     \u{feff}";
    for (color, marker) in ERASE_BACKGROUNDS {
        for (erase, text) in [("\x1b[1K", "!![[EL:1]]!!"), ("\r\x1b[2X", "\r!![[ECH:2]]!!")] {
            for widths in [&[][..], &[3], &[4], &[3, 6]] {
                let session = Session::all(3, 3);
                session.receive_text(format!("AAAAAAAAAA{color}\x1b[2J").as_bytes(),
                    &format!("AAAAAAAAAA{marker}!![[ED:2]]!!"));
                session.display.resize_without_output(6, 3);
                session.receive_text(format!("\x1b[2;4H\u{feff}\x1b[1;6H界{erase}").as_bytes(),
                    &format!("!![[CUP:2;4]]!!\u{feff}!![[CUP:1;6]]!!界{text}"));
                session.display.resize_widths_without_output(widths, 3);
                session.display.assert_history_lines(&[expected],
                    format_args!("{color:?} {erase:?} widths={widths:?}"));
                session.stop(expected);
            }
        }
    }
}

#[test]
fn deleting_before_a_mark_written_after_reflow_keeps_its_history_and_recording_position() {
    let expected = "AAAA      \u{feff}";
    for (color, marker) in ERASE_BACKGROUNDS {
        for threshold in [0, 10_240] {
            for widths in [&[][..], &[4], &[2], &[2, 5]] {
                let display = Handle::create(4, 3, 100, 0, false);
                assert_eq!(unsafe { tc_set_terminal_threshold(display.0, threshold) }, 0);
                let session = Session::recording(display, ALL_FORMATS);
                session.receive_text(format!("AAAAAAAAAAAAA{color}\x1b[2J").as_bytes(),
                    &format!("AAAAAAAAAAAAA{marker}!![[ED:2]]!!"));
                session.display.resize_without_output(5, 3);
                session.receive_text("\x1b[3;1HX\u{feff}\r\x1b[P".as_bytes(),
                    "!![[CUP:3;1]]!!X\u{feff}\r!![[DCH]]!!");
                session.display.resize_widths_without_output(widths, 3);
                session.display.assert_history_lines(&[expected],
                    format_args!("{color:?} threshold={threshold} widths={widths:?}"));
                session.stop(expected);
            }
        }
    }
}

#[test]
fn a_tab_left_before_an_erased_wrap_keeps_its_spaces_when_widened_directly() {
    for (color, marker) in ERASE_BACKGROUNDS {
        for widths in [&[11][..], &[8, 11], &[2, 11]] {
            let session = Session::all(10, 3);
            session.receive_text(format!("A\tABC\x1b[1;9H{color}\x1b[J\x1b[m").as_bytes(),
                &format!("A\tABC!![[CUP:1;9]]!!{marker}!![[ED]]!!!![[SGR]]!!"));
            assert_eq!(session.first_row(), "A       ");
            session.display.resize_widths_without_output(widths, 3);
            assert_eq!(session.first_row(), "A       ");
            session.stop("A\t");
        }
    }
}

#[test]
fn a_gap_before_an_exposed_tab_stays_selectable_across_rows_but_outside_history() {
    let session = Session::all(4, 3);
    session.receive_text("A\x1b[3G\t界\x1b[2;1H\x1b[J".as_bytes(),
        "A!![[CHA:3]]!!\t界!![[CUP:2;1]]!!!![[ED]]!!");
    assert_eq!(session.first_row(), "A  ");
    for width in [2, 5, 2, 4] {
        session.display.resize_without_output(width, 3);
        assert_eq!(session.first_row(), if width == 2 { "A " } else { "A  " });
        session.display.assert_history_lines(&["A"], format_args!("width={width}"));
    }
    session.stop("A \t");
}

#[test]
fn a_reflow_break_at_the_first_tab_stop_keeps_only_that_tabs_spaces() {
    for width in [10, 16] {
        let session = Session::all(width, 3);
        session.receive_text(b"A\t\t\x1b[44m\x1b[J\x1b[m", "A\t\t!![[SGR:44]]!!!![[ED]]!!!![[SGR]]!!");
        assert_eq!(session.first_row(), "A");
        for columns in [8, width, 8, width] {
            session.display.resize_without_output(columns, 3);
            assert_eq!(session.first_row(), "A       ");
        }
        session.stop("A\t\t");
    }
}

#[test]
fn tabs_expanded_by_received_or_reflowed_wraps_stay_visible_when_rejoined() {
    for wrapped in [false, true] {
        for narrow_first in [false, true] {
            let session = Session::all(4, 3);
            session.receive_text(b"A\t", "A\t");
            if wrapped {
                session.receive_text("界\x1b[2;1H\x1b[J".as_bytes(), "界!![[CUP:2;1]]!!!![[ED]]!!");
            }
            assert_eq!(session.first_row(), if wrapped { "A  " } else { "A" });
            if narrow_first {
                session.display.resize_without_output(2, 3);
                assert_eq!(session.first_row(), "A ");
            }
            session.display.resize_without_output(5, 3);
            let display = if wrapped || narrow_first { "A  " } else { "A" };
            let ids = check_display_rows(&session.display, 0, &[(display, 0, 0)], 0);
            check_history_text(&session.display, &ids, &[("A", 0, 0)]);
            session.stop("A\t");
        }
    }
}

#[test]
fn tab_in_an_existing_gap_refreshes_snapshot_element_ids() {
    let display = Handle::create(10, 6, 100, 0, false);
    display.feed(0, b"A\x1b[9GB", 0, b"");
    let revision = unsafe { (*display.snapshot().rows).display_revision };
    display.feed(0, b"\x1b[2G\t", 0, b"");
    let updated = display.snapshot();
    assert_ne!(unsafe { (*updated.rows).display_revision }, revision);
    let mut ids = [0; 9];
    assert_eq!(unsafe { tc_snapshot_element_ids(display.0, 0, ids.as_mut_ptr(), 9) }, 0);
    assert!(ids.iter().all(|id| *id != 0));
}

#[track_caller]
fn snapshot_row_ids<const N: usize>(display: &Handle, row: u32) -> [u64; N] {
    display.snapshot();
    let mut ids = [0; N];
    assert_eq!(unsafe { tc_snapshot_element_ids(display.0, row, ids.as_mut_ptr(), N as u32) }, 0);
    ids
}

#[test]
fn extending_a_redrawn_glyph_keeps_its_identity_and_records_the_new_spelling() {
    for alternate in [false, true] {
        let display = Handle::create(8, 3, 100, 0, false);
        if alternate { display.feed(0, b"\x1b[?47h", 0, b""); }
        display.feed(0, b"ZABC", 0, b"");
        let session = Session::recording(display, ALL_FORMATS);
        let ids = || snapshot_row_ids::<4>(&session.display, 0);
        let original = ids();
        session.receive_text(b"\rZA", "\rZA");
        assert_eq!(ids(), original);
        session.receive_text("\u{301}X".as_bytes(), "\u{301}X");
        let [z, a, x, c] = ids();
        assert_eq!([z, a, c], [original[0], original[1], original[3]]);
        assert!(x != 0 && !original.contains(&x));
        assert_eq!(session.first_row(), "ZA\u{301}XC");
        session.stop(if alternate { "ZA\u{301}XC" } else { "ZA\u{301}X" });
    }
}

#[test]
fn extending_a_redrawn_glyph_in_scrollback_keeps_its_identity() {
    let display = Handle::create(8, 3, 100, 0, false);
    display.feed(0, b"ZABC\r\nD\r\nE\x1b[1;2HA", 0, b"");
    let original = snapshot_row_ids::<4>(&display, 0);
    display.resize_without_output(8, 2);
    assert_eq!(display.snapshot().screen_start, 1);
    display.feed(0, "\u{301}".as_bytes(), 0, b"");
    display.resize_without_output(8, 3);
    check_history(&display, 0, &[("ZA\u{301}BC", 0, 0), ("D", 0, 0), ("E", 0, 0)]);
    assert_eq!(snapshot_row_ids::<4>(&display, 0), original);
}

#[test]
fn extending_a_glyph_after_an_identical_redraw_across_a_wrap_keeps_the_visible_identity() {
    for alternate in [false, true] {
        let display = Handle::create(4, 3, 100, 0, false);
        if alternate { display.feed(0, b"\x1b[?47h", 0, b""); }
        let ids = || snapshot_row_ids::<2>(&display, 1);
        display.feed(0, "\x1b[2;1H❤\u{fe0f}B\x1b[1;4H❤".as_bytes(), 0, b"");
        let original = ids();
        display.feed(0, "\u{fe0f}".as_bytes(), 0, b"");
        assert_eq!(ids(), original);
        display.feed(0, "\u{301}X".as_bytes(), 0, b"");
        let [heart, x] = ids();
        assert_eq!(heart, original[0]);
        assert!(x != 0 && !original.contains(&x));
    }
}

#[test]
fn deleting_an_inserted_gap_rejoins_only_consecutive_original_tab_columns() {
    for remove_tab_column in [false, true] {
        let mut session = Session::all(12, 4);
        session.receive(0, b"A\tB", "A\tB");
        let row = session.first_row_identity().0;
        let original = snapshot_row_ids::<9>(&session.display, 0);
        session.receive(0, b"\x1b[4G\x1b[@", "!![[CHA:4]]!!!![[ICH]]!!");
        let shifted = snapshot_row_ids::<10>(&session.display, 0);
        assert_eq!(shifted[..3], original[..3]);
        assert_eq!(shifted[3], 0);
        assert_eq!(shifted[4..], original[3..]);

        if remove_tab_column {
            session.receive(0, b"\x1b[2P", "!![[DCH:2]]!!");
        } else {
            session.receive(0, b"\x1b[P", "!![[DCH]]!!");
        }
        session.display.resize_widths_without_output(&[4, 12], 4);
        assert_eq!(session.first_row_identity().0, row);
        if remove_tab_column {
            assert_eq!(session.first_row(), "A      B");
            let surviving = snapshot_row_ids::<8>(&session.display, 0);
            assert_eq!(surviving[..3], original[..3]);
            assert_eq!(surviving[3..], original[4..]);
            session.stop("A      B");
        } else {
            assert_eq!(session.first_row(), "A       B");
            assert_eq!(snapshot_row_ids::<9>(&session.display, 0), original);
            session.stop("A\tB");
        }
    }
}

#[test]
fn snapshot_element_ids_follow_tabs_and_marks_until_they_are_erased() {
    let display = Handle::create(12, 6, 100, 0, false);
    let ids = || {
        let view = display.snapshot();
        let mut result = Vec::new();
        for index in 0..view.row_count {
            let row = unsafe { &*view.rows.add(index as usize) };
            let count = if row.position_count == 0 { row.text_length } else { row.position_count };
            let mut entries = vec![0; count as usize];
            assert_eq!(unsafe { tc_snapshot_element_ids(display.0, index, entries.as_mut_ptr(), count) }, 0);
            result.extend(entries);
        }
        result
    };
    display.feed(0, "A\t\u{feff}Z".as_bytes(), 0, b"");
    let initial = ids();
    assert_eq!(initial.len(), 10);
    assert!(initial.iter().enumerate().all(|(i, id)| *id != 0 && !initial[..i].contains(id)));
    let mut short = [0; 9];
    assert_eq!(unsafe { tc_snapshot_element_ids(display.0, 0, short.as_mut_ptr(), 9) }, 1);
    assert_eq!(short, [0; 9]);
    display.resize_without_output(4, 6);
    assert_eq!(ids(), initial);
    display.resize_without_output(12, 6);
    assert_eq!(ids(), initial);
    display.feed(0, "\x1b[2G\x1b[K\t\u{feff}Z".as_bytes(), 0, b"");
    let replaced = ids();
    assert_eq!(replaced.len(), initial.len());
    assert_eq!(replaced[0], initial[0]);
    assert!(replaced[1..].iter().all(|id| *id != 0 && !initial.contains(id)));
}

#[test]
fn snapshot_row_queries_reject_a_same_length_overwrite_until_export() {
    let display = Handle::create(6, 2, 100, 0, false);
    display.feed(0, b"\x1b[?47hABC", 0, b"");
    display.snapshot();
    display.feed(0, b"\rX", 0, b"");
    let check = |status| unsafe {
        let mut ids = [0; 3];
        let mut edge = 0;
        let mut count = 0;
        assert_eq!(tc_snapshot_element_ids(display.0, 0, ids.as_mut_ptr(), 3), status);
        assert_eq!(tc_snapshot_clip_glyphs(display.0, &mut edge, 1), status);
        assert_eq!(tc_snapshot_clip_runs(display.0, 0, std::ptr::null_mut(), 0, &mut count), status);
    };
    check(1);
    display.snapshot();
    check(0);
}

#[test]
fn alternate_tab_restores_spacing_but_not_clipped_element_ids() {
    let display = Handle::create(12, 6, 100, 0, false);
    let ids = || {
        let row = unsafe { &*display.snapshot().rows };
        let mut ids = vec![0; row.text_length as usize];
        assert_eq!(unsafe { tc_snapshot_element_ids(display.0, 0, ids.as_mut_ptr(), row.text_length) }, 0);
        ids
    };
    display.feed(0, b"\x1b[?47hA\tZ", 0, b"");
    let mut before = ids();
    for width in [4, 6, 3] {
        display.resize_widths_without_output(&[width, 12], 6);
        display.feed(0, b"\x1b[9GZ", 0, b"");
        let after = ids();
        let cut = width as usize;
        assert_eq!(after.len(), 9);
        assert_eq!(after[..cut], before[..cut]);
        assert!(after[cut..8].iter().all(|id| *id != 0 && !before.contains(id)));
        before = after;
    }
    display.feed(0, b"\x1b[H\x1b[4P", 0, b"");
    assert_eq!(ids(), before[4..]);
}

#[test]
fn alternate_clip_keeps_the_last_glyph_before_later_overwrites() {
    let display = Handle::create(8, 6, 100, 0, false);
    let mut edge = 0;
    assert_eq!(unsafe { tc_snapshot_clip_glyphs(display.0, &mut edge, 1) }, 1);
    display.feed(0, b"\x1b[?47hABCD", 0, b"");
    let ids = snapshot_row_ids::<4>(&display, 0);
    display.feed(0, b"\x1b[2GX", 0, b"");
    display.resize_widths_without_output(&[3, 8], 6);
    display.feed(0, b"\x1b[3GZ", 0, b"");
    assert_eq!(display.snapshot().row_count, 1);
    assert_eq!(unsafe { tc_snapshot_clip_glyphs(display.0, &mut edge, 0) }, 1);
    assert_eq!(unsafe { tc_snapshot_clip_glyphs(display.0, &mut edge, 1) }, 0);
    assert_eq!(edge, ids[2]);
    display.snapshot();
    assert_eq!(unsafe { tc_snapshot_clip_glyphs(display.0, &mut edge, 1) }, 0);
    assert_eq!(edge, 0);
}

#[test]
fn alternate_clip_runs_exclude_the_split_wide_glyph_at_the_reserved_limit() {
    let display = Handle::create(6, 2, 100, 0, false);
    display.feed(0, "\x1b[?47hABC界\x1b[2GX".as_bytes(), 0, b"");
    let ids = snapshot_row_ids::<4>(&display, 0);

    display.resize_at_advertised_limit(4, 2);
    let view = display.snapshot();
    assert_eq!(view.row_count, 1);
    let row = unsafe { &*view.rows };
    assert_eq!((row.split_cut, row.clip_text_end), (4, 3));
    let mut runs = [[0; 2]; 2];
    let mut count = 0;
    assert_eq!(unsafe { tc_snapshot_clip_runs(display.0, 0, std::ptr::null_mut(), 0, &mut count) }, 0);
    assert_eq!(count, 2);
    count = 0;
    assert_eq!(unsafe { tc_snapshot_clip_runs(display.0, 0, runs.as_mut_ptr(), 1, &mut count) }, 1);
    assert_eq!(count, 2);
    assert_eq!(runs, [[ids[2]; 2], [0; 2]]);
    assert_eq!(unsafe { tc_snapshot_clip_runs(display.0, 0, runs.as_mut_ptr(), 2, &mut count) }, 0);
    // C and A survive from the original line. X is newer than C.
    assert_eq!(count, 2);
    assert_eq!(runs, [[ids[2]; 2], [ids[0]; 2]]);
}

#[test]
fn alternate_clip_copy_budget_omits_rows_created_after_the_narrowest_cut() {
    let required = |cut_again: bool| {
        let display = Handle::create(8, 6, 100, 0, false);
        display.feed(0, b"\x1b[?47hABCDE", 0, b"");
        display.snapshot();
        display.resize_widths_without_output(&[2, 8], 6);
        display.feed(0, b"\r\nZ\r\nZ", 0, b"");
        if cut_again {
            display.resize_widths_without_output(&[4, 8], 6);
        }
        let mut cost = 0;
        assert_eq!(unsafe { tc_snapshot_copy_required(display.0, &mut cost) }, 0);
        let snapshot = display.snapshot();
        assert_eq!(snapshot.row_count, 3);
        assert_eq!(unsafe { (*snapshot.rows).clip_columns }, 2);
        cost
    };
    assert_eq!(required(true), required(false));
}

#[test]
fn alternate_clip_tracks_the_display_end_before_a_trailing_tab_is_restored() {
    let display = Handle::create(12, 6, 100, 0, false);
    display.feed(0, b"\x1b[?47hA\tZ\r\nA       Z", 0, b"");
    display.resize_widths_without_output(&[4, 12], 6);
    display.feed(0, b"\x1b[1;9HZ\x1b[H\x1b[4P", 0, b"");
    let view = display.snapshot();
    assert!(view.row_count >= 2);
    let rows = unsafe { std::slice::from_raw_parts(view.rows, 2) };
    assert_eq!((rows[0].clip_columns, rows[0].clip_text_end), (4, 1));
    assert_eq!((rows[1].clip_columns, rows[1].clip_text_end), (4, 4));
    assert_eq!(unsafe { (*display.snapshot().rows).clip_columns }, 0);
}

#[test]
fn alternate_clip_reports_the_split_glyph_even_after_rewriting_the_row() {
    let display = Handle::create(6, 6, 100, 0, false);
    display.feed(0, b"\x1b[?47hABCDE\r\nABCDE", 0, b"");
    display.snapshot();
    display.feed(0, "\x1b[1;3H界".as_bytes(), 0, b"");
    display.resize_widths_without_output(&[3, 6], 6);
    display.feed(0, b"\x1b[1;3HCDE", 0, b"");
    let view = display.snapshot();
    assert!(view.row_count >= 2);
    assert_eq!(unsafe { (*view.rows).split_cut }, 3);
    assert_eq!(unsafe { (*view.rows.add(1)).split_cut }, 0);
    assert_eq!(unsafe { (*display.snapshot().rows).split_cut }, 0);
}

#[test]
fn alternate_clip_is_reported_even_when_the_same_input_restores_the_normal_screen() {
    let display = Handle::create(4, 6, 100, 0, false);
    let clipped = |effects: Effects| effects.reserved0 & 2 != 0;
    assert!(!clipped(display.feed(0, b"\x1b[?47hABCD\x1b[?47l", 0, b"")));
    assert!(!clipped(display.prepare_resize(2, 6).apply(0)));
    assert!(clipped(display.feed(0, b"\x1b[?47h\x1b[?47l", 0, b"")));
    assert!(!clipped(display.feed(0, b"\x1b[?47h", 0, b"")));
    assert!(!clipped(display.prepare_resize(4, 6).apply(0)));
    assert!(clipped(display.prepare_resize(3, 6).apply(0)));
    assert!(!clipped(display.prepare_resize(3, 4).apply(0)));
}

#[test]
fn normal_reflow_is_reported_once_when_the_parked_page_returns() {
    for width in [4, 8] {
        let display = Handle::create(4, 6, 100, 0, false);
        let reflowed = |effects: Effects| effects.reserved0 & 1 != 0;
        assert!(!reflowed(display.feed(0, b"ABCDXY\x1b[?47h", 0, b"")));
        assert!(!reflowed(display.prepare_resize(5, 6).apply(0)));
        assert!(!reflowed(display.prepare_resize(width, 6).apply(0)));
        assert_eq!(reflowed(display.feed(0, b"\x1b[?47l\x1b[?47h", 0, b"")), width != 4);
        assert!(!reflowed(display.feed(0, b"\x1b[?47l", 0, b"")));
        assert!(reflowed(display.prepare_resize(3, 6).apply(0)));
        assert!(!reflowed(display.prepare_resize(3, 8).apply(0)));
    }
}

#[test]
fn short_reflow_buffer_returns_the_first_origin_and_total_count() {
    let display = Handle::create(4, 6, 100, 0, false);
    effects::assert_empty(&display.feed(0, b"ABCDEFGHI", 0, b""));
    let mut origins = [ReflowOrigin { row_id: 0, columns: 0, trailing_marks: 0, cell_marks: 0, line: 0 }; 2];
    let mut count = 0;
    assert_eq!(unsafe { tc_reflow_origins(display.0, origins.as_mut_ptr(), 1, &mut count) }, 1);
    assert_eq!(count, 2);
    assert_eq!((origins[0].columns, origins[1].columns), (4, 0));
}

// Safety: read must accept a null buffer at zero capacity and fully initialize
// the output when a one-entry copy succeeds and reports one entry.
#[track_caller]
unsafe fn single_reflow_entry<T>(
    display: &Handle,
    read: unsafe extern "C" fn(*mut std::ffi::c_void, *mut T, u32, *mut u32) -> i32,
) -> T {
    let mut required = 0;
    assert_eq!(unsafe { read(display.0, std::ptr::null_mut(), 0, &mut required) }, 0);
    assert_eq!(required, 1);

    let mut copied = 0;
    let mut entry = MaybeUninit::uninit();
    assert_eq!(unsafe { read(display.0, entry.as_mut_ptr(), 1, &mut copied) }, 0);
    assert_eq!(copied, 1);
    // A successful copy of one entry initialized the entire value.
    unsafe { entry.assume_init() }
}

#[track_caller]
fn single_reflow_origin(display: &Handle) -> ReflowOrigin {
    unsafe { single_reflow_entry(display, tc_reflow_origins) }
}

#[track_caller]
fn single_reflow_join(display: &Handle) -> ReflowOrigin {
    unsafe { single_reflow_entry(display, tc_reflow_joins) }
}

#[track_caller]
fn single_reflow_change(display: &Handle) -> ReflowChange {
    unsafe { single_reflow_entry(display, tc_reflow_changes) }
}

#[test]
fn marks_inside_a_wide_glyph_do_not_shift_marks_in_the_next_cell() {
    let display = Handle::create(8, 6, 100, 0, false);
    effects::assert_empty(&display.feed(0, "界\u{feff}B".as_bytes(), 0, b""));
    display.resize_without_output(2, 6);
    effects::assert_empty(&display.feed(0, "\x1b[1;2H\u{feff}".as_bytes(), 0, b""));
    let change = single_reflow_change(&display);
    assert_eq!((change.start, change.delta), (2, 0));
    assert_eq!((change.mark_delta, change.cell_mark_delta), (1, 0));
}

#[test]
fn joining_hard_lines_does_not_displace_existing_wraps() {
    for before in ["AB\r\nXY", "AB\r\nXYZ123"] {
        let display = Handle::create(8, 6, 100, 0, false);
        effects::assert_empty(&display.feed(0, before.as_bytes(), 0, b""));
        let original = display.snapshot();
        let head = unsafe { (*original.rows).logical_id };
        let joined = unsafe { (*original.rows.add(1)).logical_id };
        display.resize_without_output(4, 6);
        effects::assert_empty(&display.feed(0, b"\x1b[1;3HCDAB", 0, b""));
        for _ in 0..2 {
            let mut count = 0;
            assert_eq!(unsafe { tc_reflow_changes(display.0, std::ptr::null_mut(), 0, &mut count) }, 0);
            assert_eq!(count, 0, "{before:?}");
            let join = single_reflow_join(&display);
            assert_eq!((join.row_id, join.line, join.columns), (joined, head, 4));
            display.snapshot();
        }
        display.resize_without_output(8, 6);
        let mut count = 0;
        assert_eq!(unsafe { tc_reflow_joins(display.0, std::ptr::null_mut(), 0, &mut count) }, 0);
        assert_eq!(count, 0);
    }
}

#[test]
fn widening_a_glyph_reports_the_joined_line_on_screen_and_in_scrollback() {
    // Keep both rows on screen, archive only the glyph, or archive both rows.
    for (height, visible) in [(2, 2), (2, 1), (3, 1)] {
        let display = Handle::create(4, height, 100, 0, false);
        let input = if height == 2 { "\r\nBCDE" } else { "\r\nBCDE\r\nZ" };
        effects::assert_empty(&display.feed(0, input.as_bytes(), 0, b""));
        let original = display.snapshot();
        assert_eq!(original.row_count, height as u32);
        let head = unsafe { (*original.rows).id };
        let joined = unsafe { (*original.rows.add(1)).id };
        effects::assert_empty(&display.feed(0, "\x1b[Habc❤".as_bytes(), 0, b""));
        if height != visible { display.resize_without_output(4, visible); }
        effects::assert_empty(&display.feed(0, "\u{fe0f}".as_bytes(), 0, b""));
        let origin = single_reflow_origin(&display);
        assert_eq!((origin.row_id, origin.line, origin.columns), (joined, head, 3));
        let join = single_reflow_join(&display);
        assert_eq!((join.row_id, join.line, join.columns), (joined, head, 3));
    }
}

#[test]
fn shifting_a_wrapped_row_publishes_the_new_head_before_resize() {
    for (text, row, edit) in [
        ("ABCDEFG", 1, "\x1b[2;1H\x1b[L"),
        ("ABCDEFG", 1, "\x1b[2;6r\x1b[T"),
        ("ABCDEFG", 1, "\x1b[2;6r\x1b[2;1H\x1bM"),
        ("AB\r\nCDEFGHI", 2, "\x1b[2;1H\x1b[M"),
        ("AB\r\nCDEFGHI", 2, "\x1b[2;6r\x1b[S"),
    ] {
        let display = Handle::create(4, 6, 100, 0, false);
        effects::assert_empty(&display.feed(0, text.as_bytes(), 0, b""));
        let id = unsafe { (*display.snapshot().rows.add(row)).id };
        effects::assert_empty(&display.feed(0, edit.as_bytes(), 0, b""));
        let origin = single_reflow_origin(&display);
        assert_eq!((origin.row_id, origin.line, origin.columns), (id, id, 0), "{edit:?}");
    }
}

fn snapshot_line(display: &Handle, row: usize) -> i64 {
    let view = display.snapshot();
    assert!(row < view.row_count as usize);
    unsafe { (*view.rows.add(row)).logical_id }
}

fn reflow_to_four_columns(width: i32, input: &[u8], row: usize) -> (Handle, i64) {
    let display = Handle::create(width, 6, 100, 0, false);
    effects::assert_empty(&display.feed(0, input, 0, b""));
    let source = snapshot_line(&display, row);
    display.resize_without_output(4, 6);
    (display, source)
}

#[test]
fn deleting_the_last_continuation_leaves_a_removed_boundary_after_replacement() {
    let (display, source) = reflow_to_four_columns(12, b"ABCDZ123", 0);
    effects::assert_empty(&display.feed(0, b"\x1b[2;1H\x1b[M\x1b[1;4HDZ123", 0, b""));
    for _ in 0..2 {
        let change = single_reflow_change(&display);
        assert_eq!((change.line, change.start, change.destination), (source, 4, 0));
        display.snapshot();
    }
    display.resize_without_output(12, 6);
    let mut count = 0;
    assert_eq!(unsafe { tc_reflow_changes(display.0, std::ptr::null_mut(), 0, &mut count) }, 0);
    assert_eq!(count, 0);
}

#[test]
fn inserted_line_can_absorb_a_continuation_at_the_same_column() {
    let (display, source) = reflow_to_four_columns(8, b"ABCDEFG", 0);
    effects::assert_empty(&display.feed(0, b"\x1b[2;1H\x1b[L12345", 0, b""));
    let change = single_reflow_change(&display);
    let destination = snapshot_line(&display, 1);
    assert_ne!(source, destination);
    assert_eq!((change.line, change.destination, change.start, change.delta), (source, destination, 4, 0));
}

#[test]
fn splitting_a_wrap_moves_the_remaining_cells_to_the_new_line() {
    let (display, source) = reflow_to_four_columns(8, b"ABCDEFG", 0);
    effects::assert_empty(&display.feed(0, b"\x1b[H\r\n", 0, b""));
    let change = single_reflow_change(&display);
    assert_eq!((change.line, change.start, change.delta), (source, 4, -4));
    let destination = snapshot_line(&display, 1);
    assert_ne!(destination, source);
    assert_eq!(change.destination, destination);
}

#[test]
fn joined_lines_report_wrap_edits_relative_to_the_original_head() {
    for (input, edit, start, delta) in [
        ("AB\r\nAB界界ZX", "\x1b[1;3HCDABY界", 4, -1),
        ("AB\r\nABC界DDZ", "\x1b[2;4HX\x1b[1;3HCD1", 3, 1),
    ] {
        let (display, source) = reflow_to_four_columns(8, input.as_bytes(), 1);
        effects::assert_empty(&display.feed(0, edit.as_bytes(), 0, b""));
        let change = single_reflow_change(&display);
        assert_eq!((change.line, change.start, change.delta), (source, start, delta));
    }
}

#[test]
fn edits_between_resizes_report_only_changed_continuation_boundaries() {
    for (before, edit, start, delta, mark_delta) in [
        ("AB界界ZZ", "\x1b[1;3HY界", 4, -1, 0),
        ("ABC界DD", "\x1b[1;4HX", 3, 1, 0),
        ("ABCDCDEF", "\x1b[1;4HD\u{feff}", 4, 0, 1),
    ] {
        let (display, line) = reflow_to_four_columns(8, before.as_bytes(), 0);
        let mut count = 0;
        assert_eq!(unsafe { tc_reflow_changes(display.0, std::ptr::null_mut(), 0, &mut count) }, 0);
        assert_eq!(count, 0);
        effects::assert_empty(&display.feed(0, edit.as_bytes(), 0, b""));
        for _ in 0..2 {
            let change = single_reflow_change(&display);
            assert_eq!((change.line, change.start, change.marks), (line, start, 0));
            assert_eq!((change.delta, change.mark_delta), (delta, mark_delta));
            display.snapshot();
        }
        display.resize_without_output(8, 6);
        assert_eq!(unsafe { tc_reflow_changes(display.0, std::ptr::null_mut(), 0, &mut count) }, 0);
        assert_eq!(count, 0);
    }
}

#[test]
fn reflow_origins_measure_edits_before_the_next_snapshot() {
    for (before, edit, columns, marks, cell_marks) in [
        ("AB界界ZZ", "\x1b[1;3HY界", 3, 0, 0),
        ("ABC界DD", "\x1b[1;4HX\x1b[2;1HYZ", 4, 0, 0),
        ("ABC界DD", "\x1b[2;1HY界", 3, 0, 0),
        ("ABCDCDEF\x1b[2;1H\u{feff}", "\x1b[1;4HD\u{feff}\u{feff}", 4, 2, 2),
        ("AB界\u{feff}C", "\x1b[1;4H\u{feff}", 4, 2, 1),
    ] {
        let display = Handle::create(4, 6, 100, 0, false);
        effects::assert_empty(&display.feed(0, before.as_bytes(), 0, b""));
        let snapshot = display.snapshot();
        assert_eq!(snapshot.row_count, 2);
        let continuation = unsafe { (*snapshot.rows.add(1)).id };
        effects::assert_empty(&display.feed(0, edit.as_bytes(), 0, b""));
        let resize = display.prepare_resize(8, 6);
        let origin = single_reflow_origin(&display);
        assert_eq!(origin.row_id, continuation);
        assert_eq!(origin.cell_marks, cell_marks);
        assert_eq!((origin.columns, origin.trailing_marks), (columns, marks), "{before:?}");
        effects::assert_empty(&resize.apply(0));
    }
}

#[test]
fn retired_marks_are_counted_on_the_outgoing_side_of_the_wrap() {
    for (input, expected, cell_marks) in [
        ("ABCD", 0, 0), ("AB\u{feff}CD", 1, 1), ("AB\u{feff}\u{feff}CD", 2, 2),
        ("界CD\x1b[1;2H\u{feff}", 1, 0), ("A\u{feff}BCD", 0, 0),
        ("界\u{feff}CD\x1b[1;2H\u{feff}", 2, 1),
    ] {
        for snapshot in [false, true] {
            let display = Handle::create(2, 6, 100, 0, false);
            effects::assert_empty(&display.feed(0, input.as_bytes(), 0, b""));
            if snapshot { assert_eq!(display.snapshot().retired_trailing_marks, 0); }
            effects::assert_empty(&display.feed(0, "\x1b[2;1H\u{feff}".as_bytes(), 0, b""));
            effects::assert_empty(&display.feed(0, "\x1bEX".repeat(99).as_bytes(), 0, b""));
            display.resize_without_output(3, 6);
            let view = display.snapshot();
            assert_eq!(view.retired_display_columns, 2);
            assert_eq!(view.retired_trailing_marks, expected, "{input:?}, snapshot={snapshot}");
            assert_eq!(view.retired_cell_marks, cell_marks, "{input:?}, snapshot={snapshot}");
        }
    }
}

#[test]
fn retiring_a_wide_glyph_counts_both_columns_under_trailing_marks() {
    for width in [2, 3, 6] {
        for marks in ["\u{feff}", "\u{feff}\u{feff}"] {
            for snapshot in [false, true] {
                let display = Handle::create(width, 3, 100, 0, false);
                let prefix = "A".repeat(width as usize - 2);
                let input = format!("{prefix}界Z\x1b[1;{width}H{marks}\x1b[2;1H");
                effects::assert_empty(&display.feed(0, input.as_bytes(), 0, b""));
                if snapshot { assert_eq!(display.snapshot().retired_display_columns, 0); }
                effects::assert_empty(&display.feed(0, "\x1bEX".repeat(99).as_bytes(), 0, b""));
                let view = display.snapshot();
                assert_eq!(view.retired_display_columns, i64::from(width), "width={width} snapshot={snapshot}");
                assert_eq!(view.retired_display_units, i64::from(width) - 1 + marks.chars().count() as i64);
                assert_eq!(display.history().fragments[0].text, "Z");
            }
        }
    }
}

#[test]
fn retiring_an_edited_prefix_counts_display_columns_and_utf16_separately() {
    for (edit, units) in [("e\u{301}", 4), ("界", 2), ("A\u{feff}", 4)] {
        for snapshot_after_edit in [false, true] {
            let display = Handle::create(6, 6, 100, 0, false);
            effects::assert_empty(&display.feed(0, format!("ABCDEF\x1b[H{edit}").as_bytes(), 0, b""));
            if snapshot_after_edit { assert_eq!(display.snapshot().retired_display_columns, 0); }
            effects::assert_empty(&display.feed(0, "\x1bEX".repeat(99).as_bytes(), 0, b""));
            display.resize_without_output(3, 6);
            let view = display.snapshot();
            assert_eq!(view.retired_display_columns, 3);
            assert_eq!(view.retired_display_units, units);
            assert_eq!(display.history().fragments[0].text, "DEF");
        }
    }
}

#[test]
fn retired_display_prefix_includes_spaces_excluded_from_the_history_offset() {
    for prepare_before_resize in [false, true] {
        let display = Handle::create(8, 3, 100, 0, false);
        let input = format!("A\t界\x1b[2;1H\x1b[J{}", "\x1bEX".repeat(98));
        effects::assert_empty(&display.feed(0, input.as_bytes(), 0, b""));
        if prepare_before_resize {
            assert_eq!(display.snapshot().retired_display_units, 0);
            assert_eq!(display.history().fragments[0].text, "A");
        }
        for width in [3, 8] {
            display.resize_without_output(width, 3);
            assert_eq!(display.snapshot().retired_display_units, 3);
            assert_eq!(display.snapshot().retired_display_columns, 3);
            assert_eq!(display.history().fragments[0].at.offset, 1);
        }
    }
}

#[test]
fn a_painted_tab_tail_does_not_extend_the_next_reflow() {
    for fill_history in [false, true] {
        for colored in [false, true] {
            let session = Session::all(8, 3);
            if fill_history { session.fill_history_with_index(96); }
            let row = if fill_history { 2 } else { 1 };
            session.receive_text(format!("A\t界\x1b[{row};3H").as_bytes(),
                &format!("A\t界!![[CUP:{row};3]]!!"));
            if colored { session.receive_text(b"\x1b[44m", "!![[SGR:44]]!!"); }
            session.receive_text(b"\x1b[J\x1b[mX", "!![[ED]]!!!![[SGR]]!!X");
            for width in [5, 2] {
                session.display.resize_without_output(width, 3);
                if fill_history {
                    assert_eq!(session.display.history().fragments[0].text, "Z");
                }
            }
            let view = session.display.snapshot();
            assert_eq!((view.screen_start, view.cursor_row - view.screen_start, view.cursor_column),
                (if fill_history { 97 } else { 0 }, 1, 1), "history={fill_history} color={colored}");
            let prefix = if fill_history { format!("Z{}\r\n", "\r\nQ".repeat(96)) } else { String::new() };
            session.stop(&format!("{prefix}A X"));
        }
    }
}

#[test]
fn repainting_the_right_margin_does_not_retire_history_during_reflow() {
    for colored in [true, false] {
        let session = Session::all(8, 3);
        session.fill_history_with_index(98);
        session.receive_text(b"\x1b[3;8H", "!![[CUP:3;8]]!!");
        session.repaint_right_margin(colored);
        session.display.resize_without_output(2, 3);
        let page = session.display.history();
        assert_eq!(page.fragments.len(), 100);
        assert_eq!(page.fragments[0].text, "Z");
        session.stop(&format!("Z{}", "\r\nQ".repeat(98)));
    }
}

#[test]
fn repainting_the_right_margin_preserves_the_saved_row_during_reflow() {
    for colored in [true, false] {
        let session = Session::all(8, 3);
        session.receive_text(b"\x1b[1;8H", "!![[CUP:1;8]]!!");
        session.repaint_right_margin(colored);
        session.receive_text(b"\x1b[2;2H\x1b7\x1b[H", r#"!![[CUP:2;2]]!!!![[ESC:"7"]]!!!![[CUP]]!!"#);
        session.display.resize_without_output(2, 3);
        session.receive_text(b"\x1b8", r#"!![[ESC:"8"]]!!"#);
        let view = session.display.snapshot();
        assert_eq!((view.screen_start, view.cursor_row, view.cursor_column), (0, 1, 1));
        session.stop("");
    }
}

#[test]
fn a_painted_suffix_cannot_retire_the_oldest_line_early() {
    let session = Session::all(8, 3);
    let lines = format!("z\r\n{}", "q\r\n".repeat(97));
    session.receive_terminal(lines.as_bytes(), &lines, &lines);
    session.receive_text(b"AB \x1b[44m\x1b[J", "AB !![[SGR:44]]!!!![[ED]]!!");
    session.display.resize_without_output(2, 3);
    let view = session.display.snapshot();
    assert_eq!((view.row_count, view.screen_start), (100, 97));
    let rows = session.display.history().fragments;
    assert_eq!(rows[0].text, "z");
    assert_eq!(rows[98].text, "AB");
    assert_eq!((rows[99].text.as_str(), rows[99].at.offset), (" ", 2));
    session.stop("AB ");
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
        ("2J", "ED:2", right_margin, "X"),
        ("3J", "ED:3", wrapped, "ABCDX"),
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
fn editing_a_reflowed_gap_preserves_a_space_shifted_to_the_first_column() {
    for (edit, marker) in [
        ("", ""),
        ("\x1b[@\x1b[P", "!![[ICH]]!!!![[DCH]]!!"),
        ("\x1b[2GY\x1b[2GX", "!![[CHA:2]]!!Y!![[CHA:2]]!!X"),
    ] {
        let session = Session::all(10, 3);
        session.receive_text("ABCDEFGHIJK\x1b[H\x1b[KA\t\u{feff}\x1b[X".as_bytes(),
            "ABCDEFGHIJK!![[CUP]]!!!![[EL]]!!A\t\u{feff}!![[ECH]]!!");
        session.display.resize_without_output(40, 3);
        session.receive_text(b"\x1b[2G\x1b[7X\x1b[12GXX\x1b[12G \x1b[2;2HB",
            "!![[CHA:2]]!!!![[ECH:7]]!!!![[CHA:12]]!!XX!![[CHA:12]]!! !![[CUP:2;2]]!!B");
        session.receive_text(b"\x1b[1;20H\x1b[X\x1b[H\x1b[11P",
            "!![[CUP:1;20]]!!!![[ECH]]!!!![[CUP]]!!!![[DCH:11]]!!");
        if !edit.is_empty() { session.receive_text(edit.as_bytes(), marker); }
        session.receive_text(b"\x1b[20G\x1b[X", "!![[CHA:20]]!!!![[ECH]]!!");
        let rows = &[(" X", 0, 0), (" B", 0, 0)];
        check_history(&session.display, 0, rows);
        session.display.resize_widths_without_output(&[8, 40], 3);
        check_history(&session.display, 0, rows);
        session.stop(" X\r\nB");
    }
}

#[test]
fn wide_tabs_and_erasure_keep_history_positions_and_terminal_bytes_on_round_trip() {
    for width in [3, 5, 13] {
        let session = Session::all(10, 3);
        session.receive_terminal("a\t界Z\r\n".as_bytes(), "a\t界Z\r\n", "a\t界Z\r\n");
        session.receive_text("123456789界Q\x1b[D\x1b[K".as_bytes(), "123456789界Q!![[CUB]]!!!![[EL]]!!");
        check_retained(&session.display);
        session.display.resize_widths_without_output(&[width, 10], 3);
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
