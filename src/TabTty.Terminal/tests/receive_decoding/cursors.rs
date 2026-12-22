use super::*;

const SNAPSHOT_ALTERNATE_SCREEN: u32 = 4;
const CURSOR_PLAYBACKS: [Playback; 2] = [Playback::Whole, Playback::Bytewise];

#[track_caller]
fn check_screen_view(view: &SnapshotView, history: i32, alternate: bool) {
    assert_eq!(view.screen_start, history);
    assert_eq!(view.flags & SNAPSHOT_ALTERNATE_SCREEN != 0, alternate, "alternate screen");
}

#[track_caller]
fn check_cursor_position(view: &SnapshotView, row: i32, column: i32) {
    let screen_row = view.cursor_row - view.screen_start + 1;
    assert_eq!((screen_row, view.cursor_column + 1), (row, column));
}

#[derive(Clone, Copy)]
struct CursorExpectation {
    alternate: bool,
    row: usize,
    column: i32,
    line: &'static str,
}

impl CursorExpectation {
    #[track_caller]
    fn check(&self, s: &Session) {
        let view = s.display.snapshot();
        check_screen_view(&view, 0, self.alternate);
        check_cursor_position(&view, self.row as i32, self.column);
        assert_eq!(unsafe { snapshot_line(&view, self.row - 1) }.0, self.line);
    }
}

/// Read while the owning display is alive and has not performed another operation.
#[track_caller]
pub(super) unsafe fn snapshot_line(view: &SnapshotView, index: usize) -> (String, &[CellView]) {
    assert!(index < view.row_count as usize, "row {index} of {}", view.row_count);
    let row = *view.rows.add(index);
    let text = slice::from_raw_parts(row.text, row.text_length as usize);
    let cells = slice::from_raw_parts(row.cells, row.cell_count as usize);
    (String::from_utf16(text).unwrap(), cells)
}

impl Session {
    pub(super) fn echo(&mut self, bytes: &[u8]) {
        let flags = self.terminal_flag();
        let mut estimate = 0;
        unsafe {
            assert_eq!(tc_preflight(self.display.0, 0, 2, bytes.as_ptr(),
                bytes.len() as u32, flags, &mut estimate), 0);
            assert_eq!(tc_set_limit(self.display.0, estimate), 0);
            self.output.collect(self.display.feed(2, bytes, flags, b""));
            assert_eq!(tc_set_limit(self.display.0, u64::MAX), 0);
        }
    }

    pub(super) fn line(&self, index: usize) -> (String, Vec<CellView>) {
        let view = self.display.snapshot();
        let (text, cells) = unsafe { snapshot_line(&view, index) };
        (text, cells.to_vec())
    }

    #[track_caller]
    fn check_screen(&self, history: i32, alternate: bool) {
        check_screen_view(&self.display.snapshot(), history, alternate);
    }

    #[track_caller]
    fn check_normal_cursor(&self, history: i32, row: i32, column: i32, lines: &[&str]) {
        let view = self.display.snapshot();
        check_screen_view(&view, history, false);
        check_cursor_position(&view, row, column);
        assert_eq!(view.row_count as usize, lines.len());
        for (i, &expected) in lines.iter().enumerate() {
            assert_eq!(unsafe { snapshot_line(&view, i) }.0, expected, "row {i}");
        }
    }

    #[track_caller]
    fn resize_without_output(&mut self, columns: i32, rows: i32) {
        let lengths = |out: &Output| (out.raw.len(), out.text.len(), out.replies.len());
        let before = lengths(&self.output);
        assert!(self.output.terminal.is_empty(), "unexpected Terminal output before resize");
        self.resize(columns, rows);
        assert_eq!(lengths(&self.output), before);
        assert!(self.output.terminal.is_empty(), "unexpected Terminal output resizing to {columns}x{rows}");
    }

    #[track_caller]
    fn width_round_trip(&mut self, width: i32) {
        self.resize_without_output(width, 3);
        self.resize_without_output(4, 3);
    }

    #[track_caller]
    fn play_then_resize(&mut self, before: &RecordingScript, width: i32, playback: Playback) {
        before.play(self, playback);
        self.width_round_trip(width);
    }

    #[track_caller]
    fn check_stop_at(&mut self, terminal: &str, cursor: &CursorExpectation) {
        cursor.check(self);
        let recording = self.part != 0;
        self.check_stop(terminal);
        if recording { cursor.check(self); }
    }

    #[track_caller]
    fn check_stop(&mut self, terminal: &str) {
        let out = if self.part == 0 { self.take_output() } else { self.cutoff() };
        out.check_recording(b"", "", if self.formats & TERMINAL != 0 { terminal } else { "" });
    }

    pub(super) fn resize(&mut self, columns: i32, rows: i32) {
        unsafe {
            let handle = self.display.0;
            let mut required = 0;
            assert_eq!(tc_resize_required(handle, columns, rows, &mut required), 0);
            assert_eq!(tc_set_limit(handle, required), 0);
            let effects = self.display.prepare_resize(columns, rows).apply(0);
            self.output.collect(effects);
            assert_eq!(tc_set_limit(handle, u64::MAX), 0);
        }
    }
}

