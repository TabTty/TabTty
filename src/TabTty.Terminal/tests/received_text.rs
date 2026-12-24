use tabtty_terminal::*;

#[path = "support/effects.rs"]
mod effects;
#[path = "support/feed.rs"]
mod feed;
#[path = "support/handle.rs"]
mod handle;
use handle::Handle;
#[path = "support/formats.rs"]
pub mod formats;
use formats::TEXT;

#[path = "support/recording.rs"]
mod recording;
use recording::Session;

impl Session {
    fn new() -> Self {
        Self::encoded(0)
    }

    fn encoded(page: u32) -> Self {
        Self::recording(Handle::create(80, 5, 100, page, false), TEXT)
    }

    fn receive(&self, bytes: &[u8], expected: &[u8]) {
        self.from_source(0, bytes, expected);
    }

    fn from_source(&self, source: u32, bytes: &[u8], expected: &[u8]) {
        let out = self.display.feed(source, bytes, 0, b"");
        unsafe { effects::assert_recording(&out, expected, ""); }
    }

    fn eof(&self, expected: &[u8]) {
        unsafe {
            let out = effects::expect_recording_only(0, |out| tc_complete(self.display.0, 0, out));
            effects::assert_recording(&out, expected, "");
        }
    }
}

#[test]
#[cfg(windows)]
fn legacy_character_bytes_survive_boundaries_and_string_decoding() {
    let session = Session::encoded(932);
    session.receive(b"\x82", b"");
    session.from_source(1, b"X", b"!![[FRG:hex=82]]!!X");
    session.receive(b"\xa0", b"!![[FRG:hex=A0]]!!");
    session.receive(b"\x82!", b"!![[BAD:hex=82]]!!");
    session.receive(b"\x1b]0;\x82\xa0\x07", "!!![[OSC:0,\"あ\",end=BEL]]!!".as_bytes());
    session.receive(b"\x1b[3\x82", b"");
    session.receive(b"\xa0m", "!![[FRG:hex=1B5B33]]!!あm".as_bytes());
    session.receive(b"\x1b]0;\x82\xa0\x82\x07", b"!![[FRG:hex=1B5D303B82A0]]!!!![[BAD:hex=82]]!!!![[FRG:hex=07]]!!");
    session.receive(b"\x82", b"");
    session.eof(b"!![[FRG:hex=82]]!!");
    let session = Session::encoded(50220);
    session.receive(b"\x1b$B\x24\x22\x1b(B", "!![[ESC:\"$B\"]]!!あ!![[ESC:\"(B\"]]!!".as_bytes());
}

#[test]
fn unfinished_osc_requires_the_entire_utf16_fragment_before_cutoff() {
    let session = Session::new();
    session.receive(b"\x1b]", b"");
    session.receive(&vec![b'a'; 90_000], b"");
    let display = session.display.0;
    let mut required = 0;
    unsafe {
        assert_eq!(tc_part_end_required(display, TEXT, 1, &mut required), 0);
        assert_eq!(tc_set_limit(display, required - 1), 0);
        effects::end_part(display, TEXT, 1, 2, false, 2);
        assert_eq!(tc_set_limit(display, required), 0);
        let tail = effects::stop(display, TEXT, 1, 2);
        assert_eq!(tail.text_length, 360_040);
        let expected = format!("!![[FRG:hex=1B5D{}]]!!", "61".repeat(90_000));
        effects::assert_recording(&tail, expected.as_bytes(), "");
        assert!(tc_quota_bytes(display) + u64::from(tail.text_length) <= required);
        effects::end_part(display, TEXT, 1, 2, false, PART_INACTIVE);
    }
}

