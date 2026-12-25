use super::*;

const EDIT_WIDTHS: [usize; 3] = [40, 240, 1024];
const ECH: (&str, &str) = ("\x1b[X", "!![[ECH]]!!");
const MARGIN_ERASES: [(&str, &str); 2] = [ECH, ("\x1b[K", "!![[EL]]!!")];

fn work_grid(columns: usize, rows: usize, retained: usize) -> RecordingSession {
    let mut session = RecordingSession::with_retention(columns, rows, retained);
    session.begin_formats(1);
    session
}

impl RecordingSession {
    #[track_caller]
    fn edit(&mut self, input: &str, text: &str) {
        self.check_recordings(input.as_bytes(), text.as_bytes(), "");
    }

    #[track_caller]
    fn repeat_edit(&mut self, count: usize, input: &str, text: &str) {
        self.edit(&input.repeat(count), &text.repeat(count));
    }

    fn erase_column(&mut self, row: usize, column: usize) {
        self.edit(
            &format!("\x1b[{row};{column}H\x1b[X"),
            &format!("!![[CUP:{row};{column}]]!!!![[ECH]]!!"),
        );
    }

    #[track_caller]
    fn finish_after_edits(&mut self, paused: bool, pending: &str) {
        if paused {
            self.end_formats(4, b"", "");
        } else {
            self.end_formats(2, b"", pending);
        }
    }
}

fn write_at_margin_then_insert(width: usize, insert_column: usize) -> (String, String) {
    (
        format!("\x1b[1;{width}HV\x1b[1;{insert_column}H\x1b[@"),
        format!("!![[CUP:1;{width}]]!!V!![[CUP:1;{insert_column}]]!!!![[ICH]]!!"),
    )
}

fn trimmed_grid(width: usize, retained: usize) -> RecordingSession {
    let mut session = work_grid(width, 24, retained);
    let original = format!("{}{}\r\n", "A".repeat(width), "B".repeat(width));
    session.check_recordings(original.as_bytes(), original.as_bytes(), &original);
    let edit = format!("\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;{width}HXY\x1b[1;2H\x1b[@");
    session.edit(&edit, &format!("!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;{width}]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!"));
    session.check_recordings(
        b"\x1b[HQ\x1b[2;2H\r\n\x1b[4;1HZ",
        b"!![[CUP]]!!Q!![[CUP:2;2]]!!\r\n!![[CUP:4;1]]!!Z",
        &format!("Q{}Y\r\n", " ".repeat(width - 1)),
    );
    session.rows = 28;
    session
}

#[track_caller]
fn check_display_reads(column: usize, limit: usize, context: std::fmt::Arguments<'_>, edit: impl FnOnce()) {
    model::DISPLAY_CELL_READS.set(Some(Vec::new()));
    edit();
    let reads = model::DISPLAY_CELL_READS.take().unwrap();
    assert!(reads.len() <= limit && reads.iter().all(|&at| at + 1 == column),
        "{context}, column {column}: {} reads, first {:?}", reads.len(), reads.first());
}

#[test]
fn erasing_an_already_blank_margin_does_not_revisit_the_surviving_prefix() {
    const REPEATS: usize = 8;
    for width in EDIT_WIDTHS {
        for (edit, marker) in MARGIN_ERASES {
            let wide = width - 1;
            for (setup, text, expected) in [
                (format!("A\x1b[1;{width}HZ"), format!("A!![[CUP:1;{width}]]!!Z"), String::from("A")),
                (format!("AB界\x1b[1;{width}HZ"), format!("AB界!![[CUP:1;{width}]]!!Z"), String::from("AB界")),
                (format!("A\x1b[1;{wide}H界\x1b[1;{wide}HX"),
                    format!("A!![[CUP:1;{wide}]]!!界!![[CUP:1;{wide}]]!!X"),
                    format!("A{}X", " ".repeat(width - 3))),
            ] {
                let mut session = work_grid(width, 3, 100);
                session.edit(&setup, &text);
                session.edit(edit, marker);
                check_display_reads(width, REPEATS, format_args!("{edit:?}, {setup:?}"), || {
                    session.repeat_edit(REPEATS, edit, marker);
                });
                session.end_formats(2, b"", &expected);
            }
        }
    }
}

