#[path = "support/display.rs"]
mod display;
#[path = "support/effects.rs"]
pub mod effects;
#[path = "support/feed.rs"]
mod feed;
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
                    found.push(m.position);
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
            assert_eq!(row.cell_count, columns as u32);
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
    const ALLOWANCE: u64 = 1_196_272;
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
        assert!(cost.managed_copy >= buffer_bytes + 256 + 256 + 24 + 24);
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
    let line = h.history().view.range.start.line;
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