#[test]
fn text_accepts_exactly_512_kib_of_fragment_markers_and_rejects_a_larger_result() {
    // FRG adds 16 characters around two hex digits per original byte.
    for (letters, refused) in [(131_062, 0), (131_063, 1)] {
        let session = Session::new();
        session.receive(b"\x1b]", b"");
        session.receive(&vec![b'a'; letters], b"");
        let display = session.display.0;
        unsafe {
            let mut required = 0;
            assert_eq!(tc_part_end_required(display, TEXT, 1, &mut required), 0);
            assert_eq!(tc_set_limit(display, required), 0);
            let out = effects::expect_success(|out| tc_part_end(display, TEXT, 1, 2, 0, out));
            assert_eq!(out.recording_refused, refused);
            assert_eq!(out.terminal_length, 0);
            if refused == 0 {
                assert_eq!(out.text_length, 512 * 1024);
                let expected = format!("!![[FRG:hex=1B5D{}]]!!", "61".repeat(letters));
                effects::assert_recording(&out, expected.as_bytes(), "");
            } else {
                assert_eq!(out.text_length, 0);
            }
        }
    }
}

#[test]
fn eof_settles_a_literal_prefix_before_a_later_partial_character() {
    let s = Session::new();
    s.receive(b"!\xc3", b"");
    s.eof(b"!![[FRG:hex=21]]!!!![[FRG:hex=C3]]!!");
    s.stop("");
}

#[test]
fn invalid_byte_after_string_escape_belongs_to_a_new_operation() {
    let s = Session::new();
    s.receive(b"\x1b]x\x1b\xffq", b"!![[FRG:hex=1B5D78]]!!!![[FRG:hex=1B]]!!!![[BAD:hex=FF]]!!q");
    s.eof(b"");
    s.stop("");
}

#[test]
fn incomplete_character_after_string_escape_separates_the_old_string_at_cutoff() {
    let expected = b"!![[FRG:hex=1B5D78]]!!!![[FRG:hex=1BC3]]!!";
    let s = Session::new();
    s.receive(b"\x1b]x\x1b\xc3", b"");
    s.eof(expected);
    s.eof(b"");
    s.stop("");

    let s = Session::new();
    s.receive(b"\x1b]x\x1b\xc3", b"");
    s.stop_with_text(expected, "");
    s.resume();
    s.receive(b"\xa9q", b"!![[FRG:hex=A9]]!!q");
}

#[test]
fn escape_after_unterminated_string_starts_a_new_control() {
    let s = Session::new();
    s.receive(b"\x1b]0;old\x1b", b"");
    s.receive(b"[", b"!![[FRG:hex=1B5D303B6F6C64]]!!");
    s.receive(b"31m", b"!![[SGR:31]]!!");
    s.receive(b"!\xc3", b"");
    s.from_source(1, b"z", b"!!![[FRG:hex=C3]]!!z");
    s.receive(b"\xa9", b"!![[FRG:hex=A9]]!!");
}

