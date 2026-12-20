use super::{tc_part_end, Effects};
use std::{ffi::c_void, ptr, slice};

/// Seed every checked field so a call that skips initialization cannot pass.
#[track_caller]
pub fn call_with_sentinels(call: impl FnOnce(&mut Effects) -> i32) -> (i32, Effects) {
    let mut out = Effects {
        text: ptr::null(),
        text_length: 1,
        reserved0: 1 << 8,
        terminal: ptr::null(),
        terminal_length: 1,
        replies: ptr::null(),
        reply_length: 1,
        observations: ptr::null(),
        observation_count: 1,
        recording_refused: 1,
        mouse_tracking: 0,
        mouse_generation: 0,
        layout_epoch: 0,
    };
    (call(&mut out), out)
}

#[track_caller]
pub fn expect_success(call: impl FnOnce(&mut Effects) -> i32) -> Effects {
    let (status, out) = call_with_sentinels(call);
    assert_eq!(status, 0);
    out
}

#[track_caller]
pub fn expect_empty(expected_status: i32, call: impl FnOnce(&mut Effects) -> i32) -> Effects {
    let (status, out) = call_with_sentinels(call);
    assert_eq!(status, expected_status);
    assert_empty(&out);
    out
}

/// A resize or recording stop may publish recording bytes only on success.
#[track_caller]
pub fn expect_recording_only(expected_status: i32, call: impl FnOnce(&mut Effects) -> i32) -> Effects {
    if expected_status != 0 {
        return expect_empty(expected_status, call);
    }
    let out = expect_success(call);
    assert_no_receive_effects(&out);
    out
}

/// Compare the borrowed ABI buffers before the display's next operation.
#[track_caller]
pub unsafe fn assert_recording(out: &Effects, text: &[u8], terminal: &str) {
    assert_eq!(out.recording_refused, 0);
    assert_eq!(out.text_length as usize, text.len(), "Text length");
    if !text.is_empty() {
        assert!(!out.text.is_null(), "missing Text buffer");
        assert_eq!(slice::from_raw_parts(out.text, text.len()), text);
    }
    let bytes: Vec<_> = terminal.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(out.terminal_length as usize, bytes.len(), "Terminal length");
    if !bytes.is_empty() {
        assert!(!out.terminal.is_null(), "missing Terminal buffer");
        assert_eq!(slice::from_raw_parts(out.terminal, bytes.len()), bytes);
    }
}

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
    assert_eq!(out.reserved0 >> 8, 0, "unexpected bell");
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
    let end = |out: &mut Effects| tc_part_end(display, formats, owner, cutoff, abort.into(), out);
    if abort {
        expect_empty(expected_status, end)
    } else {
        expect_recording_only(expected_status, end)
    }
}
