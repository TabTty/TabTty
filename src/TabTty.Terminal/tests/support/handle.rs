use std::{ffi::c_void, ptr};
use tabtty_terminal::{tc_create, tc_destroy};

pub(super) struct Handle(pub(super) *mut c_void);

impl Handle {
    #[track_caller]
    pub(super) fn create(columns: i32, rows: i32, retained: i32, page: u32, kana: bool) -> Self {
        let mut handle = ptr::null_mut();
        assert_eq!(unsafe { tc_create(columns, rows, retained, 1, page, kana.into(), u64::MAX, &mut handle) }, 0);
        Self(handle)
    }
}

impl Drop for Handle {
    fn drop(&mut self) { unsafe { tc_destroy(self.0) } }
}