fn check_margin_erases(prefixes: &[&str], check: impl Fn(&mut RecordingSession, usize, &str, (&str, &str))) {
    for width in EDIT_WIDTHS {
        for erase in MARGIN_ERASES {
            for &prefix in prefixes {
                let mut session = work_grid(width, 3, 100);
                session.edit(&format!("{prefix}\x1b[?7l"), &format!("{prefix}!![[RM:?7]]!!"));
                check(&mut session, width, prefix, erase);
                session.end_formats(2, b"", prefix);
            }
        }
    }
}

#[test]
fn erasing_a_margin_format_mark_does_not_rescan_surviving_marks() {
    for width in EDIT_WIDTHS {
        let prefix = "\u{feff}A".repeat(width - 1);
        for (edit, marker) in MARGIN_ERASES {
            let mut session = work_grid(width, 3, 100);
            // Start with CUP so the first mark is content, not a UTF-8 signature.
            session.edit("\x1b[H", "!![[CUP]]!!");
            // Keep each receive within the per-operation mark allowance.
            for chunk in prefix.as_bytes().chunks(128 * "\u{feff}A".len()) {
                session.check_recordings(chunk, chunk, "");
            }
            for _ in 0..4 {
                session.edit("\u{feff}", "\u{feff}");
                model::FORMAT_COLUMN_READS.set(0);
                session.edit(edit, marker);
                let reads = model::FORMAT_COLUMN_READS.get();
                // Allow binary searches for the range boundaries.
                assert!(reads <= 2 * width.ilog2() as usize + 8, "{width}, {edit:?}: {reads} mark reads");
            }
            assert_eq!(row_text(&mut session.display, 0), prefix);
            session.end_formats(2, b"", &prefix);
        }
    }
}

#[test]
fn erasing_each_new_margin_glyph_reuses_the_surviving_prefix() {
    check_margin_erases(&["A", "AB", "AB界"], |session, width, prefix, (edit, marker)| {
        session.edit(&format!("\x1b[{width}G"), &format!("!![[CHA:{width}]]!!"));
        for tail in ["Z", "YZ"] {
            for _ in 0..4 {
                check_display_reads(width, 1, format_args!("{edit:?}, {prefix}, {tail}"), || {
                    session.edit(tail, tail);
                    session.edit(edit, marker);
                });
            }
        }
    });
}

#[test]
fn erasing_a_margin_run_one_glyph_at_a_time_keeps_the_sparse_prefix() {
    check_margin_erases(&["AB", "AB界"], |session, width, prefix, (edit, marker)| {
        for (tail, columns) in [("YZ", 2), ("VWXYZ", 5), ("Y界Z", 4)] {
            let first = width - columns + 1;
            for _ in 0..4 {
                session.edit(&format!("\x1b[{first}G{tail}"), &format!("!![[CHA:{first}]]!!{tail}"));
                for column in (first..=width).rev() {
                    if column != width { session.edit("\x1b[D", "!![[CUB]]!!"); }
                    check_display_reads(column, 1, format_args!("{width}, {edit:?}, {prefix}, {tail}"),
                        || session.edit(edit, marker));
                }
            }
        }
    });
}

#[test]
fn erasing_separate_runs_at_the_margin_reuses_each_previous_end() {
    check_margin_erases(&["AB", "AB界"], |session, width, prefix, (edit, marker)| {
        for _ in 0..4 {
            let first = width - 2;
            session.edit(&format!("\x1b[{first}GY\x1b[{width}GZ"),
                &format!("!![[CHA:{first}]]!!Y!![[CHA:{width}]]!!Z"));
            check_display_reads(width, 1, format_args!("{edit:?}, {prefix}"), || session.edit(edit, marker));
            session.edit("\x1b[2D", "!![[CUB:2]]!!");
            check_display_reads(first, 1, format_args!("{edit:?}, {prefix}"), || session.edit(edit, marker));
        }
    });
}

