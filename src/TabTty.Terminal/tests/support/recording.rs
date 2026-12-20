use super::Handle;
use std::{cell::Cell, mem::MaybeUninit, slice};
use tabtty_terminal::{tc_part_begin, tc_part_end, Effects};

pub(super) struct Session {
    pub(super) display: Handle,
    format: u32,
    interval: Cell<u32>,
}

impl Session {
    /// The display owns these bytes until its next operation.
    #[track_caller]
    unsafe fn text(out: &Effects) -> &[u8] {
        if out.text_length == 0 { return &[]; }
        slice::from_raw_parts(out.text, out.text_length as usize)
    }

    /// Check the borrowed output before the next operation on its display.
    #[track_caller]
    pub(super) unsafe fn check_recording(out: &Effects, text: &[u8], terminal: &str) {
        assert_eq!(out.recording_refused, 0);
        assert_eq!(Self::text(out), text);
        Self::check_terminal(out, terminal);
    }

    #[track_caller]
    unsafe fn check_terminal(out: &Effects, expected: &str) {
        if expected.is_empty() {
            assert_eq!(out.terminal_length, 0);
            return;
        }
        let bytes: Vec<_> = expected.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(out.terminal_length as usize, bytes.len());
        assert_eq!(slice::from_raw_parts(out.terminal, bytes.len()), bytes);
    }

    #[track_caller]
    pub(super) fn recording(display: Handle, format: u32) -> Self {
        let session = Self { display, format, interval: Cell::new(0) };
        session.resume();
        session
    }

    #[track_caller]
    pub(super) fn resume(&self) {
        let owner = self.interval.get() + 1;
        assert_eq!(unsafe { tc_part_begin(self.display.0, self.format, owner) }, 0);
        self.interval.set(owner);
    }

    #[track_caller]
    pub(super) fn stop(&self, terminal: &str) {
        self.stop_with_text(b"", terminal);
    }

    #[track_caller]
    pub(super) fn stop_with_text(&self, text: &[u8], terminal: &str) {
        let owner = self.interval.get();
        let cutoff = owner + 1;
        let mut out = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_part_end(self.display.0, self.format, owner, cutoff, 0, out.as_mut_ptr()), 0);
            self.interval.set(cutoff);
            let effects = out.assume_init();
            assert_eq!(effects.reply_length, 0, "unexpected reply at recording stop");
            Self::check_recording(&effects, text, terminal);
        }
    }
}
