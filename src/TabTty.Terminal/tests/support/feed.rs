use super::handle::Handle;
use std::mem::MaybeUninit;
use tabtty_terminal::{tc_feed, Effects};

impl Handle {
    #[track_caller]
    pub(super) fn feed(&self, source: u32, input: &[u8], flags: u32) -> Effects {
        let mut effects = MaybeUninit::uninit();
        let len = u32::try_from(input.len()).unwrap();
        unsafe {
            assert_eq!(tc_feed(self.0, source, input.as_ptr(), len, flags, effects.as_mut_ptr()), 0);
            let effects = effects.assume_init();
            assert_eq!(effects.recording_refused, 0, "recording refused during feed");
            effects
        }
    }
}
