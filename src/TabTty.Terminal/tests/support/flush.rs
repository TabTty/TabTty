use super::Handle;
use std::mem::MaybeUninit;
use tabtty_terminal::tc_flush_text;

impl Handle {
    #[track_caller]
    pub(super) fn check_flush(&self, flags: u32, context: &str) {
        let mut out = MaybeUninit::uninit();
        let effects = unsafe {
            assert_eq!(tc_flush_text(self.0, flags, out.as_mut_ptr()), 0, "{context}");
            out.assume_init()
        };
        assert_eq!(effects.recording_refused, 0, "{context}");
        assert_eq!(effects.text_length, 0, "{context}");
        assert_eq!(effects.terminal_length, 0, "{context}");
    }

    #[track_caller]
    pub(super) fn check_repeated_flush(&self, flags: u32, context: &str) {
        self.check_flush(flags, context);
        self.check_flush(flags, context);
    }
}
