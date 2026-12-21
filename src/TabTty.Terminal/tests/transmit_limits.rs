use std::ptr;
use tabtty_terminal::{tc_input_progress, tc_input_text, tc_transmit_boundaries, tc_transmit_closure};

const LIMIT: u32 = 1_048_576;
const UNDEFINED_BIT: u32 = 1 << 31;
const FAILED_AND_BREAK_REFUSED: u32 = 32 | 64;

#[test]
fn the_alt_escape_is_outside_the_transmit_payload_limit() {
    let source = vec![65u16; LIMIT as usize];
    let wire = vec![65; source.len()];
    let mut payload = vec![0xcc; wire.len() + 1];
    let mut echo = vec![0xcc; wire.len()];
    for length in [LIMIT - 1, LIMIT] {
        let mut out = [0; 4];
        let mut reset = [0xcc; 16];
        let mut written = 99;
        unsafe {
            assert_eq!(tc_input_text(source.as_ptr(), length, wire.as_ptr(), length, 1,
                payload.as_mut_ptr(), echo.as_mut_ptr(), length), 0);
            assert_eq!(payload[0], 27);
            assert_eq!(&payload[1..=length as usize], &wire[..length as usize]);
            assert_eq!(&echo[..length as usize], &wire[..length as usize]);
            assert_eq!(tc_input_progress(0, source.as_ptr(), length, 1, payload.as_ptr(), length + 1,
                length, 0, length, out.as_mut_ptr(), reset.as_mut_ptr()), 0);
            assert_eq!(out, [length - 1, length, 1, 0]);
            assert_eq!(tc_transmit_boundaries(0, source.as_ptr(), length, 0, wire.as_ptr(), length,
                ptr::null_mut(), ptr::null_mut(), 0, &mut written), 0);
            assert_eq!(written, length);
            assert_eq!(tc_transmit_closure(0, source.as_ptr(), length, 0, wire.as_ptr(), length,
                reset.as_mut_ptr(), 16, &mut written), 0);
            assert_eq!(written, 0);
        }
    }
}

#[cfg(windows)]
#[test]
fn jis_closure_counts_only_the_missing_shift_bytes_against_the_payload_limit() {
    for (count, expected) in [(524_285, 0), (524_286, 2)] {
        let text = vec![0x3042; count];
        let mut wire = b"\x1b$B".to_vec();
        wire.extend_from_slice(&b"$\"".repeat(count));
        for submitted in 0..=3 {
            let mut reset = [0xcc; 4];
            let mut written = 99;
            let status = unsafe {
                tc_transmit_closure(50220, text.as_ptr(), count as u32, 0, wire.as_ptr(),
                    wire.len() as u32, reset.as_mut_ptr(), 4, &mut written)
            };
            assert_eq!(status, expected, "{count} characters, {submitted} reset bytes submitted");
            if expected == 0 {
                assert_eq!(written as usize, 3 - submitted);
                assert_eq!(&reset[..written as usize], &b"\x1b(B"[submitted..]);
                assert!(reset[written as usize..].iter().all(|&byte| byte == 0xcc));
            } else {
                assert_eq!((written, reset), (99, [0xcc; 4]));
            }
            if submitted < 3 { wire.push(b"\x1b(B"[submitted]); }
        }
    }
}

#[cfg(windows)]
#[test]
fn a_short_jis_closure_does_not_write_a_partial_escape() {
    let mut reset = [0xcc; 2];
    let mut written = 99;
    assert_eq!(unsafe {
        tc_transmit_closure(50220, [0x3042].as_ptr(), 1, 0, b"\x1b$B$\"".as_ptr(), 5,
            reset.as_mut_ptr(), 2, &mut written)
    }, 2);
    assert_eq!(reset, [0xcc; 2]);
    assert_eq!(written, 99);
}

#[test]
fn input_text_checks_transmit_lengths_before_the_echo_limit() {
    let big = LIMIT + 1;
    let text = vec![0x3042; big as usize];
    let bytes = "あ".repeat(big as usize);
    let mut payload = vec![0xcc; bytes.len() + 1];
    let mut echo = vec![0xcc; bytes.len()];
    for (length, size, alt, capacity, expected) in [
        (big, 3 * big, 2, 3 * big, 1),
        (1, 3, 0, 3 * LIMIT + 1, 1),
        (big, 3 * big, 0, 3 * LIMIT, 2),
        (big, 3 * big, 0, 3 * big, 2),
        (LIMIT, 3 * LIMIT, 0, 3 * big, 2),
        (big, 1, 0, 3 * big, 2),
    ] {
        let status = unsafe {
            tc_input_text(text.as_ptr(), length, bytes.as_ptr(), size, alt,
                payload.as_mut_ptr(), echo.as_mut_ptr(), capacity)
        };
        assert_eq!(status, expected, "length {length}, size {size}, echo {capacity}");
        assert!(payload.iter().chain(&echo).all(|&b| b == 0xcc));
    }
}

#[test]
fn transmit_lengths_take_precedence_over_short_boundary_arrays() {
    let big = LIMIT + 1;
    let text = vec![65u16; big as usize];
    let wire = vec![b'A'; big as usize];
    let mut byte_ends = vec![u32::MAX; big as usize];
    let mut source_ends = byte_ends.clone();
    for (length, size, capacity, expected) in [
        (big, big, 0, 2),
        (big, big, big, 2),
        (big, big, LIMIT, 2),
        (big, LIMIT, LIMIT, 2),
        (LIMIT, big, LIMIT - 1, 2),
        (LIMIT, LIMIT, LIMIT - 1, 1),
    ] {
        let mut written = u32::MAX;
        let status = unsafe {
            tc_transmit_boundaries(0, text.as_ptr(), length, 0, wire.as_ptr(), size,
                byte_ends.as_mut_ptr(), source_ends.as_mut_ptr(), capacity, &mut written)
        };
        assert_eq!(status, expected, "length {length}, size {size}, capacity {capacity}");
        assert_eq!(written, u32::MAX);
        assert!(byte_ends.iter().chain(&source_ends).all(|&end| end == u32::MAX));
    }
}

