#[path = "support/display.rs"]
mod display;
#[path = "support/effects.rs"]
pub mod effects;
#[path = "support/feed.rs"]
mod feed;
#[path = "support/formats.rs"]
pub mod formats;
#[path = "support/handle.rs"]
mod handle;
#[path = "support/history.rs"]
mod history;
#[path = "support/snapshot_inputs.rs"]
mod snapshot_inputs;
use handle::Handle;
use history::Fragment;
use std::{mem::MaybeUninit, ptr, slice};
use tabtty_terminal::*;

const MAX_HISTORY_DEPENDENCIES: usize = 203;
const HISTORY_BUSY: i32 = 6;
const RANGE_EVICTED: i32 = 7;
const RANGE_CHANGED: i32 = 8;

#[test]
fn alternate_first_row_edits_keep_parked_scrollback_readable() {
    for edit in ["P", "K", "X"] {
        let h = Handle::create(4, 5, 100, 0, false);
        // Keep an erased wrap above a wide character that wrapped early.
        // Widen to write past the character, then archive its leading gap.
        h.receive("AAAAAAAAA\x1b[2J\x1b[4;1HABC界\x1b[4;1H\x1b[K");
        effects::assert_empty(&h.prepare_resize(6, 5).apply(0));
        h.receive("\x1b[6GZ");
        effects::assert_empty(&h.prepare_resize(3, 1).apply(0));
        h.receive("\x1b[?47hX\r");
        let parked = h.history();
        h.receive(&format!("\x1b[{edit}"));
        let page = h.page(Some(&parked.view.range), None, 4096, 65536).unwrap();
        assert_eq!(page.fragments, parked.fragments, "CSI {edit}");
        h.receive("\x1b[?47l");
        effects::assert_empty(&h.prepare_resize(7, 5).apply(0));
        h.assert_history_lines(&["", "   界Z"], format_args!("CSI {edit}"));
    }
}

#[derive(Debug, PartialEq)]
struct SnapshotRow {
    text: String,
    at: HistoryPoint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SnapshotCosts {
    native_extra: u64,
    managed_copy: u64,
}

impl Handle {
    fn receive(&self, input: &str) {
        self.feed(0, input.as_bytes(), 0, b"");
    }

    fn snapshot_costs(&self) -> SnapshotCosts {
        let mut native_total = 0;
        let mut managed_copy = 0;
        unsafe {
            assert_eq!(
                tc_preflight(self.0, 3, 0, ptr::null(), 0, 0, &mut native_total),
                0
            );
            assert_eq!(tc_snapshot_copy_required(self.0, &mut managed_copy), 0);
            SnapshotCosts {
                native_extra: native_total - tc_quota_bytes(self.0),
                managed_copy,
            }
        }
    }

    fn rows(&self) -> Vec<SnapshotRow> {
        let view = self.snapshot();
        if view.row_count == 0 {
            return Vec::new();
        }
        unsafe {
            slice::from_raw_parts(view.rows, view.row_count as usize)
                .iter()
                .map(|row| {
                    let text = slice::from_raw_parts(row.text, row.text_length as usize);
                    SnapshotRow {
                        text: String::from_utf16(text).unwrap(),
                        at: HistoryPoint {
                            line: row.logical_id,
                            offset: row.logical_offset,
                        },
                    }
                })
                .collect()
        }
    }

