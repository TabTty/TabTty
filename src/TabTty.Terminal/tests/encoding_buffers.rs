use std::ptr;
use tabtty_terminal::{tc_encode_legacy, tc_encode_utf8};

const PAGES: &[u32] = &[
    0,
    #[cfg(windows)]
    932,
];

fn encode(page: u32, text: &[u16], destination: Option<&mut [u8]>) -> (i32, u32) {
    let mut required = 99;
    let (output, capacity) = destination
        .map(|out| (out.as_mut_ptr(), out.len() as u32))
        .unwrap_or((ptr::null_mut(), 0));
    let length = text.len() as u32;
    let input = if length == 0 {
        ptr::null()
    } else {
        text.as_ptr()
    };
    let status = unsafe {
        match page {
            0 => tc_encode_utf8(input, length, output, capacity, &mut required),
            _ => tc_encode_legacy(page, input, length, 0, output, capacity, &mut required),
        }
    };
    (status, required)
}

#[test]
fn short_buffers_report_the_measured_size_without_writing_a_prefix() {
    for &page in PAGES {
        let input: Vec<_> = "AB".encode_utf16().collect();
        let mut out = [0xcc; 3];
        assert_eq!(encode(page, &input, None), (0, 2));
        assert_eq!(
            encode(page, &input, Some(&mut out[..1])),
            (2, 2),
            "page {page}"
        );
        assert_eq!(out, [0xcc; 3]);
        assert_eq!(encode(page, &input, Some(&mut out[..2])), (0, 2));
        assert_eq!(out, [b'A', b'B', 0xcc]);
    }
}

#[test]
fn invalid_input_and_overflow_write_no_bytes() {
    const LIMIT: usize = 1024 * 1024;
    let mut out = [0xcc; 8];
    let mut required = 0u32;
    let input = vec![b'x' as u16; LIMIT + 1];
    for &page in PAGES {
        assert_eq!(encode(page, &[], Some(&mut out)), (0, 0));
        assert_eq!(encode(page, &input[..LIMIT], None), (0, LIMIT as u32));
        assert_eq!(encode(page, &[0xd800], Some(&mut out)).0, 1);
        assert_eq!(encode(page, &input, Some(&mut out)).0, 2);
        assert_eq!(
            encode(page, &vec![0x3042; LIMIT / 2 + 1], Some(&mut out)).0,
            2
        );
        assert_eq!(out, [0xcc; 8]);
    }
    unsafe {
        for (source, size) in [
            (ptr::null(), &mut required as *mut u32),
            (input.as_ptr(), ptr::null_mut()),
        ] {
            assert_eq!(tc_encode_utf8(source, 1, out.as_mut_ptr(), 8, size), 1);
            assert_eq!(
                tc_encode_legacy(932, source, 1, 0, out.as_mut_ptr(), 8, size),
                1
            );
        }
    }
    assert_eq!(out, [0xcc; 8]);
}

#[cfg(windows)]
#[test]
fn strict_legacy_measurement_includes_the_final_jis_shift() {
    let mut out = [0xcc; 8];
    assert_eq!(encode(50220, &[], Some(&mut out)), (0, 0));
    assert_eq!(encode(932, &[0x41, 0x2603], Some(&mut out)).0, 1);
    assert_eq!(encode(50220, &[0x3042], Some(&mut out[..7])), (2, 8));
    assert_eq!(out, [0xcc; 8]);
    assert_eq!(encode(50220, &[0x3042], Some(&mut out)), (0, 8));
    assert_eq!(&out, b"\x1b$B$\"\x1b(B");
}
