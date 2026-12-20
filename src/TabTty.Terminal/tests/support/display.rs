use super::{effects as test_effects, Handle};
use std::mem::MaybeUninit;
use tabtty_terminal::{
    tc_resize_apply, tc_resize_drop, tc_resize_prepare, tc_snapshot, Effects, SnapshotView,
};

#[path = "resize.rs"]
mod resize;
use resize::Resize;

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
        unsafe { Resize::prepare(self.0, columns, rows) }
    }
}
