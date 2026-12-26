use super::{tc_part_end, Effects};
use std::{ffi::c_void, ptr, slice};

/// Seed every checked field so a call that skips initialization cannot pass.
#[track_caller]
pub fn call_with_sentinels(call: impl FnOnce(&mut Effects) -> i32) -> (i32, Effects) {
    const UNWRITTEN: u32 = u32::MAX;
    let mut out = Effects {
        text: ptr::null(),
        text_length: UNWRITTEN,
        reserved0: UNWRITTEN,
        terminal: ptr::null(),
        terminal_length: UNWRITTEN,
        replies: ptr::null(),
        reply_length: UNWRITTEN,
        observations: ptr::null(),
        observation_count: UNWRITTEN,
        recording_refused: UNWRITTEN,
        mouse_tracking: 0,
        mouse_generation: 0,
        layout_epoch: 0,
    };
    let status = call(&mut out);
    // Never let an unwritten length reach a borrowed slice.
    assert_ne!(out.text_length, UNWRITTEN, "missing Text length");
    assert_ne!(out.terminal_length, UNWRITTEN, "missing Terminal length");
    assert_ne!(out.reply_length, UNWRITTEN, "missing reply length");
    assert_ne!(out.observation_count, UNWRITTEN, "missing observation count");
    assert_ne!(out.recording_refused, UNWRITTEN, "missing recording status");
    assert_ne!(out.reserved0, UNWRITTEN, "missing mode and bell flags");
    (status, out)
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

#[track_caller]
unsafe fn assert_bytes(label: &str, data: *const u8, length: u32, expected: &[u8], context: &str) {
    assert_eq!(length as usize, expected.len(), "{label} length {context}");
    if !expected.is_empty() {
        assert!(!data.is_null(), "missing {label} buffer {context}");
        assert_eq!(slice::from_raw_parts(data, expected.len()), expected, "{label} bytes {context}");
    }
}

/// Compare the borrowed reply buffer before the display's next operation.
#[track_caller]
pub unsafe fn assert_replies(out: &Effects, expected: &[u8]) {
    assert_bytes("reply", out.replies, out.reply_length, expected, "");
}

/// Expected native recording bytes, independent of the terminal encoder.
pub(crate) fn utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Compare the borrowed ABI buffers before the display's next operation.
#[track_caller]
pub unsafe fn assert_recording(out: &Effects, text: &[u8], terminal: &str) {
    assert_recording_at(out, text, terminal, "");
}

#[track_caller]
pub unsafe fn assert_recording_at(out: &Effects, text: &[u8], terminal: &str, context: &str) {
    assert_eq!(out.recording_refused, 0, "recording refused {context}");
    for (label, data, length, expected) in [
        ("Text", out.text, out.text_length, std::str::from_utf8(text).unwrap()),
        ("Terminal", out.terminal, out.terminal_length, terminal),
    ] {
        assert_bytes(label, data, length, &utf16le(expected), context);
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
    // An empty expectation checks only the length and never reads the buffer.
    unsafe { assert_replies(out, b""); }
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
