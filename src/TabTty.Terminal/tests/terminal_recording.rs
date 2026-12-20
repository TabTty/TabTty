use std::{ffi::c_void, mem::MaybeUninit, ptr, slice};
use tabtty_terminal::*;

#[path = "support/feed.rs"]
mod feed;
#[path = "support/handle.rs"]
mod handle;
use handle::Handle;
#[path = "support/formats.rs"]
pub mod formats;
use formats::{ALL_FORMATS, RAW, RECORDING_MASKS, TERMINAL, TEXT};

#[path = "support/display.rs"]
mod display;

#[path = "support/recording.rs"]
mod recording;
use recording::Session;

#[test]
fn display_admission_cannot_request_reconstruction_of_text_from_rows() {
    unsafe {
        let owner = Handle::create(8, 2, 100, 0, false);
        let display = owner.0;
        for flags in [TEXT, TERMINAL | TEXT] {
            for operation in [0, 1] {
                let mut charge = 1;
                assert_eq!(tc_preflight(display, operation, 0, ptr::null(), 0, flags, &mut charge), 1);
                assert_eq!(charge, 0);
            }
        }
    }
}

#[test]
fn direct_display_rejects_text_before_consuming_input() {
    unsafe {
        for flags in [TEXT, TERMINAL | TEXT] {
            let owner = Handle::create(8, 2, 100, 0, false);
            let display = owner.0;
            let mut out = MaybeUninit::uninit();
            let input = b"X\x1b[6n\n";
            assert_eq!(tc_feed(display, 0, input.as_ptr(), input.len() as u32,
                flags, out.as_mut_ptr()), 1);
            let result = out.assume_init_ref();
            assert_eq!((result.terminal_length, result.reply_length, result.text_length), (0, 0, 0));
            assert_eq!(tc_part_begin(display, TERMINAL, 1), 0);
            check_selected(&owner.feed(0, b"A\n", TERMINAL), TERMINAL, b"", "A\n");
        }
    }
}

unsafe fn check_raw(display: *mut c_void, flags: u32, owner: u32) {
    let payload = [0x41, 0xe3, 0xff];
    let mut plan = ReceivePlan::default();
    // Raw delivery belongs to the receive even if display workspace is refused.
    for (workspace, status) in [(0, 2), (1, 0)] {
        let mut raw = [0; 3];
        assert_eq!(tc_receive_plan(display, 0, payload.as_ptr(), payload.len() as u32,
            flags & TERMINAL, raw.as_mut_ptr(), workspace, &mut plan), status);
        assert_eq!(plan.raw_interval, owner);
        assert_eq!(raw, if owner == 0 { [0; 3] } else { payload });
    }
}

#[test]
fn only_begin_can_enable_recording() {
    unsafe {
        let handle = Handle::create(80, 5, 100, 0, false);
        let display = handle.0;
        let mut screen = MaybeUninit::uninit();
        for owner in [3, 5] {
            for flags in [TERMINAL | TEXT, TERMINAL, TEXT] {
                assert_eq!(tc_feed(display, 0, b"A\n".as_ptr(), 2, flags,
                    screen.as_mut_ptr()), 1);
                assert_eq!((screen.assume_init_ref().terminal_length, screen.assume_init_ref().text_length), (0, 0));
                assert_eq!(tc_complete(display, flags, screen.as_mut_ptr()), 1);
            }
            for flags in [TERMINAL, TEXT] {
                let mut charge = 0;
                for operation in 0..=1 {
                    assert_eq!(tc_preflight(display, operation, 0, ptr::null(), 0, flags, &mut charge), 1);
                }
            }
            assert_eq!(tc_feed(display, 2, b"X".as_ptr(), 1, TERMINAL,
                screen.as_mut_ptr()), 1);
            assert_eq!(tc_part_end(display, TERMINAL | TEXT, owner - 2, owner - 1, 0,
                screen.as_mut_ptr()), PART_INACTIVE);
            check_selected(&handle.feed(0, b"X\r", 0), 0, b"", "");
            assert_eq!(tc_part_begin(display, TERMINAL | TEXT, owner), 0);
            assert_eq!(tc_part_begin(display, TEXT, owner), 1);
            check_selected(&handle.feed(0, b"B\r\n", TERMINAL), TERMINAL | TEXT, b"B\r\n", "B\r\n");
            assert_eq!(tc_part_end(display, TERMINAL | TEXT, owner, owner + 1, 0,
                screen.as_mut_ptr()), 0);
            check_selected(screen.assume_init_ref(), TERMINAL | TEXT, b"", "");
        }
    }
}

#[test]
fn text_cutoff_admits_capacity_growth_before_consuming_the_fragment() {
    let cutoff_growth = |formats| unsafe {
        let terminal = formats & TERMINAL;
        let owner = Handle::create(80, 5, 100, 0, false);
        let display = owner.0;
        assert_eq!(tc_part_begin(display, formats, 1), 0);
        let feed = |data: &[u8], text: &[u8]| {
            check_selected(&owner.feed(0, data, terminal), formats, text, "");
        };
        feed(b"\x1b[0;0;0;0;0;0;0m", b"!![[SGR:0;0;0;0;0;0;0]]!!");
        feed(b"A\x1b]", b"A");
        for chunk in vec![b'a'; 90_000].chunks(1024) { feed(chunk, b""); }
        let mut required = 0;
        assert_eq!(tc_part_end_required(display, formats, 1, &mut required), 0);
        let before = tc_quota_bytes(display);
        let end = |owner, status, expected: &str| {
            let mut screen = MaybeUninit::uninit();
            assert_eq!(tc_part_end(display, formats, owner, owner + 1, 0,
                screen.as_mut_ptr()), status);
            let effect = screen.assume_init();
            if status != 0 {
                assert_eq!((effect.terminal_length, effect.text_length), (0, 0));
                return (0, Vec::new());
            }
            Session::check_terminal(&effect, expected);
            let text = Session::text(&effect).to_vec();
            (effect.terminal_length, text)
        };
        assert_eq!(tc_set_limit(display, required - 1), 0);
        assert_eq!(end(1, 2, ""), (0, vec![]));
        assert_eq!(tc_quota_bytes(display), before);
        assert_eq!(tc_set_limit(display, required), 0);
        let (terminal_bytes, fragment) = end(1, 0, if terminal != 0 { "A" } else { "" });
        assert_eq!(terminal_bytes, 2 * terminal);
        if formats & TEXT != 0 {
            assert_eq!(fragment, [b"!![[FRG:hex=1B5D".as_slice(), &b"61".repeat(90_000), b"]]!!"].concat());
        } else {
            assert!(fragment.is_empty());
        }
        let published = fragment.len() as u64 + u64::from(terminal_bytes);
        assert!(tc_quota_bytes(display) + published <= required,
            "cutoff retained {} and published {published} against {required}", tc_quota_bytes(display));
        assert_eq!(end(1, PART_INACTIVE, ""), (0, vec![]));
        assert_eq!(tc_set_limit(display, u64::MAX), 0);
        assert_eq!(tc_part_begin(display, formats, 3), 0);
        // BEL terminates the OSC from the previous part. Only BEL is eligible.
        feed(b"\x07", b"!![[FRG:hex=07]]!!");
        assert_eq!(end(3, 0, ""), (0, vec![]));
        required - before
    };
    // Both output buffers survive until the caller can copy both tails.
    assert_eq!(cutoff_growth(TERMINAL | TEXT), cutoff_growth(TERMINAL) + cutoff_growth(TEXT));
}

#[test]
fn begin_and_end_reject_the_same_invalid_recording_identity() {
    unsafe {
        let owner = Handle::create(8, 2, 100, 0, false);
        let display = owner.0;
        for (formats, owner) in [(TERMINAL, 0), (0, 1), (4, 1), (ALL_FORMATS | 4, 1), (u32::MAX, 1)] {
            let mut peak = 1;
            let mut out = MaybeUninit::uninit();
            assert_eq!(tc_part_begin(display, formats, owner), 1);
            assert_eq!(tc_part_end_required(display, formats, owner, &mut peak), 1);
            assert_eq!(peak, 0);
            assert_eq!(tc_part_end(display, formats, owner, 2, 0, out.as_mut_ptr()), 1);
        }
        assert_eq!(tc_part_begin(display, ALL_FORMATS, 1), 0);
    }
}

