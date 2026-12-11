// Input variants for the recording regression ledger. Each step gives the Text
// body as UTF-8 and the Terminal body as a string to encode as UTF-16 LE.
use std::{ffi::c_void, mem::MaybeUninit, ptr, slice};
use tabtty_terminal::*;

#[path = "recording_cases/edits.rs"] mod edits;
#[path = "recording_cases/receiving.rs"] mod receiving;
#[path = "recording_cases/reflow.rs"] mod reflow;
#[path = "recording_cases/scroll.rs"] mod scroll;
#[path = "recording_cases/tabs.rs"] mod tabs;
#[path = "recording_cases/unicode.rs"] mod unicode;

#[derive(Clone, Copy, Debug)]
enum Step<'a> {
    Feed(u32, &'a [u8], &'a str, &'a str),
    SplitReceive(&'a [u8], &'a str, &'a str, &'a str, &'a str),
    Resize(i32, i32, &'a str),
    Cancel(i32, i32),
    Flush,
    Pause(&'a str, &'a str),
    Resume,
    Stop(&'a str, &'a str),
    VisibleX,
}
use Step::*;

fn receive<'a>(input: &'a [u8], text: &'a str, terminal: &'a str) -> Step<'a> {
    Feed(0, input, text, terminal)
}

fn verbatim<'a>(input: &'a str, terminal: &'a str) -> Step<'a> {
    receive(input.as_bytes(), input, terminal)
}

// Both formats emit the input at this operation (UTF-8 and UTF-16 LE).
fn both_record(input: &str) -> Step<'_> {
    verbatim(input, input)
}

struct Handle(*mut c_void);

impl Handle {
    fn new(columns: i32, rows: i32, retained: i32) -> Self {
        let mut raw = ptr::null_mut();
        assert_eq!(unsafe { tc_create(columns, rows, retained, 1, 0, 0, u64::MAX, &mut raw) }, 0);
        Self(raw)
    }
}

impl Drop for Handle {
    fn drop(&mut self) { unsafe { tc_destroy(self.0) }; }
}

struct Recording {
    display: Handle,
    text: Handle,
    active: bool,
    interval: u32,
}

#[derive(Default)]
struct Bodies {
    text: Vec<u8>,
    terminal: Vec<u8>,
}

impl Bodies {
    // Consume each borrowed result before the next mutation of its handle.
    fn collect(&mut self, display: Effects, text: Effects) {
        assert_eq!(display.recording_refused, 0);
        assert_eq!(text.recording_refused, 0);
        unsafe {
            self.text.extend_from_slice(slice::from_raw_parts(text.text, text.text_length as usize));
            self.terminal.extend_from_slice(slice::from_raw_parts(display.terminal, display.terminal_length as usize));
        }
    }

    fn check(&self, text: &str, terminal: &str, context: &str) {
        assert_eq!(self.text, text.as_bytes(), "Text at {context}");
        let expected: Vec<_> = terminal.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(self.terminal, expected, "Terminal at {context}");
    }
}

impl Recording {
    fn new(columns: i32, rows: i32, retained: i32) -> Self {
        let display = Handle::new(columns, rows, retained);
        let text = Handle::new(columns, rows, retained);
        unsafe {
            assert_eq!(tc_set_terminal_threshold(display.0, 0), 0);
            assert_eq!(tc_receive_only(text.0), 0);
        }
        let mut recording = Self { display, text, active: false, interval: 0 };
        recording.begin();
        recording
    }

    fn begin(&mut self) {
        assert!(!self.active);
        self.interval += 1;
        unsafe {
            assert_eq!(tc_begin_recording(self.display.0, 1, self.interval), 0);
            assert_eq!(tc_begin_recording(self.text.0, 2, self.interval), 0);
        }
        self.active = true;
    }

    fn cutoff(&mut self) -> Bodies {
        assert!(self.active);
        self.interval += 1;
        self.active = false;
        let mut display = MaybeUninit::uninit();
        let mut text = MaybeUninit::uninit();
        let mut bodies = Bodies::default();
        unsafe {
            assert_eq!(tc_cutoff_recording(self.display.0, 1, self.interval, 0, display.as_mut_ptr()), 0);
            assert_eq!(tc_cutoff_recording(self.text.0, 2, self.interval, 0, text.as_mut_ptr()), 0);
            bodies.collect(display.assume_init(), text.assume_init());
        }
        bodies
    }

    fn feed(&self, source: u32, input: &[u8]) -> Bodies {
        let mut bodies = Bodies::default();
        let mut display = MaybeUninit::uninit();
        let mut text = MaybeUninit::uninit();
        let flag = u32::from(self.active);
        unsafe {
            assert_eq!(tc_feed(self.display.0, self.text.0, 2 * flag, source, input.as_ptr(), input.len() as u32,
                flag, display.as_mut_ptr(), text.as_mut_ptr()), 0);
            bodies.collect(display.assume_init(), text.assume_init());
        }
        bodies
    }

