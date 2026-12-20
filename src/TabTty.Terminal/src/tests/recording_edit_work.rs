use super::*;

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