#[test]
fn transmit_calls_apply_their_own_flag_rules_within_the_limit() {
    let text = [0x3042u16];
    let wire = "あ".as_bytes();
    let (input, bytes) = (text.as_ptr(), wire.as_ptr());
    let (mut byte_end, mut source_end, mut written) = (99, 99, 99);
    let mut reset = [0xcc; 16];
    let mut progress = [99; 4];
    let mut payload = [0xcc; 5];
    let mut echo = [0xcc; 3];
    unsafe {
        assert_eq!(tc_transmit_boundaries(0, input, 1, UNDEFINED_BIT, bytes, 3,
            &mut byte_end, &mut source_end, 1, &mut written), 0);
        assert_eq!((byte_end, source_end, written), (3, 1, 1));
        assert_eq!(tc_transmit_closure(0, input, 1, UNDEFINED_BIT, bytes, 3,
            reset.as_mut_ptr(), 16, &mut written), 0);
        assert_eq!((written, reset), (0, [0xcc; 16]));
        for flags in [UNDEFINED_BIT, FAILED_AND_BREAK_REFUSED] {
            assert_eq!(tc_input_progress(0, input, 1, flags, bytes, 3, 0, 0, 3,
                progress.as_mut_ptr(), reset.as_mut_ptr()), 1);
            assert_eq!((progress, reset), ([99; 4], [0xcc; 16]));
        }
        assert_eq!(tc_input_text(input, 1, bytes, 3, 2, payload.as_mut_ptr(), echo.as_mut_ptr(), 3), 1);
        assert_eq!((payload, echo), ([0xcc; 5], [0xcc; 3]));
    }
}

#[test]
fn transmit_rejects_bad_arguments_before_lengths_and_lengths_before_content() {
    let big = LIMIT + 1;
    let text = vec![0xd800; big as usize];
    let wire = vec![0xff; big as usize];
    let mut ends = vec![99; big as usize];
    let mut offsets = ends.clone();
    let mut written = 99;
    let mut payload = vec![0xcc; big as usize];
    let mut echo = vec![0xcc; 3 * LIMIT as usize];
    let mut progress = [99; 4];
    let mut reset = [0xcc; 16];
    let input = text.as_ptr();
    let bytes = wire.as_ptr();
    unsafe {
        for (length, size) in [(big, 1), (1, big)] {
            for page in [0, u32::MAX] {
                assert_eq!(tc_transmit_boundaries(page, input, length, 0, bytes, size,
                    ptr::null_mut(), offsets.as_mut_ptr(), big, &mut written), 1);
                assert_eq!(tc_transmit_boundaries(page, input, length, 0, bytes, size,
                    ends.as_mut_ptr(), ptr::null_mut(), 1, &mut written), 1);
                assert_eq!(tc_transmit_closure(page, input, length, 0, bytes, size,
                    ptr::null_mut(), 16, &mut written), 1);
                assert_eq!(tc_input_progress(page, input, length, 0, bytes, size, size, 1, 0,
                    progress.as_mut_ptr(), reset.as_mut_ptr()), 1);
                for flags in [UNDEFINED_BIT, FAILED_AND_BREAK_REFUSED] {
                    assert_eq!(tc_input_progress(page, input, length, flags, bytes, size, 0, 0, 0,
                        progress.as_mut_ptr(), reset.as_mut_ptr()), 1);
                }
                for flags in [0, UNDEFINED_BIT] {
                    assert_eq!(tc_transmit_boundaries(page, input, length, flags, bytes, size,
                        ends.as_mut_ptr(), offsets.as_mut_ptr(), big, &mut written), 2);
                    assert_eq!(tc_transmit_closure(page, input, length, flags, bytes, size,
                        reset.as_mut_ptr(), 16, &mut written), 2);
                }
                assert_eq!(tc_input_progress(page, input, length, 0, bytes, size, 0, 1, 0,
                    progress.as_mut_ptr(), reset.as_mut_ptr()), 2);
            }
            assert_eq!(tc_input_text(input, length, bytes, size, 2,
                payload.as_mut_ptr(), echo.as_mut_ptr(), 1), 1);
            assert_eq!(tc_input_text(input, length, bytes, size, 0,
                ptr::null_mut(), echo.as_mut_ptr(), 1), 1);
            assert_eq!(tc_input_progress(0, input, length, 0, bytes, size, 0, 0, 0,
                ptr::null_mut(), reset.as_mut_ptr()), 1);
            assert_eq!(tc_input_text(input, length, bytes, size, 0,
                payload.as_mut_ptr(), echo.as_mut_ptr(), 1), 2);
        }
    }
    assert_eq!(unsafe {
        tc_input_progress(u32::MAX, [65].as_ptr(), 1, 0, b"A".as_ptr(), 1,
            0, 1, 0, progress.as_mut_ptr(), reset.as_mut_ptr())
    }, 1);
    assert_eq!(written, 99);
    assert!(ends.iter().chain(&offsets).all(|&n| n == 99));
    assert!(payload.iter().chain(&echo).all(|&b| b == 0xcc));
    assert_eq!(progress, [99; 4]);
    assert_eq!(reset, [0xcc; 16]);
}