    fn check_split(&self, source: u32, input: &[u8], first: (&str, &str), rest: (&str, &str), context: &str) {
        let (prefix, suffix) = input.split_at(1);
        self.feed(source, prefix).check(first.0, first.1, &format!("{context}, first receive"));
        self.flush(&format!("{context}, intermediate flush"));
        self.feed(source, suffix).check(rest.0, rest.1, &format!("{context}, second receive"));
    }

    fn flush(&self, context: &str) {
        let mut display = MaybeUninit::uninit();
        let mut text = MaybeUninit::uninit();
        let flag = u32::from(self.active);
        let mut bodies = Bodies::default();
        unsafe {
            assert_eq!(tc_flush_text(self.display.0, flag, display.as_mut_ptr()), 0);
            assert_eq!(tc_flush_text(self.text.0, 2 * flag, text.as_mut_ptr()), 0);
            bodies.collect(display.assume_init(), text.assume_init());
        }
        bodies.check("", "", context);
    }

    fn resize(&self, columns: i32, rows: i32, expected: Option<&str>, context: &str) {
        let mut plan = ptr::null_mut();
        unsafe {
            assert_eq!(tc_resize_prepare(self.display.0, self.text.0, columns, rows, &mut plan), 0);
            if let Some(terminal) = expected {
                let mut display = MaybeUninit::uninit();
                let mut text = MaybeUninit::uninit();
                let status = tc_resize_apply(self.display.0, self.text.0, plan, display.as_mut_ptr(), text.as_mut_ptr());
                tc_resize_drop(plan);
                assert_eq!(status, 0);
                let mut bodies = Bodies::default();
                bodies.collect(display.assume_init(), text.assume_init());
                bodies.check("", terminal, context);
            } else {
                tc_resize_drop(plan);
            }
        }
    }

    fn snapshot(&self) -> SnapshotView {
        let mut view = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_snapshot(self.display.0, view.as_mut_ptr()), 0);
            view.assume_init()
        }
    }
}

fn run_sequence(columns: i32, rows: i32, retained: i32, steps: &[Step<'_>]) {
    let path: Vec<_> = (0..steps.len()).collect();
    run(steps, &[(columns, rows, retained, &path)]);
}

// Each grid has its own ordered path through the case's numbered steps.
fn run(steps: &[Step<'_>], variants: &[(i32, i32, i32, &[usize])]) {
    for (variant, &(columns, rows, retained, path)) in variants.iter().enumerate() {
        assert!(matches!(steps[*path.last().unwrap()], Stop(..)));
        for split_and_view in [false, true] {
            let mut rec = Recording::new(columns, rows, retained);
            for (position, &index) in path.iter().enumerate() {
                let context = format!("variant {variant} ({columns}x{rows}), operation {position}, step {index}, split and snapshot {split_and_view}");
                if split_and_view { rec.snapshot(); }
                match steps[index] {
                    Feed(source, input, text, terminal) => {
                        if split_and_view && input.len() > 1 {
                            // A standalone ASCII literal is published immediately. ESC and
                            // multibyte prefixes await completion. Stateful exceptions below
                            // specify their two output pairs directly with SplitReceive.
                            let byte = input[0];
                            let first_text = if rec.active && source < 2 &&
                                (matches!(byte, b'\t' | b'\n' | b'\r') || byte.is_ascii_graphic() || byte == b' ') && byte != b'!' {
                                std::str::from_utf8(&input[..1]).unwrap()
                            } else { "" };
                            let rest_text = text.strip_prefix(first_text).expect("split prefix missing from full Text expectation");
                            rec.check_split(source, input, (first_text, ""), (rest_text, terminal), &context);
                        } else {
                            rec.feed(source, input).check(text, terminal, &context);
                        }
                    }
                    SplitReceive(input, first_text, first_terminal, rest_text, rest_terminal) => {
                        if split_and_view {
                            rec.check_split(0, input, (first_text, first_terminal), (rest_text, rest_terminal), &context);
                        } else {
                            rec.feed(0, input).check(&[first_text, rest_text].concat(),
                                &[first_terminal, rest_terminal].concat(), &context);
                        }
                    }
                    Flush => rec.flush(&context),
                    Pause(text, terminal) | Stop(text, terminal) => rec.cutoff().check(text, terminal, &context),
                    Resume => rec.begin(),
                    Cancel(w, h) => rec.resize(w, h, None, &context),
                    Resize(w, h, terminal) => rec.resize(w, h, Some(terminal), &context),
                    VisibleX => {
                        let view = rec.snapshot();
                        unsafe {
                            let rows = slice::from_raw_parts(view.rows, view.row_count as usize);
                            assert!(rows.iter().any(|row| row.text_length > 0 &&
                                slice::from_raw_parts(row.text, row.text_length as usize).contains(&u16::from(b'X'))), "{context}");
                        }
                    }
                }
            }
            assert!(!rec.active);
            rec.flush("first flush after stop");
            rec.flush("second flush after stop");
        }
    }
}

#[test]
fn stdout_and_stderr_publish_literal_text_at_each_receive() {
    for source in [0, 1] {
        run_sequence(8, 2, 100, &[Feed(source, b"AB", "AB", ""), Stop("", "AB")]);
    }
}