#[test]
fn erasing_a_short_prefix_discards_a_distant_blank_tail_without_scanning_it() {
    for width in EDIT_WIDTHS {
        for prefix in ["AB", "界"] {
            for ((edit, marker), survivors, cells) in [(ECH, prefix, 2), (("\x1b[1K", "!![[EL:1]]!!"), "", 0)] {
                let mut session = work_grid(width, 3, 100);
                session.edit(&format!("{prefix}\x1b[?7l"), &format!("{prefix}!![[RM:?7]]!!"));
                for _ in 0..4 {
                    session.edit(&format!("\x1b[3GY\x1b[{width}GZ\x1b[X\x1b[3G"),
                        &format!("!![[CHA:3]]!!Y!![[CHA:{width}]]!!Z!![[ECH]]!!!![[CHA:3]]!!"));
                    model::TAIL_TRIM_STEPS.set(0);
                    check_display_reads(3, 1, format_args!("{width}, {prefix}, {marker}"), || session.edit(edit, marker));
                    let steps = model::TAIL_TRIM_STEPS.get();
                    assert!(steps <= 3, "{width}, {prefix}, {marker}: {steps} tail trim steps");
                    let row = session.display.screen_row(0, 0, width as u32).unwrap().unwrap();
                    assert_eq!(row.cell_count, cells);
                }
                session.end_formats(2, b"", survivors);
            }
        }
    }
}

#[test]
fn trimming_a_sparse_tail_keeps_painted_blanks_but_releases_reset_paint() {
    let mut session = work_grid(1024, 3, 100);
    session.edit("AB\x1b[65G\x1b[44m\x1b[X\x1b[m", "AB!![[CHA:65]]!!!![[SGR:44]]!!!![[ECH]]!!!![[SGR]]!!");
    session.edit("\x1b[3GY\x1b[1024GZ", "!![[CHA:3]]!!Y!![[CHA:1024]]!!Z");
    session.erase_column(1, 1024);
    session.erase_column(1, 3);
    assert_eq!(session.display.screen_row(0, 0, 1024).unwrap().unwrap().cell_count, 65);
    session.erase_column(1, 65);
    session.erase_column(1, 3);
    assert_eq!(session.display.screen_row(0, 0, 1024).unwrap().unwrap().cell_count, 2);
    session.end_formats(2, b"", "AB");
}

#[test]
fn shifting_a_wide_glyph_across_column_64_and_clipping_at_the_margin() {
    let mut session = work_grid(1024, 3, 100);
    session.edit("A\x1b[64G界\x1b[1024GZ", "A!![[CHA:64]]!!界!![[CHA:1024]]!!Z");
    session.edit("\x1b[2G\x1b[64@", "!![[CHA:2]]!!!![[ICH:64]]!!");
    assert_eq!(row_text(&mut session.display, 0), format!("A{}界", " ".repeat(126)));
    session.edit("\x1b[64P", "!![[DCH:64]]!!");
    assert_eq!(row_text(&mut session.display, 0), format!("A{}界", " ".repeat(62)));
    assert_eq!(session.display.screen_row(0, 0, 1024).unwrap().unwrap().cell_count, 65);
    session.edit("\x1b[65G\x1b[X", "!![[CHA:65]]!!!![[ECH]]!!");
    assert_eq!(row_text(&mut session.display, 0), "A");
    session.edit("\x1b[1023G界\x1b[2G\x1b[@", "!![[CHA:1023]]!!界!![[CHA:2]]!!!![[ICH]]!!");
    assert_eq!(row_text(&mut session.display, 0), "A");
    session.end_formats(2, b"", "A");
}

#[test]
fn a_new_addressed_gap_needs_no_second_pass_to_assign_history_revisions() {
    for width in EDIT_WIDTHS {
        let mut session = work_grid(width, 3, 100);
        session.edit(&format!("AB\x1b[?7l\x1b[{width}G"), &format!("AB!![[RM:?7]]!!!![[CHA:{width}]]!!"));
        for cycle in 0..4 {
            model::HISTORY_CELL_REWRITES.set(0);
            session.edit("Z", "Z");
            let rewrites = model::HISTORY_CELL_REWRITES.get();
            if cycle == 0 { assert_eq!(rewrites, 0); }
            else { assert!(rewrites <= width - 3); }
            model::HISTORY_CELL_REWRITES.set(0);
            session.edit("\x1b[X", "!![[ECH]]!!");
            assert_eq!(model::HISTORY_CELL_REWRITES.get(), 0);
        }
        session.end_formats(2, b"", "AB");
    }
}