#[test]
fn every_byte_split_preserves_complete_operations() {
    for (input, expected) in [
        (&b"\x1b[38:2::255:0:0m"[..], &b"!![[SGR:38:2::255:0:0]]!!"[..]),
        (b"\x1b[005b", b"!![[REP:005]]!!"),
        (b"\x1b[5 q", br#"!![[CSI:"5 q"]]!!"#),
        (b"\x1b[!p", br#"!![[CSI:"!p"]]!!"#),
        (b"\x1b[>5m", b"!![[UNK:hex=1B5B3E356D]]!!"),
        (b"\x1b(B", br#"!![[ESC:"(B"]]!!"#),
        (b"\x1bP\x01\t\x1b\\", br#"!![[DCS:"\u0001\t",end=ST]]!!"#),
        ("\x1b]08;日本\x1b\\".as_bytes(), "!![[OSC:08,\"日本\",end=ST]]!!".as_bytes()),
        (b"!![[", b"!![[!![[]]!!"),
        ("界".as_bytes(), "界".as_bytes()),
    ] {
        for split in 0..=input.len() {
            let s = Session::new();
            s.receive(&input[..split], if split == input.len() { expected } else { b"" });
            s.receive(&input[split..], if split == input.len() { b"" } else { expected });
        }
    }
}

#[test]
fn unknown_escapes_invalid_units_and_c1_preserve_order_and_original_bytes() {
    let session = Session::new();
    session.receive(b"\x1bQ\x1b(Z", b"!![[UNK:hex=1B51]]!!!![[UNK:hex=1B285A]]!!");
    session.receive("!\u{85}".as_bytes(), b"!!![[CTL:hex=C285]]!!");
    session.receive(b"!\xff", b"!!![[BAD:hex=FF]]!!");
    session.receive(b"\x1b]0;\xe3", b"");
    session.from_source(1, b"X", b"!![[FRG:hex=1B5D303BE3]]!!X");
    session.receive(b"\x81\x82\x07", b"!![[FRG:hex=818207]]!!");
}

#[test]
fn utf8_records_original_invalid_bytes_and_an_interrupted_initial_signature() {
    let session = Session::new();
    session.receive(&[0xef], b"");
    session.from_source(1, b"X", b"!![[FRG:hex=EF]]!!X");
    session.receive(&[0xbb, 0xbf], b"!![[FRG:hex=BBBF]]!!");
    session.receive(&[0xff, 0xef, 0xbf, 0xbd], "!![[BAD:hex=FF]]!!�".as_bytes());
}

#[test]
fn text_quotes_string_controls_without_executing_the_payload() {
    let session = Session::new();
    session.receive(b"\x1b]0;a]]!!b", b"");
    session.receive(b"\x07", br#"!![[OSC:0,"a\u005D\u005D!!b",end=BEL]]!!"#);
}

#[test]
fn interleaved_sources_fragment_a_control_at_the_interruption() {
    let session = Session::new();
    session.receive(b"\x1b[", b"");
    session.from_source(1, b"ERROR", b"!![[FRG:hex=1B5B]]!!ERROR");
    session.receive(b"3", b"");
    session.receive(b"1m", b"!![[FRG:hex=33316D]]!!");
}

#[test]
fn literal_marker_prefix_is_escaped_and_a_partial_prefix_finishes_once() {
    let session = Session::new();
    session.receive(b"!!", b"");
    session.receive(b"[[BS]]!!", b"!![[!![[]]!!BS]]");
    session.stop_with_text(b"!![[FRG:hex=2121]]!!", "");
}

#[test]
fn numeric_controls_preserve_the_received_spelling() {
    for (input, expected) in [
        (&b"\x1b[C"[..], &b"!![[CUF]]!!"[..]),
        (b"\x1b[0C", b"!![[CUF:0]]!!"),
        (b"\x1b[003C", b"!![[CUF:003]]!!"),
        (b"\x1b[;34H", b"!![[CUP:;34]]!!"),
        (b"\x1b[31mR\x1b[0m", b"!![[SGR:31]]!!R!![[SGR:0]]!!"),
        (b"\x1b[999z", b"!![[UNK:hex=1B5B3939397A]]!!"),
    ] {
        let session = Session::new();
        session.receive(input, expected);
    }
}

#[test]
fn text_acceptance_examples_preserve_each_operation_boundary() {
    use Step::*;
    enum Step<'a> {
        Receive(u32, &'a [u8], &'a [u8]), Stop(&'a [u8]), Resume, Eof(&'a [u8]),
    }
    let cases: &[&[Step]] = &[
        &[Receive(0, b"KY", b"KY"), Receive(0, b"\x08", b"!![[BS]]!!"), Receive(0, b"X", b"X"),
            Receive(0, b"\x08", b"!![[BS]]!!"), Receive(0, b"Y", b"Y"), Receive(0, b"\r", b"\r"), Receive(0, b"\n", b"\n")],
        &[Receive(0, b"\x1b[31m", b"!![[SGR:31]]!!"), Receive(0, b"R", b"R"), Receive(0, b"\x1b[0m", b"!![[SGR:0]]!!")],
        &[Receive(0, b"\t", b"\t"), Receive(0, b"\r", b"\r"), Receive(0, b"X", b"X"), Receive(0, b"\n", b"\n"), Receive(0, b"\x0c", b"!![[FF]]!!")],
        &[Receive(0, b"\x1b[C", b"!![[CUF]]!!"), Receive(0, b"\x1b[0C", b"!![[CUF:0]]!!"), Receive(0, b"\x1b[003C", b"!![[CUF:003]]!!")],
        &[Receive(0, b"\x1b[;34H", b"!![[CUP:;34]]!!")],
        &[Receive(0, b"!![[BS]]!!X", b"!![[!![[]]!!BS]]!!X")],
        &[Receive(0, b"abc!!", b"abc"), Stop(b"!![[FRG:hex=2121]]!!")],
        &[Receive(0, b"\x1b[", b""), Receive(0, b"31m", b"!![[SGR:31]]!!")],
        &[Receive(0, b"\x1b[", b""), Stop(b"!![[FRG:hex=1B5B]]!!"), Resume, Receive(0, b"31m", b"!![[FRG:hex=33316D]]!!")],
        &[Receive(0, b"\x1b[", b""), Receive(1, b"ERROR", b"!![[FRG:hex=1B5B]]!!ERROR"), Receive(0, b"31m", b"!![[FRG:hex=33316D]]!!")],
        &[Receive(0, b"\x1b[31", b""), Receive(0, b"\x18", b"!![[FRG:hex=1B5B3331]]!!!![[CAN]]!!")],
        &[Receive(0, b"\xff", b"!![[BAD:hex=FF]]!!"), Receive(0, b"\xef\xbf\xbd", b"\xef\xbf\xbd")],
        &[Receive(0, b"\x1b]0;a]]!!b\x07", br#"!![[OSC:0,"a\u005D\u005D!!b",end=BEL]]!!"#)],
        &[Receive(0, b"\x1f", b"!![[US]]!!")],
        &[Receive(0, b"\x1b[999z", b"!![[UNK:hex=1B5B3939397A]]!!")],
        &[Receive(0, b"!![[BS]]!!", b"!![[!![[]]!!BS]]"), Eof(b"!![[FRG:hex=2121]]!!"), Stop(b"")],
        &[Receive(0, b"\xef", b""), Receive(0, b"\xbb\xbf", b"")],
        &[Receive(0, b"\xef", b""), Receive(1, b"X", b"!![[FRG:hex=EF]]!!X"), Receive(0, b"\xbb\xbf", b"!![[FRG:hex=BBBF]]!!")],
        &[Receive(0, b"\x1b[3", b""), Receive(0, "あmZ".as_bytes(), "!![[FRG:hex=1B5B33]]!!あmZ".as_bytes())],
        &[Stop(b""), Receive(0, b"\xc3", b""), Resume, Receive(0, b"\xa9\n", b"!![[FRG:hex=A9]]!!\n"), Stop(b"")],
        &[Stop(b""), Receive(0, "は".as_bytes(), b""), Resume, Receive(0, "\u{3099}\n".as_bytes(), b"\xe3\x82\x99\n")],
    ];
    for case in cases {
        let session = Session::new();
        for step in *case {
            match step {
                Receive(source, input, expected) => session.from_source(*source, input, expected),
                Eof(expected) => session.eof(expected),
                Stop(expected) => session.stop_with_text(expected, ""),
                Resume => session.resume(),
            }
        }
    }
}

#[test]
fn single_controls_preserve_tabs_and_line_endings_and_name_other_controls() {
    let session = Session::new();
    session.receive(b"\t\rX\n\x0c", b"\t\rX\n!![[FF]]!!");
    session.receive(b"\x1f", b"!![[US]]!!");
}
