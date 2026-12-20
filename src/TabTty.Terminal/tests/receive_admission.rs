use std::{mem::MaybeUninit, ptr};
use tabtty_terminal::*;

#[path = "support/effects.rs"]
pub mod effects;
use effects::expect_empty;
#[path = "support/handle.rs"]
mod handle;
use handle::Handle;
#[path = "support/formats.rs"]
pub mod formats;
use formats::{RAW, TERMINAL, TEXT};

#[test]
fn cached_estimates_require_the_entire_input_and_current_allowance() {
    for len in [1024, 1025] {
        let display = Handle::create(80, 5, 100, 0, false);
        let mut bytes = vec![0; len];
        let flags = 128 << 8;
        let mut required = 0;
        unsafe {
            assert_eq!(
                tc_preflight(
                    display.0,
                    0,
                    0,
                    bytes.as_ptr(),
                    len as u32,
                    flags,
                    &mut required
                ),
                0
            );
            assert_eq!(tc_set_limit(display.0, required - 1), 0);
            let feed = |data: &[u8], status| {
                expect_empty(status, |out| tc_feed(display.0, 0, data.as_ptr(), data.len() as u32, flags, out));
            };
            feed(&bytes, 2);
            assert_eq!(tc_set_limit(display.0, required), 0);
            bytes[len - 4..].copy_from_slice(b"\x1b[6n");
            feed(&bytes, 4);
            bytes[len - 4..].fill(0);
            feed(&bytes, 0);
        }
    }
}

#[test]
fn receive_limits_only_publish_accepted_raw_bytes() {
    let display = Handle::create(80, 5, 100, 0, false);
    let h = display.0;
    let limit = 1 << 20;
    let mut input = vec![0u8; limit + 1];
    input[0] = b'X';
    let mut raw = vec![42; input.len()];
    let mut plan = ReceivePlan::default();
    let mut need = 0;
    unsafe {
        assert_eq!(tc_part_begin(h, RAW, 7), 0);
        for (len, status) in [(limit - 1, 0), (limit, 0), (limit + 1, 2)] {
            raw.fill(42);
            let size = len as u32;
            assert_eq!(
                tc_receive_plan(
                    h,
                    0,
                    input.as_ptr(),
                    size,
                    0,
                    raw.as_mut_ptr(),
                    1,
                    &mut plan
                ),
                status
            );
            assert_eq!(
                tc_preflight(h, 0, 0, input.as_ptr(), size, 0, &mut need),
                status
            );
            assert_eq!(plan.display_bytes, need);
            expect_empty(status, |out| tc_feed(h, 0, input.as_ptr(), size, 0, out));
            if status == 0 {
                assert_eq!(plan.raw_interval, 7);
                assert_eq!(raw[..len], input[..len]);
                assert_eq!(raw[len], 42);
            } else {
                assert_eq!((plan.raw_interval, need), (0, 0));
                assert!(raw.iter().all(|&x| x == 42));
            }
        }
        let data = input.as_ptr();
        let over = input.len() as u32;
        for len in [1, over] {
            for (source, p, flags, dest) in [
                (2, data, 0, raw.as_mut_ptr()),
                (0, ptr::null(), 0, raw.as_mut_ptr()),
                (0, data, TEXT, raw.as_mut_ptr()),
                (0, data, 0, ptr::null_mut()),
            ] {
                assert_eq!(
                    tc_receive_plan(h, source, p, len, flags, dest, 1, &mut plan),
                    1
                );
                assert_eq!(plan.raw_interval, 0);
            }
            assert_eq!(tc_preflight(h, 0, 0, ptr::null(), len, 0, &mut need), 1);
            expect_empty(1, |out| tc_feed(h, 0, ptr::null(), len, 0, out));
            expect_empty(1, |out| tc_feed(h, 3, data, len, 0, out));
            assert_eq!(tc_feed(h, 0, data, len, 0, ptr::null_mut()), 1);
            assert_eq!(tc_preflight(h, 0, 0, data, len, 0, ptr::null_mut()), 1);
        }
        assert_eq!(tc_preflight(h, 0, 3, data, 1, 0, &mut need), 1);
        assert_eq!(tc_preflight(h, 0, 3, data, over, 0, &mut need), 2);
        assert_eq!(
            tc_receive_plan(h, 0, ptr::null(), 0, 0, raw.as_mut_ptr(), 1, &mut plan),
            1
        );
        assert_eq!(tc_preflight(h, 0, 0, ptr::null(), 0, 0, &mut need), 0);
        expect_empty(0, |out| tc_feed(h, 0, ptr::null(), 0, 0, out));
        assert!(raw.iter().all(|&x| x == 42));
        assert_eq!(
            tc_receive_plan(h, 0, data, 1, 0, raw.as_mut_ptr(), 0, &mut plan),
            2
        );
        assert_eq!(
            (raw[0], plan.raw_interval, plan.display_bytes),
            (b'X', 7, 0)
        );
        assert_eq!(
            tc_receive_plan(h, 0, data, 1, 0, raw.as_mut_ptr(), 1, &mut plan),
            0
        );
        expect_empty(0, |out| tc_feed(h, 0, data, 1, 0, out));
        let mut state = MaybeUninit::uninit();
        assert_eq!(tc_screen_state(h, state.as_mut_ptr()), 0);
        assert_eq!(state.assume_init().cursor_column, 3);
    }
}

#[test]
fn recording_boundaries_invalidate_a_prepared_feed() {
    let display = Handle::create(80, 5, 100, 0, false);
    let h = display.0;
    let data = b"X".as_ptr();
    unsafe {
        let preflight = |flags, expected| {
            let mut required = u64::MAX;
            assert_eq!(tc_preflight(h, 0, 0, data, 1, flags, &mut required), expected);
            if expected == 0 {
                assert!((1..u64::MAX).contains(&required));
            } else {
                assert_eq!(required, 0);
            }
        };
        preflight(0, 0);
        assert_eq!(tc_part_begin(h, TERMINAL, 7), 0);
        preflight(0, 1);
        expect_empty(1, |out| tc_feed(h, 0, data, 1, 0, out));
        preflight(TERMINAL, 0);
        effects::assert_empty(&effects::stop(h, TERMINAL, 7, 8));
        preflight(TERMINAL, 1);
        let mut state = MaybeUninit::uninit();
        expect_empty(1, |out| tc_feed(h, 0, data, 1, TERMINAL, out));
        expect_empty(0, |out| tc_feed(h, 0, data, 1, 0, out));
        assert_eq!(tc_screen_state(h, state.as_mut_ptr()), 0);
        assert_eq!(state.assume_init().cursor_column, 1);
    }
}