    fn exports(&self) -> u64 {
        let mut stats = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_stats(self.0, stats.as_mut_ptr()), 0);
            stats.assume_init().snapshot_exports
        }
    }

    #[track_caller]
    fn assert_snapshot_refused(&self, allowance: u64) {
        let before = unsafe { tc_quota_bytes(self.0) };
        let exports = self.exports();
        let costs = self.snapshot_costs();
        let mut view = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_set_limit(self.0, before + allowance), 0);
            assert_eq!(tc_snapshot(self.0, view.as_mut_ptr()), 2);
            assert_eq!(view.assume_init().row_count, 0);
            assert_eq!(tc_quota_bytes(self.0), before);
        }
        assert_eq!(self.exports(), exports);
        assert_eq!(self.snapshot_costs(), costs);
    }

    fn search(&self, query: &str) -> Vec<HistoryPoint> {
        self.search_with_context(query, || {}).into_iter().map(|(point, _)| point).collect()
    }

    fn search_with_context(&self, query: &str, mut before_completion: impl FnMut())
        -> Vec<(HistoryPoint, HistoryRange)>
    {
        const SEARCH_HAS_NEXT: u32 = 1 << 2;
        struct Window(*mut HistorySearchWindow);
        impl Drop for Window {
            fn drop(&mut self) {
                unsafe { tc_history_search_drop(self.0) }
            }
        }
        extern "C" fn ordinal(_: *const u16, _: *const u16, _: u32) -> i32 {
            0
        }
        let units: Vec<u16> = query.encode_utf16().collect();
        let len = units.len() as u32;
        let mut next = None;
        let mut found = Vec::new();
        loop {
            let mut window = ptr::null_mut();
            let mut page = MaybeUninit::uninit();
            let mut results = [const { MaybeUninit::uninit() }; 8];
            unsafe {
                assert_eq!(
                    tc_history_search_capture(
                        self.0,
                        next.as_ref().map_or(ptr::null(), ptr::from_ref),
                        len,
                        0,
                        100,
                        &mut window
                    ),
                    0
                );
                let window = Window(window);
                assert_eq!(
                    tc_history_search_scan(
                        window.0,
                        units.as_ptr(),
                        len,
                        1,
                        8,
                        65536,
                        100,
                        Some(ordinal)
                    ),
                    0
                );
                before_completion();
                assert_eq!(
                    tc_history_search_complete(
                        self.0,
                        window.0,
                        0,
                        8,
                        100,
                        results.as_mut_ptr(),
                        page.as_mut_ptr()
                    ),
                    0
                );
                let page = page.assume_init();
                for result in &results[..page.count as usize] {
                    let m = result.assume_init_ref();
                    assert_eq!(slice::from_raw_parts(m.text, m.length as usize), units);
                    found.push((m.position, m.context));
                }
                if page.flags & SEARCH_HAS_NEXT == 0 {
                    return found;
                }
                assert_ne!(page.next.position, page.start.position);
                next = Some(page.next);
            }
        }
    }
}

#[test]
fn recycled_row_starts_a_fresh_line_after_recording_a_wrapped_tab_and_format() {
    use formats::TERMINAL;
    let h = Handle::create(4, 2, 100, 0, false);
    assert_eq!(unsafe { tc_part_begin(h.0, TERMINAL, 1) }, 0);
    let write = |text: &str, expected| unsafe {
        effects::assert_recording(&h.feed(0, text.as_bytes(), TERMINAL, b""), b"", expected);
    };
    let wrapped = "e\u{301}\t\u{feff}AB";
    write(wrapped, "");
    let old = unsafe { (*h.snapshot().rows).id };
    let range = h.history().view.range;
    write(&"\x1bE".repeat(99), wrapped);
    let kept = &h.history().fragments[0];
    assert_eq!(kept.text, "B");
    assert_eq!(kept.at.line, range.start.line);
    assert_eq!((kept.at.offset, kept.stored), (6, 5));
    assert_eq!(h.page(Some(&range), None, 100, 4096).err(), Some(RANGE_EVICTED));

    write("\x1bEX", "");
    let snapshot = h.snapshot();
    let last = unsafe { &*snapshot.rows.add(snapshot.row_count as usize - 1) };
    assert_ne!(last.id, old);
    assert_eq!((last.logical_id, last.logical_offset), (last.id, 0));
    assert_eq!((last.soft_wrap, last.position_count, last.cell_count), (0, 0, 1));
    let fresh = Fragment {
        text: "X".into(),
        at: HistoryPoint { line: last.id, offset: 0 },
        stored: 0,
    };
    assert_eq!(h.history().fragments.last(), Some(&fresh));
    effects::assert_empty(&h.prepare_resize(6, 2).apply(0));
    assert_eq!(h.history().fragments.last(), Some(&fresh));
    assert_eq!(h.page(Some(&range), None, 100, 4096).err(), Some(RANGE_EVICTED));
    unsafe { effects::assert_recording(&effects::stop(h.0, TERMINAL, 1, 2), b"", "\r\nX"); }
}