#[test]
fn intervening_edits_change_the_prefix_exposed_by_erasing_the_last_glyph() {
    for (edit, marker, last, expected) in [
        ("\x1b[5GX", "!![[CHA:5]]!!X", 10, "AB  X"),
        ("\x1b[2G\x1b[X", "!![[CHA:2]]!!!![[ECH]]!!", 10, "A"),
        ("\x1b[2G\x1b[@", "!![[CHA:2]]!!!![[ICH]]!!", 11, "A B"),
        ("\x1b[1G\x1b[P", "!![[CHA:1]]!!!![[DCH]]!!", 9, "B"),
    ] {
        let mut session = work_grid(12, 3, 100);
        session.edit("AB\x1b[10GZ", "AB!![[CHA:10]]!!Z");
        session.edit(edit, marker);
        session.erase_column(1, last);
        assert_eq!(row_text(&mut session.display, 0), expected, "{edit:?}");
        session.end_formats(2, b"", expected);
    }
}

#[test]
fn bounded_edit_queries_do_not_rescan_survivors_or_unrelated_spaces() {
    for width in [40, 80, 240] {
        let mut session = work_grid(width, 12, 100);
        let column = width / 2;
        session.edit(
            &format!("\x1b[1;{column}HA"),
            &format!("!![[CUP:1;{column}]]!!A"),
        );
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(0));
        let (step, text) = write_at_margin_then_insert(width, column + 1);
        session.repeat_edit(32, &step, &text);
        model::TEXT_CONTENT_COLUMN_VISITS
            .with(|n| assert!(n.get() <= 128, "clip {width}: {}", n.get()));
        session.end_formats(2, b"", "A");
    }
}

#[test]
fn erasing_the_empty_margin_does_not_revisit_intact_tabs() {
    for width in EDIT_WIDTHS {
        let tabs = "\t".repeat(width / 8);
        for (erase, marker) in MARGIN_ERASES {
            for (first, second) in [(true, false), (false, true), (true, true)] {
                let mut session = work_grid(width, 3, 100);
                if first { session.edit(&tabs, &tabs); }
                if second {
                    session.edit("\x1b[2;1H", "!![[CUP:2;1]]!!");
                    session.edit(&tabs, &tabs);
                    session.edit(&format!("\x1b[1;{width}H"), &format!("!![[CUP:1;{width}]]!!"));
                }
                for _ in 0..4 {
                    model::TAB_TAIL_VISITS.set(0);
                    session.edit(erase, marker);
                    assert_eq!(model::TAB_TAIL_VISITS.get(), 0, "{width}, {erase:?}, rows {first}/{second}");
                }
                let view = session.display.snapshot().unwrap();
                assert_eq!((view.cursor_row - view.screen_start, view.cursor_column), (0, width as i32 - 1));
                let expected = if first && second { format!("{tabs}\r\n{tabs}") } else { tabs.clone() };
                session.end_formats(2, b"", &expected);
            }
        }
    }
}

#[test]
fn a_split_tab_before_intact_tabs_only_exposes_its_own_spaces() {
    for width in EDIT_WIDTHS {
        let mut session = work_grid(width, 3, 100);
        let tabs = "\t".repeat(width / 8);
        session.edit(&tabs, &tabs);
        session.edit("\x1b[2G\x1b[@", "!![[CHA:2]]!!!![[ICH]]!!");
        assert_eq!(row_text(&mut session.display, 0), " ".repeat(9));
        session.edit("\x1b[P", "!![[DCH]]!!");
        assert_eq!(row_text(&mut session.display, 0), "");
        session.edit("\x1b[8G\x1b[X", "!![[CHA:8]]!!!![[ECH]]!!");
        assert_eq!(row_text(&mut session.display, 0), " ".repeat(7));
        session.edit(&format!("\x1b[{width}G"), &format!("!![[CHA:{width}]]!!"));
        for (erase, marker) in MARGIN_ERASES {
            model::TAB_TAIL_VISITS.set(0);
            session.repeat_edit(4, erase, marker);
            assert_eq!(model::TAB_TAIL_VISITS.get(), 0, "{width}, {erase:?}");
        }
        session.end_formats(2, b"", &format!("        {}", &tabs[1..]));
    }
}