#[track_caller]
unsafe fn check_selected(out: &Effects, formats: u32, text: &[u8], terminal: &str) {
    assert_eq!(Session::text(out), if formats & TEXT != 0 { text } else { &[] });
    Session::check_terminal(out, if formats & TERMINAL != 0 { terminal } else { "" });
}

#[test]
fn every_format_selection_shares_a_single_interval() {
    unsafe {
        for flags in RECORDING_MASKS {
            let owner = Handle::create(8, 2, 100, 0, false);
            let display = owner.0;
            if flags == 0 {
                assert_ne!(tc_part_begin(display, flags, 1), 0);
                check_raw(display, 0, 0);
                continue;
            }
            let end = |abort, expected| {
                let mut screen = MaybeUninit::uninit();
                assert_eq!(tc_part_end(display, flags, 1, 2, abort,
                    screen.as_mut_ptr()), expected);
                let effect = screen.assume_init();
                if expected == 0 {
                    check_selected(&effect, flags, b"!![[FRG:hex=21]]!!", "A!");
                } else {
                    assert_eq!((effect.terminal_length, effect.text_length), (0, 0));
                }
            };
            end(0, PART_INACTIVE);
            end(1, PART_INACTIVE);
            assert_eq!(tc_part_begin(display, flags, 1), 0);
            assert_eq!(tc_part_begin(display, flags, 1), 1);
            assert_ne!(tc_part_begin(display, RAW, 3), 0);
            check_raw(display, flags, u32::from(flags & RAW != 0));
            let screen = owner.feed(0, b"A!", flags & TERMINAL);
            check_selected(&screen, flags, b"A", "");
            end(0, 0);
            end(0, PART_INACTIVE);
            end(1, PART_INACTIVE);
        }
    }
}

#[test]
fn recording_end_preflight_rejects_stale_owners_and_skips_inactive_parts() {
    unsafe {
        for formats in RECORDING_MASKS.into_iter().filter(|&mask| mask != 0) {
            let owner = Handle::create(8, 4, 100, 0, false);
            let display = owner.0;
            let required = |mask, owner| {
                let mut peak = u64::MAX;
                let result = tc_part_end_required(display, mask, owner, &mut peak);
                (result, peak)
            };
            assert_eq!(required(formats, 0), (1, 0));
            assert_eq!(required(4, 1), (1, 0));
            assert_eq!(required(formats, 1), (PART_INACTIVE, 0));
            assert_eq!(tc_part_begin(display, formats, 1), 0);
            let mut screen = MaybeUninit::uninit();
            check_selected(&owner.feed(0, b"A!", formats & TERMINAL), formats, b"A", "");
            let (status, peak) = required(formats, 1);
            assert_eq!(status, 0);
            assert_eq!(peak == 0, formats == RAW);
            let mut unowned = u64::MAX;
            assert_eq!(tc_preflight(display, 2, 0, ptr::null(), 0, formats & TERMINAL, &mut unowned), 1);
            assert_eq!(unowned, 0);
            assert_eq!(tc_part_end(display, formats, 1, 2, 0, screen.as_mut_ptr()), 0);
            check_selected(screen.assume_init_ref(), formats, b"!![[FRG:hex=21]]!!", "A!");
            assert_eq!(required(formats, 1), (PART_INACTIVE, 0));
            assert_eq!(tc_part_begin(display, formats, 3), 0);
            assert_eq!(required(formats, 1), (1, 0));
            assert_eq!(required(if formats == TERMINAL { TEXT } else { TERMINAL }, 3), (1, 0));
            assert_eq!(tc_part_end(display, formats, 1, 2, 0, screen.as_mut_ptr()), 1);
            assert_eq!(tc_part_end(display, formats, 1, 2, 1, screen.as_mut_ptr()), 1);
            check_raw(display, formats, if formats & RAW != 0 { 3 } else { 0 });
            check_selected(&owner.feed(0, b"Z!", formats & TERMINAL), formats, b"Z", "");
            assert_eq!(tc_part_end(display, formats, 3, 4, 1, screen.as_mut_ptr()), 0);
            let aborted = screen.assume_init_ref();
            check_selected(aborted, formats, b"", "");
            assert_eq!(tc_part_end(display, formats, 3, 4, 1, screen.as_mut_ptr()), PART_INACTIVE);
            assert_eq!(required(formats, 3), (PART_INACTIVE, 0));
        }
    }
}

#[test]
fn only_applied_part_transitions_invalidate_a_prepared_resize() {
    unsafe {
        for formats in [RAW, ALL_FORMATS] {
            for abort in [0, 1] {
                let display = Handle::create(8, 2, 100, 0, false);
                let plan = display.prepare_resize(9, 2);
                assert_eq!(tc_part_begin(display.0, formats, 1), 0);
                plan.apply(1);

                let plan = display.prepare_resize(9, 2);
                let mut out = MaybeUninit::uninit();
                let mut required = 0;
                assert_eq!(tc_part_end_required(display.0, formats, 1, &mut required), 0);
                assert_eq!(tc_part_end(display.0, formats, 3, 4, abort, out.as_mut_ptr()), 1);
                plan.apply(0);

                let plan = display.prepare_resize(8, 2);
                assert_eq!(tc_part_end(display.0, formats, 1, 2, abort, out.as_mut_ptr()), 0);
                check_selected(out.assume_init_ref(), formats, b"", "");
                plan.apply(1);
            }
        }
    }
}

#[test]
fn direct_flags_cannot_change_the_selected_recording_formats() {
    unsafe {
        let owner = Handle::create(8, 2, 100, 0, false);
        let display = owner.0;
        assert_eq!(tc_part_begin(display, ALL_FORMATS, 1), 0);
        let mut out = MaybeUninit::uninit();
        for flags in [0, TEXT, TERMINAL | TEXT, RAW | TERMINAL, ALL_FORMATS] {
            let mut raw = [0; 1];
            let mut plan = ReceivePlan::default();
            assert_eq!(tc_receive_plan(display, 0, b"X".as_ptr(), 1, flags,
                raw.as_mut_ptr(), 1, &mut plan), 1);
            assert_eq!((plan.raw_interval, raw), (0, [0]));
            assert_eq!(tc_feed(display, 0, b"X".as_ptr(), 1, flags, out.as_mut_ptr()), 1);
            assert_eq!(tc_complete(display, flags, out.as_mut_ptr()), 1);
        }
        assert_eq!(tc_part_end(display, RAW | TERMINAL, 1, 2, 1, out.as_mut_ptr()), 1);
        check_selected(&owner.feed(0, b"A\n", TERMINAL), ALL_FORMATS, b"A\n", "A\n");
    }
}

#[test]
fn stale_cutoff_cannot_abort_the_resumed_part() {
    unsafe {
        let owner = Handle::create(80, 4, 100, 0, false);
        let display = owner.0;
        let mut screen = MaybeUninit::uninit();
        let mut end = |owner, cutoff, abort| {
            let status = tc_part_end(display, ALL_FORMATS, owner, cutoff, abort, screen.as_mut_ptr());
            if status == 0 { check_selected(screen.assume_init_ref(), ALL_FORMATS, b"", ""); }
            status
        };
        assert_eq!(tc_part_begin(display, ALL_FORMATS, 1), 0);
        assert_eq!(end(1, 2, 0), 0);
        assert_eq!(tc_part_begin(display, ALL_FORMATS, 3), 0);
        assert_eq!(end(1, 2, 1), 1);
        check_raw(display, RAW | TERMINAL, 3);
        assert_eq!(end(3, 4, 1), 0);
        assert_eq!(tc_part_begin(display, ALL_FORMATS, 5), 0);
    }
}

