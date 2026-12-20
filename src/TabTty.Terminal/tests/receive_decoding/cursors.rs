use super::*;

const ALTERNATE_SCREEN: u32 = 4;

impl Session {
    pub(super) fn echo(&mut self, bytes: &[u8]) {
        let flags = self.terminal_flag();
        let mut estimate = 0;
        unsafe {
            assert_eq!(tc_preflight(self.display.0, 0, 2, bytes.as_ptr(),
                bytes.len() as u32, flags, &mut estimate), 0);
            assert_eq!(tc_set_limit(self.display.0, estimate), 0);
            self.collect(self.display.feed(2, bytes, flags));
            assert_eq!(tc_set_limit(self.display.0, u64::MAX), 0);
        }
    }

    pub(super) fn line(&self, index: usize) -> (String, Vec<CellView>) {
        unsafe {
            let view = self.display.snapshot();
            assert!(index < view.row_count as usize, "row {index} of {}", view.row_count);
            let row = *view.rows.add(index);
            let text = slice::from_raw_parts(row.text, row.text_length as usize);
            let cells = slice::from_raw_parts(row.cells, row.cell_count as usize);
            (String::from_utf16(text).unwrap(), cells.to_vec())
        }
    }

    fn check_screen(&self, history: i32, alternate: bool) {
        let view = self.display.snapshot();
        assert_eq!((view.screen_start, view.flags & ALTERNATE_SCREEN != 0), (history, alternate));
    }

    #[track_caller]
    fn check_normal_cursor(&self, history: i32, row: i32, column: i32, lines: &[&str]) {
        unsafe {
            let view = self.display.snapshot();
            assert_eq!(view.flags & ALTERNATE_SCREEN, 0);
            assert_eq!(view.screen_start, history);
            assert_eq!((view.cursor_row - view.screen_start + 1, view.cursor_column + 1), (row, column));
            assert_eq!(view.row_count as usize, lines.len());
            for (i, &expected) in lines.iter().enumerate() {
                let line = *view.rows.add(i);
                let text = slice::from_raw_parts(line.text, line.text_length as usize);
                assert_eq!(String::from_utf16(text).unwrap(), expected, "row {i}");
            }
        }
    }