#[test]
fn restoring_a_taller_page_counts_format_marks_on_the_returning_row() {
    for count in [255, 256] {
        for combined in [false, true] {
            let h = Handle::create(4, 2, 100, 0, false);
            let marks = "\u{feff}".repeat(count);
            h.receive(&format!("\r{marks}\x1bEB\x1bEC\x1b[?47hX"));
            effects::assert_empty(&h.prepare_resize(4, 3).apply(0));
            let restore = "\x1b[?47l\x1b[H";
            let append = if combined {
                format!("{restore}\u{feff}")
            } else {
                h.receive(restore);
                "\u{feff}".to_owned()
            };
            if count == 256 {
                effects::expect_empty(3, |out| unsafe {
                    tc_feed(h.0, 0, append.as_ptr(), append.len() as u32, 0, out)
                });
                if combined {
                    assert_eq!(h.rows()[0].text, "X");
                    h.receive(restore);
                }
            } else {
                h.receive(&append);
            }
            assert_eq!(h.rows()[0].text, "\u{feff}".repeat(256));
        }
    }
}

fn verify(h: &Handle, ranges: &[HistoryRange]) -> i32 {
    let cancelled = std::sync::atomic::AtomicU32::new(0);
    unsafe { tc_history_verify(h.0, ranges.as_ptr(), ranges.len() as u32, 100, &cancelled) }
}

#[test]
fn a_saved_offset_inside_a_new_grapheme_is_no_longer_a_history_boundary() {
    let h = Handle::create(4, 2, 100, 0, false);
    h.receive("e");
    let saved = h.history().view.range;
    assert_eq!(saved.end.offset, 1);
    h.receive("\u{301}ABCD");
    let page = h.history();
    assert_eq!(verify(&h, &[saved]), RANGE_CHANGED);
    assert_eq!(h.page(Some(&page.view.range), Some(&saved.end), 100, 4096).err(), Some(RANGE_CHANGED));
    assert_eq!(verify(&h, &[page.view.range]), 0);
    let last = &page.fragments[1];
    assert_eq!((last.at.offset, last.stored), (5, 4));
    assert_eq!(h.search("D"), [last.at]);
    assert!(h.search("\u{301}").is_empty());
}

#[test]
fn a_line_joined_by_a_widening_glyph_remains_changed_after_reflow() {
    for archived in [false, true] {
        let h = Handle::create(4, 2, 100, 0, false);
        h.receive("P\r\nBCDE");
        h.history();
        let line = h.page(None, None, 4, 4096).unwrap();
        assert_eq!(line.fragments[0].text, "BCDE");
        h.receive("\x1b[Habc❤");
        if archived { effects::assert_empty(&h.prepare_resize(4, 1).apply(0)); }
        h.receive("\u{fe0f}");
        let joined = h.history().view.range;
        effects::assert_empty(&h.prepare_resize(8, 2).apply(0));
        h.assert_history_lines(&["abc❤️DE"], format_args!("archived={archived}"));
        assert_eq!(verify(&h, &[line.view.range]), RANGE_CHANGED, "archived={archived}");
        assert_eq!(verify(&h, &[joined]), 0);
    }
}

#[test]
fn a_saved_cursor_tracks_its_character_through_scroll_and_reflow_retirement() {
    for reflow in [false, true] {
        let h = Handle::create(10, 2, 100, 0, false);
        let last = if reflow { "12345" } else { "1" };
        h.receive(&format!("{}ab\x1bE{last}\x1b[1;2H\x1b[s", "z\x1bE".repeat(98)));
        let saved = h.history().fragments[98].at;
        effects::assert_empty(&h.prepare_resize(10, 1).apply(0));
        let width = if reflow {
            effects::assert_empty(&h.prepare_resize(4, 1).apply(0));
            4
        } else {
            h.receive("\x1bE");
            10
        };
        h.receive("\x1b[u");
        effects::assert_empty(&h.prepare_resize(width, 3).apply(0));
        h.receive("X");
        assert_eq!(h.rows()[97], SnapshotRow { text: "aX".into(), at: saved });
    }
}

#[test]
fn a_lost_grapheme_and_saved_cursor_do_not_follow_replacement_rows() {
    for clear in [false, true] {
        let h = Handle::create(10, 100, 100, 0, false);
        h.receive(&format!("{}12345\x1b[H\x1b[se", "z\x1bE".repeat(99)));
        let old = h.history().fragments[0].at.line;
        if clear {
            effects::assert_empty(&h.prepare_resize(10, 99).apply(0));
            h.receive("\x1b[3J");
        } else {
            effects::assert_empty(&h.prepare_resize(4, 99).apply(0));
        }
        effects::assert_empty(&h.prepare_resize(10, 100).apply(0));
        let row = h.snapshot().cursor_row as usize;
        h.receive("\u{301}");
        let rows = h.rows();
        assert!(rows.iter().all(|row| row.at.line != old));
        // The combining mark occupies a new cell. It must not join the z
        // now at the discarded target's coordinates.
        assert_eq!(rows[row].text, "z\u{301}");
        assert_eq!(unsafe { (*h.snapshot().rows.add(row)).cell_count }, 2);
        h.receive("\x1b[uX");
        assert_eq!(h.rows()[0].text, if row == 0 { "X\u{301}" } else { "X" });
    }
}