#[test]
fn failed_start_never_opens_raw_for_a_different_part() {
    unsafe {
        let owner = Handle::create(80, 4, 100, 0, false);
        let display = owner.0;
        assert_eq!(tc_part_begin(display, TEXT, 1), 0);
        assert_ne!(tc_part_begin(display, ALL_FORMATS, 3), 0);
        check_raw(display, 0, 0);
        let mut screen = MaybeUninit::uninit();
        assert_eq!(tc_part_end(display, TEXT, 1, 2, 1, screen.as_mut_ptr()), 0);
        check_selected(screen.assume_init_ref(), TEXT, b"", "");
        assert_eq!(tc_part_begin(display, ALL_FORMATS, 3), 0);
        assert_ne!(tc_part_begin(display, ALL_FORMATS, 4), 0);
        check_raw(display, RAW | TERMINAL, 3);
    }
}

#[test]
fn receive_delivers_original_bytes_and_only_the_active_interval() {
    unsafe {
        let session = Handle::create(80, 4, 100, 0, false);
        let mut screen = MaybeUninit::uninit();
        let mut output = [0u8; 2];
        let mut plan = ReceivePlan::default();
        for (interval, bytes) in [(1, [0x41, 0xe3]), (0, [0x81, 0x82]), (3, [0xff, 0xfe])] {
            if interval != 0 {
                assert_eq!(tc_part_begin(session.0, RAW, interval), 0);
            }
            output.fill(0);
            assert_eq!(tc_receive_plan(session.0, 0, bytes.as_ptr(), 2, 0,
                output.as_mut_ptr(), 1, &mut plan), 0);
            assert_eq!(plan.raw_interval, interval);
            assert_eq!(output, if interval == 0 { [0, 0] } else { bytes });
            check_selected(&session.feed(0, &bytes, 0), RAW, b"", "");
            if interval != 0 {
                assert_eq!(tc_part_end(session.0, RAW, interval, interval + 1, 0,
                    screen.as_mut_ptr()), 0);
                check_selected(screen.assume_init_ref(), RAW, b"", "");
            }
        }
    }
}

#[test]
fn raw_receipt_uses_the_open_interval_for_raw_only_and_combined_recordings() {
    unsafe {
        let session = Handle::create(80, 4, 100, 0, false);
        let mut screen = MaybeUninit::uninit();
        for (flags, part) in [(RAW, 1), (RAW | TERMINAL, 3), (RAW | TEXT, 5), (ALL_FORMATS, 7)] {
            check_raw(session.0, 0, 0);
            assert_eq!(tc_part_begin(session.0, flags, part), 0);
            assert_ne!(tc_part_begin(session.0, flags, part + 1), 0);
            check_raw(session.0, flags, part);
            assert_eq!(tc_part_end(session.0, flags, part, part + 1, 0,
                screen.as_mut_ptr()), 0);
            check_selected(screen.assume_init_ref(), flags, b"", "");
        }
        check_raw(session.0, 0, 0);
    }
}

impl Session {
    fn new() -> Self {
        Self::grid(80, 4)
    }

    fn grid(columns: i32, rows: i32) -> Self {
        let session = Self::retained(columns, rows, 100);
        session.threshold(0);
        session
    }

    fn retained(columns: i32, rows: i32, retained: i32) -> Self {
        Self::encoded(columns, rows, retained, 0, false)
    }

    fn encoded(columns: i32, rows: i32, retained: i32, page: u32, kana: bool) -> Self {
        Self::recording(Handle::create(columns, rows, retained, page, kana), TERMINAL)
    }

    fn receive(&self, input: &[u8], expected: &str) {
        // All of these fixture steps either emit nothing or trigger on their
        // final byte. Check the intermediate operation boundaries as well.
        if let Some((last, preceding)) = input.split_last() {
            for &byte in preceding { self.feed(TERMINAL, 0, &[byte], ""); }
            self.feed(TERMINAL, 0, &[*last], expected);
        } else {
            self.feed(TERMINAL, 0, input, expected);
        }
    }

    fn feed(&self, flags: u32, source: u32, input: &[u8], expected: &str) {
        unsafe { check_selected(&self.display.feed(source, input, flags), TERMINAL, b"", expected); }
    }

    fn resize(&self, columns: i32, rows: i32, expected: &str) {
        let effects = self.display.prepare_resize(columns, rows).apply(0);
        unsafe { check_selected(&effects, TERMINAL, b"", expected); }
    }

    fn threshold(&self, cells: u64) {
        unsafe { assert_eq!(tc_set_terminal_threshold(self.display.0, cells), 0); }
    }

    fn viewed_line(&self, latest: bool, offset: usize) -> String {
        let view = self.display.snapshot();
        unsafe {
            let rows = slice::from_raw_parts(view.rows, view.row_count as usize);
            let row = &rows[if latest { view.screen_start as usize + offset } else { offset }];
            String::from_utf16(slice::from_raw_parts(row.text, row.text_length as usize)).unwrap()
        }
    }
}

#[test]
fn logical_spacing_continues_from_history_onto_the_screen() {
    let s = Session::grid(16, 2);
    s.receive(b"AB\x1b[10CC", "");
    s.resize(3, 2, "");
    assert_eq!(s.viewed_line(false, 0), "AB ");
    s.stop("AB          C");
}

#[test]
fn wrapped_tab_keeps_its_interior_marks_when_complete_or_partially_erased() {
    for erase in [false, true] {
        let s = Session::grid(16, 6);
        s.receive("\t\x1b[3G\u{feff}\x1b[6G\u{feff}".as_bytes(), "");
        if erase { s.receive(b"\x1b[7G\x1b[2X", ""); }
        s.resize(3, 6, "");
        s.stop(if erase { "  \u{feff}   \u{feff} " } else { "\t\u{feff}\u{feff}" });
        s.resume();
        s.receive(b"\n", "\n");
    }
}

#[test]
fn inserted_rows_separate_edits_with_or_without_a_snapshot() {
    for height in [6, 4, 2] {
        for read_screen in [false, true] {
            let s = Session::grid(4, 6);
            s.receive(b"AAAABBBBCCCC\r\n", "AAAABBBBCCCC\r\n");
            s.receive(b"\x1b[2;1H\x1b[L\x1b[Hx\x1b[4;1Hz", "");
            if height != 6 { s.resize(4, height, ""); }
            if read_screen {
                assert_eq!(s.viewed_line(false, 0), "xAAA");
                assert_eq!(s.viewed_line(false, 1), "");
                assert_eq!(s.viewed_line(false, 3), "zCCC");
            }
            s.stop("x\r\nz");
        }
    }
}

#[test]
fn recording_scope_uses_the_shared_grid_while_views_read_other_rows() {
    // T55. Fill retention and first submit the old row that a scrolled pane reads.
    for latest in [true, false] {
        let s = Session::retained(80, 24, 5000);
        s.threshold(1000);
        s.receive(b"old\r\n", "old\r\n");
        for _ in 2..5000 { s.receive(b"\x1bE", ""); }
        s.receive(b"\x1b[1;2rA\x1b[2;1HBBBBBBBBB\x1b[H", "");
        assert_eq!(s.viewed_line(latest, 0), if latest { "A" } else { "old" });
        s.receive(b"\x1b[S", "A\r\nBBBBBBBBB");
        s.stop("");
    }
    // T57. Hidden tabs do not request a snapshot.
    for latest in [Some(true), Some(false), None] {
        let s = Session::retained(80, 99, 100);
        s.threshold(0);
        s.receive(b"A\x1bE\x1bEB", "");
        for _ in 3..100 { s.receive(b"\x1bE", ""); }
        if let Some(latest) = latest {
            assert_eq!(s.viewed_line(latest, usize::from(latest)), if latest { "B" } else { "A" });
        }
        s.receive(b"\x1bE", "A");
        s.stop("\r\nB");
    }
    // S10. The short bottom pane can see BC but not A.
    for view in 0..3 {
        let s = Session::retained(80, 24, 5000);
        s.threshold(3);
        s.receive(b"old\r\n", "old\r\n");
        for _ in 1..24 { s.receive(b"\x1bE", ""); }
        s.receive(b"\x1b[HA\x1b[24;1HBC", "");
        let (latest, offset, row) = [(true, 0, "A"), (true, 23, "BC"), (false, 0, "old")][view];
        assert_eq!(s.viewed_line(latest, offset), row);
        s.receive(b"D", "A\r\nBCD");
        s.stop("");
    }
}

