use std::{mem::MaybeUninit, slice};
use tabtty_terminal::*;

#[path = "support/effects.rs"]
mod effects;
use effects::utf16le;
#[path = "support/feed.rs"]
mod feed;
#[path = "support/handle.rs"]
mod handle;
use handle::Handle;

#[path = "support/display.rs"]
mod display;
#[path = "support/receive.rs"]
mod receive;

#[cfg(windows)]
#[path = "support/encodings.rs"]
mod encodings;

#[path = "receive_decoding/cursors.rs"]
mod cursors;

#[path = "support/formats.rs"]
pub mod formats;
use formats::{ALL_FORMATS, RAW, RECORDING_MASKS, TERMINAL, TEXT};

// Independent values from the native observation contract.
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
    fn assert_no_pending_replies(&self) {
        assert!(self.replies.is_empty(), "unexpected replies: {:?}", self.replies);
    }

    #[track_caller]
    fn check_and_clear_replies(&mut self, expected: &[u8]) {
        assert_eq!(self.replies, expected);
        self.replies.clear();
    }

    #[track_caller]
    fn check_recording(&self, raw: &[u8], text: impl AsRef<[u8]>, terminal: &str) {
        assert_eq!(self.raw, raw);
        assert_eq!(self.text, utf16le(std::str::from_utf8(text.as_ref()).unwrap()));
        assert_eq!(self.terminal, utf16le(terminal));
    }

    #[track_caller]
    fn check_and_clear_recording(&mut self, raw: &[u8], text: impl AsRef<[u8]>, terminal: &str) {
        self.check_recording(raw, text, terminal);
        self.raw.clear();
        self.text.clear();
        self.terminal.clear();
    }
}

#[derive(Clone, Copy, Debug)]
enum Playback {
    Whole,
    SplitAt(usize),
    Bytewise,
}

#[path = "support/recording_script.rs"]
mod recording_script;
use recording_script::{ExpectedReceive, RecordingScript};

impl RecordingScript<'_> {
    fn splits(&self) -> impl Iterator<Item = Playback> {
        (0..=self.input().len()).map(Playback::SplitAt)
    }

    fn splits_and_bytewise(&self) -> impl Iterator<Item = Playback> {
        self.splits().chain([Playback::Bytewise])
    }

    #[track_caller]
    fn check_split_rows(
        &self, page: u32, kana: bool, splits: impl Iterator<Item = Playback>,
        row: &str, observed: &str, between: impl Fn(&Session, usize),
    ) {
        for split in splits {
            let mut session = Session::new(page, kana);
            self.play_with(&mut session, split, &between);
            assert_eq!(session.row(), row, "split {split:?}");
            let out = session.cutoff();
            out.check_recording(b"", "", row);
            assert_eq!(out.observed, observed, "split {split:?}");
        }
    }

    #[cfg(windows)]
    #[track_caller]
    fn play_with_retry_at_split(&self, session: &mut Session, playback: Playback) {
        self.play_with(session, playback, |s, at| s.reject_with_status_request(&self.input()[at..]));
    }

    #[track_caller]
    fn play(&self, session: &mut Session, playback: Playback) {
        self.play_with(session, playback, |_, _| {});
    }

    #[track_caller]
    fn play_with(&self, session: &mut Session, playback: Playback, between: impl FnOnce(&Session, usize)) {
        match playback {
            Playback::Whole => session.receive_step(0, self.expected(0..self.input().len())),
            Playback::SplitAt(at) => {
                session.receive_step(0, self.expected(0..at));
                between(session, at);
                session.receive_step(0, self.expected(at..self.input().len()));
            }
            Playback::Bytewise => {
                for chunk in self.chunks(1) {
                    session.receive_step(0, chunk);
                }
            }
        }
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

    fn expected_text<'a>(&self, text: &'a [u8]) -> &'a [u8] {
        if self.part != 0 && self.formats & TEXT != 0 { text } else { b"" }
    }

    fn receive_flags(&self) -> u32 {
        self.terminal_flag() | OBSERVE_RECEIVE
    }

    fn begin(&mut self, part: u32) {
        assert_eq!(unsafe { tc_part_begin(self.display.0, self.formats, part) }, 0);
        self.part = part;
    }

    #[track_caller]
    fn receive_checked(&mut self, source: u32, bytes: &[u8], text: &str, terminal: &str) {
        self.receive_step(source, ExpectedReceive::new(bytes, text.as_bytes(), terminal, b""));
    }

    #[track_caller]
    fn receive_step(&mut self, source: u32, step: ExpectedReceive) {
        self.receive(source, step.input);
        self.output.check_and_clear_recording(
            if self.raw_interval() != 0 { step.input } else { b"" },
            self.expected_text(&step.text),
            if self.terminal_flag() != 0 { &step.terminal } else { "" },
        );
        self.output.check_and_clear_replies(&step.replies);
    }

    #[track_caller]
    fn check_repeated_eof(&mut self, text: &str) {
        self.eof_checked(text);
        self.eof_checked("");
    }

    fn receive(&mut self, source: u32, bytes: &[u8]) {
        self.output.assert_no_pending_replies();
        if bytes.is_empty() { return; }
        let flags = self.receive_flags();
        self.display.with_receive_plan(source, bytes, flags, self.raw_interval(), |limit, raw| unsafe {
            self.output.raw.extend_from_slice(raw);
            let result = self.display.feed_collecting_replies(source, bytes, flags);
            assert!(tc_quota_bytes(self.display.0) + u64::from(result.text_length) <= limit);
            self.output.collect(result);
        });
    }
}

impl Output {
    unsafe fn collect(&mut self, display: Effects) {
        assert_eq!(display.recording_refused, 0);
        assert!(!display.replies.is_null() && !display.text.is_null());
        assert!(!display.terminal.is_null() && !display.observations.is_null());
        self.bells += display.reserved0 >> 8;
        self.replies.extend_from_slice(slice::from_raw_parts(display.replies, display.reply_length as usize));
        self.text.extend_from_slice(slice::from_raw_parts(display.text, display.text_length as usize));
        self.terminal.extend_from_slice(slice::from_raw_parts(display.terminal, display.terminal_length as usize));
        for item in slice::from_raw_parts(display.observations, display.observation_count as usize) {
            self.decoded.push((item.scalar, item.flags));
            if item.flags & OBSERVED_CHARACTER != 0 && (item.scalar < 32 || item.scalar == 127) && item.scalar != 27 {
                self.controls.push(item.scalar);
            }
            if item.flags & OBSERVED_CHARACTER != 0 && (item.scalar >= 32 || matches!(item.scalar, 9 | 10)) {
                self.observed.push(char::from_u32(item.scalar).unwrap());
            }
        }
    }
}

impl Session {
    fn row(&self) -> String {
        unsafe { cursors::snapshot_line(&self.display.snapshot(), 0) }.0
    }

    #[track_caller]
    fn check_single_row(&self, expected: &str) {
        let view = self.display.snapshot();
        assert!(view.row_count <= 1);
        if view.row_count == 0 {
            assert!(expected.is_empty());
        } else {
            assert_eq!(unsafe { cursors::snapshot_line(&view, 0) }.0, expected);
        }
    }

    #[cfg(windows)]
    fn reject_with_status_request(&self, payload: &[u8]) {
        self.expect_rejection(&[payload, b"\x1b[6n"].concat(), 128, 4);
    }

    #[track_caller]
    fn expect_rejection(&self, rejected: &[u8], pending_replies: u32, status: i32) {
        let flags = (pending_replies << 8) | self.receive_flags();
        self.display.plan_receive(0, rejected, flags, self.raw_interval(), status);
    }

    #[track_caller]
    fn cutoff(&mut self) -> Output {
        unsafe {
            self.output.collect(effects::stop(self.display.0, self.formats, self.part, self.part + 1));
        }
        self.part = 0;
        self.take_output()
    }

    #[track_caller]
    fn take_output(&mut self) -> Output {
        self.output.assert_no_pending_replies();
        std::mem::take(&mut self.output)
    }

    #[track_caller]
    fn eof_checked(&mut self, text: &str) {
        unsafe {
            let display = effects::expect_success(|out| tc_complete(self.display.0, self.receive_flags(), out));
            self.output.collect(display);
        }
        self.output.assert_no_pending_replies();
        self.output.check_and_clear_recording(b"", self.expected_text(text.as_bytes()), "");
    }
}

