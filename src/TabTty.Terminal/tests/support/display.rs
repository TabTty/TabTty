use super::Handle;
use std::{ffi::c_void, mem::MaybeUninit, ptr};
use tabtty_terminal::{tc_resize_apply, tc_resize_drop, tc_resize_prepare, tc_snapshot, Effects, SnapshotView};

impl Handle {
    #[track_caller]
    pub(super) fn snapshot(&self) -> SnapshotView {
        let mut view = MaybeUninit::uninit();
        unsafe {
            assert_eq!(tc_snapshot(self.0, view.as_mut_ptr()), 0);
            view.assume_init()
        }
    }

    #[track_caller]
    pub(super) fn prepare_resize(&self, columns: i32, rows: i32) -> Resize<'_> {
        let mut plan = ptr::null_mut();
        assert_eq!(unsafe { tc_resize_prepare(self.0, columns, rows, &mut plan) }, 0);
        Resize { display: self, plan }
    }
}

pub(super) struct Resize<'a> {
    display: &'a Handle,
    plan: *mut c_void,
}

impl Resize<'_> {
    #[track_caller]
    pub(super) fn apply(self, expected_status: i32) -> Effects {
        let mut effects = MaybeUninit::uninit();
        unsafe {
            let status = tc_resize_apply(self.display.0, self.plan, effects.as_mut_ptr());
            assert_eq!(status, expected_status);
            effects.assume_init()
        }
    }
}

impl Drop for Resize<'_> {
    fn drop(&mut self) { unsafe { tc_resize_drop(self.plan); } }
}