#[test]
fn a_placement_edit_rechecks_deferred_cells_without_another_write() {
    let s = Session::grid(80, 2);
    s.threshold(3);
    s.receive("\r\u{feff}\x1bE\x1bEABC".as_bytes(), "");
    s.receive(b"D", "\u{feff}");
    s.receive(b"\x1b[2G", "");
    s.receive(b"\x1b[@", "\r\nA BCD");
    s.stop("");
}

#[test]
fn reflow_preserves_the_spelling_of_a_tab_split_across_rows() {
    let s = Session::grid(16, 4);
    s.receive(b"A\tB", "");
    s.resize(4, 4, "");
    s.stop("A\tB");
}

#[test]
#[cfg(windows)]
fn codec_operations_break_crlf_inside_or_between_reads() {
    for (page, kana, middle) in [
        (932, true, &b"\x0e"[..]), (932, true, b"\x0f"),
        (50220, true, b"\x0e"), (50220, true, b"\x0f"),
        (50220, false, b"\x1b$B"), (50220, true, b"\x1b$B"),
    ] {
        let input = [&b"\r"[..], middle, b"\n"].concat();
        for split in 0..input.len() {
            let s = Session::encoded(80, 4, 100, page, kana);
            if split != 0 { s.feed(TERMINAL, 0, &input[..split], ""); }
            s.feed(TERMINAL, 0, &input[split..], "\n");
            s.stop("");
        }
    }
}

#[test]
fn pending_input_breaks_crlf_before_another_source_runs() {
    for &(page, prefix, completion, expected) in &[
        (0, &b"\r\xc3"[..], &b"\xa9"[..], "é"),
        #[cfg(windows)]
        (932, b"\r\x82", b"\xa0", "あ"),
        #[cfg(windows)]
        (50220, b"\r\x1b(", b"Bq", "q"),
    ] {
        for split in 0..prefix.len() {
            let s = Session::encoded(80, 4, 100, page, false);
            if split != 0 { s.feed(TERMINAL, 0, &prefix[..split], ""); }
            s.feed(TERMINAL, 0, &prefix[split..], "");
            s.feed(TERMINAL, 1, b"\n", "\n");
            s.feed(TERMINAL, 0, completion, "");
            s.stop(expected);
        }
    }
}

#[test]
fn only_adjacent_bytes_in_the_same_recording_part_form_crlf() {
    let s = Session::new();
    s.feed(TERMINAL, 0, b"\r\n\n\r", "\r\n\n");
    s.feed(TERMINAL, 2, b"\n\r", "\r\n");
    s.feed(TERMINAL, 1, b"\n", "\r\n");
    s.feed(TERMINAL, 0, b"\r", "");
    s.stop("");
    s.resume();
    s.feed(TERMINAL, 0, b"\n", "\n");
    s.stop("");
}

#[test]
fn carriage_return_inside_an_ignored_string_is_not_a_display_control() {
    let s = Session::new();
    s.feed(TERMINAL, 0, b"\x1b]title\r", "");
    s.feed(TERMINAL, 1, b"\n", "\n");
    s.feed(TERMINAL, 0, b"\x07", "");
    s.stop("");
}

#[test]
fn crlf_pair_follows_the_display_input_order_across_sources() {
    let s = Session::new();
    s.receive(b"\r", "");
    s.feed(TERMINAL, 1, b"X", "");
    s.receive(b"\n", "X\n");
    s.receive(b"\r", "");
    s.feed(TERMINAL, 1, b"\n", "\r\n");
    s.stop("");
}

#[test]
fn hard_reset_exits_the_alternate_page_while_recording() {
    let s = Session::new();
    s.receive(b"\x1b[?1049h", "");
    s.receive(b"done", "");
    s.receive(b"\x1bc", "done");
    s.stop("");
}

#[test]
fn reflow_retires_unwritten_prefix_and_drains_surviving_history() {
    let session = Session::grid(8, 100);
    session.threshold(0);
    session.receive(b"ABCDEFGH\x1b[2;1HH\x1b[100;1HQ", "");
    session.resize(4, 2, "ABCDEFGH\r\nH");
    session.stop("\r\nQ");
}

#[test]
fn s17_outside_zero_width_mark_selects_only_history() {
    for right_edge_tab in [false, true] {
        let session = Session::grid(80, 2);
        unsafe { assert_eq!(tc_set_terminal_threshold(session.display.0, 3), 0); }
        session.receive(b"\r", "");
        session.receive("\u{feff}".as_bytes(), "");
        session.receive(b"\x1bE", "");
        session.receive(b"\x1bE", "");
        session.receive(b"ABC", "");
        session.receive(b"D", "\u{feff}");
        if right_edge_tab { session.receive(b"\x1b[80G\t", ""); }
        session.receive(b"\x1b[2G", "");
        session.receive(b"X", "\r\nAXCD");
        session.stop("");
    }
}

#[test]
fn tab_occupancy_survives_until_its_span_is_edited() {
    let session = Session::new();
    session.receive(b"A\tB", "");
    session.receive(b"\n", "A\tB\n");
    let session = Session::new();
    session.receive(b"A\tB", "");
    session.receive(b"\x1b[4GX", "");
    session.receive(b"\n", "A  X    B\n");
}

#[test]
fn s20_retirement_and_threshold_emit_the_union_once() {
    let session = Session::grid(4, 100);
    unsafe { assert_eq!(tc_set_terminal_threshold(session.display.0, 4), 0); }
    session.receive(b"\x1b[100;1Hxxx", "");
    session.receive(b"\x1b[H\n", "xxx\n");
    session.receive(b"\x1b[H", "");
    session.receive(b"A", "");
    session.receive(b"\x1bE", "");
    session.receive(b"H", "");
    for _ in 1..98 { session.receive(b"\x1bE", ""); }
    session.receive(b"B", "");
    session.receive(b"\x1bE", "");
    session.receive(b"\x1b[4GC", "");
    session.resize(4, 2, "");
    session.receive("界".as_bytes(), "A\r\nH\r\nB");
    session.stop("\r\nC界");
}

#[test]
fn s20_keeps_an_internal_gap_across_the_two_capture_scopes() {
    let s = Session::grid(4, 100);
    s.receive(b"\x1b[98;1H12345\n", "12345\n");
    s.threshold(4);
    s.receive(b"\x1b[HA\x1b[98;1H\x1b[4XH\x1b[99;1HB\x1b[100;4HC", "");
    s.resize(4, 2, "");
    assert_eq!(s.viewed_line(false, 97), "H   ");
    assert_eq!(s.viewed_line(true, 0), "B");
    s.receive("界".as_bytes(), "A\r\nH   B");
    s.stop("\r\nC界");
}

#[test]
fn s23_retires_an_intact_tab_once_at_either_threshold() {
    for marked in [false, true] {
        for threshold in [6, 7] {
            let s = Session::grid(9, 99);
            s.threshold(threshold);
            s.receive(b"\x1b[4G\t", "");
            if marked { s.receive("\x1b[6G\u{feff}".as_bytes(), ""); }
            s.resize(4, 100, "");
            s.receive(b"\x1b[100;4HC", "");
            s.resize(4, 99, "");
            s.receive("界".as_bytes(), if marked { "\t\u{feff}" } else { "\t" });
            s.stop("\r\nC界");
        }
    }
}

