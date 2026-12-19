use super::Handle;
use std::{cell::Cell, mem::MaybeUninit};
use tabtty_terminal::{tc_part_begin, tc_part_end, Effects};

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
    pub(super) fn end_interval(&self) -> Effects {
        let owner = self.interval.get();
        let cutoff = owner + 1;
        let mut out = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_part_end(self.display.0, self.format, owner, cutoff, 0, out.as_mut_ptr()), 0);
            self.interval.set(cutoff);
            out.assume_init()
        }
    }
}