#[test]
fn an_erase_beside_a_positioned_glyph_does_not_scan_the_preceding_gap() {
    for width in EDIT_WIDTHS {
        let initial = width / 2;
        let tail = width - 10;
        for (erase, marker, column) in MARGIN_ERASES.into_iter().flat_map(|(erase, marker)| [(erase, marker, 1), (erase, marker, 2)]) {
            let mut session = work_grid(initial, 3, 100);
            let line = "S".repeat(initial) + "K";
            session.edit(&line, &line);
            session.edit("\x1b[H\x1b[KA\t\u{feff}\x1b[X", "!![[CUP]]!!!![[EL]]!!A\t\u{feff}!![[ECH]]!!");
            session.resize(width as i32, "");
            session.edit(
                &format!("\x1b[2G\x1b[7X\x1b[{tail}GXY\x1b[2;{column}HB\x1b[{width}G"),
                &format!("!![[CHA:2]]!!!![[ECH:7]]!!!![[CHA:{tail}]]!!XY!![[CUP:2;{column}]]!!B!![[CHA:{width}]]!!"),
            );
            model::TEXT_CONTENT_COLUMN_VISITS.set(0);
            session.repeat_edit(4, erase, marker);
            let visits = model::TEXT_CONTENT_COLUMN_VISITS.get();
            let expected = format!("A{}K{}XY", " ".repeat(initial - 1), " ".repeat(tail - initial - 2));
            assert_eq!(row_text(&mut session.display, 0), expected);
            assert_eq!(row_text(&mut session.display, 1), if column == 1 { "B" } else { " B" });
            session.end_formats(2, b"", &(expected + "\r\nB"));
            assert!(visits <= usize::from(column == 1), "{width}, {erase:?}, {column}: {visits}");
        }
    }
}

#[test]
fn alternating_erases_in_a_reflowed_tab_gap_do_not_rescan_the_prefix() {
    for (width, following) in EDIT_WIDTHS.into_iter().flat_map(|width| [(width, false), (width, true)]) {
        let mut session = work_grid(10, 3, 100);
        session.edit(
            "ABCDEFGHIJK\x1b[H\x1b[KA\t\u{feff}\x1b[X",
            "ABCDEFGHIJK!![[CUP]]!!!![[EL]]!!A\t\u{feff}!![[ECH]]!!",
        );
        session.resize(width as i32, "");
        let tail = width - 10;
        let far = width - 20;
        session.edit(
            &format!("\x1b[2G\x1b[7X\x1b[{tail}GXY"),
            &format!("!![[CHA:2]]!!!![[ECH:7]]!!!![[CHA:{tail}]]!!XY"),
        );
        if following {
            session.edit("\x1b[2;2HB\x1b[H", "!![[CUP:2;2]]!!B!![[CUP]]!!");
        }
        // With a following glyph, the first pair may inspect A and K.
        // Neither erase can introduce a positioned space before XY.
        for cycle in 0..4 {
            for column in [2, far] {
                model::TEXT_CONTENT_COLUMN_VISITS.set(0);
                session.edit(
                    &format!("\x1b[{column}G\x1b[X"),
                    &format!("!![[CHA:{column}]]!!!![[ECH]]!!"),
                );
                let visits = model::TEXT_CONTENT_COLUMN_VISITS.get();
                assert!(visits <= usize::from(following && cycle == 0),
                    "{width}, following {following}, cycle {cycle}, column {column}: {visits} visits");
            }
        }
        let view = session.display.snapshot().unwrap();
        assert_eq!((view.cursor_row - view.screen_start, view.cursor_column), (0, far as i32 - 1));
        let expected = format!("A         K{}XY", " ".repeat(tail - 12));
        assert_eq!(row_text(&mut session.display, 0), expected);
        session.end_formats(2, b"", &(expected + if following { "\r\nB" } else { "" }));
    }
}

#[test]
fn alternating_rows_do_not_rescan_survivors_after_reflow() {
    let mut session = work_grid(10, 8, 100);
    let original = "ABCDEFGHIJK\r\n\r\nABCDEFGHIJK";
    session.check_recordings(original.as_bytes(), original.as_bytes(), "ABCDEFGHIJK\r\n\r\n");
    for row in [1, 4] {
        session.edit(
            &format!("\x1b[{row};1H\x1b[KA\t\u{feff}\x1b[X"),
            &format!("!![[CUP:{row};1]]!!!![[EL]]!!A\t\u{feff}!![[ECH]]!!"),
        );
    }
    session.resize(240, "");
    let run = "X".repeat(200);
    for row in [1, 3] {
        let next = row + 1;
        session.edit(
            &format!("\x1b[{row};2H\x1b[7X\x1b[12G{run}\x1b[{next};2HB"),
            &format!("!![[CUP:{row};2]]!!!![[ECH:7]]!!!![[CHA:12]]!!{run}!![[CUP:{next};2]]!!B"),
        );
        session.erase_column(row, 220);
    }
    for _ in 0..4 {
        for row in [1, 3] {
            model::TEXT_CONTENT_COLUMN_VISITS.set(0);
            session.erase_column(row, 220);
            assert_eq!(model::TEXT_CONTENT_COLUMN_VISITS.get(), 0, "row {row}");
        }
    }
    let line = format!("A         K{run}");
    for row in [0, 2] {
        assert_eq!(row_text(&mut session.display, row), line);
        assert_eq!(row_text(&mut session.display, row + 1), " B");
    }
    // The first K was already captured at LF.
    session.end_formats(2, b"", &format!("A         {run}\r\nB\r\n{line}\r\nB"));
}