#[test]
fn s23_erasure_before_retirement_and_overwrite_after_retirement() {
    for erase_before in [false, true] {
        let s = Session::grid(9, 99);
        s.threshold(7);
        s.receive(b"\x1b[4G\t", "");
        s.resize(4, 100, "");
        if erase_before { s.receive(b"\x1b[2;4H\x1b[X", ""); }
        s.receive(b"\x1b[100;4HC", "");
        s.resize(4, 99, "");
        s.receive("界".as_bytes(), if erase_before { " " } else { "\t" });
        if erase_before {
            s.stop("   \r\nC界");
        } else {
            // Return the surviving four tab cells to the screen and edit one.
            s.resize(4, 100, "");
            assert_eq!(s.viewed_line(true, 0), "    ");
            s.receive(b"\x1b[1;2HX", "");
            assert_eq!(s.viewed_line(true, 0), " X  ");
            s.stop("X\r\nC界");
        }
    }
}

#[test]
fn resize_retires_the_whole_tab_whether_or_not_the_threshold_selects_cd() {
    for threshold in [4, 6] {
        let s = Session::grid(9, 100);
        s.threshold(threshold);
        s.receive("\r\u{feff}".as_bytes(), "");
        s.receive(b"\x1b[100;4HCD", "");
        s.resize(9, 99, "");
        s.receive(b"\x1b[1;4H\t", "\u{feff}");
        // Reflow retires the first tab cell. Four tab cells and CD survive.
        s.resize(4, 100, if threshold == 4 { "\r\n\t\r\nCD" } else { "\r\n\t" });
        s.stop(if threshold == 4 { "" } else { "\r\nCD" });
    }
}

#[test]
fn retiring_only_a_middle_fragment_captures_both_ends_of_the_intact_tab() {
    let s = Session::grid(9, 8);
    s.receive(b"H\x1b[3;1H\t\x1b[8;1HZ", "");
    s.resize(2, 9, "");
    // H is in history. The tab covers four two-column screen rows.
    s.receive(b"\x1b[2;3r\x1b[S", "H\r\n\t");
    s.stop("\r\nZ");
}

#[test]
fn margin_wrap_emits_the_new_threshold_item_before_the_retirement_suffix() {
    let s = Session::grid(4, 5);
    s.threshold(4);
    s.receive(b"\x1b[2;3r\x1b[2;1HA\x1b[4;1HZ\x1b[3;1HH\x1b[4GC", "");
    s.receive("界".as_bytes(), "A\r\nH  C界\r\nZ");
    s.stop("");
}

#[test]
fn empty_erases_leave_an_over_threshold_body_editable() {
    for erase in [b"\x1b[X".as_slice(), b"\x1b[K", b"\x1b[J", b"\x1b[1;1H\x1b[X"] {
        let s = Session::grid(80, 2);
        s.threshold(3);
        s.receive("\r\u{feff}\x1bE\x1bEABC".as_bytes(), "");
        s.receive(b"D", "\u{feff}");
        s.receive(erase, "");
        s.receive(b"\x1b[2;2HX", "\r\nAXCD");
        s.stop("");
    }
}

#[test]
fn rep_and_direct_writes_leave_the_same_two_cells_pending() {
    for repeat in [true, false] {
        let s = Session::grid(2, 3);
        s.threshold(2);
        s.receive(b"\x1b[1;2rA\x1b[2;2HC", "");
        if repeat { s.receive(b"\x1b[2b", "A\r\nC"); }
        else { s.receive(b"C", "A\r\nC"); s.receive(b"C", ""); }
        s.receive(b"\r\x1b[2K", "");
        s.stop("");
    }
}

#[test]
fn margin_retirement_uses_the_pre_scroll_soft_wraps() {
    for threshold in [0, 99, 10240] {
        let s = Session::grid(2, 4);
        s.threshold(threshold);
        s.receive(b"ABCDEFGH\x1b[1;2r\x1b[2;2HD", "");
        s.receive("界".as_bytes(), "ABCDEFGH");
        s.stop("界");
    }
}

#[test]
fn changing_unused_columns_does_not_submit_deferred_text() {
    for columns in [79, 81] {
        let s = Session::grid(80, 2);
        s.threshold(3);
        s.receive("\r\u{feff}\x1bE\x1bEABC".as_bytes(), "");
        s.receive(b"D", "\u{feff}");
        s.resize(columns, 2, "");
        s.receive(b"\x1b[2GX", "\r\nAXCD");
        s.stop("");
    }
    // Reflow ABCD, and independently move the history boundary by changing
    // only the height. Both operations change the placement of the body.
    for (columns, rows, resize_body, stop_body) in [
        (3, 2, "\r\nABCD", ""), (80, 3, "\r\nABCD", ""), (2, 1, "\r\nAB", "CD"),
    ] {
        let s = Session::grid(80, 2);
        s.threshold(3);
        s.receive("\r\u{feff}\x1bE\x1bEABC".as_bytes(), "");
        s.receive(b"D", "\u{feff}");
        s.resize(columns, rows, resize_body);
        s.stop(stop_body);
    }
}

#[test]
fn repeated_format_marks_recheck_the_threshold_on_each_write() {
    let mark = "\u{feff}".as_bytes();
    for (first, second) in [(b"\x1b[2b".as_slice(), None),
        (b"\x1b[b", Some(b"\x1b[b".as_slice())), (mark, Some(mark))] {
        let s = Session::grid(80, 2);
        s.threshold(3);
        s.feed(TERMINAL, 1, "\r\u{feff}".as_bytes(), "");
        s.receive(b"\x1bE\x1bEABCD", "\u{feff}");
        s.feed(TERMINAL, 1, first, "\r\nABCD\u{feff}");
        if let Some(second) = second { s.feed(TERMINAL, 1, second, ""); }
        s.receive(b"\x1b[X", "");
        s.stop("");
    }
}

#[test]
fn retiring_a_margin_keeps_the_gap_to_a_new_wide_wrap() {
    for width in [4, 5, 8] {
        let s = Session::grid(width, 5);
        s.threshold(4);
        s.receive(b"\x1b[1;2rA\x1b[2;1HH\x1b[4;1HYZ", "");
        s.receive(format!("\x1b[2;{width}H界").as_bytes(),
            &format!("A\r\nH{}界\r\nYZ", " ".repeat(width as usize - 2)));
        s.stop("");
    }
}

#[test]
fn alternate_tab_keeps_its_spelling_after_clipping_but_not_erasure() {
    for (columns, erase, expected) in [(4, false, "A\t"), (8, false, "A\t"), (12, true, "A   ")] {
        let s = Session::grid(12, 3);
        s.receive(b"\x1b[?1049hA\tB", "");
        if erase { s.receive(b"\x1b[5G\x1b[K", ""); }
        s.resize(columns, 3, "");
        s.receive(b"\x1b[?1049l", expected);
        s.stop("");
    }
    let s = Session::grid(12, 3);
    s.receive(b"\x1b[?1049hA\tB", "");
    s.resize(4, 3, "");
    s.resize(12, 3, "");
    s.receive(b"\x1b[5GX", "");
    s.receive(b"\x1b[?1049l", "A   X   ");
    s.stop("");
}

#[test]
fn editing_a_clipped_alternate_tab_discards_its_hidden_columns() {
    let s = Session::grid(12, 3);
    s.receive(b"\x1b[?1049hA\tB", "");
    s.resize(4, 3, "");
    s.receive(b"\x1b[3GX", "");
    s.resize(12, 3, "");
    s.receive(b"\x1b[?1049l", "A X ");
    s.stop("");
}