#[test]
fn literal_marker_lookahead_spans_remote_sources_until_cutoff() {
    for complete in [true, false] {
        let mut s = Session::new(0, false);
        s.receive_checked(0, b"!", "", "");
        s.receive_checked(1, b"![", "", "");
        let mut required = 0;
        unsafe {
            let before = tc_quota_bytes(s.display.0);
            assert_eq!(tc_part_end_required(s.display.0, s.formats, s.part, &mut required), 0);
            assert_eq!(tc_quota_bytes(s.display.0), before);
            if !complete {
                assert_eq!(tc_set_limit(s.display.0, required - 1), 0);
                effects::end_part(s.display.0, s.formats, s.part, 2, false, 2);
                assert_eq!(tc_set_limit(s.display.0, required), 0);
            }
        }
        if complete {
            s.receive_checked(0, b"[", "!![[!![[]]!!", "");
            s.cutoff().check_recording(b"", "", "!![[");
        } else {
            s.cutoff().check_recording(b"", "!![[FRG:hex=21215B]]!!", "!![");
        }
    }
}

#[test]
fn pauses_inside_a_character_and_csi_keep_each_parts_eligible_bytes() {
    for formats in RECORDING_MASKS.into_iter().filter(|&formats| formats != 0) {
        let mut s = Session::recording(0, false, formats);
        let check_stop = |out: Output, text: &str, terminal: &str| {
            out.check_recording(b"", if formats & TEXT != 0 { text } else { "" },
                if formats & TERMINAL != 0 { terminal } else { "" });
        };
        s.receive_checked(0, b"\xe3", "", "");
        check_stop(s.cutoff(), "!![[FRG:hex=E3]]!!", "");
        s.receive_checked(0, b"\x81", "", "");
        s.begin(3);
        s.expect_rejection(b"\x82\x1b[6n", 128, 4);
        s.receive_checked(0, b"\x82\x1b[", "!![[FRG:hex=82]]!!", "");
        check_stop(s.cutoff(), "!![[FRG:hex=1B5B]]!!", "あ");
        s.receive_checked(0, b"3", "", "");
        s.begin(5);
        s.expect_rejection(b"1mB\x1b[6n", 128, 4);
        s.receive_checked(0, b"1mB", "!![[FRG:hex=316D]]!!B", "");
        check_stop(s.cutoff(), "", "B");
        assert_eq!(s.row(), "あB");
    }
}

#[test]
fn planned_receive_restores_the_allowance_for_the_next_feed() {
    let mut s = Session::new(0, false);
    s.receive_checked(0, b"A", "A", "");
    let next = "B".repeat(512);
    let out = s.display.feed(0, next.as_bytes(), s.receive_flags(), b"");
    unsafe { effects::assert_recording(&out, next.as_bytes(), ""); }
    s.cutoff().check_recording(b"", "", &format!("A{next}"));
}

#[test]
fn csi_after_an_unterminated_osc_belongs_to_the_part_that_received_its_escape() {
    for (prefix, fragment, rest, text) in [
        (&b"\x1b]x\x1b"[..], "!![[FRG:hex=1B5D781B]]!!", &b"[31mB"[..], "!![[FRG:hex=5B33316D]]!!B"),
        (b"\x1b]x", "!![[FRG:hex=1B5D78]]!!", b"\x1b[31mB", "!![[SGR:31]]!!B"),
    ] {
        let mut s = Session::new(0, false);
        s.receive_checked(0, prefix, "", "");
        s.cutoff().check_recording(b"", fragment, "");
        s.begin(3);
        s.receive_checked(0, rest, text, "");
        let (line, cells) = s.line(0);
        assert_eq!(line, "B");
        assert_eq!(cells[0].foreground, 0x01cd0000);
        s.cutoff().check_recording(b"", "", "B");
    }
}

#[test]
fn csi_split_by_another_source_or_a_control_logs_only_fragments_until_a_new_escape() {
    for source in [0, 1] {
        let mut s = Session::new(0, false);
        s.receive_checked(source, b"\x1b[?", "", "");
        s.receive_checked(1 - source, b"A", "!![[FRG:hex=1B5B3F]]!!A", "");
        s.receive_checked(source, b"7h", "!![[FRG:hex=3768]]!!", "");
        s.receive_checked(source, b"\x1b[3\x07", "!![[FRG:hex=1B5B33]]!!!![[BEL]]!!", "");
        s.receive_checked(source, b"1mB\x1b[m", "!![[FRG:hex=316D]]!!B!![[SGR]]!!", "");
        s.cutoff().check_recording(b"", "", "AB");
    }
}

#[test]
fn a_csi_prefix_already_recorded_at_a_source_change_is_not_emitted_again() {
    for (tail, text, reply) in [
        (b"n", "!![[FRG:hex=6E]]!!", &b"\x06\x1b[1;2R"[..]),
        (b"\x18", "!![[CAN]]!!", b""),
        (b"\x1a", "!![[SUB]]!!", b""),
        (b"\xff", "!![[BAD:hex=FF]]!!", b""),
    ] {
        let mut s = Session::new(0, false);
        s.receive_checked(0, b"\x1b[6", "", "");
        s.receive_checked(1, b"X", "!![[FRG:hex=1B5B36]]!!X", "");
        s.receive_step(0, ExpectedReceive::new(tail, text.as_bytes(), "", reply));
        s.receive_checked(0, b"Y", "Y", "");
        assert_eq!(s.row(), "XY");
        s.cutoff().check_recording(b"", "", "XY");
    }
}

#[test]
fn interrupted_lead_is_rejected_once_before_a_resumed_csi() {
    for (page, lead, fragment) in [
        (0, 0xe3, "!![[FRG:hex=E3]]!!S"),
        #[cfg(windows)]
        (932, 0x82, "!![[FRG:hex=82]]!!S"),
    ] {
        let csi = RecordingScript::text(&[(b"\x1b[31m", "!![[SGR:31]]!!"), (b"X", "X")]);
        for split in csi.splits_and_bytewise() {
            let mut s = Session::new(page, false);
            s.receive_checked(0, &[lead], "", "");
            s.receive_checked(1, b"S", fragment, "");
            assert_eq!(s.row(), "S");
            s.cutoff().check_recording(b"", "", "S");
            s.begin(3);
            s.expect_rejection(b"\x1b[31mX\x1b[6n", 128, 4);
            assert_eq!(s.row(), "S");
            csi.play(&mut s, split);
            s.check_repeated_eof("");
            assert_eq!(s.row(), "S�X");
            let out = s.cutoff();
            out.check_recording(b"", "", "�X");
            assert_eq!(out.observed, "�X");
        }
    }
}

#[test]
fn a_paused_recording_can_complete_unrecorded_input() {
    let mut s = Session::new(0, false);
    s.receive_checked(0, b"A", "A", "");
    s.cutoff().check_recording(b"", "", "A");
    s.receive_checked(0, b"\xe3", "", "");
    s.check_repeated_eof("");
    assert_eq!(s.row(), "A�");
}

#[test]
fn text_is_selected_once_on_the_live_terminal_part() {
    let terminal = Handle::create(80, 5, 100, 0, false);
    unsafe {
        assert_eq!(tc_part_begin(terminal.0, TEXT, 1), 0);
        let effect = terminal.feed(0, b"q", 0, b"");
        assert_eq!(slice::from_raw_parts(effect.text, effect.text_length as usize), b"q\0");
    }
}

