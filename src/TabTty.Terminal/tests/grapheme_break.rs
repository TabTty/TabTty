use std::{env, fs};
use tabtty_terminal::tc_next_grapheme;

#[test]
#[ignore = "requires GRAPHEME_BREAK_TEST pointing to Unicode 17.0.0 GraphemeBreakTest.txt"]
fn unicode_17_grapheme_breaks() {
    let path = env::var_os("GRAPHEME_BREAK_TEST").expect("set GRAPHEME_BREAK_TEST");
    let corpus = fs::read_to_string(path).expect("read GraphemeBreakTest.txt");
    let mut cases = 0;
    for (index, line) in corpus.lines().enumerate() {
        let sample = line.split('#').next().unwrap().trim();
        if sample.is_empty() {
            continue;
        }
        let number = index + 1;
        let mut text = Vec::new();
        let mut boundaries = Vec::new();
        // The corpus marks breaks with ÷ and joins with ×. The ABI counts UTF-16 units.
        for token in sample.split_whitespace() {
            match token {
                "÷" => boundaries.push(text.len()),
                "×" => {}
                hex => {
                    let scalar = u32::from_str_radix(hex, 16).unwrap();
                    let ch = char::from_u32(scalar).unwrap();
                    text.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
                }
            }
        }
        assert!(!text.is_empty(), "empty sample at line {number}");
        assert_eq!(boundaries.first(), Some(&0), "line {number}");
        assert_eq!(boundaries.last(), Some(&text.len()), "line {number}");
        for pair in boundaries.windows(2) {
            let remaining = &text[pair[0]..];
            let mut consumed = 0;
            let status = unsafe {
                tc_next_grapheme(remaining.as_ptr(), remaining.len() as u32, &mut consumed)
            };
            assert_eq!(status, 0, "line {number}: {sample}");
            assert_eq!(
                consumed as usize,
                pair[1] - pair[0],
                "line {number}: {sample}"
            );
        }
        cases += 1;
    }
    assert_eq!(cases, 766, "incomplete Unicode 17.0.0 corpus");
}
