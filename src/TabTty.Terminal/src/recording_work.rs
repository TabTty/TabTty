use super::Model;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

#[path = "../tests/support/snapshot_inputs.rs"]
mod snapshot_inputs;

static MEASURING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);
// Signed because an operation can release buffers owned before it began.
static LIVE_DELTA: AtomicIsize = AtomicIsize::new(0);
static PEAK_DELTA_UPPER_BOUND: AtomicIsize = AtomicIsize::new(0);
pub(super) static ACCOUNTED: AtomicUsize = AtomicUsize::new(0);
pub(super) static CAPTURE: AtomicUsize = AtomicUsize::new(0);
pub(super) static REFLOW: AtomicUsize = AtomicUsize::new(0);
pub(super) static LAYOUT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    // Count only the live interpreter. Keep results isolated across parallel tests.
    pub(crate) static GRAPHIC_UTF16: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

pub(super) fn visit(counter: &AtomicUsize) {
    if MEASURING.load(Relaxed) { counter.fetch_add(1, Relaxed); }
}

struct Allocator;
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

fn charge(bytes: usize) {
    if MEASURING.load(Relaxed) {
        ALLOCATIONS.fetch_add(1, Relaxed);
        BYTES.fetch_add(bytes, Relaxed);
        let before = LIVE_DELTA.fetch_add(bytes as isize, Relaxed);
        PEAK_DELTA_UPPER_BOUND.fetch_max(before + bytes as isize, Relaxed);
    }
}

fn release(bytes: usize) {
    if MEASURING.load(Relaxed) { LIVE_DELTA.fetch_sub(bytes as isize, Relaxed); }
}

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let block = System.alloc(layout);
        if !block.is_null() { charge(layout.size()); }
        block
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        release(layout.size());
        System.dealloc(ptr, layout);
    }
    unsafe fn realloc(&self, ptr: *mut u8, old: Layout, size: usize) -> *mut u8 {
        let block = System.realloc(ptr, old, size);
        if !block.is_null() {
            // Budget for both blocks even when realloc succeeds in place.
            charge(size);
            release(old.size());
        }
        block
    }
}

pub(crate) fn measure(name: &str, operation: impl FnOnce()) -> usize {
    for counter in [&ALLOCATIONS, &BYTES, &ACCOUNTED, &CAPTURE, &REFLOW, &LAYOUT] { counter.store(0, Relaxed); }
    LIVE_DELTA.store(0, Relaxed);
    PEAK_DELTA_UPPER_BOUND.store(0, Relaxed);
    let start = Instant::now();
    MEASURING.store(true, Relaxed);
    operation();
    MEASURING.store(false, Relaxed);
    println!("{name}: {:?}, {} allocation/reallocation requests ({} bytes), {} row counts, {} capture rows, {} reflow source rows",
        start.elapsed(), ALLOCATIONS.load(Relaxed), BYTES.load(Relaxed),
        ACCOUNTED.load(Relaxed), CAPTURE.load(Relaxed), REFLOW.load(Relaxed));
    BYTES.load(Relaxed)
}

fn check_empty_column_shifts(model: &mut Model) {
    const EDITS: usize = 300;
    for (name, command) in [("empty DCH", b"\x1b[P"), ("empty ICH", b"\x1b[@")] {
        let edits = command.repeat(EDITS);
        measure(name, || model.feed(0, &edits, 1).unwrap());
        let visits = LAYOUT.load(Relaxed);
        assert!(visits <= 2 * EDITS, "{name} compared {visits} rows");
        assert!(model.terminal_threshold_deferred);
        assert!(model.terminal_log.bytes.is_empty());
    }
}

fn export(model: &mut Model, label: &str) {
    let before = model.quota_bytes();
    let required = model.preflight(3, 0, &[], 0).unwrap();
    model.set_limit(required).unwrap();
    measure(label, || { model.export_snapshot().unwrap(); });
    let upper_bound = PEAK_DELTA_UPPER_BOUND.load(Relaxed);
    let retained = model.quota_bytes() as isize - before as isize;
    let budget = required - before;
    println!("budget {budget}, estimated peak upper bound {upper_bound}, retained delta {retained}");
    assert_eq!(retained, LIVE_DELTA.load(Relaxed));
    assert_eq!(model.owned_bytes(), model.owned());
    assert!(retained <= upper_bound);
    assert!(upper_bound as u64 <= budget, "{label}: estimated peak upper bound {upper_bound} exceeds {budget}");
    model.set_limit(u64::MAX).unwrap();
}

#[test]
fn snapshot_reads_each_stored_column_at_most_once() {
    for input in [
        "ABC",
        "A界B",
        "\x1b[41m\x1b[2K界\x1b[1023Gx\x1b[1023G\x1b[X",
        "\x1b[41m\x1b[2K界\x1b[1024G\u{feff}",
        "\x1b[41m\x1b[2K\x1b[1024G\u{feff}",
        "\x1b[41m\x1b[2K\x1b[1024GZ",
    ] {
        let mut model = Model::new(1024, 1, 100, 1);
        model.feed(0, input.as_bytes(), 0).unwrap();
        super::DISPLAY_CELL_READS.set(Some(Vec::new()));
        let view = model.snapshot().unwrap();
        let mut reads = super::DISPLAY_CELL_READS.take().unwrap();
        assert_eq!(view.row_count, 1);
        assert!(!reads.is_empty());
        let count = reads.len();
        reads.sort_unstable();
        reads.dedup();
        assert_eq!(count, reads.len(), "repeated cell read for {input:?}");
    }
}