    fn receive_script(&mut self, script: &[u8], bytewise: bool) {
        for chunk in script.chunks(if bytewise { 1 } else { script.len() }) {
            self.receive(0, chunk);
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
    fn receive_across_width_round_trip(&mut self, before: &[u8], after: &[u8], width: i32, bytewise: bool) {
        self.receive_script(before, bytewise);
        self.width_round_trip(width);
        self.receive_script(after, bytewise);
        assert!(self.output.terminal.is_empty(), "unexpected Terminal output after resize");
    }

    pub(super) fn resize(&mut self, columns: i32, rows: i32) {
        unsafe {
            let handle = self.display.0;
            let mut required = 0;
            assert_eq!(tc_resize_required(handle, columns, rows, &mut required), 0);
            assert_eq!(tc_set_limit(handle, required), 0);
            let effects = self.display.prepare_resize(columns, rows).apply(0);
            self.collect(effects);
            assert_eq!(tc_set_limit(handle, u64::MAX), 0);
        }
    }
}

// The character set and cursor examples use one line and never request a reply.
#[derive(Clone, Copy, Debug)]
pub(super) enum Operation<'a> {
    Data(&'a [u8]),
    Stderr(&'a [u8]),
    Echo(&'a [u8]),
    Stop(&'a str),
    Resume(u32),
}
use Operation::*;

#[track_caller]
pub(super) fn check_text_steps(steps: &[(Operation, &str, &str)]) {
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
    let (text, cells) = on.line(0);
    let (other_text, other_cells) = off.line(0);
    assert_eq!(text, expected);
    assert_eq!(text, other_text);
    assert_eq!(cells.len(), other_cells.len());
    let rendition = |c: &CellView| (c.offset, c.length, c.width, c.foreground, c.background, c.flags);
    for (left, right) in cells.iter().zip(&other_cells) {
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
                let mut effects = MaybeUninit::uninit();
                assert_eq!(tc_feed(handle, 2, bytes, length, s.terminal_flag(), effects.as_mut_ptr()), 2);
                let refused = effects.assume_init_ref();
                assert_eq!((refused.text_length, refused.terminal_length, refused.reply_length), (0, 0, 0));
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

const SAVES: &[(&[u8], &str)] = &[
    (b"\x1b7", r#"!![[ESC:"7"]]!!"#),
    (b"\x1b[s", r#"!![[CSI:"s"]]!!"#),
    (b"\x1b[?1048h", "!![[SM:?1048]]!!"),
];
const RESTORES: &[(&[u8], &str)] = &[
    (b"\x1b8", r#"!![[ESC:"8"]]!!"#),
    (b"\x1b[u", r#"!![[CSI:"u"]]!!"#),
    (b"\x1b[?1048l", "!![[RM:?1048]]!!"),
];

#[test]
fn all_cursor_pairs_share_one_save_and_preserve_the_received_spelling_across_splits() {
    for &(save, save_marker) in SAVES {
        for &(restore, restore_marker) in RESTORES {
            check_text_steps(&[
                (Data(b"\x1b(0"), GRAPHICS, ""),
                (Data(save), save_marker, ""),
                (Data(b"\x1b(B"), ASCII, ""),
                (Data(restore), restore_marker, ""),
                (Data(b"q"), "─", "─"),
                (Stop("─"), "", "─"),
            ]);
            check_splits(0, false, &[
                (b"\x1b(0", GRAPHICS), (save, save_marker),
                (b"\x1b(B", ASCII), (restore, restore_marker), (b"q", "─"),
            ], "─", "q");
        }
    }
}

#[test]
fn repeated_restore_recovers_origin_rendition_both_designations_and_active_selection() {
    for &(save, _) in SAVES {
        for &(restore, _) in RESTORES {
            let mut s = Session::new(0, false);
            s.receive(0, b"\x1b[2;5r\x1b[?6h\x1b[2;3H\x1b[1;31;44m\x1b(B\x1b)0\x0e");
            s.receive(0, save);
            for _ in 0..2 {
                s.receive(0, b"\x1b(0\x1b)B\x0f\x1b[?6l\x1b[H\x1b[0m");
                s.receive(0, restore);
                s.receive(0, b"\x1b[6nq\x0fq\x0eq");
                let (text, cells) = s.line(2);
                assert_eq!(text, "  ─q─");
                for cell in &cells[2..5] {
                    assert_eq!((cell.foreground, cell.background, cell.flags), (0x01cd0000, 0x010000ee, 1));
                }
            }
            let out = s.cutoff();
            assert_eq!(out.replies, b"\x06\x1b[2;3R\x06\x1b[2;3R");
            assert!(out.text.ends_with("!![[DSR:6]]!!─!![[SI]]!!q!![[SO]]!!─".as_bytes()));
        }
    }
}

#[test]
fn full_cursor_includes_pending_wrap_and_both_autowrap_settings() {
    for &(save, _) in SAVES {
        for &(restore, _) in RESTORES {
            let mut s = Session::new(0, false);
            s.receive(0, b"\x1b[1;80HA");
            s.receive(0, save);
            s.receive(0, b"\x1b[?7l\x1b[H");
            s.receive(0, restore);
            s.receive(0, b"B");
            assert_eq!(s.row(), format!("{}A", " ".repeat(79)));
            assert_eq!(s.line(1).0, "B");

            let mut s = Session::new(0, false);
            s.receive(0, b"\x1b[?7l\x1b[1;80H");
            s.receive(0, save);
            s.receive(0, b"\x1b[?7h\x1b[H");
            s.receive(0, restore);
            s.receive(0, b"AB");
            assert_eq!(s.row(), format!("{}B", " ".repeat(79)));
        }
    }
}

#[test]
fn a_fresh_screen_restores_home_with_default_style_sets_origin_and_wrap() {
    for enter in [&b""[..], b"\x1b[?47h"] {
        for &(restore, _) in RESTORES {
            let mut s = Session::new(0, false);
            s.receive(0, enter);
            s.receive(0, b"\x1b[2;5r\x1b[?6h\x1b[?7l\x1b[1;31m\x1b(0\x1b)0\x0e\x1b[3;4H");
            s.receive(0, restore);
            s.receive(0, b"q\x1b)0q\x0eq");
            let (text, cells) = s.line(0);
            assert_eq!(text, "qq─");
            let c = cells[0];
            assert_eq!((c.foreground, c.background, c.flags), (0, 0, 0));
            s.receive(0, restore);
            s.receive(0, b"\x0eq\x1b[1;80HAB");
            assert!(s.row().starts_with("qq─"));
            assert_eq!(s.line(1).0, "B");
        }
    }
}

#[test]
fn reflow_remaps_the_normal_save_even_while_the_alternate_screen_is_active() {
    for parked in [false, true] {
        let mut s = Session::new(0, false);
        s.receive(0, b"ABCDEFGHIJ\x1b(0\x1b[1;31m\x1b[s\x1b(B\x1b[0m\x1b[H");
        if parked { s.receive(0, b"\x1b[?47hX\x1b7"); }
        s.resize(4, 5);
        s.receive(0, if parked { b"\x1b[?1049lq" } else { b"\x1b8q" });
        assert_eq!(s.row(), "ABCD");
        assert_eq!(s.line(1).0, "EFGH");
        let (text, cells) = s.line(2);
        assert_eq!(text, "IJ─");
        assert_eq!((cells[2].foreground, cells[2].flags), (0x01cd0000, 1));
        let expected = if parked { "ABCDEFGHIJ\r\nX\r\n─" } else { "ABCDEFGHIJ─" };
        assert_eq!(s.cutoff().terminal, utf16le(expected));
    }
}

#[test]
fn restoring_a_saved_cursor_after_an_early_wide_wrap_uses_the_normal_screens_width() {
    for parked in [false, true] {
        let mut s = Session::new(0, false);
        s.resize(4, 5);
        s.receive(0, "abc界\x1b(0\x1b7\x1b(B\x1b[H".as_bytes());
        if parked { s.receive(0, b"\x1b[?47h\x1b[3;1H\x1b[s"); }
        s.resize(7, 5);
        if parked { s.receive(0, b"\x1b[?47l"); }
        s.receive(0, b"\x1b[uq");
        assert_eq!(s.row(), "abc界─");
        s.cutoff();
    }
}

#[test]
fn last_save_is_shared_by_inputs_but_restore_changes_only_the_requesting_input() {
    for (data, stderr) in [(0, 1), (1, 0)] {
        let mut s = Session::new(0, false);
        s.receive(data, b"\x1b(0\x1b7");
        s.receive(stderr, b"\x1b[s\x1b(0");
        s.receive(data, b"\x1b[?1048lq");
        s.receive(stderr, b"q");
        assert_eq!(s.row(), "q─");
        s.cutoff().check_recording(b"\x1b(0\x1b7\x1b[s\x1b(0\x1b[?1048lqq",
            r#"!![[ESC:"(0"]]!!!![[ESC:"7"]]!!!![[CSI:"s"]]!!!![[ESC:"(0"]]!!!![[RM:?1048]]!!q─"#, "q─");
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
    for bytewise in [false, true] {
        let mut s = Session::new(0, false);
        normal.play(&mut s, bytewise);
        assert_eq!(s.row(), "A─");
        alternate.play(&mut s, bytewise);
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
    for split in (0..=script.input.len()).map(Some).chain([None]) {
        let mut s = Session::new(0, false);
        script.play_split(&mut s, split);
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
    s.receive(0, b"\x1b(0\x1b7\x1b(BA\x1b[?47hX\x1b7Y\x1b(0\x1b[?47lq");
    assert_eq!(s.row(), "A─");
    s.receive(0, b"\x1b[?1047hq");
    assert_eq!(s.row(), "XY─");
    s.receive(0, b"\x1b(B\x1b[?1047lq");
    assert_eq!(s.row(), "A─q");
    s.receive(0, b"\x1b[?47h\x1b(0\x1b[uq");
    assert_eq!(s.row(), " q");
    s.receive(0, b"\x1b[?47l\x1b8q");
    assert_eq!(s.row(), "──q");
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
    check_text_steps(&[
        (Data(b"\x1b(0"), GRAPHICS, ""),
        (Data(b"\x1b[s"), r#"!![[CSI:"s"]]!!"#, ""),
        (Data(b"\x1b[!p"), r#"!![[CSI:"!p"]]!!"#, ""),
        (Data(b"\x1b8"), r#"!![[ESC:"8"]]!!"#, ""),
        (Data(b"q"), "q", "q"),
        (Stop("q"), "", "q"),
    ]);
    check_splits(0, false, &[
        (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"\x1b[s", r#"!![[CSI:"s"]]!!"#),
        (b"\x1b[!p", r#"!![[CSI:"!p"]]!!"#), (b"\x1b8", r#"!![[ESC:"8"]]!!"#), (b"q", "q"),
    ], "q", "q");
    let mut s = Session::new(0, false);
    s.receive(0, b"H\r\n1\r\n2\r\n3\r\n4\r\nN\x1b(0\x1b7\x1b[?47hX\x1b[s");
    s.receive(1, b"\x1b(0");
    s.receive(0, b"\x1b[!pq");
    s.receive(1, b"q");
    assert_eq!(s.row(), "Xq─");
    s.receive(0, b"\x1b8q");
    assert_eq!(s.row(), "qq─");
    s.receive(0, b"\x1b[?47l\x1b8q");
    assert_eq!(s.row(), "H");
    assert_eq!(s.line(5).0, "N─");
    let terminal = "H\r\n1\r\n2\r\n3\r\n4\r\nN\r\nqq─\r\n─";
    assert_eq!(s.cutoff().terminal, utf16le(terminal));
}

#[cfg(windows)]
#[test]
fn ris_clears_both_screens_history_and_all_sets_and_saves_but_keeps_the_cp932_profile() {
    let mut s = Session::new(932, true);
    s.receive(0, b"H\r\n1\r\n2\r\n3\r\n4\r\nN\x1b(0\x1b7\x1b[?47hXYZ\x1b[s");
    s.receive(1, b"\x1b(0");
    s.receive(0, b"\x1b");
    s.receive(0, b"cq");
    s.receive(1, b"q");
    assert_eq!(s.row(), "qq");
    s.receive(0, b"\x1b(0\x1b[uq\x82\xa0\x0e!\x0f");
    assert_eq!(s.row(), "qあ｡");
    s.receive(0, b"\x1b[?47h\x1b(0\x1b8q");
    assert_eq!(s.row(), "q");
    s.receive(0, b"\x1b[?47l");
    assert_eq!(s.row(), "qあ｡");
    let terminal = "H\r\n1\r\n2\r\n3\r\n4\r\nN\r\nXYZ\r\nqあ｡\r\nq";
    assert_eq!(s.cutoff().terminal, utf16le(terminal));
}

const REPORTS: &[u8] = b"\x1b[6n\x1b[?6n";
const FIRST_ROW: &[u8] = b"\x06\x1b[1;1R\x07\x1b[?1;1R";

fn screen_script(columns: i32, formats: u32, bytewise: bool, script: &[u8]) -> (Session, Output) {
    let mut s = Session::with_size(columns, 5, 0, false, formats);
    s.receive_script(script, bytewise);
    let out = if formats == 0 { std::mem::take(&mut s.output) } else { s.cutoff() };
    assert_eq!(out.raw, if formats & RAW != 0 { script } else { &[] });
    assert_eq!(out.text.is_empty(), formats & TEXT == 0);
    assert_eq!(out.terminal.is_empty(), formats & TERMINAL == 0);
    (s, out)
}

fn check_restored_mode(
    initial: &[u8], set: &[u8], unset: &[u8], write: &[u8],
    check: impl Fn(&Session, &Output),
) {
    for mode in [47, 1047] {
        let enter = format!("\x1b[?{mode}h");
        let leave = format!("\x1b[?{mode}l");
        for &(save, _) in SAVES {
            for &(restore, _) in RESTORES {
                for control in [&b""[..], b"\x1b7\x1b8"] {
                    let input = [initial, enter.as_bytes(), set, save, unset, restore,
                        leave.as_bytes(), control, write].concat();
                    for formats in RECORDING_MASKS {
                        for bytewise in [false, true] {
                            let (s, out) = screen_script(4, formats, bytewise, &input);
                            check(&s, &out);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn switching_screens_clamps_the_cursor_to_the_restored_origin_for_both_reports_and_writes() {
    check_restored_mode(b"", b"\x1b[3;5r\x1b[?6h", b"\x1b[?6l", b"\x1b[6n\x1b[?6nX", |s, out| {
        assert_eq!(out.replies, FIRST_ROW);
        assert_eq!(s.line(2).0, "X");
    });
}

#[test]
fn switching_to_a_page_with_pending_wrap_honors_restored_autowrap_off() {
    check_restored_mode(b"ABCD", b"\x1b[?7l", b"\x1b[?7h", b"XY", |s, out| {
        assert!(out.replies.is_empty());
        assert_eq!(s.row(), "ABCY");
    });
}

#[test]
fn screen_entry_and_return_clamp_both_ends_of_the_origin_region_before_any_restore() {
    let cases: &[(&[u8], usize, &[u8])] = &[
        (b"\x1b[3;5r\x1b[?6h\x1b[?47h", 3, FIRST_ROW),
        (b"\x1b[3;5r\x1b[?6h\x1b[?1047h", 3, FIRST_ROW),
        (b"\x1b[3;5r\x1b[?6h\x1b[?1049h", 3, FIRST_ROW),
        (b"\x1b[?47h\x1b[3;5r\x1b[?6h\x1b[?47l", 3, FIRST_ROW),
        (b"\x1b[?47h\x1b[3;5r\x1b[?6h\x1b[?1047l", 3, FIRST_ROW),
        (b"\x1b[3;5r\x1b[?6h\x1b[?1049h\x1b[?1049l", 3, FIRST_ROW),
        (b"\x1b[?47h\x1b[5;1H\x1b[?47l\x1b[2;3r\x1b[?6h\x1b[?47h", 3,
            b"\x06\x1b[2;1R\x07\x1b[?2;1R"),
        (b"\x1b[2;5r\x1b[?6h\x1b[?1049h", 2, FIRST_ROW),
        (b"\x1b[3;5r\x1b[?1049h", 1, FIRST_ROW),
        (b"\x1b[3;5r\x1b[?6h", 3, FIRST_ROW),
        (b"\x1b[1;5r\x1b[?6h\x1b[?1049h", 1, FIRST_ROW),
    ];
    for &(setup, physical_row, reports) in cases {
        let (before, _) = screen_script(10, 0, false, &[setup, b"Y"].concat());
        assert_eq!(before.line(physical_row - 1).0, "Y");
        for (&(save, _), &(restore, _)) in SAVES.iter().zip(RESTORES) {
            let input = [setup, REPORTS, save, restore, REPORTS, b"X"].concat();
            for formats in [0, ALL_FORMATS] {
                for bytewise in [false, true] {
                    let (s, out) = screen_script(10, formats, bytewise, &input);
                    assert_eq!(out.replies, reports.repeat(2));
                    assert_eq!(s.line(physical_row - 1).0, "X");
                }
            }
        }
    }
}

fn check_returned_cell(marks: usize, split: bool) {
    let leave = b"\x1b[?1049l";
    let mark = "\u{feff}".as_bytes();
    let combined = [&leave[..], mark].concat();
    for (columns, rows, tail) in [(4, 3, "\r\nB\r\nC"), (8, 2, "BCDEFGHI")] {
        let input = format!("A{}\x1b[s{tail}", "\u{feff}".repeat(marks));
        for formats in RECORDING_MASKS {
            let mut s = Session::with_size(columns, rows, 0, false, formats);
            s.receive(0, input.as_bytes());
            s.resize(4, 2);
            s.check_screen(1, false);
            s.receive(0, b"\x1b[?47hALT\x1b7");
            s.resize(columns, rows);
            s.check_screen(0, true);
            if split { s.receive(0, leave); }
            let payload = if split { mark } else { &combined };
            if marks == 255 {
                s.receive(0, payload);
            } else {
                s.expect_rejection(payload, 0, 3);
                if !split {
                    s.check_screen(0, true);
                    assert_eq!(s.row(), "ALT");
                    s.receive(0, b"\x1b[6n");
                    s.receive(0, b"\x1b[H\x1b[u\x1b[6n");
                    assert_eq!(s.output.replies, b"\x06\x1b[1;4R\x06\x1b[1;4R");
                    s.output.replies.clear();
                    s.receive(0, leave);
                }
            }
            s.check_screen(0, false);
            s.receive(0, b"\x1b[6n");
            s.receive(0, b"\x1b[H\x1b8\x1b[6n");
            assert_eq!(s.output.replies, b"\x06\x1b[1;2R\x06\x1b[1;2R");
            if formats != 0 { s.cutoff(); }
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
            s.receive(0, b"\x1b[2;5r\x1b[?6h\x1b[?47h");
            if alternate { s.receive(0, b"\x1b[?47l"); }
            s.resize(columns, rows);
            s.receive(0, b"\x1b[3;5r\x1b[?6h");
            s.receive(0, if alternate { b"\x1b[?47h" } else { b"\x1b[?47l" });
            s.receive(0, b"\x1b[6n\x1b[?6nX");
            assert_eq!(s.output.replies, FIRST_ROW, "{columns}x{rows}, alternate={alternate}");
            assert_eq!(s.line(2).0, "X");
        }
    }
}

fn parked_wrap_with_format_marks(after_wrap: usize) -> Session {
    let mut s = Session::with_size(4, 2, 0, false, ALL_FORMATS);
    let first = after_wrap.min(128);
    let input = format!("ABCD{}E\r{}\x1b[s", "\u{feff}".repeat(128), "\u{feff}".repeat(first));
    s.receive(0, input.as_bytes());
    // Keep the initial batch within the limit while the two positions are still distinct.
    s.receive(0, "\u{feff}".repeat(after_wrap - first).as_bytes());
    s.receive(0, b"\x1b[?47h");
    s.resize(8, 2);
    s
}

#[test]
fn returning_from_a_wider_page_counts_marks_from_both_sides_of_a_soft_wrap() {
    for leave in [&b"\x1b[?47l"[..], b"\x1b[?1049l"] {
        let mark = "\u{feff}".as_bytes();
        let combined = [leave, mark].concat();
        let mut s = parked_wrap_with_format_marks(127);
        s.receive(0, &combined);
        s.check_screen(0, false);
        s.expect_rejection(mark, 0, 3);

        let mut s = parked_wrap_with_format_marks(128);
        s.expect_rejection(&combined, 0, 3);
        s.check_screen(0, true);
        s.receive(0, b"\x1b[6n");
        s.receive(0, leave);
        s.expect_rejection(mark, 0, 3);
        s.receive(0, b"\x1b[6n");
        assert_eq!(s.output.replies, b"\x06\x1b[1;1R\x06\x1b[1;5R");
    }
}

#[test]
fn a_screen_switch_alone_is_refused_when_reflow_would_merge_too_many_marks() {
    let mut s = parked_wrap_with_format_marks(129);
    s.expect_rejection(b"\x1b[?1049l", 0, 3);
    s.check_screen(0, true);
    s.receive(0, b"\x1b[6n");
    assert_eq!(s.output.replies, b"\x06\x1b[1;1R");
}

#[test]
fn returning_to_a_clipped_alternate_page_ignores_marks_outside_the_new_view() {
    let mark = "\u{feff}";
    for position in ["\x1b[1;7H", "\x1b[3;1H"] {
        for split in [true, false] {
            let mut s = Session::with_size(8, 3, 0, false, ALL_FORMATS);
            s.receive(0, format!("\x1b[?47h{position}{}\x1b[?47l", mark.repeat(256)).as_bytes());
            s.resize(4, 2);
            if split {
                s.receive(0, b"\x1b[?47h");
                s.receive(0, mark.as_bytes());
            } else {
                s.receive(0, format!("\x1b[?47h{mark}").as_bytes());
            }
            s.check_screen(0, true);
        }
    }
}

#[test]
fn capacity_is_charged_only_to_the_screen_and_rows_that_can_receive_the_mark() {
    let mark = "\u{feff}";
    let mut s = Session::with_size(4, 2, 0, false, ALL_FORMATS);
    s.receive(0, format!("A{}\x1b[?47h", mark.repeat(256)).as_bytes());
    s.receive(0, mark.as_bytes());
    s.receive(0, b"\x1b[?47l\r\nB\r\nC\x1b[?47h");
    s.resize(8, 2);
    s.receive(0, format!("{mark}\x1b[?47l{mark}").as_bytes());
    s.check_screen(1, false);
}

fn check_resize_pairs(rows: i32, run: impl Fn(&mut Session, (&[u8], &str), (&[u8], &str), bool)) {
    for &save in SAVES {
        for &restore in RESTORES {
            for formats in RECORDING_MASKS {
                for bytewise in [false, true] {
                    let mut s = Session::with_size(4, rows, 0, false, formats);
                    run(&mut s, save, restore, bytewise);
                    if s.part != 0 { s.cutoff(); }
                }
            }
        }
    }
}

const RETURN_MODES: [&[u8]; 2] = [b"\x1b[?47l", b"\x1b[?1047l"];

#[test]
fn saving_after_origin_clamps_the_cursor_captures_the_visible_row() {
    for (rows, columns, start, first, second) in [
        (4, 4, &b"A\r\nB\r\nC\r\nD\x1b[H\x1b[?47h"[..], "A", "B"),
        (3, 2, b"ABCD\r\nC\r\nD\x1b[H\x1b[?47h", "AB", "CD"),
    ] {
        for leave in RETURN_MODES {
            for explicit_home in [true, false] {
                check_resize_pairs(rows, |s, (save, _), (restore, _), bytewise| {
                    s.receive_script(start, bytewise);
                    s.resize(columns, 3);
                    s.receive_script(&[&b"\x1b[2;3r\x1b[?6h"[..], leave].concat(), bytewise);
                    if explicit_home { s.receive_script(b"\x1b[1;1H", bytewise); }
                    s.check_normal_cursor(1, 2, 1, &[first, second, "C", "D"]);
                    s.receive_script(&[save, b"\x1b[1;3r", restore, b"\x1b[6n"].concat(), bytewise);
                    assert_eq!(s.output.replies, b"\x06\x1b[2;1R");
                    s.check_normal_cursor(1, 2, 1, &[first, second, "C", "D"]);
                    s.receive(0, b"X");
                    s.check_normal_cursor(1, 2, 2, &[first, second, "X", "D"]);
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
                check_resize_pairs(3, |s, (save, _), (restore, _), bytewise| {
                    let setup = [&b"ABCD\x1b[?47h\x1b[?7l"[..], save, b"\x1b[?7h", restore].concat();
                    s.receive_script(&setup, bytewise);
                    if parked { s.resize(4, height); }
                    s.receive_script(leave, bytewise);
                    if !parked { s.resize(4, height); }
                    s.check_normal_cursor(0, 1, 4, &["ABCD"]);
                    s.receive_script(&[save, b"\x1b[H"].concat(), bytewise);
                    s.resize(7, height);
                    s.receive_script(restore, bytewise);
                    s.check_normal_cursor(0, 1, 4, &["ABCD"]);
                    s.receive(0, b"X");
                    s.check_normal_cursor(0, 1, 5, &["ABCX"]);
                });
            }
        }
    }
}

#[test]
fn a_width_round_trip_keeps_a_pending_wrap_distinct_from_the_next_row_start() {
    for intermediate in [2, 4, 8] {
        for pending in [false, true] {
            check_resize_pairs(3, |s, (save, _), (restore, _), bytewise| {
                let input = if pending {
                    [&b"ABCD"[..], save, b"E"].concat()
                } else {
                    [&b"ABCDE\r"[..], save].concat()
                };
                s.receive_script(&input, bytewise);
                s.resize(intermediate, 3);
                s.resize(4, 3);
                s.receive_script(restore, bytewise);
                let (row, column) = if pending { (1, 4) } else { (2, 1) };
                s.check_normal_cursor(0, row, column, &["ABCD", "E"]);
                s.receive_script(b"\rX", bytewise);
                let expected = if pending { ["XBCD", "E"] } else { ["ABCD", "X"] };
                s.check_normal_cursor(0, row, 2, &expected);
            });
        }
    }
}

#[track_caller]
fn check_wrap_round_trip(
    s: &mut Session, before: &[u8], after: &[u8], bytewise: bool,
    (row, column): (i32, i32), written_column: i32, lines: [&str; 2], text: &str,
) {
    let run = |session: &mut Session, width| {
        session.receive_across_width_round_trip(before, after, width, bytewise);
        assert_eq!(session.output.replies, format!("\x06\x1b[{row};{column}R").as_bytes());
        session.check_normal_cursor(0, row, written_column, &lines);
        if session.part == 0 { std::mem::take(&mut session.output) } else { session.cutoff() }
    };
    let mut control = Session::with_size(4, 3, 0, false, s.formats);
    let unchanged = run(&mut control, 4);
    let reflowed = run(s, 8);
    assert_eq!(reflowed.raw, unchanged.raw);
    assert_eq!(reflowed.text, unchanged.text);
    assert_eq!(reflowed.terminal, unchanged.terminal);
    assert_eq!(reflowed.raw, if s.formats & RAW != 0 { [before, after].concat() } else { vec![] });
    assert_eq!(reflowed.text, if s.formats & TEXT != 0 { text.as_bytes() } else { &[] });
    assert_eq!(reflowed.terminal, if s.formats & TERMINAL != 0 { utf16le(&lines.concat()) } else { vec![] });
}

#[test]
fn a_saved_empty_margin_before_a_wide_character_stays_on_the_preceding_row() {
    for glyph in ["界", "あ", "🙂"] {
        for (address, position, lines) in [
            (b"\x1b[1;4H", (1, 4), ["ABCX", glyph]),
            (b"\x1b[2;1H", (2, 1), ["ABC", "X"]),
        ] {
            check_resize_pairs(3, |s, (save, save_text), (restore, restore_text), bytewise| {
                let before = [&b"ABC"[..], glyph.as_bytes(), address, save].concat();
                let after = [restore, b"\x1b[6nX"].concat();
                let (row, column) = position;
                let text = format!("ABC{glyph}!![[CUP:{row};{column}]]!!{save_text}{restore_text}!![[DSR:6]]!!X");
                check_wrap_round_trip(s, &before, &after, bytewise, position, (column + 1).min(4), lines, &text);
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
            check_resize_pairs(3, |s, (save, save_text), (restore, restore_text), bytewise| {
                let input = format!("{prefix}{glyph}\r\x1b[CX\x1b[D\x1b[K\x1b[{row};{column}H");
                let before = [input.as_bytes(), save, b"\x1b[H"].concat();
                let after = [restore, b"\x1b[6n\rX"].concat();
                let text = format!("{prefix}{glyph}\r!![[CUF]]!!X!![[CUB]]!!!![[EL]]!!!![[CUP:{row};{column}]]!!{save_text}!![[CUP]]!!{restore_text}!![[DSR:6]]!!\rX");
                check_wrap_round_trip(s, &before, &after, bytewise, (row, column), 2, lines, &text);
            });
        }
    }
}

#[test]
fn an_empty_continuation_after_a_full_row_survives_multiple_reflows() {
    for widths in [&[6, 8][..], &[8, 3, 7], &[5, 3]] {
        let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        s.receive(0, "ABCD界\r\x1b[CX\x1b[D\x1b[K\x1b[2;3H\x1b[s\x1b[H".as_bytes());
        for &width in widths { s.resize_without_output(width, 3); }
        s.resize_without_output(4, 3);
        s.receive(0, b"\x1b[u\x1b[6n\rX");
        assert!(s.output.terminal.is_empty());
        assert_eq!(s.output.replies, b"\x06\x1b[2;3R");
        s.check_normal_cursor(0, 2, 2, &["ABCD", "X"]);
        assert_eq!(s.cutoff().terminal, utf16le("ABCDX"));
    }
}

#[test]
fn a_saved_column_on_an_erased_continuation_survives_a_width_round_trip() {
    for (column, move_right, marker, edit, line) in [
        (1, &b""[..], "", &b"\rX"[..], "X"),
        (2, b"\x1b[C", "!![[CUF]]!!", b"X", " X"),
        (3, b"\x1b[2C", "!![[CUF:2]]!!", b"X", "  X"),
        (4, b"\x1b[3C", "!![[CUF:3]]!!", b"X", "   X"),
    ] {
        check_resize_pairs(3, |s, (save, save_text), (restore, restore_text), bytewise| {
            let before = [&b"ABCDE\r\x1b[K"[..], move_right, save, b"\x1b[H"].concat();
            let after = [restore, b"\x1b[6n", edit].concat();
            let edit_text = if column == 1 { "\rX" } else { "X" };
            let text = format!("ABCDE\r!![[EL]]!!{marker}{save_text}!![[CUP]]!!{restore_text}!![[DSR:6]]!!{edit_text}");
            check_wrap_round_trip(s, &before, &after, bytewise, (2, column), (column + 1).min(4), ["ABCD", line], &text);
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
    s.receive_checked(0, b"\x1b[u\x1b[6nX", r#"!![[CSI:"u"]]!!!![[DSR:6]]!!X"#, "");
    assert_eq!(s.output.replies, b"\x06\x1b[1;4R");
    s.check_normal_cursor(0, 1, 4, &["ABCX", "界"]);
    s.cutoff().check_recording(b"", "", "ABCX界");
}

#[test]
fn an_erased_wide_wrap_keeps_an_empty_row_before_the_next_hard_line() {
    for width in [4, 8, 3, 2] {
        let mut s = Session::with_size(4, 4, 0, false, ALL_FORMATS);
        s.receive_checked(0, "ABC界\r\x1b[K\x1b[s\r\nZ".as_bytes(),
            "ABC界\r!![[EL]]!!!![[CSI:\"s\"]]!!\r\nZ", "ABC\r\n");
        s.resize_without_output(width, 4);
        s.resize_without_output(4, 4);
        s.receive_checked(0, b"\x1b[u\x1b[6nX", r#"!![[CSI:"u"]]!!!![[DSR:6]]!!X"#, "");
        assert_eq!(s.output.replies, b"\x06\x1b[2;1R");
        s.check_normal_cursor(0, 2, 2, &["ABC", "X", "Z"]);
        s.cutoff().check_recording(b"", "", "X\r\nZ");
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
        s.receive_across_width_round_trip(b"\x1b[?47l\x1b[u\x1b[s\x1b[H", b"\x1b[u\x1b[6nXY", 8, false);
        assert_eq!(s.output.replies, b"\x06\x1b[1;4R");
        s.check_normal_cursor(0, 1, 4, &[&format!("{prefix}Y"), "界"]);
        // Entering the alternate screen already captured the wide glyph.
        assert_eq!(s.cutoff().terminal, utf16le("Y"));
    }
}

#[test]
fn a_saved_middle_row_survives_erasing_the_rest_of_the_display() {
    let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
    let before = b"ABCDEFGHI\x1b[2;1H\x1b[J\x1b[s\x1b[H";
    let after = b"\x1b[u\x1b[6n\rX";
    s.receive_across_width_round_trip(before, after, 8, false);
    assert_eq!(s.output.replies, b"\x06\x1b[2;1R");
    s.check_normal_cursor(0, 2, 2, &["ABCD", "X   ", ""]);
    s.cutoff().check_recording(&[&before[..], &after[..]].concat(),
        "ABCDEFGHI!![[CUP:2;1]]!!!![[ED]]!!!![[CSI:\"s\"]]!!!![[CUP]]!!!![[CSI:\"u\"]]!!!![[DSR:6]]!!\rX", "ABCDX");
}

#[test]
fn a_saved_styled_blank_after_a_wide_wrap_keeps_its_column() {
    for color in [31, 41] {
        let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        let before = format!("ABC界\r\x1b[{color}m\x1b[K\x1b[C\x1b[s\x1b[H");
        let after = b"\x1b[u\x1b[6nX";
        s.receive_across_width_round_trip(before.as_bytes(), after, 8, false);
        assert_eq!(s.output.replies, b"\x06\x1b[2;2R");
        s.check_normal_cursor(0, 2, 3, &["ABC", " X"]);
        s.cutoff().check_recording(&[before.as_bytes(), after].concat(),
            &format!("ABC界\r!![[SGR:{color}]]!!!![[EL]]!!!![[CUF]]!!!![[CSI:\"s\"]]!!!![[CUP]]!!!![[CSI:\"u\"]]!!!![[DSR:6]]!!X"), "ABC X");
    }
}

#[test]
fn the_last_erased_row_survives_a_series_of_width_changes() {
    for (input, prefix) in [("AAAAAAA", "AAA"), ("AA界CC", "AA")] {
        for color in ["", "\x1b[41m"] {
            let mut s = Session::with_size(3, 6, 0, false, ALL_FORMATS);
            s.receive(0, format!("{input}\x1b[2;1H{color}\x1b[J\x1b[3;2H\x1b[s\x1b[H").as_bytes());
            for width in [8, 2, 7, 3] { s.resize_without_output(width, 6); }
            s.receive(0, b"\x1b[u\x1b[6nX");
            assert!(s.output.terminal.is_empty());
            assert_eq!(s.output.replies, b"\x06\x1b[3;2R");
            s.check_normal_cursor(0, 3, 3, &[prefix, "   ", " X"]);
            assert_eq!(s.cutoff().terminal, utf16le(&format!("{prefix}    X")));
        }
    }
}

#[test]
fn a_narrow_replacement_after_a_wide_wrap_preserves_the_saved_row_and_next_line() {
    for (erase, marker) in [("", ""), ("\x1b[K", "!![[EL]]!!")] {
        for (position, move_text, tail, tail_text, column, lines, published, stopped) in [
            ("", "", "\r\nQ", "\r\nQ", 2, &["ABC", "ZX", "Q"][..], "ABCZ\r\n", "X\r\nQ"),
            ("\x1b[2;4H", "!![[CUP:2;4]]!!", "\x1b[H", "!![[CUP]]!!", 4, &["ABC", "Z  X"][..], "", "ABCZ  X"),
        ] {
            let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
            let before = format!("ABC界\r{erase}Z{position}\x1b[s{tail}");
            s.receive_checked(0, before.as_bytes(),
                &format!("ABC界\r{marker}Z{move_text}!![[CSI:\"s\"]]!!{tail_text}"), published);
            s.width_round_trip(8);
            s.receive_checked(0, b"\x1b[u\x1b[6nX", r#"!![[CSI:"u"]]!!!![[DSR:6]]!!X"#, "");
            assert_eq!(s.output.replies, format!("\x06\x1b[2;{column}R").as_bytes());
            s.check_normal_cursor(0, 2, (column + 1).min(4), lines);
            s.cutoff().check_recording(b"", "", stopped);
        }
    }
}

#[test]
fn replacing_the_second_cell_of_a_wrapped_glyph_preserves_the_gap_and_pending_wrap() {
    for (replacement, tail, edit, column, lines, published, stopped) in [
        ("Z", "\x1b[H", "\rX", 3, &["ABC", "XZ"][..], "", "ABCXZ"),
        ("ZYX", "\r\nQ", "W", 4, &["ABC", " ZYX", "W"][..], "ABC ZYX\r\n", "W"),
    ] {
        let mut s = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        let before = format!("ABC界\r\x1b[C{replacement}\x1b[s{tail}");
        let after = format!("\x1b[u\x1b[6n{edit}");
        let movement = if tail == "\x1b[H" { "!![[CUP]]!!" } else { tail };
        s.receive_checked(0, before.as_bytes(),
            &format!("ABC界\r!![[CUF]]!!{replacement}!![[CSI:\"s\"]]!!{movement}"), published);
        s.width_round_trip(8);
        s.receive_checked(0, after.as_bytes(), &format!(r#"!![[CSI:"u"]]!!!![[DSR:6]]!!{edit}"#), "");
        assert_eq!(s.output.replies, format!("\x06\x1b[2;{column}R").as_bytes());
        s.check_normal_cursor(0, lines.len() as i32, 2, lines);
        s.cutoff().check_recording(b"", "", stopped);
    }
}

#[test]
fn saved_empty_continuation_restores_the_partially_erased_prefix() {
    for erase in ["\r\x1b[K\x1b[1;3H\x1b[K", "\x1b[1;3H\x1b[J"] {
        for bytewise in [false, true] {
            let mut session = Session::with_size(4, 3, 0, false, ALL_FORMATS);
            let before = format!("ABCDE{erase}\x1b[2;1H\x1b[s\x1b[H");
            session.receive_across_width_round_trip(before.as_bytes(), b"\x1b[u\x1b[6n\rX", 8, bytewise);
            assert_eq!(session.output.replies, b"\x06\x1b[2;1R", "{erase:?}");
            session.check_normal_cursor(0, 2, 2, &["AB  ", "X"]);
            assert_eq!(session.cutoff().terminal, utf16le("AB  X"));
        }
    }
}

#[test]
fn erased_margin_is_visible_but_not_recorded_before_the_next_write() {
    for erase in ["\r\x1b[K\x1b[1;3H\x1b[K", "\x1b[1;3H\x1b[J"] {
        let mut session = Session::with_size(4, 3, 0, false, ALL_FORMATS);
        let before = format!("ABCDE{erase}\x1b[2;1H\x1b[s\x1b[H");
        session.receive_across_width_round_trip(before.as_bytes(), b"\x1b[u\x1b[6n", 8, false);
        session.check_normal_cursor(0, 2, 1, &["AB  ", ""]);
        assert_eq!(session.cutoff().terminal, utf16le("AB"));
    }
}
