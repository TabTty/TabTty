use std::{cell::Cell, ffi::c_void, mem::MaybeUninit, ptr, slice};
use tabtty_terminal::*;

struct Handle(*mut c_void);

impl Handle {
    fn encoded(page: u32) -> Self {
        let mut handle = ptr::null_mut();
        assert_eq!(unsafe { tc_create(80, 5, 100, 1, page, 0, u64::MAX, &mut handle) }, 0);
        Self(handle)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { tc_destroy(self.0) }
    }
}

struct Session {
    display: Handle,
    text: Handle,
    interval: Cell<u32>,
}

impl Session {
    fn new() -> Self {
        Self::encoded(0)
    }

    fn encoded(page: u32) -> Self {
        let display = Handle::encoded(page);
        let text = Handle::encoded(page);
        assert_eq!(unsafe { tc_receive_only(text.0) }, 0);
        let session = Self { display, text, interval: Cell::new(0) };
        session.resume();
        session
    }

    fn resume(&self) {
        let owner = self.interval.get() + 1;
        assert_eq!(unsafe { tc_part_begin(self.display.0, self.text.0, 0, owner) }, 0);
        self.interval.set(owner);
    }

    fn receive(&self, bytes: &[u8], expected: &[u8]) {
        self.from_source(0, bytes, expected);
    }

    fn from_source(&self, source: u32, bytes: &[u8], expected: &[u8]) {
        self.feed(2, source, bytes, expected);
    }

    fn feed(&self, flags: u32, source: u32, bytes: &[u8], expected: &[u8]) {
        let mut display = MaybeUninit::uninit();
        let mut text = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_feed(self.display.0, self.text.0, flags, source, bytes.as_ptr(), bytes.len() as u32,
                0, display.as_mut_ptr(), text.as_mut_ptr()), 0);
            Self::check(text.assume_init(), expected);
        }
    }

    fn flush(&self) {
        self.flush_with_flags(2);
    }

    fn cutoff(&self, expected: &[u8]) {
        let owner = self.interval.get();
        let mut display = MaybeUninit::uninit();
        let mut out = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_part_end(self.display.0, self.text.0, 0, owner, owner + 1, 0,
                display.as_mut_ptr(), out.as_mut_ptr()), 0);
            self.interval.set(owner + 1);
            Self::check(out.assume_init(), expected);
        }
    }

    fn eof(&self, expected: &[u8]) {
        let mut display = MaybeUninit::uninit();
        let mut text = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_complete(self.display.0, self.text.0, 2, 0, 1, display.as_mut_ptr(), text.as_mut_ptr()), 0);
            Self::check(text.assume_init(), expected);
        }
    }

    fn flush_with_flags(&self, flags: u32) {
        let mut out = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_flush_text(self.text.0, flags, out.as_mut_ptr()), 0);
            Self::check(out.assume_init(), b"");
        }
    }

    unsafe fn check(out: Effects, expected: &[u8]) {
        assert_eq!(out.recording_refused, 0);
        assert_eq!(slice::from_raw_parts(out.text, out.text_length as usize), expected);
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
    session.flush();
    session.flush();
    let session = Session::encoded(50220);
    session.receive(b"\x1b$B\x24\x22\x1b(B", "!![[ESC:\"$B\"]]!!あ!![[ESC:\"(B\"]]!!".as_bytes());
    session.flush();
    session.flush();
}

#[test]
fn eof_settles_a_literal_prefix_before_a_later_partial_character() {
    let s = Session::new();
    s.receive(b"!\xc3", b"");
    s.eof(b"!![[FRG:hex=21]]!!!![[FRG:hex=C3]]!!");
    s.cutoff(b"");
    s.flush_with_flags(0);
    s.flush_with_flags(0);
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
    s.flush();
    s.flush();
}

#[test]
fn ordinary_flushes_at_every_byte_split_preserve_complete_operations() {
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
            s.flush();
            s.receive(&input[split..], if split == input.len() { b"" } else { expected });
            s.flush();
            s.flush();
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
    session.flush();
    session.flush();
}

#[test]
fn utf8_records_original_invalid_bytes_and_an_interrupted_initial_signature() {
    let session = Session::new();
    session.receive(&[0xef], b"");
    session.flush();
    session.from_source(1, b"X", b"!![[FRG:hex=EF]]!!X");
    session.receive(&[0xbb, 0xbf], b"!![[FRG:hex=BBBF]]!!");
    session.receive(&[0xff, 0xef, 0xbf, 0xbd], "!![[BAD:hex=FF]]!!�".as_bytes());
    session.flush();
    session.flush();
}