#[test]
fn a_prepared_reflow_rechecks_allowance_before_changing_rows_or_charges() {
    let h = Handle::create(8, 2, 100, 0, false);
    let charges = || unsafe { (tc_owned_bytes(h.0), tc_quota_bytes(h.0)) };
    let cell_overhead = 64 - size_of::<CellView>() as u64;
    h.receive("ABCDEFGHijkl");
    let original = h.rows();
    let (owned, quota) = charges();
    assert_eq!(quota - owned, 16 * cell_overhead);
    h.receive("\x1b[?47hX");
    let (alternate, alternate_quota) = charges();
    assert_eq!(alternate_quota - alternate, 24 * cell_overhead);
    assert_eq!(h.rows()[0].text, "X");
    let (snapshot, snapshot_quota) = charges();
    assert_eq!(snapshot_quota - alternate_quota, snapshot - alternate);
    h.receive("\x1b[?47l");
    assert_eq!(h.rows(), original);
    let before = charges();
    assert_eq!(before.1 - before.0, 24 * cell_overhead);

    let mut required = 0;
    assert_eq!(unsafe { tc_resize_required(h.0, 4, 2, &mut required) }, 0);
    let plan = h.prepare_resize(4, 2);
    assert_eq!(unsafe { tc_set_limit(h.0, required - 1) }, 0);
    plan.apply(5);
    assert_eq!(charges(), before);
    assert_eq!(h.rows(), original);
    assert_eq!(unsafe { tc_set_limit(h.0, required) }, 0);
    effects::assert_empty(&h.prepare_resize(4, 2).apply(0));
    let (after, after_quota) = charges();
    assert!(after_quota <= required);
    assert_eq!(after_quota - after, 20 * cell_overhead);
    assert_eq!(h.rows().iter().map(|row| row.text.as_str()).collect::<Vec<_>>(),
        ["ABCD", "EFGH", "ijkl"]);
}

#[test]
fn repeated_multiline_verification_expires_on_overwrite() {
    let h = Handle::create(8, 3, 100, 0, false);
    h.receive("line\r\nmiddle\r\nend");
    let range = h.history().view.range;
    assert_ne!(range.start.line, range.end.line);
    assert_eq!(verify(&h, &[range; MAX_HISTORY_DEPENDENCIES]), 0);
    h.receive("\x1b[HX");
    assert_eq!(verify(&h, &[range]), HISTORY_BUSY);
    let current = h.history();
    assert_eq!(current.fragments[0].text, "Xine");
    assert_eq!(verify(&h, &[range]), RANGE_CHANGED);
    assert_eq!(verify(&h, &[current.view.range, range]), RANGE_CHANGED);
    assert_eq!(verify(&h, &[current.view.range]), 0);
}

#[test]
fn an_append_after_search_does_not_expand_the_captured_context() {
    let h = Handle::create(8, 3, 100, 0, false);
    h.receive("Q");
    let original = h.history().view.range;
    let results = h.search_with_context("Q", || h.receive("NEW"));
    assert_eq!(results.len(), 1);
    let (at, context) = results[0];
    assert_eq!((at, context.end), (original.start, original.end));
    assert_eq!(h.page(Some(&context), None, 100, 4096).unwrap().fragments[0].text, "Q");
    assert_eq!(h.rows()[0].text, "QNEW");
}

#[test]
fn moving_a_row_across_the_history_boundary_preserves_its_identity_and_range() {
    for parked in [false, true] {
        let h = Handle::create(8, 40, 100, 0, false);
        h.receive(&format!("needle{}", "\x1bEz".repeat(39)));
        let id = unsafe { (*h.snapshot().rows).id };
        let saved = h.history().view.range;
        for height in [39, 40] {
            if parked { h.receive("\x1b[?47h"); }
            effects::assert_empty(&h.prepare_resize(8, height).apply(0));
            if parked { h.receive("\x1b[?47l"); }
            let view = h.snapshot();
            assert_eq!(view.screen_start, 40 - height);
            assert_eq!(unsafe { (*view.rows).id }, id);
            assert_eq!(h.history().fragments[0].text, "needle");
            assert_eq!(verify(&h, &[saved]), 0);
            assert_eq!(h.search("needle"), [saved.start]);
        }
    }
}