#[test]
fn resize_rechecks_current_allowance_before_retiring_pending_content() {
    let s = Session::retained(160, 24, 600);
    s.threshold(0);
    for chunk in vec![b'A'; 48_960].chunks(1024) { s.feed(TERMINAL, 0, chunk, ""); }
    unsafe {
        let handle = s.display.0;
        let state = || {
            let mut out = MaybeUninit::uninit();
            assert_eq!(tc_screen_state(handle, out.as_mut_ptr()), 0);
            let view = out.assume_init();
            (view.columns, view.rows, view.layout_epoch, view.revision)
        };
        let before = state();
        let live = tc_quota_bytes(handle);
        let mut required = 0;
        assert_eq!(tc_resize_required(handle, 80, 4, &mut required), 0);
        for allowance in [live, required - 1, required] {
            assert_eq!(tc_set_limit(handle, required), 0);
            let plan = s.display.prepare_resize(80, 4);
            assert_eq!(tc_set_limit(handle, allowance), 0);
            let effects = plan.apply(if allowance < required { 5 } else { 0 });
            if allowance < required {
                assert_eq!(effects.terminal_length, 0);
                assert_eq!(state(), before);
                assert_eq!(tc_quota_bytes(handle), live);
            } else {
                check_selected(&effects, TERMINAL, b"", &"A".repeat(48_640));
                assert_eq!((state().0, state().1), (80, 4));
            }
        }
        assert_eq!(tc_set_limit(handle, u64::MAX), 0);
    }
    s.stop(&"A".repeat(320));
}

#[test]
fn a_threshold_change_invalidates_pending_resize_delivery() {
    let s = Session::grid(80, 4);
    s.receive(b"ABC", "");
    let plan = s.display.prepare_resize(80, 5);
    s.threshold(2);
    assert_eq!(plan.apply(1).terminal_length, 0);
    s.resize(80, 5, "ABC");
    s.stop("");
}

#[test]
fn height_resize_reserves_the_deferred_terminal_output_before_apply() {
    let s = Session::retained(80, 24, 1000);
    s.threshold(511);
    let body = format!("{}B", "A".repeat(511));
    let setup = format!("\r\u{feff}{}{body}", "\x1bE".repeat(24));
    s.feed(TERMINAL, 0, setup.as_bytes(), "\u{feff}");
    unsafe {
        let mut required = 0;
        assert_eq!(tc_resize_required(s.display.0, 80, 25, &mut required), 0);
        assert_eq!(tc_set_limit(s.display.0, required - 1), 0);
        let mut plan = ptr::null_mut();
        assert_eq!(tc_resize_prepare(s.display.0, 80, 25, &mut plan), 5);
        assert!(plan.is_null());
        assert_eq!(tc_set_limit(s.display.0, required), 0);
        s.resize(80, 25, &format!("\r\n{body}"));
        assert!(tc_quota_bytes(s.display.0) <= required);
        assert_eq!(tc_set_limit(s.display.0, u64::MAX), 0);
    }
    s.stop("");
}

#[test]
fn dch_shifts_the_visible_part_of_a_clipped_tab_as_spaces() {
    for restore in [false, true] {
        for exit in [false, true] {
            let s = Session::grid(12, 3);
            s.receive(b"\x1b[?1049hA\tB", "");
            s.resize(4, 3, "");
            s.receive(b"\x1b[1G\x1b[P\x1b[4GX", "");
            if restore { s.resize(12, 3, ""); }
            if exit { s.receive(b"\x1b[?1049l", "   X"); s.stop(""); }
            else { s.stop("   X"); }
        }
    }
}

#[test]
fn wide_wrap_uses_the_current_gap_after_erasing_an_old_wrap() {
    for width in [2, 4, 5, 8] {
        for old_wrap in [false, true] {
            for retiring_a in [false, true] {
                let s = Session::grid(width, 3);
                s.threshold(2);
                if old_wrap { s.receive(format!("\x1b[2;{width}Hqr\x1b[H\n").as_bytes(), "qr\n"); }
                s.receive(b"\x1b[1;2r", "");
                if retiring_a { s.receive(b"A", ""); }
                s.receive(b"\x1b[2;1H\x1b[2KH", "");
                let prefix = if retiring_a { "A\r\n" } else { "" };
                s.receive(format!("\x1b[2;{width}H界").as_bytes(),
                    &format!("{prefix}H{}界", " ".repeat(width as usize - 2)));
                s.stop("");
            }
        }
    }
}

#[test]
fn alternate_height_resize_keeps_the_pending_wrap_and_combining_target() {
    for rows in [2, 4] {
        let s = Session::grid(2, 3);
        s.receive(b"\x1b[?1049hAB", "");
        s.resize(2, rows, "");
        s.receive(b"CD", "");
        s.stop("ABCD");

        let s = Session::grid(2, 3);
        s.receive(b"\x1b[?1049he", "");
        s.resize(2, rows, "");
        s.receive("\u{301}\x1b[1G\x1b[X".as_bytes(), "");
        s.stop("");
    }
}

#[test]
fn alternate_resize_keeps_the_grapheme_at_an_unchanged_cursor() {
    for (base, mark) in [("e", "\u{301}"), ("は", "\u{3099}")] {
        for (before, after) in [(3, 4), (4, 3)] {
            for exit in [false, true] {
                let s = Session::grid(before, 3);
                s.receive(b"\x1b[?1049h", "");
                s.receive(base.as_bytes(), "");
                s.resize(after, 3, "");
                s.receive(mark.as_bytes(), "");
                assert_eq!(s.viewed_line(true, 0), format!("{base}{mark}"));
                s.receive(b"\x1b[1G\x1b[X", "");
                if exit { s.receive(b"\x1b[?1049l", ""); }
                s.stop("");
            }
        }
    }
}

#[test]
fn alternate_resize_drops_a_clipped_base_or_a_cursor_over_the_old_margin_glyph() {
    let s = Session::grid(2, 3);
    s.receive(b"\x1b[?1049hAB", "");
    s.resize(3, 3, "");
    s.receive("\u{301}".as_bytes(), "");
    s.receive(b"\x1b[1G\x1b[X", "");
    s.stop("\u{301}");

    let s = Session::grid(3, 3);
    s.receive("\x1b[?1049h\x1b[2Gは".as_bytes(), "");
    s.resize(2, 3, "");
    s.receive("\u{3099}".as_bytes(), "");
    s.stop("\u{3099}");
}

#[test]
fn alternate_width_round_trip_keeps_the_rows_independent() {
    for exit in [false, true] {
        let s = Session::grid(2, 3);
        s.receive(b"\x1b[?1049hABCD", "");
        s.resize(3, 3, "");
        s.resize(2, 3, "");
        if exit { s.receive(b"\x1b[?1049l", "AB\r\nCD"); s.stop(""); }
        else { s.stop("AB\r\nCD"); }
    }
}

#[test]
fn column_shifts_recheck_deferred_text_when_its_placement_changes() {
    for (columns, rows, setup, inserted) in [
        (80, 2, "\r\u{feff}\x1bE\x1bEA\x1b[CBC", "\r\nA  BCD"),
        (8, 3, "\r\u{feff}\x1b[3;1H\x1bE\x1b[2;7HABC\x1b[C", "\r\nABC  D"),
    ] {
        for (shift, expected) in [(b"\x1b[P".as_slice(), "\r\nABCD"), (b"\x1b[@", inserted)] {
            let s = Session::grid(columns, rows);
            s.threshold(3);
            s.receive(setup.as_bytes(), "");
            s.receive(b"D", "\u{feff}");
            s.feed(TERMINAL, 0, &shift.repeat(300), "");
            s.receive(b"\x1b[2G", "");
            s.receive(shift, expected);
            s.stop("");
        }
    }
}

#[test]
fn alternate_height_resize_keeps_surviving_row_boundaries() {
    for rows in [2, 4] {
        for (body, expected) in [(b"ABCD".as_slice(), "ABCD"), (b"AB\x1b[2;1HCD", "AB\r\nCD")] {
            for exit in [false, true] {
                let s = Session::grid(2, 3);
                s.receive(b"\x1b[?1049h", "");
                s.receive(body, "");
                s.resize(2, rows, "");
                if exit { s.receive(b"\x1b[?1049l", expected); s.stop(""); }
                else { s.stop(expected); }
            }
        }
    }
}

