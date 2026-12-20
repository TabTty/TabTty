use std::{mem::MaybeUninit, slice};
use tabtty_terminal::*;

#[path = "support/feed.rs"]
mod feed;
#[path = "support/handle.rs"]
mod handle;
use handle::Handle;

#[path = "support/display.rs"]
mod display;

#[cfg(windows)]
#[path = "support/encodings.rs"]
mod encodings;

#[path = "receive_decoding/cursors.rs"]
mod cursors;

// Independent values from the native recording and observation contracts.
const TERMINAL: u32 = 1;
const TEXT: u32 = 2;
const RAW: u32 = 8;
const ALL_FORMATS: u32 = TERMINAL | TEXT | RAW;
const RECORDING_MASKS: [u32; 8] = [
    0, TERMINAL, TEXT, TERMINAL | TEXT, RAW, RAW | TERMINAL, RAW | TEXT, ALL_FORMATS,
];
const OBSERVE_RECEIVE: u32 = 4;
const OBSERVED_CHARACTER: u32 = 2;
const OBSERVED_STDERR: u32 = 1;

#[derive(Default)]
struct Output {
    raw: Vec<u8>,
    text: Vec<u8>,
    terminal: Vec<u8>,
    observed: String,
    replies: Vec<u8>,
    decoded: Vec<(u32, u32)>,
    controls: Vec<u32>,
    bells: u32,
}

impl Output {
    #[track_caller]
    fn check_and_clear_recording(&mut self, raw: &[u8], text: &str, terminal: &str) {
        assert_eq!(self.raw, raw);
        assert_eq!(self.text, text.as_bytes());
        assert_eq!(self.terminal, terminal.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
        self.raw.clear();
        self.text.clear();
        self.terminal.clear();
    }
}

struct Session {
    display: Handle,
    part: u32,
    formats: u32,
    output: Output,
}

impl Session {
    fn new(page: u32, kana: bool) -> Self {
        Self::recording(page, kana, ALL_FORMATS)
    }

    fn recording(page: u32, kana: bool, formats: u32) -> Self {
        Self::with_size(80, 5, page, kana, formats)
    }

    fn with_size(columns: i32, rows: i32, page: u32, kana: bool, formats: u32) -> Self {
        let display = Handle::create(columns, rows, 100, page, kana);
        let mut session = Self { display, part: 0, formats, output: Output::default() };
        if formats != 0 { session.begin(1); }
        session
    }

    fn terminal_flag(&self) -> u32 {
        if self.part == 0 { 0 } else { self.formats & TERMINAL }
    }

    fn raw_interval(&self) -> u32 {
        if self.formats & RAW != 0 { self.part } else { 0 }
    }

    fn receive_flags(&self) -> u32 {
        self.terminal_flag() | OBSERVE_RECEIVE
    }

    fn begin(&mut self, part: u32) {
        assert_eq!(unsafe { tc_part_begin(self.display.0, self.formats, part) }, 0);
        self.part = part;
    }

    fn receive(&mut self, source: u32, bytes: &[u8]) {
        if bytes.is_empty() { return; }
        let mut raw = vec![0; bytes.len()];
        let mut plan = ReceivePlan::default();
        let flags = self.receive_flags();
        unsafe {
            assert_eq!(tc_receive_plan(self.display.0, source,
                bytes.as_ptr(), bytes.len() as u32, flags, raw.as_mut_ptr(), 1, &mut plan), 0);
            assert_eq!(plan.raw_interval, self.raw_interval());
            assert_eq!(tc_set_limit(self.display.0, plan.display_bytes), 0);
            if plan.raw_interval != 0 { self.output.raw.extend_from_slice(&raw); }
            let result = self.display.feed(source, bytes, flags);
            assert!(tc_quota_bytes(self.display.0) + u64::from(result.text_length) <= plan.display_bytes);
            self.collect(result);
            assert_eq!(tc_set_limit(self.display.0, u64::MAX), 0);
        }
    }

    unsafe fn collect(&mut self, display: Effects) {
        assert_eq!(display.recording_refused, 0);
        self.output.bells += display.reserved0 >> 8;
        self.output.replies.extend_from_slice(slice::from_raw_parts(display.replies, display.reply_length as usize));
        self.output.text.extend_from_slice(slice::from_raw_parts(display.text, display.text_length as usize));
        self.output.terminal.extend_from_slice(slice::from_raw_parts(display.terminal, display.terminal_length as usize));
        for item in slice::from_raw_parts(display.observations, display.observation_count as usize) {
            self.output.decoded.push((item.scalar, item.flags));
            if item.flags & OBSERVED_CHARACTER != 0 && (item.scalar < 32 || item.scalar == 127) && item.scalar != 27 {
                self.output.controls.push(item.scalar);
            }
            if item.flags & OBSERVED_CHARACTER != 0 && (item.scalar >= 32 || matches!(item.scalar, 9 | 10)) {
                self.output.observed.push(char::from_u32(item.scalar).unwrap());
            }
        }
    }

    fn row(&self) -> String { self.line(0).0 }

    #[cfg(windows)]
    fn reject_with_status_request(&self, payload: &[u8]) {
        self.expect_rejection(&[payload, b"\x1b[6n"].concat(), 128, 4);
    }

    #[track_caller]
    fn expect_rejection(&self, rejected: &[u8], pending_replies: u32, status: i32) {
        let mut raw = vec![0; rejected.len()];
        let mut plan = ReceivePlan::default();
        let flags = (pending_replies << 8) | self.receive_flags();
        assert_eq!(unsafe { tc_receive_plan(self.display.0, 0,
            rejected.as_ptr(), rejected.len() as u32, flags,
            raw.as_mut_ptr(), 1, &mut plan) }, status);
        assert_eq!(plan.raw_interval, self.raw_interval());
        if plan.raw_interval != 0 { assert_eq!(raw, rejected); }
    }

    fn cutoff(&mut self) -> Output {
        let mut display = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_part_end(self.display.0, self.formats, self.part, self.part + 1, 0,
                display.as_mut_ptr()), 0);
            self.collect(display.assume_init());
        }
        self.part = 0;
        std::mem::take(&mut self.output)
    }

    fn eof(&mut self) {
        let mut display = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_complete(self.display.0, self.receive_flags(),
                display.as_mut_ptr()), 0);
            self.collect(display.assume_init());
        }
    }
}

#[test]
fn pauses_inside_a_character_and_csi_keep_each_parts_eligible_bytes() {
    for formats in RECORDING_MASKS.into_iter().filter(|&formats| formats != 0) {
        let mut s = Session::recording(0, false, formats);
        let check = |part: Output, raw: &[u8], text: &[u8], terminal: &[u8]| {
            assert_eq!(part.raw, if formats & RAW != 0 { raw } else { &[] });
            assert_eq!(part.text, if formats & TEXT != 0 { text } else { &[] });
            assert_eq!(part.terminal, if formats & TERMINAL != 0 { terminal } else { &[] });
        };
        s.receive(0, b"\xe3");
        check(s.cutoff(), b"\xe3", b"!![[FRG:hex=E3]]!!", b"");
        s.receive(0, b"\x81");
        s.begin(3);
        s.receive(0, b"\x82\x1b[");
        check(s.cutoff(), b"\x82\x1b[", b"!![[FRG:hex=82]]!!!![[FRG:hex=1B5B]]!!", b"\x42\x30");
        s.receive(0, b"3");
        s.begin(5);
        s.receive(0, b"1mB");
        check(s.cutoff(), b"1mB", b"!![[FRG:hex=316D]]!!B", b"B\0");
        assert_eq!(s.row(), "あB");
    }
}

#[test]
fn a_paused_recording_can_complete_unrecorded_input() {
    let mut s = Session::new(0, false);
    s.receive(0, b"A");
    s.cutoff();
    s.receive(0, b"\xe3");
    s.eof();
    assert_eq!(s.row(), "A�");
    assert!(s.output.raw.is_empty());
    assert!(s.output.text.is_empty());
    assert!(s.output.terminal.is_empty());
}

#[test]
fn text_is_selected_once_on_the_live_terminal_part() {
    let terminal = Handle::create(80, 5, 100, 0, false);
    unsafe {
        assert_eq!(tc_part_begin(terminal.0, TEXT, 1), 0);
        let effect = terminal.feed(0, b"q", 0);
        assert_eq!(slice::from_raw_parts(effect.text, effect.text_length as usize), b"q");
    }
}