#[test]
fn text_quotes_string_controls_without_executing_the_payload() {
    let session = Session::new();
    session.receive(b"\x1b]0;a]]!!b", b"");
    session.flush();
    session.receive(b"\x07", br#"!![[OSC:0,"a\u005D\u005D!!b",end=BEL]]!!"#);
    session.flush();
    session.flush();
}

#[test]
fn interleaved_sources_fragment_a_control_at_the_interruption() {
    let session = Session::new();
    session.receive(b"\x1b[", b"");
    session.from_source(1, b"ERROR", b"!![[FRG:hex=1B5B]]!!ERROR");
    session.receive(b"3", b"");
    session.flush();
    session.receive(b"1m", b"!![[FRG:hex=33316D]]!!");
    session.flush();
    session.flush();
}

#[test]
fn literal_marker_prefix_is_escaped_and_a_partial_prefix_finishes_once() {
    let session = Session::new();
    session.receive(b"!!", b"");
    session.flush();
    session.receive(b"[[BS]]!!", b"!![[!![[]]!!BS]]");
    session.flush();
    session.cutoff(b"!![[FRG:hex=2121]]!!");
    session.flush_with_flags(0);
    session.flush_with_flags(0);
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
        session.flush();
        session.flush();
    }
}

#[test]
fn text_acceptance_examples_preserve_each_operation_boundary() {
    use Step::*;
    enum Step<'a> {
        Receive(u32, &'a [u8], &'a [u8]), Flush, Stop(&'a [u8]), Resume, Eof(&'a [u8]),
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
        &[Receive(0, b"\x1b[", b""), Flush, Receive(0, b"31m", b"!![[SGR:31]]!!")],
        &[Receive(0, b"\x1b[", b""), Stop(b"!![[FRG:hex=1B5B]]!!"), Resume, Receive(0, b"31m", b"!![[FRG:hex=33316D]]!!")],
        &[Receive(0, b"\x1b[", b""), Receive(1, b"ERROR", b"!![[FRG:hex=1B5B]]!!ERROR"), Receive(0, b"31m", b"!![[FRG:hex=33316D]]!!")],
        &[Receive(0, b"\x1b[31", b""), Receive(0, b"\x18", b"!![[FRG:hex=1B5B3331]]!!!![[CAN]]!!")],
        &[Receive(0, b"\xff", b"!![[BAD:hex=FF]]!!"), Receive(0, b"\xef\xbf\xbd", b"\xef\xbf\xbd")],
        &[Receive(0, b"\x1b]0;a]]!!b\x07", br#"!![[OSC:0,"a\u005D\u005D!!b",end=BEL]]!!"#)],
        &[Receive(0, b"\x1f", b"!![[US]]!!")],
        &[Receive(0, b"\x1b[999z", b"!![[UNK:hex=1B5B3939397A]]!!")],
        &[Receive(0, b"!![[BS]]!!", b"!![[!![[]]!!BS]]"), Flush, Eof(b"!![[FRG:hex=2121]]!!"), Stop(b"")],
        &[Receive(0, b"\xef", b""), Flush, Receive(0, b"\xbb\xbf", b"")],
        &[Receive(0, b"\xef", b""), Receive(1, b"X", b"!![[FRG:hex=EF]]!!X"), Receive(0, b"\xbb\xbf", b"!![[FRG:hex=BBBF]]!!")],
        &[Receive(0, b"\x1b[3", b""), Receive(0, "あmZ".as_bytes(), "!![[FRG:hex=1B5B33]]!!あmZ".as_bytes())],
        &[Stop(b""), Receive(0, b"\xc3", b""), Resume, Receive(0, b"\xa9\n", b"!![[FRG:hex=A9]]!!\n"), Stop(b"")],
        &[Stop(b""), Receive(0, "は".as_bytes(), b""), Resume, Receive(0, "\u{3099}\n".as_bytes(), b"\xe3\x82\x99\n")],
    ];
    for case in cases {
        let session = Session::new();
        let mut flags = 2;
        for step in *case {
            match step {
                Receive(source, input, expected) => session.feed(flags, *source, input, expected),
                Flush => session.flush_with_flags(flags),
                Eof(expected) => session.eof(expected),
                Stop(expected) => { session.cutoff(expected); flags = 0; }
                Resume => { session.resume(); flags = 2; }
            }
        }
        session.flush_with_flags(flags);
        session.flush_with_flags(flags);
    }
}

#[test]
fn single_controls_preserve_tabs_and_line_endings_and_name_other_controls() {
    let session = Session::new();
    session.receive(b"\t\rX\n\x0c", b"\t\rX\n!![[FF]]!!");
    session.receive(b"\x1f", b"!![[US]]!!");
    session.flush();
    session.flush();
}