#[test]
fn a_shifted_leading_space_still_anchors_the_gap_after_rewriting_its_neighbor() {
    for rewrite in [false, true] {
        let mut session = work_grid(10, 3, 100);
        session.edit(
            "ABCDEFGHIJK\x1b[H\x1b[KA\t\u{feff}\x1b[X",
            "ABCDEFGHIJK!![[CUP]]!!!![[EL]]!!A\t\u{feff}!![[ECH]]!!",
        );
        session.resize(240, "");
        session.edit(
            "\x1b[2G\x1b[7X\x1b[12GXX\x1b[12G \x1b[H\x1b[11P",
            "!![[CHA:2]]!!!![[ECH:7]]!!!![[CHA:12]]!!XX!![[CHA:12]]!! !![[CUP]]!!!![[DCH:11]]!!",
        );
        if rewrite {
            session.edit("\x1b[2GY\x1b[2GX", "!![[CHA:2]]!!Y!![[CHA:2]]!!X");
        }
        session.edit("\x1b[240GZQB\r\x1b[X", "!![[CHA:240]]!!ZQB\r!![[ECH]]!!");
        session.erase_column(1, 10);
        let run = "X".repeat(200);
        session.edit(&format!("\x1b[3G{run}"), &format!("!![[CHA:3]]!!{run}"));
        // The space before the first erase still precedes the longer prefix.
        model::TEXT_CONTENT_COLUMN_VISITS.set(0);
        session.erase_column(1, 220);
        assert_eq!(model::TEXT_CONTENT_COLUMN_VISITS.get(), 0, "rewrite {rewrite}");
        session.resize(250, "");
        let line = format!(" X{run}{}Z B", " ".repeat(37));
        assert_eq!(row_text(&mut session.display, 0), line);
        session.end_formats(2, b"", &line);
    }
}

#[test]
fn clipping_a_lone_survivor_and_erasing_before_an_anchor_avoid_tail_scans() {
    for width in [40, 80, 240] {
        let mut session = work_grid(width, 12, 100);
        session.edit(
            &format!("A\x1b[1;{width}H\x1b[41m\x1b[X\x1b[0m"),
            &format!("A!![[CUP:1;{width}]]!!!![[SGR:41]]!!!![[ECH]]!!!![[SGR:0]]!!"),
        );
        let (step, text) = write_at_margin_then_insert(width, 2);
        session.edit(&step, &text);
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(0));
        session.repeat_edit(32, &step, &text);
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| assert!(n.get() <= 256, "{width}: {}", n.get()));
        session.end_formats(2, b"", "A");

        // The opposite placement must not turn the fast tail search into
        // a full-width prefix walk when the sole survivor is on the right.
        let mut session = work_grid(width, 12, 100);
        session.edit(
            &format!("\x1b[1;{}HA\x1b[1;{width}HV", width - 2),
            &format!("!![[CUP:1;{}]]!!A!![[CUP:1;{width}]]!!V", width - 2),
        );
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(0));
        session.edit("\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!");
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| assert!(n.get() <= 16, "{width}: {}", n.get()));
        session.end_formats(2, b"", "A");

        for pause in [false, true] {
            let mut session = trimmed_grid(2 * width, 1400);
            session.resize(width as i32, "");
            session.edit(
                &format!(
                    "\x1b[2;{}H \t\x1b[2;{}H界\x1b[3;2H\u{feff}",
                    width - 4,
                    width - 2
                ),
                &format!(
                    "!![[CUP:2;{}]]!! \t!![[CUP:2;{}]]!!界!![[CUP:3;2]]!!\u{feff}",
                    width - 4,
                    width - 2
                ),
            );
            if pause {
                session.end_formats(2, b"", "  界 \u{feff}\r\nZ");
                session.begin_formats(3);
            }
            model::TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(0));
            for column in 2..width - 4 {
                session.erase_column(2, column);
            }
            model::TEXT_CONTENT_COLUMN_VISITS
                .with(|n| assert!(n.get() <= width * 2, "{width}: {}", n.get()));
            session.finish_after_edits(pause, "  界 \u{feff}\r\nZ");
        }
    }
}