#[test]
fn ris_resets_graphics_for_text_and_display_but_raw_and_observations_keep_the_input() {
    cursors::check_cursor_script(&[
        (b"\x1b(0", cursors::GRAPHICS, ""),
        (b"q", "─", "─"),
        (b"\x1bc", r#"!![[ESC:"c"]]!!"#, ""),
        (b"q", "q", "q"),
    ], "qq");
}

#[test]
fn only_each_remote_sources_initial_utf8_signature_is_consumed() {
    let mut s = Session::recording(0, false, 0);
    s.receive(0, b"\xef");
    s.receive(1, b"\xef\xbb");
    s.receive(0, b"\xbb\xbfA\xef\xbb\xbf");
    s.receive(1, b"\xbfB\xef\xbb\xbf");
    s.check_single_row("A\u{feff}B\u{feff}");

    for page in [0, #[cfg(windows)] 50220] {
        let mut s = Session::new(page, true);
        s.echo("\u{feff}あ".as_bytes());
        s.check_single_row("\u{feff}あ");
        s.cutoff().check_recording(b"", "", "\u{feff}あ");
    }
}

#[test]
fn text_selection_preserves_echo_resize_cursor_replies_and_the_retained_screen_after_eof() {
    let input = b"\x1b[6n\x1b[?1049hZ\x1b[?1049lB\x1b[3";
    let capture = |formats| {
        let mut s = Session::recording(0, false, formats);
        s.receive_checked(0, b"A", "A", "");
        s.echo(b"e");
        s.output.check_and_clear_recording(b"", "", "");
        s.receive_step(0, ExpectedReceive::new(input,
            b"!![[DSR:6]]!!!![[SM:?1049]]!!Z!![[RM:?1049]]!!B", "Ae\r\nZ", b"\x06\x1b[1;3R"));
        s.resize(40, 5);
        s.output.check_and_clear_recording(b"", "", "");
        s.check_repeated_eof("!![[FRG:hex=1B5B33]]!!");
        let mut out = s.cutoff();
        out.check_and_clear_recording(b"", "", "\r\nB");
        let screen = s.display.snapshot();
        assert_eq!(unsafe { cursors::snapshot_line(&screen, 0) }.0, "AeB");
        assert_eq!((screen.columns, screen.cursor_row, screen.cursor_column), (40, 0, 3));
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
        unsafe {
            let terminal = Handle::create(80, 5, retained, 0, false);
            let raw = terminal.0;
            assert_eq!(tc_part_begin(raw, formats, 1), 0);
            let before = tc_quota_bytes(raw);
            let (display_bytes, _) = terminal.plan_receive(0, bytes, 0, 1, 0);
            assert_eq!(tc_set_limit(raw, display_bytes - 1), 0);
            effects::expect_empty(2, |out| tc_feed(raw, 0, bytes.as_ptr(), bytes.len() as u32, 0, out));
            assert_eq!(tc_quota_bytes(raw), before);
            assert_eq!(tc_set_limit(raw, display_bytes), 0);
            let delivered = terminal.feed(0, bytes, 0, b"");
            effects::assert_no_receive_effects(&delivered);
            let expected = if formats & TEXT != 0 { &b"A!![[SGR:31]]!!B"[..] } else { b"" };
            effects::assert_recording(&delivered, expected, "");
            let mut stats = MaybeUninit::uninit();
            assert_eq!(tc_stats(raw, stats.as_mut_ptr()), 0);
            let stats = stats.assume_init();
            assert_eq!((stats.feed_batches, stats.feed_bytes), (1, bytes.len() as u64));
            assert!(stats.peak_owned_bytes + u64::from(delivered.text_length) <= display_bytes);
            let mut cutoff = 0;
            assert_eq!(tc_part_end_required(raw, formats, 1, &mut cutoff), 0);
            if formats == RAW {
                assert_eq!(cutoff, 0);
                cutoff = tc_quota_bytes(raw);
            }
            assert_eq!(tc_set_limit(raw, cutoff), 0);
            let tail = effects::stop(raw, formats, 1, 2);
            let expected = if formats & TEXT != 0 { &b"!![[FRG:hex=1B5B33]]!!"[..] } else { b"" };
            effects::assert_recording(&tail, expected, "");
            let stopped = tc_quota_bytes(raw);
            assert!(stopped + u64::from(tail.text_length) <= cutoff);
            effects::end_part(raw, formats, 1, 2, false, PART_INACTIVE);
            [display_bytes, stats.peak_owned_bytes, cutoff, stopped]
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
        assert_eq!(session.output.text, utf16le(text));
        let expected = if input[i] == b'\n' { "AC\n" } else { "" };
        assert_eq!(session.output.terminal, utf16le(expected));
    }
    let out = session.cutoff();
    assert_eq!(out.raw, input);
    assert_eq!(out.text, utf16le("AB!![[BS]]!!C\n"));
    assert_eq!(out.terminal, b"A\0C\0\n\0");
}

#[track_caller]
fn check_splits(page: u32, kana: bool, units: &[(&[u8], &str)], row: &str, observed: &str) {
    let script = RecordingScript::text(units);
    script.check_split_rows(page, kana, script.splits(), row, observed, |_, _| {});
}

#[cfg(windows)]
fn check_interrupted_jis_lead(
    kana: bool, tail: &[(&[u8], &str)], row: &str, received: &str, controls: &[u32],
) {
    let designation = r#"!![[ESC:"$B"]]!!"#;
    let interrupted = format!("!![[BAD:hex=24]]!!{}", tail[0].1);
    let mut units = vec![(&b"\x1b$B"[..], designation, ""), (b"$", "", "")];
    for (index, &(bytes, marker)) in tail.iter().enumerate() {
        units.push((bytes, if index == 0 { &interrupted } else { marker },
            if bytes == b"\n" { "�\n" } else { "" }));
    }
    let script = RecordingScript::new(&units);
    let check = |out: Output| {
        out.check_recording(b"", "", if received.ends_with('\n') { "" } else { received });
        assert_eq!(out.controls, controls);
        assert_eq!(out.bells, u32::from(controls.contains(&7)));
        assert_eq!(out.observed, received);
    };

    for split in script.splits_and_bytewise() {
        let mut s = Session::new(50220, kana);
        script.play_with_retry_at_split(&mut s, split);
        assert_eq!(s.row(), row, "split {split:?}, kana {kana}");
        s.check_repeated_eof("");
        check(s.cutoff());
    }

    let mut s = Session::new(50220, kana);
    s.receive_checked(0, b"\x1b$B$", designation, "");
    s.cutoff().check_recording(b"", "!![[FRG:hex=24]]!!", "");
    s.begin(3);
    let tail_bytes = tail.iter().flat_map(|(bytes, _)| bytes.iter().copied()).collect::<Vec<_>>();
    let tail_text: String = tail.iter().map(|(_, text)| *text).collect();
    s.receive_checked(0, &tail_bytes, &tail_text, if received.ends_with('\n') { received } else { "" });
    check(s.cutoff());
    assert_eq!(s.row(), row);
}

#[cfg(windows)]
#[track_caller]
fn check_string_splits(page: u32, kana: bool, script: &RecordingScript, visible: &str, eof: bool) {
    for split in script.splits_and_bytewise() {
        let mut s = Session::new(page, kana);
        script.play(&mut s, split);
        s.check_single_row(visible);
        assert_eq!(s.output.observed, visible);
        if eof { s.check_repeated_eof(""); }
        s.cutoff().check_recording(b"", "", visible);
    }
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
        // ESC may still be the first byte of ST. Only '[' confirms interruption.
        for (tail, marker, rest, rest_text) in [
            (&b"\x1b\\"[..], format!("!![[{family}:\"x\",end=ST]]!!"), &b""[..], ""),
            (if intro == b']' { b"\x07".as_slice() } else { b"\x07\x1b\\" }, bell, b"", ""),
            (b"\x18", format!("{fragment}!![[CAN]]!!"), b"", ""),
            (b"\x1a", format!("{fragment}!![[SUB]]!!"), b"", ""),
            (b"\x1b[", fragment.clone(), b"31m", "!![[SGR:31]]!!"),
            (b"\xff", format!("{fragment}!![[BAD:hex=FF]]!!"), b"\x1b\\", "!![[FRG:hex=1B5C]]!!"),
        ] {
            let script = RecordingScript::new(&[
                (&prefix, "", ""), (tail, &marker, ""), (rest, rest_text, ""),
                (b"Z", "Z", ""), (b"\x07", "!![[BEL]]!!", ""),
            ]);
            for split in script.splits() {
                let mut s = Session::new(0, false);
                script.play(&mut s, split);
                let (line, cells) = s.line(0);
                assert_eq!(line, "Z");
                let foreground = if rest == b"31m" { 0x01cd0000 } else { 0 };
                assert_eq!(cells[0].foreground, foreground, "{family}, tail {tail:?}, {split:?}");
                let out = s.cutoff();
                out.check_recording(b"", "", "Z");
                assert_eq!(out.bells, 1);
            }
        }
        let mut s = Session::new(0, false);
        s.receive_checked(0, &prefix, "", "");
        let first = s.cutoff();
        first.check_recording(b"", &fragment, "");
        assert_eq!(first.bells, 0);
        s.begin(3);
        s.receive_checked(0, b"y\x1b\\Z", "!![[FRG:hex=791B5C]]!!Z", "");
        s.check_repeated_eof("");
        assert_eq!(s.row(), "Z");
        let last = s.cutoff();
        last.check_recording(b"", "", "Z");
        assert_eq!(last.bells, 0);
    }
}

#[test]
#[cfg(windows)]
fn only_a_real_string_terminator_keeps_the_escape_in_the_string() {
    for (page, kana) in [(0, false), (932, false), (932, true), (50220, false), (50220, true)] {
        for (intro, name) in CONTROL_STRINGS {
            let interrupted = format!("!![[FRG:hex=1B{intro:02X}78]]!!!![[FRG:hex=1B]]!!!![[BAD:hex=FF]]!!");
            let complete = format!("!![[{name}:\"x\",end=ST]]!!");
            for (last, marker) in [(0xff, &interrupted), (b'\\', &complete)] {
                let script = RecordingScript::new(&[
                    (&[27, intro, b'x', 27, last], marker, ""), (b"q", "q", ""),
                ]);
                check_string_splits(page, kana, &script, "q", false);
            }
            let mut s = Session::new(page, kana);
            s.receive_checked(0, &[27, intro, b'x', 27, 0xff], &interrupted, "");
            s.receive_checked(1, b"X", "X", "");
            s.receive_checked(0, b"q", "q", "");
            assert_eq!(s.row(), "Xq");
            assert_eq!(s.output.observed, "Xq");
            s.cutoff().check_recording(b"", "", "Xq");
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
                let mut units = vec![(&prefix[..], markers.as_str(), "")];
                let partial = RecordingScript::new(&units);
                units.push((b"\xff", "!![[BAD:hex=FF]]!!", ""));
                if kana && shift == 14 {
                    units.extend([(b"!".as_slice(), "｡", ""), (b"q", "q", "")]);
                } else {
                    // The literal '!' remains pending until 'q' rules out a marker.
                    units.push((b"!q", "!q", ""));
                }
                let complete = RecordingScript::new(&units);
                for (script, row) in [(&partial, ""), (&complete, visible)] {
                    for eof in [false, true] {
                        check_string_splits(932, kana, script, row, eof);
                    }
                }
            }
        }
    }
}

