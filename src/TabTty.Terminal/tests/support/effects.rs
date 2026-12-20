use super::{tc_part_end, Effects};
use std::{ffi::c_void, mem::MaybeUninit};

#[track_caller]
pub fn assert_empty(out: &Effects) {
    assert_eq!(out.text_length, 0, "unexpected Text output");
    assert_eq!(out.terminal_length, 0, "unexpected Terminal output");
    assert_no_receive_effects(out);
}

#[track_caller]
pub fn assert_no_receive_effects(out: &Effects) {
    assert_eq!(out.reply_length, 0, "unexpected reply");
    assert_eq!(out.observation_count, 0, "unexpected receive observations");
    assert_eq!(out.recording_refused, 0, "unexpected recording refusal");
}

/// Use a live display and consume the returned buffers before its next operation.
#[track_caller]
pub unsafe fn stop(display: *mut c_void, formats: u32, owner: u32, cutoff: u32) -> Effects {
    end_part(display, formats, owner, cutoff, false, 0)
}

/// Use a live display and consume the returned buffers before its next operation.
#[track_caller]
pub unsafe fn end_part(
    display: *mut c_void, formats: u32, owner: u32, cutoff: u32, abort: bool, expected_status: i32,
) -> Effects {
    let mut out = MaybeUninit::uninit();
    let status = tc_part_end(display, formats, owner, cutoff, abort.into(), out.as_mut_ptr());
    assert_eq!(status, expected_status);
    // With a valid output pointer and abort flag, the ABI initializes even rejected results.
    let out = out.assume_init();
    if status != 0 || abort {
        assert_empty(&out);
    } else {
        assert_no_receive_effects(&out);
    }
    out
}
