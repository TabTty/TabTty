#![cfg(windows)]

use tabtty_terminal::{tc_decode_legacy_component, tc_encode_legacy};

fn component(page: u32, bytes: &[u8]) -> Option<String> {
    let mut name = vec![0xcccc; bytes.len()];
    let mut written = 0;
    let status = unsafe {
        tc_decode_legacy_component(page, bytes.as_ptr(), bytes.len() as u32,
            name.as_mut_ptr(), name.len() as u32, &mut written)
    };
    match status {
        0 => Some(String::from_utf16(&name[..written as usize]).unwrap()),
        1 => {
            assert!(name.iter().all(|&unit| unit == 0xcccc));
            None
        }
        _ => panic!("unexpected component status {status} for {bytes:?}"),
    }
}

#[test]
fn euc_jp_components_accept_only_the_supported_complete_units() {
    assert_eq!(component(51932, b"A\x8e\xb6\xa4\xa2").as_deref(), Some("Aｶあ"));
    for suffix in [&b"\x8e"[..], b"\x8e\xe0", b"\xa4", b"\x8f\xa2\xaf", b"\x80", b"\xff"] {
        assert_eq!(component(51932, &[&b"A"[..], suffix].concat()), None);
    }
    for page in [0, 65001, 28602, u32::MAX] {
        assert_eq!(component(page, b"A"), None);
    }
}

#[test]
fn legacy_components_end_atomically_with_fresh_codec_state() {
    assert_eq!(component(50220, b"valid\x1b("), None);
    assert_eq!(component(50220, b"\x1b$B$\"").as_deref(), Some("あ"));
    assert_eq!(component(50220, b"AB").as_deref(), Some("AB"));
    assert_eq!(component(932, b"valid\x82!"), None);
    assert_eq!(component(932, b"valid\x82"), None);
    for page in [932, 50220] {
        assert_eq!(component(page, b"\x0e!\x0f").as_deref(), Some("\x0e!\x0f"));
        assert_eq!(component(page, b"\x1b[2Jq").as_deref(), Some("\x1b[2Jq"));
    }
}

#[test]
fn component_buffers_are_bounded_and_never_receive_a_partial_name() {
    let mut name = [0xcccc; 2];
    let mut written = 0;
    unsafe {
        assert_eq!(tc_decode_legacy_component(932, b"AB".as_ptr(), 2,
            name.as_mut_ptr(), 1, &mut written), 2);
        assert_eq!(name, [0xcccc; 2]);
        assert_eq!(tc_decode_legacy_component(932, std::ptr::null(), 1,
            name.as_mut_ptr(), 2, &mut written), 1);
        assert_eq!(tc_decode_legacy_component(932, b"A".as_ptr(), 1,
            std::ptr::null_mut(), 1, &mut written), 1);
    }
    let bytes = vec![b'x'; 32_769];
    assert_eq!(component(932, &bytes[..32_768]).unwrap().len(), 32_768);
    assert_eq!(component(932, &bytes), None);
    assert_eq!(component(50220, b"").as_deref(), Some(""));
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
