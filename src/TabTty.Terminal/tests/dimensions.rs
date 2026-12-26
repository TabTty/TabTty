use std::{mem::MaybeUninit, ptr};
use tabtty_terminal::*;

#[path = "support/effects.rs"]
pub mod effects;
#[path = "support/handle.rs"]
mod handle;
use handle::Handle;

#[test]
fn create_and_resize_check_the_same_dimensions_but_only_resize_clamps() {
    unsafe {
        let display = Handle::create(2, 1, 100, 0, false);
        let mut cost = 0;
        let mut plan = ptr::null_mut();
        for w in [1, 2, 1024, 1025] {
            for h in [0, 1, 512, 513] {
                let invalid = i32::from(!matches!(w, 2 | 1024) || !matches!(h, 1 | 512));
                assert_eq!(tc_resize_required(display.0, w, h, &mut cost), invalid);
                assert_eq!(tc_resize_prepare(display.0, w, h, &mut plan), invalid);
                assert_eq!(plan.is_null(), invalid != 0);
                tc_resize_drop(plan);
                for ambiguous_width in 0..=3 {
                    let status = if matches!(ambiguous_width, 1 | 2) {
                        invalid
                    } else {
                        1
                    };
                    let mut result = ptr::null_mut();
                    assert_eq!(
                        tc_create_required(w, h, 512, ambiguous_width, 0, &mut cost),
                        status
                    );
                    assert_eq!(
                        tc_create(w, h, 512, ambiguous_width, 0, 0, cost, &mut result),
                        status
                    );
                    assert_eq!(result.is_null(), status != 0);
                    tc_destroy(result);
                }
            }
        }
        assert_eq!(tc_create_required(2, 101, 100, 1, 0, &mut cost), 1);
        assert_eq!(tc_create(2, 101, 100, 1, 0, 0, u64::MAX, &mut plan), 1);
        let mut clamped = 0;
        assert_eq!(tc_resize_required(display.0, 2, 100, &mut clamped), 0);
        assert_eq!(tc_resize_required(display.0, 2, 101, &mut cost), 0);
        assert_eq!(cost, clamped);
        assert_eq!(tc_set_limit(display.0, cost), 0);
        assert_eq!(tc_resize_prepare(display.0, 2, 101, &mut plan), 0);
        effects::expect_empty(0, |out| tc_resize_apply(display.0, plan, out));
        tc_resize_drop(plan);
        let mut screen = MaybeUninit::uninit();
        assert_eq!(tc_screen_state(display.0, screen.as_mut_ptr()), 0);
        assert_eq!(screen.assume_init().rows, 100);
    }
}

#[test]
fn invalid_creation_parameters_take_precedence_over_a_short_allowance() {
    unsafe {
        assert_eq!(tc_create_required(8, 2, 100, 1, 0, ptr::null_mut()), 1);
        assert_eq!(tc_create(8, 2, 100, 1, 0, 0, 0, ptr::null_mut()), 1);
        for (retained, page) in [(99, 0), (100001, 0), (100, 65001), (100, u32::MAX)] {
            let mut cost = u64::MAX;
            assert_eq!(tc_create_required(8, 2, retained, 1, page, &mut cost), 1);
            assert_eq!(cost, 0);
            let mut result = ptr::dangling_mut();
            assert_eq!(tc_create(8, 2, retained, 1, page, 0, 0, &mut result), 1);
            assert!(result.is_null());
        }
        let mut result = ptr::dangling_mut();
        assert_eq!(tc_create(8, 2, 100, 1, 0, 2, 0, &mut result), 1);
        assert!(result.is_null());
    }
}

#[test]
fn exact_creation_budget_and_resize_plan_ownership_are_checked_at_use() {
    unsafe {
        for page in [
            0,
            #[cfg(windows)]
            932,
        ] {
            let mut cost = 0;
            assert_eq!(tc_create_required(8, 5, 100, 1, page, &mut cost), 0);
            let mut result = ptr::dangling_mut();
            assert_eq!(tc_create(8, 5, 100, 1, page, 0, cost - 1, &mut result), 2);
            assert!(result.is_null());
            assert_eq!(tc_create(8, 5, 100, 1, page, 2, cost, &mut result), 1);
            assert!(result.is_null());
            let _display = Handle::create_with_limit(8, 5, 100, page, false, cost);
        }

        let owner = Handle::create(8, 5, 100, 0, false);
        let other = Handle::create(8, 5, 100, 0, false);
        let prepare = || {
            let mut plan = ptr::null_mut();
            assert_eq!(tc_resize_prepare(owner.0, 7, 4, &mut plan), 0);
            plan
        };
        let foreign = prepare();
        effects::expect_empty(1, |out| tc_resize_apply(other.0, foreign, out));
        tc_resize_drop(foreign);
        let stale = prepare();
        let current = prepare();
        effects::expect_empty(0, |out| tc_resize_apply(owner.0, current, out));
        effects::expect_empty(1, |out| tc_resize_apply(owner.0, current, out));
        effects::expect_empty(1, |out| tc_resize_apply(owner.0, stale, out));
        tc_resize_drop(current);
        tc_resize_drop(stale);
    }
}