#[test]
fn a_threshold_selected_insert_preserves_the_retirement_suffix_join() {
    let s = Session::grid(2, 4);
    s.threshold(7);
    s.receive(b"ABCDEFG\x1b[1;2H\x1b[X\x1b[4;2HH", "");
    s.receive(b"\x1b[1;2r\x1b[2;2HD", "");
    s.receive("界".as_bytes(), "A CD界EFGH");
    s.stop("");
}

#[test]
fn margin_retirement_keeps_gaps_across_unselected_rows() {
    for (height, scroll) in [(6, b"\x1b[3;4r\x1b[S"), (5, b"\x1b[2;3r\x1b[S")] {
        for saved in [false, true] {
            for retire in [false, true] {
                let s = Session::grid(10, 4);
                if saved { s.receive(b"\x1b[4GW\n", "W\n"); }
                s.receive(b"\x1b[HH\x1b[8GB\x1b[4;1HZ", "");
                s.resize(2, height, "");
                let body = if saved { "H     B" } else { "H      B" };
                if retire {
                    s.receive(scroll, body);
                    s.stop("\r\nZ");
                } else {
                    s.stop(&format!("{body}\r\nZ"));
                }
            }
        }
    }
}

#[test]
fn retiring_a_tab_keeps_the_gap_to_a_threshold_selected_glyph() {
    for gap in 1..=3 {
        for lf in [false, true] {
            let s = Session::grid(16, 99);
            s.threshold(4);
            s.receive(format!("\x1b[7G\t\x1b[{}GY", 9 + gap).as_bytes(), "");
            s.resize(7, 100, "");
            s.receive(b"\x1b[100;7HC", "");
            s.resize(7, 99, "");
            let body = format!("\t{}Y", " ".repeat(gap));
            if lf {
                s.receive(b"\n", &format!("{body}\r\nC\n"));
                s.stop("");
            } else {
                s.receive("界".as_bytes(), &body);
                s.stop("\r\nC界");
            }
        }
    }
}

#[test]
fn threshold_counts_occupied_unwritten_cells_after_each_write() {
    let session = Session::new();
    unsafe { assert_eq!(tc_set_terminal_threshold(session.display.0, 3), 0); }
    session.receive(b"ABC", "");
    session.receive(b"\rAX", "");
    session.receive(b"\x1b[1;4HD", "AXCD");
    session.stop("");
}

#[test]
fn alternate_exit_captures_the_current_screen_between_normal_bodies() {
    let session = Session::new();
    session.receive(b"A", "");
    session.receive(b"\x1b[?1049h", "A");
    session.receive(b"10%\r50%\rdone", "");
    session.receive(b"\x1b[?1049l", "\r\ndone");
    session.receive(b"B", "");
    session.stop("\r\nB");
}

#[test]
fn t11_stop_drains_unwritten_text_after_standalone_cr() {
    let session = Session::new();
    session.receive(b"ABC\r", "");
    session.stop("ABC");
}

#[test]
fn normal_edits_preserve_the_unwritten_cells_and_received_line_endings() {
    // T02–T07, T09–T10. CRLF saves the complete setup body, CUP edits the saved row.
    for (saved, edit, expected) in [
        ("KY", "\x1b[1;3H\x08X\x08Y", "Y"),
        ("ABC", "\x1b[1;2HX", "X"),
        ("ABC", "\x1b[1;2H\x1b[P", ""),
        ("ABC", "\x1b[1;2HB", "B"),
        ("ABCDE", "\x1b[1;2HX\x1b[1;4HY", "XY"),
        ("ABCDE", "\x1b[1;2HX Y", "X Y"),
        ("結果:10", "\x1b[1;6H20", "20"),
        ("結果:10", "\x1b[H\x1b[2K結果:20", "結果:20"),
    ] {
        let s = Session::new();
        s.receive(saved.as_bytes(), "");
        s.receive(b"\r\n", &format!("{saved}\r\n"));
        s.receive(edit.as_bytes(), "");
        s.receive(b"\r\n", &format!("{expected}\r\n"));
    }
    // T08, T12–T13, T20–T23.
    for (body, edit, ending, expected) in [
        ("結果:10", "\r結果:20", "\n", "結果:20\n"),
        ("ABC", "\r", "\n", "ABC\r\n"),
        ("A", "\x1b[2;1HB", "\n", "A\r\nB\n"),
        ("ABC", "\x1b[2G\x1b[X", "\r\n", "A C\r\n"),
        ("ABC", "\x1b[2G\x1b[P", "\r\n", "AC\r\n"),
        ("ABC", "\x1b[3G\x1b[X", "", "AB"),
        ("ABC", "\x1b[3G ", "", "AB "),
    ] {
        let s = Session::new();
        s.receive(body.as_bytes(), "");
        s.receive(edit.as_bytes(), "");
        if ending.is_empty() { s.stop(expected); }
        else { s.receive(ending.as_bytes(), expected); }
    }
}

#[test]
fn changing_screens_and_intervals_captures_only_at_the_specified_boundary() {
    let enter = b"\x1b[?1049h";
    let leave = b"\x1b[?1049l";
    // T28, T32–T39.
    for (normal, entering, first, second, end, restored) in [
        ("", "", "X", "", "X", ""),
        ("A", "A", "", "", "", ""),
        ("", "", "X\n", "\x1b[2J\x1b[Hdone", "done", ""),
        ("A\n", "A\n", "X", "", "X", ""),
    ] {
        let s = Session::new();
        let has_lf = normal.ends_with('\n');
        s.receive(normal.as_bytes(), if has_lf { entering } else { "" });
        s.receive(enter, if has_lf { "" } else { entering });
        s.receive(first.as_bytes(), "");
        s.receive(second.as_bytes(), "");
        s.receive(leave, end);
        s.stop(restored);
    }
    for (while_paused, resume_before_exit, expected) in [
        ("", false, ""), ("\rB", true, "B"), ("", true, "A"), ("\rB", false, ""),
    ] {
        let s = Session::new();
        s.receive(enter, "");
        s.receive(b"A", "");
        s.stop("A");
        s.feed(0, 0, while_paused.as_bytes(), "");
        if resume_before_exit { s.resume(); s.receive(leave, expected); }
        else { s.feed(0, 0, leave, expected); s.resume(); }
        s.stop("");
    }
    // T29–T31, T40–T42.
    let s = Session::new();
    s.feed(TERMINAL, 2, b"ABC", "");
    s.feed(TERMINAL, 2, b"\r\n", "ABC\r\n");
    let s = Session::new();
    s.receive("界e\u{301}".as_bytes(), "");
    s.resize(4, 3, "");
    s.receive(b"\n", "界e\u{301}\n");
    for (initial, paused, later, expected) in [
        ("A", &b"B"[..], &b"C\r"[..], "C\r\n"),
        ("", b"\xc3", b"\xa9", "é\n"),
        ("Ae", b"", "\u{301}".as_bytes(), "e\u{301}\n"),
        ("", "あは".as_bytes(), "\u{3099}".as_bytes(), "は\u{3099}\n"),
    ] {
        let s = Session::new();
        s.receive(initial.as_bytes(), "");
        s.stop(initial);
        s.feed(0, 0, paused, "");
        s.resume();
        s.receive(later, "");
        s.receive(b"\n", expected);
    }
}

#[test]
fn t01_lf_records_the_surviving_overwrite() {
    let session = Session::new();
    session.receive(b"KY", "");
    session.receive(b"\x08X\x08Y\r", "");
    session.receive(b"\n", "KY\r\n");
}

