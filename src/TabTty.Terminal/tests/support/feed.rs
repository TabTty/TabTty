use super::{effects, handle::Handle};
use tabtty_terminal::{tc_feed, Effects};

impl Handle {
    #[track_caller]
    pub(super) fn feed(&self, source: u32, input: &[u8], flags: u32, replies: &[u8]) -> Effects {
        let out = self.feed_collecting_replies(source, input, flags);
        unsafe { effects::assert_replies(&out, replies); }
        out
    }

    #[track_caller]
    pub(super) fn feed_collecting_replies(&self, source: u32, input: &[u8], flags: u32) -> Effects {
        let len = u32::try_from(input.len()).unwrap();
        let out = effects::expect_success(|out| unsafe { tc_feed(self.0, source, input.as_ptr(), len, flags, out) });
        assert_eq!(out.recording_refused, 0, "recording refused during feed");
        out
    }
}
