use super::{effects, Handle};
use std::cell::Cell;
use tabtty_terminal::tc_part_begin;

pub(super) struct Session {
    pub(super) display: Handle,
    format: u32,
    interval: Cell<u32>,
}

impl Session {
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
        unsafe {
            let out = effects::stop(self.display.0, self.format, owner, cutoff);
            self.interval.set(cutoff);
            effects::assert_recording(&out, text, terminal);
        }
    }
}