#[test]
fn alternate_snapshot_only_expands_the_active_screen() {
    let mut costs = vec![];
    let mut previous = 0;
    for lines in snapshot_inputs::HISTORY_LINES {
        let h = Handle::create(80, 5, 4000, 0, false);
        snapshot_inputs::hidden_history(lines, |input| h.receive(input));
        let before = unsafe { tc_quota_bytes(h.0) };
        assert!(before > previous);
        previous = before;
        let cost = h.snapshot_costs();
        costs.push(cost);
        eprintln!(
            "{lines} lines, charged {before}, extra native {}, managed {}",
            cost.native_extra, cost.managed_copy
        );
        assert_eq!(unsafe { tc_set_limit(h.0, before + 200_000) }, 0);
        let rows = h.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "X");
        assert_eq!(rows[0].at.offset, 0);
        assert!(unsafe { tc_quota_bytes(h.0) } <= before + cost.native_extra);
        assert_eq!(unsafe { tc_set_limit(h.0, u64::MAX) }, 0);
        let ai = h.history();
        assert_eq!(
            ai.fragments.iter().filter(|row| row.text == "ab").count(),
            lines.min(127)
        );
        assert!(!ai.fragments.iter().any(|row| row.text == "X"));
        h.receive("\x1b[?47l");
        let normal = h.rows();
        assert_eq!(normal.iter().filter(|row| row.text == "ab").count(), lines);
    }
    assert!(costs.iter().all(|cost| *cost == costs[0]));
}

#[test]
fn alternate_clip_plan_survives_a_parked_page_and_a_refused_export() {
    let h = Handle::create(8, 6, 100, 0, false);
    let plan = |rows: &mut [u16], status| {
        let (mut count, mut width, mut last_id, mut bytes) = (0, 0, 0, 0);
        unsafe {
            assert_eq!(tc_snapshot_clip_plan(h.0, rows.as_mut_ptr(), rows.len() as u32,
                &mut count, &mut width, &mut last_id, &mut bytes), status);
        }
        (count, width, last_id, bytes)
    };
    // AXCY needs three runs (Y, C, A). The middle row has no previously
    // exported glyph. The last row fits in a single consecutive run.
    h.receive("\x1b[?47hABCD\x1b[3;1HABCD\x1b[1;2HX\x1b[4GY");
    h.snapshot();
    h.receive("\x1b[2;1HABCD");
    h.prepare_resize(4, 6).apply(0);
    h.receive("\x1b[?47lX");
    assert_eq!(plan(&mut [], 0), (0, 0, 0, 0));
    h.snapshot();
    h.receive("\x1b[?47h");
    let expected @ (count, width, last_id, bytes) = plan(&mut [], 0);
    // Cut ID limit, dictionary, two edges and two additional runs.
    assert_eq!((count, width, bytes), (2, 4, 608));
    let mut partial = [u16::MAX; 2];
    assert_eq!(plan(&mut partial[..1], 1), expected);
    assert_eq!(partial, [0, u16::MAX]);
    let cost = h.snapshot_costs();
    h.assert_snapshot_refused(cost.native_extra - 1);
    let mut rows = [u16::MAX; 2];
    assert_eq!(plan(&mut rows, 0), expected);
    assert_eq!(rows, [0, 2]);
    assert_eq!(unsafe { tc_set_limit(h.0, u64::MAX) }, 0);
    assert_eq!(h.snapshot().row_count, 3);
    // The middle row's D preceded the cut. X arrived later on the normal screen.
    let mut ids = [0; 4];
    assert_eq!(unsafe { tc_snapshot_element_ids(h.0, 1, ids.as_mut_ptr(), 4) }, 0);
    assert_eq!(last_id, ids[3]);
    assert_eq!(plan(&mut [], 0), (0, 0, 0, 0));
}

