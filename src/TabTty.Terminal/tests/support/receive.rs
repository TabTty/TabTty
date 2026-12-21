use super::Handle;
use tabtty_terminal::{tc_receive_plan, tc_set_limit, ReceivePlan};

impl Handle {
    /// Raw is eligible even when the display estimate fails.
    #[track_caller]
    pub(super) fn plan_receive(
        &self, source: u32, input: &[u8], flags: u32, interval: u32, status: i32,
    ) -> (u64, Vec<u8>) {
        let mut raw = vec![0; input.len()];
        let mut plan = ReceivePlan::default();
        let length = u32::try_from(input.len()).unwrap();
        assert_eq!(unsafe {
            tc_receive_plan(self.0, source, input.as_ptr(), length, flags, raw.as_mut_ptr(), 1, &mut plan)
        }, status);
        assert_eq!(plan.raw_interval, interval);
        if interval == 0 {
            assert!(raw.iter().all(|&byte| byte == 0), "unexpected Raw copy");
            raw.clear();
        } else {
            assert_eq!(raw, input);
        }
        assert_eq!(plan.display_bytes > 0, status == 0);
        (plan.display_bytes, raw)
    }

    /// Both scenario suites start with an unlimited display allowance.
    #[track_caller]
    pub(super) fn with_receive_plan(
        &self, source: u32, input: &[u8], flags: u32, interval: u32, feed: impl FnOnce(u64, &[u8]),
    ) -> u64 {
        let (limit, raw) = self.plan_receive(source, input, flags, interval, 0);
        assert_eq!(unsafe { tc_set_limit(self.0, limit) }, 0);
        feed(limit, &raw);
        assert_eq!(unsafe { tc_set_limit(self.0, u64::MAX) }, 0);
        limit
    }
}