#[test]
fn rewriting_a_tab_tail_visits_only_the_newly_addressed_columns() {
    for width in [40, 80, 320, 640] {
        let mut session = trimmed_grid(width, 1400);
        session.resize(width as i32 / 2, "");
        session.edit("\x1b[2;1HT\x1b[2;1H\t", "!![[CUP:2;1]]!!T!![[CUP:2;1]]!!\t");
        session.rows = 24;
        for columns in [width, width + 1, width] {
            session.resize(columns as i32, "");
        }
        let cursor = format!("\x1b[1;{width}H");
        let marker = format!("!![[CUP:1;{width}]]!!");
        session.edit(&format!("{cursor}X"), &format!("{marker}X"));
        model::TAB_TAIL_VISITS.with(|visits| visits.set(0));
        session.repeat_edit(
            64,
            &format!("{cursor}V{cursor}X"),
            &format!("{marker}V{marker}X"),
        );
        assert!(model::TAB_TAIL_VISITS.with(|visits| visits.get()) <= 256);
        session.end_formats(2, b"", &format!("T{}X\r\nZ", " ".repeat(width / 2 - 2)));
    }
}

#[test]
fn clearing_the_endpoints_first_does_not_rescan_the_projection_per_cell() {
    for width in [20, 80, 320, 640] {
        for pause in [false, true] {
            let mut session = trimmed_grid(width, 1400);
            session.resize(width as i32 / 2, "");
            session.edit(
                "\x1b[2;1H\t\u{feff}\x1b[2;1H ",
                "!![[CUP:2;1]]!!\t\u{feff}!![[CUP:2;1]]!! ",
            );
            session.rows = 24;
            session.resize(width as i32, "");
            if pause {
                session.end_formats(2, b"", "        \u{feff}\r\nZ");
                session.begin_formats(3);
            }
            session.rows = 28;
            session.resize(width as i32 - 1, "");
            session.rows = 24;
            session.resize(width as i32, "");
            for col in [1, width].into_iter().chain(2..width) {
                session.erase_column(1, col);
            }
            session.edit(
                &format!("\x1b[1;{}H{}", width / 2, "\x1b[X".repeat(128)),
                &format!("!![[CUP:1;{}]]!!{}", width / 2, "!![[ECH]]!!".repeat(128)),
            );
            for addressed in [2, width - 2] {
                let repaint = format!("\x1b[1;{addressed}H!\x1b[1;{addressed}H\x1b[X");
                model::TEXT_CONTENT_COLUMN_VISITS.with(|visits| visits.set(0));
                let cursor = format!("!![[CUP:1;{addressed}]]!!");
                let text = format!("{cursor}!{cursor}!![[ECH]]!!");
                session.repeat_edit(128, &repaint, &text);
                assert_eq!(
                    model::TEXT_CONTENT_COLUMN_VISITS.with(|visits| visits.get()),
                    0
                );
            }
            let mark = format!("\x1b[1;{}H\u{feff}\x1b[X", width - 2);
            session.repeat_edit(
                128,
                &mark,
                &format!("!![[CUP:1;{}]]!!\u{feff}!![[ECH]]!!", width - 2),
            );
            let far = width - 2;
            let cycle = format!("\x1b[1;2H!\x1b[1;{far}H!\x1b[1;2H\x1b[X\x1b[1;{far}H\x1b[X");
            model::TEXT_CONTENT_COLUMN_VISITS.with(|visits| visits.set(0));
            let near_cursor = "!![[CUP:1;2]]!!";
            let far_cursor = format!("!![[CUP:1;{far}]]!!");
            let text = format!(
                "{near_cursor}!{far_cursor}!{near_cursor}!![[ECH]]!!{far_cursor}!![[ECH]]!!"
            );
            session.repeat_edit(128, &cycle, &text);
            assert_eq!(
                model::TEXT_CONTENT_COLUMN_VISITS.with(|visits| visits.get()),
                0
            );
            session.finish_after_edits(pause, "Z");
        }
    }
}
