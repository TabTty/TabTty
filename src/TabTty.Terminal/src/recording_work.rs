use super::Model;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

static MEASURING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);
pub(super) static ACCOUNTED: AtomicUsize = AtomicUsize::new(0);
pub(super) static CAPTURE: AtomicUsize = AtomicUsize::new(0);
pub(super) static REFLOW: AtomicUsize = AtomicUsize::new(0);
pub(super) static LAYOUT: AtomicUsize = AtomicUsize::new(0);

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
    }
}

unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        charge(layout.size());
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) { System.dealloc(ptr, layout); }
    unsafe fn realloc(&self, ptr: *mut u8, old: Layout, size: usize) -> *mut u8 {
        charge(size);
        System.realloc(ptr, old, size)
    }
}

pub(crate) fn measure(name: &str, operation: impl FnOnce()) -> usize {
    for counter in [&ALLOCATIONS, &BYTES, &ACCOUNTED, &CAPTURE, &REFLOW, &LAYOUT] { counter.store(0, Relaxed); }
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

#[test]
#[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
fn sgr_does_not_scan_deferred_rows() {
    let mut model = Model::new(80, 512, 1000, 1);
    model.terminal_threshold = 3;
    model.begin_recording(1, 1).unwrap();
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
    model.begin_recording(1, 1).unwrap();
    model.feed(0, "\x1b[H\r\u{feff}\x1b[512;1H\x1bE\x1b[511;79HABCD".as_bytes(), 1).unwrap();
    assert_eq!(model.terminal_log.bytes, b"\xff\xfe");
    assert!(model.screen[510].soft);
    check_empty_column_shifts(&mut model);
    model.cutoff_recording(1, 2, false).unwrap();
    assert_eq!(model.terminal_log.bytes, b"\r\0\n\0A\0B\0C\0D\0");
}

#[test]
#[ignore = "isolated measurement; run explicitly with --test-threads=1 --nocapture"]
fn large_retained_history() {
    let mut model = Model::new(80, 24, 5000, 1);
    model.begin_recording(1, 1).unwrap();
    model.feed(0, b"A", 1).unwrap();
    for _ in 1..5000 { model.feed(0, b"\x1bE", 1).unwrap(); }
    assert_eq!(model.history.len(), 4976);
    measure("one cell", || model.feed(0, b"X", 1).unwrap());
    assert_eq!(model.terminal_log.bytes, b"");
    measure("retire oldest pending row", || model.feed(0, b"\x1bE", 1).unwrap());
    assert_eq!(model.terminal_log.bytes, b"A\0");
    measure("reflow 80 to 40 columns", || model.resize(40, 24).unwrap());
    assert_eq!(model.terminal_log.bytes, b"");
    model.cutoff_recording(1, 2, false).unwrap();
    assert_eq!(model.terminal_log.bytes, b"\r\0\n\0X\0");
}