// The character set and cursor examples use one line and never request a reply.
#[derive(Clone, Copy, Debug)]
enum Operation<'a> {
    Data(&'a [u8]),
    Stderr(&'a [u8]),
    Echo(&'a [u8]),
    Stop(&'a str),
    Resume(u32),
}
use Operation::*;

#[track_caller]
fn check_text_steps(steps: &[(Operation, &str, &str)]) {
    let mut on = Session::new(0, false);
    let mut off = Session::recording(0, false, RAW | TERMINAL);
    for &(op, text, row) in steps {
        let apply = |s: &mut Session| {
            match op {
                Data(bytes) => s.receive(0, bytes),
                Stderr(bytes) => s.receive(1, bytes),
                Echo(bytes) => s.echo(bytes),
                Stop(_) => return s.cutoff(),
                Resume(part) => s.begin(part),
            }
            std::mem::take(&mut s.output)
        };
        let recorded = apply(&mut on);
        let control = apply(&mut off);
        let raw = match op { Data(bytes) | Stderr(bytes) => bytes, _ => &[] };
        let terminal = match op { Stop(published) => published, _ => "" };
        recorded.check_recording(raw, text, terminal);
        control.check_recording(raw, "", terminal);
        assert_eq!(recorded.replies, control.replies, "{op:?}");
        assert!(recorded.replies.is_empty(), "{op:?}");
        assert_eq!(recorded.decoded, control.decoded, "{op:?}");
        check_same_display(&on, &off, row);
    }
    assert_eq!((on.part, off.part), (0, 0));
}

#[track_caller]
pub(super) fn check_cursor_script(units: &[(&[u8], &str, &str)], observed: &str) {
    let mut steps = Vec::new();
    let mut script = RecordingScript::new(&[]);
    let mut checkpoints = Vec::new();
    for &(input, text, row) in units {
        steps.push((Data(input), text, row));
        let end = script.push(input, text, "");
        checkpoints.push((end, row));
    }
    let row = units.last().unwrap().2;
    steps.push((Stop(row), "", row));
    check_text_steps(&steps);

    script.check_split_rows(0, false, script.splits_and_bytewise(), row, observed, |s, at| {
        if let Some(&(_, expected)) = checkpoints.iter().find(|(end, _)| *end == at) {
            s.check_single_row(expected);
        }
    });
}

#[track_caller]
fn check_same_display(on: &Session, off: &Session, expected: &str) {
    let a = on.display.snapshot();
    let b = off.display.snapshot();
    let geometry = |v: &SnapshotView| (
        v.columns, v.screen_rows, v.screen_start, v.row_count, v.flags,
        v.cursor_row, v.cursor_column, v.cursor_shape,
    );
    assert_eq!(geometry(&a), geometry(&b));
    assert_eq!(a.screen_start, 0);
    assert!(a.row_count <= 1);
    if a.row_count == 0 {
        assert!(expected.is_empty());
        return;
    }
    let (text, cells) = unsafe { snapshot_line(&a, 0) };
    let (other_text, other_cells) = unsafe { snapshot_line(&b, 0) };
    assert_eq!(text, expected);
    assert_eq!(text, other_text);
    assert_eq!(cells.len(), other_cells.len());
    let rendition = |c: &CellView| (c.offset, c.length, c.width, c.foreground, c.background, c.flags);
    for (left, right) in cells.iter().zip(other_cells) {
        assert_eq!(rendition(left), rendition(right));
    }
}

pub(super) const GRAPHICS: &str = r#"!![[ESC:"(0"]]!!"#;
const ASCII: &str = r#"!![[ESC:"(B"]]!!"#;

#[test]
fn local_echo_shares_the_received_character_set_but_only_terminal_records_the_echo() {
    check_text_steps(&[
        (Data(b"\x1b(0"), GRAPHICS, ""),
        (Echo(b"q"), "", "─"),
        (Data(b"q"), "─", "──"),
        (Stop("──"), "", "──"),
    ]);
}

#[test]
fn confirmed_echo_can_designate_either_set_and_change_the_active_selection() {
    check_text_steps(&[
        (Echo(b"\x1b(0"), "", ""),
        (Data(b"q"), "─", "─"),
        (Stop("─"), "", "─"),
    ]);
    check_text_steps(&[
        (Data(b"\x1b(0"), GRAPHICS, ""),
        (Echo(b"\x1b(B\x1b)0"), "", ""),
        (Data(b"q\x0e"), "q!![[SO]]!!", "q"),
        (Echo(b"q\x0f"), "", "q─"),
        (Data(b"q"), "q", "q─q"),
        (Stop("q─q"), "", "q─q"),
    ]);
}

#[test]
fn sharing_a_character_set_keeps_the_decoder_unfinished_sequence_and_repeat_source_local() {
    for (before, first, after, text, row) in [
        (&b"\x1b("[..], "", &b"0q"[..], r#"!![[ESC:"(0"]]!!─"#, "X─"),
        (b"\xe3", "", b"\x81\x82", "あ", "Xあ"),
        (b"a", "a", b"\x1b[2b", "!![[REP:2]]!!", "aXaa"),
    ] {
        check_text_steps(&[
            (Data(before), first, first),
            (Echo(b"X"), "", &format!("{first}X")),
            (Data(after), text, row),
            (Stop(row), "", row),
        ]);
    }
    check_text_steps(&[
        (Echo(b"\x1b("), "", ""),
        (Data(b"q"), "q", "q"),
        (Echo(b"0q"), "", "q─"),
        (Data(b"q"), "─", "q──"),
        (Stop("q──"), "", "q──"),
    ]);
}

#[test]
fn unconfirmed_or_refused_echo_cannot_change_the_character_set() {
    for reject in [false, true] {
        let mut s = Session::new(0, false);
        let designation = b"\x1b(0";
        let mut required = 0;
        unsafe {
            let handle = s.display.0;
            let bytes = designation.as_ptr();
            let length = designation.len() as u32;
            assert_eq!(tc_preflight(handle, 0, 2, bytes, length, s.terminal_flag(), &mut required), 0);
            if reject {
                assert_eq!(tc_set_limit(handle, required - 1), 0);
                effects::expect_empty(2, |out| tc_feed(handle, 2, bytes, length, s.terminal_flag(), out));
                assert_eq!(tc_set_limit(handle, u64::MAX), 0);
            }
        }
        s.receive_checked(0, b"q", "q", "");
        s.echo(designation);
        s.output.check_and_clear_recording(b"", "", "");
        s.receive_checked(0, b"q", "─", "");
        assert_eq!(s.row(), "q─");
        s.cutoff().check_recording(b"", "", "q─");
    }
}

#[test]
fn recording_boundaries_do_not_reset_or_separate_the_shared_character_set() {
    let pause = [
        (Data(b"\x1b("), "", ""),
        (Stop(""), "!![[FRG:hex=1B28]]!!", ""),
        (Resume(3), "", ""),
    ];
    for resumed in [
        &[(Data(b"0q"), "!![[FRG:hex=30]]!!─", "─")][..],
        &[(Data(b"0"), "!![[FRG:hex=30]]!!", ""), (Data(b"q"), "─", "─")],
    ] {
        check_text_steps(&[&pause[..], resumed, &[(Stop("─"), "", "─")]].concat());
    }
    let echoed = [
        (Data(b"0q"), "!![[FRG:hex=30]]!!─", "─"),
        (Echo(b"q"), "", "──"),
        (Stop("──"), "", "──"),
        (Echo(b"\x1b(B"), "", "──"),
        (Resume(5), "", "──"),
        (Data(b"q"), "q", "──q"),
        (Stop("q"), "", "──q"),
    ];
    check_text_steps(&[&pause[..], &echoed].concat());
}

#[test]
fn ssh_data_and_stderr_have_independent_current_sets() {
    check_text_steps(&[
        (Data(b"\x1b(0"), GRAPHICS, ""),
        (Stderr(b"q"), "q", "q"),
        (Data(b"q"), "─", "q─"),
        (Stop("q─"), "", "q─"),
    ]);
}

type TextUnit = (&'static [u8], &'static str);
const DECSC: TextUnit = (b"\x1b7", r#"!![[ESC:"7"]]!!"#);
const DECRC: TextUnit = (b"\x1b8", r#"!![[ESC:"8"]]!!"#);
const CSI_RESTORE: TextUnit = (b"\x1b[u", r#"!![[CSI:"u"]]!!"#);
const SAVES: &[TextUnit] = &[
    DECSC,
    (b"\x1b[s", r#"!![[CSI:"s"]]!!"#),
    (b"\x1b[?1048h", "!![[SM:?1048]]!!"),
];
const RESTORES: &[TextUnit] = &[
    DECRC,
    CSI_RESTORE,
    (b"\x1b[?1048l", "!![[RM:?1048]]!!"),
];

#[test]
fn all_cursor_pairs_share_one_save_and_preserve_the_received_spelling_across_splits() {
    for &(save, save_marker) in SAVES {
        for &(restore, restore_marker) in RESTORES {
            check_cursor_script(&[
                (b"\x1b(0", GRAPHICS, ""),
                (save, save_marker, ""),
                (b"\x1b(B", ASCII, ""),
                (restore, restore_marker, ""),
                (b"q", "─", "─"),
            ], "q");
        }
    }
}

#[test]
fn repeated_restore_recovers_origin_rendition_both_designations_and_active_selection() {
    for &(save, save_text) in SAVES {
        for &(restore, restore_text) in RESTORES {
            let mut s = Session::new(0, false);
            s.receive_checked(0, b"\x1b[2;5r\x1b[?6h\x1b[2;3H\x1b[1;31;44m\x1b(B\x1b)0\x0e",
                concat!(r#"!![[CSI:"2;5r"]]!!!![[SM:?6]]!!!![[CUP:2;3]]!!!![[SGR:1;31;44]]!!"#,
                    r#"!![[ESC:"(B"]]!!!![[ESC:")0"]]!!!![[SO]]!!"#), "");
            s.receive_checked(0, save, save_text, "");
            for _ in 0..2 {
                s.receive_checked(0, b"\x1b(0\x1b)B\x0f\x1b[?6l\x1b[H\x1b[0m",
                    r#"!![[ESC:"(0"]]!!!![[ESC:")B"]]!!!![[SI]]!!!![[RM:?6]]!!!![[CUP]]!!!![[SGR:0]]!!"#, "");
                s.receive_checked(0, restore, restore_text, "");
                s.receive_step(0, ExpectedReceive::new(b"\x1b[6nq\x0fq\x0eq",
                    "!![[DSR:6]]!!─!![[SI]]!!q!![[SO]]!!─".as_bytes(), "", b"\x06\x1b[2;3R"));
                let (text, cells) = s.line(2);
                assert_eq!(text, "  ─q─");
                for cell in &cells[2..5] {
                    assert_eq!((cell.foreground, cell.background, cell.flags), (0x01cd0000, 0x010000ee, 1));
                }
            }
            let out = s.cutoff();
            // The cursor skipped the first two columns without writing spaces.
            out.check_recording(b"", "", "─q─");
        }
    }
}

#[test]
fn full_cursor_includes_pending_wrap_and_both_autowrap_settings() {
    for &(save, save_text) in SAVES {
        for &(restore, restore_text) in RESTORES {
            let mut s = Session::new(0, false);
            s.receive_checked(0, b"\x1b[1;80HA", "!![[CUP:1;80]]!!A", "");
            s.receive_checked(0, save, save_text, "");
            s.receive_checked(0, b"\x1b[?7l\x1b[H", "!![[RM:?7]]!!!![[CUP]]!!", "");
            s.receive_checked(0, restore, restore_text, "");
            s.receive_checked(0, b"B", "B", "");
            assert_eq!(s.row(), format!("{}A", " ".repeat(79)));
            assert_eq!(s.line(1).0, "B");
            s.cutoff().check_recording(b"", "", "AB");

            let mut s = Session::new(0, false);
            s.receive_checked(0, b"\x1b[?7l\x1b[1;80H", "!![[RM:?7]]!!!![[CUP:1;80]]!!", "");
            s.receive_checked(0, save, save_text, "");
            s.receive_checked(0, b"\x1b[?7h\x1b[H", "!![[SM:?7]]!!!![[CUP]]!!", "");
            s.receive_checked(0, restore, restore_text, "");
            s.receive_checked(0, b"AB", "AB", "");
            assert_eq!(s.row(), format!("{}B", " ".repeat(79)));
            s.cutoff().check_recording(b"", "", "B");
        }
    }
}

#[test]
fn a_fresh_screen_restores_home_with_default_style_sets_origin_and_wrap() {
    for (enter, marker) in [(&b""[..], ""), (b"\x1b[?47h", "!![[SM:?47]]!!")] {
        for &(restore, restore_text) in RESTORES {
            let mut s = Session::new(0, false);
            s.receive_checked(0, enter, marker, "");
            s.receive_checked(0, b"\x1b[2;5r\x1b[?6h\x1b[?7l\x1b[1;31m\x1b(0\x1b)0\x0e\x1b[3;4H",
                concat!(r#"!![[CSI:"2;5r"]]!!!![[SM:?6]]!!!![[RM:?7]]!!!![[SGR:1;31]]!!"#,
                    r#"!![[ESC:"(0"]]!!!![[ESC:")0"]]!!!![[SO]]!!!![[CUP:3;4]]!!"#), "");
            s.receive_checked(0, restore, restore_text, "");
            s.receive_checked(0, b"q\x1b)0q\x0eq", r#"q!![[ESC:")0"]]!!q!![[SO]]!!─"#, "");
            let (text, cells) = s.line(0);
            assert_eq!(text, "qq─");
            let c = cells[0];
            assert_eq!((c.foreground, c.background, c.flags), (0, 0, 0));
            s.receive_checked(0, restore, restore_text, "");
            s.receive_checked(0, b"\x0eq\x1b[1;80HAB", "!![[SO]]!!q!![[CUP:1;80]]!!AB", "");
            assert!(s.row().starts_with("qq─"));
            assert_eq!(s.line(1).0, "B");
            s.cutoff().check_recording(b"", "", &format!("qq─{}AB", " ".repeat(76)));
        }
    }
}

#[test]
fn reflow_remaps_the_normal_save_even_while_the_alternate_screen_is_active() {
    for parked in [false, true] {
        let mut s = Session::new(0, false);
        s.receive_checked(0, b"ABCDEFGHIJ\x1b(0\x1b[1;31m\x1b[s\x1b(B\x1b[0m\x1b[H",
            &format!(r#"ABCDEFGHIJ{GRAPHICS}!![[SGR:1;31]]!!!![[CSI:"s"]]!!{ASCII}!![[SGR:0]]!!!![[CUP]]!!"#), "");
        if parked {
            s.receive_checked(0, b"\x1b[?47hX\x1b7", r#"!![[SM:?47]]!!X!![[ESC:"7"]]!!"#, "ABCDEFGHIJ");
        }
        s.resize_without_output(4, 5);
        if parked {
            s.receive_checked(0, b"\x1b[?1049lq", "!![[RM:?1049]]!!─", "\r\nX");
        } else {
            s.receive_checked(0, b"\x1b8q", r#"!![[ESC:"8"]]!!─"#, "");
        }
        assert_eq!(s.row(), "ABCD");
        assert_eq!(s.line(1).0, "EFGH");
        let (text, cells) = s.line(2);
        assert_eq!(text, "IJ─");
        assert_eq!((cells[2].foreground, cells[2].flags), (0x01cd0000, 1));
        s.cutoff().check_recording(b"", "", if parked { "\r\n─" } else { "ABCDEFGHIJ─" });
    }
}

#[test]
fn restoring_a_saved_cursor_after_an_early_wide_wrap_uses_the_normal_screens_width() {
    for parked in [false, true] {
        let mut s = Session::new(0, false);
        s.resize_without_output(4, 5);
        s.receive_checked(0, "abc界\x1b(0\x1b7\x1b(B\x1b[H".as_bytes(),
            &format!(r#"abc界{GRAPHICS}!![[ESC:"7"]]!!{ASCII}!![[CUP]]!!"#), "");
        if parked {
            s.receive_checked(0, b"\x1b[?47h\x1b[3;1H\x1b[s",
                r#"!![[SM:?47]]!!!![[CUP:3;1]]!!!![[CSI:"s"]]!!"#, "abc界");
        }
        s.resize_without_output(7, 5);
        if parked { s.receive_checked(0, b"\x1b[?47l", "!![[RM:?47]]!!", ""); }
        s.receive_checked(0, b"\x1b[uq", r#"!![[CSI:"u"]]!!─"#, "");
        assert_eq!(s.row(), "abc界─");
        s.cutoff().check_recording(b"", "", if parked { "─" } else { "abc界─" });
    }
}

#[test]
fn last_save_is_shared_by_inputs_but_restore_changes_only_the_requesting_input() {
    for (data, stderr) in [(0, 1), (1, 0)] {
        let mut s = Session::new(0, false);
        s.receive_checked(data, b"\x1b(0\x1b7", r#"!![[ESC:"(0"]]!!!![[ESC:"7"]]!!"#, "");
        s.receive_checked(stderr, b"\x1b[s\x1b(0", r#"!![[CSI:"s"]]!!!![[ESC:"(0"]]!!"#, "");
        s.receive_checked(data, b"\x1b[?1048lq", "!![[RM:?1048]]!!q", "");
        s.receive_checked(stderr, b"q", "─", "");
        assert_eq!(s.row(), "q─");
        s.cutoff().check_recording(b"", "", "q─");
    }
}

#[test]
fn cursor_modes_before_and_after_a_screen_change_run_in_wire_order() {
    let normal = RecordingScript::new(&[
        (b"A", "A", ""),
        (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#, ""),
        (b"\x1b[?1048;47;1048h", "!![[SM:?1048;47;1048]]!!", "A"),
        (b"X", "X", ""),
        (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#, ""),
        (b"\x1b[?1048;47;1048l", "!![[RM:?1048;47;1048]]!!", "\r\nX"),
        (b"q", "─", ""),
    ]);
    let alternate = RecordingScript::new(&[
        (b"\x1b[?47h", "!![[SM:?47]]!!", "\r\n─"),
        (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#, ""),
        (b"\x1b8", r#"!![[ESC:"8"]]!!"#, ""),
        (b"q", "─", ""),
    ]);
    for playback in CURSOR_PLAYBACKS {
        let mut s = Session::new(0, false);
        normal.play(&mut s, playback);
        assert_eq!(s.row(), "A─");
        alternate.play(&mut s, playback);
        assert_eq!(s.row(), "─");
        s.cutoff().check_recording(b"", "", "\r\n─");
    }
}

#[test]
fn mode_1049_restores_the_normal_save_after_entering_via_mode_47() {
    let script = RecordingScript::new(&[
        (b"A", "A", ""),
        (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#, ""),
        (b"\x1b7", r#"!![[ESC:"7"]]!!"#, ""),
        (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#, ""),
        (b"\x1b[6G", "!![[CHA:6]]!!", ""),
        (b"\x1b[?47h", "!![[SM:?47]]!!", "A"),
        (b"X", "X", ""),
        (b"\x1b[s", r#"!![[CSI:"s"]]!!"#, ""),
        (b"\x1b[?1049l", "!![[RM:?1049]]!!", "\r\nX"),
        (b"q", "─", ""),
        (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#, ""),
        (b"\x1b[6G", "!![[CHA:6]]!!", ""),
        (b"\x1b[u", r#"!![[CSI:"u"]]!!"#, ""),
        (b"q", "─", ""),
    ]);
    for split in script.splits_and_bytewise() {
        let mut s = Session::new(0, false);
        script.play(&mut s, split);
        assert_eq!(s.row(), "A─", "split {split:?}");
        s.cutoff().check_recording(b"", "", "\r\n─");
    }
}

#[test]
fn repeated_mode_1049_saves_the_alternate_cursor_without_clearing_or_overwriting_the_normal_save() {
    let mut s = Session::new(0, false);
    s.receive_checked(0, b"\x1b[?47hOLD\x1b[?47lA\x1b(0\x1b[?1049hX",
        r#"!![[SM:?47]]!!OLD!![[RM:?47]]!!A!![[ESC:"(0"]]!!!![[SM:?1049]]!!X"#, "OLD\r\nA");
    assert_eq!(s.row(), "X");
    s.receive_checked(0, b"\x1b(B\x1b[?1049hY\x1b(0\x1b8q",
        r#"!![[ESC:"(B"]]!!!![[SM:?1049]]!!Y!![[ESC:"(0"]]!!!![[ESC:"8"]]!!q"#, "");
    assert_eq!(s.row(), "Xq");
    s.receive_checked(0, b"\x1b[?1049lq", "!![[RM:?1049]]!!─", "\r\nXq");
    assert_eq!(s.row(), "A─");
    s.receive_checked(0, b"\x1b[?47h\x1b[uq", r#"!![[SM:?47]]!!!![[CSI:"u"]]!!q"#, "\r\n─");
    assert_eq!(s.row(), "Xq");
    s.receive_checked(0, b"\x1b[?47l\x1b8q", r#"!![[RM:?47]]!!!![[ESC:"8"]]!!─"#, "\r\nXq");
    assert_eq!(s.row(), "A─");
    s.cutoff().check_recording(b"", "", "\r\n─");
}

#[test]
fn modes_47_and_1047_preserve_the_saves_and_only_1047_clears_contents_on_return() {
    let mut s = Session::new(0, false);
    s.receive_checked(0, b"\x1b(0\x1b7\x1b(BA\x1b[?47hX\x1b7Y\x1b(0\x1b[?47lq",
        &format!(r#"{GRAPHICS}!![[ESC:"7"]]!!{ASCII}A!![[SM:?47]]!!X!![[ESC:"7"]]!!Y{GRAPHICS}!![[RM:?47]]!!─"#),
        "A\r\nXY");
    assert_eq!(s.row(), "A─");
    s.receive_checked(0, b"\x1b[?1047hq", "!![[SM:?1047]]!!─", "\r\n─");
    assert_eq!(s.row(), "XY─");
    s.receive_checked(0, b"\x1b(B\x1b[?1047lq", r#"!![[ESC:"(B"]]!!!![[RM:?1047]]!!q"#, "\r\nXY─");
    assert_eq!(s.row(), "A─q");
    s.receive_checked(0, b"\x1b[?47h\x1b(0\x1b[uq", r#"!![[SM:?47]]!!!![[ESC:"(0"]]!!!![[CSI:"u"]]!!q"#, "\r\nq");
    assert_eq!(s.row(), " q");
    s.receive_checked(0, b"\x1b[?47l\x1b8q", r#"!![[RM:?47]]!!!![[ESC:"8"]]!!─"#, "\r\nq");
    assert_eq!(s.row(), "──q");
    s.cutoff().check_recording(b"", "", "\r\n─");
}

#[cfg(windows)]
#[test]
fn rejected_screen_changes_leave_the_current_screen_and_both_saves_untouched() {
    let mut s = Session::new(0, false);
    let before = b"A\x1b(0\x1b7\x1b(B\x1b[?47hXY\x1b7\x1b(0";
    s.receive_checked(0, before, concat!(
        r#"A!![[ESC:"(0"]]!!!![[ESC:"7"]]!!!![[ESC:"(B"]]!!!![[SM:?47]]!!"#,
        r#"XY!![[ESC:"7"]]!!!![[ESC:"(0"]]!!"#,
    ), "A");
    s.reject_with_status_request(b"\x1b[H\x1b[s\x1b[?47l\x1b(B\x1b[H\x1b[?1048h");
    s.receive_checked(0, b"q", "─", "");
    assert_eq!(s.row(), "XY─");
    s.receive_checked(0, b"\x1b8q", r#"!![[ESC:"8"]]!!q"#, "");
    assert_eq!(s.row(), "XYq");
    s.receive_checked(0, b"\x1b[?47l\x1b8q", r#"!![[RM:?47]]!!!![[ESC:"8"]]!!─"#, "\r\nXYq");
    assert_eq!(s.row(), "A─");
    let out = s.cutoff();
    assert!(out.replies.is_empty());
    out.check_recording(b"", "", "\r\n─");
}

#[test]
fn decstr_resets_only_the_issuing_input_and_the_active_save_and_preserves_history() {
    check_cursor_script(&[
        (b"\x1b(0", GRAPHICS, ""),
        (b"\x1b[s", r#"!![[CSI:"s"]]!!"#, ""),
        (b"\x1b[!p", r#"!![[CSI:"!p"]]!!"#, ""),
        (b"\x1b8", r#"!![[ESC:"8"]]!!"#, ""),
        (b"q", "q", "q"),
    ], "q");
    let mut s = Session::new(0, false);
    prepare_reset(&mut s, "X");
    s.receive_checked(0, b"\x1b[!pq", r#"!![[CSI:"!p"]]!!q"#, "");
    s.receive_checked(1, b"q", "─", "");
    assert_eq!(s.row(), "Xq─");
    s.receive_checked(0, b"\x1b8q", r#"!![[ESC:"8"]]!!q"#, "");
    assert_eq!(s.row(), "qq─");
    s.receive_checked(0, b"\x1b[?47l\x1b8q", r#"!![[RM:?47]]!!!![[ESC:"8"]]!!─"#, "\r\nqq─");
    assert_eq!(s.row(), "H");
    assert_eq!(s.line(5).0, "N─");
    s.cutoff().check_recording(b"", "", "\r\n─");
}

fn prepare_reset(s: &mut Session, alternate: &str) {
    let normal = "H\r\n1\r\n2\r\n3\r\n4\r\nN";
    s.receive_checked(0, format!("{normal}\x1b(0\x1b7\x1b[?47h{alternate}\x1b[s").as_bytes(),
        &format!(r#"{normal}{GRAPHICS}!![[ESC:"7"]]!!!![[SM:?47]]!!{alternate}!![[CSI:"s"]]!!"#), normal);
    s.receive_checked(1, b"\x1b(0", GRAPHICS, "");
}

#[cfg(windows)]
#[test]
fn ris_clears_both_screens_history_and_all_sets_and_saves_but_keeps_the_cp932_profile() {
    let mut s = Session::new(932, true);
    prepare_reset(&mut s, "XYZ");
    s.receive_checked(0, b"\x1b", "", "");
    s.receive_checked(0, b"cq", r#"!![[ESC:"c"]]!!q"#, "\r\nXYZ");
    s.receive_checked(1, b"q", "q", "");
    assert_eq!(s.row(), "qq");
    s.receive_checked(0, b"\x1b(0\x1b[uq\x82\xa0\x0e!\x0f",
        r#"!![[ESC:"(0"]]!!!![[CSI:"u"]]!!qあ!![[SO]]!!｡!![[SI]]!!"#, "");
    assert_eq!(s.row(), "qあ｡");
    s.receive_checked(0, b"\x1b[?47h\x1b(0\x1b8q", r#"!![[SM:?47]]!!!![[ESC:"(0"]]!!!![[ESC:"8"]]!!q"#, "\r\nqあ｡");
    assert_eq!(s.row(), "q");
    s.receive_checked(0, b"\x1b[?47l", "!![[RM:?47]]!!", "\r\nq");
    assert_eq!(s.row(), "qあ｡");
    s.cutoff().check_recording(b"", "", "");
}

const REPORTS: [TextUnit; 2] = [(b"\x1b[6n", "!![[DSR:6]]!!"), (b"\x1b[?6n", "!![[DSR:?6]]!!")];
type Reports = [&'static [u8]; 2];
const FIRST_ROW: Reports = [b"\x06\x1b[1;1R", b"\x07\x1b[?1;1R"];

impl<'a> RecordingScript<'a> {
    fn append_query(&mut self, (query, marker): TextUnit, reply: &'a [u8]) {
        self.push_with_reply(query, marker, "", reply);
    }

    fn append_reports(&mut self, reports: Reports) {
        for (query, reply) in REPORTS.into_iter().zip(reports) {
            self.append_query(query, reply);
        }
    }

    #[track_caller]
    fn play_and_check_cursor_across_formats(
        &self, columns: i32, masks: &[u32], stopped: &str, cursor: &CursorExpectation,
    ) {
        for &formats in masks {
            for playback in CURSOR_PLAYBACKS {
                let mut session = Session::with_size(columns, 5, 0, false, formats);
                self.play(&mut session, playback);
                session.check_stop_at(stopped, cursor);
            }
        }
    }
}

const ORIGIN: TextUnit = (b"\x1b[?6h", "!![[SM:?6]]!!");
const REGION: TextUnit = (b"\x1b[3;5r", r#"!![[CSI:"3;5r"]]!!"#);
const ENTER: TextUnit = (b"\x1b[?47h", "!![[SM:?47]]!!");
const ENTER_1047: TextUnit = (b"\x1b[?1047h", "!![[SM:?1047]]!!");
const ENTER_1049: TextUnit = (b"\x1b[?1049h", "!![[SM:?1049]]!!");
const LEAVE: TextUnit = (b"\x1b[?47l", "!![[RM:?47]]!!");
const LEAVE_1047: TextUnit = (b"\x1b[?1047l", "!![[RM:?1047]]!!");

fn check_restored_mode(
    initial: &str, set: &[TextUnit], unset: TextUnit, write: &[TextUnit], stopped: &str,
    reports: Option<Reports>, cursor: CursorExpectation,
) {
    for (enter, leave) in [(ENTER, LEAVE), (ENTER_1047, LEAVE_1047)] {
        for &save in SAVES {
            for &restore in RESTORES {
                for extra_save_restore in [false, true] {
                    let mut input = RecordingScript::literal(initial);
                    input.push(enter.0, enter.1, initial);
                    input.append_text(set);
                    input.append_text(&[save, unset, restore, leave]);
                    if extra_save_restore { input.append_text(&[DECSC, DECRC]); }
                    if let Some(pair) = reports { input.append_reports(pair); }
                    input.append_text(write);
                    input.play_and_check_cursor_across_formats(4, &RECORDING_MASKS, stopped, &cursor);
                }
            }
        }
    }
}

#[test]
fn switching_screens_clamps_the_cursor_to_the_restored_origin_for_both_reports_and_writes() {
    check_restored_mode("", &[REGION, ORIGIN], (b"\x1b[?6l", "!![[RM:?6]]!!"),
        &[(b"X", "X")], "X", Some(FIRST_ROW),
        CursorExpectation { alternate: false, row: 3, column: 2, line: "X" });
}

#[test]
fn switching_to_a_page_with_pending_wrap_honors_restored_autowrap_off() {
    check_restored_mode("ABCD", &[(b"\x1b[?7l", "!![[RM:?7]]!!")], (b"\x1b[?7h", "!![[SM:?7]]!!"),
        &[(b"X", "X"), (b"Y", "Y")], "Y", None,
        CursorExpectation { alternate: false, row: 1, column: 4, line: "ABCY" });
}

#[test]
fn screen_entry_and_return_clamp_both_ends_of_the_origin_region_before_any_restore() {
    let normal = CursorExpectation { alternate: false, row: 3, column: 2, line: "X" };
    let alternate = |row| CursorExpectation { alternate: true, row, ..normal };
    let cases: &[(&[TextUnit], CursorExpectation, Reports)] = &[
        (&[REGION, ORIGIN, ENTER], alternate(3), FIRST_ROW),
        (&[REGION, ORIGIN, ENTER_1047], alternate(3), FIRST_ROW),
        (&[REGION, ORIGIN, ENTER_1049], alternate(3), FIRST_ROW),
        (&[ENTER, REGION, ORIGIN, LEAVE], normal, FIRST_ROW),
        (&[ENTER, REGION, ORIGIN, LEAVE_1047], normal, FIRST_ROW),
        (&[REGION, ORIGIN, ENTER_1049, (b"\x1b[?1049l", "!![[RM:?1049]]!!")], normal, FIRST_ROW),
        (&[ENTER, (b"\x1b[5;1H", "!![[CUP:5;1]]!!"), LEAVE, (b"\x1b[2;3r", r#"!![[CSI:"2;3r"]]!!"#),
            ORIGIN, ENTER], alternate(3), [b"\x06\x1b[2;1R", b"\x07\x1b[?2;1R"]),
        (&[(b"\x1b[2;5r", r#"!![[CSI:"2;5r"]]!!"#), ORIGIN, ENTER_1049], alternate(2), FIRST_ROW),
        (&[REGION, ENTER_1049], alternate(1), FIRST_ROW),
        (&[REGION, ORIGIN], normal, FIRST_ROW),
        (&[(b"\x1b[1;5r", r#"!![[CSI:"1;5r"]]!!"#), ORIGIN, ENTER_1049], alternate(1), FIRST_ROW),
    ];
    for &(setup, cursor, reports) in cases {
        let mut before = Session::with_size(10, 5, 0, false, 0);
        let mut control = RecordingScript::text(setup);
        control.append_literal("Y");
        control.play(&mut before, Playback::Whole);
        CursorExpectation { line: "Y", ..cursor }.check(&before);
        for (&save, &restore) in SAVES.iter().zip(RESTORES) {
            let mut input = RecordingScript::text(setup);
            input.append_reports(reports);
            input.append_text(&[save, restore]);
            input.append_reports(reports);
            input.append_literal("X");
            input.play_and_check_cursor_across_formats(10, &[0, ALL_FORMATS], "X", &cursor);
        }
    }
}

impl Session {
    #[track_caller]
    fn check_position_report(&mut self, expected: &[u8]) {
        let (query, marker) = REPORTS[0];
        self.receive_step(0, ExpectedReceive::new(query, marker.as_bytes(), "", expected));
    }

    #[track_caller]
    fn check_position_before_and_after_restore(&mut self, restore: TextUnit, expected: &[u8]) {
        self.check_position_report(expected);
        let (query, marker) = REPORTS[0];
        self.receive_step(0, ExpectedReceive::new(&[b"\x1b[H", restore.0, query].concat(),
            format!("!![[CUP]]!!{}{marker}", restore.1).as_bytes(), "", expected));
    }
}

fn check_returned_cell(marks: usize, split: bool) {
    let leave = b"\x1b[?1049l";
    let mark = "\u{feff}".as_bytes();
    let combined = [&leave[..], mark].concat();
    for (columns, rows, tail) in [(4, 3, "\r\nB\r\nC"), (8, 2, "BCDEFGHI")] {
        let prefix = format!("A{}", "\u{feff}".repeat(marks));
        let input = format!("{prefix}\x1b[s{tail}");
        let text = format!(r#"{prefix}!![[CSI:"s"]]!!{tail}"#);
        let (published, remaining) = if tail.starts_with('\r') {
            (format!("{prefix}\r\nB\r\n"), "C".to_owned())
        } else {
            (String::new(), format!("{prefix}{tail}"))
        };
        for formats in RECORDING_MASKS {
            let mut s = Session::with_size(columns, rows, 0, false, formats);
            s.receive_checked(0, input.as_bytes(), &text, &published);
            s.resize_without_output(4, 2);
            s.check_screen(1, false);
            s.receive_checked(0, b"\x1b[?47hALT\x1b7", r#"!![[SM:?47]]!!ALT!![[ESC:"7"]]!!"#, &remaining);
            s.resize_without_output(columns, rows);
            s.check_screen(0, true);
            if split { s.receive_checked(0, leave, "!![[RM:?1049]]!!", "\r\nALT"); }
            let payload = if split { mark } else { &combined };
            if marks == 255 {
                if split {
                    s.receive_checked(0, payload, "\u{feff}", "");
                } else {
                    s.receive_checked(0, payload, "!![[RM:?1049]]!!\u{feff}", "\r\nALT");
                }
            } else {
                s.expect_rejection(payload, 0, 3);
                if !split {
                    s.check_screen(0, true);
                    assert_eq!(s.row(), "ALT");
                    s.check_position_before_and_after_restore(CSI_RESTORE, b"\x06\x1b[1;4R");
                    s.receive_checked(0, leave, "!![[RM:?1049]]!!", "\r\nALT");
                }
            }
            s.check_screen(0, false);
            s.check_position_before_and_after_restore(DECRC, b"\x06\x1b[1;2R");
            s.check_stop(if marks == 255 { "\r\n\u{feff}" } else { "" });
        }
    }
}

#[test]
fn a_returned_cell_accepts_its_last_format_mark_with_or_without_a_batch_boundary() {
    check_returned_cell(255, true);
    check_returned_cell(255, false);
}

#[test]
fn a_full_returned_cell_refuses_the_next_mark_after_a_completed_screen_switch() {
    check_returned_cell(256, true);
}

#[test]
fn a_full_cell_returning_from_history_rejects_the_entire_switch_before_execution() {
    check_returned_cell(256, false);
}

#[test]
fn a_resized_parked_page_uses_the_new_margins_when_selected() {
    for (columns, rows) in [(6, 5), (4, 6), (6, 6)] {
        for alternate in [false, true] {
            let mut s = Session::with_size(4, 5, 0, false, ALL_FORMATS);
            s.receive_checked(0, b"\x1b[2;5r\x1b[?6h\x1b[?47h",
                r#"!![[CSI:"2;5r"]]!!!![[SM:?6]]!!!![[SM:?47]]!!"#, "");
            if alternate { s.receive_checked(0, b"\x1b[?47l", "!![[RM:?47]]!!", ""); }
            s.resize_without_output(columns, rows);
            s.receive_checked(0, b"\x1b[3;5r\x1b[?6h", r#"!![[CSI:"3;5r"]]!!!![[SM:?6]]!!"#, "");
            if alternate {
                s.receive_checked(0, b"\x1b[?47h", "!![[SM:?47]]!!", "");
            } else {
                s.receive_checked(0, b"\x1b[?47l", "!![[RM:?47]]!!", "");
            }
            s.receive_step(0, ExpectedReceive::new(b"\x1b[6n\x1b[?6nX",
                b"!![[DSR:6]]!!!![[DSR:?6]]!!X", "", &FIRST_ROW.concat()));
            assert_eq!(s.line(2).0, "X");
            s.check_stop("X");
        }
    }
}

fn parked_wrap_with_format_marks(after_wrap: usize) -> Session {
    let mut s = Session::with_size(4, 2, 0, false, ALL_FORMATS);
    let first = after_wrap.min(128);
    let prefix = format!("ABCD{}E\r{}", "\u{feff}".repeat(128), "\u{feff}".repeat(first));
    s.receive_checked(0, format!("{prefix}\x1b[s").as_bytes(), &format!(r#"{prefix}!![[CSI:"s"]]!!"#), "");
    // Keep the initial batch within the limit while the two positions are still distinct.
    let rest = "\u{feff}".repeat(after_wrap - first);
    s.receive_checked(0, rest.as_bytes(), &rest, "");
    let published = format!("ABCD{}E", "\u{feff}".repeat(128 + after_wrap));
    s.receive_checked(0, b"\x1b[?47h", "!![[SM:?47]]!!", &published);
    s.resize_without_output(8, 2);
    s
}

#[test]
fn returning_from_a_wider_page_counts_marks_from_both_sides_of_a_soft_wrap() {
    for (leave, marker) in [(&b"\x1b[?47l"[..], "!![[RM:?47]]!!"), (b"\x1b[?1049l", "!![[RM:?1049]]!!")] {
        let mark = "\u{feff}".as_bytes();
        let combined = [leave, mark].concat();
        let mut s = parked_wrap_with_format_marks(127);
        s.receive_checked(0, &combined, &format!("{marker}\u{feff}"), "");
        s.check_screen(0, false);
        s.expect_rejection(mark, 0, 3);
        s.check_stop("\u{feff}");

        let mut s = parked_wrap_with_format_marks(128);
        s.expect_rejection(&combined, 0, 3);
        s.check_screen(0, true);
        s.check_position_report(b"\x06\x1b[1;1R");
        s.receive_checked(0, leave, marker, "");
        s.expect_rejection(mark, 0, 3);
        s.check_position_report(b"\x06\x1b[1;5R");
        s.check_stop("");
    }
}

#[test]
fn a_screen_switch_alone_is_refused_when_reflow_would_merge_too_many_marks() {
    let mut s = parked_wrap_with_format_marks(129);
    s.expect_rejection(b"\x1b[?1049l", 0, 3);
    s.check_screen(0, true);
    s.check_position_report(b"\x06\x1b[1;1R");
    s.check_stop("");
}

#[test]
fn returning_to_a_clipped_alternate_page_ignores_marks_outside_the_new_view() {
    let mark = "\u{feff}";
    let marks = mark.repeat(256);
    // Clipping the column keeps the same row. Clipping the row starts an independent body.
    for (position, stopped) in [("1;7", mark), ("3;1", "\r\n\u{feff}")] {
        for split in [true, false] {
            let mut s = Session::with_size(8, 3, 0, false, ALL_FORMATS);
            s.receive_checked(0, format!("\x1b[?47h\x1b[{position}H{marks}\x1b[?47l").as_bytes(),
                &format!("!![[SM:?47]]!!!![[CUP:{position}]]!!{marks}!![[RM:?47]]!!"), &marks);
            s.resize_without_output(4, 2);
            if split {
                s.receive_checked(0, b"\x1b[?47h", "!![[SM:?47]]!!", "");
                s.receive_checked(0, mark.as_bytes(), mark, "");
            } else {
                s.receive_checked(0, format!("\x1b[?47h{mark}").as_bytes(), &format!("!![[SM:?47]]!!{mark}"), "");
            }
            s.check_screen(0, true);
            s.check_stop(stopped);
        }
    }
}

#[test]
fn capacity_is_charged_only_to_the_screen_and_rows_that_can_receive_the_mark() {
    let mark = "\u{feff}";
    let mut s = Session::with_size(4, 2, 0, false, ALL_FORMATS);
    let prefix = format!("A{}", mark.repeat(256));
    s.receive_checked(0, format!("{prefix}\x1b[?47h").as_bytes(), &format!("{prefix}!![[SM:?47]]!!"), &prefix);
    s.receive_checked(0, mark.as_bytes(), mark, "");
    s.receive_checked(0, b"\x1b[?47l\r\nB\r\nC\x1b[?47h",
        "!![[RM:?47]]!!\r\nB\r\nC!![[SM:?47]]!!", &format!("\r\n{mark}\r\nB\r\nC"));
    s.resize_without_output(8, 2);
    // Leaving the alternate screen publishes both its retained mark and the new one.
    s.receive_checked(0, format!("{mark}\x1b[?47l{mark}").as_bytes(),
        &format!("{mark}!![[RM:?47]]!!{mark}"), &format!("\r\n{mark}{mark}"));
    s.check_screen(1, false);
    s.check_stop(&format!("\r\n{mark}"));
}

fn check_resize_pairs(rows: i32, run: impl Fn(&mut Session, TextUnit, TextUnit, Playback)) {
    for &save in SAVES {
        for &restore in RESTORES {
            for formats in RECORDING_MASKS {
                for playback in CURSOR_PLAYBACKS {
                    let mut s = Session::with_size(4, rows, 0, false, formats);
                    run(&mut s, save, restore, playback);
                    assert_eq!(s.part, 0);
                }
            }
        }
    }
}

const RETURN_MODES: [TextUnit; 2] = [LEAVE, LEAVE_1047];

#[test]
fn saving_after_origin_clamps_the_cursor_captures_the_visible_row() {
    for (rows, columns, lines, first, second) in [
        (4, 4, &["A\r\n", "B\r\n", "C\r\n"][..], "A", "B"),
        (3, 2, &["ABCD\r\n", "C\r\n"][..], "AB", "CD"),
    ] {
        let mut start = RecordingScript::new(&[]);
        for &line in lines {
            start.append_literal(line.strip_suffix('\n').unwrap());
            start.push(b"\n", "\n", line);
        }
        start.append_literal("D");
        start.push(b"\x1b[H", "!![[CUP]]!!", "");
        start.push(b"\x1b[?47h", "!![[SM:?47]]!!", "D");
        for leave in RETURN_MODES {
            for explicit_home in [true, false] {
                check_resize_pairs(rows, |s, save, restore, playback| {
                    start.play(s, playback);
                    s.resize_without_output(columns, 3);
                    RecordingScript::text(&[
                        (b"\x1b[2;3r", r#"!![[CSI:"2;3r"]]!!"#), (b"\x1b[?6h", "!![[SM:?6]]!!"), leave,
                    ]).play(s, playback);
                    if explicit_home {
                        RecordingScript::text(&[(b"\x1b[1;1H", "!![[CUP:1;1]]!!")]).play(s, playback);
                    }
                    s.check_normal_cursor(1, 2, 1, &[first, second, "C", "D"]);
                    let mut input = RecordingScript::text(&[
                        save, (b"\x1b[1;3r", r#"!![[CSI:"1;3r"]]!!"#), restore,
                    ]);
                    input.append_query(REPORTS[0], b"\x06\x1b[2;1R");
                    input.play(s, playback);
                    s.check_normal_cursor(1, 2, 1, &[first, second, "C", "D"]);
                    s.receive_checked(0, b"X", "X", "");
                    s.check_normal_cursor(1, 2, 2, &[first, second, "X", "D"]);
                    s.check_stop("\r\nX");
                });
            }
        }
    }
}

#[test]
fn a_height_change_while_parked_cannot_reinstate_a_cancelled_wrap_in_the_next_save() {
    for height in [2, 3, 4] {
        for leave in RETURN_MODES {
            for parked in [false, true] {
                check_resize_pairs(3, |s, save, restore, playback| {
                    let mut setup = RecordingScript::literal("ABCD");
                    setup.push(b"\x1b[?47h", "!![[SM:?47]]!!", "ABCD");
                    setup.append_text(&[
                        (b"\x1b[?7l", "!![[RM:?7]]!!"), save, (b"\x1b[?7h", "!![[SM:?7]]!!"), restore,
                    ]);
                    setup.play(s, playback);
                    if parked { s.resize_without_output(4, height); }
                    RecordingScript::text(&[leave]).play(s, playback);
                    if !parked { s.resize_without_output(4, height); }
                    s.check_normal_cursor(0, 1, 4, &["ABCD"]);
                    RecordingScript::text(&[save, (b"\x1b[H", "!![[CUP]]!!")]).play(s, playback);
                    s.resize_without_output(7, height);
                    RecordingScript::text(&[restore]).play(s, playback);
                    s.check_normal_cursor(0, 1, 4, &["ABCD"]);
                    s.receive_checked(0, b"X", "X", "");
                    s.check_normal_cursor(0, 1, 5, &["ABCX"]);
                    s.check_stop("X");
                });
            }
        }
    }
}

#[test]
fn a_width_round_trip_keeps_a_pending_wrap_distinct_from_the_next_row_start() {
    for intermediate in [2, 4, 8] {
        for pending in [false, true] {
            check_resize_pairs(3, |s, save, restore, playback| {
                let mut input = RecordingScript::literal(if pending { "ABCD" } else { "ABCDE\r" });
                input.append_text(&[save]);
                if pending { input.append_literal("E"); }
                s.play_then_resize(&input, intermediate, playback);
                RecordingScript::text(&[restore]).play(s, playback);
                let (row, column) = if pending { (1, 4) } else { (2, 1) };
                s.check_normal_cursor(0, row, column, &["ABCD", "E"]);
                RecordingScript::literal("\rX").play(s, playback);
                let expected = if pending { ["XBCD", "E"] } else { ["ABCD", "X"] };
                s.check_normal_cursor(0, row, 2, &expected);
                s.check_stop(&expected.concat());
            });
        }
    }
}

struct RestoreExpectation<'a> {
    reported: (i32, i32),
    cursor: (i32, i32),
    lines: &'a [&'a str],
    stopped: &'a str,
}

impl RestoreExpectation<'_> {
    #[track_caller]
    fn check_restore(&self, s: &mut Session, restore: TextUnit, edit: &str, playback: Playback) {
        let mut script = RecordingScript::text(&[restore]);
        let (row, column) = self.reported;
        let bytes = format!("\x06\x1b[{row};{column}R");
        script.append_query(REPORTS[0], bytes.as_bytes());
        script.append_literal(edit);
        script.play(s, playback);
        s.check_normal_cursor(0, self.cursor.0, self.cursor.1, self.lines);
        s.check_stop(self.stopped);
    }

    #[track_caller]
    fn restore_and_write(&self, s: &mut Session, edit: &str) {
        self.check_restore(s, CSI_RESTORE, edit, Playback::Whole);
    }
}

#[track_caller]
fn check_wrap_round_trip(
    s: &mut Session, before: &RecordingScript, restore: TextUnit, edit: &str, playback: Playback,
    (row, column): (i32, i32), written_column: i32, lines: [&str; 2],
) {
    let run = |session: &mut Session, width| {
        session.play_then_resize(before, width, playback);
        RestoreExpectation {
            reported: (row, column), cursor: (row, written_column), lines: &lines, stopped: &lines.concat(),
        }.check_restore(session, restore, edit, playback);
    };
    let mut control = Session::with_size(4, 3, 0, false, s.formats);
    run(&mut control, 4);
    run(s, 8);
}

#[test]
fn a_saved_empty_margin_before_a_wide_character_stays_on_the_preceding_row() {
    for glyph in ["界", "あ", "🙂"] {
        for (address, position, lines) in [
            (b"\x1b[1;4H", (1, 4), ["ABCX", glyph]),
            (b"\x1b[2;1H", (2, 1), ["ABC", "X"]),
        ] {
            check_resize_pairs(3, |s, save, restore, playback| {
                let (row, column) = position;
                let movement = format!("!![[CUP:{row};{column}]]!!");
                let mut before = RecordingScript::literal("ABC");
                before.append_text(&[(glyph.as_bytes(), glyph), (address, &movement), save]);
                check_wrap_round_trip(s, &before, restore, "X", playback, position, (column + 1).min(4), lines);
            });
        }
    }
}

#[test]
fn erasing_a_replaced_wide_glyph_keeps_both_sides_of_the_saved_wrap() {
    for glyph in ["界", "🙂"] {
        for (prefix, row, column, lines) in [
            ("ABC", 1, 4, ["XBC", ""]),
            ("ABC", 2, 1, ["ABC", "X"]),
            ("ABCD", 1, 4, ["XBCD", ""]),
            ("ABCD", 2, 1, ["ABCD", "X"]),
            ("ABCD", 2, 2, ["ABCD", "X"]),
            ("ABCD", 2, 3, ["ABCD", "X"]),
            ("ABCD", 2, 4, ["ABCD", "X"]),
        ] {
            check_resize_pairs(3, |s, save, restore, playback| {
                let movement = format!("!![[CUP:{row};{column}]]!!");
                let mut before = RecordingScript::literal(prefix);
                before.append_text(&[
                    (glyph.as_bytes(), glyph), (b"\r", "\r"), (b"\x1b[C", "!![[CUF]]!!"),
                    (b"X", "X"), (b"\x1b[D", "!![[CUB]]!!"), (b"\x1b[K", "!![[EL]]!!"),
                    (format!("\x1b[{row};{column}H").as_bytes(), &movement), save, (b"\x1b[H", "!![[CUP]]!!"),
                ]);
                check_wrap_round_trip(s, &before, restore, "\rX", playback, (row, column), 2, lines);
            });
        }
    }
}

#[test]
fn an_empty_continuation_after_a_full_row_survives_multiple_reflows() {
    for widths in [&[6, 8][..], &[8, 3, 7], &[5, 3]] {
        let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        s.receive_checked(0, "ABCD界\r\x1b[CX\x1b[D\x1b[K\x1b[2;3H\x1b[s\x1b[H".as_bytes(),
            "ABCD界\r!![[CUF]]!!X!![[CUB]]!!!![[EL]]!!!![[CUP:2;3]]!!!![[CSI:\"s\"]]!!!![[CUP]]!!", "");
        for &width in widths { s.resize_without_output(width, 3); }
        s.resize_without_output(4, 3);
        RestoreExpectation {
            reported: (2, 3), cursor: (2, 2), lines: &["ABCD", "X"], stopped: "ABCDX",
        }.restore_and_write(&mut s, "\rX");
    }
}

#[test]
fn a_saved_column_on_an_erased_continuation_survives_a_width_round_trip() {
    for (column, move_right, marker, edit, line) in [
        (1, &b""[..], "", "\rX", "X"),
        (2, b"\x1b[C", "!![[CUF]]!!", "X", " X"),
        (3, b"\x1b[2C", "!![[CUF:2]]!!", "X", "  X"),
        (4, b"\x1b[3C", "!![[CUF:3]]!!", "X", "   X"),
    ] {
        check_resize_pairs(3, |s, save, restore, playback| {
            let mut before = RecordingScript::literal("ABCDE\r");
            before.append_text(&[
                (b"\x1b[K", "!![[EL]]!!"), (move_right, marker), save, (b"\x1b[H", "!![[CUP]]!!"),
            ]);
            check_wrap_round_trip(s, &before, restore, edit, playback, (2, column), (column + 1).min(4), ["ABCD", line]);
        });
    }
}

#[test]
fn a_save_before_the_wide_character_arrives_follows_the_margin_through_history() {
    let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
    s.receive_checked(0, "ABC\x1b[s界".as_bytes(), r#"ABC!![[CSI:"s"]]!!界"#, "");
    s.resize_without_output(4, 1);
    s.check_screen(1, false);
    s.resize_without_output(8, 1);
    s.resize_without_output(4, 1);
    s.check_screen(1, false);
    s.resize_without_output(4, 3);
    RestoreExpectation {
        reported: (1, 4), cursor: (1, 4), lines: &["ABCX", "界"], stopped: "ABCX界",
    }.restore_and_write(&mut s, "X");
}

#[test]
fn an_erased_wide_wrap_keeps_an_empty_row_before_the_next_hard_line() {
    for width in [4, 8, 3, 2] {
        let mut s = Session::with_size(4, 4, 0, false, ALL_FORMATS);
        s.receive_checked(0, "ABC界\r\x1b[K\x1b[s\r\nZ".as_bytes(),
            "ABC界\r!![[EL]]!!!![[CSI:\"s\"]]!!\r\nZ", "ABC\r\n");
        s.resize_without_output(width, 4);
        s.resize_without_output(4, 4);
        RestoreExpectation {
            reported: (2, 1), cursor: (2, 2), lines: &["ABC", "X", "Z"], stopped: "X\r\nZ",
        }.restore_and_write(&mut s, "X");
    }
}

#[test]
fn a_wide_margin_survives_a_second_save_while_clipped_with_wrap_off() {
    for prefix in ["ABC", "A界"] {
        let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        s.receive_checked(0, format!("{prefix}界\x1b[1;4H\x1b[?7l\x1b[s\x1b[?47h").as_bytes(),
            &format!(r#"{prefix}界!![[CUP:1;4]]!!!![[RM:?7]]!!!![[CSI:"s"]]!!!![[SM:?47]]!!"#),
            &format!("{prefix}界"));
        s.resize_without_output(3, 3);
        s.receive_checked(0, b"\x1b[?47l\x1b[u\x1b[s\x1b[H",
            r#"!![[RM:?47]]!!!![[CSI:"u"]]!!!![[CSI:"s"]]!!!![[CUP]]!!"#, "");
        s.width_round_trip(8);
        // Entering the alternate screen already captured the wide glyph.
        RestoreExpectation {
            reported: (1, 4), cursor: (1, 4), lines: &[&format!("{prefix}Y"), "界"], stopped: "Y",
        }.restore_and_write(&mut s, "XY");
    }
}

#[test]
fn a_saved_middle_row_survives_erasing_the_rest_of_the_display() {
    let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
    s.receive_checked(0, b"ABCDEFGHI\x1b[2;1H\x1b[J\x1b[s\x1b[H",
        r#"ABCDEFGHI!![[CUP:2;1]]!!!![[ED]]!!!![[CSI:"s"]]!!!![[CUP]]!!"#, "");
    s.width_round_trip(8);
    RestoreExpectation {
        reported: (2, 1), cursor: (2, 2), lines: &["ABCD", "X", ""], stopped: "ABCDX",
    }.restore_and_write(&mut s, "\rX");
}

#[test]
fn a_saved_styled_blank_after_a_wide_wrap_keeps_its_column() {
    for color in [31, 41] {
        let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        let before = format!("ABC界\r\x1b[{color}m\x1b[K\x1b[C\x1b[s\x1b[H");
        s.receive_checked(0, before.as_bytes(),
            &format!("ABC界\r!![[SGR:{color}]]!!!![[EL]]!!!![[CUF]]!!!![[CSI:\"s\"]]!!!![[CUP]]!!"), "");
        s.width_round_trip(8);
        RestoreExpectation {
            reported: (2, 2), cursor: (2, 3), lines: &["ABC", " X"], stopped: "ABC X",
        }.restore_and_write(&mut s, "X");
    }
}

#[test]
fn erase_display_includes_both_cells_of_a_wide_grapheme_at_the_boundary() {
    for alternate in [false, true] {
        for (edit, column, expected) in [("J", 3, "A"), ("0J", 3, "A"), ("1J", 2, "   B")] {
            let mut s = Session::with_size(4, 3, 0, false, 0);
            if alternate { s.receive(0, b"\x1b[?47h"); }
            s.receive(0, format!("A界B\x1b[1;{column}H\x1b[44m\x1b[{edit}").as_bytes());
            let view = s.display.snapshot();
            check_cursor_position(&view, 1, column);
            let (line, cells) = unsafe { snapshot_line(&view, 0) };
            assert_eq!(line, expected);
            assert!(cells[1..3].iter().all(|cell| cell.width == 0 && cell.background == 0x010000ee));
        }
    }
}

#[test]
fn ed_three_preserves_the_page_cursor_and_margins_and_only_clears_active_normal_scrollback() {
    let mut s = Session::with_size(4, 3, 0, false, 0);
    s.receive(0, b"1\r\n2\r\n3\r\n4");
    s.check_screen(1, false);
    s.receive(0, b"\x1b[?47hA\x1b[1;2r\x1b[2;3H\x1b[3J");
    assert_eq!(s.row(), "A");
    check_cursor_position(&s.display.snapshot(), 2, 3);
    s.receive(0, b"\n");
    check_cursor_position(&s.display.snapshot(), 2, 3);
    s.receive(0, b"\x1b[?47l");
    s.check_screen(1, false);
    s.receive(0, b"\x1b[1;2r\x1b[2;3H\x1b[3J");
    s.check_normal_cursor(0, 2, 3, &["2", "3", "4"]);
    s.receive(0, b"\n");
    s.check_normal_cursor(0, 2, 3, &["3", "", "4"]);
}

#[test]
fn display_erasure_cancels_wrap_without_changing_autowrap_on_either_screen() {
    for alternate in [false, true] {
        for wrap in [false, true] {
            for edit in ["J", "0J", "1J", "2J"] {
                let mut s = Session::with_size(4, 3, 0, false, 0);
                if alternate { s.receive(0, b"\x1b[?47h"); }
                if !wrap { s.receive(0, b"\x1b[?7l"); }
                s.receive(0, format!("ABCD\x1b[{edit}X").as_bytes());
                s.check_position_report(b"\x06\x1b[1;4R");
                s.receive(0, b"Y");
                let view = s.display.snapshot();
                check_screen_view(&view, 0, alternate);
                if wrap {
                    check_cursor_position(&view, 2, 2);
                    assert_eq!(unsafe { snapshot_line(&view, 1) }.0, "Y");
                } else {
                    check_cursor_position(&view, 1, 4);
                    assert!(unsafe { snapshot_line(&view, 0) }.0.ends_with('Y'));
                }
            }
        }
    }
}

#[test]
fn a_saved_row_follows_retirement_until_evicted_then_stays_at_its_screen_coordinate() {
    for (retired, restored_row) in [(2, 97), (99, 2)] {
        let mut s = Session::with_size(4, 3, 0, false, 0);
        s.receive(0, &b"q\r\n".repeat(97));
        s.receive(0, b"a\r\nB\r\nc\x1b[2;3H\x1b[s");
        s.resize_without_output(4, 1);
        s.receive(0, &b"\r\n".repeat(retired));
        s.receive(0, b"\x1b[?47h\x1b[1;4H\x1b[s");
        s.resize_without_output(5, 100);
        s.receive(0, b"\x1b[H\x1b[u");
        check_cursor_position(&s.display.snapshot(), 1, 4);
        s.receive(0, b"\x1b[?47l\x1b[u");
        let view = s.display.snapshot();
        check_screen_view(&view, 0, false);
        check_cursor_position(&view, restored_row, 3);
        if retired == 2 {
            assert_eq!(unsafe { snapshot_line(&view, 96) }.0, "B");
        }

        s.receive(0, b"\x1b[3;4H\x1b[s\x1b[H");
        s.resize_without_output(5, 1);
        s.receive(0, b"\r\n");
        s.resize_without_output(4, 100);
        s.receive(0, b"\x1b[u");
        check_cursor_position(&s.display.snapshot(), 2, 4);
    }
}

#[test]
fn repainting_a_shifted_margin_preserves_the_saved_cursor_during_reflow() {
    for (edit, marker) in [("P", "DCH"), ("@", "ICH")] {
        for (color, sgr, background) in [("", "", 0), ("\x1b[44m", "!![[SGR:44]]!!", 0x010000ee)] {
            let mut s = Session::with_size(8, 3, 0, false, ALL_FORMATS);
            s.receive_checked(0, format!("\x1b[8GZ\x1b[1;8H{color}\x1b[@").as_bytes(),
                &format!("!![[CHA:8]]!!Z!![[CUP:1;8]]!!{sgr}!![[ICH]]!!"), "");
            assert_eq!(s.line(0).1[7].background, background);
            s.receive_checked(0, format!("\x1b[m\x1b[{edit}\x1b[2;2H\x1b7\x1b[H").as_bytes(),
                &format!(r#"!![[SGR]]!!!![[{marker}]]!!!![[CUP:2;2]]!!!![[ESC:"7"]]!!!![[CUP]]!!"#), "");
            assert!(s.line(0).1.iter().all(|cell| cell.background == 0));
            s.resize_without_output(2, 3);
            s.receive_checked(0, b"\x1b8", r#"!![[ESC:"8"]]!!"#, "");
            let view = s.display.snapshot();
            check_screen_view(&view, 1, false);
            check_cursor_position(&view, 3, 2);
            s.check_stop("");
        }
    }
}

#[test]
fn the_last_erased_row_survives_a_series_of_width_changes() {
    // At width two the reflow occupies four rows for the ASCII case and
    // three for the early wide wrap. Only untouched page rows keep paint.
    for (input, prefix, used_at_two) in [("AAAAAAA", "AAA", 4), ("AA界CC", "AA", 3)] {
        for (color, marker) in [("", ""), ("\x1b[41m", "!![[SGR:41]]!!")] {
            let mut s = Session::with_size(3, 6, 0, false, ALL_FORMATS);
            s.receive_checked(0, format!("{input}\x1b[2;1H{color}\x1b[J\x1b[3;2H\x1b[s\x1b[H").as_bytes(),
                &format!(r#"{input}!![[CUP:2;1]]!!{marker}!![[ED]]!!!![[CUP:3;2]]!!!![[CSI:"s"]]!!!![[CUP]]!!"#), "");
            for width in [8, 2, 7, 3] { s.resize_without_output(width, 6); }
            let view = s.display.snapshot();
            let mut lines = vec![prefix, "   ", " X"];
            if !color.is_empty() {
                for index in 3..6 {
                    let (text, cells) = unsafe { snapshot_line(&view, index) };
                    assert!(text.is_empty());
                    assert_eq!(cells.len(), if index < used_at_two { 0 } else { 2 });
                    assert!(cells.iter().all(|cell| cell.width == 0 && cell.background == 0x01cd0000));
                    lines.push("");
                }
            }
            assert_eq!((view.row_count as usize, view.screen_start), (lines.len(), 0), "{input} {color:?}");
            let mut retained = 0;
            assert_eq!(unsafe { tc_history_prepare(s.display.0, 31, 37, 1, &mut retained) }, 0);
            assert_eq!(retained, 3);
            RestoreExpectation {
                reported: (3, 2), cursor: (3, 3), lines: &lines, stopped: &format!("{prefix}    X"),
            }.restore_and_write(&mut s, "X");
        }
    }
}

struct WrapExpectation {
    published: &'static str,
    after: RestoreExpectation<'static>,
}

#[test]
fn a_narrow_replacement_after_a_wide_wrap_preserves_the_saved_row_and_next_line() {
    for (erase, marker) in [("", ""), ("\x1b[K", "!![[EL]]!!")] {
        for (position, move_text, tail, tail_text, expected) in [
            ("", "", "\r\nQ", "\r\nQ", WrapExpectation {
                published: "ABCZ\r\n",
                after: RestoreExpectation {
                    reported: (2, 2), cursor: (2, 3), lines: &["ABC", "ZX", "Q"], stopped: "X\r\nQ",
                },
            }),
            ("\x1b[2;4H", "!![[CUP:2;4]]!!", "\x1b[H", "!![[CUP]]!!", WrapExpectation {
                published: "",
                after: RestoreExpectation {
                    reported: (2, 4), cursor: (2, 4), lines: &["ABC", "Z  X"], stopped: "ABCZ  X",
                },
            }),
        ] {
            let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
            let before = format!("ABC界\r{erase}Z{position}\x1b[s{tail}");
            s.receive_checked(0, before.as_bytes(),
                &format!("ABC界\r{marker}Z{move_text}!![[CSI:\"s\"]]!!{tail_text}"), expected.published);
            s.width_round_trip(8);
            expected.after.restore_and_write(&mut s, "X");
        }
    }
}

#[test]
fn replacing_the_second_cell_of_a_wrapped_glyph_preserves_the_gap_and_pending_wrap() {
    for (replacement, tail, edit, expected) in [
        ("Z", "\x1b[H", "\rX", WrapExpectation {
            published: "",
            after: RestoreExpectation {
                reported: (2, 3), cursor: (2, 2), lines: &["ABC", "XZ"], stopped: "ABCXZ",
            },
        }),
        ("ZYX", "\r\nQ", "W", WrapExpectation {
            published: "ABC ZYX\r\n",
            after: RestoreExpectation {
                reported: (2, 4), cursor: (3, 2), lines: &["ABC", " ZYX", "W"], stopped: "W",
            },
        }),
    ] {
        let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        let before = format!("ABC界\r\x1b[C{replacement}\x1b[s{tail}");
        let movement = if tail == "\x1b[H" { "!![[CUP]]!!" } else { tail };
        s.receive_checked(0, before.as_bytes(),
            &format!("ABC界\r!![[CUF]]!!{replacement}!![[CSI:\"s\"]]!!{movement}"), expected.published);
        s.width_round_trip(8);
        expected.after.restore_and_write(&mut s, edit);
    }
}

fn erased_margin_inputs() -> [RecordingScript<'static>; 2] {
    let mut el = RecordingScript::literal("ABCDE\r");
    el.append_text(&[
        (b"\x1b[K", "!![[EL]]!!"), (b"\x1b[1;3H", "!![[CUP:1;3]]!!"), (b"\x1b[K", "!![[EL]]!!"),
    ]);
    let mut ed = RecordingScript::literal("ABCDE");
    ed.append_text(&[(b"\x1b[1;3H", "!![[CUP:1;3]]!!"), (b"\x1b[J", "!![[ED]]!!")]);
    for script in [&mut el, &mut ed] {
        script.append_text(&[
            (b"\x1b[2;1H", "!![[CUP:2;1]]!!"), (b"\x1b[s", r#"!![[CSI:"s"]]!!"#), (b"\x1b[H", "!![[CUP]]!!"),
        ]);
    }
    [el, ed]
}

#[test]
fn saved_empty_continuation_restores_the_partially_erased_prefix() {
    for before in erased_margin_inputs() {
        for playback in CURSOR_PLAYBACKS {
            let mut session = Session::with_size(4, 3, 0, false, ALL_FORMATS);
            session.play_then_resize(&before, 8, playback);
            RestoreExpectation {
                reported: (2, 1), cursor: (2, 2), lines: &["AB  ", "X"], stopped: "AB  X",
            }.check_restore(&mut session, CSI_RESTORE, "\rX", playback);
        }
    }
}

#[test]
fn erased_margin_preserves_the_cursor_without_adding_text_before_the_next_write() {
    for before in erased_margin_inputs() {
        let mut session = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        session.play_then_resize(&before, 8, Playback::Whole);
        RestoreExpectation {
            reported: (2, 1), cursor: (2, 1), lines: &["AB", ""], stopped: "AB",
        }.restore_and_write(&mut session, "");
    }
}
