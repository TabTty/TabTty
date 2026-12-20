#[path = "support/display.rs"]
mod display;
#[path = "support/handle.rs"]
mod handle;
use handle::Handle;
use std::{mem::MaybeUninit, ptr, slice};
use tabtty_terminal::*;

#[derive(Debug, PartialEq)]
struct Fragment {
    text: String,
    at: HistoryPoint,
    stored: i64,
}

struct Page {
    view: HistoryPageView,
    fragments: Vec<Fragment>,
}

impl Handle {
    fn receive(&self, input: &str) {
        let mut effects = MaybeUninit::uninit();
        assert_eq!(
            unsafe {
                tc_feed(
                    self.0,
                    0,
                    input.as_ptr(),
                    input.len() as u32,
                    0,
                    effects.as_mut_ptr(),
                )
            },
            0
        );
    }

    fn rows(&self) -> Vec<(String, i64, i64)> {
        let view = self.snapshot();
        if view.row_count == 0 {
            return Vec::new();
        }
        unsafe {
            slice::from_raw_parts(view.rows, view.row_count as usize)
                .iter()
                .map(|row| {
                    let text = slice::from_raw_parts(row.text, row.text_length as usize);
                    (
                        String::from_utf16(text).unwrap(),
                        row.logical_id,
                        row.logical_offset,
                    )
                })
                .collect()
        }
    }

    fn page(
        &self,
        range: Option<&HistoryRange>,
        start: Option<&HistoryPoint>,
        bytes: u32,
        budget: u32,
    ) -> Result<Page, i32> {
        let mut out = [const { MaybeUninit::uninit() }; 128];
        let mut view = HistoryPageView::default();
        unsafe {
            let status = tc_history_read(
                self.0,
                range.map_or(ptr::null(), ptr::from_ref),
                start.map_or(ptr::null(), ptr::from_ref),
                out.len() as u32,
                bytes,
                budget,
                out.as_mut_ptr(),
                &mut view,
            );
            if status != 0 {
                return Err(status);
            }
            let fragments = out[..view.count as usize]
                .iter()
                .map(|slot| {
                    let f = slot.assume_init_ref();
                    let text = slice::from_raw_parts(f.text, f.length as usize);
                    Fragment {
                        text: String::from_utf16(text).unwrap(),
                        at: f.position,
                        stored: f.cluster_offset,
                    }
                })
                .collect();
            Ok(Page { view, fragments })
        }
    }

    fn history(&self) -> Page {
        let mut count = 0;
        assert_eq!(
            unsafe { tc_history_prepare(self.0, 31, 37, 1, &mut count) },
            0
        );
        self.page(None, None, 262144, 384 * 1024).unwrap()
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
fn edits_reflow_and_eviction_preserve_both_wrapped_positions() {
    for first in ["snapshot", "history", "reflow"] {
        let h = Handle::create(4, 2, 100, 0, false);
        h.receive("e\u{301}ABCD");
        let line = h.rows()[0].1;
        let wrapped = |text: &str| Fragment {
            text: text.into(),
            at: HistoryPoint { line, offset: 5 },
            stored: 4,
        };
        assert_eq!(h.history().fragments[1], wrapped("D"));
        h.receive("\x1b[1;4H\x1b[K\x1b[2;1HX");
        match first {
            "snapshot" => assert_eq!(h.rows()[1], ("X".into(), line, 5)),
            "history" => assert_eq!(h.history().fragments[1], wrapped("X")),
            _ => {}
        }
        h.prepare_resize(5, 2).apply(0);
        assert_eq!(h.rows()[0], ("e\u{301}AB X".into(), line, 0));
        h.prepare_resize(4, 2).apply(0);
        assert_eq!(h.history().fragments[1], wrapped("X"));
        h.receive(&"\x1bE".repeat(99));
        let rows = h.history().fragments;
        assert_eq!(rows.len(), 100);
        assert_eq!(rows[0], wrapped("X"));
        assert_ne!(rows[1].at.line, line);
        assert_eq!((rows[1].at.offset, rows[1].stored), (0, 0));
        assert_eq!(h.rows()[0], ("X".into(), line, 5));
        h.prepare_resize(6, 2).apply(0);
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
    h.prepare_resize(2, 5).apply(0);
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