#[test]
fn ris_resets_graphics_for_text_and_display_but_raw_and_observations_keep_the_input() {
    let input = b"\x1b(0q\x1bcq";
    for split in 0..=input.len() + 1 {
        let mut s = Session::new(0, false);
        if split > input.len() {
            for byte in input.chunks(1) { s.receive(0, byte); }
        } else {
            s.receive(0, &input[..split]);
            if split == 4 { assert_eq!(s.row(), "─"); }
            s.receive(0, &input[split..]);
        }
        assert_eq!(s.row(), "q");
        let out = s.cutoff();
        assert_eq!(out.raw, input);
        assert_eq!(out.text, r#"!![[ESC:"(0"]]!!─!![[ESC:"c"]]!!q"#.as_bytes(), "split {split}");
        assert_eq!(out.observed, "qq");
    }
}

#[test]
fn text_selection_preserves_echo_resize_cursor_replies_and_the_retained_screen_after_eof() {
    let input = b"\x1b[6n\x1b[?1049hZ\x1b[?1049lB\x1b[3";
    let capture = |formats| {
        let mut s = Session::recording(0, false, formats);
        let selected = |text: &'static str| if formats & TEXT != 0 { text } else { "" };
        s.receive(0, b"A");
        s.output.check_and_clear_recording(b"A", selected("A"), "");
        s.echo(b"e");
        s.output.check_and_clear_recording(b"", "", "");
        s.receive(0, input);
        s.output.check_and_clear_recording(input,
            selected("!![[DSR:6]]!!!![[SM:?1049]]!!Z!![[RM:?1049]]!!B"), "Ae\r\nZ");
        s.resize(40, 5);
        s.output.check_and_clear_recording(b"", "", "");
        s.eof();
        s.output.check_and_clear_recording(b"", selected("!![[FRG:hex=1B5B33]]!!"), "");
        s.eof();
        s.output.check_and_clear_recording(b"", "", "");
        let mut out = s.cutoff();
        out.check_and_clear_recording(b"", "", "\r\nB");
        assert_eq!(s.row(), "AeB");
        let screen = s.display.snapshot();
        assert_eq!((screen.columns, screen.cursor_row, screen.cursor_column), (40, 0, 3));
        assert_eq!(out.replies, b"\x06\x1b[1;3R");
        out.decoded
    };
    let off = capture(RAW | TERMINAL);
    let on = capture(ALL_FORMATS);
    assert_eq!(off, on);
}

#[test]
fn incremental_text_admission_and_storage_are_independent_of_history_capacity() {
    fn charges(retained: i32, formats: u32) -> [u64; 4] {
        let bytes = b"A\x1b[31mB\x1b[3";
        let mut copied = [0; 10];
        let mut plan = ReceivePlan::default();
        let mut effect = MaybeUninit::uninit();
        unsafe {
            let terminal = Handle::create(80, 5, retained, 0, false);
            let raw = terminal.0;
            assert_eq!(tc_part_begin(raw, formats, 1), 0);
            let before = tc_quota_bytes(raw);
            assert_eq!(tc_receive_plan(raw, 0, bytes.as_ptr(), bytes.len() as u32, 0,
                copied.as_mut_ptr(), 1, &mut plan), 0);
            assert_eq!(plan.raw_interval, 1);
            assert_eq!(&copied, bytes);
            let mut feed = || tc_feed(raw, 0, bytes.as_ptr(), bytes.len() as u32, 0, effect.as_mut_ptr());
            assert_eq!(tc_set_limit(raw, plan.display_bytes - 1), 0);
            assert_eq!(feed(), 2);
            assert_eq!(tc_quota_bytes(raw), before);
            assert_eq!(tc_set_limit(raw, plan.display_bytes), 0);
            assert_eq!(feed(), 0);
            let delivered = effect.assume_init_ref();
            assert_eq!(delivered.recording_refused, 0);
            let expected = if formats & TEXT != 0 { &b"A!![[SGR:31]]!!B"[..] } else { b"" };
            assert_eq!(slice::from_raw_parts(delivered.text, delivered.text_length as usize), expected);
            let mut stats = MaybeUninit::uninit();
            assert_eq!(tc_stats(raw, stats.as_mut_ptr()), 0);
            let stats = stats.assume_init();
            assert_eq!((stats.feed_batches, stats.feed_bytes), (1, bytes.len() as u64));
            assert!(stats.peak_owned_bytes + u64::from(delivered.text_length) <= plan.display_bytes);
            let mut cutoff = 0;
            assert_eq!(tc_part_end_required(raw, formats, 1, &mut cutoff), 0);
            if formats == RAW {
                assert_eq!(cutoff, 0);
                cutoff = tc_quota_bytes(raw);
            }
            assert_eq!(tc_set_limit(raw, cutoff), 0);
            assert_eq!(tc_part_end(raw, formats, 1, 2, 0, effect.as_mut_ptr()), 0);
            let tail = effect.assume_init_ref();
            assert_eq!(tail.recording_refused, 0);
            let expected = if formats & TEXT != 0 { &b"!![[FRG:hex=1B5B33]]!!"[..] } else { b"" };
            assert_eq!(slice::from_raw_parts(tail.text, tail.text_length as usize), expected);
            let stopped = tc_quota_bytes(raw);
            assert!(stopped + u64::from(tail.text_length) <= cutoff);
            assert_eq!(tc_part_end(raw, formats, 1, 2, 0, effect.as_mut_ptr()), PART_INACTIVE);
            assert_eq!(effect.assume_init_ref().text_length, 0);
            [plan.display_bytes, stats.peak_owned_bytes, cutoff, stopped]
        }
    }
    let increment = |retained| {
        let off = charges(retained, RAW);
        let on = charges(retained, RAW | TEXT);
        assert!(on[0] > off[0] && on[1] > off[1]);
        std::array::from_fn::<_, 4, _>(|index| on[index] - off[index])
    };
    assert_eq!(increment(100), increment(100_000));
}

#[test]
fn overwrite_records_original_raw_received_text_and_only_surviving_display() {
    let mut session = Session::new(0, false);
    let input = b"AB\x08C\n";
    for (i, (line, text)) in [
        ("A", "A"), ("AB", "AB"), ("AB", "AB!![[BS]]!!"),
        ("AC", "AB!![[BS]]!!C"), ("AC", "AB!![[BS]]!!C\n"),
    ].iter().enumerate() {
        session.receive(0, &input[i..=i]);
        assert_eq!(session.row(), *line);
        assert_eq!(session.output.raw, &input[..=i]);
        assert_eq!(session.output.text, text.as_bytes());
        let expected = if input[i] == b'\n' { "AC\n" } else { "" };
        assert_eq!(session.output.terminal, expected.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    }
    let out = session.cutoff();
    assert_eq!(out.raw, input);
    assert_eq!(out.text, b"AB!![[BS]]!!C\n");
    assert_eq!(out.terminal, b"A\0C\0\n\0");
}

fn check_splits(page: u32, kana: bool, input: &[u8], row: &str, text: &str, observed: &str) {
    for split in 0..=input.len() {
        let mut session = Session::new(page, kana);
        session.receive(0, &input[..split]);
        session.receive(0, &input[split..]);
        assert_eq!(session.row(), row, "split {split}");
        let out = session.cutoff();
        assert_eq!(out.raw, input);
        assert_eq!(String::from_utf8(out.text).unwrap(), text);
        assert_eq!(out.terminal, row.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
        assert_eq!(out.observed, observed);
    }
}

#[cfg(windows)]
fn check_interrupted_jis_lead(
    kana: bool, tail: &[u8], tail_text: &str, row: &str, received: &str, controls: &[u32],
) {
    let prefix = b"\x1b$B$";
    let input = [&prefix[..], tail].concat();
    let text = format!("!![[ESC:\"$B\"]]!!!![[BAD:hex=24]]!!{tail_text}");
    let terminal = received.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
    let check = |out: Output, raw: &[u8], expected: &str| {
        assert_eq!(out.raw, raw);
        assert_eq!(String::from_utf8(out.text).unwrap(), expected);
        assert_eq!(out.controls, controls);
        assert_eq!(out.bells, u32::from(controls.contains(&7)));
        assert_eq!(out.observed, received);
        assert_eq!(out.terminal, terminal);
    };

    for split in 0..=input.len() {
        let mut s = Session::new(50220, kana);
        s.receive(0, &input[..split]);
        s.reject_with_status_request(&input[split..]);
        s.receive(0, &input[split..]);
        assert_eq!(s.row(), row, "split {split}, kana {kana}");
        s.eof();
        s.eof();
        check(s.cutoff(), &input, &text);
    }

    let mut s = Session::new(50220, kana);
    for byte in input.chunks(1) { s.receive(0, byte); }
    assert_eq!(s.row(), row);
    s.eof();
    s.eof();
    check(s.cutoff(), &input, &text);

    let mut s = Session::new(50220, kana);
    s.receive(0, prefix);
    let first = s.cutoff();
    assert_eq!(first.raw, prefix);
    assert_eq!(first.text, b"!![[ESC:\"$B\"]]!!!![[FRG:hex=24]]!!");
    s.begin(3);
    s.receive(0, tail);
    check(s.cutoff(), tail, tail_text);
    assert_eq!(s.row(), row);
}

#[cfg(windows)]
fn recorded_string(page: u32, kana: bool, chunks: &[(u32, &[u8])], visible: &str, eof: bool) -> String {
    let mut s = Session::new(page, kana);
    for &(source, bytes) in chunks { s.receive(source, bytes); }
    if !visible.is_empty() { assert_eq!(s.row(), visible); }
    assert_eq!(s.output.observed, visible);
    assert!(s.output.terminal.is_empty());
    let delivered = s.output.text.len();
    if eof { s.eof(); s.eof(); }
    let out = s.cutoff();
    assert_eq!(out.raw, chunks.iter().flat_map(|(_, bytes)| bytes.iter().copied()).collect::<Vec<_>>());
    assert_eq!(out.text.len(), delivered);
    assert_eq!(out.terminal, visible.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    String::from_utf8(out.text).unwrap()
}

const CONTROL_STRINGS: [(u8, &str); 5] =
    [(b']', "OSC"), (b'P', "DCS"), (b'X', "SOS"), (b'^', "PM"), (b'_', "APC")];

#[test]
fn string_boundaries_preserve_each_recording_and_bell_at_every_split() {
    for (intro, family) in CONTROL_STRINGS {
        let prefix = [27, intro, b'x'];
        let fragment = format!("!![[FRG:hex=1B{intro:02X}78]]!!");
        let bell = if intro == b']' {
            "!![[OSC:\"x\",end=BEL]]!!".to_owned()
        } else {
            format!("!![[{family}:\"x\\u0007\",end=ST]]!!")
        };
        for (tail, marker) in [
            (&b"\x1b\\"[..], format!("!![[{family}:\"x\",end=ST]]!!")),
            (if intro == b']' { b"\x07".as_slice() } else { b"\x07\x1b\\" }, bell),
            (b"\x18", format!("{fragment}!![[CAN]]!!")),
            (b"\x1a", format!("{fragment}!![[SUB]]!!")),
            (b"\x1b[31m", format!("{fragment}!![[SGR:31]]!!")),
            (b"\xff\x1b\\", format!("{fragment}!![[BAD:hex=FF]]!!!![[FRG:hex=1B5C]]!!")),
        ] {
            let input = [prefix.as_slice(), tail, b"Z\x07"].concat();
            for split in 0..=input.len() {
                let mut s = Session::new(0, false);
                s.receive(0, &input[..split]);
                s.receive(0, &input[split..]);
                assert_eq!(s.row(), "Z");
                let out = s.cutoff();
                assert_eq!(out.raw, input);
                assert_eq!(out.text, format!("{marker}Z!![[BEL]]!!").as_bytes(), "{family} split {split}");
                assert_eq!(out.terminal, b"Z\0");
                assert_eq!(out.bells, 1);
            }
        }
        let mut s = Session::new(0, false);
        s.receive(0, &prefix);
        let first = s.cutoff();
        assert_eq!(first.raw, prefix);
        assert_eq!(first.text, fragment.as_bytes());
        assert!(first.terminal.is_empty());
        assert_eq!(first.bells, 0);
        s.begin(3);
        s.receive(0, b"y\x1b\\Z");
        s.eof();
        s.eof();
        assert_eq!(s.row(), "Z");
        let last = s.cutoff();
        assert_eq!(last.raw, b"y\x1b\\Z");
        assert_eq!(last.text, b"!![[FRG:hex=791B5C]]!!Z");
        assert_eq!(last.terminal, b"Z\0");
        assert_eq!(last.bells, 0);
    }
}

#[test]
#[cfg(windows)]
fn only_a_real_string_terminator_keeps_the_escape_in_the_string() {
    for (page, kana) in [(0, false), (932, false), (932, true), (50220, false), (50220, true)] {
        for (intro, name) in CONTROL_STRINGS {
            let interrupted = format!("!![[FRG:hex=1B{intro:02X}78]]!!!![[FRG:hex=1B]]!!!![[BAD:hex=FF]]!!");
            for (last, expected) in [
                (0xff, format!("{interrupted}q")),
                (b'\\', format!("!![[{name}:\"x\",end=ST]]!!q")),
            ] {
                let input = [27, intro, b'x', 27, last, b'q'];
                for split in 0..=input.len() {
                    let chunks = [(0, &input[..split]), (0, &input[split..])];
                    assert_eq!(recorded_string(page, kana, &chunks, "q", false), expected, "page={page}, kana={kana}, split={split}");
                }
                let bytes = input.chunks(1).map(|item| (0, item)).collect::<Vec<_>>();
                assert_eq!(recorded_string(page, kana, &bytes, "q", false), expected);
            }
            let input = [27, intro, b'x', 27, 0xff];
            let chunks = [(0, &input[..]), (1, &b"X"[..]), (0, &b"q"[..])];
            assert_eq!(recorded_string(page, kana, &chunks, "Xq", false), format!("{interrupted}Xq"));
        }
    }
}

#[test]
#[cfg(windows)]
fn a_cp932_kana_shift_distinguishes_a_new_escape_from_a_string_terminator() {
    for kana in [true, false] {
        for intro in b"]PX^_" {
            for (shift, name) in [(14, "SO"), (15, "SI")] {
                let prefix = [27, *intro, b'x', 27, shift];
                let markers = format!("!![[FRG:hex=1B{intro:02X}78]]!!!![[FRG:hex=1B]]!!!![[{name}]]!!");
                let visible = if kana && shift == 14 { "｡q" } else { "!q" };
                for (tail, row, expected) in [
                    (&b""[..], "", markers.clone()),
                    (&b"\xff!q"[..], visible, format!("{markers}!![[BAD:hex=FF]]!!{visible}")),
                ] {
                    let input = [&prefix[..], tail].concat();
                    for eof in [false, true] {
                        for split in 0..=input.len() {
                            let chunks = [(0, &input[..split]), (0, &input[split..])];
                            assert_eq!(recorded_string(932, kana, &chunks, row, eof), expected,
                                "kana={kana}, shift={name}, split={split}, eof={eof}");
                        }
                        let bytes = input.chunks(1).map(|item| (0, item)).collect::<Vec<_>>();
                        assert_eq!(recorded_string(932, kana, &bytes, row, eof), expected);
                    }
                }
            }
        }
    }
}

#[test]
#[cfg(windows)]
fn a_cp932_shift_after_resume_only_records_the_current_intervals_escape() {
    for (prefix, first, suffix, resumed, visible) in [
        (&b"\x1b]x"[..], "!![[FRG:hex=1B5D78]]!!", &b"\x1b\x0e\xff!q"[..],
            "!![[FRG:hex=1B]]!!!![[SO]]!!!![[BAD:hex=FF]]!!｡q", "｡q"),
        (b"\x0e\x1b]x\x1b", "!![[SO]]!!!![[FRG:hex=1B5D781B]]!!", b"\x0f\xff!q",
            "!![[SI]]!!!![[BAD:hex=FF]]!!!q", "!q"),
    ] {
        let mut s = Session::new(932, true);
        s.receive(0, prefix);
        let earlier = s.cutoff();
        assert_eq!(earlier.raw, prefix);
        assert_eq!(earlier.text, first.as_bytes());
        s.begin(3);
        s.receive(0, suffix);
        let later = s.cutoff();
        assert_eq!(later.raw, suffix);
        assert_eq!(later.text, resumed.as_bytes());
        assert_eq!(later.observed, visible);
        assert_eq!(later.terminal, visible.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    }
}

#[test]
#[cfg(windows)]
fn invalid_jis_bytes_are_final_before_cutoff_eof_or_other_source_input() {
    for kana in [false, true] {
        check_interrupted_jis_lead(kana, b"\xff", "!![[BAD:hex=FF]]!!", "��", "��", &[]);
        check_interrupted_jis_lead(kana, b" ", "!![[BAD:hex=20]]!!", "��", "��", &[]);
        let mut s = Session::new(50220, kana);
        s.receive(0, b"\x1b$B$\xff");
        assert_eq!(s.row(), "��");
        assert_eq!(s.output.observed, "��");
        s.receive(1, b"X");
        s.receive(0, b"$\"");
        assert_eq!(s.row(), "��Xあ");
        let out = s.cutoff();
        assert_eq!(out.raw, b"\x1b$B$\xffX$\"");
        assert_eq!(String::from_utf8(out.text).unwrap(),
            r#"!![[ESC:"$B"]]!!!![[BAD:hex=24]]!!!![[BAD:hex=FF]]!!Xあ"#);
        assert_eq!(out.terminal, "��Xあ".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
        assert_eq!(out.observed, "��Xあ");
    }
}

#[test]
#[cfg(windows)]
fn an_invalid_cp932_lead_ends_csi_before_kana_decoding_resumes() {
    check_splits(932, true, b"\x0e\x1b[3\x82!q", "｡q",
        "!![[SO]]!!!![[FRG:hex=1B5B33]]!!!![[BAD:hex=82]]!!｡q", "｡q");
}

#[test]
#[cfg(windows)]
fn an_invalid_jis_control_final_preserves_the_next_two_kanji() {
    for kana in [false, true] {
        check_splits(50220, kana, b"\x1b$B\x1b(\xff$\"$$\x1b(Bq", "あいq",
            r#"!![[ESC:"$B"]]!!!![[FRG:hex=1B28]]!!!![[BAD:hex=FF]]!!あい!![[ESC:"(B"]]!!q"#, "あいq");
        check_splits(50220, kana, b"\x1b$B\x1b[3\xff$\"$$\x1b(Bq", "あいq",
            r#"!![[ESC:"$B"]]!!!![[FRG:hex=1B5B33]]!!!![[BAD:hex=FF]]!!あい!![[ESC:"(B"]]!!q"#, "あいq");
    }
}

#[test]
#[cfg(windows)]
fn a_control_ending_in_invalid_input_resumes_in_the_original_repertoire() {
    for (page, prefix, tail, first_text, resumed_text, row) in [
        (50220, &b"\x1b$B\x1b("[..], &b"\xff$\"\x1b(Bq"[..],
            r#"!![[ESC:"$B"]]!!!![[FRG:hex=1B28]]!!"#,
            r#"X!![[BAD:hex=FF]]!!あ!![[ESC:"(B"]]!!q"#, "Xあq"),
        (932, b"\x0e\x1b[3\x82", b"!q",
            "!![[SO]]!!!![[FRG:hex=1B5B3382]]!!", "X｡q", "X｡q"),
    ] {
        let mut s = Session::new(page, true);
        s.receive(0, prefix);
        let first = s.cutoff();
        assert_eq!(first.raw, prefix);
        assert_eq!(String::from_utf8(first.text).unwrap(), first_text);
        s.begin(3);
        s.receive(1, b"X");
        s.reject_with_status_request(tail);
        for byte in tail.chunks(1) { s.receive(0, byte); }
        s.eof();
        s.eof();
        let out = s.cutoff();
        assert_eq!(out.raw, [&b"X"[..], tail].concat());
        assert_eq!(String::from_utf8(out.text).unwrap(), resumed_text);
        assert_eq!(out.observed, row);
        assert_eq!(s.row(), row);
        assert_eq!(out.terminal, row.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    }
}

#[test]
#[cfg(windows)]
fn a_malformed_jis_trail_starts_its_own_unit() {
    for kana in [false, true] {
        check_interrupted_jis_lead(kana, b"\xff$\"\x1b(Bq",
            r#"!![[BAD:hex=FF]]!!あ!![[ESC:"(B"]]!!q"#, "��あq", "��あq", &[]);
        check_interrupted_jis_lead(kana, b" $\"\x1b(Bq",
            r#"!![[BAD:hex=20]]!!あ!![[ESC:"(B"]]!!q"#, "��あq", "��あq", &[]);
    }
}

#[test]
#[cfg(windows)]
fn jis_reprocesses_invalid_trails_but_keeps_undefined_pairs_whole() {
    for kana in [false, true] {
        for byte in std::iter::once(0x20).chain(0x80..=0xff) {
            let mut s = Session::new(50220, kana);
            let input = [27, b'$', b'B', b'$', byte, b'$', b'"'];
            s.receive(0, &input[..5]);
            assert_eq!(s.row(), "��", "byte {byte:02X}, kana {kana}");
            s.receive(0, &input[5..]);
            let out = s.cutoff();
            assert_eq!(out.raw, input);
            assert_eq!(String::from_utf8(out.text).unwrap(),
                format!(r#"!![[ESC:"$B"]]!!!![[BAD:hex=24]]!!!![[BAD:hex={byte:02X}]]!!あ"#));
            assert_eq!(out.observed, "��あ");
            assert_eq!(s.row(), "��あ");
        }
        check_splits(50220, kana, b"\x1b$B~~$\"", "�あ", r#"!![[ESC:"$B"]]!!!![[BAD:hex=7E7E]]!!あ"#, "�あ");
    }
}

#[test]
#[cfg(windows)]
fn malformed_jis_input_leaves_the_other_sources_graphics_intact() {
    for kana in [false, true] {
        let mut s = Session::new(50220, kana);
        s.receive(1, b"\x1b(0q");
        s.receive(0, b"\x1b$B$");
        s.receive(1, b"q");
        s.reject_with_status_request(b"\xff$\"");
        s.receive(0, b"\xff$\"");
        s.receive(1, b"q");
        let out = s.cutoff();
        assert_eq!(out.raw, b"\x1b(0q\x1b$B$q\xff$\"q");
        assert_eq!(String::from_utf8(out.text).unwrap(),
            r#"!![[ESC:"(0"]]!!─!![[ESC:"$B"]]!!!![[FRG:hex=24]]!!─!![[BAD:hex=FF]]!!あ─"#);
        assert_eq!(out.observed, "qq��あq");
        assert_eq!(s.row(), "──��あ─");
        assert_eq!(out.terminal, "──��あ─".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    }
}

#[test]
#[cfg(windows)]
fn a_tab_or_bell_after_a_jis_lead_keeps_its_terminal_effect_and_kanji_repertoire() {
    for kana in [false, true] {
        check_interrupted_jis_lead(kana, b"\t$\"\x1b(Bq",
            "\tあ!![[ESC:\"(B\"]]!!q", "�       あq", "�\tあq", &[9]);
        check_interrupted_jis_lead(kana, b"\x07$\"\x1b(Bq",
            "!![[BEL]]!!あ!![[ESC:\"(B\"]]!!q", "�あq", "�あq", &[7]);
    }
}

#[test]
#[cfg(windows)]
fn jis_terminal_controls_never_consume_the_next_kanji() {
    for kana in [false, true] {
        for control in (0..32).chain([127]).filter(|c| !matches!(c, 14 | 15 | 27)) {
            let mut s = Session::new(50220, kana);
            let input = [&b"\x1b$B$"[..], &[control], b"$\"\x1b(Bq"].concat();
            s.receive(0, &input);
            let out = s.cutoff();
            assert_eq!(out.raw, input);
            assert_eq!(out.controls, [u32::from(control)]);
            assert!(out.observed.ends_with("あq"), "control {control}, kana {kana}");
            assert!(out.text.starts_with(b"!![[ESC:\"$B\"]]!!!![[BAD:hex=24]]!!"));
            assert!(out.text.ends_with("あ!![[ESC:\"(B\"]]!!q".as_bytes()));
        }
    }
}

#[test]
#[cfg(windows)]
fn interleaved_jis_controls_and_escapes_retain_their_own_source_and_bytes() {
    for kana in [false, true] {
        let mut s = Session::new(50220, kana);
        s.receive(0, b"\x1b$B$");
        s.receive(1, b"X");
        s.receive(0, b"\t$\"\x1b(Bq");
        assert_eq!(s.row(), "X�      あq");
        let out = s.cutoff();
        assert_eq!(out.raw, b"\x1b$B$X\t$\"\x1b(Bq");
        assert_eq!(out.text, "!![[ESC:\"$B\"]]!!!![[FRG:hex=24]]!!X\tあ!![[ESC:\"(B\"]]!!q".as_bytes());
        assert_eq!(out.observed, "X�\tあq");
        assert_eq!(out.terminal, "X�\tあq".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());

        let mut s = Session::new(50220, kana);
        s.receive(0, b"\x1b(0q\x1b(1q\x1b[3\x1b(");
        s.receive(1, b"q");
        s.receive(0, b"Bqq");
        let out = s.cutoff();
        assert_eq!(s.row(), "──qqq");
        assert_eq!(out.raw, b"\x1b(0q\x1b(1q\x1b[3\x1b(qBqq");
        assert_eq!(out.text, concat!("!![[ESC:\"(0\"]]!!─!![[UNK:hex=1B2831]]!!─",
            "!![[FRG:hex=1B5B33]]!!!![[FRG:hex=1B28]]!!q!![[FRG:hex=42]]!!qq").as_bytes());
        assert_eq!(out.observed, "qqqqq");
    }
}

#[test]
#[cfg(windows)]
fn a_jis_lead_cannot_consume_a_line_feed_or_kana_shift() {
    check_interrupted_jis_lead(true, b"\n", "\n", "�", "�\n", &[10]);
    check_interrupted_jis_lead(true, b"\x0e1\x0f$\"", "!![[SO]]!!ｱ!![[SI]]!!あ", "�ｱあ", "�ｱあ", &[]);
}

#[test]
#[cfg(windows)]
fn a_pending_jis_escape_and_the_csi_it_cancelled_are_separate_fragments() {
    let prefix = b"\x1b[3\x1b(";
    let fragments = b"!![[FRG:hex=1B5B33]]!!!![[FRG:hex=1B28]]!!";
    for kana in [false, true] {
        for split in 0..=prefix.len() {
            let mut s = Session::new(50220, kana);
            s.receive(0, &prefix[..split]);
            s.receive(0, &prefix[split..]);
            let first = s.cutoff();
            assert_eq!(first.raw, prefix);
            assert_eq!(first.text, fragments);
            s.begin(3);
            s.receive(0, b"Bqq");
            let resumed = s.cutoff();
            assert_eq!(resumed.raw, b"Bqq");
            assert_eq!(resumed.text, b"!![[FRG:hex=42]]!!qq");
            assert_eq!(resumed.observed, "qq");
            assert_eq!(resumed.terminal, b"q\0q\0");
            assert_eq!(s.row(), "qq");
        }
        let mut s = Session::new(50220, kana);
        for byte in prefix.chunks(1) { s.receive(0, byte); }
        s.eof();
        s.eof();
        let out = s.cutoff();
        assert_eq!(out.raw, prefix);
        assert_eq!(out.text, fragments);
        assert!(out.observed.is_empty() && out.terminal.is_empty());
    }
}

#[test]
#[cfg(windows)]
fn jis_cutoff_admits_both_fragment_markers_before_releasing_the_interval() {
    let pending = |input: &[u8]| {
        let mut s = Session::new(50220, true);
        s.receive(0, input);
        let mut required = 0;
        unsafe {
            assert_eq!(tc_part_end_required(s.display.0, s.formats, s.part, &mut required), 0);
            let growth = required - tc_quota_bytes(s.display.0);
            (s, required, growth)
        }
    };
    let (_, _, single) = pending(b"\x1b[333");
    let (mut s, required, separate) = pending(b"\x1b[3\x1b(");
    assert!(separate >= single + b"!![[FRG:hex=]]!!".len() as u64);
    unsafe {
        let mut display = MaybeUninit::uninit();
        assert_eq!(tc_set_limit(s.display.0, required - 1), 0);
        assert_eq!(tc_part_end(s.display.0, s.formats, s.part, s.part + 1, 0,
            display.as_mut_ptr()), 2);
        assert_eq!(tc_set_limit(s.display.0, required), 0);
    }
    let out = s.cutoff();
    assert_eq!(out.text, b"!![[FRG:hex=1B5B33]]!!!![[FRG:hex=1B28]]!!");
    assert!(unsafe { tc_quota_bytes(s.display.0) } + out.text.len() as u64 <= required);
}

#[cfg(windows)]
fn encoded_jis(text: &str, kana: bool) -> Vec<u8> {
    let input: Vec<u16> = text.encode_utf16().collect();
    let mut encoded = vec![0u8; 64];
    let mut required = 0;
    assert_eq!(unsafe { tc_encode_legacy(50220, input.as_ptr(), input.len() as u32, u32::from(kana) * 8,
        encoded.as_mut_ptr(), encoded.len() as u32, &mut required) }, 0);
    encoded.truncate(required as usize);
    encoded
}

#[test]
#[cfg(windows)]
fn jis_g2_round_trips_the_strict_encoder_output() {
    for kana in [false, true] {
        let (kana_wire, kana_log) = if kana {
            (&b"\x0e6\x1b.A\x1bNi6\x0f"[..], r#"!![[SO]]!!ｶ!![[ESC:".A"]]!!!![[ESC:"N"]]!!éｶ!![[SI]]!!"#)
        } else {
            (&b"\xb6\x1b.A\x1bNi\xb6"[..], r#"ｶ!![[ESC:".A"]]!!!![[ESC:"N"]]!!éｶ"#)
        };
        for (text, bytes, log) in [
            ("é", &b"\x1b.A\x1bNi"[..], r#"!![[ESC:".A"]]!!!![[ESC:"N"]]!!é"#),
            ("ÿ", b"\x1b.A\x1bN\x7f", r#"!![[ESC:".A"]]!!!![[ESC:"N"]]!!ÿ"#),
            ("\u{a0}", b"\x1b.A\x1bN ", "!![[ESC:\".A\"]]!!!![[ESC:\"N\"]]!!\u{a0}"),
            ("ΐ", b"\x1b.F\x1bN@", r#"!![[ESC:".F"]]!!!![[ESC:"N"]]!!ΐ"#),
            ("éé", b"\x1b.A\x1bNi\x1bNi", r#"!![[ESC:".A"]]!!!![[ESC:"N"]]!!é!![[ESC:"N"]]!!é"#),
            ("あéあ", b"\x1b$B$\"\x1b.A\x1bNi$\"\x1b(B",
                r#"!![[ESC:"$B"]]!!あ!![[ESC:".A"]]!!!![[ESC:"N"]]!!éあ!![[ESC:"(B"]]!!"#),
            ("ｶéｶ", kana_wire, kana_log),
        ] {
            let encoded = encoded_jis(text, kana);
            assert_eq!(encoded, bytes);
            for split in (0..=encoded.len()).map(Some).chain([None]) {
                let mut s = Session::new(50220, kana);
                if let Some(at) = split {
                    s.receive(0, &encoded[..at]);
                    s.reject_with_status_request(&encoded[at..]);
                    s.receive(0, &encoded[at..]);
                } else {
                    for byte in encoded.chunks(1) { s.receive(0, byte); }
                }
                assert_eq!(s.row(), text, "kana {kana}, split {split:?}");
                s.eof();
                s.eof();
                let out = s.cutoff();
                assert_eq!(out.raw, bytes);
                assert_eq!(out.text, log.as_bytes());
                assert_eq!(out.terminal, text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
                assert_eq!(out.observed, text);
            }
        }
    }
}

#[test]
#[cfg(windows)]
fn jis_single_shift_requires_a_g2_designation_on_the_same_source() {
    for kana in [false, true] {
        let mut s = Session::new(50220, kana);
        s.receive(0, b"\x1b.A\x1bN");
        s.receive(1, b"\x1b.Z\x1bNi");
        s.receive(0, b"i");
        s.eof();
        let out = s.cutoff();
        assert_eq!(s.row(), "ié");
        assert_eq!(out.raw, b"\x1b.A\x1bN\x1b.Z\x1bNii");
        assert_eq!(out.text, concat!(r#"!![[ESC:".A"]]!!!![[ESC:"N"]]!!"#,
            "!![[UNK:hex=1B2E5A]]!!!![[UNK:hex=1B4E]]!!ié").as_bytes());
        assert_eq!(out.terminal, [b'i', 0, 0xe9, 0]);
        assert_eq!(out.observed, "ié");
    }
}

#[test]
#[cfg(windows)]
fn jis_g2_is_independent_of_dec_graphics_and_reverts_after_one_character() {
    for kana in [false, true] {
        check_splits(50220, kana, b"\x1b.\x07A\x1b\x7fNi", "é",
            "!![[FRG:hex=1B2E]]!!!![[BEL]]!!!![[FRG:hex=41]]!!!![[FRG:hex=1B]]!!!![[DEL]]!!!![[FRG:hex=4E]]!!é",
            "\x7fé");
        check_splits(50220, kana, b"\x1b(0q\x1b.F\x1bNqq\x1bNiqq", "─ρ─ι──",
            r#"!![[ESC:"(0"]]!!─!![[ESC:".F"]]!!!![[ESC:"N"]]!!ρ─!![[ESC:"N"]]!!ι──"#, "qρqιqq");
        check_splits(50220, kana, b"\x1b.A\x1bN\x7f\x7fq", "ÿq",
            r#"!![[ESC:".A"]]!!!![[ESC:"N"]]!!ÿ!![[DEL]]!!q"#, "ÿ\x7fq");
    }
    check_splits(50220, false, b"\x1b)0\x0eq\x1b.F\x1bNqq\x0fq", "─ρ─q",
        r#"!![[ESC:")0"]]!!!![[SO]]!!─!![[ESC:".F"]]!!!![[ESC:"N"]]!!ρ─!![[SI]]!!q"#, "qρqq");
}

#[test]
#[cfg(windows)]
fn jis_g2_preserves_completed_shifts_and_fragments_only_unfinished_escapes() {
    for kana in [false, true] {
        let mut s = Session::new(50220, kana);
        s.receive(0, b"\x1b.");
        let prefix = s.cutoff();
        assert_eq!(prefix.raw, b"\x1b.");
        assert_eq!(prefix.text, b"!![[FRG:hex=1B2E]]!!");
        s.begin(3);
        s.receive(0, b"A\x1b");
        let designation = s.cutoff();
        assert_eq!(designation.raw, b"A\x1b");
        assert_eq!(designation.text, b"!![[FRG:hex=41]]!!!![[FRG:hex=1B]]!!");
        s.begin(5);
        s.receive(0, b"N");
        let shift = s.cutoff();
        assert_eq!(shift.raw, b"N");
        assert_eq!(shift.text, b"!![[FRG:hex=4E]]!!");
        assert!(shift.terminal.is_empty());
        assert_eq!(shift.decoded, [(27, 0)]);
        s.begin(7);
        s.receive(0, b"i\x1bN");
        let shifted = s.cutoff();
        assert_eq!(shifted.raw, b"i\x1bN");
        assert_eq!(shifted.text, r#"é!![[ESC:"N"]]!!"#.as_bytes());
        assert_eq!(shifted.terminal, [0xe9, 0]);
        s.begin(9);
        s.receive(1, b"\x1b.F\x1bN@");
        s.reject_with_status_request(b"\x1b.F\x1bN@");
        s.receive(0, b"\x7fi");
        s.eof();
        s.eof();
        let out = s.cutoff();
        assert_eq!(out.raw, b"\x1b.F\x1bN@\x7fi");
        assert_eq!(out.text, r#"!![[ESC:".F"]]!!!![[ESC:"N"]]!!ΐÿi"#.as_bytes());
        assert_eq!(out.decoded, [(27, 1), (27, 1), (0x390, 3), (0xff, 2), (b'i' as u32, 2)]);
        assert_eq!(out.terminal, [0x90, 3, 0xff, 0, b'i', 0]);
        assert_eq!(s.row(), "éΐÿi");
    }
}

#[test]
#[cfg(windows)]
fn jis_g2_eof_never_invents_a_character_for_an_unused_shift() {
    for kana in [false, true] {
        for (input, text, completed) in [
            (&b"\x1b."[..], "!![[FRG:hex=1B2E]]!!", 0),
            (b"\x1b.A\x1b", r#"!![[ESC:".A"]]!!!![[FRG:hex=1B]]!!"#, 1),
            (b"\x1b.A\x1bN", r#"!![[ESC:".A"]]!!!![[ESC:"N"]]!!"#, 2),
        ] {
            let mut s = Session::new(50220, kana);
            s.receive(0, input);
            s.eof();
            s.eof();
            let out = s.cutoff();
            assert_eq!(out.raw, input);
            assert_eq!(out.text, text.as_bytes());
            assert!(out.terminal.is_empty());
            assert_eq!(out.decoded, vec![(27, 0); completed]);
        }
    }
}

#[test]
#[cfg(windows)]
fn unknown_jis_designators_leave_the_character_set_unchanged() {
    for kana in [false, true] {
        check_splits(50220, kana, b"\x1b(0q\x1b(1q", "──",
            r#"!![[ESC:"(0"]]!!─!![[UNK:hex=1B2831]]!!─"#, "qq");
        check_splits(50220, kana, b"\x1b(0q\x1b(Zq", "──",
            r#"!![[ESC:"(0"]]!!─!![[UNK:hex=1B285A]]!!─"#, "qq");
        check_splits(50220, kana, b"\x1b$B\x1b$Z\x1b$(Z\x1b&Z$\"", "あ",
            r#"!![[ESC:"$B"]]!!!![[UNK:hex=1B245A]]!!!![[UNK:hex=1B24285A]]!!!![[UNK:hex=1B265A]]!!あ"#,
            "あ");
    }
}

#[test]
#[cfg(windows)]
fn del_interrupts_the_jis_ascii_return_without_ending_it() {
    for kana in [false, true] {
        check_splits(50220, kana, b"\x1b$B$\"\x1b(\x7fBqq", "あqq",
            r#"!![[ESC:"$B"]]!!あ!![[FRG:hex=1B28]]!!!![[DEL]]!!!![[FRG:hex=42]]!!qq"#, "あ\x7fqq");
        check_splits(50220, kana, b"\x1b$\x7fB$\"", "あ",
            "!![[FRG:hex=1B24]]!!!![[DEL]]!!!![[FRG:hex=42]]!!あ", "\x7fあ");
        check_splits(50220, kana, b"\x1b(0\x1b$B$\"\x1b(\x7fBqq", "あqq",
            r#"!![[ESC:"(0"]]!!!![[ESC:"$B"]]!!あ!![[FRG:hex=1B28]]!!!![[DEL]]!!!![[FRG:hex=42]]!!qq"#,
            "あ\x7fqq");
    }
}

#[test]
#[cfg(windows)]
fn a_retried_cp932_byte_records_its_kana_only_in_the_resumed_part() {
    let mut session = Session::new(932, true);
    session.receive(0, b"\x0e\x1b[3\x82");
    let before = session.cutoff();
    assert_eq!(before.text, b"!![[SO]]!!!![[FRG:hex=1B5B3382]]!!");
    session.begin(3);
    session.receive(0, b"!");
    session.eof();
    let after = session.cutoff();
    assert_eq!(after.raw, b"!");
    assert_eq!(after.text, "｡".as_bytes());
    assert_eq!(after.observed, "｡");
    assert_eq!(session.row(), "｡");
}

#[test]
#[cfg(windows)]
fn a_vt_sequence_never_bypasses_the_legacy_codec_for_high_bytes() {
    for (page, kana, byte, expected) in [
        (50220, false, 0xff, '�'), (50220, false, 0xb1, 'ｱ'), (50220, true, 0xb1, '�'),
        (932, false, 0xb1, 'ｱ'),
    ] {
        let mut session = Session::new(page, kana);
        session.receive(0, b"\x1b)");
        session.receive(0, &[byte]);
        let out = session.cutoff();
        assert_eq!(out.decoded.last(), Some(&(expected as u32, 0)), "page {page}, kana {kana}, byte {byte:02X}");
        assert_eq!(out.raw, [27, b')', byte]);
    }
}

#[test]
#[cfg(windows)]
fn high_bytes_after_pending_jis_designations_use_the_selected_codec() {
    for kana in [false, true] {
        // ESC ) is already handled by the terminal, without JIS lookahead.
        for (prefix, hex) in [
            (&b"\x1b)"[..], "1B29"), (b"\x1b", "1B"), (b"\x1b(", "1B28"),
            (b"\x1b$", "1B24"), (b"\x1b$(", "1B2428"), (b"\x1b&", "1B26"),
            (b"\x1b.", "1B2E"),
        ] {
            for byte in 0x80..=0xff {
                let input = [prefix, &[byte, b'q']].concat();
                let (scalar, text) = if !kana && (0xa1..=0xdf).contains(&byte) {
                    let scalar = 0xff61 + u32::from(byte - 0xa1);
                    (scalar, char::from_u32(scalar).unwrap().to_string())
                } else {
                    (0xfffd, format!("!![[BAD:hex={byte:02X}]]!!"))
                };
                let representative = matches!(byte, 0x9b | 0xb1 | 0xff);
                for split in 0..=if representative { input.len() } else { 0 } {
                    let mut s = Session::new(50220, kana);
                    s.receive(0, &input[..split]);
                    if representative {
                        s.reject_with_status_request(&input[split..]);
                    }
                    s.receive(0, &input[split..]);
                    s.eof();
                    let out = s.cutoff();
                    assert_eq!(out.raw, input);
                    assert_eq!(String::from_utf8(out.text).unwrap(), format!("!![[FRG:hex={hex}]]!!{text}q"),
                        "kana {kana}, byte {byte:02X}, split {split}");
                    // The parser consumes the malformed final. The decoder
                    // observation still reports its scalar before graphics.
                    assert_eq!(&out.decoded[prefix.len()..], [(scalar, 0), (113, 2)]);
                    assert_eq!(out.observed, "q");
                    assert_eq!(s.row(), "q");
                    assert_eq!(out.terminal, b"q\0");
                }
            }
        }
    }
}

#[test]
#[cfg(windows)]
fn interrupted_jis_designations_survive_recording_and_source_boundaries() {
    for kana in [false, true] {
        let mut s = Session::new(50220, kana);
        let input = b"\x1b$B$\"\x1b(\x7f";
        for byte in input.chunks(1) { s.receive(0, byte); }
        let first = s.cutoff();
        assert_eq!(first.raw, input);
        assert_eq!(first.text, "!![[ESC:\"$B\"]]!!あ!![[FRG:hex=1B28]]!!!![[DEL]]!!".as_bytes());
        assert_eq!(first.controls, [127]);
        assert_eq!(first.terminal, [0x42, 0x30]);
        s.begin(3);
        s.receive(1, b"\x1b(0q");
        s.reject_with_status_request(b"Bqq");
        s.receive(0, b"Bqq");
        s.eof();
        s.eof();
        let resumed = s.cutoff();
        assert_eq!(resumed.raw, b"\x1b(0qBqq");
        assert_eq!(resumed.text, "!![[ESC:\"(0\"]]!!─!![[FRG:hex=42]]!!qq".as_bytes());
        assert_eq!(resumed.observed, "qqq");
        assert_eq!(s.row(), "あ─qq");
        assert_eq!(resumed.terminal, "─qq".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());

        let mut s = Session::new(50220, kana);
        s.receive(0, b"\x1b(");
        let first = s.cutoff();
        assert_eq!(first.raw, b"\x1b(");
        assert_eq!(first.text, b"!![[FRG:hex=1B28]]!!");
        s.begin(3);
        s.receive(1, b"X");
        s.reject_with_status_request(b"\xb1q");
        s.receive(0, b"\xb1");
        s.receive(0, b"q");
        s.eof();
        let resumed = s.cutoff();
        let (scalar, text) = if kana { (0xfffd, "X!![[BAD:hex=B1]]!!q") } else { (0xff71, "Xｱq") };
        assert_eq!(resumed.raw, b"X\xb1q");
        assert_eq!(resumed.text, text.as_bytes());
        assert_eq!(resumed.decoded, [(88, 3), (27, 2), (40, 0), (scalar, 0), (113, 2)]);
        assert_eq!(s.row(), "Xq");
        assert_eq!(resumed.terminal, b"X\0q\0");
    }
}

#[test]
#[cfg(windows)]
fn jis_ascii_return_also_restores_terminal_g0() {
    check_splits(50220, true, b"\x1b(0q\x1b(Bq", "─q",
        r#"!![[ESC:"(0"]]!!─!![[ESC:"(B"]]!!q"#, "qq");
    check_splits(50220, true, b"\x1b(0\x1b$B$\"\x1b(Bqq", "あqq",
        r#"!![[ESC:"(0"]]!!!![[ESC:"$B"]]!!あ!![[ESC:"(B"]]!!qq"#, "あqq");
    check_splits(50220, true, b"\x1b(0\x1b$B$\"\x1b[3\x1b(Bqq", "あqq",
        r#"!![[ESC:"(0"]]!!!![[ESC:"$B"]]!!あ!![[FRG:hex=1B5B33]]!!!![[ESC:"(B"]]!!qq"#, "あqq");
}

#[test]
#[cfg(windows)]
fn a_jis_designation_cancels_the_control_it_interrupts() {
    check_splits(50220, true, b"\x1b[3\x1b$B$\"\x1b(Bq", "あq",
        r#"!![[FRG:hex=1B5B33]]!!!![[ESC:"$B"]]!!あ!![[ESC:"(B"]]!!q"#, "あq");
    check_splits(50220, false, b"\x1b(0\x1b$B$\"\x1b]0;\x1b(Bqq", "あqq",
        r#"!![[ESC:"(0"]]!!!![[ESC:"$B"]]!!あ!![[FRG:hex=1B5D303B]]!!!![[ESC:"(B"]]!!qq"#, "あqq");
}

#[test]
#[cfg(windows)]
fn jis_without_kana_shifts_preserves_the_selected_terminal_set_on_ascii_return() {
    check_splits(50220, false, b"\x1b)0\x1b$B$\"\x0e\x1b[3\x1b(Bq\x0fq", "あ─q",
        r#"!![[ESC:")0"]]!!!![[ESC:"$B"]]!!あ!![[SO]]!!!![[FRG:hex=1B5B33]]!!!![[ESC:"(B"]]!!─!![[SI]]!!q"#,
        "あqq");
}

#[test]
#[cfg(windows)]
fn cp932_control_string_shifts_do_not_change_the_subsequent_kana_or_terminal_set() {
    check_splits(932, true, b"\x1b]0;\x0e\x07!X", "!X",
        r#"!![[OSC:0,"\u000E",end=BEL]]!!!X"#, "!X");
    check_splits(932, true, b"\x1b)0\x0e1q\x0fq", "ｱqq",
        r#"!![[ESC:")0"]]!!!![[SO]]!!ｱq!![[SI]]!!q"#, "ｱqq");
    check_splits(932, false, b"\x1b)0\x0e1q\x0fq", "1─q",
        r#"!![[ESC:")0"]]!!!![[SO]]!!1─!![[SI]]!!q"#, "1qq");
}

#[test]
fn an_unexpected_graphic_at_an_escape_or_csi_is_logged_but_never_printed_or_repeated() {
    for (prefix, hex) in [("\x1b", "1B"), ("\x1b)", "1B29"), ("\x1b[", "1B5B")] {
        let input = format!("{prefix}界q");
        check_splits(0, false, input.as_bytes(), "q", &format!("!![[FRG:hex={hex}]]!!界q"), "q");
    }
    check_splits(0, false, "\x1b[3あmZ".as_bytes(), "mZ", "!![[FRG:hex=1B5B33]]!!あmZ", "mZ");
    check_splits(0, false, "A\x1b[界\x1b[1b".as_bytes(), "AA",
        "A!![[FRG:hex=1B5B]]!!界!![[REP:1]]!!", "A");

    let mut s = Session::new(0, false);
    s.receive(0, "\x1b[31界mABC\x1b[6n".as_bytes());
    let (line, cells) = s.line(0);
    assert_eq!(line, "mABC");
    assert!(cells.iter().all(|cell| cell.foreground == 0));
    assert_eq!(s.output.replies, b"\x06\x1b[1;5R");
}

#[test]
#[cfg(windows)]
fn every_profile_consumes_one_decoded_graphic_and_keeps_the_following_byte() {
    for page in encodings::PROFILE_PAGES {
        let (bytes, scalar, spelling) = match page {
            0 => (&b"\xff"[..], '�', "!![[BAD:hex=FF]]!!".to_owned()),
            932 => (&b"\x82\xa0"[..], 'あ', "あ".to_owned()),
            936 => (&b"\xd6\xd0"[..], '中', "中".to_owned()),
            949 => (&b"\xb0\xa1"[..], '가', "가".to_owned()),
            950 => (&b"\xa4\xa4"[..], '中', "中".to_owned()),
            51932 => (&b"\xa4\xa2"[..], 'あ', "あ".to_owned()),
            50220 => (&b"\xb1"[..], 'ｱ', "ｱ".to_owned()),
            _ => {
                // Independent 0xFF mappings from Windows MultiByteToWideChar
                // (MB_ERR_INVALID_CHARS) and ISO 8859-10, -11 and -14.
                let scalar = match page {
                    437 | 737 | 775 | 850 | 852 | 855 | 857 | 860..=863 | 865 | 866 | 869 => '\u{a0}',
                    864 | 874 | 1253 | 1255 | 28596..=28598 | 28601 => '�',
                    1250 | 1257 | 28592..=28594 => '˙',
                    1251 => 'я',
                    1252 | 1254 | 1258 | 28591 | 28599 | 28604 | 28605 => 'ÿ',
                    1256 => 'ے',
                    20866 => 'Ъ',
                    28595 => 'џ',
                    28600 => 'ĸ',
                    28603 => '’',
                    _ => panic!("missing 0xFF mapping for page {page}"),
                };
                let spelling = if scalar == '�' { "!![[BAD:hex=FF]]!!".to_owned() } else { scalar.to_string() };
                let mut plain = Session::new(page, false);
                plain.receive(0, &[0xff]);
                let out = plain.cutoff();
                assert_eq!(out.decoded, [(scalar as u32, 2)], "page {page}");
                assert_eq!(out.text, spelling.as_bytes(), "page {page}");
                (&b"\xff"[..], scalar, spelling)
            }
        };
        let input = [&b"\x1b["[..], bytes, b"q"].concat();
        for split in 0..=input.len() {
            let mut s = Session::new(page, false);
            s.receive(0, &input[..split]);
            s.reject_with_status_request(&input[split..]);
            s.receive(0, &input[split..]);
            s.eof();
            s.eof();
            assert_eq!(s.row(), "q", "page {page}, split {split}");
            let out = s.cutoff();
            assert_eq!(out.raw, input);
            assert_eq!(out.text, format!("!![[FRG:hex=1B5B]]!!{spelling}q").as_bytes());
            assert_eq!(out.terminal, b"q\0");
            assert_eq!(&out.decoded[2..], [(scalar as u32, 0), (113, 2)]);
            assert_eq!(out.observed, "q");
        }
    }
}

#[test]
fn a_consumed_format_mark_does_not_need_another_display_slot_in_admission() {
    let mut s = Session::new(0, false);
    let full = format!("A{}", "\u{feff}".repeat(256));
    s.receive(0, full.as_bytes());
    s.expect_rejection("\u{feff}".as_bytes(), 0, 3);
    s.receive(0, "\x1b[\u{feff}q".as_bytes());
    assert_eq!(s.row(), format!("{full}q"));
    let out = s.cutoff();
    assert_eq!(out.text, format!("{full}!![[FRG:hex=1B5B]]!!\u{feff}q").as_bytes());
    assert_eq!(out.observed, format!("{full}q"));
}

#[test]
fn csi_recovery_respects_decoded_boundaries_and_string_handoff() {
    check_splits(0, false, "\x1b[\u{a0}q".as_bytes(), "q", "!![[FRG:hex=1B5B]]!!\u{a0}q", "q");
    check_splits(0, false, "\x1b[�q".as_bytes(), "q", "!![[FRG:hex=1B5B]]!!�q", "q");
    check_splits(0, false, b"\x1b[\xe3\x81q", "q", "!![[FRG:hex=1B5B]]!!!![[BAD:hex=E381]]!!q", "q");
    check_splits(0, false, b"\x1b[\xc0\xafq", "�q",
        "!![[FRG:hex=1B5B]]!!!![[BAD:hex=C0]]!!!![[BAD:hex=AF]]!!q", "�q");
    check_splits(0, false, "\x1b[\u{9f}mq".as_bytes(), "q",
        "!![[FRG:hex=1B5B]]!!!![[CTL:hex=C29F]]!!!![[FRG:hex=6D]]!!q", "q");
    for (byte, family) in CONTROL_STRINGS {
        let intro = char::from(byte);
        check_splits(0, false, format!("\x1b{intro}界\x1b\\q").as_bytes(), "q",
            &format!("!![[{family}:\"界\",end=ST]]!!q"), "q");
        check_splits(0, false, format!("\x1b{intro}界\x1b[界q").as_bytes(), "q",
            &format!("!![[FRG:hex=1B{byte:02X}E7958C]]!!!![[FRG:hex=1B5B]]!!界q"), "q");
    }
}

#[test]
fn csi_interruption_survives_an_intervening_source_and_a_partial_character_at_eof() {
    for source in [0, 1] {
        let mut s = Session::new(0, false);
        s.receive(source, b"\x1b[\xe7");
        s.receive(1 - source, b"X");
        s.receive(source, b"\x95\x8cq\x1b[\xe3\x81");
        s.eof();
        s.eof();
        assert_eq!(s.row(), "Xq");
        let out = s.cutoff();
        assert_eq!(out.raw, b"\x1b[\xe7X\x95\x8cq\x1b[\xe3\x81");
        assert_eq!(out.text, b"!![[FRG:hex=1B5BE7]]!!X!![[FRG:hex=958C]]!!q!![[FRG:hex=1B5BE381]]!!");
        assert_eq!(out.terminal, b"X\0q\0");
        assert_eq!(out.decoded[3], ('界' as u32, source));
        assert_eq!(out.decoded.last(), Some(&(0xfffd, source)));
        assert_eq!(out.observed, "Xq");
    }
}

#[test]
fn a_character_split_across_a_pause_is_hidden_only_when_it_interrupts_csi() {
    let mut s = Session::new(0, false);
    s.cutoff();
    s.receive(0, b"\xc3");
    s.begin(3);
    s.receive(0, b"\xa9\n");
    let resumed = s.cutoff();
    assert_eq!(resumed.raw, b"\xa9\n");
    assert_eq!(resumed.text, b"!![[FRG:hex=A9]]!!\n");
    assert_eq!(resumed.terminal, [0xe9, 0, 10, 0]);
    assert_eq!(s.row(), "é");

    let mut s = Session::new(0, false);
    s.receive(0, b"\x1b[3\xc3");
    let first = s.cutoff();
    assert_eq!(first.text, b"!![[FRG:hex=1B5B33C3]]!!");
    s.begin(3);
    s.receive(0, b"\xa9m");
    let resumed = s.cutoff();
    assert_eq!(resumed.raw, b"\xa9m");
    assert_eq!(resumed.text, b"!![[FRG:hex=A9]]!!m");
    assert_eq!(s.row(), "m");
    assert_eq!(resumed.observed, "m");
    assert_eq!(resumed.terminal, b"m\0");
    check_splits(0, false, b"\x1b[3\xffm\xef\xbf\xbd", "m�",
        "!![[FRG:hex=1B5B33]]!!!![[BAD:hex=FF]]!!m�", "m�");
}

#[test]
#[cfg(windows)]
fn interrupted_jis_designations_affect_only_their_own_source() {
    let mut s = Session::new(50220, true);
    s.receive(0, b"\x1b(");
    s.receive(1, b"q");
    s.receive(0, b"0q");
    let out = s.cutoff();
    assert_eq!(out.raw, b"\x1b(q0q");
    assert_eq!(String::from_utf8(out.text).unwrap(), "!![[FRG:hex=1B28]]!!q!![[FRG:hex=30]]!!─");
    assert_eq!(s.row(), "q─");
    s.receive(0, b"\x1b(");
    s.begin(3);
    s.receive(0, b"Bq");
    let resumed = s.cutoff();
    assert_eq!(resumed.raw, b"Bq");
    assert_eq!(resumed.text, b"!![[FRG:hex=42]]!!q");
    assert_eq!(s.row(), "q─q");
    check_splits(50220, true, b"\x1b(\x070q", "─",
        "!![[FRG:hex=1B28]]!!!![[BEL]]!!!![[FRG:hex=30]]!!─", "q");
}

#[test]
#[cfg(windows)]
fn a_kana_shift_inside_csi_keeps_the_terminal_selection_and_its_own_marker() {
    check_splits(932, true, b"\x1b)0\x1b[3\x0e1m1q\x0fq", "ｱqq",
        r#"!![[ESC:")0"]]!!!![[FRG:hex=1B5B33]]!!!![[SO]]!!!![[FRG:hex=316D]]!!ｱq!![[SI]]!!q"#,
        "ｱqq");
}

#[test]
#[cfg(windows)]
fn a_jis_kana_shift_inside_a_designation_does_not_invoke_terminal_g1() {
    check_splits(50220, true, b"\x1b)0\x1b(\x0eB\x0fq", "q",
        r#"!![[ESC:")0"]]!!!![[FRG:hex=1B28]]!!!![[SO]]!!!![[FRG:hex=42]]!!!![[SI]]!!q"#,
        "q");
}

#[test]
#[cfg(windows)]
fn a_string_terminator_interrupts_the_pending_jis_payload_character() {
    check_splits(50220, true, b"\x1b$B\x1b]$\x07$\"", "あ",
        r#"!![[ESC:"$B"]]!!!![[FRG:hex=1B5D]]!!!![[BAD:hex=24]]!!!![[FRG:hex=07]]!!あ"#,
        "あ");
}

#[test]
#[cfg(windows)]
fn refused_eof_preserves_both_remote_tails_in_data_then_stderr_order() {
    for (page, data, data_text, stderr, stderr_text, eof_text) in [
        (0, &b"\xef\xbb\xbfA\xc3"[..], "A", &b"\xef\xbb\xbfB\xe3\x81"[..],
            "!![[FRG:hex=C3]]!!B", "!![[FRG:hex=E381]]!!"),
        (50220, b"A\x1b$B$", r#"A!![[ESC:"$B"]]!!"#, b"B\x1b$B%",
            r#"!![[FRG:hex=24]]!!B!![[ESC:"$B"]]!!"#, "!![[FRG:hex=25]]!!"),
    ] {
        let mut s = Session::new(page, false);
        s.receive(0, data);
        s.output.check_and_clear_recording(data, data_text, "");
        s.receive(1, stderr);
        s.output.check_and_clear_recording(stderr, stderr_text, "");
        s.echo(b"\xe4");
        s.output.check_and_clear_recording(b"", "", "");
        let handle = s.display.0;
        let mut estimate = 0;
        let mut refused = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_preflight(handle, 1, 0, std::ptr::null(), 0, s.receive_flags(), &mut estimate), 0);
            assert_eq!(tc_set_limit(handle, estimate - 1), 0);
            assert_eq!(tc_complete(handle, s.receive_flags(), refused.as_mut_ptr()), 2);
            let effect = refused.assume_init();
            assert_eq!((effect.observation_count, effect.text_length, effect.terminal_length), (0, 0, 0));
            assert_eq!(tc_set_limit(handle, u64::MAX), 0);
        }
        assert_eq!(s.row(), "AB");
        let start = s.output.decoded.len();
        s.eof();
        s.output.check_and_clear_recording(b"", eof_text, "");
        assert_eq!(s.row(), "AB��");
        assert_eq!(&s.output.decoded[start..], &[
            (0xfffd, OBSERVED_CHARACTER),
            (0xfffd, OBSERVED_CHARACTER | OBSERVED_STDERR),
        ]);
        let observed = s.output.decoded.len();
        s.eof();
        s.output.check_and_clear_recording(b"", "", "");
        assert_eq!(s.output.decoded.len(), observed);
        s.echo(b"\xb8\xad");
        s.output.check_and_clear_recording(b"", "", "");
        assert_eq!(s.row(), "AB��中");
        s.cutoff().check_and_clear_recording(b"", "", "AB��中");
    }
}

#[test]
#[cfg(windows)]
fn rejected_estimates_leave_every_split_character_and_eof_tail_available_once() {
    for (page, input, expected_text, tail, fragment) in [
        (0, &b"\xef\xbb\xbf\xe3\x81\x82"[..], "あ", &b"\xe3\x81"[..], "!![[FRG:hex=E381]]!!"),
        (932, b"\x82\xa0", "あ", b"\x82", "!![[FRG:hex=82]]!!"),
        (51932, b"\xa4\xa2", "あ", b"\x8f\xa1", "!![[FRG:hex=8FA1]]!!"),
        (50220, b"\x1b$B$\"", r#"!![[ESC:"$B"]]!!あ"#, b"$", "!![[FRG:hex=24]]!!"),
    ] {
        for split in 0..=input.len() {
            let mut s = Session::new(page, true);
            s.receive(0, &input[..split]);
            s.reject_with_status_request(&input[split..]);
            s.receive(0, &input[split..]);
            assert_eq!(s.row(), "あ");
            s.receive(0, tail);
            assert_eq!(s.output.text, expected_text.as_bytes());
            s.eof();
            s.eof();
            let out = s.cutoff();
            assert_eq!(out.raw, [input, tail].concat());
            assert_eq!(String::from_utf8(out.text).unwrap(), format!("{expected_text}{fragment}"));
            assert_eq!(out.observed, "あ�");
            assert_eq!(s.row(), "あ�");
        }
    }
}
