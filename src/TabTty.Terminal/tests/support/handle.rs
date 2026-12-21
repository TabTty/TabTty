use std::{ffi::c_void, ptr};
use tabtty_terminal::{tc_create, tc_destroy};

pub struct Handle(pub(super) *mut c_void);

impl Handle {
    #[track_caller]
    pub fn create(columns: i32, rows: i32, retained: i32, page: u32, kana: bool) -> Self {
        Self::create_with_limit(columns, rows, retained, page, kana, u64::MAX)
    }

    #[track_caller]
    pub(super) fn create_with_limit(
        columns: i32, rows: i32, retained: i32, page: u32, kana: bool, limit: u64,
    ) -> Self {
        let mut handle = ptr::null_mut();
        assert_eq!(unsafe { tc_create(columns, rows, retained, 1, page, kana.into(), limit, &mut handle) }, 0);
        assert!(!handle.is_null());
        Self(handle)
    }
}

impl Drop for Handle {
    fn drop(&mut self) { unsafe { tc_destroy(self.0) } }
}
