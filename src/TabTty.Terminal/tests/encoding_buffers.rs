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
fn all_profile_encodings_admit_their_declared_workspace_and_convert_the_same_input() {
    use tabtty_terminal::{tc_create, tc_create_required, tc_destroy, tc_feed, tc_quota_bytes, tc_transmit_boundaries};
    let single_byte = [
        437, 737, 775, 850, 852, 855, 857, 860, 861, 862, 863, 864, 865, 866, 869, 874,
        1250, 1251, 1252, 1253, 1254, 1255, 1256, 1257, 1258, 20866, 28591, 28592, 28593,
        28594, 28595, 28596, 28597, 28598, 28599, 28600, 28601, 28603, 28604, 28605,
    ];
    let pages = [0, 932, 936, 949, 950, 51932, 50220].into_iter().chain(single_byte);
    let mut utf8_cost = 0;
    let mut utf8_live = 0;
    for page in pages {
        let workspace = match page {
            50220 => 32 * 1024,
            51932 | 28600 | 28601 | 28604 => 16 * 1024,
            _ => 0,
        };
        let mut cost = 0;
        let mut handle = ptr::null_mut();
        unsafe {
            assert_eq!(tc_create_required(8, 2, 100, 1, page, &mut cost), 0);
            if page == 0 { utf8_cost = cost; }
            assert_eq!(cost, utf8_cost + workspace, "estimate for page {page}");
            assert_eq!(tc_create(8, 2, 100, 1, page, 0, cost - 1, &mut handle), 2);
            assert!(handle.is_null());
            assert_eq!(tc_create(8, 2, 100, 1, page, 0, cost, &mut handle), 0);
            let live = tc_quota_bytes(handle);
            if page == 0 { utf8_live = live; }
            assert_eq!(live, utf8_live + workspace, "live page {page}");
            let input = [u16::from(b'A')];
            let mut bytes = [0; 1];
            assert_eq!(encode(page, &input, Some(&mut bytes)), (0, 1));
            assert_eq!(&bytes, b"A");
            let mut written = 0;
            assert_eq!(tc_transmit_boundaries(page, input.as_ptr(), 1, 0, bytes.as_ptr(), 1,
                ptr::null_mut(), ptr::null_mut(), 0, &mut written), 0);
            assert_eq!(written, 1);
            let mut effect = std::mem::MaybeUninit::uninit();
            assert_eq!(tabtty_terminal::tc_set_limit(handle, u64::MAX), 0);
            assert_eq!(tc_feed(handle, 0, bytes.as_ptr(), 1, 4, effect.as_mut_ptr()), 0);
            let effect = effect.assume_init();
            assert_eq!(effect.observation_count, 1);
            assert_eq!((*effect.observations).scalar, u32::from(b'A'));
            tc_destroy(handle);
        }
    }
}

#[cfg(windows)]
#[test]
fn unsupported_pages_fail_admission_encoding_and_transmit_validation() {
    use tabtty_terminal::{tc_create_required, tc_transmit_boundaries, tc_transmit_closure};
    let text = [u16::from(b'A')];
    let wire = b"A";
    for page in [65001, 28602, u32::MAX] {
        let mut cost = 99;
        let mut output = [0xcc; 16];
        let mut written = 99;
        unsafe {
            assert_eq!(tc_create_required(8, 2, 100, 1, page, &mut cost), 1);
            assert_eq!(cost, 0);
            assert_eq!(encode(page, &text, Some(&mut output)).0, 1);
            assert_eq!(tc_transmit_boundaries(page, text.as_ptr(), 1, 0, wire.as_ptr(), 1,
                ptr::null_mut(), ptr::null_mut(), 0, &mut written), 1);
            assert_eq!(tc_transmit_closure(page, text.as_ptr(), 1, 0, wire.as_ptr(), 1,
                output.as_mut_ptr(), output.len() as u32, &mut written), 1);
        }
        assert_eq!(output, [0xcc; 16]);
    }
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