#[test]
fn visible_expansion_is_reserved_before_export_and_can_be_retried() {
    let h = Handle::create(80, 5, 4000, 0, false);
    assert_eq!(h.snapshot_costs().managed_copy, 256); // Only the managed snapshot header.
    assert!(h.rows().is_empty());
    h.receive("\x1b[?47h");
    assert_eq!(h.snapshot_costs().managed_copy, 256);
    assert!(h.rows().is_empty());
    let empty = h.snapshot_costs();
    let text = "界e\u{301}".repeat(26);
    h.receive(&text);
    let before = unsafe { tc_quota_bytes(h.0) };
    let cost = h.snapshot_costs();
    assert!(cost.native_extra > empty.native_extra);
    assert!(cost.managed_copy > empty.managed_copy);
    assert_eq!(h.exports(), 2);
    h.assert_snapshot_refused(cost.native_extra - 1);
    unsafe {
        assert_eq!(tc_set_limit(h.0, before + cost.native_extra), 0);
        assert_eq!(h.rows()[0].text, text);
        assert_eq!(h.exports(), 3);
        assert!(tc_quota_bytes(h.0) <= before + cost.native_extra);
        assert_eq!(tc_set_limit(h.0, u64::MAX), 0);
    }
    h.receive("\x1b[?47l");
    assert!(h.rows().is_empty());
    h.receive("\x1b[?47h");
    assert_eq!(h.rows()[0].text, text);
}

#[test]
fn styled_trailing_cells_do_not_increase_retained_snapshot_positions() {
    fn retained(columns: i32, rows: i32, erase: &str) -> u64 {
        let h = Handle::create(columns, rows, 100, 0, false);
        let mut line = String::from("\x1b[41m\x1b[2K界");
        if !erase.is_empty() {
            let column = columns - 1;
            line.push_str(&format!("\x1b[{column}Gx\x1b[{column}G\x1b[{erase}"));
        }
        h.receive(&line);
        for _ in 1..rows {
            h.receive(&format!("\r\n{line}"));
        }
        let before = unsafe { tc_quota_bytes(h.0) };
        let view = h.snapshot();
        assert_eq!(view.row_count, rows as u32);
        for row in unsafe { slice::from_raw_parts(view.rows, view.row_count as usize) } {
            assert_eq!(usize::from(row.cell_count), columns as usize);
            let cells = unsafe { slice::from_raw_parts(row.cells, row.cell_count as usize) };
            assert_ne!(cells[0].background, 0);
            assert_eq!(cells.last().unwrap().background, cells[0].background);
            assert_eq!(row.position_count, 1);
            let pos = unsafe { &*row.positions };
            assert_eq!((pos.column, pos.width), (0, 2));
            let text = unsafe { slice::from_raw_parts(row.text, row.text_length as usize) };
            assert_eq!(text, &['界' as u16]);
        }
        unsafe { tc_quota_bytes(h.0) - before }
    }

    for rows in [100, 1] {
        let baseline = retained(80, rows, "");
        assert_eq!(retained(1024, rows, ""), baseline);
        for erase in ["X", "K", "P"] {
            let narrow = retained(80, rows, erase);
            let wide = retained(1024, rows, erase);
            eprintln!("{rows} styled rows, CSI {erase}: baseline {baseline}, 80 columns {narrow}, 1024 columns {wide}");
            assert_eq!((narrow, wide), (baseline, baseline), "{rows} rows, CSI {erase}");
        }
    }
}

