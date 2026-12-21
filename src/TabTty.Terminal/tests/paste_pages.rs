use tabtty_terminal::{tc_analyze_paste_page, tc_paste_chunk};

#[test]
fn preview_and_undelayed_send_complete_the_same_graphemes_on_each_page() {
    let source = format!("{}\r\ne{}😀", "x".repeat(1023), "\u{301}".repeat(3000));
    let input: Vec<_> = source.encode_utf16().collect();
    let mut rest = input.as_slice();
    let (mut preview, mut send) = ([0; 4], [0; 4]);
    for (units, graphemes, breaks) in [(1023, 1023, 0), (1024, 1, 1), (1024, 0, 0), (957, 2, 0)] {
        unsafe {
            assert_eq!(
                tc_analyze_paste_page(rest.as_ptr(), rest.len() as u32, preview[3], &mut preview),
                0
            );
            assert_eq!(
                tc_paste_chunk(rest.as_ptr(), rest.len() as u32, send[3], 0, 0, &mut send),
                0
            );
        }
        assert_eq!(preview[..3], [units, graphemes, breaks]);
        assert_eq!(send[..3], [units, graphemes, 0]);
        assert_eq!(preview[3], send[3]);
        assert_eq!(preview[3] != 0, units == 1024);
        rest = &rest[units as usize..];
    }
    assert!(rest.is_empty());
}

#[test]
fn joined_emoji_crosses_a_page_without_consuming_its_last_scalar() {
    let text: Vec<_> = format!("{}👩\u{200d}💻\r\nX", "x".repeat(1021)).encode_utf16().collect();
    let mut preview = [0; 4];
    let mut send = [0; 4];
    let mut rest = &text[..];
    for (units, completed, breaks) in [(1024, 1021, 0), (5, 3, 1)] {
        unsafe {
            assert_eq!(tc_analyze_paste_page(rest.as_ptr(), rest.len() as u32, preview[3], &mut preview), 0);
            assert_eq!(tc_paste_chunk(rest.as_ptr(), rest.len() as u32, send[3], 0, 0, &mut send), 0);
        }
        assert_eq!(preview[..3], [units, completed, breaks]);
        assert_eq!(send, [units, completed, 0, preview[3]]);
        if units == 1024 {
            assert_ne!(preview[3], 0);
            let tail = &rest[1024..];
            for (character, line, expected) in [(1, 2, [2, 1, 1, 0]), (0, 2, [4, 2, 2, 0])] {
                let mut delayed = [0; 4];
                assert_eq!(unsafe {
                    tc_paste_chunk(tail.as_ptr(), tail.len() as u32, preview[3], character, line, &mut delayed)
                }, 0);
                assert_eq!(delayed, expected);
            }
        }
        rest = &rest[units as usize..];
    }
    assert_eq!(preview[3], 0);
    assert!(rest.is_empty());
}

#[test]
fn malformed_lookahead_at_the_page_limit_rejects_without_publishing_results() {
    let mut text = vec![b'x' as u16; 1024];
    text.push(0xd800);
    let mut out = [u32::MAX; 4];
    unsafe {
        assert_eq!(tc_analyze_paste_page(text.as_ptr(), 1025, 0, &mut out), 1);
        assert_eq!(out, [u32::MAX; 4]);
        assert_eq!(tc_paste_chunk(text.as_ptr(), 1025, 0, 0, 0, &mut out), 1);
        assert_eq!(out, [u32::MAX; 4]);
    }
}
