// Input variants for the recording regression ledger. Each step gives the Text
// body as UTF-8 and the Terminal body as a string to encode as UTF-16 LE.
use std::slice;
use tabtty_terminal::*;

#[path = "support/effects.rs"]
pub mod effects;
#[path = "support/feed.rs"]
mod feed;
#[path = "support/handle.rs"]
mod handle;
use handle::Handle;
#[path = "support/formats.rs"]
pub mod formats;
use formats::{TERMINAL, TEXT};

#[path = "support/display.rs"]
mod display;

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
    CheckCutoff,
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

struct ExpectedRecording<'a> {
    text: &'a str,
    terminal: &'a str,
}

impl ExpectedRecording<'_> {
    // The display must still own the buffers from this operation.
    #[track_caller]
    unsafe fn check(self, out: &Effects, context: &str) {
        effects::assert_recording_at(out, self.text.as_bytes(), self.terminal, context);
    }
}

struct Recording {
    display: Handle,
    active: bool,
    interval: u32,
}

impl Recording {
    fn new(columns: i32, rows: i32, retained: i32) -> Self {
        let display = Handle::create(columns, rows, retained, 0, false);
        unsafe {
            assert_eq!(tc_set_terminal_threshold(display.0, 0), 0);
        }
        let mut recording = Self { display, active: false, interval: 0 };
        recording.begin();
        recording
    }

    fn begin(&mut self) {
        assert!(!self.active);
        self.interval += 1;
        unsafe {
            assert_eq!(tc_part_begin(self.display.0, TERMINAL | TEXT, self.interval), 0);
        }
        self.active = true;
    }

    fn cutoff(&mut self, expected: ExpectedRecording<'_>, context: &str) {
        assert!(self.active);
        let owner = self.interval;
        self.interval += 1;
        self.active = false;
        unsafe {
            let out = effects::stop(self.display.0, TERMINAL | TEXT, owner, self.interval);
            expected.check(&out, context);
        }
    }

    fn feed(&self, source: u32, input: &[u8], expected: ExpectedRecording<'_>, context: &str) {
        let out = self.display.feed(source, input, if self.active { TERMINAL } else { 0 }, b"");
        unsafe { expected.check(&out, context); }
    }

    fn check_split(
        &self, source: u32, input: &[u8], first: ExpectedRecording<'_>, rest: ExpectedRecording<'_>, context: &str,
    ) {
        let (prefix, suffix) = input.split_at(1);
        self.feed(source, prefix, first, &format!("{context}, first receive"));
        self.feed(source, suffix, rest, &format!("{context}, second receive"));
    }

    fn check_cutoff(&self, context: &str) {
        let mut required = 0;
        let result = unsafe { tc_part_end_required(self.display.0, TERMINAL | TEXT, self.interval, &mut required) };
        if self.active {
            assert_eq!(result, 0, "{context}");
            assert!(required >= unsafe { tc_quota_bytes(self.display.0) }, "{context}");
        } else {
            assert_eq!((result, required), (PART_INACTIVE, 0), "{context}");
        }
    }

    fn resize(&self, columns: i32, rows: i32, expected: Option<&str>, context: &str) {
        let plan = self.display.prepare_resize(columns, rows);
        if let Some(terminal) = expected {
            let out = plan.apply(0);
            unsafe { ExpectedRecording { text: "", terminal }.check(&out, context); }
        }
    }
}

fn run_sequence(columns: i32, rows: i32, retained: i32, steps: &[Step<'_>]) {
    let path: Vec<_> = (0..steps.len()).collect();
    run(steps, &[(columns, rows, retained, &path)]);
}

// Each grid has its own ordered path through the case's numbered steps.
fn run(steps: &[Step<'_>], variants: &[(i32, i32, i32, &[usize])]) {
    // Count variants before the two passes for docs/drafts/recording-test-index.csv.
    if option_env!("TABTTY_RECORDING_INDEX").is_some() {
        println!("input_paths {} {}", std::thread::current().name().unwrap(), variants.len());
    }
    for (variant, &(columns, rows, retained, path)) in variants.iter().enumerate() {
        assert!(matches!(steps[*path.last().unwrap()], Stop(..)));
        for split_and_view in [false, true] {
            let mut rec = Recording::new(columns, rows, retained);
            for (position, &index) in path.iter().enumerate() {
                let context = format!("variant {variant} ({columns}x{rows}), operation {position}, step {index}, split and snapshot {split_and_view}");
                if split_and_view { rec.display.snapshot(); }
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
                            let first = ExpectedRecording { text: first_text, terminal: "" };
                            let rest = ExpectedRecording { text: rest_text, terminal };
                            rec.check_split(source, input, first, rest, &context);
                        } else {
                            rec.feed(source, input, ExpectedRecording { text, terminal }, &context);
                        }
                    }
                    SplitReceive(input, first_text, first_terminal, rest_text, rest_terminal) => {
                        if split_and_view {
                            let first = ExpectedRecording { text: first_text, terminal: first_terminal };
                            let rest = ExpectedRecording { text: rest_text, terminal: rest_terminal };
                            rec.check_split(0, input, first, rest, &context);
                        } else {
                            rec.feed(0, input, ExpectedRecording {
                                text: &[first_text, rest_text].concat(),
                                terminal: &[first_terminal, rest_terminal].concat(),
                            }, &context);
                        }
                    }
                    CheckCutoff => rec.check_cutoff(&context),
                    Pause(text, terminal) | Stop(text, terminal) => {
                        rec.cutoff(ExpectedRecording { text, terminal }, &context);
                    }
                    Resume => rec.begin(),
                    Cancel(w, h) => rec.resize(w, h, None, &context),
                    Resize(w, h, terminal) => rec.resize(w, h, Some(terminal), &context),
                    VisibleX => {
                        let view = rec.display.snapshot();
                        unsafe {
                            let rows = slice::from_raw_parts(view.rows, view.row_count as usize);
                            assert!(rows.iter().any(|row| row.text_length > 0 &&
                                slice::from_raw_parts(row.text, row.text_length as usize).contains(&u16::from(b'X'))), "{context}");
                        }
                    }
                }
            }
            assert!(!rec.active);
            rec.check_cutoff("after stop");
        }
    }
}

#[test]
fn stdout_and_stderr_publish_literal_text_at_each_receive() {
    for source in [0, 1] {
        run_sequence(8, 2, 100, &[Feed(source, b"AB", "AB", ""), Stop("", "AB")]);
    }
}

#[test]
fn only_applied_reflow_retires_the_marked_tab_before_the_next_line() {
    run_sequence(9, 100, 100, &[
        receive("\t\x1b[3G\u{feff}\x1b[6G\u{feff}".as_bytes(),
            "\t!![[CHA:3]]!!\u{feff}!![[CHA:6]]!!\u{feff}", ""),
        receive(b"\x1b[100;1HZ", "!![[CUP:100;1]]!!Z", ""),
        CheckCutoff,
        Cancel(4, 100),
        CheckCutoff,
        Resize(4, 100, "\t\u{feff}\u{feff}"),
        Stop("", "\r\nZ"),
    ]);
}

#[test]
fn interleaved_receives_keep_each_parts_borrowed_effects() {
    run_sequence(8, 3, 100, &[
        verbatim("AB", ""),
        Feed(1, b"CD", "CD", ""),
        Cancel(3, 3),
        Resize(3, 3, ""),
        CheckCutoff,
        Pause("", "ABCD"),
        CheckCutoff,
        Feed(1, b"XY", "", ""),
        Resume,
        Feed(1, b"EF", "EF", ""),
        Stop("", "EF"),
    ]);
}
