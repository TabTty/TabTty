use super::{tc_resize_apply, tc_resize_drop, tc_resize_prepare, test_effects, Effects};
use std::{ffi::c_void, marker::PhantomData, ptr};

/// A plan borrows its display. Dropping an unapplied plan cancels it.
pub(crate) struct Resize<'a> {
    display: *mut c_void,
    plan: *mut c_void,
    _owner: PhantomData<&'a ()>,
}

impl<'a> Resize<'a> {
    /// The caller must keep the display alive at this address for the borrow.
    #[track_caller]
    pub(crate) unsafe fn prepare(display: *mut c_void, columns: i32, rows: i32) -> Self {
        let mut plan = ptr::null_mut();
        assert_eq!(tc_resize_prepare(display, columns, rows, &mut plan), 0);
        assert!(!plan.is_null());
        Self {
            display,
            plan,
            _owner: PhantomData,
        }
    }

    #[track_caller]
    pub(crate) fn apply(self, expected_status: i32) -> Effects {
        test_effects::expect_recording_only(expected_status, |out| unsafe {
            tc_resize_apply(self.display, self.plan, out)
        })
    }
}

impl Drop for Resize<'_> {
    fn drop(&mut self) {
        unsafe {
            tc_resize_drop(self.plan);
        }
    }
}
