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
        rest = &rest[units as usize..];
    }
    assert!(rest.is_empty());
}