#[test]
fn retirement_keeps_inside_survivors_editable() {
    // T14–T17, T47, T49, T51–T54, T57. B is in the active grid when A retires.
    for (rows, retained, threshold, body, written_a, after, expected) in [
        (2, 100, 0, "B", false, "", "\r\nB"),
        (2, 100, 0, "B", false, "\x1b[1;1HC\n", "\r\nC\n"),
        (2, 100, 0, "B", false, "\x1b[1;1H\x1b[2K", ""),
        (2, 100, 0, "B", true, "", "B"),
        (24, 5000, 1000, "BBBBBBBBB", false, "", "\r\nBBBBBBBBB"),
        (99, 100, 7921, "B", false, "", "\r\nB"),
        (24, 5000, 0, "BBBBBBBBB", false, "", "\r\nBBBBBBBBB"),
        (99, 100, 0, "B", false, "near top", "\r\nB"),
    ] {
        let s = Session::retained(80, rows, retained);
        s.threshold(threshold);
        s.receive(b"A", "");
        if written_a { s.receive(b"\r\n", "A\r\n"); } else { s.receive(b"\x1bE", ""); }
        for i in 1..retained - 1 {
            if after == "near top" && i == 2 { s.receive(body.as_bytes(), ""); }
            s.receive(b"\x1bE", "");
        }
        if after != "near top" { s.receive(body.as_bytes(), ""); }
        s.receive(b"\x1bE", if written_a { "" } else { "A" });
        if after.ends_with('\n') {
            s.receive(after.as_bytes(), expected);
            s.stop("");
        } else {
            if after.starts_with('\x1b') { s.receive(after.as_bytes(), ""); }
            s.stop(expected);
        }
    }
    let s = Session::grid(4, 2);
    s.receive(b"A", "");
    for _ in 1..100 { s.receive(b"\x1bE", ""); }
    s.receive(b"B", "");
    s.receive(b"\x1bE", "A");
    for _ in 1..99 { s.receive(b"\x1bE", ""); }
    s.receive(b"\x1bE", "\r\nB");
}

#[test]
fn margin_displacement_checks_scope_before_the_rows_move() {
    // T44–T46, T48, T50, T53, T55–T56.
    for (rows, retained, threshold, outside, survivor, action, first, tail) in [
        (4, 100, 0, "", "B", "\x1b[M", "", "B"),
        (4, 100, 0, "", "B", "\x1b[S", "A\r\nB", ""),
        (4, 100, 0, "H", "B", "\x1b[S", "H\r\nA", "\r\nB"),
        (4, 100, 0, "\u{feff}", "B", "\x1b[S", "\u{feff}\r\nA", "\r\nB"),
        (100, 100, 0, "", "B", "\x1b[1;100r\x1b[S", "A\r\nB", ""),
        (24, 5000, 1000, "", "BBBBBBBBB", "\x1b[S", "A\r\nBBBBBBBBB", ""),
        (4, 100, 0, "", "B", "\x1b[2;1H\n", "A\r\nB\n", ""),
    ] {
        let s = Session::retained(80, rows, retained);
        s.threshold(threshold);
        s.receive(b"\r", "");
        if !outside.is_empty() {
            s.receive(outside.as_bytes(), "");
            for _ in 0..rows { s.receive(b"\x1bE", ""); }
        }
        s.receive(b"\x1b[1;2r", "");
        s.receive(b"A", "");
        s.receive(b"\x1b[2;1H", "");
        s.receive(survivor.as_bytes(), "");
        s.receive(b"\x1b[H", "");
        s.receive(action.as_bytes(), first);
        s.stop(tail);
    }
    let s = Session::grid(80, 100);
    s.receive(b"A\n", "A\n");
    s.receive(b"\rB", "");
    s.receive(b"\x1b[S", "");
    s.stop("B");
}

#[test]
fn wrapped_fragments_share_output_continuity_across_retirement() {
    // T26–T27. The first fragment retires separately from EF.
    let s = Session::grid(4, 100);
    s.receive(b"ABCDEF", "");
    // Reduce the active viewport before retiring ABCD, keeping EF inside.
    s.resize(4, 99, "");
    s.receive(b"\x1b[99;1H", "");
    s.receive(b"\x1bE", "");
    s.receive(b"\x1bE", "ABCD");
    s.receive(b"\n", "EF\n");
}

#[test]
fn splitting_a_saved_wrap_moves_the_written_state_with_each_fragment() {
    // T18–T19. Insert a row between ABCD and EF, then submit each fragment.
    for edit in [false, true] {
        let s = Session::grid(4, 6);
        s.receive(b"ABCDEF", "");
        s.receive(b"\r\n", "ABCDEF\r\n");
        if edit { s.receive(b"\x1b[HX", ""); }
        s.receive(b"\x1b[2;1H\x1b[L", "");
        s.receive(b"\x1b[1;1H\r\n", if edit { "X\r\n" } else { "\r\n" });
        s.receive(b"\x1b[3;1H\r\n", "\r\n");
    }
}

#[test]
fn threshold_uses_strict_occupied_width_across_history_and_screen() {
    // S01, S02, S12. Each NEL scrolls without submitting LF.
    let s = Session::retained(80, 24, 5000);
    let history = "A".repeat(10240);
    s.receive(history.as_bytes(), "");
    for _ in 0..24 { s.receive(b"\x1bE", ""); }
    s.receive(b"B", &history);
    s.receive(b"\n", "\r\nB\n");
    // S03–S07, S09–S10 and S16.
    for (input, crossing, expected, stopped) in [
        ("ABC", "\x1b[2GX\x08X", "", "AXC"),
        ("ABC", "\x1b[3G\x1b[XD", "", "ABD"),
        ("AB", "界", "AB界", ""),
        ("A", "\t", "A\t", ""),
        ("ABC", "\u{301}", "", "ABC\u{301}"),
        ("A\x1bEBC", "D", "A\r\nBCD", ""),
    ] {
        let s = Session::retained(80, 24, 5000);
        s.threshold(3);
        s.receive(input.as_bytes(), "");
        s.receive(crossing.as_bytes(), expected);
        s.stop(stopped);
    }
    // S09. LF on the alternate screen produces nothing. Exit captures its body.
    let s = Session::retained(80, 24, 5000);
    s.threshold(3);
    s.receive(b"\x1b[?1049h", "");
    s.receive(b"ABCDE", "");
    s.receive(b"\n", "");
    s.receive(b"\x1b[?1049l", "ABCDE");
    // S11. The profile load and reconnect are exercised by ProfileThresholdAsync.
    // These two ABI handles receive the values captured by those connections.
    for limit in [3, 0] {
        let s = Session::retained(80, 24, 5000);
        s.threshold(limit);
        s.receive(b"ABC", "");
        s.receive(b"D", if limit == 3 { "ABCD" } else { "" });
        s.stop(if limit == 3 { "" } else { "ABCD" });
    }
    let s = Session::retained(80, 24, 5000);
    s.threshold(0);
    let many = "A".repeat(10241);
    s.receive(many.as_bytes(), "");
    s.stop(&many);

    // S13–S16. Keep the history line independent of the wrapped active body.
    for (history, length, limit, erase) in [("H", 1919, 1920, false), ("HH", 1919, 1921, false),
        ("HH", 1919, 1921, true), ("A", 2, 3, false)] {
        let s = Session::retained(80, 24, 5000);
        s.threshold(limit);
        s.receive(history.as_bytes(), "");
        for _ in 0..24 { s.receive(b"\x1bE", ""); }
        s.receive(b"\x1b[H", "");
        let active = if length == 2 { "BC".into() } else { "A".repeat(length) };
        s.receive(active.as_bytes(), "");
        if length == 2 {
            s.receive(b"D", history);
            s.receive(b"\n", "\r\nBCD\n");
        } else {
            s.receive(b"B", history);
            if erase { s.receive(b"\x1b[2J", ""); s.stop(""); }
            else { s.stop(&format!("\r\n{active}B")); }
        }
    }
    // S19. Erasing one cell leaves exactly the configured threshold.
    let s = Session::grid(80, 2);
    s.threshold(3);
    s.receive(b"\r", "");
    s.receive("\u{feff}".as_bytes(), "");
    s.receive(b"\x1bE\x1bE", "");
    s.receive(b"ABC", "");
    s.receive(b"D", "\u{feff}");
    s.receive(b"\x1b[2G\x1b[X", "");
    s.receive(b"\n", "\r\nA CD\n");
}
