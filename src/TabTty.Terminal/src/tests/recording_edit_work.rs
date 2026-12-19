use super::*;

fn work_grid(columns: usize, rows: usize, retained: usize) -> RecordingSession {
    let mut session = RecordingSession::with_retention(columns, rows, retained);
    session.begin_formats(1);
    session
}

impl RecordingSession {
    fn edit(&mut self, input: &[u8]) {
        self.receive_both(input, 0);
        assert_eq!(self.display.effects().recording_refused, 0);
    }
}

fn trimmed_grid(width: usize, retained: usize) -> RecordingSession {
    let mut session = work_grid(width, 24, retained);
    let original = format!("{}{}\r\n", "A".repeat(width), "B".repeat(width));
    session.check_recordings(original.as_bytes(), original.as_bytes(), &original);
    let edit = format!("\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;{width}HXY\x1b[1;2H\x1b[@");
    session.edit(edit.as_bytes());
    session
}

#[test]
fn bounded_edit_queries_do_not_rescan_survivors_or_unrelated_spaces() {
    for width in [40, 80, 240] {
        let mut session = work_grid(width, 12, 100);
        let column = width / 2;
        session.edit(format!("\x1b[1;{column}HA").as_bytes());
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(0));
        let step = format!("\x1b[1;{width}HV\x1b[1;{}H\x1b[@", column + 1);
        session.edit(step.repeat(32).as_bytes());
        model::TEXT_CONTENT_COLUMN_VISITS
            .with(|n| assert!(n.get() <= 128, "clip {width}: {}", n.get()));
    }
}

#[test]
fn clipping_a_lone_survivor_and_erasing_before_an_anchor_avoid_tail_scans() {
    for width in [40, 80, 240] {
        let mut session = work_grid(width, 12, 100);
        session.edit(format!("A\x1b[1;{width}H\x1b[41m\x1b[X\x1b[0m").as_bytes());
        let step = format!("\x1b[1;{width}HV\x1b[1;2H\x1b[@");
        session.edit(step.as_bytes());
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(0));
        session.edit(step.repeat(32).as_bytes());
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| assert!(n.get() <= 256, "{width}: {}", n.get()));
        assert!(session.flush().is_empty());

        // The opposite placement must not turn the fast tail search into
        // a full-width prefix walk when the sole survivor is on the right.
        let mut session = work_grid(width, 12, 100);
        session.edit(format!("\x1b[1;{}HA\x1b[1;{width}HV", width - 2).as_bytes());
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(0));
        session.edit(b"\x1b[1;2H\x1b[@");
        model::TEXT_CONTENT_COLUMN_VISITS.with(|n| assert!(n.get() <= 16, "{width}: {}", n.get()));
        assert!(session.flush().is_empty());

        for pause in [false, true] {
            let mut session = trimmed_grid(2 * width, 1400);
            session.edit(b"\x1b[HQ\x1b[2;2H\r\n\x1b[4;1HZ");
            session.rows = 28;
            session.resize(width as i32, true);
            session.edit(
                format!(
                    "\x1b[2;{}H \t\x1b[2;{}H界\x1b[3;2H\u{feff}",
                    width - 4,
                    width - 2
                )
                .as_bytes(),
            );
            assert!(session.flush().is_empty());
            if pause {
                session.end_formats(2, b"", "  界 \u{feff}\r\nZ");
                session.begin_formats(3);
            }
            model::TEXT_CONTENT_COLUMN_VISITS.with(|n| n.set(0));
            for column in 2..width - 4 {
                session.edit(format!("\x1b[2;{column}H\x1b[X").as_bytes());
            }
            model::TEXT_CONTENT_COLUMN_VISITS
                .with(|n| assert!(n.get() <= width * 2, "{width}: {}", n.get()));
        }
    }
}