#[test]
#[cfg(windows)]
#[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
fn measuring_interrupted_jis_at_cutoff_allocates_nothing_and_keeps_both_fragments() {
    let mut model = Model::new(16, 2, 100, 1);
    model.use_legacy_decoder(crate::encoding::LegacyEncoding::select(50220).unwrap(), false);
    model.begin_part(Model::RECORD_TEXT, 1).unwrap();
    let received = model.receive(0, b"\x1b[3\x1b(", 0).unwrap();
    crate::test_effects::assert_empty(&received);
    let mut required = 0;
    measure("interrupted JIS cutoff estimate", || {
        required = model.part_end_required(Model::RECORD_TEXT, 1).unwrap().unwrap();
    });
    assert_eq!(ALLOCATIONS.load(Relaxed), 0);
    crate::test_effects::assert_empty(&model.effects());
    model.set_limit(required).unwrap();
    assert!(model.end_part(Model::RECORD_TEXT, 1, false).unwrap());
    unsafe {
        crate::test_effects::assert_recording(&model.effects(), b"!![[FRG:hex=1B5B33]]!!!![[FRG:hex=1B28]]!!", "");
    }
}

#[test]
#[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
fn snapshot_allocations_fit_the_admitted_expansion() {
    for lines in snapshot_inputs::HISTORY_LINES {
        let mut model = Model::new(80, 5, 4000, 1);
        snapshot_inputs::hidden_history(lines, |input| {
            model.feed(0, input.as_bytes(), 0).unwrap();
        });
        export(&mut model, "alternate X");
        model.feed(0, b"\x1b[?47l", 0).unwrap();
        export(&mut model, "normal history");
        model.feed(0, "\x1b[?47h界e\u{301}".as_bytes(), 0).unwrap();
        export(&mut model, "alternate wide and combined text");
        model.feed(0, b"\x1b[2K", 0).unwrap();
        export(&mut model, "alternate erased");
    }
    let mut indexed = Model::new(80, 5, 4000, 1);
    indexed.feed(0, &b"ab\r\n".repeat(2048), 0).unwrap();
    indexed.prepare_history([31, 37], true).unwrap();
    export(&mut indexed, "already indexed normal rows");
}

#[test]
#[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
fn dense_format_snapshot_peak_fits_the_admitted_expansion() {
    for alternate in [true, false] {
        let mut model = Model::new(256, 5, 4000, 1);
        snapshot_inputs::dense_formats(alternate, |input| {
            model.feed(0, input.as_bytes(), 0).unwrap();
        });
        let label = if alternate { "alternate dense formats" } else { "normal dense formats" };
        export(&mut model, label);
    }
}

#[test]
#[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
fn sgr_does_not_scan_deferred_rows() {
    let mut model = Model::new(80, 512, 1000, 1);
    model.terminal_threshold = 3;
    model.begin_part(1, 1).unwrap();
    model.feed(0, "\r\u{feff}".as_bytes(), 1).unwrap();
    for _ in 0..512 { model.feed(0, b"\x1bE", 1).unwrap(); }
    model.feed(0, b"ABCD", 1).unwrap();
    assert!(model.terminal_threshold_deferred);
    let controls = b"\x1b[0m".repeat(4096);
    measure("4096 SGR with deferred text", || model.feed(0, &controls, 1).unwrap());
    assert_eq!(LAYOUT.load(Relaxed), 0);
    assert!(model.terminal_log.bytes.is_empty());
    let erases = b"\x1b[X".repeat(4096);
    measure("4096 empty ECH with deferred text", || model.feed(0, &erases, 1).unwrap());
    assert!(LAYOUT.load(Relaxed) <= 2 * 4096);
    assert!(model.terminal_threshold_deferred);
    assert!(model.terminal_log.bytes.is_empty());
    check_empty_column_shifts(&mut model);
    measure("erase after SGR", || model.feed(0, b"\x1b[2G\x1b[X", 1).unwrap());
    assert!(LAYOUT.load(Relaxed) > 0);
}

#[test]
#[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
fn empty_column_shifts_at_wrapped_tail() {
    let mut model = Model::new(80, 512, 1000, 1);
    model.feed(0, &b"W\x1bE".repeat(508), 0).unwrap();
    model.terminal_threshold = 3;
    model.begin_part(1, 1).unwrap();
    model.feed(0, "\x1b[H\r\u{feff}\x1b[512;1H\x1bE\x1b[511;79HABCD".as_bytes(), 1).unwrap();
    assert_eq!(model.terminal_log.bytes, b"\xff\xfe");
    assert!(model.screen[510].soft);
    check_empty_column_shifts(&mut model);
    assert!(model.end_part(1, 1, false).unwrap());
    assert_eq!(model.terminal_log.bytes, b"\r\0\n\0A\0B\0C\0D\0");
}

#[test]
#[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
fn large_retained_history() {
    let mut model = Model::new(80, 24, 5000, 1);
    model.begin_part(1, 1).unwrap();
    model.feed(0, b"A", 1).unwrap();
    for _ in 1..5000 { model.feed(0, b"\x1bE", 1).unwrap(); }
    assert_eq!(model.history.len(), 4976);
    measure("one cell", || model.feed(0, b"X", 1).unwrap());
    assert_eq!(model.terminal_log.bytes, b"");
    measure("retire oldest pending row", || model.feed(0, b"\x1bE", 1).unwrap());
    assert_eq!(model.terminal_log.bytes, b"A\0");
    measure("reflow 80 to 40 columns", || model.resize(40, 24).unwrap());
    assert_eq!(model.terminal_log.bytes, b"");
    assert!(model.end_part(1, 1, false).unwrap());
    assert_eq!(model.terminal_log.bytes, b"\r\0\n\0X\0");
}
