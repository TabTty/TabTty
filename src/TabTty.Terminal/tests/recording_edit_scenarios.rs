// Input variants for the recording regression ledger. Each step gives the Text
// body as UTF-8 and the Terminal body as a string to encode as UTF-16 LE.
use std::{mem::MaybeUninit, slice};
use tabtty_terminal::*;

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

struct Recording {
    display: Handle,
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
    fn collect(&mut self, display: Effects) {
        assert_eq!(display.recording_refused, 0);
        unsafe {
            self.text.extend_from_slice(slice::from_raw_parts(display.text, display.text_length as usize));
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

    fn cutoff(&mut self) -> Bodies {
        assert!(self.active);
        let owner = self.interval;
        self.interval += 1;
        self.active = false;
        let mut display = MaybeUninit::uninit();
        let mut bodies = Bodies::default();
        unsafe {
            assert_eq!(tc_part_end(self.display.0, TERMINAL | TEXT, owner, self.interval, 0,
                display.as_mut_ptr()), 0);
            let effects = display.assume_init();
            assert_eq!(effects.reply_length, 0, "unexpected reply at recording stop");
            bodies.collect(effects);
        }
        bodies
    }

    fn feed(&self, source: u32, input: &[u8]) -> Bodies {
        let mut bodies = Bodies::default();
        bodies.collect(self.display.feed(source, input, if self.active { TERMINAL } else { 0 }));
        bodies
    }

    fn check_split(&self, source: u32, input: &[u8], first: (&str, &str), rest: (&str, &str), context: &str) {
        let (prefix, suffix) = input.split_at(1);
        self.feed(source, prefix).check(first.0, first.1, &format!("{context}, first receive"));
        self.feed(source, suffix).check(rest.0, rest.1, &format!("{context}, second receive"));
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
            let display = plan.apply(0);
            unsafe {
                assert_eq!((display.recording_refused, display.text_length), (0, 0));
                let bodies = Bodies {
                    terminal: slice::from_raw_parts(display.terminal, display.terminal_length as usize).to_vec(),
                    ..Bodies::default()
                };
                bodies.check("", terminal, context);
            }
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
                    CheckCutoff => rec.check_cutoff(&context),
                    Pause(text, terminal) | Stop(text, terminal) => rec.cutoff().check(text, terminal, &context),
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