#[test]
fn rewriting_a_tab_tail_visits_only_the_newly_addressed_columns() {
    for width in [40, 80, 320, 640] {
        let mut session = trimmed_grid(width, 1400);
        session.edit(b"\x1b[HQ\x1b[2;2H\r\n\x1b[4;1HZ");
        session.rows = 28;
        session.resize(width as i32 / 2, true);
        session.edit(b"\x1b[2;1HT\x1b[2;1H\t");
        session.rows = 24;
        for columns in [width, width + 1, width] {
            session.resize(columns as i32, true);
        }
        let cursor = format!("\x1b[1;{width}H");
        session.edit(format!("{cursor}X").as_bytes());
        model::TAB_TAIL_VISITS.with(|visits| visits.set(0));
        session.edit(format!("{cursor}V{cursor}X").repeat(64).as_bytes());
        assert!(model::TAB_TAIL_VISITS.with(|visits| visits.get()) <= 256);
        assert!(session.flush().is_empty());
    }
}

#[test]
fn clearing_the_endpoints_first_does_not_rescan_the_projection_per_cell() {
    for width in [20, 80, 320, 640] {
        for pause in [false, true] {
            let mut session = trimmed_grid(width, 1400);
            session.edit(b"\x1b[HQ\x1b[2;2H\r\n\x1b[4;1HZ");
            session.rows = 28;
            session.resize(width as i32 / 2, true);
            session.edit("\x1b[2;1H\t\u{feff}\x1b[2;1H ".as_bytes());
            session.rows = 24;
            session.resize(width as i32, true);
            assert!(session.flush().is_empty());
            if pause {
                session.end_formats(2, b"", "        \u{feff}\r\nZ");
                session.begin_formats(3);
            }
            session.rows = 28;
            session.resize(width as i32 - 1, true);
            session.rows = 24;
            session.resize(width as i32, true);
            model::ERASED_COLUMN_VISITS.with(|visits| visits.set(0));
            for col in [1, width].into_iter().chain(2..width) {
                session.edit(format!("\x1b[1;{col}H\x1b[X").as_bytes());
            }
            assert!(model::ERASED_COLUMN_VISITS.with(|visits| visits.get()) <= 4 * width);
            model::ERASED_COLUMN_VISITS.with(|visits| visits.set(0));
            session.edit(format!("\x1b[1;{}H{}", width / 2, "\x1b[X".repeat(128)).as_bytes());
            assert!(model::ERASED_COLUMN_VISITS.with(|visits| visits.get()) <= 256);
            for addressed in [2, width - 2] {
                let repaint = format!("\x1b[1;{addressed}H!\x1b[1;{addressed}H\x1b[X");
                model::ERASED_COLUMN_VISITS.with(|visits| visits.set(0));
                model::TEXT_CONTENT_COLUMN_VISITS.with(|visits| visits.set(0));
                session.edit(repaint.repeat(128).as_bytes());
                assert_eq!(
                    model::TEXT_CONTENT_COLUMN_VISITS.with(|visits| visits.get()),
                    0
                );
                assert!(model::ERASED_COLUMN_VISITS.with(|visits| visits.get()) <= 512);
            }
            let mark = format!("\x1b[1;{}H\u{feff}\x1b[X", width - 2);
            model::ERASED_COLUMN_VISITS.with(|v| v.set(0));
            session.edit(mark.repeat(128).as_bytes());
            assert!(model::ERASED_COLUMN_VISITS.with(|v| v.get()) <= 512);
            let far = width - 2;
            let cycle = format!("\x1b[1;2H!\x1b[1;{far}H!\x1b[1;2H\x1b[X\x1b[1;{far}H\x1b[X");
            model::ERASED_COLUMN_VISITS.with(|visits| visits.set(0));
            model::TEXT_CONTENT_COLUMN_VISITS.with(|visits| visits.set(0));
            session.edit(cycle.repeat(128).as_bytes());
            assert_eq!(
                model::TEXT_CONTENT_COLUMN_VISITS.with(|visits| visits.get()),
                0
            );
            assert!(model::ERASED_COLUMN_VISITS.with(|visits| visits.get()) <= 512);
            assert!(session.flush().is_empty());
        }
    }
}