#[test]
#[cfg(windows)]
fn a_cp932_shift_after_resume_only_records_the_current_intervals_escape() {
    for (prefix, received, fragment, suffix, resumed, visible) in [
        (&b"\x1b]x"[..], "", "!![[FRG:hex=1B5D78]]!!", &b"\x1b\x0e\xff!q"[..],
            "!![[FRG:hex=1B]]!!!![[SO]]!!!![[BAD:hex=FF]]!!｡q", "｡q"),
        (b"\x0e\x1b]x\x1b", "!![[SO]]!!", "!![[FRG:hex=1B5D781B]]!!", b"\x0f\xff!q",
            "!![[SI]]!!!![[BAD:hex=FF]]!!!q", "!q"),
    ] {
        let mut s = Session::new(932, true);
        s.receive_checked(0, prefix, received, "");
        s.cutoff().check_recording(b"", fragment, "");
        s.begin(3);
        s.receive_checked(0, suffix, resumed, "");
        let later = s.cutoff();
        later.check_recording(b"", "", visible);
        assert_eq!(later.observed, visible);
    }
}

#[test]
#[cfg(windows)]
fn invalid_jis_bytes_are_final_before_cutoff_eof_or_other_source_input() {
    for kana in [false, true] {
        check_interrupted_jis_lead(kana, &[(b"\xff", "!![[BAD:hex=FF]]!!")], "��", "��", &[]);
        check_interrupted_jis_lead(kana, &[(b" ", "!![[BAD:hex=20]]!!")], "��", "��", &[]);
        let mut s = Session::new(50220, kana);
        s.receive_checked(0, b"\x1b$B$\xff",
            r#"!![[ESC:"$B"]]!!!![[BAD:hex=24]]!!!![[BAD:hex=FF]]!!"#, "");
        assert_eq!(s.row(), "��");
        assert_eq!(s.output.observed, "��");
        s.receive_checked(1, b"X", "X", "");
        s.receive_checked(0, b"$\"", "あ", "");
        assert_eq!(s.row(), "��Xあ");
        let out = s.cutoff();
        out.check_recording(b"", "", "��Xあ");
        assert_eq!(out.observed, "��Xあ");
    }
}

#[test]
#[cfg(windows)]
fn an_invalid_cp932_lead_ends_csi_before_kana_decoding_resumes() {
    check_splits(932, true, &[
        (b"\x0e", "!![[SO]]!!"), (b"\x1b[3\x82!", "!![[FRG:hex=1B5B33]]!!!![[BAD:hex=82]]!!｡"),
        (b"q", "q"),
    ], "｡q", "｡q");
}

#[test]
#[cfg(windows)]
fn an_invalid_jis_control_final_preserves_the_next_two_kanji() {
    for kana in [false, true] {
        check_splits(50220, kana, &[
            (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"\x1b(\xff", "!![[FRG:hex=1B28]]!!!![[BAD:hex=FF]]!!"),
            (b"$\"", "あ"), (b"$$", "い"), (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
        ], "あいq", "あいq");
        check_splits(50220, kana, &[
            (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"\x1b[3\xff", "!![[FRG:hex=1B5B33]]!!!![[BAD:hex=FF]]!!"),
            (b"$\"", "あ"), (b"$$", "い"), (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
        ], "あいq", "あいq");
    }
}

#[test]
#[cfg(windows)]
fn a_control_ending_in_invalid_input_resumes_in_the_original_repertoire() {
    for (page, prefix, first, fragment, tail, row) in [
        (50220, &b"\x1b$B\x1b("[..], r#"!![[ESC:"$B"]]!!"#, "!![[FRG:hex=1B28]]!!",
            RecordingScript::text(&[
                (b"\xff", "!![[BAD:hex=FF]]!!"), (b"$\"", "あ"),
                (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
            ]), "Xあq"),
        (932, b"\x0e\x1b[3\x82", "!![[SO]]!!", "!![[FRG:hex=1B5B3382]]!!",
            RecordingScript::text(&[(b"!", "｡"), (b"q", "q")]), "X｡q"),
    ] {
        let mut s = Session::new(page, true);
        s.receive_checked(0, prefix, first, "");
        s.cutoff().check_recording(b"", fragment, "");
        s.begin(3);
        s.receive_checked(1, b"X", "X", "");
        s.reject_with_status_request(tail.input());
        tail.play(&mut s, Playback::Bytewise);
        s.check_repeated_eof("");
        let out = s.cutoff();
        out.check_recording(b"", "", row);
        assert_eq!(out.observed, row);
        assert_eq!(s.row(), row);
    }
}

#[test]
#[cfg(windows)]
fn a_malformed_jis_trail_starts_its_own_unit() {
    for kana in [false, true] {
        check_interrupted_jis_lead(kana, &[
            (b"\xff", "!![[BAD:hex=FF]]!!"), (b"$\"", "あ"), (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
        ], "��あq", "��あq", &[]);
        check_interrupted_jis_lead(kana, &[
            (b" ", "!![[BAD:hex=20]]!!"), (b"$\"", "あ"), (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
        ], "��あq", "��あq", &[]);
    }
}

#[test]
#[cfg(windows)]
fn jis_reprocesses_invalid_trails_but_keeps_undefined_pairs_whole() {
    for kana in [false, true] {
        for byte in std::iter::once(0x20).chain(0x80..=0xff) {
            let mut s = Session::new(50220, kana);
            let input = [27, b'$', b'B', b'$', byte, b'$', b'"'];
            s.receive_checked(0, &input[..5],
                &format!(r#"!![[ESC:"$B"]]!!!![[BAD:hex=24]]!!!![[BAD:hex={byte:02X}]]!!"#), "");
            assert_eq!(s.row(), "��", "byte {byte:02X}, kana {kana}");
            s.receive_checked(0, &input[5..], "あ", "");
            let out = s.cutoff();
            out.check_recording(b"", "", "��あ");
            assert_eq!(out.observed, "��あ");
            assert_eq!(s.row(), "��あ");
        }
        check_splits(50220, kana, &[
            (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"~~", "!![[BAD:hex=7E7E]]!!"), (b"$\"", "あ"),
        ], "�あ", "�あ");
    }
}

#[test]
#[cfg(windows)]
fn malformed_jis_input_leaves_the_other_sources_graphics_intact() {
    for kana in [false, true] {
        let mut s = Session::new(50220, kana);
        s.receive_checked(1, b"\x1b(0q", r#"!![[ESC:"(0"]]!!─"#, "");
        s.receive_checked(0, b"\x1b$B$", r#"!![[ESC:"$B"]]!!"#, "");
        s.receive_checked(1, b"q", "!![[FRG:hex=24]]!!─", "");
        s.reject_with_status_request(b"\xff$\"");
        s.receive_checked(0, b"\xff$\"", "!![[BAD:hex=FF]]!!あ", "");
        s.receive_checked(1, b"q", "─", "");
        let out = s.cutoff();
        out.check_recording(b"", "", "──��あ─");
        assert_eq!(out.observed, "qq��あq");
        assert_eq!(s.row(), "──��あ─");
    }
}

#[test]
#[cfg(windows)]
fn a_tab_or_bell_after_a_jis_lead_keeps_its_terminal_effect_and_kanji_repertoire() {
    for kana in [false, true] {
        check_interrupted_jis_lead(kana, &[
            (b"\t", "\t"), (b"$\"", "あ"), (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
        ], "�       あq", "�\tあq", &[9]);
        check_interrupted_jis_lead(kana, &[
            (b"\x07", "!![[BEL]]!!"), (b"$\"", "あ"), (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
        ], "�あq", "�あq", &[7]);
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
            assert!(out.text.starts_with(&utf16le("!![[ESC:\"$B\"]]!!!![[BAD:hex=24]]!!")));
            assert!(out.text.ends_with(&utf16le("あ!![[ESC:\"(B\"]]!!q")));
        }
    }
}

#[test]
#[cfg(windows)]
fn interleaved_jis_controls_and_escapes_retain_their_own_source_and_bytes() {
    for kana in [false, true] {
        let mut s = Session::new(50220, kana);
        s.receive_checked(0, b"\x1b$B$", r#"!![[ESC:"$B"]]!!"#, "");
        s.receive_checked(1, b"X", "!![[FRG:hex=24]]!!X", "");
        s.receive_checked(0, b"\t$\"\x1b(Bq", "\tあ!![[ESC:\"(B\"]]!!q", "");
        assert_eq!(s.row(), "X�      あq");
        let out = s.cutoff();
        out.check_recording(b"", "", "X�\tあq");
        assert_eq!(out.observed, "X�\tあq");

        let mut s = Session::new(50220, kana);
        s.receive_checked(0, b"\x1b(0q\x1b(1q\x1b[3\x1b(",
            r#"!![[ESC:"(0"]]!!─!![[UNK:hex=1B2831]]!!─"#, "");
        s.receive_checked(1, b"q", "!![[FRG:hex=1B5B33]]!!!![[FRG:hex=1B28]]!!q", "");
        s.receive_checked(0, b"Bqq", "!![[FRG:hex=42]]!!qq", "");
        let out = s.cutoff();
        assert_eq!(s.row(), "──qqq");
        out.check_recording(b"", "", "──qqq");
        assert_eq!(out.observed, "qqqqq");
    }
}

#[test]
#[cfg(windows)]
fn a_jis_lead_cannot_consume_a_line_feed_or_kana_shift() {
    check_interrupted_jis_lead(true, &[(b"\n", "\n")], "�", "�\n", &[10]);
    check_interrupted_jis_lead(true, &[
        (b"\x0e", "!![[SO]]!!"), (b"1", "ｱ"), (b"\x0f", "!![[SI]]!!"), (b"$\"", "あ"),
    ], "�ｱあ", "�ｱあ", &[]);
}

#[test]
#[cfg(windows)]
fn a_pending_jis_escape_and_the_csi_it_cancelled_are_separate_fragments() {
    let prefix = b"\x1b[3\x1b(";
    let fragments = "!![[FRG:hex=1B5B33]]!!!![[FRG:hex=1B28]]!!";
    for kana in [false, true] {
        for split in 0..=prefix.len() {
            let mut s = Session::new(50220, kana);
            s.receive_checked(0, &prefix[..split], "", "");
            s.receive_checked(0, &prefix[split..], "", "");
            s.cutoff().check_recording(b"", fragments, "");
            s.begin(3);
            s.receive_checked(0, b"Bqq", "!![[FRG:hex=42]]!!qq", "");
            let resumed = s.cutoff();
            resumed.check_recording(b"", "", "qq");
            assert_eq!(resumed.observed, "qq");
            assert_eq!(s.row(), "qq");
        }
        let mut s = Session::new(50220, kana);
        for byte in prefix.chunks(1) { s.receive_checked(0, byte, "", ""); }
        s.check_repeated_eof(fragments);
        let out = s.cutoff();
        out.check_recording(b"", "", "");
        assert!(out.observed.is_empty());
    }
}

#[test]
#[cfg(windows)]
fn jis_cutoff_admits_both_fragment_markers_before_releasing_the_interval() {
    let pending = |input: &[u8]| {
        let mut s = Session::new(50220, true);
        s.receive_checked(0, input, "", "");
        let mut required = 0;
        unsafe {
            assert_eq!(tc_part_end_required(s.display.0, s.formats, s.part, &mut required), 0);
            let growth = required - tc_quota_bytes(s.display.0);
            (s, required, growth)
        }
    };
    let (_, _, single) = pending(b"\x1b[333");
    let (mut s, required, separate) = pending(b"\x1b[3\x1b(");
    assert!(separate >= single + utf16le("!![[FRG:hex=]]!!").len() as u64);
    unsafe {
        assert_eq!(tc_set_limit(s.display.0, required - 1), 0);
        effects::end_part(s.display.0, s.formats, s.part, s.part + 1, false, 2);
        assert_eq!(tc_set_limit(s.display.0, required), 0);
    }
    let out = s.cutoff();
    out.check_recording(b"", "!![[FRG:hex=1B5B33]]!!!![[FRG:hex=1B28]]!!", "");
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
        let latin = (b"\x1b.A".as_slice(), r#"!![[ESC:".A"]]!!"#);
        let greek = (b"\x1b.F".as_slice(), r#"!![[ESC:".F"]]!!"#);
        let shift = (b"\x1bN".as_slice(), r#"!![[ESC:"N"]]!!"#);
        let acute = (b"i".as_slice(), "é");
        let kana_script = if kana {
            RecordingScript::text(&[
                (b"\x0e", "!![[SO]]!!"), (b"6", "ｶ"), latin, shift, acute, (b"6", "ｶ"), (b"\x0f", "!![[SI]]!!"),
            ])
        } else {
            RecordingScript::text(&[(b"\xb6", "ｶ"), latin, shift, acute, (b"\xb6", "ｶ")])
        };
        for (text, script) in [
            ("é", RecordingScript::text(&[latin, shift, acute])),
            ("ÿ", RecordingScript::text(&[latin, shift, (b"\x7f", "ÿ")])),
            ("\u{a0}", RecordingScript::text(&[latin, shift, (b" ", "\u{a0}")])),
            ("ΐ", RecordingScript::text(&[greek, shift, (b"@", "ΐ")])),
            ("éé", RecordingScript::text(&[latin, shift, acute, shift, acute])),
            ("あéあ", RecordingScript::text(&[
                (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"$\"", "あ"), latin, shift, acute,
                (b"$\"", "あ"), (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#),
            ])),
            ("ｶéｶ", kana_script),
        ] {
            assert_eq!(encoded_jis(text, kana), script.input());
            for split in script.splits_and_bytewise() {
                let mut s = Session::new(50220, kana);
                script.play_with_retry_at_split(&mut s, split);
                assert_eq!(s.row(), text, "kana {kana}, split {split:?}");
                s.check_repeated_eof("");
                let out = s.cutoff();
                out.check_recording(b"", "", text);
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
        s.receive_checked(0, b"\x1b.A\x1bN", r#"!![[ESC:".A"]]!!!![[ESC:"N"]]!!"#, "");
        s.receive_checked(1, b"\x1b.Z\x1bNi", "!![[UNK:hex=1B2E5A]]!!!![[UNK:hex=1B4E]]!!i", "");
        s.receive_checked(0, b"i", "é", "");
        s.check_repeated_eof("");
        let out = s.cutoff();
        assert_eq!(s.row(), "ié");
        out.check_recording(b"", "", "ié");
        assert_eq!(out.observed, "ié");
    }
}

#[test]
#[cfg(windows)]
fn jis_g2_is_independent_of_dec_graphics_and_reverts_after_one_character() {
    for kana in [false, true] {
        check_splits(50220, kana, &[
            (b"\x1b.\x07", "!![[FRG:hex=1B2E]]!!!![[BEL]]!!"), (b"A", "!![[FRG:hex=41]]!!"),
            (b"\x1b\x7f", "!![[FRG:hex=1B]]!!!![[DEL]]!!"), (b"N", "!![[FRG:hex=4E]]!!"), (b"i", "é"),
        ], "é", "\x7fé");
        check_splits(50220, kana, &[
            (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"q", "─"), (b"\x1b.F", r#"!![[ESC:".F"]]!!"#),
            (b"\x1bN", r#"!![[ESC:"N"]]!!"#), (b"q", "ρ"), (b"q", "─"), (b"\x1bN", r#"!![[ESC:"N"]]!!"#),
            (b"i", "ι"), (b"q", "─"), (b"q", "─"),
        ], "─ρ─ι──", "qρqιqq");
        check_splits(50220, kana, &[
            (b"\x1b.A", r#"!![[ESC:".A"]]!!"#), (b"\x1bN", r#"!![[ESC:"N"]]!!"#), (b"\x7f", "ÿ"),
            (b"\x7f", "!![[DEL]]!!"), (b"q", "q"),
        ], "ÿq", "ÿ\x7fq");
    }
    check_splits(50220, false, &[
        (b"\x1b)0", r#"!![[ESC:")0"]]!!"#), (b"\x0e", "!![[SO]]!!"), (b"q", "─"),
        (b"\x1b.F", r#"!![[ESC:".F"]]!!"#), (b"\x1bN", r#"!![[ESC:"N"]]!!"#), (b"q", "ρ"), (b"q", "─"),
        (b"\x0f", "!![[SI]]!!"), (b"q", "q"),
    ], "─ρ─q", "qρqq");
}

#[test]
#[cfg(windows)]
fn jis_g2_preserves_completed_shifts_and_fragments_only_unfinished_escapes() {
    for kana in [false, true] {
        let mut s = Session::new(50220, kana);
        s.receive_checked(0, b"\x1b.", "", "");
        s.cutoff().check_recording(b"", "!![[FRG:hex=1B2E]]!!", "");
        s.begin(3);
        s.receive_checked(0, b"A\x1b", "!![[FRG:hex=41]]!!", "");
        s.cutoff().check_recording(b"", "!![[FRG:hex=1B]]!!", "");
        s.begin(5);
        s.receive_checked(0, b"N", "!![[FRG:hex=4E]]!!", "");
        let shift = s.cutoff();
        shift.check_recording(b"", "", "");
        assert_eq!(shift.decoded, [(27, 0)]);
        s.begin(7);
        s.receive_checked(0, b"i\x1bN", r#"é!![[ESC:"N"]]!!"#, "");
        s.cutoff().check_recording(b"", "", "é");
        s.begin(9);
        s.receive_checked(1, b"\x1b.F\x1bN@", r#"!![[ESC:".F"]]!!!![[ESC:"N"]]!!ΐ"#, "");
        s.reject_with_status_request(b"\x1b.F\x1bN@");
        s.receive_checked(0, b"\x7fi", "ÿi", "");
        s.check_repeated_eof("");
        let out = s.cutoff();
        out.check_recording(b"", "", "ΐÿi");
        assert_eq!(out.decoded, [(27, 1), (27, 1), (0x390, 3), (0xff, 2), (b'i' as u32, 2)]);
        assert_eq!(s.row(), "éΐÿi");
    }
}

#[test]
#[cfg(windows)]
fn jis_g2_eof_never_invents_a_character_for_an_unused_shift() {
    for kana in [false, true] {
        for (input, text, eof, completed) in [
            (&b"\x1b."[..], "", "!![[FRG:hex=1B2E]]!!", 0),
            (b"\x1b.A\x1b", r#"!![[ESC:".A"]]!!"#, "!![[FRG:hex=1B]]!!", 1),
            (b"\x1b.A\x1bN", r#"!![[ESC:".A"]]!!!![[ESC:"N"]]!!"#, "", 2),
        ] {
            let mut s = Session::new(50220, kana);
            s.receive_checked(0, input, text, "");
            s.check_repeated_eof(eof);
            let out = s.cutoff();
            out.check_recording(b"", "", "");
            assert_eq!(out.decoded, vec![(27, 0); completed]);
        }
    }
}

#[test]
#[cfg(windows)]
fn unknown_jis_designators_leave_the_character_set_unchanged() {
    for kana in [false, true] {
        check_splits(50220, kana, &[
            (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"q", "─"), (b"\x1b(1", "!![[UNK:hex=1B2831]]!!"),
            (b"q", "─"),
        ], "──", "qq");
        check_splits(50220, kana, &[
            (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"q", "─"), (b"\x1b(Z", "!![[UNK:hex=1B285A]]!!"),
            (b"q", "─"),
        ], "──", "qq");
        check_splits(50220, kana, &[
            (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"\x1b$Z", "!![[UNK:hex=1B245A]]!!"),
            (b"\x1b$(Z", "!![[UNK:hex=1B24285A]]!!"), (b"\x1b&Z", "!![[UNK:hex=1B265A]]!!"), (b"$\"", "あ"),
        ], "あ", "あ");
    }
}

#[test]
#[cfg(windows)]
fn del_interrupts_the_jis_ascii_return_without_ending_it() {
    for kana in [false, true] {
        check_splits(50220, kana, &[
            (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"$\"", "あ"),
            (b"\x1b(\x7f", "!![[FRG:hex=1B28]]!!!![[DEL]]!!"), (b"B", "!![[FRG:hex=42]]!!"), (b"q", "q"),
            (b"q", "q"),
        ], "あqq", "あ\x7fqq");
        check_splits(50220, kana, &[
            (b"\x1b$\x7f", "!![[FRG:hex=1B24]]!!!![[DEL]]!!"), (b"B", "!![[FRG:hex=42]]!!"), (b"$\"", "あ"),
        ], "あ", "\x7fあ");
        check_splits(50220, kana, &[
            (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"$\"", "あ"),
            (b"\x1b(\x7f", "!![[FRG:hex=1B28]]!!!![[DEL]]!!"), (b"B", "!![[FRG:hex=42]]!!"), (b"q", "q"),
            (b"q", "q"),
        ], "あqq", "あ\x7fqq");
    }
}

#[test]
#[cfg(windows)]
fn a_retried_cp932_byte_records_its_kana_only_in_the_resumed_part() {
    let mut session = Session::new(932, true);
    session.receive_checked(0, b"\x0e\x1b[3\x82", "!![[SO]]!!", "");
    session.cutoff().check_recording(b"", "!![[FRG:hex=1B5B3382]]!!", "");
    session.begin(3);
    session.receive_checked(0, b"!", "｡", "");
    session.check_repeated_eof("");
    let after = session.cutoff();
    after.check_recording(b"", "", "｡");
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
        let text = if expected == '�' {
            format!("!![[BAD:hex={byte:02X}]]!!")
        } else {
            expected.to_string()
        };
        session.receive_checked(0, b"\x1b)", "", "");
        session.receive_checked(0, &[byte], &format!("!![[FRG:hex=1B29]]!!{text}"), "");
        let out = session.cutoff();
        assert_eq!(out.decoded.last(), Some(&(expected as u32, 0)), "page {page}, kana {kana}, byte {byte:02X}");
        out.check_recording(b"", "", "");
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
                let (scalar, text) = if !kana && (0xa1..=0xdf).contains(&byte) {
                    let scalar = 0xff61 + u32::from(byte - 0xa1);
                    (scalar, char::from_u32(scalar).unwrap().to_string())
                } else {
                    (0xfffd, format!("!![[BAD:hex={byte:02X}]]!!"))
                };
                let representative = matches!(byte, 0x9b | 0xb1 | 0xff);
                let marker = format!("!![[FRG:hex={hex}]]!!{text}");
                let script = RecordingScript::new(&[(prefix, "", ""), (&[byte], &marker, ""), (b"q", "q", "")]);
                let last = if representative { script.input().len() } else { 0 };
                for split in (0..=last).map(Playback::SplitAt) {
                    let mut s = Session::new(50220, kana);
                    if representative {
                        script.play_with_retry_at_split(&mut s, split);
                    } else {
                        script.play(&mut s, split);
                    }
                    s.check_repeated_eof("");
                    let out = s.cutoff();
                    out.check_recording(b"", "", "q");
                    // The parser consumes the malformed final. The decoder
                    // observation still reports its scalar before graphics.
                    assert_eq!(&out.decoded[prefix.len()..], [(scalar, 0), (113, 2)]);
                    assert_eq!(out.observed, "q");
                    assert_eq!(s.row(), "q");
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
        RecordingScript::text(&[
            (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"$\"", "あ"),
            (b"\x1b(\x7f", "!![[FRG:hex=1B28]]!!!![[DEL]]!!"),
        ]).play(&mut s, Playback::Bytewise);
        let first = s.cutoff();
        first.check_recording(b"", "", "あ");
        assert_eq!(first.controls, [127]);
        s.begin(3);
        s.receive_checked(1, b"\x1b(0q", r#"!![[ESC:"(0"]]!!─"#, "");
        s.reject_with_status_request(b"Bqq");
        s.receive_checked(0, b"Bqq", "!![[FRG:hex=42]]!!qq", "");
        s.check_repeated_eof("");
        let resumed = s.cutoff();
        resumed.check_recording(b"", "", "─qq");
        assert_eq!(resumed.observed, "qqq");
        assert_eq!(s.row(), "あ─qq");

        let mut s = Session::new(50220, kana);
        s.receive_checked(0, b"\x1b(", "", "");
        s.cutoff().check_recording(b"", "!![[FRG:hex=1B28]]!!", "");
        s.begin(3);
        s.receive_checked(1, b"X", "X", "");
        s.reject_with_status_request(b"\xb1q");
        let (scalar, text) = if kana { (0xfffd, "!![[BAD:hex=B1]]!!") } else { (0xff71, "ｱ") };
        s.receive_checked(0, b"\xb1", text, "");
        s.receive_checked(0, b"q", "q", "");
        s.check_repeated_eof("");
        let resumed = s.cutoff();
        resumed.check_recording(b"", "", "Xq");
        assert_eq!(resumed.decoded, [(88, 3), (27, 2), (40, 0), (scalar, 0), (113, 2)]);
        assert_eq!(s.row(), "Xq");
    }
}

#[test]
#[cfg(windows)]
fn jis_ascii_return_also_restores_terminal_g0() {
    check_splits(50220, true, &[
        (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"q", "─"), (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
    ], "─q", "qq");
    check_splits(50220, true, &[
        (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"$\"", "あ"),
        (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"), (b"q", "q"),
    ], "あqq", "あqq");
    check_splits(50220, true, &[
        (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"$\"", "あ"),
        (b"\x1b[3\x1b(B", r#"!![[FRG:hex=1B5B33]]!!!![[ESC:"(B"]]!!"#), (b"q", "q"), (b"q", "q"),
    ], "あqq", "あqq");
}

#[test]
#[cfg(windows)]
fn a_jis_designation_cancels_the_control_it_interrupts() {
    check_splits(50220, true, &[
        (b"\x1b[3\x1b$B", r#"!![[FRG:hex=1B5B33]]!!!![[ESC:"$B"]]!!"#), (b"$\"", "あ"),
        (b"\x1b(B", r#"!![[ESC:"(B"]]!!"#), (b"q", "q"),
    ], "あq", "あq");
    check_splits(50220, false, &[
        (b"\x1b(0", r#"!![[ESC:"(0"]]!!"#), (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"$\"", "あ"),
        (b"\x1b]0;\x1b(B", r#"!![[FRG:hex=1B5D303B]]!!!![[ESC:"(B"]]!!"#), (b"q", "q"), (b"q", "q"),
    ], "あqq", "あqq");
}

#[test]
#[cfg(windows)]
fn jis_without_kana_shifts_preserves_the_selected_terminal_set_on_ascii_return() {
    check_splits(50220, false, &[
        (b"\x1b)0", r#"!![[ESC:")0"]]!!"#), (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#), (b"$\"", "あ"),
        (b"\x0e", "!![[SO]]!!"), (b"\x1b[3\x1b(B", r#"!![[FRG:hex=1B5B33]]!!!![[ESC:"(B"]]!!"#),
        (b"q", "─"), (b"\x0f", "!![[SI]]!!"), (b"q", "q"),
    ], "あ─q", "あqq");
}

#[test]
#[cfg(windows)]
fn cp932_control_string_shifts_do_not_change_the_subsequent_kana_or_terminal_set() {
    check_splits(932, true, &[
        (b"\x1b]0;\x0e\x07", r#"!![[OSC:0,"\u000E",end=BEL]]!!"#), (b"!X", "!X"),
    ], "!X", "!X");
    check_splits(932, true, &[
        (b"\x1b)0", r#"!![[ESC:")0"]]!!"#), (b"\x0e", "!![[SO]]!!"), (b"1", "ｱ"), (b"q", "q"),
        (b"\x0f", "!![[SI]]!!"), (b"q", "q"),
    ], "ｱqq", "ｱqq");
    check_splits(932, false, &[
        (b"\x1b)0", r#"!![[ESC:")0"]]!!"#), (b"\x0e", "!![[SO]]!!"), (b"1", "1"), (b"q", "─"),
        (b"\x0f", "!![[SI]]!!"), (b"q", "q"),
    ], "1─q", "1qq");
}

#[test]
fn an_unexpected_graphic_at_an_escape_or_csi_is_logged_but_never_printed_or_repeated() {
    for (prefix, hex) in [("\x1b", "1B"), ("\x1b)", "1B29"), ("\x1b[", "1B5B")] {
        let input = format!("{prefix}界");
        check_splits(0, false, &[
            (input.as_bytes(), &format!("!![[FRG:hex={hex}]]!!界")), (b"q", "q"),
        ], "q", "q");
    }
    check_splits(0, false, &[
        ("\x1b[3あ".as_bytes(), "!![[FRG:hex=1B5B33]]!!あ"), ("m".as_bytes(), "m"), ("Z".as_bytes(), "Z"),
    ], "mZ", "mZ");
    check_splits(0, false, &[
        ("A".as_bytes(), "A"), ("\x1b[界".as_bytes(), "!![[FRG:hex=1B5B]]!!界"),
        ("\x1b[1b".as_bytes(), "!![[REP:1]]!!"),
    ], "AA", "A");

    let mut s = Session::new(0, false);
    s.receive_step(0, ExpectedReceive::new("\x1b[31界mABC\x1b[6n".as_bytes(),
        "!![[FRG:hex=1B5B3331]]!!界mABC!![[DSR:6]]!!".as_bytes(), "", b"\x06\x1b[1;5R"));
    let (line, cells) = s.line(0);
    assert_eq!(line, "mABC");
    assert!(cells.iter().all(|cell| cell.foreground == 0));
    let out = s.cutoff();
    out.check_recording(b"", "", "mABC");
    assert_eq!(out.observed, "mABC");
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
                plain.receive_checked(0, &[0xff], &spelling, "");
                let out = plain.cutoff();
                assert_eq!(out.decoded, [(scalar as u32, 2)], "page {page}");
                out.check_recording(b"", "", &scalar.to_string());
                (&b"\xff"[..], scalar, spelling)
            }
        };
        let marker = format!("!![[FRG:hex=1B5B]]!!{spelling}");
        let script = RecordingScript::new(&[(b"\x1b[", "", ""), (bytes, &marker, ""), (b"q", "q", "")]);
        for split in script.splits() {
            let mut s = Session::new(page, false);
            script.play_with_retry_at_split(&mut s, split);
            s.check_repeated_eof("");
            assert_eq!(s.row(), "q", "page {page}, split {split:?}");
            let out = s.cutoff();
            out.check_recording(b"", "", "q");
            assert_eq!(&out.decoded[2..], [(scalar as u32, 0), (113, 2)]);
            assert_eq!(out.observed, "q");
        }
    }
}

#[test]
fn a_consumed_format_mark_does_not_need_another_display_slot_in_admission() {
    let mut s = Session::new(0, false);
    let full = format!("A{}", "\u{feff}".repeat(256));
    s.receive_checked(0, full.as_bytes(), &full, "");
    s.expect_rejection("\u{feff}".as_bytes(), 0, 3);
    s.receive_checked(0, "\x1b[\u{feff}q".as_bytes(), "!![[FRG:hex=1B5B]]!!\u{feff}q", "");
    assert_eq!(s.row(), format!("{full}q"));
    let out = s.cutoff();
    out.check_recording(b"", "", &format!("{full}q"));
    assert_eq!(out.observed, format!("{full}q"));
}

#[test]
fn csi_recovery_respects_decoded_boundaries_and_string_handoff() {
    check_splits(0, false, &[
        ("\x1b[\u{a0}".as_bytes(), "!![[FRG:hex=1B5B]]!!\u{a0}"), ("q".as_bytes(), "q"),
    ], "q", "q");
    check_splits(0, false, &[
        ("\x1b[�".as_bytes(), "!![[FRG:hex=1B5B]]!!�"), ("q".as_bytes(), "q"),
    ], "q", "q");
    check_splits(0, false, &[
        (b"\x1b[\xe3\x81q", "!![[FRG:hex=1B5B]]!!!![[BAD:hex=E381]]!!q"),
    ], "q", "q");
    check_splits(0, false, &[
        (b"\x1b[\xc0", "!![[FRG:hex=1B5B]]!!!![[BAD:hex=C0]]!!"), (b"\xaf", "!![[BAD:hex=AF]]!!"),
        (b"q", "q"),
    ], "�q", "�q");
    check_splits(0, false, &[
        ("\x1b[\u{9f}".as_bytes(), "!![[FRG:hex=1B5B]]!!!![[CTL:hex=C29F]]!!"),
        ("m".as_bytes(), "!![[FRG:hex=6D]]!!"), ("q".as_bytes(), "q"),
    ], "q", "q");
    for (byte, family) in CONTROL_STRINGS {
        let intro = char::from(byte);
        check_splits(0, false, &[
            (format!("\x1b{intro}界\x1b\\").as_bytes(), &format!("!![[{family}:\"界\",end=ST]]!!")),
            (b"q", "q"),
        ], "q", "q");
        check_splits(0, false, &[
            (format!("\x1b{intro}界\x1b[").as_bytes(), &format!("!![[FRG:hex=1B{byte:02X}E7958C]]!!")),
            ("界".as_bytes(), "!![[FRG:hex=1B5B]]!!界"), (b"q", "q"),
        ], "q", "q");
    }
}

#[test]
fn csi_interruption_survives_an_intervening_source_and_a_partial_character_at_eof() {
    for source in [0, 1] {
        let mut s = Session::new(0, false);
        s.receive_checked(source, b"\x1b[\xe7", "", "");
        s.receive_checked(1 - source, b"X", "!![[FRG:hex=1B5BE7]]!!X", "");
        s.receive_checked(source, b"\x95\x8cq\x1b[\xe3\x81", "!![[FRG:hex=958C]]!!q", "");
        s.check_repeated_eof("!![[FRG:hex=1B5BE381]]!!");
        assert_eq!(s.row(), "Xq");
        let out = s.cutoff();
        out.check_recording(b"", "", "Xq");
        assert_eq!(out.decoded[3], ('界' as u32, source));
        assert_eq!(out.decoded.last(), Some(&(0xfffd, source)));
        assert_eq!(out.observed, "Xq");
    }
}

#[test]
fn a_character_split_across_a_pause_is_hidden_only_when_it_interrupts_csi() {
    let mut s = Session::new(0, false);
    s.cutoff().check_recording(b"", "", "");
    s.receive_checked(0, b"\xc3", "", "");
    s.begin(3);
    s.receive_checked(0, b"\xa9\n", "!![[FRG:hex=A9]]!!\n", "é\n");
    s.cutoff().check_recording(b"", "", "");
    assert_eq!(s.row(), "é");

    let mut s = Session::new(0, false);
    s.receive_checked(0, b"\x1b[3\xc3", "", "");
    s.cutoff().check_recording(b"", "!![[FRG:hex=1B5B33C3]]!!", "");
    s.begin(3);
    s.receive_checked(0, b"\xa9m", "!![[FRG:hex=A9]]!!m", "");
    let resumed = s.cutoff();
    resumed.check_recording(b"", "", "m");
    assert_eq!(s.row(), "m");
    assert_eq!(resumed.observed, "m");
    check_splits(0, false, &[
        (b"\x1b[3\xff", "!![[FRG:hex=1B5B33]]!!!![[BAD:hex=FF]]!!"), (b"m", "m"), (b"\xef\xbf\xbd", "�"),
    ], "m�", "m�");
}

#[test]
#[cfg(windows)]
fn interrupted_jis_designations_affect_only_their_own_source() {
    let mut s = Session::new(50220, true);
    s.receive_checked(0, b"\x1b(", "", "");
    s.receive_checked(1, b"q", "!![[FRG:hex=1B28]]!!q", "");
    s.receive_checked(0, b"0q", "!![[FRG:hex=30]]!!─", "");
    s.cutoff().check_recording(b"", "", "q─");
    assert_eq!(s.row(), "q─");
    s.receive_checked(0, b"\x1b(", "", "");
    s.begin(3);
    s.receive_checked(0, b"Bq", "!![[FRG:hex=42]]!!q", "");
    s.cutoff().check_recording(b"", "", "q");
    assert_eq!(s.row(), "q─q");
    check_splits(50220, true, &[
        (b"\x1b(\x07", "!![[FRG:hex=1B28]]!!!![[BEL]]!!"), (b"0", "!![[FRG:hex=30]]!!"), (b"q", "─"),
    ], "─", "q");
}

#[test]
#[cfg(windows)]
fn a_kana_shift_inside_csi_keeps_the_terminal_selection_and_its_own_marker() {
    check_splits(932, true, &[
        (b"\x1b)0", r#"!![[ESC:")0"]]!!"#), (b"\x1b[3\x0e", "!![[FRG:hex=1B5B33]]!!!![[SO]]!!"),
        (b"1m", "!![[FRG:hex=316D]]!!"), (b"1", "ｱ"), (b"q", "q"), (b"\x0f", "!![[SI]]!!"), (b"q", "q"),
    ], "ｱqq", "ｱqq");
}

#[test]
#[cfg(windows)]
fn a_jis_kana_shift_inside_a_designation_does_not_invoke_terminal_g1() {
    check_splits(50220, true, &[
        (b"\x1b)0", r#"!![[ESC:")0"]]!!"#), (b"\x1b(\x0e", "!![[FRG:hex=1B28]]!!!![[SO]]!!"),
        (b"B", "!![[FRG:hex=42]]!!"), (b"\x0f", "!![[SI]]!!"), (b"q", "q"),
    ], "q", "q");
}

#[test]
#[cfg(windows)]
fn a_string_terminator_interrupts_the_pending_jis_payload_character() {
    check_splits(50220, true, &[
        (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#),
        (b"\x1b]$\x07", "!![[FRG:hex=1B5D]]!!!![[BAD:hex=24]]!!!![[FRG:hex=07]]!!"), (b"$\"", "あ"),
    ], "あ", "あ");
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
        s.receive_checked(0, data, data_text, "");
        s.receive_checked(1, stderr, stderr_text, "");
        s.echo(b"\xe4");
        s.output.check_and_clear_recording(b"", "", "");
        let handle = s.display.0;
        let mut estimate = 0;
        unsafe {
            assert_eq!(tc_preflight(handle, 1, 0, std::ptr::null(), 0, s.receive_flags(), &mut estimate), 0);
            assert_eq!(tc_set_limit(handle, estimate - 1), 0);
            effects::expect_empty(2, |out| tc_complete(handle, s.receive_flags(), out));
            assert_eq!(tc_set_limit(handle, u64::MAX), 0);
        }
        assert_eq!(s.row(), "AB");
        let start = s.output.decoded.len();
        s.eof_checked(eof_text);
        assert_eq!(s.row(), "AB��");
        assert_eq!(&s.output.decoded[start..], &[
            (0xfffd, OBSERVED_CHARACTER),
            (0xfffd, OBSERVED_CHARACTER | OBSERVED_STDERR),
        ]);
        let observed = s.output.decoded.len();
        s.eof_checked("");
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
    for (page, script, tail, fragment) in [
        (0, RecordingScript::new(&[(b"\xef\xbb\xbf\xe3\x81\x82", "あ", "")]),
            &b"\xe3\x81"[..], "!![[FRG:hex=E381]]!!"),
        (932, RecordingScript::new(&[(b"\x82\xa0", "あ", "")]), b"\x82", "!![[FRG:hex=82]]!!"),
        (51932, RecordingScript::new(&[(b"\xa4\xa2", "あ", "")]), b"\x8f\xa1", "!![[FRG:hex=8FA1]]!!"),
        (50220, RecordingScript::new(&[
            (b"\x1b$B", r#"!![[ESC:"$B"]]!!"#, ""), (b"$\"", "あ", ""),
        ]), b"$", "!![[FRG:hex=24]]!!"),
    ] {
        for split in script.splits() {
            let mut s = Session::new(page, true);
            script.play_with_retry_at_split(&mut s, split);
            assert_eq!(s.row(), "あ");
            s.receive_checked(0, tail, "", "");
            s.check_repeated_eof(fragment);
            let out = s.cutoff();
            out.check_recording(b"", "", "あ�");
            assert_eq!(out.observed, "あ�");
            assert_eq!(s.row(), "あ�");
        }
    }
}