#[test]
fn dense_format_positions_fit_the_snapshot_on_either_screen() {
    // Includes two 96-byte RowView slots for the one-row export.
    const ALLOWANCE: u64 = 1_196_288;
    let marks = "\u{feff}".repeat(128);
    let expected: Vec<u16> = vec![marks.as_str(); 256].join(" ").encode_utf16().collect();
    assert_eq!(expected.len(), 33_023);
    let buffer_bytes =
        expected.len() as u64 * (size_of::<u16>() + size_of::<TextPosition>()) as u64;

    for alternate in [false, true] {
        let h = Handle::create(256, 5, 4000, 0, false);
        snapshot_inputs::dense_formats(alternate, |input| h.receive(input));
        let before = unsafe { tc_quota_bytes(h.0) };
        let cost = h.snapshot_costs();
        assert!(cost.native_extra <= ALLOWANCE);
        assert!(cost.managed_copy >= buffer_bytes + 256 + 264 + 24 + 24);
        // Even tightly packed text and positions cannot fit.
        assert_eq!(h.exports(), 0);
        h.assert_snapshot_refused(buffer_bytes - 1);
        unsafe {
            assert_eq!(tc_set_limit(h.0, before + ALLOWANCE), 0);
            let view = h.snapshot();
            assert_eq!(view.row_count, 1);
            let row = &*view.rows;
            let text = slice::from_raw_parts(row.text, row.text_length as usize);
            assert_eq!(text, expected);
            let positions = slice::from_raw_parts(row.positions, row.position_count as usize);
            assert_eq!(positions.len(), expected.len());
            for (index, position) in positions.iter().enumerate() {
                assert_eq!(
                    (position.start, position.end),
                    (index as u32, index as u32 + 1)
                );
                assert_eq!(position.column, (index / 129) as u16);
                assert_eq!(position.width, u16::from(index % 129 == 128));
            }
            assert_eq!(h.exports(), 1);
            let retained = tc_quota_bytes(h.0) - before;
            assert!((buffer_bytes..=cost.native_extra).contains(&retained));
            eprintln!(
                "alternate {alternate}, baseline {before}, native {}, managed {}, retained {retained}",
                cost.native_extra, cost.managed_copy
            );
        }
    }
}

#[test]
fn returning_to_normal_skips_the_hidden_alternate_rows() {
    let h = Handle::create(4, 2, 100, 0, false);
    h.receive("abc");
    let normal = h.snapshot_costs();
    h.receive("\x1b[?47he\u{301}ABCDEFGH");
    let alternate = h.rows();
    assert_eq!(alternate.len(), 2);
    assert_eq!(alternate[0].text, "DEFG");
    assert_eq!(alternate[0].at.offset, 0);
    assert_eq!(alternate[1].text, "H");
    assert_eq!(alternate[1].at, HistoryPoint { line: alternate[0].at.line, offset: 4 });
    h.receive("\x1b[?47l");
    assert_eq!(h.snapshot_costs(), normal);
    assert_eq!(h.rows()[0].text, "abc");
}

#[test]
fn inserting_columns_inside_a_wide_wrap_keeps_the_tab_and_surviving_line_positions() {
    let clear_first = "\x1b[1G\x1b[X";
    for (background, clear) in [("", ""), ("\x1b[44m", ""), ("", clear_first), ("\x1b[44m", clear_first)] {
        let h = Handle::create(3, 5, 100, 0, false);
        h.receive("界界界界界界界\x1b[4;3H  Z\x1b[2;2H");
        h.receive(&format!("{background}\x1b[3@\x1b[m{clear}\x1b[3;3H\x1b[L"));
        effects::assert_empty(&h.prepare_resize(4, 5).apply(0));
        h.receive("\x1b[2;2H界\x1b[1;3H\t");
        for width in [4, 2, 9, 4] {
            effects::assert_empty(&h.prepare_resize(width, 5).apply(0));
            h.assert_history_lines(&["界界界  界", "", "界界 "],
                format_args!("{background:?} {clear:?} at width {width}"));
        }
    }
}

#[test]
fn edits_reflow_and_eviction_preserve_both_wrapped_positions() {
    enum First {
        Snapshot,
        History,
        Reflow,
    }

    for first in [First::Snapshot, First::History, First::Reflow] {
        let h = Handle::create(4, 2, 100, 0, false);
        h.receive("e\u{301}ABCD");
        let line = h.rows()[0].at.line;
        let continuation = HistoryPoint { line, offset: 5 };
        let edited = SnapshotRow { text: "X".into(), at: continuation };
        let wrapped = |text: &str| Fragment {
            text: text.into(),
            at: continuation,
            stored: 4,
        };
        assert_eq!(h.history().fragments[1], wrapped("D"));
        h.receive("\x1b[1;4H\x1b[K\x1b[2;1HX");
        match first {
            First::Snapshot => assert_eq!(h.rows()[1], edited),
            First::History => assert_eq!(h.history().fragments[1], wrapped("X")),
            First::Reflow => {}
        }
        effects::assert_empty(&h.prepare_resize(5, 2).apply(0));
        assert_eq!(h.rows()[0], SnapshotRow {
            text: "e\u{301}AB X".into(),
            at: HistoryPoint { line, offset: 0 },
        });
        effects::assert_empty(&h.prepare_resize(4, 2).apply(0));
        assert_eq!(h.history().fragments[1], wrapped("X"));
        h.receive(&"\x1bE".repeat(99));
        let rows = h.history().fragments;
        assert_eq!(rows.len(), 100);
        assert_eq!(rows[0], wrapped("X"));
        assert_ne!(rows[1].at.line, line);
        assert_eq!((rows[1].at.offset, rows[1].stored), (0, 0));
        assert_eq!(h.rows()[0], edited);
        effects::assert_empty(&h.prepare_resize(6, 2).apply(0));
        assert_eq!(h.history().fragments[0], wrapped("X"));
    }
}

