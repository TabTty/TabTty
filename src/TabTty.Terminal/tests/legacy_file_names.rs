#![cfg(windows)]

use std::{mem::MaybeUninit, ptr};
use tabtty_terminal::{tc_encode_legacy, tc_legacy_destroy, tc_legacy_open, tc_legacy_step};

// Decode one isolated component through the same public scalar stream as
// TerminalEncoding.DecodeFileName, with no terminal parser or kana shifting.
fn component(page: u32, bytes: &[u8]) -> Option<String> {
    let mut receiver = ptr::null_mut();
    let mut name = String::new();
    let mut partial = false;
    unsafe {
        assert_eq!(tc_legacy_open(page, 0, &mut receiver), 0);
        for &byte in bytes {
            let mut out = MaybeUninit::uninit();
            assert_eq!(tc_legacy_step(receiver, byte.into(), 0, 0, out.as_mut_ptr()), 0);
            let decoded = out.assume_init();
            partial = decoded.partial != 0;
            for value in &decoded.scalars[..decoded.length as usize] {
                name.push(char::from_u32(value.scalar).unwrap());
            }
        }
        tc_legacy_destroy(receiver);
    }
    (!partial && !name.contains(char::REPLACEMENT_CHARACTER)).then_some(name)
}

#[test]
fn jis_ascii_return_does_not_add_vt_text_to_file_names() {
    for name in ["あ.txt", "あ", "日本語", "aあb", "あéあ.txt", "abc.txt", "ｶﾅ.txt", "é.txt", "ΐ.txt"] {
        let input: Vec<u16> = name.encode_utf16().collect();
        let mut bytes = [0; 64];
        let mut length = 0;
        assert_eq!(unsafe {
            tc_encode_legacy(50220, input.as_ptr(), input.len() as u32, 0,
                bytes.as_mut_ptr(), bytes.len() as u32, &mut length)
        }, 0);
        assert_eq!(component(50220, &bytes[..length as usize]).as_deref(), Some(name));
    }
    // ESC ( 0 is a terminal command, not a JIS codec designation.
    assert_eq!(component(50220, b"\x1b(0q").as_deref(), Some("\x1b(0q"));
    assert_eq!(component(932, b"\x1b(Bq").as_deref(), Some("\x1b(Bq"));
}

#[test]
fn jis_file_names_require_contiguous_designations_and_complete_characters() {
    for partial in [&b"\x1b"[..], b"\x1b(", b"\x1b$", b"\x1b$(", b"\x1b.", b"\x1b&", b"\x1b$B$", b"\xff"] {
        assert_eq!(component(50220, partial), None, "{partial:?}");
    }
    for name in ["\x1b(\tBq", "\x1b(\x7fBq", "\x1b(\x18Bq", "\x1b$\tB$\"", "\x1b.\tA", "\x1b\t(Bq"] {
        assert_eq!(component(50220, name.as_bytes()).as_deref(), Some(name));
    }
}