#[test]
fn page_cuts_respect_cluster_utf8_and_escaped_json_costs() {
    let h = Handle::create(16, 5, 100, 0, false);
    let text = "界e\u{301}\"\\🍀";
    h.receive(text);
    let all = h.history().view.range;
    let read = |range: Option<&HistoryRange>, at: Option<&HistoryPoint>, bytes, output| {
        h.page(range, at, bytes, output).unwrap()
    };
    // Fragment overhead, wide, combined, quote, backslash, surrogate pair.
    let json = 640 + 16 + 18 + 12 + 6 + 32;
    for range in [Some(&all), None] {
        assert_eq!(read(range, None, 12, json).fragments[0].text, text);
        let short = read(range, None, 12, json - 1);
        assert_eq!(short.fragments[0].text, "界e\u{301}\"\\");
        assert_eq!(short.view.next.offset, 5);
        let rest = read(Some(&all), Some(&short.view.next), 4, 672);
        assert_eq!(
            (rest.fragments[0].text.as_str(), rest.fragments[0].stored),
            ("🍀", 4)
        );
    }
    for (bytes, prefix, suffix, start, stored) in
        [(6, "界e\u{301}", "\"\\🍀", 3, 2), (5, "界", "\\🍀", 4, 3)]
    {
        let front = read(Some(&all), None, bytes, json);
        assert_eq!(front.fragments[0].text, prefix);
        let rest = read(Some(&all), Some(&front.view.next), 12, json);
        assert_eq!(format!("{prefix}{}", rest.fragments[0].text), text);
        let back = read(None, None, bytes, json);
        let last = &back.fragments[0];
        assert_eq!(
            (last.text.as_str(), last.at.offset, last.stored),
            (suffix, start, stored)
        );
        let mut earlier = back.view.earlier;
        let mut collected = suffix.to_string();
        loop {
            let chunk = read(Some(&earlier), None, bytes, json);
            assert!(chunk.view.range.start.offset < chunk.view.range.end.offset);
            collected.insert_str(0, &chunk.fragments[0].text);
            if chunk.view.range.start == all.start {
                break;
            }
            assert_eq!(chunk.view.earlier.end, chunk.view.range.start);
            earlier = chunk.view.earlier;
        }
        assert_eq!(collected, text);
        assert_eq!(h.search(suffix), [last.at]);
    }
    assert!(h.search("e").is_empty());
    assert!(h.search("\u{301}").is_empty());
}

#[test]
fn empty_wrapped_rows_do_not_hide_or_duplicate_a_cluster() {
    let h = Handle::create(8, 5, 100, 0, false);
    h.receive("\x1b[3g界\t");
    effects::assert_empty(&h.prepare_resize(2, 5).apply(0));
    assert!(h.rows().len() > 1);
    let all = h.history();
    for range in [Some(&all.view.range), None] {
        assert_eq!(h.page(range, None, 2, 65536).err(), Some(5));
        let page = h.page(range, None, 3, 65536).unwrap();
        assert_eq!(
            page.fragments
                .iter()
                .map(|f| f.text.as_str())
                .collect::<String>(),
            "界"
        );
    }
    assert_eq!(h.search("界"), [all.view.range.start]);
}

#[test]
fn search_overlap_counts_utf16_units_across_the_1024_row_window() {
    let h = Handle::create(4, 5, 2000, 0, false);
    let query = "界e\u{301}\"\\🍀";
    let offset = 4 * 1024 - 2;
    h.receive(&format!("{}{query}{query}", ".".repeat(offset)));
    let page = h.history();
    assert_eq!(verify(&h, &[page.view.range]), 0);
    let line = page.view.range.start.line;
    assert_eq!(
        h.search(query),
        [
            HistoryPoint {
                line,
                offset: offset as i64
            },
            HistoryPoint {
                line,
                offset: offset as i64 + 7
            }
        ]
    );
}
