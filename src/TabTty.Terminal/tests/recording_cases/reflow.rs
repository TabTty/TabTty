use super::*;
use crate::formats::ERASE_BACKGROUNDS;

struct ErasedPage {
    input: String,
    text: String,
}

impl ErasedPage {
    fn backgrounds() -> impl Iterator<Item = Self> {
        ERASE_BACKGROUNDS.into_iter().map(|(color, sgr)| Self {
            input: format!("{color}\x1b[2J\x1b[m"),
            text: format!("{sgr}!![[ED:2]]!!!![[SGR]]!!"),
        })
    }

    fn with_mark(mut self) -> Self {
        self.input.push_str("\x1b[8G\u{feff}");
        self.text.push_str("!![[CHA:8]]!!\u{feff}");
        self
    }

    fn run(&self, paths: &[&[Step<'_>]]) {
        let fill = verbatim("AAAAAAAAAAAAAAAAAAAAAAAAA", "");
        let erase = receive(self.input.as_bytes(), &self.text, "");
        for path in paths {
            let steps = [&[fill, erase][..], *path].concat();
            run_sequence(8, 3, 100, &steps);
        }
    }
}

fn run_paths(columns: i32, paths: &[&[Step<'_>]]) {
    for path in paths {
        run_sequence(columns, 3, 100, path);
    }
}

#[test]
fn replacing_a_mark_after_reflow_preserves_its_gap_when_the_prefix_is_deleted() {
    let fill = verbatim("AAAAAAAAAAAAA", "");
    let erase_and_mark = receive("\x1b[1;2H\x1b[J\x1b[2;3H\u{feff}".as_bytes(),
        "!![[CUP:1;2]]!!!![[ED]]!!!![[CUP:2;3]]!!\u{feff}", "");
    let widen = Resize(5, 3, "");
    let replace_and_delete = receive("\x1b[3;1HX\u{feff}\r\x1b[P".as_bytes(), "!![[CUP:3;1]]!!X\u{feff}\r!![[DCH]]!!", "");
    let restore = Resize(4, 3, "");
    let narrow = Resize(2, 3, "");
    let stop = Stop("", "AAAAA     \u{feff}");
    run_paths(4, &[
        &[fill, erase_and_mark, widen, replace_and_delete, stop],
        &[fill, erase_and_mark, widen, replace_and_delete, restore, narrow, widen, stop],
    ]);
}

#[test]
fn deleting_the_glyph_before_a_mark_keeps_the_restored_wraps() {
    for (color, sgr) in ERASE_BACKGROUNDS {
        let input = format!("{color}\x1b[2J\x1b[2G\u{feff}\x1b[3;1HX\r\x1b[P");
        let text = format!("{sgr}!![[ED:2]]!!!![[CHA:2]]!!\u{feff}!![[CUP:3;1]]!!X\r!![[DCH]]!!");
        let fill = verbatim("AAAAAAAAAAAAA", "");
        let edit = receive(input.as_bytes(), &text, "");
        let two = Resize(2, 3, "");
        let three = Resize(3, 3, "");
        let restore = Resize(4, 3, "");
        let stop = Stop("", "AAAA        \u{feff}");
        run_paths(4, &[
            &[fill, edit, stop],
            &[fill, edit, two, stop],
            &[fill, edit, three, stop],
            &[fill, edit, two, restore, stop],
        ]);
    }
}

#[test]
fn deleting_a_glyph_after_reflow_keeps_the_shifted_marks_original_gap() {
    for page in ErasedPage::backgrounds().map(ErasedPage::with_mark) {
        let wide = Resize(10, 3, "");
        let delete = receive(b"\x1b[3;1HX\r\x1b[P", "!![[CUP:3;1]]!!X\r!![[DCH]]!!", "");
        let narrow = Resize(4, 3, "");
        let restore = Resize(9, 3, "");
        let expected = Stop("", "AAAAAAAA      \u{feff}");
        page.run(&[
            &[wide, delete, expected],
            &[wide, delete, narrow, expected],
            &[wide, delete, restore, expected],
            &[wide, delete, narrow, restore, expected],
        ]);
    }
}

#[test]
fn erasing_the_glyph_after_a_tab_keeps_the_tabs_leading_gap() {
    for page in ErasedPage::backgrounds() {
        let wide = Resize(16, 3, "");
        let edit = receive(b"\x1b[2;4H\tX\x1b[2;9H\x1b[J", "!![[CUP:2;4]]!!\tX!![[CUP:2;9]]!!!![[ED]]!!", "");
        let eight = Resize(8, 3, "");
        let nine = Resize(9, 3, "");
        let four = Resize(4, 3, "");
        let expected = Stop("", "AAAAAAAA           \t");
        page.run(&[
            &[wide, edit, expected],
            &[wide, edit, eight, expected],
            &[wide, edit, nine, expected],
            &[wide, edit, four, nine, expected],
            &[wide, edit, eight, wide, expected],
        ]);
    }
}

#[test]
fn shifting_a_mark_to_column_zero_after_ed_keeps_the_same_gap_as_direct_placement() {
    for (color, sgr) in ERASE_BACKGROUNDS {
        let input = format!("AAAAA\x1b[1;2H{color}\x1b[J\x1b[m\x1b[2;2H");
        let text = format!("AAAAA!![[CUP:1;2]]!!{sgr}!![[ED]]!!!![[SGR]]!!!![[CUP:2;2]]!!");
        for (edit, marker) in [
            ("\u{feff}\x1b[D\x1b[P", "\u{feff}!![[CUB]]!!!![[DCH]]!!"),
            ("\x1b[D\u{feff}", "!![[CUB]]!!\u{feff}"),
        ] {
            let setup = receive(input.as_bytes(), &text, "");
            let edit = receive(edit.as_bytes(), marker, "");
            let three = Resize(3, 3, "");
            let two = Resize(2, 3, "");
            let restore = Resize(4, 3, "");
            let stop = Stop("", "A   \u{feff}");
            run_paths(4, &[
                &[setup, edit, stop],
                &[setup, edit, three, stop],
                &[setup, edit, two, restore, stop],
            ]);
        }
    }
}

#[test]
fn a_new_item_in_an_erased_wrap_keeps_its_gap_after_the_old_mark_is_removed() {
    for page in ErasedPage::backgrounds() {
        for (width, column, gap, old_mark) in [
            (16, 4, 11, false), (16, 4, 11, true),
            (16, 1, 8, false), (16, 1, 8, true), (22, 4, 17, true),
        ] {
            for item in ["X", "\t", "\u{feff}"] {
                let input = format!("\x1b[2;{column}H{item}\x1b[2;9H\x1b[J");
                let markers = format!("!![[CUP:2;{column}]]!!{item}!![[CUP:2;9]]!!!![[ED]]!!");
                let old = receive("\x1b[8G\u{feff}".as_bytes(), "!![[CHA:8]]!!\u{feff}", "");
                let wide = Resize(width, 3, "");
                let write = receive(input.as_bytes(), &markers, "");
                let terminal = format!("AAAAAAAA{}{item}", " ".repeat(gap));
                let expected = Stop("", &terminal);
                let narrow = Resize(4, 3, "");
                let restore = Resize(9, 3, "");
                if old_mark {
                    page.run(&[&[old, wide, write, expected], &[old, wide, write, narrow, restore, expected]]);
                } else {
                    page.run(&[&[wide, write, expected], &[wide, write, narrow, restore, expected]]);
                }
            }
        }
    }
}

#[test]
fn a_tab_addressed_after_reflow_keeps_the_gap_through_narrow_fragments() {
    for page in ErasedPage::backgrounds() {
        let nine = Resize(9, 3, "");
        let tab = receive(b"\x1b[2;5H\t", "!![[CUP:2;5]]!!\t", "");
        let four = Resize(4, 3, "");
        let eight = Resize(8, 3, "");
        let tab_gap = Stop("", "AAAAAAAA    \t");
        let wide = Resize(16, 3, "");
        let tab_then_erase = receive(b"\x1b[1;11H\t\x1b[J", "!![[CUP:1;11]]!!\t!![[ED]]!!", "");
        let short_gap = Stop("", "AAAAAAAA  \t");
        let mark = receive("\x1b[2;4H\u{feff}".as_bytes(), "!![[CUP:2;4]]!!\u{feff}", "");
        let mark_gap = Stop("", "AAAAAAAA           \u{feff}");
        let two = Resize(2, 3, "");
        page.run(&[
            &[nine, tab, tab_gap],
            &[nine, tab, four, tab_gap],
            &[nine, tab, four, nine, tab_gap],
            &[nine, tab, four, eight, tab_gap],
            &[wide, tab_then_erase, short_gap],
            &[wide, tab_then_erase, nine, short_gap],
            &[wide, mark, mark_gap],
            &[wide, mark, eight, mark_gap],
            &[nine, tab, two, four, tab_gap],
            &[wide, tab_then_erase, two, nine, short_gap],
            &[wide, mark, two, four, mark_gap],
        ]);
    }
}

#[test]
fn erasing_the_last_column_before_a_mark_on_an_ed_row_keeps_its_gap() {
    let fill = verbatim("AAAAAAAAAAAAAAAAAAAAAAAAA", "");
    let erase_and_mark = receive("\x1b[2;1H\x1b[J\u{feff}\x1b[1;8H\x1b[K".as_bytes(),
        "!![[CUP:2;1]]!!!![[ED]]!!\u{feff}!![[CUP:1;8]]!!!![[EL]]!!", "");
    let widen = Resize(16, 3, "");
    let stop = Stop("", "AAAAAAAAAAAAAAA \u{feff}");
    run_paths(8, &[
        &[fill, erase_and_mark, stop],
        &[fill, erase_and_mark, widen, stop],
    ]);
}

#[test]
fn a_positioned_mark_after_ed_keeps_only_its_own_gap_across_reflow() {
    for page in ErasedPage::backgrounds().map(ErasedPage::with_mark) {
        let seven = Resize(7, 3, "");
        let nine = Resize(9, 3, "");
        let wide = Resize(16, 3, "");
        let original = Stop("", "AAAAAAAA       \u{feff}");
        let scroll = receive(b"\x1b[T", "!![[SD]]!!", "AAAAAAAA       \u{feff}");
        let empty = Stop("", "");
        let write = receive(b"\x1b[1;11HX\x1b[J", "!![[CUP:1;11]]!!X!![[ED]]!!", "");
        let written = Stop("", "AAAAAAAA  X");
        let tab = receive(b"\x1b[1;11H\t\x1b[J", "!![[CUP:1;11]]!!\t!![[ED]]!!", "");
        let tab_gap = Stop("", "AAAAAAAA  \t");
        let mark = receive("\x1b[1;11H\u{feff}".as_bytes(), "!![[CUP:1;11]]!!\u{feff}", "");
        let both_marks = Stop("", "AAAAAAAA  \u{feff}       \u{feff}");
        let erase_glyph = receive(b"\x1b[1;11HX\x1b[D\x1b[X", "!![[CUP:1;11]]!!X!![[CUB]]!!!![[ECH]]!!", "");
        page.run(&[
            &[original],
            &[seven, original],
            &[nine, original],
            &[wide, original],
            &[seven, nine, wide, original],
            &[seven, scroll, empty],
            &[wide, write, written],
            &[wide, write, seven, written],
            &[wide, tab, tab_gap],
            &[wide, mark, both_marks],
            &[wide, erase_glyph, original],
            &[wide, erase_glyph, seven, original],
        ]);
    }
}

#[test]
fn an_intact_tab_after_ed_keeps_its_leading_gap_across_reflow() {
    let fill = verbatim("AAAAAAAAAAAAAAAAAAAAAAAAA", "");
    let tab = receive(b"\x1b[2J\x1b[1;2H\t\x1b[3;4H", "!![[ED:2]]!!!![[CUP:1;2]]!!\t!![[CUP:3;4]]!!", "");
    let widen = Resize(9, 3, "");
    let restore = Resize(8, 3, "");
    let stop = Stop("", "AAAAAAAA \t");
    run_paths(8, &[
        &[fill, tab, stop],
        &[fill, tab, widen, stop],
        &[fill, tab, widen, restore, stop],
    ]);
}

#[test]
fn a_leading_mark_preserves_the_wrap_after_erasing_to_the_cursor() {
    let edit = receive("AAAAA\x1b[3;1H\x1b[1J\x1b[HX\x1b[2;1H\u{feff}".as_bytes(),
        "AAAAA!![[CUP:3;1]]!!!![[ED:1]]!!!![[CUP]]!!X!![[CUP:2;1]]!!\u{feff}", "");
    let narrow = Resize(3, 3, "");
    let restore = Resize(4, 3, "");
    let stop = Stop("", "X   \u{feff}");
    run_paths(4, &[
        &[edit, stop],
        &[edit, narrow, stop],
        &[edit, narrow, restore, stop],
    ]);
}

#[test]
fn a_mark_at_the_next_row_keeps_the_gap_in_a_partly_erased_wrap() {
    let fill = verbatim("AAAAAAAAAAAAAAAAAAAAAAAAA", "");
    let third_row = receive("\x1b[1;2H\x1b[J\x1b[3;1H\u{feff}".as_bytes(),
        "!![[CUP:1;2]]!!!![[ED]]!!!![[CUP:3;1]]!!\u{feff}", "");
    let narrow = Resize(3, 3, "");
    let widen = Resize(16, 3, "");
    let stop = Stop("", "AAAAAAAAA       \u{feff}");
    let second_row = receive("\x1b[1;2H\x1b[J\x1b[2;1H\u{feff}".as_bytes(),
        "!![[CUP:1;2]]!!!![[ED]]!!!![[CUP:2;1]]!!\u{feff}", "");
    let restore = Resize(8, 3, "");
    let four = Resize(4, 3, "");
    run_paths(8, &[
        &[fill, third_row, stop],
        &[fill, third_row, narrow, stop],
        &[fill, third_row, widen, stop],
        &[fill, third_row, narrow, widen, stop],
        &[fill, second_row, narrow, restore, four, widen, stop],
    ]);
}

#[test]
fn a_finalized_gap_does_not_emit_another_lf_after_reflow() {
    run(&[
        receive(b"A\x1b[15CZ", "A!![[CUF:15]]!!Z", ""), // 0
        Resize(3, 24, ""), // 1
        receive(b"\x1b[4;1H\n", "!![[CUP:4;1]]!!\n", "A               Z\n"), // 2
        receive(b"\x1b[1;2H", "!![[CUP:1;2]]!!", ""), // 3
        both_record("\n"), // 4
        CheckCutoff, // 5
        Stop("", ""), // 6
        Resize(4, 24, ""), // 7
    ], &[
        (18, 24, 100, &[0, 1, 2, 3, 4, 5, 6]),
        (18, 24, 100, &[0, 1, 2, 3, 7, 4, 5, 6]),
    ]);
}

#[test]
fn a_followup_edit_uses_the_spacing_preserved_at_the_restored_width() {
    run(&[
        both_record("AAAAAAAAAAAABBBBBBBBBBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;12HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;12]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q           Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(6, 28, ""), // 5
        receive(b"\x1b[2;5H ", "!![[CUP:2;5]]!! ", ""), // 6
        Resize(12, 24, ""), // 7
        Resize(3, 28, ""), // 8
        receive(b"\x1b[1;11H\x1b[K", "!![[CUP:1;11]]!!!![[EL]]!!", ""), // 9
        CheckCutoff, // 10
        Stop("", "Z"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 14
        Resize(4, 28, ""), // 15
        receive(b"\x1b[3;1HT\x1b[2;4H ", "!![[CUP:3;1]]!!T!![[CUP:2;4]]!! ", ""), // 16
        Resize(5, 28, ""), // 17
        receive(b"\x1b[2;4H\x1b[@", "!![[CUP:2;4]]!!!![[ICH]]!!", ""), // 18
        Stop("", "T\r\nZ"), // 19
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 20
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 21
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 22
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 23
        Resize(40, 28, ""), // 24
        receive("\x1b[3;1HT\x1b[2;1H界".as_bytes(), "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!界", ""), // 25
        Resize(80, 24, ""), // 26
        receive(b"\x1b[H\x1b[X", "!![[CUP]]!!!![[ECH]]!!", ""), // 27
        Resize(81, 28, ""), // 28
        Stop("", &format!("界{}T\r\nZ", " ".repeat(38))), // 29
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &format!("界{}T\r\nZ\r\n", " ".repeat(38))), // 30
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &format!("界{}T\r\nZ\r\n", " ".repeat(38))), // 31
        Pause("", &format!("界{}T\r\nZ", " ".repeat(38))), // 32
        Resume, // 33
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 34
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 35
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 36
    ], &[
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 9, 10, 10, 11]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 9, 12, 10, 10, 13]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 9, 14, 10, 10, 13]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 15, 16, 17, 15, 18, 7, 10, 10, 19]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 15, 16, 17, 15, 18, 7, 20, 10, 10, 13]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 15, 16, 17, 15, 18, 7, 21, 10, 10, 13]),
        (80, 24, 1400, &[22, 23, 2, 36, 4, 24, 25, 26, 10, 27, 28, 26, 10, 10, 29]),
        (80, 24, 1400, &[22, 23, 2, 36, 4, 24, 25, 26, 10, 27, 28, 26, 30, 10, 10, 13]),
        (80, 24, 1400, &[22, 23, 2, 36, 4, 24, 25, 26, 10, 27, 28, 26, 31, 10, 10, 13]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[22, 23, 2, 36, 4, 24, 25, 26, 10, 32, 33, 27, 28, 26, 10, 10, 13]),
        (80, 24, 1400, &[22, 23, 2, 36, 4, 24, 25, 26, 10, 32, 33, 27, 28, 26, 34, 10, 10, 13]),
        (80, 24, 1400, &[22, 23, 2, 36, 4, 24, 25, 26, 10, 32, 33, 27, 28, 26, 35, 10, 10, 13]),
    ]);
}

#[test]
fn a_format_inserted_after_an_early_wrap_stays_with_the_first_row() {
    run(&[
        verbatim("AB界Z", ""), // 0
        receive("\x1b[1;3H\u{feff}\x1b[2;3H\r\n".as_bytes(), "!![[CUP:1;3]]!!\u{feff}!![[CUP:2;3]]!!\r\n", "AB\u{feff}界Z\r\n"), // 1
        Resize(4, 6, ""), // 2
        Resize(3, 6, ""), // 3
        receive(b"\x1b[2;1H\x1b[M", "!![[CUP:2;1]]!!!![[DL]]!!", ""), // 4
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 5
        Stop("", ""), // 6
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", ""), // 7
    ], &[
        (3, 6, 100, &[0, 1, 2, 3, 4, 5, 6]),
        (3, 6, 100, &[0, 1, 2, 3, 4, 7, 6]),
    ]);
}

#[test]
fn a_leading_received_space_keeps_its_own_anchor_across_reflow() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive("\x1b[2;1H TT\x1b[1;2H\u{feff}".as_bytes(), "!![[CUP:2;1]]!! TT!![[CUP:1;2]]!!\u{feff}", ""), // 6
        Resize(79, 28, ""), // 7
        receive(b"\x1b[H\x1b[2K", "!![[CUP]]!!!![[EL:2]]!!", ""), // 8
        Resize(80, 24, ""), // 9
        CheckCutoff, // 10
        Stop("", " TT\r\nZ"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", " TT\r\nZ\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", " TT\r\nZ\r\n"), // 14
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", " TT\r\nZ\r\n"), // 15
        Resize(81, 28, ""), // 16
        receive("\x1b[2;40HJ\x1b[2;1H T\x1b[1;2H\u{feff}".as_bytes(), "!![[CUP:2;40]]!!J!![[CUP:2;1]]!! T!![[CUP:1;2]]!!\u{feff}", ""), // 17
        Stop("", &[" T", " ".repeat(37).as_str(), "J\r\nZ"].concat()), // 18
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &[" T", " ".repeat(37).as_str(), "J\r\nZ\r\n"].concat()), // 19
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &[" T", " ".repeat(37).as_str(), "J\r\nZ\r\n"].concat()), // 20
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", &[" T", " ".repeat(37).as_str(), "J\r\nZ\r\n"].concat()), // 21
        Pause("", &format!("\u{feff}{}TT\r\nZ", " ".repeat(40))), // 22
        Resume, // 23
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 24
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 25
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 26
        Pause("", &format!("\u{feff}{}T{}J\r\nZ", " ".repeat(40), " ".repeat(37))), // 27
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 16, 5, 8, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 16, 5, 8, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 16, 5, 8, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 16, 5, 8, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 8, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 8, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 8, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 8, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 16, 5, 8, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 16, 5, 8, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 16, 5, 8, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 16, 5, 8, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 5, 8, 9, 10, 10, 18]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 5, 8, 9, 19, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 5, 8, 9, 20, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 5, 8, 9, 21, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 16, 5, 8, 9, 10, 10, 18]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 16, 5, 8, 9, 19, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 16, 5, 8, 9, 20, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 16, 5, 8, 9, 21, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 7, 5, 8, 9, 10, 10, 18]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 7, 5, 8, 9, 19, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 7, 5, 8, 9, 20, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 7, 5, 8, 9, 21, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 16, 5, 8, 9, 10, 10, 18]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 16, 5, 8, 9, 19, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 16, 5, 8, 9, 20, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 16, 5, 8, 9, 21, 10, 10, 13]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 22, 23, 7, 5, 8, 9, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 22, 23, 7, 5, 8, 9, 24, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 22, 23, 7, 5, 8, 9, 25, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 22, 23, 7, 5, 8, 9, 26, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 22, 23, 16, 5, 8, 9, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 22, 23, 16, 5, 8, 9, 24, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 22, 23, 16, 5, 8, 9, 25, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 22, 23, 16, 5, 8, 9, 26, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 27, 23, 7, 5, 8, 9, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 27, 23, 7, 5, 8, 9, 24, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 27, 23, 7, 5, 8, 9, 25, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 27, 23, 7, 5, 8, 9, 26, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 27, 23, 16, 5, 8, 9, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 27, 23, 16, 5, 8, 9, 24, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 27, 23, 16, 5, 8, 9, 25, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 10, 27, 23, 16, 5, 8, 9, 26, 10, 10, 13]),
    ]);
}

#[test]
fn a_new_wrap_rejoins_rows_after_a_recording_boundary_was_detached() {
    run(&[
        both_record("ABC\r\nDEFGHI\r\n"), // 0
        receive(b"\x1b[1;3HCD\x1b[2;4r\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!CD!![[CSI:\"2;4r\"]]!!!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "C\r\n"), // 2
        receive(b"\x1b[HXYZ123\r\n", "!![[CUP]]!!XYZ123\r\n", "XYZ123\r\n"), // 3
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", ""), // 4
        Stop("", ""), // 5
        receive(b"\x1b[1;3HCX\r\n", "!![[CUP:1;3]]!!CX\r\n", "CX\r\n"), // 6
    ], &[
        (3, 7, 100, &[0, 1, 2, 3, 4, 5]),
        (3, 7, 100, &[0, 1, 2, 6, 4, 5]),
    ]);
}

#[test]
fn a_reflowed_format_only_neighbor_keeps_its_own_newline() {
    run(&[
        both_record("ABC\r\nDEFGHI\r\n"), // 0
        receive(b"\x1b[1;3HCD", "!![[CUP:1;3]]!!CD", ""), // 1
        Resize(4, 10, ""), // 2
        receive(b"\x1b[2;1H\x1b[M", "!![[CUP:2;1]]!!!![[DL]]!!", ""), // 3
        CheckCutoff, // 4
        receive("\x1b[2;1H\x1b[K\u{feff}\r\n".as_bytes(), "!![[CUP:2;1]]!!!![[EL]]!!\u{feff}\r\n", "CD\u{feff}\r\n"), // 5
        Resize(2, 10, ""), // 6
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 7
        Stop("", ""), // 8
        Pause("", "CD"), // 9
        Resume, // 10
        receive("\x1b[2;1H\x1b[K\u{feff}\r\n".as_bytes(), "!![[CUP:2;1]]!!!![[EL]]!!\u{feff}\r\n", "\u{feff}\r\n"), // 11
    ], &[
        (3, 10, 100, &[0, 1, 2, 3, 4, 5, 6, 2, 7, 7, 8]),
        // These paths pause and resume after cutoff preflight.
        (3, 10, 100, &[0, 1, 2, 3, 4, 9, 10, 11, 6, 2, 7, 7, 8]),
    ]);
}

#[test]
fn a_reflowed_gap_tracks_the_live_suffix_and_its_receipt() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive(b"\x1b[2;28HK\x1b[3;1HY", "!![[CUP:2;28]]!!K!![[CUP:3;1]]!!Y", ""), // 6
        CheckCutoff, // 7
        Resize(66, 28, ""), // 8
        receive(b"\x1b[2;26H~", "!![[CUP:2;26]]!!~", ""), // 9
        receive(b"\x1b[2;26H\x1b[X", "!![[CUP:2;26]]!!!![[ECH]]!!", ""), // 10
        Resize(80, 28, ""), // 11
        Stop("", "K            Y\r\nZ"), // 12
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 13
        Stop("", ""), // 14
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 15
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 16
        Stop("", "K            Y          ~\r\nZ"), // 17
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            Y          ~\r\nZ\r\n"), // 18
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            Y          ~\r\nZ\r\n"), // 19
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            Y          ~\r\nZ\r\n"), // 20
        receive("\x1b[2;28HK\x1b[3;1H\u{feff}Y".as_bytes(), "!![[CUP:2;28]]!!K!![[CUP:3;1]]!!\u{feff}Y", ""), // 21
        Stop("", "K            \u{feff}Y\r\nZ"), // 22
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            \u{feff}Y\r\nZ\r\n"), // 23
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            \u{feff}Y\r\nZ\r\n"), // 24
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            \u{feff}Y\r\nZ\r\n"), // 25
        Stop("", "K            \u{feff}Y          ~\r\nZ"), // 26
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            \u{feff}Y          ~\r\nZ\r\n"), // 27
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            \u{feff}Y          ~\r\nZ\r\n"), // 28
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            \u{feff}Y          ~\r\nZ\r\n"), // 29
        receive("\x1b[2;28HK\x1b[3;1HY\u{feff}".as_bytes(), "!![[CUP:2;28]]!!K!![[CUP:3;1]]!!Y\u{feff}", ""), // 30
        Stop("", "K            Y\u{feff}\r\nZ"), // 31
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            Y\u{feff}\r\nZ\r\n"), // 32
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            Y\u{feff}\r\nZ\r\n"), // 33
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            Y\u{feff}\r\nZ\r\n"), // 34
        Stop("", "K            Y\u{feff}          ~\r\nZ"), // 35
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            Y\u{feff}          ~\r\nZ\r\n"), // 36
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            Y\u{feff}          ~\r\nZ\r\n"), // 37
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            Y\u{feff}          ~\r\nZ\r\n"), // 38
        receive(b"\x1b[2;28HK\x1b[3;1H\t", "!![[CUP:2;28]]!!K!![[CUP:3;1]]!!\t", ""), // 39
        Stop("", &format!("K{}\r\nZ", " ".repeat(19))), // 40
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &format!("K{}\r\nZ\r\n", " ".repeat(19))), // 41
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", &format!("K{}\r\nZ\r\n", " ".repeat(19))), // 42
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", &format!("K{}\r\nZ\r\n", " ".repeat(19))), // 43
        Stop("", &format!("K{}~\r\nZ", " ".repeat(22))), // 44
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &format!("K{}~\r\nZ\r\n", " ".repeat(22))), // 45
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", &format!("K{}~\r\nZ\r\n", " ".repeat(22))), // 46
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", &format!("K{}~\r\nZ\r\n", " ".repeat(22))), // 47
        receive(b"\x1b[2;28HK\x1b[3;1HX", "!![[CUP:2;28]]!!K!![[CUP:3;1]]!!X", ""), // 48
        Stop("", "K            X\r\nZ"), // 49
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            X\r\nZ\r\n"), // 50
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            X\r\nZ\r\n"), // 51
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            X\r\nZ\r\n"), // 52
        Stop("", "K            X          ~\r\nZ"), // 53
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            X          ~\r\nZ\r\n"), // 54
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            X          ~\r\nZ\r\n"), // 55
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            X          ~\r\nZ\r\n"), // 56
        Resize(67, 28, ""), // 57
        receive(b"\x1b[2;25H~", "!![[CUP:2;25]]!!~", ""), // 58
        receive(b"\x1b[2;25H\x1b[X", "!![[CUP:2;25]]!!!![[ECH]]!!", ""), // 59
        Resize(68, 28, ""), // 60
        receive(b"\x1b[2;24H~", "!![[CUP:2;24]]!!~", ""), // 61
        receive(b"\x1b[2;24H\x1b[X", "!![[CUP:2;24]]!!!![[ECH]]!!", ""), // 62
        Resize(69, 28, ""), // 63
        receive(b"\x1b[2;23H~", "!![[CUP:2;23]]!!~", ""), // 64
        receive(b"\x1b[2;23H\x1b[X", "!![[CUP:2;23]]!!!![[ECH]]!!", ""), // 65
        receive(b"\x1b[2;12H~", "!![[CUP:2;12]]!!~", ""), // 66
        receive(b"\x1b[2;12H\x1b[X", "!![[CUP:2;12]]!!!![[ECH]]!!", ""), // 67
        Pause("", "K            Y\r\nZ"), // 68
        Resume, // 69
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 70
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 71
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 72
        Stop("", "~"), // 73
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "~\r\n"), // 74
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "~\r\n"), // 75
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "~\r\n"), // 76
        Pause("", "~"), // 77
        Pause("", "K            \u{feff}Y\r\nZ"), // 78
        Pause("", "K            Y\u{feff}\r\nZ"), // 79
        Pause("", &format!("K{}\r\nZ", " ".repeat(19))), // 80
        Pause("", "K            X\r\nZ"), // 81
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 10, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 10, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 10, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 10, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 7, 10, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 7, 10, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 7, 10, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 7, 10, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 7, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 7, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 7, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 8, 9, 7, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 10, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 10, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 10, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 10, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 7, 10, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 7, 10, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 7, 10, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 7, 10, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 7, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 7, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 7, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 8, 9, 7, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 10, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 10, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 10, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 10, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 7, 10, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 7, 10, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 7, 10, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 7, 10, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 7, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 7, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 7, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 8, 9, 7, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 10, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 10, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 10, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 10, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 7, 10, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 7, 10, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 7, 10, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 7, 10, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 7, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 7, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 7, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 8, 9, 7, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 59, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 59, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 59, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 59, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 7, 59, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 7, 59, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 7, 59, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 7, 59, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 57, 58, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 59, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 59, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 59, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 59, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 7, 59, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 7, 59, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 7, 59, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 7, 59, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 7, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 7, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 7, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 57, 58, 7, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 59, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 59, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 59, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 59, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 7, 59, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 7, 59, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 7, 59, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 7, 59, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 7, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 7, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 7, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 57, 58, 7, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 59, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 59, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 59, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 59, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 7, 59, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 7, 59, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 7, 59, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 7, 59, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 7, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 7, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 7, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 57, 58, 7, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 59, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 59, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 59, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 59, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 7, 59, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 7, 59, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 7, 59, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 7, 59, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 7, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 7, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 7, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 57, 58, 7, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 62, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 62, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 62, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 62, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 7, 62, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 7, 62, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 7, 62, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 7, 62, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 60, 61, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 62, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 62, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 62, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 62, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 7, 62, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 7, 62, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 7, 62, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 7, 62, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 7, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 7, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 7, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 60, 61, 7, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 62, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 62, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 62, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 62, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 7, 62, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 7, 62, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 7, 62, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 7, 62, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 7, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 7, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 7, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 60, 61, 7, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 62, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 62, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 62, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 62, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 7, 62, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 7, 62, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 7, 62, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 7, 62, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 7, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 7, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 7, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 60, 61, 7, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 62, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 62, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 62, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 62, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 7, 62, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 7, 62, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 7, 62, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 7, 62, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 7, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 7, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 7, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 60, 61, 7, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 65, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 65, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 65, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 65, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 7, 65, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 7, 65, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 7, 65, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 7, 65, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 63, 64, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 65, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 65, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 65, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 65, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 7, 65, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 7, 65, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 7, 65, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 7, 65, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 7, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 7, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 7, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 63, 64, 7, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 65, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 65, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 65, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 65, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 7, 65, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 7, 65, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 7, 65, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 7, 65, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 7, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 7, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 7, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 63, 64, 7, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 65, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 65, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 65, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 65, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 7, 65, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 7, 65, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 7, 65, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 7, 65, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 7, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 7, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 7, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 63, 64, 7, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 65, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 65, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 65, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 65, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 7, 65, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 7, 65, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 7, 65, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 7, 65, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 7, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 7, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 7, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 63, 64, 7, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 67, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 67, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 67, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 67, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 7, 67, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 7, 67, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 7, 67, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 7, 67, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 66, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 67, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 67, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 67, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 67, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 7, 67, 11, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 7, 67, 11, 23, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 7, 67, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 7, 67, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 7, 11, 7, 7, 26]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 7, 11, 27, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 7, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 11, 66, 7, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 67, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 67, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 67, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 67, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 7, 67, 11, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 7, 67, 11, 32, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 7, 67, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 7, 67, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 7, 11, 7, 7, 35]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 7, 11, 36, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 7, 11, 37, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 11, 66, 7, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 67, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 67, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 67, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 67, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 7, 67, 11, 7, 7, 40]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 7, 67, 11, 41, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 7, 67, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 7, 67, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 7, 11, 7, 7, 44]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 7, 11, 45, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 7, 11, 46, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 11, 66, 7, 11, 47, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 67, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 67, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 67, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 67, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 11, 56, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 7, 67, 11, 7, 7, 49]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 7, 67, 11, 50, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 7, 67, 11, 51, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 7, 67, 11, 52, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 7, 11, 7, 7, 53]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 7, 11, 54, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 7, 11, 55, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 11, 66, 7, 11, 56, 7, 7, 14]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 7, 77, 69, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 7, 77, 69, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 7, 77, 69, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 7, 77, 69, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 8, 9, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 7, 77, 69, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 7, 77, 69, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 7, 77, 69, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 7, 77, 69, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 8, 9, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 7, 77, 69, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 7, 77, 69, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 7, 77, 69, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 7, 77, 69, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 8, 9, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 7, 77, 69, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 7, 77, 69, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 7, 77, 69, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 7, 77, 69, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 8, 9, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 7, 77, 69, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 7, 77, 69, 10, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 7, 77, 69, 10, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 7, 77, 69, 10, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 8, 9, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 7, 77, 69, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 7, 77, 69, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 7, 77, 69, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 7, 77, 69, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 57, 58, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 7, 77, 69, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 7, 77, 69, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 7, 77, 69, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 7, 77, 69, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 57, 58, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 7, 77, 69, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 7, 77, 69, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 7, 77, 69, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 7, 77, 69, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 57, 58, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 7, 77, 69, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 7, 77, 69, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 7, 77, 69, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 7, 77, 69, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 57, 58, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 7, 77, 69, 59, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 7, 77, 69, 59, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 7, 77, 69, 59, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 7, 77, 69, 59, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 57, 58, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 7, 77, 69, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 7, 77, 69, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 7, 77, 69, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 7, 77, 69, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 60, 61, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 7, 77, 69, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 7, 77, 69, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 7, 77, 69, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 7, 77, 69, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 60, 61, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 7, 77, 69, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 7, 77, 69, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 7, 77, 69, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 7, 77, 69, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 60, 61, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 7, 77, 69, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 7, 77, 69, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 7, 77, 69, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 7, 77, 69, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 60, 61, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 7, 77, 69, 62, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 7, 77, 69, 62, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 7, 77, 69, 62, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 7, 77, 69, 62, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 60, 61, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 7, 77, 69, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 7, 77, 69, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 7, 77, 69, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 7, 77, 69, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 63, 64, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 7, 77, 69, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 7, 77, 69, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 7, 77, 69, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 7, 77, 69, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 63, 64, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 7, 77, 69, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 7, 77, 69, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 7, 77, 69, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 7, 77, 69, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 63, 64, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 7, 77, 69, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 7, 77, 69, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 7, 77, 69, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 7, 77, 69, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 63, 64, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 7, 77, 69, 65, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 7, 77, 69, 65, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 7, 77, 69, 65, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 7, 77, 69, 65, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 63, 64, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 7, 77, 69, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 7, 77, 69, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 7, 77, 69, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 7, 77, 69, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 68, 69, 11, 66, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 7, 77, 69, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 7, 77, 69, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 7, 77, 69, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 7, 77, 69, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 21, 7, 78, 69, 11, 66, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 7, 77, 69, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 7, 77, 69, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 7, 77, 69, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 7, 77, 69, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 30, 7, 79, 69, 11, 66, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 7, 77, 69, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 7, 77, 69, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 7, 77, 69, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 7, 77, 69, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 39, 7, 80, 69, 11, 66, 7, 77, 69, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 11, 7, 7, 73]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 11, 74, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 11, 75, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 11, 76, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 7, 77, 69, 67, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 7, 77, 69, 67, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 7, 77, 69, 67, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 7, 77, 69, 67, 11, 72, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 7, 77, 69, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 7, 77, 69, 11, 70, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 7, 77, 69, 11, 71, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 48, 7, 81, 69, 11, 66, 7, 77, 69, 11, 72, 7, 7, 14]),
    ]);
}

#[test]
fn a_reflowed_prefix_does_not_own_its_unpositioned_suffix_gap() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive(b"\x1b[2;28HK\x1b[3;1HX", "!![[CUP:2;28]]!!K!![[CUP:3;1]]!!X", ""), // 6
        CheckCutoff, // 7
        receive(b"\x1b[3;12HA", "!![[CUP:3;12]]!!A", ""), // 8
        Resize(66, 28, ""), // 9
        receive(b"\x1b[2;26H\x1b[X", "!![[CUP:2;26]]!!!![[ECH]]!!", ""), // 10
        Resize(80, 28, ""), // 11
        Stop("", "K            X\r\nZ"), // 12
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            X\r\nZ\r\n"), // 13
        Stop("", ""), // 14
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            X\r\nZ\r\n"), // 15
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            X\r\nZ\r\n"), // 16
        Stop("", "K            X          A\r\nZ"), // 17
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            X          A\r\nZ\r\n"), // 18
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            X          A\r\nZ\r\n"), // 19
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            X          A\r\nZ\r\n"), // 20
        Resize(67, 28, ""), // 21
        receive(b"\x1b[2;25H\x1b[X", "!![[CUP:2;25]]!!!![[ECH]]!!", ""), // 22
        Resize(68, 28, ""), // 23
        receive(b"\x1b[2;24H\x1b[X", "!![[CUP:2;24]]!!!![[ECH]]!!", ""), // 24
        Resize(69, 28, ""), // 25
        receive(b"\x1b[2;23H\x1b[X", "!![[CUP:2;23]]!!!![[ECH]]!!", ""), // 26
        receive(b"\x1b[2;28HK\x1b[3;1HY", "!![[CUP:2;28]]!!K!![[CUP:3;1]]!!Y", ""), // 27
        Stop("", "K            Y\r\nZ"), // 28
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 29
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 30
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 31
        Stop("", "K            Y          A\r\nZ"), // 32
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            Y          A\r\nZ\r\n"), // 33
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            Y          A\r\nZ\r\n"), // 34
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            Y          A\r\nZ\r\n"), // 35
        Pause("", "K            X\r\nZ"), // 36
        Resume, // 37
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 38
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 39
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 40
        Stop("", "A"), // 41
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "A\r\n"), // 42
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "A\r\n"), // 43
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "A\r\n"), // 44
        Pause("", "A"), // 45
        Pause("", "K            Y\r\nZ"), // 46
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 22, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 22, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 22, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 22, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 7, 22, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 7, 22, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 7, 22, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 7, 22, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 24, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 24, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 24, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 24, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 7, 24, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 7, 24, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 7, 24, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 7, 24, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 23, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 26, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 26, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 26, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 26, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 7, 26, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 7, 26, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 7, 26, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 7, 26, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 7, 11, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 7, 11, 18, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 7, 11, 19, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 25, 7, 11, 20, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 10, 11, 7, 7, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 10, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 10, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 10, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 11, 7, 7, 32]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 11, 35, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 7, 10, 11, 7, 7, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 7, 10, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 7, 10, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 7, 10, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 7, 11, 7, 7, 32]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 7, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 7, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 9, 7, 11, 35, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 22, 11, 7, 7, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 22, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 22, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 22, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 11, 7, 7, 32]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 11, 35, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 7, 22, 11, 7, 7, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 7, 22, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 7, 22, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 7, 22, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 7, 11, 7, 7, 32]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 7, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 7, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 21, 7, 11, 35, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 24, 11, 7, 7, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 24, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 24, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 24, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 11, 7, 7, 32]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 11, 35, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 7, 24, 11, 7, 7, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 7, 24, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 7, 24, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 7, 24, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 7, 11, 7, 7, 32]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 7, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 7, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 23, 7, 11, 35, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 26, 11, 7, 7, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 26, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 26, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 26, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 11, 7, 7, 32]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 11, 35, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 7, 26, 11, 7, 7, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 7, 26, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 7, 26, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 7, 26, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 7, 11, 7, 7, 32]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 7, 11, 33, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 7, 11, 34, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 8, 25, 7, 11, 35, 7, 7, 14]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 10, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 10, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 10, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 11, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 11, 44, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 7, 45, 37, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 7, 45, 37, 10, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 7, 45, 37, 10, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 7, 45, 37, 10, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 7, 45, 37, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 7, 45, 37, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 7, 45, 37, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 9, 7, 45, 37, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 22, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 22, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 22, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 22, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 11, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 11, 44, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 7, 45, 37, 22, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 7, 45, 37, 22, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 7, 45, 37, 22, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 7, 45, 37, 22, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 7, 45, 37, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 7, 45, 37, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 7, 45, 37, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 21, 7, 45, 37, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 24, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 24, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 24, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 24, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 11, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 11, 44, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 7, 45, 37, 24, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 7, 45, 37, 24, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 7, 45, 37, 24, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 7, 45, 37, 24, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 7, 45, 37, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 7, 45, 37, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 7, 45, 37, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 23, 7, 45, 37, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 26, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 26, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 26, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 26, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 11, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 11, 44, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 7, 45, 37, 26, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 7, 45, 37, 26, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 7, 45, 37, 26, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 7, 45, 37, 26, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 7, 45, 37, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 7, 45, 37, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 7, 45, 37, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 36, 37, 8, 25, 7, 45, 37, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 10, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 10, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 10, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 11, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 11, 44, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 7, 45, 37, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 7, 45, 37, 10, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 7, 45, 37, 10, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 7, 45, 37, 10, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 7, 45, 37, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 7, 45, 37, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 7, 45, 37, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 9, 7, 45, 37, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 22, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 22, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 22, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 22, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 11, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 11, 44, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 7, 45, 37, 22, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 7, 45, 37, 22, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 7, 45, 37, 22, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 7, 45, 37, 22, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 7, 45, 37, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 7, 45, 37, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 7, 45, 37, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 21, 7, 45, 37, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 24, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 24, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 24, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 24, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 11, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 11, 44, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 7, 45, 37, 24, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 7, 45, 37, 24, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 7, 45, 37, 24, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 7, 45, 37, 24, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 7, 45, 37, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 7, 45, 37, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 7, 45, 37, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 23, 7, 45, 37, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 26, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 26, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 26, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 26, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 11, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 11, 42, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 11, 43, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 11, 44, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 7, 45, 37, 26, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 7, 45, 37, 26, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 7, 45, 37, 26, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 7, 45, 37, 26, 11, 40, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 7, 45, 37, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 7, 45, 37, 11, 38, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 7, 45, 37, 11, 39, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 27, 7, 46, 37, 8, 25, 7, 45, 37, 11, 40, 7, 7, 14]),
    ]);
}

#[test]
fn a_restored_recording_split_survives_an_edit_on_either_side_or_a_reflow() {
    run(&[
        both_record("AAABBB\r\n"), // 0
        receive(b"\x1b[H!", "!![[CUP]]!!", ""), // 1
        SplitReceive(b"\x1b[2;1H\x1b[L", "!", "", "!![[CUP:2;1]]!!!![[IL]]!!", ""), // 2
        receive(b"\x1b[HA", "!![[CUP]]!!A", ""), // 3
        receive(b"\x1b[1;2HZ\r\n", "!![[CUP:1;2]]!!Z\r\n", "AZ\r\n"), // 4
        Stop("", ""), // 5
        SplitReceive(b"\x1b[H\x1bD", "!", "", "!![[CUP]]!!!![[ESC:\"D\"]]!!", ""), // 6
        receive(b"\x1b[2;1H\x1b[X\n", "!![[CUP:2;1]]!!!![[ECH]]!!\n", "A\n"), // 7
        Resize(4, 24, ""), // 8
        CheckCutoff, // 9
        receive(b"\x1b[2;1Hz\r\n", "!![[CUP:2;1]]!!z\r\n", "A\r\nz\r\n"), // 10
        Pause("", "A"), // 11
        Resume, // 12
        receive(b"\x1b[2;1Hz\r\n", "!![[CUP:2;1]]!!z\r\n", "z\r\n"), // 13
    ], &[
        (3, 24, 100, &[0, 1, 2, 3, 4, 5]),
        (3, 24, 100, &[0, 1, 6, 3, 7, 5]),
        (3, 24, 100, &[0, 1, 2, 3, 8, 9, 10, 5]),
        // These paths pause and resume after cutoff preflight.
        (3, 24, 100, &[0, 1, 2, 3, 8, 9, 11, 12, 13, 5]),
    ]);
}

#[test]
fn a_surviving_addressed_suffix_keeps_its_gap_and_receipt_across_resize() {
    run(&[
        both_record("AAAAAAAABBBBBBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;8HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;8]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q       Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(4, 28, ""), // 5
        receive(b"\x1b[2;2HK\x1b[3;1HY", "!![[CUP:2;2]]!!K!![[CUP:3;1]]!!Y", ""), // 6
        CheckCutoff, // 7
        Resize(10, 26, ""), // 8
        receive(b"\x1b[1;10H~", "!![[CUP:1;10]]!!~", ""), // 9
        receive(b"\x1b[1;10H\x1b[X", "!![[CUP:1;10]]!!!![[ECH]]!!", ""), // 10
        Resize(8, 24, ""), // 11
        Stop("", "K  Y\r\nZ"), // 12
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K  Y\r\nZ\r\n"), // 13
        Stop("", ""), // 14
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K  Y\r\nZ\r\n"), // 15
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K  Y\r\nZ\r\n"), // 16
        Stop("", "K  Y~\r\nZ"), // 17
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K  Y~\r\nZ\r\n"), // 18
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K  Y~\r\nZ\r\n"), // 19
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K  Y~\r\nZ\r\n"), // 20
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 21
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 22
        Resize(40, 28, ""), // 23
        receive(b"\x1b[2;28HK\x1b[3;1HY", "!![[CUP:2;28]]!!K!![[CUP:3;1]]!!Y", ""), // 24
        Resize(82, 26, ""), // 25
        receive(b"\x1b[1;82H~", "!![[CUP:1;82]]!!~", ""), // 26
        receive(b"\x1b[1;82H\x1b[X", "!![[CUP:1;82]]!!!![[ECH]]!!", ""), // 27
        Resize(80, 24, ""), // 28
        Pause("", "K  Y\r\nZ"), // 29
        Resume, // 30
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 31
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 32
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 33
        Stop("", "~"), // 34
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "~\r\n"), // 35
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "~\r\n"), // 36
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "~\r\n"), // 37
        Pause("", "~"), // 38
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 39
        Stop("", "K            Y\r\nZ"), // 40
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 41
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 42
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            Y\r\nZ\r\n"), // 43
        Stop("", "K            Y~\r\nZ"), // 44
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K            Y~\r\nZ\r\n"), // 45
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K            Y~\r\nZ\r\n"), // 46
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K            Y~\r\nZ\r\n"), // 47
        Pause("", "K            Y\r\nZ"), // 48
    ], &[
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 7, 7, 7, 12]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 15, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 16, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 7, 7, 7, 17]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 18, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 19, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 20, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 7, 7, 7, 12]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 13, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 15, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 10, 11, 16, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 7, 7, 7, 17]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 18, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 19, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 11, 20, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 27, 28, 7, 7, 7, 40]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 27, 28, 41, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 27, 28, 42, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 27, 28, 43, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 28, 7, 7, 7, 44]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 28, 45, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 28, 46, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 28, 47, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 7, 27, 28, 7, 7, 7, 40]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 7, 27, 28, 41, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 7, 27, 28, 42, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 7, 27, 28, 43, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 7, 28, 7, 7, 7, 44]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 7, 28, 45, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 7, 28, 46, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 25, 26, 7, 28, 47, 7, 7, 7, 14]),
        // These paths pause and resume after cutoff preflight.
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 10, 11, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 10, 11, 31, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 10, 11, 32, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 10, 11, 33, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 11, 7, 7, 7, 34]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 11, 35, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 11, 36, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 11, 37, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 7, 38, 30, 10, 11, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 7, 38, 30, 10, 11, 31, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 7, 38, 30, 10, 11, 32, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 7, 38, 30, 10, 11, 33, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 7, 38, 30, 11, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 7, 38, 30, 11, 31, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 7, 38, 30, 11, 32, 7, 7, 7, 14]),
        (8, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 29, 30, 8, 9, 7, 38, 30, 11, 33, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 27, 28, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 27, 28, 31, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 27, 28, 32, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 27, 28, 33, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 28, 7, 7, 7, 34]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 28, 35, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 28, 36, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 28, 37, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 7, 38, 30, 27, 28, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 7, 38, 30, 27, 28, 31, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 7, 38, 30, 27, 28, 32, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 7, 38, 30, 27, 28, 33, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 7, 38, 30, 28, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 7, 38, 30, 28, 31, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 7, 38, 30, 28, 32, 7, 7, 7, 14]),
        (80, 24, 100, &[21, 22, 2, 39, 4, 23, 24, 7, 48, 30, 25, 26, 7, 38, 30, 28, 33, 7, 7, 7, 14]),
    ]);
}

#[test]
fn cutoff_preflight_preserves_a_finalized_row_and_pending_wrap_spaces() {
    run(&[
        both_record("abc\r\n"), // 0
        receive(b"\x1b", "", ""), // 1
        receive(b"[", "", ""), // 2
        receive(b"H", "!![[CUP]]!!", ""), // 3
        receive(b"K", "!![[EL]]!!", ""), // 4
        receive(b"?", "", ""), // 5
        receive(b"1", "", ""), // 6
        receive(b"0", "", ""), // 7
        receive(b"4", "", ""), // 8
        receive(b"9", "", ""), // 9
        receive(b"h", "!![[SM:?1049]]!!", ""), // 10
        receive(b"l", "!![[RM:?1049]]!!", ""), // 11
        verbatim("a", ""), // 12
        verbatim("b", ""), // 13
        verbatim("c", ""), // 14
        verbatim("\r", ""), // 15
        verbatim("\n", "abc\r\n"), // 16
        Stop("", ""), // 17
        verbatim("A", ""), // 18
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "A"), // 19
        receive(b"5", "", ""), // 20
        receive(b"G", "!![[CHA:5]]!!", ""), // 21
        receive(b"\xe7", "", ""), // 22
        receive(b"\x95", "", ""), // 23
        receive(b"\x8c", "界", ""), // 24
        verbatim("\n", "界\r\n"), // 25
        receive(b"\x1b[H\x1b[K\x1b[?1049h\x1b[?1049l", "!![[CUP]]!!!![[EL]]!!!![[SM:?1049]]!!!![[RM:?1049]]!!", ""), // 26
        receive("\x1b[5G界\r\x1b[K\x1b[?1049h\x1b[?1049l".as_bytes(), "!![[CHA:5]]!!界\r!![[EL]]!!!![[SM:?1049]]!!!![[RM:?1049]]!!", ""), // 27
        both_record("界\r\n"), // 28
    ], &[
        (24, 40, 100, &[0, 1, 2, 3, 1, 2, 4, 1, 2, 5, 6, 7, 8, 9, 10, 1, 2, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17]),
        (5, 40, 100, &[
            18, 19, 1, 2, 20, 21, 22, 23, 24, 15, 1, 2, 4, 1, 2, 5, 6, 7, 8, 9, 10, 1, 2, 5, 6, 7, 8, 9,
            11, 22, 23, 24, 15, 25, 17
        ]),
        (24, 40, 100, &[0, 26, 0, 17]),
        (5, 40, 100, &[18, 19, 27, 28, 17]),
    ]);
}

#[test]
fn adding_text_to_a_blank_reflow_fragment_revises_the_whole_finalized_line() {
    run(&[
        receive(b"Z\r\n\x1b[1;2H\x1b[41m\x1b[K", "Z\r\n!![[CUP:1;2]]!!!![[SGR:41]]!!!![[EL]]!!", "Z\r\n"), // 0
        Resize(40, 100, ""), // 1
        receive(b"\x1b[2;1HX", "!![[CUP:2;1]]!!X", ""), // 2
        receive(b"\x1b[3S", "!![[SU:3]]!!", "X"), // 3
        Stop("", ""), // 4
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "X"), // 5
        verbatim("\r\n", "X\r\n"), // 6
    ], &[
        (84, 100, 100, &[0, 1, 2, 3, 4]),
        (84, 100, 100, &[0, 1, 2, 5, 4]),
        (84, 100, 100, &[0, 1, 2, 6, 4]),
    ]);
}

#[test]
fn appending_to_a_finalized_line_before_reflow_records_the_complete_revision() {
    run(&[
        both_record("abc\r\n"), // 0
        receive(b"\x1b[1;4Hd", "!![[CUP:1;4]]!!d", ""), // 1
        Resize(2, 6, ""), // 2
        verbatim("\r\n", "d\r\n"), // 3
        Stop("", ""), // 4
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "d"), // 5
        receive(["\x1bE", "q".repeat(200).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "q".repeat(200).as_str()].concat(), &["d\r\n", "q".repeat(186).as_str()].concat()), // 6
        Stop("", "qqqqqqqqqqqqqq"), // 7
        Resize(3, 6, ""), // 8
        receive(["\x1bE", "q".repeat(300).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "q".repeat(300).as_str()].concat(), &["d\r\n", "q".repeat(279).as_str()].concat()), // 9
        Stop("", "qqqqqqqqqqqqqqqqqqqqq"), // 10
        Resize(8, 6, ""), // 11
        receive(["\x1bE", "q".repeat(800).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "q".repeat(800).as_str()].concat(), &["d\r\n", "q".repeat(744).as_str()].concat()), // 12
        Stop("", &"q".repeat(56)), // 13
        Resize(12, 6, ""), // 14
        receive(["\x1bE", "q".repeat(1200).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "q".repeat(1200).as_str()].concat(), &["d\r\n", "q".repeat(1116).as_str()].concat()), // 15
        Stop("", &"q".repeat(84)), // 16
        Resize(16, 6, ""), // 17
        receive(["\x1bE", "q".repeat(1600).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "q".repeat(1600).as_str()].concat(), &["d\r\n", "q".repeat(1488).as_str()].concat()), // 18
        Stop("", &"q".repeat(112)), // 19
    ], &[
        (12, 6, 100, &[0, 1, 2, 3, 4]),
        (12, 6, 100, &[0, 1, 2, 5, 4]),
        (12, 6, 100, &[0, 1, 2, 6, 7]),
        (12, 6, 100, &[0, 1, 8, 3, 4]),
        (12, 6, 100, &[0, 1, 8, 5, 4]),
        (12, 6, 100, &[0, 1, 8, 9, 10]),
        (12, 6, 100, &[0, 1, 11, 3, 4]),
        (12, 6, 100, &[0, 1, 11, 5, 4]),
        (12, 6, 100, &[0, 1, 11, 12, 13]),
        (12, 6, 100, &[0, 1, 14, 3, 4]),
        (12, 6, 100, &[0, 1, 14, 5, 4]),
        (12, 6, 100, &[0, 1, 14, 15, 16]),
        (12, 6, 100, &[0, 1, 17, 3, 4]),
        (12, 6, 100, &[0, 1, 17, 5, 4]),
        (12, 6, 100, &[0, 1, 17, 18, 19]),
    ]);
}

#[test]
fn cell_shifts_and_reflow_preserve_addressed_rows_and_submitted_spaces() {
    run(&[
        both_record("AAAAAAAAAAAAAAAAAAAABBBBBBBBBBBBBBBBBBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;20HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;20]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q    Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(10, 28, ""), // 5
        receive(b"\x1b[3;1HT\x1b[2;1H\t", "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!\t", ""), // 6
        Resize(20, 24, ""), // 7
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 8
        Resize(2, 28, ""), // 9
        CheckCutoff, // 10
        Stop("", "\t T\r\nZ"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\t T\r\nZ\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\t T\r\nZ\r\n"), // 14
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 15
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 16
        Resize(40, 28, ""), // 17
        Resize(80, 24, ""), // 18
        both_record("AAAAABBBBB\r\n"), // 19
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;5HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;5]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 20
        receive("\x1b[3;1HT\x1b[2;1H\u{feff}".as_bytes(), "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!\u{feff}", ""), // 21
        Resize(5, 24, ""), // 22
        receive(b"\x1b[2;2H\x1b[P", "!![[CUP:2;2]]!!!![[DCH]]!!", ""), // 23
        Stop("", "\u{feff}  T\r\nZ"), // 24
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\u{feff}  T\r\nZ\r\n"), // 25
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\u{feff}  T\r\nZ\r\n"), // 26
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\u{feff}  T\r\nZ\r\n"), // 27
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 28
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 29
        receive(b"\x1b[2;1HT\x1b[3;1HT", "!![[CUP:2;1]]!!T!![[CUP:3;1]]!!T", ""), // 30
        Resize(3, 28, ""), // 31
        Stop("", "T T\r\nZ"), // 32
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T T\r\nZ\r\n"), // 33
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T T\r\nZ\r\n"), // 34
        both_record("AAAAAAAABBBBBBBB\r\n"), // 35
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;8HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;8]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 36
        receive(b"\x1b[3;1HT\x1b[2;3H ", "!![[CUP:3;1]]!!T!![[CUP:2;3]]!! ", ""), // 37
        Resize(8, 24, ""), // 38
        receive(b"\x1b[2;3H\x1b[P", "!![[CUP:2;3]]!!!![[DCH]]!!", ""), // 39
        Stop("", "T\r\nZ"), // 40
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 41
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 42
        receive(b"\x1b[2;1H\x1b[P", "!![[CUP:2;1]]!!!![[DCH]]!!", ""), // 43
        receive("\x1b[3;1HT\x1b[2;1H界".as_bytes(), "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!界", ""), // 44
        receive(b"\x1b[3;1HT\x1b[2;1H ", "!![[CUP:3;1]]!!T!![[CUP:2;1]]!! ", ""), // 45
        Stop("", "  T\r\nZ"), // 46
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "  T\r\nZ\r\n"), // 47
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "  T\r\nZ\r\n"), // 48
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "  T\r\nZ\r\n"), // 49
        Pause("", "\u{feff}  T\r\nZ"), // 50
        Resume, // 51
        Pause("", "  T\r\nZ"), // 52
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(19))), // 53
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 54
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q       Y\r\n"), // 55
        Stop("", &format!("\t{}T\r\nZ", " ".repeat(31))), // 56
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &format!("\t{}T\r\nZ\r\n", " ".repeat(31))), // 57
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &format!("\t{}T\r\nZ\r\n", " ".repeat(31))), // 58
    ], &[
        (20, 24, 1400, &[0, 1, 2, 53, 4, 5, 6, 7, 8, 9, 7, 10, 10, 11]),
        (20, 24, 1400, &[0, 1, 2, 53, 4, 5, 6, 7, 8, 9, 7, 12, 10, 10, 13]),
        (20, 24, 1400, &[0, 1, 2, 53, 4, 5, 6, 7, 8, 9, 7, 14, 10, 10, 13]),
        (80, 24, 1400, &[15, 16, 2, 54, 4, 17, 6, 18, 8, 9, 18, 10, 10, 56]),
        (80, 24, 1400, &[15, 16, 2, 54, 4, 17, 6, 18, 8, 9, 18, 57, 10, 10, 13]),
        (80, 24, 1400, &[15, 16, 2, 54, 4, 17, 6, 18, 8, 9, 18, 58, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 23, 9, 22, 10, 10, 24]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 23, 9, 22, 25, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 23, 9, 22, 26, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 10, 23, 9, 22, 10, 10, 24]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 10, 23, 9, 22, 25, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 10, 23, 9, 22, 26, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 27, 23, 9, 22, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 27, 23, 9, 22, 28, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 27, 23, 9, 22, 29, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 30, 22, 31, 22, 10, 10, 32]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 30, 22, 31, 22, 33, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 30, 22, 31, 22, 34, 10, 10, 13]),
        (8, 24, 1400, &[35, 36, 2, 55, 4, 31, 37, 38, 31, 39, 38, 10, 10, 40]),
        (8, 24, 1400, &[35, 36, 2, 55, 4, 31, 37, 38, 31, 39, 38, 41, 10, 10, 13]),
        (8, 24, 1400, &[35, 36, 2, 55, 4, 31, 37, 38, 31, 39, 38, 42, 10, 10, 13]),
        (8, 24, 1400, &[35, 36, 2, 55, 4, 9, 6, 43, 38, 10, 10, 40]),
        (8, 24, 1400, &[35, 36, 2, 55, 4, 9, 6, 43, 38, 41, 10, 10, 13]),
        (8, 24, 1400, &[35, 36, 2, 55, 4, 9, 6, 43, 38, 42, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 44, 43, 22, 10, 10, 40]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 44, 43, 22, 41, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 44, 43, 22, 42, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 9, 22, 10, 10, 46]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 9, 22, 47, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 9, 22, 48, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 10, 9, 22, 10, 10, 46]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 10, 9, 22, 47, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 10, 9, 22, 48, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 49, 9, 22, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 49, 9, 22, 28, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 49, 9, 22, 29, 10, 10, 13]),
        // These paths pause and resume after cutoff preflight.
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 10, 50, 51, 23, 9, 22, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 10, 50, 51, 23, 9, 22, 28, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 21, 22, 10, 50, 51, 23, 9, 22, 29, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 10, 52, 51, 9, 22, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 10, 52, 51, 9, 22, 28, 10, 10, 13]),
        (5, 24, 1400, &[19, 20, 2, 3, 4, 9, 45, 22, 10, 52, 51, 9, 22, 29, 10, 10, 13]),
    ]);
}

#[test]
fn closing_a_recording_wrap_keeps_new_spaces_and_separates_split_tabs() {
    run(&[
        receive(b"AAA\r\nBBB\r\nC\x1b[CX\r\n", "AAA\r\nBBB\r\nC!![[CUF]]!!X\r\n", "AAA\r\nBBB\r\nC X\r\n"), // 0
        receive(b"\x1b[1;3HAB\x1b[2;3HBC\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!AB!![[CUP:2;3]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(5, 100, ""), // 2
        receive(b"\x1b[H\n\x1b[1;5H ", "!![[CUP]]!!\n!![[CUP:1;5]]!! ", "AC\n"), // 3
        CheckCutoff, // 4
        Stop("", " "), // 5
        receive(b"\x1b[1;5H\n", "!![[CUP:1;5]]!!\n", " \n"), // 6
        Stop("", ""), // 7
        both_record("AAAAAAAAA\r\nBBBBBBBBB\r\nC\tX\r\n"), // 8
        receive(b"\x1b[1;9HAB\x1b[2;9HBC\x1b[2;1H\x1b[M", "!![[CUP:1;9]]!!AB!![[CUP:2;9]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 9
        Resize(13, 100, ""), // 10
        receive(b"\x1b[1;10H\n", "!![[CUP:1;10]]!!\n", "AC\n"), // 11
        receive(b"\x1b[2;1HZ\r\n", "!![[CUP:2;1]]!!Z\r\n", "Z\r\n"), // 12
    ], &[
        (3, 100, 100, &[0, 1, 2, 3, 4, 4, 5]),
        (3, 100, 100, &[0, 1, 2, 3, 6, 4, 7]),
        (9, 100, 100, &[8, 9, 10, 11, 4, 12, 7]),
    ]);
}

#[test]
fn column_edits_preserve_adjacent_saved_records_before_and_after_reflow() {
    run(&[
        both_record("ABC\r\nDEF\r\nGHI\r\nJKL\r\nMNO\r\n"), // 0
        receive(b"\x1b[1;3HCD\x1b[2;3HFG\x1b[3;3HIJ\x1b[4;3HLM\x1b[4;1H\x1b[M\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!CD!![[CUP:2;3]]!!FG!![[CUP:3;3]]!!IJ!![[CUP:4;3]]!!LM!![[CUP:4;1]]!!!![[DL]]!!!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(8, 24, ""), // 2
        receive(b"\x1b[1;5H\x1b[@", "!![[CUP:1;5]]!!!![[ICH]]!!", ""), // 3
        CheckCutoff, // 4
        Stop("", "CG IM"), // 5
        Resize(7, 24, ""), // 6
        receive(b"\x1b[1;6H\x1b[2P", "!![[CUP:1;6]]!!!![[DCH:2]]!!", ""), // 7
        Resize(6, 24, ""), // 8
        Stop("", "CG"), // 9
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 10
        Resize(5, 24, ""), // 11
        Stop("", "CGM"), // 12
    ], &[
        (3, 24, 100, &[0, 1, 2, 3, 4, 4, 5]),
        (3, 24, 100, &[0, 1, 6, 7, 8, 4, 4, 9]),
        (3, 24, 100, &[0, 1, 8, 10, 11, 4, 4, 12]),
        (3, 24, 100, &[0, 1, 8, 10, 6, 4, 4, 12]),
    ]);
}

#[test]
fn column_edits_preserve_the_boundary_and_its_zero_width_text() {
    run(&[
        both_record("AAA\u{feff}\r\nBBB\r\nCCC\r\n"), // 0
        receive(b"\x1b[1;3HAB\x1b[2;3HBC", "!![[CUP:1;3]]!!AB!![[CUP:2;3]]!!BC", ""), // 1
        receive(b"\x1b[2;1H\x1b[M", "!![[CUP:2;1]]!!!![[DL]]!!", ""), // 2
        Resize(6, 24, ""), // 3
        receive(b"\x1b[H\x1b[2P", "!![[CUP]]!!!![[DCH:2]]!!", ""), // 4
        receive(b"\x1b[H\n", "!![[CUP]]!!\n", "AC\n"), // 5
        CheckCutoff, // 6
        Stop("", ""), // 7
        both_record("ABC\r\nDEF\r\nGHI\r\n"), // 8
        receive(b"\x1b[1;3HCD\x1b[2;3HFG", "!![[CUP:1;3]]!!CD!![[CUP:2;3]]!!FG", ""), // 9
        Resize(7, 24, ""), // 10
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 11
        receive(b"\x1b[H\n", "!![[CUP]]!!\n", "CG\n"), // 12
    ], &[
        (3, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (3, 24, 100, &[8, 9, 2, 10, 11, 12, 6, 7]),
        (3, 24, 100, &[8, 9, 2, 3, 11, 12, 6, 7]),
    ]);
}

#[test]
fn column_insertion_keeps_clipped_baselines_with_their_records_during_reflow() {
    run(&[
        both_record("ABC\r\n"), // 0
        both_record("DEF\r\n"), // 1
        both_record("GHI\r\n"), // 2
        both_record("JKL\r\n"), // 3
        both_record("MNO\r\n"), // 4
        receive(b"\x1b[1;3HCD", "!![[CUP:1;3]]!!CD", ""), // 5
        receive(b"\x1b[2;3HFG", "!![[CUP:2;3]]!!FG", ""), // 6
        receive(b"\x1b[3;3HIJ", "!![[CUP:3;3]]!!IJ", ""), // 7
        receive(b"\x1b[4;3HLM", "!![[CUP:4;3]]!!LM", ""), // 8
        receive(b"\x1b[4;1H\x1b[M\x1b[2;1H\x1b[M", "!![[CUP:4;1]]!!!![[DL]]!!!![[CUP:2;1]]!!!![[DL]]!!", ""), // 9
        Resize(5, 24, ""), // 10
        receive(b"\x1b[1;2H\x1b[2@", "!![[CUP:1;2]]!!!![[ICH:2]]!!", ""), // 11
        Resize(4, 24, ""), // 12
        CheckCutoff, // 13
        Stop("", "CIM"), // 14
        both_record(&["A".repeat(80).as_str(), "\r\n"].concat()), // 15
        both_record(&["B".repeat(80).as_str(), "\r\n"].concat()), // 16
        both_record(&["C".repeat(80).as_str(), "\r\n"].concat()), // 17
        both_record(&["D".repeat(80).as_str(), "\r\n"].concat()), // 18
        both_record(&["E".repeat(80).as_str(), "\r\n"].concat()), // 19
        receive(b"\x1b[1;80HAB", "!![[CUP:1;80]]!!AB", ""), // 20
        receive(b"\x1b[2;80HBC", "!![[CUP:2;80]]!!BC", ""), // 21
        receive(b"\x1b[3;80HCD", "!![[CUP:3;80]]!!CD", ""), // 22
        receive(b"\x1b[4;80HDE", "!![[CUP:4;80]]!!DE", ""), // 23
        Resize(82, 24, ""), // 24
        Resize(41, 24, ""), // 25
        Stop("", "ACE"), // 26
    ], &[
        (3, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 13, 14]),
        (80, 24, 100, &[15, 16, 17, 18, 19, 20, 21, 22, 23, 9, 24, 11, 25, 13, 13, 26]),
    ]);
}

#[test]
fn compound_width_changes_preserve_received_position_anchors() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ\x1b[2;2H\r\n\x1b[4;1HZ", "!![[CUP]]!!Q!![[CUP:2;2]]!!\r\n!![[CUP:4;1]]!!Z", &format!("Q{}Y\r\n", " ".repeat(79))), // 2
        Resize(40, 28, ""), // 3
        receive(b"\x1b[2;35H \x1b[3;2HX", "!![[CUP:2;35]]!! !![[CUP:3;2]]!!X", ""), // 4
        CheckCutoff, // 5
        Resize(39, 28, ""), // 6
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "      X\r\nZ\r\n"), // 7
        Stop("", ""), // 8
        Resize(41, 28, ""), // 9
        Pause("", "      X\r\nZ"), // 10
        Resume, // 11
        Pause("", ""), // 12
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 13
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 3, 5, 7, 5, 8]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 9, 3, 5, 7, 5, 8]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 3, 5, 7, 5, 8]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 10, 11, 6, 3, 5, 12, 11, 13, 5, 8]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 10, 11, 9, 3, 5, 12, 11, 13, 5, 8]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 10, 11, 6, 9, 3, 5, 12, 11, 13, 5, 8]),
    ]);
}

#[test]
fn crlf_after_reflow_submits_pending_text_before_its_ending() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@\x1b[3;1H\x1b[M", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!!![[CUP:3;1]]!!!![[DL]]!!", ""), // 1
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "Y\r\n"), // 2
        CheckCutoff, // 3
        Stop("", ""), // 4
        Resize(3, 24, ""), // 5
        Resize(4, 24, ""), // 6
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 7
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@\x1b[3;1H\x1b[M", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!!![[CUP:3;1]]!!!![[DL]]!!", ""), // 8
        Resize(79, 24, ""), // 9
        Resize(80, 24, ""), // 10
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 3, 4]),
        (4, 24, 100, &[0, 1, 5, 6, 2, 3, 3, 4]),
        (80, 24, 100, &[7, 8, 2, 3, 3, 4]),
        (80, 24, 100, &[7, 8, 9, 10, 2, 3, 3, 4]),
    ]);
}

#[test]
fn deleting_a_joined_row_preserves_the_previous_submission_after_capture_or_reflow() {
    run(&[
        verbatim("ABC", ""), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "ABC"), // 1
        receive(b"\x1b[2;1HDEF\r\n", "!![[CUP:2;1]]!!DEF\r\n", "\r\nDEF\r\n"), // 2
        receive(b"\x1b[1;3HCD", "!![[CUP:1;3]]!!CD", ""), // 3
        receive(b"\x1b[2;1H\x1b[M", "!![[CUP:2;1]]!!!![[DL]]!!", ""), // 4
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "C\r\n"), // 5
        Stop("", ""), // 6
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", "C"), // 7
        both_record("ABC\r\nDEF\r\n"), // 8
        Resize(4, 5, ""), // 9
        Resize(3, 5, ""), // 10
    ], &[
        (3, 5, 100, &[0, 1, 2, 3, 4, 5, 6]),
        (3, 5, 100, &[0, 1, 2, 3, 4, 7, 6]),
        (3, 5, 100, &[8, 3, 9, 10, 4, 5, 6]),
        (3, 5, 100, &[8, 3, 9, 10, 4, 7, 6]),
    ]);
}

#[test]
fn deleting_a_recorded_suffix_after_reflow_keeps_the_captured_prefix() {
    run(&[
        verbatim("ABC", ""), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "ABC"), // 1
        receive(b"\x1b[2;1HDEF", "!![[CUP:2;1]]!!DEF", ""), // 2
        receive(b"\x1b[3;1HGHI\r\n", "!![[CUP:3;1]]!!GHI\r\n", "\r\nDEF\r\nGHI\r\n"), // 3
        receive(b"\x1b[1;3HCD\x1b[2;3HFG", "!![[CUP:1;3]]!!CD!![[CUP:2;3]]!!FG", ""), // 4
        Resize(4, 10, ""), // 5
        receive(b"\x1b[2;1H\x1b[2M", "!![[CUP:2;1]]!!!![[DL:2]]!!", ""), // 6
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", "CD"), // 7
        Stop("", ""), // 8
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "CD\r\n"), // 9
    ], &[
        (3, 10, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8]),
        (3, 10, 100, &[0, 1, 2, 3, 4, 5, 6, 9, 8]),
    ]);
}

#[test]
fn deleting_a_recorded_wrap_head_keeps_the_surviving_revision_pending() {
    run(&[
        both_record("ABCDEFGHI\r\n"), // 0
        receive(b"\x1b[1;4r\x1b[M", "!![[CSI:\"1;4r\"]]!!!![[DL]]!!", ""), // 1
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 2
        Stop("", ""), // 3
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", ""), // 4
    ], &[
        (3, 5, 100, &[0, 1, 2, 3]),
        (3, 5, 100, &[0, 1, 4, 3]),
    ]);
}

#[test]
fn deleting_a_recorded_wrap_tail_keeps_the_surviving_revision_pending() {
    run(&[
        both_record("AAADEF\r\n"), // 0
        receive(b"\x1b[2;4r\x1b[2;1H\x1b[M", "!![[CSI:\"2;4r\"]]!!!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 2
        Stop("", ""), // 3
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", ""), // 4
        receive(b"\x1b[2;1H\x1b[K", "!![[CUP:2;1]]!!!![[EL]]!!", ""), // 5
        both_record(&["A".repeat(80).as_str(), "DEF\r\n"].concat()), // 6
    ], &[
        (3, 5, 100, &[0, 1, 2, 3]),
        (3, 5, 100, &[0, 1, 4, 3]),
        (3, 5, 100, &[0, 5, 1, 2, 3]),
        (3, 5, 100, &[0, 5, 1, 4, 3]),
        (80, 5, 100, &[6, 1, 2, 3]),
        (80, 5, 100, &[6, 1, 4, 3]),
        (80, 5, 100, &[6, 5, 1, 2, 3]),
        (80, 5, 100, &[6, 5, 1, 4, 3]),
    ]);
}

#[test]
fn deleting_a_style_only_wrap_preserves_its_recorded_boundary() {
    run(&[
        both_record("A\r\n"), // 0
        receive(b"\x1b[1;2H\x1b[41m\x1b[K", "!![[CUP:1;2]]!!!![[SGR:41]]!!!![[EL]]!!", ""), // 1
        Resize(3, 5, ""), // 2
        receive(b"\x1b[2;5r\x1b[2;1H\x1b[M\x1b[H\r\n", "!![[CSI:\"2;5r\"]]!!!![[CUP:2;1]]!!!![[DL]]!!!![[CUP]]!!\r\n", "\r\n"), // 3
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", "\r\n"), // 4
        Stop("", ""), // 5
        Resize(40, 5, ""), // 6
    ], &[
        (4, 5, 100, &[0, 1, 2, 3, 4, 5]),
        (80, 5, 100, &[0, 1, 6, 3, 4, 5]),
    ]);
}

#[test]
fn editing_a_reflowed_row_distinguishes_recorded_and_pending_columns() {
    run(&[
        verbatim("abcdefghijkl", ""), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "abcdefghijkl"), // 1
        verbatim("mnopqr", ""), // 2
        Resize(8, 6, ""), // 3
        receive(b"\x1b[2;1HZ\x1b[3;1H", "!![[CUP:2;1]]!!Z!![[CUP:3;1]]!!", ""), // 4
        verbatim("\r\n", "Zmnopqr\r\n"), // 5
        Stop("", ""), // 6
        receive(["\x1bE", "a".repeat(800).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "a".repeat(800).as_str()].concat(), &["Zmnopqr\r\n", "a".repeat(736).as_str()].concat()), // 7
        Stop("", &"a".repeat(64)), // 8
        receive(b"\x1b[2;5HZ\x1b[3;1H", "!![[CUP:2;5]]!!Z!![[CUP:3;1]]!!", ""), // 9
        verbatim("\r\n", "Znopqr\r\n"), // 10
        receive(["\x1bE", "a".repeat(800).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "a".repeat(800).as_str()].concat(), &["Znopqr\r\n", "a".repeat(736).as_str()].concat()), // 11
    ], &[
        (4, 6, 100, &[0, 1, 2, 3, 4, 5, 6]),
        (4, 6, 100, &[0, 1, 2, 3, 4, 7, 8]),
        (4, 6, 100, &[0, 1, 2, 3, 9, 10, 6]),
        (4, 6, 100, &[0, 1, 2, 3, 9, 11, 8]),
    ]);
}

#[test]
fn editing_a_reflowed_trimmed_wrap_preserves_each_recording_ending() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1H\t", "!![[CUP:1;1]]!!\t", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        receive(b"\x1b[1;1H\x1b[P", "!![[CUP:1;1]]!!!![[DCH]]!!", ""), // 5
        CheckCutoff, // 6
        Stop("", "Z"), // 7
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 8
        Stop("", ""), // 9
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 10
        receive(b"\x1b[1;2HQ", "!![[CUP:1;2]]!!Q", ""), // 11
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q Y\r\n"), // 12
        receive(b"\x1b[H\x1b[P", "!![[CUP]]!!!![[DCH]]!!", ""), // 13
        receive(b"\x1b[1;3HQ", "!![[CUP:1;3]]!!Q", ""), // 14
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 15
        receive(b"\x1b[4;1HZ\x1b[1;2H\x1b[@", "!![[CUP:4;1]]!!Z!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 16
        Resize(2, 24, ""), // 17
        Resize(4, 24, ""), // 18
        Resize(5, 24, ""), // 19
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 20
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 21
        receive(b"\x1b[1;77H\t", "!![[CUP:1;77]]!!\t", ""), // 22
        receive(b"\x1b[1;77H\x1b[P", "!![[CUP:1;77]]!!!![[DCH]]!!", ""), // 23
        receive(b"\x1b[1;79HQ", "!![[CUP:1;79]]!!Q", ""), // 24
        receive(b"\x1b[1;79H\x1b[X", "!![[CUP:1;79]]!!!![[ECH]]!!", ""), // 25
        Resize(40, 24, ""), // 26
        Resize(80, 24, ""), // 27
        Resize(81, 24, ""), // 28
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q  Y\r\n"), // 29
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(78))), // 30
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 13, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 13, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 13, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 15, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 15, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 15, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 13, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 13, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 13, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 5, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 5, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 17, 18, 13, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 17, 18, 13, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 17, 18, 13, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 17, 18, 15, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 17, 18, 15, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 17, 18, 15, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 17, 18, 13, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 17, 18, 13, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 17, 18, 13, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 19, 18, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 19, 18, 5, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 19, 18, 5, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 19, 18, 13, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 19, 18, 13, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 11, 29, 4, 19, 18, 13, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 19, 18, 15, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 19, 18, 15, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 4, 19, 18, 15, 10, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 19, 18, 13, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 19, 18, 13, 8, 6, 6, 9]),
        (4, 24, 100, &[0, 1, 14, 12, 16, 19, 18, 13, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 23, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 23, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 23, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 13, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 13, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 13, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 25, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 25, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 25, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 13, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 13, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 13, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 26, 27, 23, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 26, 27, 23, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 26, 27, 23, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 26, 27, 13, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 26, 27, 13, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 26, 27, 13, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 26, 27, 25, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 26, 27, 25, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 26, 27, 25, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 26, 27, 13, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 26, 27, 13, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 26, 27, 13, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 28, 27, 23, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 28, 27, 23, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 22, 3, 4, 28, 27, 23, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 28, 27, 13, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 28, 27, 13, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 11, 30, 4, 28, 27, 13, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 28, 27, 25, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 28, 27, 25, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 4, 28, 27, 25, 10, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 28, 27, 13, 6, 6, 7]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 28, 27, 13, 8, 6, 6, 9]),
        (80, 24, 100, &[20, 21, 24, 12, 16, 28, 27, 13, 10, 6, 6, 9]),
    ]);
}

#[test]
fn editing_at_an_intermediate_width_preserves_trimmed_recording_wrap() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive("\x1b[1;2H界".as_bytes(), "!![[CUP:1;2]]!!界", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界 Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 5
        Resize(5, 24, ""), // 6
        Resize(4, 24, ""), // 7
        CheckCutoff, // 8
        Stop("", "界\r\nZ"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "界\r\nZ\r\n"), // 12
        receive("\x1b[1;2H界́".as_bytes(), "!![[CUP:1;2]]!!界́", ""), // 13
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界́ Y\r\n"), // 14
        Resize(2, 24, ""), // 15
        receive(b"\x1b[1;2HQ ", "!![[CUP:1;2]]!!Q ", ""), // 16
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q  Y\r\n"), // 17
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 18
        Stop("", "Z"), // 19
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 20
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 21
        receive(b"\x1b[1;2HQR", "!![[CUP:1;2]]!!QR", ""), // 22
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "QR Y\r\n"), // 23
        receive(b"\x1b[1;2HQ", "!![[CUP:1;2]]!!Q", ""), // 24
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q  Y\r\n"), // 25
        receive(b"\x1b[1;2H\t", "!![[CUP:1;2]]!!\t", ""), // 26
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 27
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 28
        Resize(81, 24, ""), // 29
        Resize(80, 24, ""), // 30
        Resize(40, 24, ""), // 31
        receive(b"\x1b[1;8H\x1b[X", "!![[CUP:1;8]]!!!![[ECH]]!!", ""), // 32
        Stop("", "     \r\nZ"), // 33
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "     \r\nZ\r\n"), // 34
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "     \r\nZ\r\n"), // 35
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(77))), // 36
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界́{}Y\r\n", " ".repeat(77))), // 37
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(78))), // 38
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("QR{}Y\r\n", " ".repeat(77))), // 39
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(78))), // 40
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 2, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 2, 7, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 2, 7, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 2, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 2, 7, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 2, 7, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 6, 18, 7, 8, 8, 19]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 6, 18, 7, 20, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 6, 18, 7, 21, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 22, 23, 4, 6, 18, 7, 8, 8, 19]),
        (4, 24, 100, &[0, 1, 22, 23, 4, 6, 18, 7, 20, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 22, 23, 4, 6, 18, 7, 21, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 6, 18, 7, 8, 8, 19]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 6, 18, 7, 20, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 6, 18, 7, 21, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 36, 4, 5, 29, 2, 30, 8, 8, 9]),
        (80, 24, 100, &[27, 28, 2, 36, 4, 5, 29, 2, 30, 10, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 36, 4, 5, 29, 2, 30, 12, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 13, 37, 4, 5, 31, 30, 2, 30, 8, 8, 9]),
        (80, 24, 100, &[27, 28, 13, 37, 4, 5, 31, 30, 2, 30, 10, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 13, 37, 4, 5, 31, 30, 2, 30, 12, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 16, 38, 4, 29, 18, 30, 8, 8, 19]),
        (80, 24, 100, &[27, 28, 16, 38, 4, 29, 18, 30, 20, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 16, 38, 4, 29, 18, 30, 21, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 22, 39, 4, 29, 18, 30, 8, 8, 19]),
        (80, 24, 100, &[27, 28, 22, 39, 4, 29, 18, 30, 20, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 22, 39, 4, 29, 18, 30, 21, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 24, 40, 4, 26, 29, 32, 30, 8, 8, 33]),
        (80, 24, 100, &[27, 28, 24, 40, 4, 26, 29, 32, 30, 34, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 24, 40, 4, 26, 29, 32, 30, 35, 8, 8, 11]),
    ]);
}

#[test]
fn editing_the_end_of_a_closed_wrap_keeps_its_gap() {
    run(&[
        receive(b"AAAAAAAAA\r\nBBBBBBBBB\r\nC\x1b[7CX\r\n", "AAAAAAAAA\r\nBBBBBBBBB\r\nC!![[CUF:7]]!!X\r\n", "AAAAAAAAA\r\nBBBBBBBBB\r\nC       X\r\n"), // 0
        receive(b"\x1b[1;9HAB\x1b[2;9HBC\x1b[2;1H\x1b[M", "!![[CUP:1;9]]!!AB!![[CUP:2;9]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(15, 100, ""), // 2
        receive(b"\x1b[1;10H\n", "!![[CUP:1;10]]!!\n", "AC\n"), // 3
        receive(b"\x1b[1;10H ", "!![[CUP:1;10]]!! ", ""), // 4
        receive(b"\x1b[1;15HQ", "!![[CUP:1;15]]!!Q", ""), // 5
        CheckCutoff, // 6
        Stop("", "     Q"), // 7
        receive(b"\x1b[1;10H\n", "!![[CUP:1;10]]!!\n", "     Q\n"), // 8
        Stop("", ""), // 9
        both_record(""), // 10
        Stop("", "Q"), // 11
        receive(b"\x1b[1;10H\n", "!![[CUP:1;10]]!!\n", "Q\n"), // 12
    ], &[
        (9, 100, 100, &[0, 1, 2, 3, 4, 5, 6, 6, 7]),
        (9, 100, 100, &[0, 1, 2, 3, 4, 5, 8, 6, 9]),
        (9, 100, 100, &[0, 1, 2, 3, 10, 5, 6, 6, 11]),
        (9, 100, 100, &[0, 1, 2, 3, 10, 5, 12, 6, 9]),
    ]);
}

#[test]
fn erasing_a_wrapped_recorded_space_submits_the_remaining_line() {
    run(&[
        verbatim("AB ", ""), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "AB "), // 1
        Resize(2, 6, ""), // 2
        receive(b"xy\x1b[2;1H\x1b[J", "xy!![[CUP:2;1]]!!!![[ED]]!!", ""), // 3
        both_record("\r\n"), // 4
        Stop("", ""), // 5
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", ""), // 6
        receive(["\x1b[4;1H", "q".repeat(200).as_str()].concat().as_bytes(), &["!![[CUP:4;1]]!!", "q".repeat(200).as_str()].concat(), ""), // 7
        verbatim("\r\n", &["\r\n", "q".repeat(200).as_str(), "\r\n"].concat()), // 8
    ], &[
        (12, 6, 100, &[0, 1, 2, 3, 4, 5]),
        (12, 6, 100, &[0, 1, 2, 3, 6, 5]),
        (12, 6, 100, &[0, 1, 2, 3, 7, 8, 5]),
    ]);
}

#[test]
fn erasing_after_reflow_drops_unused_tail_but_keeps_received_spaces() {
    run(&[
        receive("X\x1b[23G\u{feff}".as_bytes(), "X!![[CHA:23]]!!\u{feff}", ""), // 0
        receive(b"\x1b[17G\x1b[K", "!![[CHA:17]]!!!![[EL]]!!", ""), // 1
        receive(["\x1bE", "a".repeat(3200).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "a".repeat(3200).as_str()].concat(), &["X\r\n", "a".repeat(3104).as_str()].concat()), // 2
        verbatim("\r\n", &["a".repeat(96).as_str(), "\r\n"].concat()), // 3
        Stop("", ""), // 4
        Resize(16, 2, ""), // 5
        Resize(32, 2, ""), // 6
        Resize(24, 2, ""), // 7
        verbatim("X                     \u{feff}", ""), // 8
        receive(["\x1bE", "a".repeat(3200).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "a".repeat(3200).as_str()].concat(), &["X               \r\n", "a".repeat(3104).as_str()].concat()), // 9
    ], &[
        (32, 2, 100, &[0, 1, 2, 3, 4]),
        (32, 2, 100, &[0, 5, 6, 1, 2, 3, 4]),
        (32, 2, 100, &[0, 7, 6, 1, 2, 3, 4]),
        (32, 2, 100, &[8, 1, 9, 3, 4]),
        (32, 2, 100, &[8, 5, 6, 1, 9, 3, 4]),
        (32, 2, 100, &[8, 7, 6, 1, 9, 3, 4]),
    ]);
}

#[test]
fn erasing_after_rewrap_preserves_anchored_spaces_and_submission_state() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive("\x1b[2;40H界".as_bytes(), "!![[CUP:2;40]]!!界", ""), // 6
        CheckCutoff, // 7
        Resize(39, 28, ""), // 8
        receive(b"\x1b[2;40H\x1b[1K", "!![[CUP:2;40]]!!!![[EL:1]]!!", ""), // 9
        Resize(80, 24, ""), // 10
        Stop("", "界\r\nZ"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "界\r\nZ\r\n"), // 14
        receive(b"\x1b[2;39H\x1b[1K", "!![[CUP:2;39]]!!!![[EL:1]]!!", ""), // 15
        both_record("AAAAAAAAAAAABBBBBBBBBBBB\r\n"), // 16
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;12HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;12]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 17
        Resize(4, 28, ""), // 18
        receive("\x1b[2;1H界\x1b[3;3H\t\u{feff}".as_bytes(), "!![[CUP:2;1]]!!界!![[CUP:3;3]]!!\t\u{feff}", ""), // 19
        Resize(12, 24, ""), // 20
        Resize(13, 28, ""), // 21
        receive(b"\x1b[1;11H\x1b[1K", "!![[CUP:1;11]]!!!![[EL:1]]!!", ""), // 22
        Stop("", "\u{feff}\r\nZ"), // 23
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\u{feff}\r\nZ\r\n"), // 24
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\u{feff}\r\nZ\r\n"), // 25
        receive("\x1b[2;1H   \x1b[1;2H\u{feff}".as_bytes(), "!![[CUP:2;1]]!!   !![[CUP:1;2]]!!\u{feff}", ""), // 26
        Resize(79, 28, ""), // 27
        receive(b"\x1b[H\x1b[2K", "!![[CUP]]!!!![[EL:2]]!!", ""), // 28
        Stop("", "   \r\nZ"), // 29
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "   \r\nZ\r\n"), // 30
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "   \r\nZ\r\n"), // 31
        Pause("", "界\r\nZ"), // 32
        Resume, // 33
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 34
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 35
        Pause("", "界    \t\u{feff}\r\nZ"), // 36
        Pause("", &format!("\u{feff}{}\r\nZ", " ".repeat(42))), // 37
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q           Y\r\n"), // 38
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 5, 9, 10, 7, 7, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 5, 9, 10, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 5, 9, 10, 14, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 5, 15, 10, 7, 7, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 5, 15, 10, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 5, 15, 10, 14, 7, 7, 13]),
        (12, 24, 1400, &[16, 17, 2, 38, 4, 18, 19, 20, 7, 21, 20, 22, 7, 7, 23]),
        (12, 24, 1400, &[16, 17, 2, 38, 4, 18, 19, 20, 7, 21, 20, 22, 24, 7, 7, 13]),
        (12, 24, 1400, &[16, 17, 2, 38, 4, 18, 19, 20, 7, 21, 20, 22, 25, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 27, 5, 28, 10, 7, 7, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 27, 5, 28, 10, 30, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 27, 5, 28, 10, 31, 7, 7, 13]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 32, 33, 8, 5, 9, 10, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 32, 33, 8, 5, 9, 10, 34, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 32, 33, 8, 5, 9, 10, 35, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 32, 33, 8, 5, 15, 10, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 32, 33, 8, 5, 15, 10, 34, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 32, 33, 8, 5, 15, 10, 35, 7, 7, 13]),
        (12, 24, 1400, &[16, 17, 2, 38, 4, 18, 19, 20, 7, 36, 33, 21, 20, 22, 7, 7, 13]),
        (12, 24, 1400, &[16, 17, 2, 38, 4, 18, 19, 20, 7, 36, 33, 21, 20, 22, 34, 7, 7, 13]),
        (12, 24, 1400, &[16, 17, 2, 38, 4, 18, 19, 20, 7, 36, 33, 21, 20, 22, 35, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 37, 33, 27, 5, 28, 10, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 37, 33, 27, 5, 28, 10, 34, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 37, 33, 27, 5, 28, 10, 35, 7, 7, 13]),
    ]);
}

#[test]
fn erasing_before_a_natural_wrap_preserves_interior_columns() {
    run(&[
        verbatim("ABCDEF", ""), // 0
        receive(b"\x1b[1;2H\x1b[K\x1b[2;1H", "!![[CUP:1;2]]!!!![[EL]]!!!![[CUP:2;1]]!!", ""), // 1
        verbatim("\r\n", "A   EF\r\n"), // 2
        Stop("", ""), // 3
        receive(["\x1bE", "a".repeat(400).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "a".repeat(400).as_str()].concat(), &format!("A   EF\r\n{}", "a".repeat(384))), // 4
        verbatim("\r\n", "aaaaaaaaaaaaaaaa\r\n"), // 5
    ], &[
        (4, 2, 100, &[0, 1, 2, 3]),
        (4, 2, 100, &[0, 1, 4, 5, 3]),
    ]);
}

#[test]
fn erasing_the_end_of_a_wrapped_line_removes_recording_padding() {
    run(&[
        verbatim("XabcdefgY", ""), // 0
        Resize(6, 2, ""), // 1
        receive(b"\x1b[1;2H\x1b[J", "!![[CUP:1;2]]!!!![[ED]]!!", ""), // 2
        verbatim("\r\n", "X\r\n"), // 3
        Stop("", ""), // 4
        receive(["\x1b[2;1H\x1bE", "a".repeat(600).as_str()].concat().as_bytes(), &["!![[CUP:2;1]]!!!![[ESC:\"E\"]]!!", "a".repeat(600).as_str()].concat(), &["X\r\n", "a".repeat(576).as_str()].concat()), // 5
        Stop("", "aaaaaaaaaaaaaaaaaaaaaaaa"), // 6
    ], &[
        (32, 2, 100, &[0, 1, 2, 3, 4]),
        (32, 2, 100, &[0, 1, 2, 5, 6]),
    ]);
}

#[test]
fn erasing_unused_margin_preserves_submitted_text_across_another_resize() {
    run(&[
        both_record("AAAAAAAAAAAABBBBBBBBBBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;12HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;12]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q           Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(4, 28, ""), // 5
        receive("\x1b[3;1HT\x1b[2;1H\u{feff}".as_bytes(), "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!\u{feff}", ""), // 6
        Resize(12, 24, ""), // 7
        CheckCutoff, // 8
        receive(b"\x1b[1;12H\x1b[X", "!![[CUP:1;12]]!!!![[ECH]]!!", ""), // 9
        Stop("", "\u{feff}    T\r\nZ"), // 10
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\u{feff}    T\r\nZ\r\n"), // 11
        Stop("", ""), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\u{feff}    T\r\nZ\r\n"), // 13
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\u{feff}    T\r\nZ\r\n"), // 14
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 15
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 16
        Pause("", "\u{feff}    T\r\nZ"), // 17
        Resume, // 18
    ], &[
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 8, 9, 5, 7, 8, 8, 10]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 8, 9, 5, 7, 11, 8, 8, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 8, 9, 5, 7, 13, 8, 8, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 14, 9, 5, 7, 8, 8, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 14, 9, 5, 7, 15, 8, 8, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 14, 9, 5, 7, 16, 8, 8, 12]),
        // These paths pause and resume after cutoff preflight.
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 8, 17, 18, 9, 5, 7, 8, 8, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 8, 17, 18, 9, 5, 7, 15, 8, 8, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 7, 8, 17, 18, 9, 5, 7, 16, 8, 8, 12]),
    ]);
}

#[test]
fn erasing_wrap_gaps_keeps_the_surviving_logical_columns() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ\x1b[2;2H\r\n\x1b[4;1HZ", "!![[CUP]]!!Q!![[CUP:2;2]]!!\r\n!![[CUP:4;1]]!!Z", &format!("Q{}Y\r\n", " ".repeat(79))), // 2
        Resize(40, 28, ""), // 3
        receive(b"\x1b[2;36H ", "!![[CUP:2;36]]!! ", ""), // 4
        receive(b"\x1b[3;1HX V", "!![[CUP:3;1]]!!X V", ""), // 5
        CheckCutoff, // 6
        receive(b"\x1b[2;37H\x1b[4X", "!![[CUP:2;37]]!!!![[ECH:4]]!!", ""), // 7
        receive(b"\x1b[3;2H\x1b[X", "!![[CUP:3;2]]!!!![[ECH]]!!", ""), // 8
        Resize(80, 24, ""), // 9
        Stop("", "     X V\r\nZ"), // 10
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "     X V\r\nZ\r\n"), // 11
        Stop("", ""), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "     X V\r\nZ\r\n"), // 13
        receive(b"\x1b[3;2HX", "!![[CUP:3;2]]!!X", ""), // 14
        receive(b"\x1b[2;36H\x1b[5X", "!![[CUP:2;36]]!!!![[ECH:5]]!!", ""), // 15
        receive(b"\x1b[3;2H\x1b[2X", "!![[CUP:3;2]]!!!![[ECH:2]]!!", ""), // 16
        Stop("", "Z"), // 17
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 18
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 19
        both_record(""), // 20
        receive(b"\x1b[2;35H\x1b[X", "!![[CUP:2;35]]!!!![[ECH]]!!", ""), // 21
        Stop("", " \r\nZ"), // 22
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", " \r\nZ\r\n"), // 23
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", " \r\nZ\r\n"), // 24
        receive(b"\x1b[1;75H\x1b[X", "!![[CUP:1;75]]!!!![[ECH]]!!", ""), // 25
        receive(b"\x1b[2;34HK\x1b[3;1HX", "!![[CUP:2;34]]!!K!![[CUP:3;1]]!!X", ""), // 26
        receive(b"\x1b[2;35H\x1b[6X", "!![[CUP:2;35]]!!!![[ECH:6]]!!", ""), // 27
        Stop("", "K      X\r\nZ"), // 28
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K      X\r\nZ\r\n"), // 29
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "K      X\r\nZ\r\n"), // 30
        receive(b"\x1b[1;75H\x1b[6X", "!![[CUP:1;75]]!!!![[ECH:6]]!!", ""), // 31
        Pause("", "     X V\r\nZ"), // 32
        Resume, // 33
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 34
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 35
        Pause("", "     X\r\nZ"), // 36
        Pause("", " \r\nZ"), // 37
        Pause("", "K      X\r\nZ"), // 38
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 6, 6, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 8, 7, 9, 6, 6, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 8, 7, 9, 11, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 8, 7, 9, 13, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 6, 6, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 15, 16, 9, 6, 6, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 15, 16, 9, 18, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 15, 16, 9, 19, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 16, 15, 9, 6, 6, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 16, 15, 9, 18, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 16, 15, 9, 19, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 15, 16, 9, 6, 6, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 15, 16, 9, 18, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 15, 16, 9, 19, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 21, 20, 9, 6, 6, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 21, 20, 9, 23, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 21, 20, 9, 24, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 20, 21, 9, 6, 6, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 20, 21, 9, 23, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 20, 21, 9, 24, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 9, 25, 6, 6, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 9, 25, 23, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 9, 25, 24, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 27, 20, 9, 6, 6, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 27, 20, 9, 29, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 27, 20, 9, 30, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 20, 27, 9, 6, 6, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 20, 27, 9, 29, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 20, 27, 9, 30, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 9, 31, 6, 6, 28]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 9, 31, 29, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 9, 31, 30, 6, 6, 12]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 7, 8, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 7, 8, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 7, 8, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 8, 7, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 8, 7, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 8, 7, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 7, 8, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 7, 8, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 32, 33, 7, 8, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 15, 16, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 15, 16, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 15, 16, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 16, 15, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 16, 15, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 16, 15, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 15, 16, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 15, 16, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 14, 6, 36, 33, 15, 16, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 21, 20, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 21, 20, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 21, 20, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 20, 21, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 20, 21, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 20, 21, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 9, 25, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 9, 25, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 20, 6, 37, 33, 9, 25, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 27, 20, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 27, 20, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 27, 20, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 20, 27, 9, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 20, 27, 9, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 20, 27, 9, 35, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 9, 31, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 9, 31, 34, 6, 6, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 26, 6, 38, 33, 9, 31, 35, 6, 6, 12]),
    ]);
}

#[test]
fn finalizing_a_wrapped_record_with_an_internal_gap_records_it_once() {
    run(&[
        both_record("AAA\r\nBBB\r\nCCC\r\n"), // 0
        receive(b"\x1b[1;3HAB\x1b[2;3HBC\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!AB!![[CUP:2;3]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(5, 24, ""), // 2
        receive(b"\x1b[1;5H\x1b[X", "!![[CUP:1;5]]!!!![[ECH]]!!", ""), // 3
        receive(b"\x1b[1;4H", "!![[CUP:1;4]]!!", ""), // 4
        verbatim("\n", "AC\n"), // 5
        CheckCutoff, // 6
        Stop("", ""), // 7
        receive(b"\x1b[2;1H", "!![[CUP:2;1]]!!", ""), // 8
    ], &[
        (3, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (3, 24, 100, &[0, 1, 2, 3, 8, 5, 6, 7]),
    ]);
}

#[test]
fn interior_survivors_keep_their_columns_when_an_erase_crosses_a_resize() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive(b"\x1b[2;32HJ\x1b[2;36H \x1b[2;39HK\x1b[3;1HY", "!![[CUP:2;32]]!!J!![[CUP:2;36]]!! !![[CUP:2;39]]!!K!![[CUP:3;1]]!!Y", ""), // 6
        CheckCutoff, // 7
        receive(b"\x1b[2;32H\x1b[X", "!![[CUP:2;32]]!!!![[ECH]]!!", ""), // 8
        receive(b"\x1b[2;33H\x1b[X", "!![[CUP:2;33]]!!!![[ECH]]!!", ""), // 9
        Resize(77, 26, ""), // 10
        receive(b"\x1b[1;74H\x1b[X", "!![[CUP:1;74]]!!!![[ECH]]!!", ""), // 11
        receive(b"\x1b[1;75H\x1b[X", "!![[CUP:1;75]]!!!![[ECH]]!!", ""), // 12
        receive(b"\x1b[1;76H\x1b[X", "!![[CUP:1;76]]!!!![[ECH]]!!", ""), // 13
        Resize(80, 24, ""), // 14
        Stop("", "K Y\r\nZ"), // 15
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K Y\r\nZ\r\n"), // 16
        Stop("", ""), // 17
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K Y\r\nZ\r\n"), // 18
        receive(b"\x1b[2;36H\x1b[X", "!![[CUP:2;36]]!!!![[ECH]]!!", ""), // 19
        receive(b"\x1b[2;35H\x1b[X", "!![[CUP:2;35]]!!!![[ECH]]!!", ""), // 20
        receive(b"\x1b[1;73H\x1b[X", "!![[CUP:1;73]]!!!![[ECH]]!!", ""), // 21
        receive(b"\x1b[1;72H\x1b[X", "!![[CUP:1;72]]!!!![[ECH]]!!", ""), // 22
        receive("\x1b[2;32HJ\x1b[2;36H \x1b[2;38HK\x1b[3;1H界".as_bytes(), "!![[CUP:2;32]]!!J!![[CUP:2;36]]!! !![[CUP:2;38]]!!K!![[CUP:3;1]]!!界", ""), // 23
        Resize(81, 26, ""), // 24
        Stop("", "K  界\r\nZ"), // 25
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K  界\r\nZ\r\n"), // 26
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K  界\r\nZ\r\n"), // 27
        Pause("", "J      K Y\r\nZ"), // 28
        Resume, // 29
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 30
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 31
        Pause("", "J     K  界\r\nZ"), // 32
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 18, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 19, 20, 10, 11, 21, 22, 14, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 19, 20, 10, 11, 21, 22, 14, 16, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 19, 20, 10, 11, 21, 22, 14, 18, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 8, 9, 24, 11, 12, 13, 14, 7, 7, 25]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 8, 9, 24, 11, 12, 13, 14, 26, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 8, 9, 24, 11, 12, 13, 14, 27, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 19, 20, 24, 11, 21, 22, 14, 7, 7, 25]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 19, 20, 24, 11, 21, 22, 14, 26, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 19, 20, 24, 11, 21, 22, 14, 27, 7, 7, 17]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 28, 29, 8, 9, 10, 11, 12, 13, 14, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 28, 29, 8, 9, 10, 11, 12, 13, 14, 30, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 28, 29, 8, 9, 10, 11, 12, 13, 14, 31, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 28, 29, 19, 20, 10, 11, 21, 22, 14, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 28, 29, 19, 20, 10, 11, 21, 22, 14, 30, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 28, 29, 19, 20, 10, 11, 21, 22, 14, 31, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 32, 29, 8, 9, 24, 11, 12, 13, 14, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 32, 29, 8, 9, 24, 11, 12, 13, 14, 30, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 32, 29, 8, 9, 24, 11, 12, 13, 14, 31, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 32, 29, 19, 20, 24, 11, 21, 22, 14, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 32, 29, 19, 20, 24, 11, 21, 22, 14, 30, 7, 7, 17]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 23, 7, 32, 29, 19, 20, 24, 11, 21, 22, 14, 31, 7, 7, 17]),
    ]);
}

#[test]
fn intermediate_width_edits_preserve_received_columns_and_record_endings() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;3HQR", "!![[CUP:1;3]]!!QR", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "QRY\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        both_record(""), // 5
        Resize(3, 28, ""), // 6
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 7
        Resize(4, 24, ""), // 8
        CheckCutoff, // 9
        Stop("", "Z"), // 10
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 11
        Stop("", ""), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 13
        receive(b"\x1b[1;3HQ ", "!![[CUP:1;3]]!!Q ", ""), // 14
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q Y\r\n"), // 15
        receive(b"\x1b[1;2HQ", "!![[CUP:1;2]]!!Q", ""), // 16
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "QY\r\n"), // 17
        receive(b"\x1b[1;2H\x1b[2@", "!![[CUP:1;2]]!!!![[ICH:2]]!!", ""), // 18
        receive(b"\x1b[H ", "!![[CUP]]!! ", ""), // 19
        Stop("", " \r\nZ"), // 20
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", " \r\nZ\r\n"), // 21
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", " \r\nZ\r\n"), // 22
        receive(b"\x1b[1;4HQ", "!![[CUP:1;4]]!!Q", ""), // 23
        receive(b"\x1b[1;2H\t", "!![[CUP:1;2]]!!\t", ""), // 24
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 25
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 26
        Resize(5, 24, ""), // 27
        receive(b"\x1b[1;3H\x1b[2X", "!![[CUP:1;3]]!!!![[ECH:2]]!!", ""), // 28
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 29
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 30
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 31
        receive(b"\x1b[1;40HQR", "!![[CUP:1;40]]!!QR", ""), // 32
        Resize(40, 28, ""), // 33
        receive(b"\x1b[1;40H\x1b[X", "!![[CUP:1;40]]!!!![[ECH]]!!", ""), // 34
        Resize(80, 24, ""), // 35
        receive(b"\x1b[1;40HQ ", "!![[CUP:1;40]]!!Q ", ""), // 36
        receive(b"\x1b[1;2H\x1b[39@", "!![[CUP:1;2]]!!!![[ICH:39]]!!", ""), // 37
        receive(b"\x1b[1;41HQ", "!![[CUP:1;41]]!!Q", ""), // 38
        receive("\x1b[1;2H界".as_bytes(), "!![[CUP:1;2]]!!界", ""), // 39
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(77))), // 40
        Resize(81, 24, ""), // 41
        Stop("", "Q      \r\nZ"), // 42
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Q      \r\nZ\r\n"), // 43
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Q      \r\nZ\r\n"), // 44
        receive(b"\x1b[1;78H\t", "!![[CUP:1;78]]!!\t", ""), // 45
        receive(b"\x1b[1;78H\x1b[@", "!![[CUP:1;78]]!!!![[ICH]]!!", ""), // 46
        receive(b"\x1b[1;79H\x1b[2X", "!![[CUP:1;79]]!!!![[ECH:2]]!!", ""), // 47
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 48
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("QR{}Y\r\n", " ".repeat(39))), // 49
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(40))), // 50
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q  Y\r\n"), // 51
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(78))), // 52
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(39))), // 53
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 13, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 14, 15, 4, 5, 6, 7, 8, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 14, 15, 4, 5, 6, 7, 8, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 14, 15, 4, 5, 6, 7, 8, 13, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 16, 51, 4, 18, 6, 19, 8, 9, 9, 20]),
        (4, 24, 100, &[0, 1, 16, 51, 4, 18, 6, 19, 8, 21, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 16, 51, 4, 18, 6, 19, 8, 22, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 23, 17, 4, 5, 6, 19, 8, 9, 9, 20]),
        (4, 24, 100, &[0, 1, 23, 17, 4, 5, 6, 19, 8, 21, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 23, 17, 4, 5, 6, 19, 8, 22, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 28, 8, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 28, 8, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 28, 8, 13, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 29, 8, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 29, 8, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 29, 8, 13, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 32, 49, 4, 5, 33, 34, 35, 9, 9, 10]),
        (80, 24, 100, &[30, 31, 32, 49, 4, 5, 33, 34, 35, 11, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 32, 49, 4, 5, 33, 34, 35, 13, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 36, 50, 4, 5, 33, 34, 35, 9, 9, 10]),
        (80, 24, 100, &[30, 31, 36, 50, 4, 5, 33, 34, 35, 11, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 36, 50, 4, 5, 33, 34, 35, 13, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 16, 52, 4, 37, 33, 19, 35, 9, 9, 20]),
        (80, 24, 100, &[30, 31, 16, 52, 4, 37, 33, 19, 35, 21, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 16, 52, 4, 37, 33, 19, 35, 22, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 38, 53, 4, 5, 33, 19, 35, 9, 9, 20]),
        (80, 24, 100, &[30, 31, 38, 53, 4, 5, 33, 19, 35, 21, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 38, 53, 4, 5, 33, 19, 35, 22, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 39, 40, 4, 24, 41, 16, 35, 9, 9, 42]),
        (80, 24, 100, &[30, 31, 39, 40, 4, 24, 41, 16, 35, 43, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 39, 40, 4, 24, 41, 16, 35, 44, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 45, 25, 4, 46, 41, 47, 35, 9, 9, 10]),
        (80, 24, 100, &[30, 31, 45, 25, 4, 46, 41, 47, 35, 11, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 45, 25, 4, 46, 41, 47, 35, 13, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 45, 25, 4, 46, 41, 48, 35, 9, 9, 10]),
        (80, 24, 100, &[30, 31, 45, 25, 4, 46, 41, 48, 35, 11, 9, 9, 12]),
        (80, 24, 100, &[30, 31, 45, 25, 4, 46, 41, 48, 35, 13, 9, 9, 12]),
    ]);
}

#[test]
fn inverse_cell_shifts_transport_the_recording_extent_through_reflow() {
    run(&[
        receive("AAAAZ\x1b[1;2H\x1b[K\x1b[2;1H\x1b[2K\u{feff}".as_bytes(), "AAAAZ!![[CUP:1;2]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[EL:2]]!!\u{feff}", ""), // 0
        Resize(3, 24, ""), // 1
        receive(b"\x1b[H\x1b[2@", "!![[CUP]]!!!![[ICH:2]]!!", ""), // 2
        Resize(4, 24, ""), // 3
        receive(b"\x1b[H\x1b[2P", "!![[CUP]]!!!![[DCH:2]]!!", ""), // 4
        CheckCutoff, // 5
        Stop("", "A   \u{feff}"), // 6
        receive(["A".repeat(80).as_str(), "Z\x1b[1;2H\x1b[K\x1b[2;1H\x1b[2K\u{feff}"].concat().as_bytes(), &["A".repeat(80).as_str(), "Z!![[CUP:1;2]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[EL:2]]!!\u{feff}"].concat(), ""), // 7
        Resize(79, 24, ""), // 8
        receive(b"\x1b[H\x1b[78@", "!![[CUP]]!!!![[ICH:78]]!!", ""), // 9
        Resize(80, 24, ""), // 10
        receive(b"\x1b[H\x1b[78P", "!![[CUP]]!!!![[DCH:78]]!!", ""), // 11
        Stop("", &["A", " ".repeat(79).as_str(), "\u{feff}"].concat()), // 12
        Pause("", "A   \u{feff}"), // 13
        Resume, // 14
        Stop("", ""), // 15
        Pause("", &format!("A{}\u{feff}", " ".repeat(79))), // 16
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 1, 4, 3, 5, 5, 6]),
        (4, 24, 100, &[0, 5, 1, 2, 3, 1, 4, 3, 5, 5, 6]),
        (80, 24, 100, &[7, 8, 9, 10, 8, 11, 10, 5, 5, 12]),
        (80, 24, 100, &[7, 5, 8, 9, 10, 8, 11, 10, 5, 5, 12]),
        // These paths pause and resume after cutoff preflight.
        (4, 24, 100, &[0, 5, 13, 14, 1, 2, 3, 1, 4, 3, 5, 5, 15]),
        (80, 24, 100, &[7, 5, 16, 14, 8, 9, 10, 8, 11, 10, 5, 5, 15]),
    ]);
}

#[test]
fn later_cells_and_reflow_keep_the_extent_of_each_split_edit() {
    run(&[
        both_record("AAAABBBBCCCC\r\n"), // 0
        receive(b"\x1b[HX\x1b[3;1H\x1b[L\x1b[1;2HY\x1b[2;1H\x1b[L\x1b[HA", "!![[CUP]]!!X!![[CUP:3;1]]!!!![[IL]]!!!![[CUP:1;2]]!!Y!![[CUP:2;1]]!!!![[IL]]!!!![[CUP]]!!A", ""), // 1
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "AY\r\n"), // 2
        CheckCutoff, // 3
        Stop("", ""), // 4
        both_record("AAAABBBBCCCCDDDD\r\n"), // 5
        receive(b"\x1b[3;1HX\x1b[3;1H\x1b[L\x1b[5;1HY\x1b[2;1H\x1b[L", "!![[CUP:3;1]]!!X!![[CUP:3;1]]!!!![[IL]]!!!![[CUP:5;1]]!!Y!![[CUP:2;1]]!!!![[IL]]!!", ""), // 6
        Resize(3, 24, ""), // 7
        Resize(4, 24, ""), // 8
        receive(b"\x1b[5;1HC", "!![[CUP:5;1]]!!C", ""), // 9
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "CY\r\n"), // 10
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "C".repeat(80).as_str(), "\r\n"].concat()), // 11
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "C".repeat(80).as_str(), "D".repeat(80).as_str(), "\r\n"].concat()), // 12
        Resize(79, 24, ""), // 13
        Resize(80, 24, ""), // 14
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 3, 4]),
        (4, 24, 100, &[5, 6, 7, 8, 9, 10, 3, 3, 4]),
        (80, 24, 100, &[11, 1, 2, 3, 3, 4]),
        (80, 24, 100, &[12, 6, 13, 14, 9, 10, 3, 3, 4]),
    ]);
}

#[test]
fn lf_finishes_the_wrap_without_reopening_the_neighbor() {
    run(&[
        receive(b"AAA\r\nBBB\r\nC\x1b[CX\r\n", "AAA\r\nBBB\r\nC!![[CUF]]!!X\r\n", "AAA\r\nBBB\r\nC X\r\n"), // 0
        receive(b"\x1b[1;3HAB\x1b[2;3HBC\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!AB!![[CUP:2;3]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(5, 100, ""), // 2
        receive(b"\x1b[1;4H!\x1b[H\n", "!![[CUP:1;4]]!!!!![[CUP]]!!\n", "A!\n"), // 3
        CheckCutoff, // 4
        receive(b"\x1b[2;1HZ\r\n", "!![[CUP:2;1]]!!Z\r\n", "Z\r\n"), // 5
        Stop("", ""), // 6
        receive(b"\x1b[H!\x1b[H\n", "!![[CUP]]!!!!![[CUP]]!!\n", "!AC\n"), // 7
        both_record("A\tZ\r\nBBBBBBBBB\r\nCCCCCCCCC\r\n"), // 8
        receive(b"\x1b[1;9HZB\x1b[2;9HBC\x1b[2;1H\x1b[M", "!![[CUP:1;9]]!!ZB!![[CUP:2;9]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 9
        Resize(13, 100, ""), // 10
        receive(b"\x1b[1;10H\n", "!![[CUP:1;10]]!!\n", "ZC\n"), // 11
    ], &[
        (3, 100, 100, &[0, 1, 2, 3, 4, 5, 4, 6]),
        (3, 100, 100, &[0, 1, 2, 7, 4, 4, 6]),
        (9, 100, 100, &[8, 9, 10, 11, 4, 5, 4, 6]),
    ]);
}

#[test]
fn lf_breaks_the_scope_at_the_cursor_and_resize_omits_recorded_padding() {
    run(&[
        both_record("AAA\r\nBBB\r\n"), // 0
        both_record("CCC\r\n"), // 1
        receive(b"\x1b[1;3HAB\x1b[2;3HBC\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!AB!![[CUP:2;3]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 2
        Resize(5, 100, ""), // 3
        receive(b"\x1b[1;4H\n", "!![[CUP:1;4]]!!\n", "AC\n"), // 4
        CheckCutoff, // 5
        receive(b"\x1b[2;1HZ\r\n", "!![[CUP:2;1]]!!Z\r\n", "Z\r\n"), // 6
        Stop("", ""), // 7
        receive(b"C\x1b[CX\r\n", "C!![[CUF]]!!X\r\n", "C X\r\n"), // 8
        Resize(2, 100, ""), // 9
        receive(b"\x1b[1;4H!", "!![[CUP:1;4]]!!", ""), // 10
        SplitReceive(b"\x1b[1;4H\n", "!", "", "!![[CUP:1;4]]!!\n", "A!\n"), // 11
        receive(b"A\x1b[CZ\r\nBBB\r\nCCC\r\n", "A!![[CUF]]!!Z\r\nBBB\r\nCCC\r\n", "A Z\r\nBBB\r\nCCC\r\n"), // 12
        receive(b"\x1b[1;3HZB\x1b[2;3HBC\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!ZB!![[CUP:2;3]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 13
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 14
        Stop("", "C"), // 15
        Resume, // 16
        Pause("", "C"), // 17
    ], &[
        (3, 100, 100, &[0, 1, 2, 3, 4, 5, 6, 5, 7]),
        (3, 100, 100, &[0, 8, 2, 3, 4, 5, 9, 5, 7]),
        (3, 100, 100, &[0, 8, 2, 3, 10, 11, 5, 9, 5, 7]),
        (3, 100, 100, &[12, 13, 3, 14, 5, 9, 5, 15]),
        // These paths pause and resume after cutoff preflight.
        (3, 100, 100, &[12, 13, 3, 14, 5, 17, 16, 9, 5, 7]),
    ]);
}

#[test]
fn lf_inside_a_reflowed_cursor_gap_does_not_reopen_the_recorded_prefix() {
    run(&[
        receive(b"AB\x1b[4CC", "AB!![[CUF:4]]!!C", ""), // 0
        Resize(3, 24, ""), // 1
        receive(b"\x1b[2;1H\n", "!![[CUP:2;1]]!!\n", "AB    C\n"), // 2
        CheckCutoff, // 3
        Stop("", ""), // 4
        receive("AB\u{feff}\x1b[4CC".as_bytes(), "AB\u{feff}!![[CUF:4]]!!C", ""), // 5
        receive(b"\x1b[2;1H\n", "!![[CUP:2;1]]!!\n", "AB\u{feff}    C\n"), // 6
        verbatim("AB    C", ""), // 7
        receive(b"\x1b[2;1H\n", "!![[CUP:2;1]]!!\n", "AB    C\n"), // 8
    ], &[
        (8, 24, 100, &[0, 1, 2, 3, 3, 4]),
        (8, 24, 100, &[5, 1, 6, 3, 3, 4]),
        (8, 24, 100, &[7, 1, 8, 3, 3, 4]),
    ]);
}

#[test]
fn narrowing_preserves_a_revision_when_a_received_space_crosses_the_wrap() {
    run(&[
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 0
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(82, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        receive(b"\x1b[2;82HQ ", "!![[CUP:2;82]]!!Q ", ""), // 4
        CheckCutoff, // 5
        Stop("", "Q "), // 6
        Resize(45, 24, ""), // 7
        receive(b"\x1b[2;82HQZ", "!![[CUP:2;82]]!!QZ", ""), // 8
        Stop("", "QZ"), // 9
    ], &[
        (80, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (80, 24, 100, &[0, 1, 2, 3, 4, 7, 5, 5, 6]),
        (80, 24, 100, &[0, 1, 2, 3, 8, 5, 5, 9]),
        (80, 24, 100, &[0, 1, 2, 3, 8, 7, 5, 5, 9]),
    ]);
}

#[test]
fn newline_on_a_wrapped_row_finalizes_its_surviving_continuation() {
    run(&[
        verbatim("ABCDEF", ""), // 0
        receive(b"\x1b[1;1HZ\r\n", "!![[CUP:1;1]]!!Z\r\n", "ZBCDEF\r\n"), // 1
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", ""), // 2
        Stop("", ""), // 3
        both_record("ABCDEF\r\n"), // 4
        receive(b"\x1b[1;1HZ\r\n", "!![[CUP:1;1]]!!Z\r\n", "Z\r\n"), // 5
    ], &[
        (4, 6, 100, &[0, 1, 2, 3]),
        (4, 6, 100, &[4, 5, 2, 3]),
    ]);
}

#[test]
fn overwriting_a_submitted_line_while_it_stays_wrapped_records_the_suffix() {
    run(&[
        verbatim("abc\tXY", ""), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "abc\tXY"), // 1
        Resize(6, 2, ""), // 2
        receive(b"\x1b[1;5HZ\x1b[2;1H", "!![[CUP:1;5]]!!Z!![[CUP:2;1]]!!", ""), // 3
        verbatim("\r\n", "Z\r\n"), // 4
        Stop("", ""), // 5
        receive(["\x1bE", "a".repeat(600).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "a".repeat(600).as_str()].concat(), &["Z\r\n", "a".repeat(576).as_str()].concat()), // 6
        verbatim("\r\n", "aaaaaaaaaaaaaaaaaaaaaaaa\r\n"), // 7
    ], &[
        (32, 2, 100, &[0, 1, 2, 3, 4, 5]),
        (32, 2, 100, &[0, 1, 2, 3, 6, 7, 5]),
    ]);
}

#[test]
fn overwriting_a_submitted_wrapped_line_records_the_surviving_suffix() {
    run(&[
        verbatim("abc\tXY", ""), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "abc\tXY"), // 1
        Resize(6, 2, ""), // 2
        receive(b"\x1b[1;5HZ", "!![[CUP:1;5]]!!Z", ""), // 3
        Resize(32, 2, ""), // 4
        verbatim("\r\n", "Z\r\n"), // 5
        Stop("", ""), // 6
        receive(["\x1bE", "a".repeat(3200).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "a".repeat(3200).as_str()].concat(), &["Z\r\n", "a".repeat(3104).as_str()].concat()), // 7
        Stop("", &"a".repeat(96)), // 8
        Resize(12, 2, ""), // 9
    ], &[
        (32, 2, 100, &[0, 1, 2, 3, 4, 5, 6]),
        (32, 2, 100, &[0, 1, 2, 3, 4, 7, 8]),
        (32, 2, 100, &[0, 1, 9, 3, 4, 5, 6]),
        (32, 2, 100, &[0, 1, 9, 3, 4, 7, 8]),
        (32, 2, 100, &[0, 1, 3, 5, 6]),
        (32, 2, 100, &[0, 1, 3, 7, 8]),
    ]);
}

#[test]
fn pending_inserted_row_splits_survive_restoration_order_and_width_changes() {
    run(&[
        receive(b"A\x1b[CZBBB\r\n", "A!![[CUF]]!!ZBBB\r\n", "A ZBBB\r\n"), // 0
        receive(b"\x1b[1;2HZ!\x1b[2;1H?\x1b[2;1H\x1b[L", "!![[CUP:1;2]]!!Z!!![[CUP:2;1]]!!?!![[CUP:2;1]]!!!![[IL]]!!", ""), // 1
        receive(b"\x1b[3;1HB\x1b[1;2H\x1b[@", "!![[CUP:3;1]]!!B!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 2
        receive(b"\x1b[2;1HZ\r\n", "!![[CUP:2;1]]!!Z\r\n", "Z\r\nZ\r\nB\r\n"), // 3
        Stop("", ""), // 4
        receive(b"\x1b[1;2H\x1b[@\x1b[3;1HB", "!![[CUP:1;2]]!!!![[ICH]]!!!![[CUP:3;1]]!!B", ""), // 5
        both_record("AA界B\r\n"), // 6
        receive(b"\x1b[1;3H!\x1b[2;1H\x1b[L", "!![[CUP:1;3]]!!!!![[CUP:2;1]]!!!![[IL]]!!", ""), // 7
        Resize(4, 24, ""), // 8
        Resize(3, 24, ""), // 9
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 10
        receive(b"\x1b[2;1Hq\r\n", "!![[CUP:2;1]]!!q\r\n", "q\r\n"), // 11
        CheckCutoff, // 12
    ], &[
        (3, 24, 100, &[0, 1, 2, 3, 4]),
        (3, 24, 100, &[0, 1, 5, 3, 4]),
        (3, 24, 100, &[6, 7, 8, 9, 10, 11, 12, 4]),
    ]);
}

#[test]
fn projected_continuations_keep_their_spacing_after_repeated_width_changes() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ\x1b[2;2H\r\n\x1b[4;1HZ", "!![[CUP]]!!Q!![[CUP:2;2]]!!\r\n!![[CUP:4;1]]!!Z", &format!("Q{}Y\r\n", " ".repeat(79))), // 2
        Resize(40, 28, ""), // 3
        receive("\x1b[2;1H界\x1b[2;1H\t\u{feff}".as_bytes(), "!![[CUP:2;1]]!!界!![[CUP:2;1]]!!\t\u{feff}", ""), // 4
        Resize(80, 24, ""), // 5
        Resize(81, 28, ""), // 6
        receive(b"\x1b[1;79H\x1b[1K\x1b[1;80H\x1b[X", "!![[CUP:1;79]]!!!![[EL:1]]!!!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 7
        CheckCutoff, // 8
        Stop("", "Z"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 12
        receive("\x1b[1;40H界".as_bytes(), "!![[CUP:1;40]]!!界", ""), // 13
        Resize(79, 28, ""), // 14
        receive(b"\x1b[H\x1b[2K", "!![[CUP]]!!!![[EL:2]]!!", ""), // 15
        Stop("", "界\r\nZ"), // 16
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 17
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "界\r\nZ\r\n"), // 18
        receive("\x1b[2;1H\t\x1b[1;40H‎".as_bytes(), "!![[CUP:2;1]]!!\t!![[CUP:1;40]]!!‎", ""), // 19
        Stop("", "\t\r\nZ"), // 20
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\t\r\nZ\r\n"), // 21
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\t\r\nZ\r\n"), // 22
        receive(b"\x1b[2;1HT\x1b[2;1H\t", "!![[CUP:2;1]]!!T!![[CUP:2;1]]!!\t", ""), // 23
        receive(b"\x1b[1;80HT", "!![[CUP:1;80]]!!T", ""), // 24
        Stop("", &["T", " ".repeat(38).as_str(), "T\r\nZ"].concat()), // 25
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &["T", " ".repeat(38).as_str(), "T\r\nZ\r\n"].concat()), // 26
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &["T", " ".repeat(38).as_str(), "T\r\nZ\r\n"].concat()), // 27
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 5, 7, 8, 8, 9]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 5, 7, 10, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 5, 7, 12, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 13, 14, 3, 15, 5, 8, 8, 16]),
        (80, 24, 1400, &[0, 1, 2, 3, 13, 14, 3, 15, 5, 17, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 13, 14, 3, 15, 5, 18, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 19, 14, 3, 15, 5, 8, 8, 20]),
        (80, 24, 1400, &[0, 1, 2, 3, 19, 14, 3, 15, 5, 21, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 19, 14, 3, 15, 5, 22, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 23, 5, 14, 5, 24, 8, 8, 25]),
        (80, 24, 1400, &[0, 1, 2, 3, 23, 5, 14, 5, 24, 26, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 23, 5, 14, 5, 24, 27, 8, 8, 11]),
    ]);
}

#[test]
fn recording_after_cell_edits_in_and_after_a_narrow_wrap() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(3, 28, ""), // 5
        receive(b"\x1b[2;1HT\x1b[2;1H\x1b[X", "!![[CUP:2;1]]!!T!![[CUP:2;1]]!!!![[ECH]]!!", ""), // 6
        Resize(4, 24, ""), // 7
        both_record(""), // 8
        CheckCutoff, // 9
        Stop("", "Z"), // 10
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 11
        Stop("", ""), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 13
        receive(b"\x1b[1;1HQR", "!![[CUP:1;1]]!!QR", ""), // 14
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "QR  Y\r\n"), // 15
        receive(b"\x1b[H\x1b[P", "!![[CUP]]!!!![[DCH]]!!", ""), // 16
        receive(b"\x1b[1;2H\t ", "!![[CUP:1;2]]!!\t ", ""), // 17
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 18
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 19
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 20
        receive(b"\x1b[1;2H\tQ", "!![[CUP:1;2]]!!\tQ", ""), // 21
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\tQY\r\n"), // 22
        receive(b"\x1b[1;3H\x1b[2X", "!![[CUP:1;3]]!!!![[ECH:2]]!!", ""), // 23
        Resize(2, 28, ""), // 24
        receive(b"\x1b[2;2HT", "!![[CUP:2;2]]!!T", ""), // 25
        Stop("", "T\r\nZ"), // 26
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 27
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 28
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 29
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 30
        Resize(40, 28, ""), // 31
        Resize(80, 24, ""), // 32
        receive(b"\x1b[1;78H\t ", "!![[CUP:1;78]]!!\t ", ""), // 33
        Resize(79, 28, ""), // 34
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 35
        receive(b"\x1b[1;78H\tQ", "!![[CUP:1;78]]!!\tQ", ""), // 36
        receive(b"\x1b[1;79H\x1b[2X", "!![[CUP:1;79]]!!!![[ECH:2]]!!", ""), // 37
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 38
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("QR{}Y\r\n", " ".repeat(78))), // 39
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 13, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 14, 15, 4, 5, 16, 7, 8, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 14, 15, 4, 5, 16, 7, 8, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 14, 15, 4, 5, 16, 7, 8, 13, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 17, 18, 4, 19, 5, 8, 7, 20, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 17, 18, 4, 19, 5, 8, 7, 20, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 17, 18, 4, 19, 5, 8, 7, 20, 13, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 21, 22, 4, 19, 5, 8, 7, 23, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 21, 22, 4, 19, 5, 8, 7, 23, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 21, 22, 4, 19, 5, 8, 7, 23, 13, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 24, 25, 7, 8, 9, 9, 26]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 24, 25, 7, 8, 27, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 24, 25, 7, 8, 28, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 2, 38, 4, 31, 6, 32, 8, 9, 9, 10]),
        (80, 24, 100, &[29, 30, 2, 38, 4, 31, 6, 32, 8, 11, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 2, 38, 4, 31, 6, 32, 8, 13, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 14, 39, 4, 31, 16, 32, 8, 9, 9, 10]),
        (80, 24, 100, &[29, 30, 14, 39, 4, 31, 16, 32, 8, 11, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 14, 39, 4, 31, 16, 32, 8, 13, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 33, 18, 4, 19, 34, 8, 32, 35, 9, 9, 10]),
        (80, 24, 100, &[29, 30, 33, 18, 4, 19, 34, 8, 32, 35, 11, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 33, 18, 4, 19, 34, 8, 32, 35, 13, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 36, 22, 4, 19, 34, 8, 32, 37, 9, 9, 10]),
        (80, 24, 100, &[29, 30, 36, 22, 4, 19, 34, 8, 32, 37, 11, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 36, 22, 4, 19, 34, 8, 32, 37, 13, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 2, 38, 4, 31, 25, 32, 8, 9, 9, 26]),
        (80, 24, 100, &[29, 30, 2, 38, 4, 31, 25, 32, 8, 27, 9, 9, 12]),
        (80, 24, 100, &[29, 30, 2, 38, 4, 31, 25, 32, 8, 28, 9, 9, 12]),
    ]);
}

#[test]
fn recording_distinguishes_interior_erases_from_projected_wrap_padding() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(2, 28, ""), // 5
        receive(b"\x1b[2;1HTSU", "!![[CUP:2;1]]!!TSU", ""), // 6
        Resize(4, 28, ""), // 7
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 8
        Resize(4, 24, ""), // 9
        CheckCutoff, // 10
        Stop("", "T U\r\nZ"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T U\r\nZ\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T U\r\nZ\r\n"), // 14
        receive("\x1b[2;1H界".as_bytes(), "!![[CUP:2;1]]!!界", ""), // 15
        Stop("", "Z"), // 16
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 17
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 18
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 19
        Resize(5, 28, ""), // 20
        both_record(""), // 21
        Stop("", "T\r\nZ"), // 22
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 23
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 24
        receive("\x1b[1;2H界 ".as_bytes(), "!![[CUP:1;2]]!!界 ", ""), // 25
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界 Y\r\n"), // 26
        Resize(3, 28, ""), // 27
        receive(b"\x1b[1;1H\x1b[2P", "!![[CUP:1;1]]!!!![[DCH:2]]!!", ""), // 28
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 29
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 30
        Resize(40, 28, ""), // 31
        Resize(42, 28, ""), // 32
        receive(b"\x1b[1;42H\x1b[X", "!![[CUP:1;42]]!!!![[ECH]]!!", ""), // 33
        Resize(80, 24, ""), // 34
        Stop("", "T U\r\nZ"), // 35
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T U\r\nZ\r\n"), // 36
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T U\r\nZ\r\n"), // 37
        Resize(78, 28, ""), // 38
        Resize(80, 28, ""), // 39
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 40
        Resize(81, 28, ""), // 41
        receive("\x1b[1;39H界 ".as_bytes(), "!![[CUP:1;39]]!!界 ", ""), // 42
        receive(b"\x1b[1;38H\x1b[2P", "!![[CUP:1;38]]!!!![[DCH:2]]!!", ""), // 43
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 44
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(40))), // 45
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 14, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 15, 7, 8, 9, 10, 10, 16]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 15, 7, 8, 9, 17, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 15, 7, 8, 9, 18, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 19, 20, 21, 9, 10, 10, 22]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 19, 20, 21, 9, 23, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 19, 20, 21, 9, 24, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 25, 26, 4, 27, 28, 9, 10, 10, 16]),
        (4, 24, 100, &[0, 1, 25, 26, 4, 27, 28, 9, 17, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 25, 26, 4, 27, 28, 9, 18, 10, 10, 13]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 31, 6, 32, 33, 34, 10, 10, 35]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 31, 6, 32, 33, 34, 36, 10, 10, 13]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 31, 6, 32, 33, 34, 37, 10, 10, 13]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 38, 15, 39, 40, 34, 10, 10, 16]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 38, 15, 39, 40, 34, 17, 10, 10, 13]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 38, 15, 39, 40, 34, 18, 10, 10, 13]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 31, 19, 41, 21, 34, 10, 10, 22]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 31, 19, 41, 21, 34, 23, 10, 10, 13]),
        (80, 24, 100, &[29, 30, 2, 44, 4, 31, 19, 41, 21, 34, 24, 10, 10, 13]),
        (80, 24, 100, &[29, 30, 42, 45, 4, 31, 43, 34, 10, 10, 16]),
        (80, 24, 100, &[29, 30, 42, 45, 4, 31, 43, 34, 17, 10, 10, 13]),
        (80, 24, 100, &[29, 30, 42, 45, 4, 31, 43, 34, 18, 10, 10, 13]),
    ]);
}

#[test]
fn recording_keeps_blank_provenance_when_erasing_reflowed_cells() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive("\x1b[1;1HQ界".as_bytes(), "!![[CUP:1;1]]!!Q界", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q界 Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(3, 28, ""), // 5
        receive(b"\x1b[1;2H ", "!![[CUP:1;2]]!! ", ""), // 6
        Resize(4, 24, ""), // 7
        CheckCutoff, // 8
        Stop("", " \r\nZ"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", " \r\nZ\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", " \r\nZ\r\n"), // 12
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 13
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 14
        receive(b"\x1b[1;2H\x1b[P", "!![[CUP:1;2]]!!!![[DCH]]!!", ""), // 15
        Stop("", "Z"), // 16
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 17
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 18
        Resize(2, 28, ""), // 19
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 20
        Resize(5, 28, ""), // 21
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 22
        receive(b"\x1b[2;1HTS", "!![[CUP:2;1]]!!TS", ""), // 23
        Stop("", "S\r\nZ"), // 24
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "S\r\nZ\r\n"), // 25
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "S\r\nZ\r\n"), // 26
        receive(b"\x1b[1;1H\t", "!![[CUP:1;1]]!!\t", ""), // 27
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 28
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 29
        receive(b"\x1b[1;3H\x1b[2X", "!![[CUP:1;3]]!!!![[ECH:2]]!!", ""), // 30
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 31
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 32
        Resize(40, 28, ""), // 33
        Resize(80, 24, ""), // 34
        Resize(81, 28, ""), // 35
        receive(b"\x1b[1;41H\x1b[X", "!![[CUP:1;41]]!!!![[ECH]]!!", ""), // 36
        Resize(41, 28, ""), // 37
        receive(b"\x1b[1;77H\t", "!![[CUP:1;77]]!!\t", ""), // 38
        Resize(79, 28, ""), // 39
        receive(b"\x1b[1;79H\x1b[2X", "!![[CUP:1;79]]!!!![[ECH:2]]!!", ""), // 40
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q界{}Y\r\n", " ".repeat(77))), // 41
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 42
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 8, 8, 16]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 17, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 18, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 19, 20, 21, 22, 7, 8, 8, 16]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 19, 20, 21, 22, 7, 17, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 19, 20, 21, 22, 7, 18, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 19, 23, 5, 22, 7, 8, 8, 24]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 19, 23, 5, 22, 7, 25, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 19, 23, 5, 22, 7, 26, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 27, 28, 4, 29, 5, 7, 30, 8, 8, 16]),
        (4, 24, 100, &[0, 1, 27, 28, 4, 29, 5, 7, 30, 17, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 27, 28, 4, 29, 5, 7, 30, 18, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 2, 41, 4, 33, 6, 34, 8, 8, 9]),
        (80, 24, 100, &[31, 32, 2, 41, 4, 33, 6, 34, 10, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 2, 41, 4, 33, 6, 34, 12, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 15, 34, 8, 8, 16]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 15, 34, 17, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 15, 34, 18, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 20, 35, 36, 34, 8, 8, 16]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 20, 35, 36, 34, 17, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 20, 35, 36, 34, 18, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 23, 37, 36, 34, 8, 8, 24]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 23, 37, 36, 34, 25, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 13, 42, 4, 33, 23, 37, 36, 34, 26, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 38, 28, 4, 29, 39, 34, 40, 8, 8, 16]),
        (80, 24, 100, &[31, 32, 38, 28, 4, 29, 39, 34, 40, 17, 8, 8, 11]),
        (80, 24, 100, &[31, 32, 38, 28, 4, 29, 39, 34, 40, 18, 8, 8, 11]),
    ]);
}

#[test]
fn recording_keeps_covered_text_when_reflow_projects_a_gap() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(2, 28, ""), // 5
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 6
        Resize(4, 28, ""), // 7
        Resize(3, 28, ""), // 8
        Resize(4, 24, ""), // 9
        CheckCutoff, // 10
        Resize(5, 28, ""), // 11
        Stop("", "T\r\nZ"), // 12
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 13
        Stop("", ""), // 14
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 15
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 16
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 17
        Resize(40, 28, ""), // 18
        receive("\x1b[2;1H界".as_bytes(), "!![[CUP:2;1]]!!界", ""), // 19
        Resize(41, 28, ""), // 20
        Resize(80, 24, ""), // 21
        Resize(81, 28, ""), // 22
        Stop("", "界\r\nZ"), // 23
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 24
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "界\r\nZ\r\n"), // 25
        Pause("", "T\r\nZ"), // 26
        Resume, // 27
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 28
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 29
        Pause("", "界\r\nZ"), // 30
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 31
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 9, 10, 10, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 9, 13, 10, 10, 14]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 9, 15, 10, 10, 14]),
        (80, 24, 100, &[16, 17, 2, 31, 4, 18, 19, 20, 18, 21, 10, 22, 21, 10, 10, 23]),
        (80, 24, 100, &[16, 17, 2, 31, 4, 18, 19, 20, 18, 21, 10, 22, 21, 24, 10, 10, 14]),
        (80, 24, 100, &[16, 17, 2, 31, 4, 18, 19, 20, 18, 21, 10, 22, 21, 25, 10, 10, 14]),
        // These paths pause and resume after cutoff preflight.
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 26, 27, 11, 9, 10, 10, 14]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 26, 27, 11, 9, 28, 10, 10, 14]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 26, 27, 11, 9, 29, 10, 10, 14]),
        (80, 24, 100, &[16, 17, 2, 31, 4, 18, 19, 20, 18, 21, 10, 30, 27, 22, 21, 10, 10, 14]),
        (80, 24, 100, &[16, 17, 2, 31, 4, 18, 19, 20, 18, 21, 10, 30, 27, 22, 21, 28, 10, 10, 14]),
        (80, 24, 100, &[16, 17, 2, 31, 4, 18, 19, 20, 18, 21, 10, 30, 27, 22, 21, 29, 10, 10, 14]),
    ]);
}

#[test]
fn recording_keeps_pending_wraps_through_width_round_trips() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(2, 28, ""), // 5
        receive("\x1b[2;1HT界".as_bytes(), "!![[CUP:2;1]]!!T界", ""), // 6
        Resize(4, 28, ""), // 7
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 8
        Resize(4, 24, ""), // 9
        both_record(""), // 10
        CheckCutoff, // 11
        Stop("", "T界\r\nZ"), // 12
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T界\r\nZ\r\n"), // 13
        Stop("", ""), // 14
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T界\r\nZ\r\n"), // 15
        receive("\x1b[1;2H界 ".as_bytes(), "!![[CUP:1;2]]!!界 ", ""), // 16
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界 Y\r\n"), // 17
        Resize(3, 28, ""), // 18
        receive(b"\x1b[1;2H\x1b[2P", "!![[CUP:1;2]]!!!![[DCH:2]]!!", ""), // 19
        Stop("", "Z"), // 20
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 21
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 22
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 23
        Stop("", "T\r\nZ"), // 24
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 25
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 26
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!", ""), // 27
        Resize(5, 24, ""), // 28
        receive(b"\x1b[1;4HXY", "!![[CUP:1;4]]!!XY", ""), // 29
        receive(b"\x1b[1;1H", "!![[CUP:1;1]]!!", ""), // 30
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "XY\r\n"), // 31
        receive(b"\x1b[1;2H\x1b[3X", "!![[CUP:1;2]]!!!![[ECH:3]]!!", ""), // 32
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 33
        receive(b"\x1b[1;1H\x1b[2P", "!![[CUP:1;1]]!!!![[DCH:2]]!!", ""), // 34
        receive(b"\x1b[1;1H\t", "!![[CUP:1;1]]!!\t", ""), // 35
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 36
        receive(b"\x1b[1;3H\x1b[@", "!![[CUP:1;3]]!!!![[ICH]]!!", ""), // 37
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 38
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 39
        Resize(40, 28, ""), // 40
        receive("\x1b[2;39HT界".as_bytes(), "!![[CUP:2;39]]!!T界", ""), // 41
        Resize(80, 28, ""), // 42
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 43
        Resize(80, 24, ""), // 44
        receive("\x1b[1;39H界 ".as_bytes(), "!![[CUP:1;39]]!!界 ", ""), // 45
        receive(b"\x1b[1;39H\x1b[2P", "!![[CUP:1;39]]!!!![[DCH:2]]!!", ""), // 46
        Resize(42, 28, ""), // 47
        Resize(81, 24, ""), // 48
        receive(b"\x1b[1;80HXY", "!![[CUP:1;80]]!!XY", ""), // 49
        receive(b"\x1b[1;78H\x1b[3X", "!![[CUP:1;78]]!!!![[ECH:3]]!!", ""), // 50
        receive(b"\x1b[1;38H\x1b[2P", "!![[CUP:1;38]]!!!![[DCH:2]]!!", ""), // 51
        receive(b"\x1b[1;77H\t", "!![[CUP:1;77]]!!\t", ""), // 52
        receive(b"\x1b[1;79H\x1b[@", "!![[CUP:1;79]]!!!![[ICH]]!!", ""), // 53
        Resize(79, 28, ""), // 54
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 55
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(40))), // 56
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 11, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 13, 11, 11, 14]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 11, 11, 14]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 18, 19, 9, 10, 11, 11, 20]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 18, 19, 9, 10, 21, 11, 11, 14]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 18, 19, 9, 10, 22, 11, 11, 14]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 23, 7, 10, 9, 10, 11, 11, 24]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 23, 7, 10, 9, 10, 25, 11, 11, 14]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 23, 7, 10, 9, 10, 26, 11, 11, 14]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 30, 31, 4, 32, 11, 11, 20]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 30, 31, 4, 32, 21, 11, 11, 14]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 30, 31, 4, 32, 22, 11, 11, 14]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 2, 3, 4, 23, 11, 11, 24]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 2, 3, 4, 23, 25, 11, 11, 14]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 2, 3, 4, 23, 26, 11, 11, 14]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 16, 17, 4, 34, 11, 11, 20]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 16, 17, 4, 34, 21, 11, 11, 14]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 16, 17, 4, 34, 22, 11, 11, 14]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 35, 36, 4, 37, 18, 10, 9, 32, 11, 11, 20]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 35, 36, 4, 37, 18, 10, 9, 32, 21, 11, 11, 14]),
        (4, 24, 100, &[0, 27, 28, 9, 29, 33, 35, 36, 4, 37, 18, 10, 9, 32, 22, 11, 11, 14]),
        (80, 24, 100, &[38, 39, 2, 55, 4, 40, 41, 42, 43, 44, 10, 11, 11, 12]),
        (80, 24, 100, &[38, 39, 2, 55, 4, 40, 41, 42, 43, 44, 10, 13, 11, 11, 14]),
        (80, 24, 100, &[38, 39, 2, 55, 4, 40, 41, 42, 43, 44, 10, 15, 11, 11, 14]),
        (80, 24, 100, &[38, 39, 45, 56, 4, 40, 46, 44, 10, 11, 11, 20]),
        (80, 24, 100, &[38, 39, 45, 56, 4, 40, 46, 44, 10, 21, 11, 11, 14]),
        (80, 24, 100, &[38, 39, 45, 56, 4, 40, 46, 44, 10, 22, 11, 11, 14]),
        (80, 24, 100, &[38, 39, 2, 55, 4, 40, 23, 47, 10, 44, 10, 11, 11, 24]),
        (80, 24, 100, &[38, 39, 2, 55, 4, 40, 23, 47, 10, 44, 10, 25, 11, 11, 14]),
        (80, 24, 100, &[38, 39, 2, 55, 4, 40, 23, 47, 10, 44, 10, 26, 11, 11, 14]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 30, 31, 4, 50, 11, 11, 20]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 30, 31, 4, 50, 21, 11, 11, 14]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 30, 31, 4, 50, 22, 11, 11, 14]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 2, 55, 4, 23, 11, 11, 24]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 2, 55, 4, 23, 25, 11, 11, 14]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 2, 55, 4, 23, 26, 11, 11, 14]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 45, 56, 4, 51, 11, 11, 20]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 45, 56, 4, 51, 21, 11, 11, 14]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 45, 56, 4, 51, 22, 11, 11, 14]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 52, 36, 4, 53, 54, 10, 44, 50, 11, 11, 20]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 52, 36, 4, 53, 54, 10, 44, 50, 21, 11, 11, 14]),
        (80, 24, 100, &[38, 27, 48, 44, 49, 33, 52, 36, 4, 53, 54, 10, 44, 50, 22, 11, 11, 14]),
    ]);
}

#[test]
fn recording_keeps_spelling_and_endings_after_resized_wrap_edits() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(2, 28, ""), // 5
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 6
        Resize(3, 28, ""), // 7
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 8
        Resize(4, 24, ""), // 9
        CheckCutoff, // 10
        Stop("", "Z"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 14
        receive("\x1b[1;1HQ界".as_bytes(), "!![[CUP:1;1]]!!Q界", ""), // 15
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q界 Y\r\n"), // 16
        receive(b"\x1b[2;1H ", "!![[CUP:2;1]]!! ", ""), // 17
        Stop("", " \r\nZ"), // 18
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", " \r\nZ\r\n"), // 19
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", " \r\nZ\r\n"), // 20
        receive(b"\x1b[1;2HQ\t ", "!![[CUP:1;2]]!!Q\t ", ""), // 21
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q\t Y\r\n"), // 22
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 23
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 24
        receive("\x1b[1;1H界".as_bytes(), "!![[CUP:1;1]]!!界", ""), // 25
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界  Y\r\n"), // 26
        receive(b"\x1b[H\x1b[P", "!![[CUP]]!!!![[DCH]]!!", ""), // 27
        receive(b"\x1b[1;1HQ\t", "!![[CUP:1;1]]!!Q\t", ""), // 28
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q\t Y\r\n"), // 29
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 30
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 31
        Resize(40, 28, ""), // 32
        Resize(41, 28, ""), // 33
        receive(b"\x1b[1;41H\x1b[X", "!![[CUP:1;41]]!!!![[ECH]]!!", ""), // 34
        Resize(80, 24, ""), // 35
        receive("\x1b[1;39HQ界".as_bytes(), "!![[CUP:1;39]]!!Q界", ""), // 36
        receive(b"\x1b[1;78HQ\t ", "!![[CUP:1;78]]!!Q\t ", ""), // 37
        Resize(79, 28, ""), // 38
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 39
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 40
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q界{}Y\r\n", " ".repeat(39))), // 41
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(78))), // 42
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q\t{}Y\r\n", " ".repeat(72))), // 43
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 14, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 17, 9, 10, 10, 18]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 17, 9, 19, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 17, 9, 20, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 21, 22, 4, 23, 7, 9, 24, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 21, 22, 4, 23, 7, 9, 24, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 21, 22, 4, 23, 7, 9, 24, 14, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 25, 26, 4, 23, 7, 27, 9, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 25, 26, 4, 23, 7, 27, 9, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 25, 26, 4, 23, 7, 27, 9, 14, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 28, 29, 4, 23, 7, 9, 24, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 28, 29, 4, 23, 7, 9, 24, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 28, 29, 4, 23, 7, 9, 24, 14, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 2, 40, 4, 32, 6, 33, 34, 35, 10, 10, 11]),
        (80, 24, 100, &[30, 31, 2, 40, 4, 32, 6, 33, 34, 35, 12, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 2, 40, 4, 32, 6, 33, 34, 35, 14, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 36, 41, 4, 32, 17, 35, 10, 10, 18]),
        (80, 24, 100, &[30, 31, 36, 41, 4, 32, 17, 35, 19, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 36, 41, 4, 32, 17, 35, 20, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 37, 22, 4, 23, 38, 35, 39, 10, 10, 11]),
        (80, 24, 100, &[30, 31, 37, 22, 4, 23, 38, 35, 39, 12, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 37, 22, 4, 23, 38, 35, 39, 14, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 25, 42, 4, 23, 32, 27, 35, 10, 10, 11]),
        (80, 24, 100, &[30, 31, 25, 42, 4, 23, 32, 27, 35, 12, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 25, 42, 4, 23, 32, 27, 35, 14, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 28, 43, 4, 23, 38, 35, 39, 10, 10, 11]),
        (80, 24, 100, &[30, 31, 28, 43, 4, 23, 38, 35, 39, 12, 10, 10, 13]),
        (80, 24, 100, &[30, 31, 28, 43, 4, 23, 38, 35, 39, 14, 10, 10, 13]),
    ]);
}

#[test]
fn recording_preserves_body_and_line_endings_through_intermediate_widths() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(2, 28, ""), // 5
        receive("\x1b[2;1H界\x1b[1;2H界".as_bytes(), "!![[CUP:2;1]]!!界!![[CUP:1;2]]!!界", ""), // 6
        Resize(4, 24, ""), // 7
        CheckCutoff, // 8
        Stop("", "界\r\nZ"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "界\r\nZ\r\n"), // 12
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 13
        Resize(5, 24, ""), // 14
        Stop("", "T\r\nZ"), // 15
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 16
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "T\r\nZ\r\n"), // 17
        Resize(5, 28, ""), // 18
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 19
        both_record("AAAAAAAABBBBBBBB\r\n"), // 20
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;8HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;8]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 21
        Resize(4, 28, ""), // 22
        receive("\x1b[2;1H界\x1b[1;4H界".as_bytes(), "!![[CUP:2;1]]!!界!![[CUP:1;4]]!!界", ""), // 23
        Resize(8, 24, ""), // 24
        Resize(9, 24, ""), // 25
        Resize(9, 28, ""), // 26
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 27
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 28
        Resize(40, 28, ""), // 29
        receive("\x1b[2;1H界\x1b[1;40H界".as_bytes(), "!![[CUP:2;1]]!!界!![[CUP:1;40]]!!界", ""), // 30
        Resize(80, 24, ""), // 31
        Resize(81, 24, ""), // 32
        Resize(81, 28, ""), // 33
        receive("\x1b[2;1H界".as_bytes(), "!![[CUP:2;1]]!!界", ""), // 34
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "界\r\nZ\r\n"), // 35
        receive("\x1b[2;1HT\x1b[2;39H\u{feff}".as_bytes(), "!![[CUP:2;1]]!!T!![[CUP:2;39]]!!\u{feff}", ""), // 36
        Resize(41, 28, ""), // 37
        Stop("", &["T", " ".repeat(37).as_str(), "\u{feff}\r\nZ"].concat()), // 38
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &["T", " ".repeat(37).as_str(), "\u{feff}\r\nZ\r\n"].concat()), // 39
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &["T", " ".repeat(37).as_str(), "\u{feff}\r\nZ\r\n"].concat()), // 40
        receive("\x1b[2;1HT\x1b[2;40H\u{feff}".as_bytes(), "!![[CUP:2;1]]!!T!![[CUP:2;40]]!!\u{feff}", ""), // 41
        Resize(79, 28, ""), // 42
        Stop("", &["T", " ".repeat(38).as_str(), "\u{feff}\r\nZ"].concat()), // 43
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &["T", " ".repeat(38).as_str(), "\u{feff}\r\nZ\r\n"].concat()), // 44
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &["T", " ".repeat(38).as_str(), "\u{feff}\r\nZ\r\n"].concat()), // 45
        Pause("", "T\r\nZ"), // 46
        Resume, // 47
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 48
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 49
        Pause("", "界\r\nZ"), // 50
        Pause("", &["T", " ".repeat(38).as_str(), "\u{feff}\r\nZ"].concat()), // 51
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 52
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q       Y\r\n"), // 53
    ], &[
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 6, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 6, 7, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 6, 7, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 14, 8, 8, 15]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 14, 16, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 14, 17, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 8, 5, 18, 7, 8, 8, 15]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 8, 5, 18, 7, 16, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 8, 5, 18, 7, 19, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 23, 24, 8, 8, 9]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 23, 24, 10, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 23, 24, 12, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 25, 8, 8, 15]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 25, 16, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 25, 17, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 8, 22, 26, 24, 8, 8, 15]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 8, 22, 26, 24, 16, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 8, 22, 26, 24, 19, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 30, 31, 8, 8, 9]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 30, 31, 10, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 30, 31, 12, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 32, 8, 8, 15]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 32, 16, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 32, 17, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 8, 29, 33, 31, 8, 8, 15]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 8, 29, 33, 31, 16, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 8, 29, 33, 31, 19, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 32, 8, 8, 9]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 32, 10, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 32, 12, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 8, 29, 33, 31, 8, 8, 9]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 8, 29, 33, 31, 10, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 8, 29, 33, 31, 35, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 36, 31, 37, 31, 8, 8, 38]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 36, 31, 37, 31, 39, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 36, 31, 37, 31, 40, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 41, 31, 8, 42, 31, 8, 8, 43]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 41, 31, 8, 42, 31, 44, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 41, 31, 8, 42, 31, 45, 8, 8, 11]),
        // These paths pause and resume after cutoff preflight.
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 8, 46, 47, 5, 18, 7, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 8, 46, 47, 5, 18, 7, 48, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 52, 4, 5, 13, 7, 8, 46, 47, 5, 18, 7, 49, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 8, 46, 47, 22, 26, 24, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 8, 46, 47, 22, 26, 24, 48, 8, 8, 11]),
        (8, 24, 100, &[20, 21, 2, 53, 4, 22, 13, 24, 8, 46, 47, 22, 26, 24, 49, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 8, 46, 47, 29, 33, 31, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 8, 46, 47, 29, 33, 31, 48, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 13, 31, 8, 46, 47, 29, 33, 31, 49, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 8, 50, 47, 29, 33, 31, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 8, 50, 47, 29, 33, 31, 48, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 34, 31, 8, 50, 47, 29, 33, 31, 49, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 41, 31, 8, 51, 47, 42, 31, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 41, 31, 8, 51, 47, 42, 31, 48, 8, 8, 11]),
        (80, 24, 100, &[27, 28, 2, 3, 4, 29, 41, 31, 8, 51, 47, 42, 31, 49, 8, 8, 11]),
    ]);
}

#[test]
fn recording_preserves_cell_edit_scope_at_intermediate_widths() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1H", "!![[CUP:1;1]]!!", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(2, 28, ""), // 5
        receive(b"\x1b[2;1HT ", "!![[CUP:2;1]]!!T ", ""), // 6
        Resize(4, 28, ""), // 7
        receive(b"\x1b[1;2H\x1b[3P", "!![[CUP:1;2]]!!!![[DCH:3]]!!", ""), // 8
        Resize(4, 24, ""), // 9
        CheckCutoff, // 10
        Stop("", "Z"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 14
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 15
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 16
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 17
        Resize(5, 28, ""), // 18
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 19
        Stop("", "T\r\nZ"), // 20
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 21
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 22
        receive(b"\x1b[2;1HTS", "!![[CUP:2;1]]!!TS", ""), // 23
        receive(b"\x1b[1;1H\t", "!![[CUP:1;1]]!!\t", ""), // 24
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 25
        receive(b"\x1b[1;3H\x1b[@", "!![[CUP:1;3]]!!!![[ICH]]!!", ""), // 26
        Resize(3, 28, ""), // 27
        both_record(""), // 28
        receive(b"\x1b[1;2H\x1b[3X", "!![[CUP:1;2]]!!!![[ECH:3]]!!", ""), // 29
        receive("\x1b[1;2H界 ".as_bytes(), "!![[CUP:1;2]]!!界 ", ""), // 30
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界 Y\r\n"), // 31
        receive(b"\x1b[1;1H\x1b[P", "!![[CUP:1;1]]!!!![[DCH]]!!", ""), // 32
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 33
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 34
        Resize(78, 28, ""), // 35
        Resize(80, 28, ""), // 36
        receive(b"\x1b[1;78H\x1b[3P", "!![[CUP:1;78]]!!!![[DCH:3]]!!", ""), // 37
        Resize(80, 24, ""), // 38
        Resize(40, 28, ""), // 39
        Resize(81, 28, ""), // 40
        receive(b"\x1b[1;42H\x1b[X", "!![[CUP:1;42]]!!!![[ECH]]!!", ""), // 41
        Resize(42, 28, ""), // 42
        receive(b"\x1b[1;77H\t", "!![[CUP:1;77]]!!\t", ""), // 43
        receive(b"\x1b[1;79H\x1b[@", "!![[CUP:1;79]]!!!![[ICH]]!!", ""), // 44
        Resize(79, 28, ""), // 45
        receive(b"\x1b[1;78H\x1b[3X", "!![[CUP:1;78]]!!!![[ECH:3]]!!", ""), // 46
        receive("\x1b[1;39H界 ".as_bytes(), "!![[CUP:1;39]]!!界 ", ""), // 47
        receive(b"\x1b[1;38H\x1b[P", "!![[CUP:1;38]]!!!![[DCH]]!!", ""), // 48
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 49
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(40))), // 50
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 14, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 17, 18, 19, 9, 10, 10, 20]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 17, 18, 19, 9, 21, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 17, 18, 19, 9, 22, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 23, 7, 19, 9, 10, 10, 20]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 23, 7, 19, 9, 21, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 15, 16, 4, 5, 23, 7, 19, 9, 22, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 28, 9, 29, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 28, 9, 29, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 27, 28, 9, 29, 14, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 30, 31, 4, 27, 32, 9, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 30, 31, 4, 27, 32, 9, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 30, 31, 4, 27, 32, 9, 14, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 2, 3, 4, 35, 6, 36, 37, 38, 10, 10, 11]),
        (80, 24, 100, &[33, 34, 2, 3, 4, 35, 6, 36, 37, 38, 12, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 2, 3, 4, 35, 6, 36, 37, 38, 14, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 15, 49, 4, 39, 17, 40, 41, 38, 10, 10, 20]),
        (80, 24, 100, &[33, 34, 15, 49, 4, 39, 17, 40, 41, 38, 21, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 15, 49, 4, 39, 17, 40, 41, 38, 22, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 15, 49, 4, 39, 23, 42, 41, 38, 10, 10, 20]),
        (80, 24, 100, &[33, 34, 15, 49, 4, 39, 23, 42, 41, 38, 21, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 15, 49, 4, 39, 23, 42, 41, 38, 22, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 43, 25, 4, 44, 45, 28, 38, 46, 10, 10, 11]),
        (80, 24, 100, &[33, 34, 43, 25, 4, 44, 45, 28, 38, 46, 12, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 43, 25, 4, 44, 45, 28, 38, 46, 14, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 47, 50, 4, 39, 48, 38, 10, 10, 11]),
        (80, 24, 100, &[33, 34, 47, 50, 4, 39, 48, 38, 12, 10, 10, 13]),
        (80, 24, 100, &[33, 34, 47, 50, 4, 39, 48, 38, 14, 10, 10, 13]),
    ]);
}

#[test]
fn recording_preserves_gaps_around_surviving_cells_after_reflow() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(2, 28, ""), // 5
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 6
        Resize(4, 28, ""), // 7
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 8
        Resize(4, 24, ""), // 9
        CheckCutoff, // 10
        Stop("", "T\r\nZ"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 14
        receive(b"\x1b[2;1HTS", "!![[CUP:2;1]]!!TS", ""), // 15
        Resize(3, 28, ""), // 16
        receive(b"\x1b[2;1H\x1b[X", "!![[CUP:2;1]]!!!![[ECH]]!!", ""), // 17
        receive("\x1b[1;1H界".as_bytes(), "!![[CUP:1;1]]!!界", ""), // 18
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界  Y\r\n"), // 19
        receive(b"\x1b[H ", "!![[CUP]]!! ", ""), // 20
        Stop("", " \r\nZ"), // 21
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", " \r\nZ\r\n"), // 22
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", " \r\nZ\r\n"), // 23
        receive(b"\x1b[1;1H\t", "!![[CUP:1;1]]!!\t", ""), // 24
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 25
        receive(b"\x1b[1;3H\x1b[@", "!![[CUP:1;3]]!!!![[ICH]]!!", ""), // 26
        Stop("", "Z"), // 27
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 28
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 29
        receive(b"\x1b[2;1HT ", "!![[CUP:2;1]]!!T ", ""), // 30
        receive(b"\x1b[1;2H\x1b[P", "!![[CUP:1;2]]!!!![[DCH]]!!", ""), // 31
        Stop("", "T  \r\nZ"), // 32
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T  \r\nZ\r\n"), // 33
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T  \r\nZ\r\n"), // 34
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 35
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 36
        Resize(40, 28, ""), // 37
        Resize(80, 28, ""), // 38
        receive(b"\x1b[1;42H\x1b[X", "!![[CUP:1;42]]!!!![[ECH]]!!", ""), // 39
        Resize(80, 24, ""), // 40
        Resize(41, 28, ""), // 41
        receive(b"\x1b[1;77H\t", "!![[CUP:1;77]]!!\t", ""), // 42
        receive(b"\x1b[1;79H\x1b[@", "!![[CUP:1;79]]!!!![[ICH]]!!", ""), // 43
        Resize(79, 28, ""), // 44
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 45
        receive(b"\x1b[1;40H\x1b[P", "!![[CUP:1;40]]!!!![[DCH]]!!", ""), // 46
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 47
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(78))), // 48
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 14, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 15, 16, 17, 9, 10, 10, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 15, 16, 17, 9, 12, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 15, 16, 17, 9, 14, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 16, 20, 9, 10, 10, 21]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 16, 20, 9, 22, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 16, 20, 9, 23, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 16, 9, 8, 10, 10, 27]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 16, 9, 8, 28, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 24, 25, 4, 26, 16, 9, 8, 29, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 30, 16, 31, 9, 10, 10, 32]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 30, 16, 31, 9, 33, 10, 10, 13]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 30, 16, 31, 9, 34, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 6, 38, 39, 40, 10, 10, 11]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 6, 38, 39, 40, 12, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 6, 38, 39, 40, 14, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 15, 41, 17, 40, 10, 10, 11]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 15, 41, 17, 40, 12, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 15, 41, 17, 40, 14, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 18, 48, 4, 37, 20, 40, 10, 10, 21]),
        (80, 24, 100, &[35, 36, 18, 48, 4, 37, 20, 40, 22, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 18, 48, 4, 37, 20, 40, 23, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 42, 25, 4, 43, 44, 40, 45, 10, 10, 27]),
        (80, 24, 100, &[35, 36, 42, 25, 4, 43, 44, 40, 45, 28, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 42, 25, 4, 43, 44, 40, 45, 29, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 30, 41, 46, 40, 10, 10, 32]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 30, 41, 46, 40, 33, 10, 10, 13]),
        (80, 24, 100, &[35, 36, 2, 47, 4, 37, 30, 41, 46, 40, 34, 10, 10, 13]),
    ]);
}

#[test]
fn recording_preserves_wrap_columns_across_shrink_and_expand() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;1HQ", "!![[CUP:1;1]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q   Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(2, 28, ""), // 5
        receive("\x1b[2;1HT界".as_bytes(), "!![[CUP:2;1]]!!T界", ""), // 6
        Resize(4, 24, ""), // 7
        both_record(""), // 8
        CheckCutoff, // 9
        Stop("", "T界\r\nZ"), // 10
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T界\r\nZ\r\n"), // 11
        Stop("", ""), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T界\r\nZ\r\n"), // 13
        receive("\x1b[2;2H界".as_bytes(), "!![[CUP:2;2]]!!界", ""), // 14
        Stop("", "界\r\nZ"), // 15
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 16
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "界\r\nZ\r\n"), // 17
        receive("\x1b[1;1H界  ".as_bytes(), "!![[CUP:1;1]]!!界  ", ""), // 18
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界  Y\r\n"), // 19
        Resize(3, 28, ""), // 20
        receive(b"\x1b[1;1H\x1b[P", "!![[CUP:1;1]]!!!![[DCH]]!!", ""), // 21
        Stop("", "Z"), // 22
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 23
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 24
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!", ""), // 25
        Resize(3, 24, ""), // 26
        receive(b"\x1b[1;4HXY", "!![[CUP:1;4]]!!XY", ""), // 27
        receive(b"\x1b[1;1H", "!![[CUP:1;1]]!!", ""), // 28
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "XY\r\n"), // 29
        receive(b"\x1b[1;2H\x1b[3X", "!![[CUP:1;2]]!!!![[ECH:3]]!!", ""), // 30
        receive(b"\x1b[1;2H\x1b[@", "!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 31
        receive(b"\x1b[2;1HT", "!![[CUP:2;1]]!!T", ""), // 32
        Stop("", "T\r\nZ"), // 33
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 34
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 35
        receive("\x1b[1;2H界 ".as_bytes(), "!![[CUP:1;2]]!!界 ", ""), // 36
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界 Y\r\n"), // 37
        receive(b"\x1b[1;1H\x1b[2P", "!![[CUP:1;1]]!!!![[DCH:2]]!!", ""), // 38
        receive(b"\x1b[1;1H\t", "!![[CUP:1;1]]!!\t", ""), // 39
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 40
        receive(b"\x1b[1;3H\x1b[@", "!![[CUP:1;3]]!!!![[ICH]]!!", ""), // 41
        Resize(4, 28, ""), // 42
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 43
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 44
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 45
        Resize(40, 28, ""), // 46
        receive("\x1b[2;39HT界".as_bytes(), "!![[CUP:2;39]]!!T界", ""), // 47
        Resize(80, 24, ""), // 48
        receive("\x1b[2;40H界".as_bytes(), "!![[CUP:2;40]]!!界", ""), // 49
        receive("\x1b[1;38H界  ".as_bytes(), "!![[CUP:1;38]]!!界  ", ""), // 50
        receive(b"\x1b[1;38H\x1b[P", "!![[CUP:1;38]]!!!![[DCH]]!!", ""), // 51
        Resize(79, 24, ""), // 52
        receive(b"\x1b[1;80HXY", "!![[CUP:1;80]]!!XY", ""), // 53
        receive(b"\x1b[1;78H\x1b[3X", "!![[CUP:1;78]]!!!![[ECH:3]]!!", ""), // 54
        receive("\x1b[1;39H界 ".as_bytes(), "!![[CUP:1;39]]!!界 ", ""), // 55
        receive(b"\x1b[1;38H\x1b[2P", "!![[CUP:1;38]]!!!![[DCH:2]]!!", ""), // 56
        receive(b"\x1b[1;77H\t", "!![[CUP:1;77]]!!\t", ""), // 57
        receive(b"\x1b[1;79H\x1b[@", "!![[CUP:1;79]]!!!![[ICH]]!!", ""), // 58
        Resize(79, 28, ""), // 59
        Resize(80, 28, ""), // 60
        receive(b"\x1b[1;42H\x1b[X", "!![[CUP:1;42]]!!!![[ECH]]!!", ""), // 61
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 62
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(41))), // 63
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(40))), // 64
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 13, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 14, 7, 8, 9, 9, 15]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 14, 7, 8, 16, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 14, 7, 8, 17, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 20, 21, 7, 8, 9, 9, 22]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 20, 21, 7, 8, 23, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 20, 21, 7, 8, 24, 9, 9, 12]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 28, 29, 4, 30, 9, 9, 22]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 28, 29, 4, 30, 23, 9, 9, 12]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 28, 29, 4, 30, 24, 9, 9, 12]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 2, 3, 4, 32, 9, 9, 33]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 2, 3, 4, 32, 34, 9, 9, 12]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 2, 3, 4, 32, 35, 9, 9, 12]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 36, 37, 4, 38, 9, 9, 22]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 36, 37, 4, 38, 23, 9, 9, 12]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 36, 37, 4, 38, 24, 9, 9, 12]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 39, 40, 4, 41, 20, 8, 7, 30, 9, 9, 22]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 39, 40, 4, 41, 20, 8, 7, 30, 23, 9, 9, 12]),
        (4, 24, 100, &[0, 25, 26, 7, 27, 31, 39, 40, 4, 41, 20, 8, 7, 30, 24, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 32, 42, 5, 7, 8, 9, 9, 33]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 32, 42, 5, 7, 8, 34, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 32, 42, 5, 7, 8, 35, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 32, 42, 5, 7, 43, 9, 9, 33]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 32, 42, 5, 7, 43, 34, 9, 9, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 32, 42, 5, 7, 43, 35, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 47, 48, 8, 9, 9, 10]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 47, 48, 8, 11, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 47, 48, 8, 13, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 49, 48, 8, 9, 9, 15]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 49, 48, 8, 16, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 49, 48, 8, 17, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 50, 63, 4, 46, 51, 48, 8, 9, 9, 22]),
        (80, 24, 100, &[44, 45, 50, 63, 4, 46, 51, 48, 8, 23, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 50, 63, 4, 46, 51, 48, 8, 24, 9, 9, 12]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 28, 29, 4, 54, 9, 9, 22]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 28, 29, 4, 54, 23, 9, 9, 12]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 28, 29, 4, 54, 24, 9, 9, 12]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 2, 62, 4, 32, 9, 9, 33]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 2, 62, 4, 32, 34, 9, 9, 12]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 2, 62, 4, 32, 35, 9, 9, 12]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 55, 64, 4, 56, 9, 9, 22]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 55, 64, 4, 56, 23, 9, 9, 12]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 55, 64, 4, 56, 24, 9, 9, 12]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 57, 40, 4, 58, 59, 8, 48, 54, 9, 9, 22]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 57, 40, 4, 58, 59, 8, 48, 54, 23, 9, 9, 12]),
        (80, 24, 100, &[44, 25, 52, 48, 53, 31, 57, 40, 4, 58, 59, 8, 48, 54, 24, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 32, 60, 46, 48, 8, 9, 9, 33]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 32, 60, 46, 48, 8, 34, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 32, 60, 46, 48, 8, 35, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 32, 60, 46, 48, 61, 9, 9, 33]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 32, 60, 46, 48, 61, 34, 9, 9, 12]),
        (80, 24, 100, &[44, 45, 2, 62, 4, 46, 32, 60, 46, 48, 61, 35, 9, 9, 12]),
    ]);
}

#[test]
fn reflow_after_a_wrap_space_and_an_edge_overwrite_keeps_both_ends() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        receive(b"\x1b[2;6HQ ", "!![[CUP:2;6]]!!Q ", ""), // 4
        Resize(4, 24, ""), // 5
        receive(b"\x1b[1;4HZZ", "!![[CUP:1;4]]!!ZZ", ""), // 6
        CheckCutoff, // 7
        Stop("", "ZZ    Q "), // 8
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "ZZ    Q \r\n"), // 9
        Stop("", ""), // 10
        Resize(5, 24, ""), // 11
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 12
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 13
        Resize(82, 24, ""), // 14
        receive(b"\x1b[2;82HQ ", "!![[CUP:2;82]]!!Q ", ""), // 15
        Resize(80, 24, ""), // 16
        receive(b"\x1b[1;80HZZ", "!![[CUP:1;80]]!!ZZ", ""), // 17
        Resize(81, 24, ""), // 18
        Stop("", &format!("ZZ{}Q ", " ".repeat(80))), // 19
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", &format!("ZZ{}Q \r\n", " ".repeat(80))), // 20
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 7, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 9, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 11, 7, 7, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 11, 9, 7, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 7, 7, 19]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 20, 7, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 18, 7, 7, 19]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 18, 20, 7, 10]),
    ]);
}

#[test]
fn reflow_after_deleting_the_start_of_an_edge_revision_keeps_its_tail() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        receive(b"\x1b[2;6HQ ", "!![[CUP:2;6]]!!Q ", ""), // 4
        Resize(4, 24, ""), // 5
        receive(b"\x1b[1;4HZZ\x1b[H\x1b[M", "!![[CUP:1;4]]!!ZZ!![[CUP]]!!!![[DL]]!!", ""), // 6
        CheckCutoff, // 7
        Stop("", "Z    Q "), // 8
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "Z    Q \r\n"), // 9
        Stop("", ""), // 10
        Resize(5, 24, ""), // 11
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 12
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 13
        Resize(82, 24, ""), // 14
        receive(b"\x1b[2;82HQ ", "!![[CUP:2;82]]!!Q ", ""), // 15
        Resize(80, 24, ""), // 16
        receive(b"\x1b[1;80HZZ\x1b[H\x1b[M", "!![[CUP:1;80]]!!ZZ!![[CUP]]!!!![[DL]]!!", ""), // 17
        Resize(81, 24, ""), // 18
        Stop("", &format!("Z{}Q ", " ".repeat(80))), // 19
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", &format!("Z{}Q \r\n", " ".repeat(80))), // 20
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 7, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 9, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 11, 7, 7, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 11, 9, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 11, 5, 7, 7, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 11, 5, 9, 7, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 7, 7, 19]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 20, 7, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 18, 7, 7, 19]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 18, 20, 7, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 18, 16, 7, 7, 19]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 16, 17, 18, 16, 20, 7, 10]),
    ]);
}

#[test]
fn reflow_after_erasing_a_detached_neighbor_keeps_the_submitted_prefix() {
    run_sequence(3, 10, 100, &[
        both_record("ABC\r\nDEFGHI\r\n"),
        receive(b"\x1b[1;3HCD", "!![[CUP:1;3]]!!CD", ""),
        Resize(4, 10, ""),
        receive(b"\x1b[2;1H\x1b[M", "!![[CUP:2;1]]!!!![[DL]]!!", ""),
        verbatim("\r\n", "CD\r\n"),
        receive(b"\x1b[2;1H\x1b[K", "!![[CUP:2;1]]!!!![[EL]]!!", ""),
        Resize(2, 10, ""),
        Resize(4, 10, ""),
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"),
        Stop("", ""),
    ]);
}

#[test]
fn reflow_after_erasing_and_deleting_by_an_edge_write_keeps_the_submitted_prefix() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        Resize(4, 24, ""), // 4
        receive(b"\x1b[1;4HZZ\x1b[2;1H\x1b[X\x1b[3;1H\x1b[M", "!![[CUP:1;4]]!!ZZ!![[CUP:2;1]]!!!![[ECH]]!!!![[CUP:3;1]]!!!![[DL]]!!", ""), // 5
        CheckCutoff, // 6
        Stop("", "Z"), // 7
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "Z\r\n"), // 8
        Stop("", ""), // 9
        Resize(5, 24, ""), // 10
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 11
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 12
        Resize(82, 24, ""), // 13
        Resize(80, 24, ""), // 14
        receive(b"\x1b[1;80HZZ\x1b[2;1H\x1b[X\x1b[3;1H\x1b[M", "!![[CUP:1;80]]!!ZZ!![[CUP:2;1]]!!!![[ECH]]!!!![[CUP:3;1]]!!!![[DL]]!!", ""), // 15
        Resize(81, 24, ""), // 16
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 8, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 8, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 4, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 4, 8, 6, 9]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 6, 6, 7]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 8, 6, 9]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 16, 6, 6, 7]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 16, 8, 6, 9]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 16, 14, 6, 6, 7]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 16, 14, 8, 6, 9]),
    ]);
}

#[test]
fn reflow_after_submission_preserves_covered_and_revised_columns() {
    run(&[
        both_record("AAAAAAAAAAAABBBBBBBBBBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;12HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;12]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q       Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(4, 28, ""), // 5
        receive("\x1b[3;4H\u{feff}".as_bytes(), "!![[CUP:3;4]]!!\u{feff}", ""), // 6
        Resize(12, 24, ""), // 7
        receive(b"\x1b[1;6H\x1b[7P", "!![[CUP:1;6]]!!!![[DCH:7]]!!", ""), // 8
        CheckCutoff, // 9
        Resize(5, 28, ""), // 10
        Stop("", "Z"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 14
        both_record("AAAAAAAABBBBBBBB\r\n"), // 15
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;8HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;8]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 16
        receive("\x1b[3;1HT\x1b[2;1H\u{feff}".as_bytes(), "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!\u{feff}", ""), // 17
        Resize(8, 24, ""), // 18
        receive(b"\x1b[1;5H\x1b[@", "!![[CUP:1;5]]!!!![[ICH]]!!", ""), // 19
        Resize(9, 28, ""), // 20
        Stop("", "\u{feff}   T\r\nZ"), // 21
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\u{feff}   T\r\nZ\r\n"), // 22
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\u{feff}   T\r\nZ\r\n"), // 23
        receive(b"\x1b[1;5H\x1b[P", "!![[CUP:1;5]]!!!![[DCH]]!!", ""), // 24
        Stop("", "T\r\nZ"), // 25
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 26
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 27
        receive(b"\x1b[3;1HT\x1b[2;1H ", "!![[CUP:3;1]]!!T!![[CUP:2;1]]!! ", ""), // 28
        receive(b"\x1b[H\x1b[X", "!![[CUP]]!!!![[ECH]]!!", ""), // 29
        Stop("", "    T\r\nZ"), // 30
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "    T\r\nZ\r\n"), // 31
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "    T\r\nZ\r\n"), // 32
        Resize(3, 28, ""), // 33
        receive(b"\x1b[3;3HT\x1b[2;1H\t\x1b[2;2H\x1b[P", "!![[CUP:3;3]]!!T!![[CUP:2;1]]!!\t!![[CUP:2;2]]!!!![[DCH]]!!", ""), // 34
        Resize(2, 28, ""), // 35
        Resize(6, 28, ""), // 36
        receive("\x1b[2;1H❤️\x1b[3;1H界".as_bytes(), "!![[CUP:2;1]]!!❤️!![[CUP:3;1]]!!界", ""), // 37
        Resize(13, 28, ""), // 38
        Stop("", "❤️    界\r\nZ"), // 39
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "❤️    界\r\nZ\r\n"), // 40
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "❤️    界\r\nZ\r\n"), // 41
        Pause("", "Z"), // 42
        Resume, // 43
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 44
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 45
        Pause("", "\u{feff}    T\r\nZ"), // 46
        Pause("", "    T\r\nZ"), // 47
        Pause("", "❤️    界\r\nZ"), // 48
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q           Y\r\n"), // 49
        Stop("", "     T\r\nZ"), // 50
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "     T\r\nZ\r\n"), // 51
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "     T\r\nZ\r\n"), // 52
        Pause("", "     T\r\nZ"), // 53
    ], &[
        (12, 24, 1400, &[0, 1, 2, 49, 4, 5, 6, 7, 8, 9, 10, 7, 9, 9, 11]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 5, 6, 7, 8, 9, 10, 7, 12, 9, 9, 13]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 5, 6, 7, 8, 9, 10, 7, 14, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 19, 20, 18, 9, 9, 21]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 19, 20, 18, 22, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 19, 20, 18, 23, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 24, 20, 18, 9, 9, 25]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 24, 20, 18, 26, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 24, 20, 18, 27, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 28, 18, 9, 29, 20, 18, 9, 9, 30]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 28, 18, 9, 29, 20, 18, 31, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 28, 18, 9, 29, 20, 18, 32, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 33, 34, 18, 9, 35, 18, 9, 9, 50]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 33, 34, 18, 9, 35, 18, 51, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 33, 34, 18, 9, 35, 18, 52, 9, 9, 13]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 36, 37, 7, 9, 38, 7, 9, 9, 39]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 36, 37, 7, 9, 38, 7, 40, 9, 9, 13]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 36, 37, 7, 9, 38, 7, 41, 9, 9, 13]),
        // These paths pause and resume after cutoff preflight.
        (12, 24, 1400, &[0, 1, 2, 49, 4, 5, 6, 7, 8, 9, 42, 43, 10, 7, 9, 9, 13]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 5, 6, 7, 8, 9, 42, 43, 10, 7, 44, 9, 9, 13]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 5, 6, 7, 8, 9, 42, 43, 10, 7, 45, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 46, 43, 19, 20, 18, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 46, 43, 19, 20, 18, 44, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 46, 43, 19, 20, 18, 45, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 46, 43, 24, 20, 18, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 46, 43, 24, 20, 18, 44, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 17, 18, 9, 46, 43, 24, 20, 18, 45, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 28, 18, 9, 47, 43, 29, 20, 18, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 28, 18, 9, 47, 43, 29, 20, 18, 44, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 5, 28, 18, 9, 47, 43, 29, 20, 18, 45, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 33, 34, 18, 9, 53, 43, 35, 18, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 33, 34, 18, 9, 53, 43, 35, 18, 44, 9, 9, 13]),
        (8, 24, 1400, &[15, 16, 2, 3, 4, 33, 34, 18, 9, 53, 43, 35, 18, 45, 9, 9, 13]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 36, 37, 7, 9, 48, 43, 38, 7, 9, 9, 13]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 36, 37, 7, 9, 48, 43, 38, 7, 44, 9, 9, 13]),
        (12, 24, 1400, &[0, 1, 2, 49, 4, 36, 37, 7, 9, 48, 43, 38, 7, 45, 9, 9, 13]),
    ]);
}

#[test]
fn reflow_does_not_change_which_spans_are_pending_after_edge_edits() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        Resize(4, 24, ""), // 4
        receive(b"\x1b[1;4HZZ\x1b[2;1H\x1b[X\x1b[3;1H\x1b[M\x1b[2;1H!", "!![[CUP:1;4]]!!ZZ!![[CUP:2;1]]!!!![[ECH]]!!!![[CUP:3;1]]!!!![[DL]]!!!![[CUP:2;1]]!!", ""), // 5
        SplitReceive(b"\x1b[2;1H\x1b[X", "!", "", "!![[CUP:2;1]]!!!![[ECH]]!!", ""), // 6
        CheckCutoff, // 7
        Stop("", "Z"), // 8
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "Z\r\n"), // 9
        Stop("", ""), // 10
        Resize(3, 24, ""), // 11
        receive(b"\x1b[2;6HQ \x1b[1;6HFF\x1b[1;1H\n", "!![[CUP:2;6]]!!Q !![[CUP:1;6]]!!FF!![[CUP:1;1]]!!\n", "FF    Q \n"), // 12
        receive(b"\x1b[H\x1b[M", "!![[CUP]]!!!![[DL]]!!", ""), // 13
        VisibleX, // 14
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 15
        Resize(5, 24, ""), // 16
        receive(b"\x1b[2;6HQ ", "!![[CUP:2;6]]!!Q ", ""), // 17
        receive(b"\x1b[1;4HZZ\x1b[H\x1b[M\x1b[H\x1b[P", "!![[CUP:1;4]]!!ZZ!![[CUP]]!!!![[DL]]!!!![[CUP]]!!!![[DCH]]!!", ""), // 18
        Stop("", "Q "), // 19
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "Q \r\n"), // 20
        Resize(2, 24, ""), // 21
        receive(b"\x1b[2;1H\x1b[K", "!![[CUP:2;1]]!!!![[EL]]!!", ""), // 22
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 23
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 24
        Resize(82, 24, ""), // 25
        Resize(80, 24, ""), // 26
        receive(b"\x1b[1;80HZZ\x1b[2;1H\x1b[X\x1b[3;1H\x1b[M\x1b[2;1H!", "!![[CUP:1;80]]!!ZZ!![[CUP:2;1]]!!!![[ECH]]!!!![[CUP:3;1]]!!!![[DL]]!!!![[CUP:2;1]]!!", ""), // 27
        Resize(79, 24, ""), // 28
        receive(b"\x1b[2;82HQ \x1b[1;82HFF\x1b[1;1H\n", "!![[CUP:2;82]]!!Q !![[CUP:1;82]]!!FF!![[CUP:1;1]]!!\n", &["FF", " ".repeat(80).as_str(), "Q \n"].concat()), // 29
        Resize(81, 24, ""), // 30
        receive(b"\x1b[2;82HQ ", "!![[CUP:2;82]]!!Q ", ""), // 31
        receive(b"\x1b[1;80HZZ\x1b[H\x1b[M\x1b[H\x1b[P", "!![[CUP:1;80]]!!ZZ!![[CUP]]!!!![[DL]]!!!![[CUP]]!!!![[DCH]]!!", ""), // 32
        Resize(40, 24, ""), // 33
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 7, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 9, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 11, 4, 6, 7, 7, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 11, 4, 6, 9, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 13, 14, 7, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 13, 14, 15, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 16, 2, 13, 14, 7, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 16, 2, 13, 14, 15, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 17, 4, 18, 14, 7, 7, 19]),
        (4, 24, 100, &[0, 1, 2, 3, 17, 4, 18, 14, 20, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 17, 4, 18, 21, 14, 7, 7, 19]),
        (4, 24, 100, &[0, 1, 2, 3, 17, 4, 18, 21, 14, 20, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 22, 14, 7, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 22, 14, 15, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 22, 4, 14, 7, 7, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 22, 4, 14, 15, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 26, 27, 6, 7, 7, 8]),
        (80, 24, 100, &[23, 24, 25, 3, 26, 27, 6, 9, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 26, 27, 28, 26, 6, 7, 7, 8]),
        (80, 24, 100, &[23, 24, 25, 3, 26, 27, 28, 26, 6, 9, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 29, 13, 14, 7, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 29, 13, 14, 15, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 29, 30, 25, 13, 14, 7, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 29, 30, 25, 13, 14, 15, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 31, 26, 32, 14, 7, 7, 19]),
        (80, 24, 100, &[23, 24, 25, 3, 31, 26, 32, 14, 20, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 31, 26, 32, 33, 14, 7, 7, 19]),
        (80, 24, 100, &[23, 24, 25, 3, 31, 26, 32, 33, 14, 20, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 29, 22, 14, 7, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 29, 22, 14, 15, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 29, 22, 26, 14, 7, 7, 10]),
        (80, 24, 100, &[23, 24, 25, 3, 29, 22, 26, 14, 15, 7, 10]),
    ]);
}

#[test]
fn reflow_does_not_extend_an_anchor_across_omitted_padding() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive("\x1b[2;36H \x1b[2;38HJ\x1b[2;39H\u{feff}K\x1b[3;1HY".as_bytes(), "!![[CUP:2;36]]!! !![[CUP:2;38]]!!J!![[CUP:2;39]]!!\u{feff}K!![[CUP:3;1]]!!Y", ""), // 6
        Resize(41, 28, ""), // 7
        receive(b"\x1b[2;36H\x1b[3X", "!![[CUP:2;36]]!!!![[ECH:3]]!!", ""), // 8
        Resize(80, 24, ""), // 9
        CheckCutoff, // 10
        Stop("", "\u{feff}K Y\r\nZ"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\u{feff}K Y\r\nZ\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\u{feff}K Y\r\nZ\r\n"), // 14
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\u{feff}K Y\r\nZ\r\n"), // 15
        receive(b"\x1b[2;36H\x1b[X", "!![[CUP:2;36]]!!!![[ECH]]!!", ""), // 16
        receive(b"\x1b[2;37H\x1b[X", "!![[CUP:2;37]]!!!![[ECH]]!!", ""), // 17
        receive(b"\x1b[2;38H\x1b[X", "!![[CUP:2;38]]!!!![[ECH]]!!", ""), // 18
        Pause("", "  J\u{feff}K Y\r\nZ"), // 19
        Resume, // 20
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 21
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 22
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 23
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 16, 17, 18, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 16, 17, 18, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 16, 17, 18, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 16, 17, 18, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 18, 17, 16, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 18, 17, 16, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 18, 17, 16, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 18, 17, 16, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 8, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 8, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 8, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 8, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 16, 17, 18, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 16, 17, 18, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 16, 17, 18, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 16, 17, 18, 9, 15, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 18, 17, 16, 9, 10, 10, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 18, 17, 16, 9, 12, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 18, 17, 16, 9, 14, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 7, 5, 18, 17, 16, 9, 15, 10, 10, 13]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 8, 9, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 8, 9, 21, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 8, 9, 22, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 8, 9, 23, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 16, 17, 18, 9, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 16, 17, 18, 9, 21, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 16, 17, 18, 9, 22, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 16, 17, 18, 9, 23, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 18, 17, 16, 9, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 18, 17, 16, 9, 21, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 18, 17, 16, 9, 22, 10, 10, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 10, 19, 20, 7, 5, 18, 17, 16, 9, 23, 10, 10, 13]),
    ]);
}

#[test]
fn reflow_does_not_reopen_a_body_already_submitted_by_lf() {
    run(&[
        verbatim("\r\nBBBB", "\r\n"), // 0
        Resize(6, 24, ""), // 1
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "BBBB\n"), // 2
        receive(b"\x1b[2;6HQ ", "!![[CUP:2;6]]!!Q ", ""), // 3
        Resize(4, 24, ""), // 4
        receive(b"\x1b[2;1H\x1b[M\x1b[1;3H!", "!![[CUP:2;1]]!!!![[DL]]!!!![[CUP:1;3]]!!", ""), // 5
        Resize(5, 24, ""), // 6
        CheckCutoff, // 7
        Stop("!![[FRG:hex=21]]!!", "!"), // 8
        Resize(2, 24, ""), // 9
        verbatim(&["\r\n", "B".repeat(80).as_str()].concat(), "\r\n"), // 10
        Resize(82, 24, ""), // 11
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", &["B".repeat(80).as_str(), "\n"].concat()), // 12
        receive(b"\x1b[2;82HQ ", "!![[CUP:2;82]]!!Q ", ""), // 13
        Resize(80, 24, ""), // 14
        receive(b"\x1b[2;1H\x1b[M\x1b[1;79H!", "!![[CUP:2;1]]!!!![[DL]]!!!![[CUP:1;79]]!!", ""), // 15
        Resize(81, 24, ""), // 16
        Resize(40, 24, ""), // 17
        Pause("!![[FRG:hex=21]]!!", "!"), // 18
        Resume, // 19
        Stop("", ""), // 20
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 7, 7, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 9, 6, 7, 7, 8]),
        (80, 24, 100, &[10, 11, 12, 13, 14, 15, 16, 7, 7, 7, 8]),
        (80, 24, 100, &[10, 11, 12, 13, 14, 15, 16, 7, 17, 16, 7, 7, 8]),
        // These paths pause and resume after cutoff preflight.
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 18, 19, 9, 6, 7, 7, 20]),
        (80, 24, 100, &[10, 11, 12, 13, 14, 15, 16, 7, 18, 19, 17, 16, 7, 7, 20]),
    ]);
}

#[test]
fn reflow_does_not_reopen_a_submitted_neighbor_after_an_edge_overwrite() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        receive(b"\x1b[2;6HQ \x1b[1;6HFF\x1b[H\n\x1b[1;6HZZ\x1b[3;1H\x1b[L", "!![[CUP:2;6]]!!Q !![[CUP:1;6]]!!FF!![[CUP]]!!\n!![[CUP:1;6]]!!ZZ!![[CUP:3;1]]!!!![[IL]]!!", "FF    Q \n"), // 4
        CheckCutoff, // 5
        Stop("", "ZZ"), // 6
        Resize(3, 24, ""), // 7
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 8
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 9
        Resize(82, 24, ""), // 10
        receive(b"\x1b[2;82HQ \x1b[1;82HFF\x1b[H\n\x1b[1;82HZZ\x1b[3;1H\x1b[L", "!![[CUP:2;82]]!!Q !![[CUP:1;82]]!!FF!![[CUP]]!!\n!![[CUP:1;82]]!!ZZ!![[CUP:3;1]]!!!![[IL]]!!", &["FF", " ".repeat(80).as_str(), "Q \n"].concat()), // 11
        Resize(41, 24, ""), // 12
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 7, 2, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 7, 5, 5, 6]),
        (80, 24, 100, &[8, 9, 10, 3, 11, 5, 5, 6]),
        (80, 24, 100, &[8, 9, 10, 3, 11, 12, 10, 5, 5, 6]),
        (80, 24, 100, &[8, 9, 10, 3, 11, 12, 5, 5, 6]),
    ]);
}

#[test]
fn reflow_does_not_turn_a_midline_capture_into_an_independent_line() {
    run(&[
        verbatim("ABC", ""), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "ABC"), // 1
        verbatim("DEF", ""), // 2
        Resize(3, 5, ""), // 3
        verbatim("\r\n", "DEF\r\n"), // 4
        receive(b"\x1b[2;1H\x1b[M", "!![[CUP:2;1]]!!!![[DL]]!!", ""), // 5
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 6
        Stop("", ""), // 7
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", ""), // 8
    ], &[
        (6, 5, 100, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (6, 5, 100, &[0, 1, 2, 3, 4, 5, 8, 7]),
    ]);
}

#[test]
fn reflow_keeps_a_column_insertion_that_extends_a_recorded_tab() {
    run_sequence(32, 6, 100, &[
        verbatim("A\t", ""),
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "A\t"),
        receive(b"\x1b[5G\x1b[2@", "!![[CHA:5]]!!!![[ICH:2]]!!", ""),
        Resize(4, 6, ""),
        both_record("\r\n"),
        Stop("", ""),
    ]);
}

#[test]
fn reflow_keeps_a_captured_neighbor_unfinalized() {
    run(&[
        verbatim("ABC\r\nDEF", "ABC\r\n"), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "DEF"), // 1
        receive(b"\x1b[1;3HCD", "!![[CUP:1;3]]!!CD", ""), // 2
        Resize(4, 6, ""), // 3
        Resize(3, 6, ""), // 4
        receive(b"\x1b[1;4r\x1b[M", "!![[CSI:\"1;4r\"]]!!!![[DL]]!!", ""), // 5
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\nD\r\n"), // 6
        Stop("", ""), // 7
        verbatim("ABC\r\nD", "ABC\r\n"), // 8
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "D"), // 9
        receive(b"\x1b[2;2H\x1b[41m\x1b[K\x1b[1;3HCD", "!![[CUP:2;2]]!!!![[SGR:41]]!!!![[EL]]!!!![[CUP:1;3]]!!CD", ""), // 10
    ], &[
        (3, 6, 100, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (3, 6, 100, &[8, 9, 10, 3, 4, 5, 6, 7]),
    ]);
}

#[test]
fn reflow_keeps_an_edited_prefix_when_a_captured_end_meets_a_newline() {
    run(&[
        receive(b"ABC\x1b[?1049h\x1b[?1049l", "ABC!![[SM:?1049]]!!!![[RM:?1049]]!!", "ABC"), // 0
        receive(b"FG\x1b[2M\x1b[H\r\n", "FG!![[DL:2]]!!!![[CUP]]!!\r\n", "\r\n"), // 1
        Resize(7, 10, ""), // 2
        receive(b"Q\x1b[1;7HZZ", "Q!![[CUP:1;7]]!!ZZ", ""), // 3
        CheckCutoff, // 4
        Stop("", "ZZ"), // 5
        Resize(8, 10, ""), // 6
    ], &[
        (3, 10, 100, &[0, 1, 2, 3, 4, 4, 5]),
        (3, 10, 100, &[0, 1, 2, 3, 6, 4, 4, 5]),
        (3, 10, 100, &[0, 1, 2, 3, 6, 2, 4, 4, 5]),
    ]);
}

#[test]
fn reflow_keeps_column_edit_boundaries_even_when_one_record_is_empty() {
    run(&[
        both_record("ABC\r\nDEF\r\nGHI\r\nJKL\r\nMNO\r\n"), // 0
        receive(b"\x1b[1;3HCD\x1b[2;3HFG\x1b[3;3HIJ\x1b[4;3HLM\x1b[4;1H\x1b[M\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!CD!![[CUP:2;3]]!!FG!![[CUP:3;3]]!!IJ!![[CUP:4;3]]!!LM!![[CUP:4;1]]!!!![[DL]]!!!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[H\x1b[2P", "!![[CUP]]!!!![[DCH:2]]!!", ""), // 3
        Resize(5, 24, ""), // 4
        CheckCutoff, // 5
        Stop("", "CGI  M"), // 6
        both_record("ABC\r\nDEF\r\nGHI\r\n"), // 7
        receive(b"\x1b[1;3HCD\x1b[2;3HFG\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!CD!![[CUP:2;3]]!!FG!![[CUP:2;1]]!!!![[DL]]!!", ""), // 8
        receive(b"\x1b[1;4H\x1b[3@", "!![[CUP:1;4]]!!!![[ICH:3]]!!", ""), // 9
        Stop("", "C"), // 10
    ], &[
        (3, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (3, 24, 100, &[7, 8, 2, 9, 4, 5, 5, 10]),
    ]);
}

#[test]
fn reflow_keeps_display_addresses_and_the_spelling_of_edited_gaps() {
    run(&[
        both_record("AAAAAAAAAAAABBBBBBBBBBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;12HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;12]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q           Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(4, 28, ""), // 5
        receive("\x1b[2;4H界\x1b[H\x1b[@".as_bytes(), "!![[CUP:2;4]]!!界!![[CUP]]!!!![[ICH]]!!", ""), // 6
        Resize(12, 28, ""), // 7
        Resize(12, 24, ""), // 8
        CheckCutoff, // 9
        Stop("", "界\r\nZ"), // 10
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 11
        Stop("", ""), // 12
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "界\r\nZ\r\n"), // 13
        receive("\x1b[3;4H\u{feff}".as_bytes(), "!![[CUP:3;4]]!!\u{feff}", ""), // 14
        receive(b"\x1b[1;6H\x1b[7P", "!![[CUP:1;6]]!!!![[DCH:7]]!!", ""), // 15
        Resize(5, 28, ""), // 16
        Stop("", "Z"), // 17
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 18
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 19
        both_record("AAAAAAAABBBBBBBB\r\n"), // 20
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;8HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;8]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 21
        Resize(3, 28, ""), // 22
        receive(b"\x1b[3;3HT\x1b[2;1H\t\x1b[2;2H\x1b[P", "!![[CUP:3;3]]!!T!![[CUP:2;1]]!!\t!![[CUP:2;2]]!!!![[DCH]]!!", ""), // 23
        Resize(8, 28, ""), // 24
        Resize(2, 28, ""), // 25
        Resize(8, 24, ""), // 26
        Stop("", "     T\r\nZ"), // 27
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "     T\r\nZ\r\n"), // 28
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "     T\r\nZ\r\n"), // 29
        receive(b"\x1b[3;1HT\x1b[2;1H\t\x1b[2;1H\x1b[P", "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!\t!![[CUP:2;1]]!!!![[DCH]]!!", ""), // 30
        Resize(9, 28, ""), // 31
        Stop("", "T\r\nZ"), // 32
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 33
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 34
        receive("\x1b[3;2HT\x1b[2;1H界\x1b[1G\x1b[2P".as_bytes(), "!![[CUP:3;2]]!!T!![[CUP:2;1]]!!界!![[CHA:1]]!!!![[DCH:2]]!!", ""), // 35
        receive("\x1b[3;4HT\x1b[2;1H\u{feff}".as_bytes(), "!![[CUP:3;4]]!!T!![[CUP:2;1]]!!\u{feff}", ""), // 36
        receive(b"\x1b[3;4H\x1b[@", "!![[CUP:3;4]]!!!![[ICH]]!!", ""), // 37
        Stop("", "\u{feff}\r\nZ"), // 38
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\u{feff}\r\nZ\r\n"), // 39
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\u{feff}\r\nZ\r\n"), // 40
        receive(b"\x1b[3;4H\x1b[P", "!![[CUP:3;4]]!!!![[DCH]]!!", ""), // 41
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 42
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 43
        Resize(40, 28, ""), // 44
        receive(b"\x1b[3;1H \x1b[2;1H\t\x1b[2;2H\x1b[39P", "!![[CUP:3;1]]!! !![[CUP:2;1]]!!\t!![[CUP:2;2]]!!!![[DCH:39]]!!", ""), // 45
        Resize(80, 24, ""), // 46
        Stop("", &format!("{}\r\nZ", " ".repeat(41))), // 47
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &format!("{}\r\nZ\r\n", " ".repeat(41))), // 48
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &format!("{}\r\nZ\r\n", " ".repeat(41))), // 49
        both_record("AAAAAABBBBBB\r\n"), // 50
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;6HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;6]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 51
        receive(b"\x1b[3;1HT\x1b[2;1HT ", "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!T ", ""), // 52
        Resize(6, 28, ""), // 53
        receive(b"\x1b[1;5H\x1b[2P", "!![[CUP:1;5]]!!!![[DCH:2]]!!", ""), // 54
        Resize(6, 24, ""), // 55
        Stop("", "T  T\r\nZ"), // 56
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T  T\r\nZ\r\n"), // 57
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T  T\r\nZ\r\n"), // 58
        receive("\x1b[2;1H界T\x1b[3;6HT\x1b[1;2H❤️".as_bytes(), "!![[CUP:2;1]]!!界T!![[CUP:3;6]]!!T!![[CUP:1;2]]!!❤️", ""), // 59
        receive(b"\x1b[H\x1b[12X", "!![[CUP]]!!!![[ECH:12]]!!", ""), // 60
        receive(b"\x1b[H\x1b[K", "!![[CUP]]!!!![[EL]]!!", ""), // 61
        receive("\x1b[2;1H❤️\x1b[3;1H界".as_bytes(), "!![[CUP:2;1]]!!❤️!![[CUP:3;1]]!!界", ""), // 62
        Resize(13, 28, ""), // 63
        Stop("", "❤️    界\r\nZ"), // 64
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "❤️    界\r\nZ\r\n"), // 65
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "❤️    界\r\nZ\r\n"), // 66
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q       Y\r\n"), // 67
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 68
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q     Y\r\n"), // 69
    ], &[
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 9, 9, 10]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 11, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 5, 8, 13, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 14, 7, 15, 16, 8, 9, 9, 17]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 14, 7, 15, 16, 8, 18, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 14, 7, 15, 16, 8, 19, 9, 9, 12]),
        (8, 24, 1400, &[20, 21, 2, 67, 4, 22, 23, 24, 25, 26, 9, 9, 27]),
        (8, 24, 1400, &[20, 21, 2, 67, 4, 22, 23, 24, 25, 26, 28, 9, 9, 12]),
        (8, 24, 1400, &[20, 21, 2, 67, 4, 22, 23, 24, 25, 26, 29, 9, 9, 12]),
        (8, 24, 1400, &[20, 21, 2, 67, 4, 25, 30, 24, 31, 24, 25, 26, 9, 9, 32]),
        (8, 24, 1400, &[20, 21, 2, 67, 4, 25, 30, 24, 31, 24, 25, 26, 33, 9, 9, 12]),
        (8, 24, 1400, &[20, 21, 2, 67, 4, 25, 30, 24, 31, 24, 25, 26, 34, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 35, 22, 8, 9, 9, 32]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 35, 22, 8, 33, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 35, 22, 8, 34, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 36, 16, 5, 37, 8, 9, 9, 38]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 36, 16, 5, 37, 8, 39, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 36, 16, 5, 37, 8, 40, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 36, 16, 5, 41, 8, 9, 9, 38]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 36, 16, 5, 41, 8, 39, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 5, 36, 16, 5, 41, 8, 40, 9, 9, 12]),
        (80, 24, 1400, &[42, 43, 2, 68, 4, 44, 45, 46, 9, 9, 47]),
        (80, 24, 1400, &[42, 43, 2, 68, 4, 44, 45, 46, 48, 9, 9, 12]),
        (80, 24, 1400, &[42, 43, 2, 68, 4, 44, 45, 46, 49, 9, 9, 12]),
        (6, 24, 1400, &[50, 51, 2, 69, 4, 22, 52, 53, 54, 55, 9, 9, 56]),
        (6, 24, 1400, &[50, 51, 2, 69, 4, 22, 52, 53, 54, 55, 57, 9, 9, 12]),
        (6, 24, 1400, &[50, 51, 2, 69, 4, 22, 52, 53, 54, 55, 58, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 59, 7, 60, 25, 8, 9, 9, 32]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 59, 7, 60, 25, 8, 33, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 59, 7, 60, 25, 8, 34, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 59, 7, 61, 25, 8, 9, 9, 32]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 59, 7, 61, 25, 8, 33, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 59, 7, 61, 25, 8, 34, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 62, 7, 63, 8, 9, 9, 64]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 62, 7, 63, 8, 65, 9, 9, 12]),
        (12, 24, 1400, &[0, 1, 2, 3, 4, 53, 62, 7, 63, 8, 66, 9, 9, 12]),
    ]);
}

#[test]
fn reflow_keeps_edits_local_to_a_surviving_record() {
    run(&[
        both_record("ABC\r\nDEF\r\nGHI\r\n"), // 0
        receive(b"\x1b[1;3HCD\x1b[2;3HFG\x1b[2;1H\x1b[M", "!![[CUP:1;3]]!!CD!![[CUP:2;3]]!!FG!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(4, 10, ""), // 2
        receive(b"\x1b[H!", "!![[CUP]]!!", ""), // 3
        CheckCutoff, // 4
        Stop("!![[FRG:hex=21]]!!", "!CG"), // 5
        receive(b"\x1b[1;4H!", "!![[CUP:1;4]]!!", ""), // 6
        Stop("!![[FRG:hex=21]]!!", "C!"), // 7
    ], &[
        (3, 10, 100, &[0, 1, 2, 3, 4, 4, 5]),
        (3, 10, 100, &[0, 1, 2, 6, 4, 4, 7]),
    ]);
}

#[test]
fn reflow_keeps_shortened_records_after_a_grouped_delete() {
    run(&[
        both_record("ABC\r\nDEF\r\nGHI\r\n"), // 0
        receive(b"\x1b[1;3HCD\x1b[2;3HFG", "!![[CUP:1;3]]!!CD!![[CUP:2;3]]!!FG", ""), // 1
        Resize(2, 5, ""), // 2
        receive(b"\x1b[H", "!![[CUP]]!!", ""), // 3
        receive(b"\x1b[3M", "!![[DL:3]]!!", ""), // 4
        Resize(3, 5, ""), // 5
        CheckCutoff, // 6
        Stop("", ""), // 7
        receive(b"\x1b[M\x1b[M\x1b[M", "!![[DL]]!!!![[DL]]!!!![[DL]]!!", ""), // 8
    ], &[
        (3, 5, 100, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (3, 5, 100, &[0, 1, 2, 3, 8, 5, 6, 7]),
    ]);
}

#[test]
fn reflow_keeps_the_empty_ending_with_its_addressed_fragment() {
    run(&[
        both_record("AAAABBBBCCCC\r\n"), // 0
        receive(b"\x1b[2H+\x1b[3H\x1b[2L\x1b[2H\x1b[K\x1b[H\x1b[K\x1b[4H\r\n", "!![[CUP:2]]!!+!![[CUP:3]]!!!![[IL:2]]!!!![[CUP:2]]!!!![[EL]]!!!![[CUP]]!!!![[EL]]!!!![[CUP:4]]!!\r\n", "\r\n"), // 1
        receive(b"\x1b[5H\x1b[K\x1b[1;2r\x1b[T\x1b[r", "!![[CUP:5]]!!!![[EL]]!!!![[CSI:\"1;2r\"]]!!!![[SD]]!!!![[CSI:\"r\"]]!!", ""), // 2
        Resize(3, 24, ""), // 3
        Resize(4, 24, ""), // 4
        receive(b"\x1b[4H\r\n", "!![[CUP:4]]!!\r\n", "\r\n"), // 5
        receive(b"\x1b[5H\r\n", "!![[CUP:5]]!!\r\n", "\r\n"), // 6
        receive(b"\x1b[5;1H\r\n", "!![[CUP:5;1]]!!\r\n", "\r\n"), // 7
        CheckCutoff, // 8
        Stop("", ""), // 9
        Resize(5, 24, ""), // 10
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "C".repeat(80).as_str(), "\r\n"].concat()), // 11
        Resize(79, 24, ""), // 12
        Resize(80, 24, ""), // 13
        Resize(81, 24, ""), // 14
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 2, 10, 4, 5, 6, 7, 8, 8, 9]),
        (80, 24, 100, &[11, 1, 2, 12, 13, 5, 6, 7, 8, 8, 9]),
        (80, 24, 100, &[11, 1, 2, 14, 13, 5, 6, 7, 8, 8, 9]),
    ]);
}

#[test]
fn reflow_keeps_the_pending_edge_text_and_the_line_that_owns_crlf() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[1;6HFF\x1b[2;1H\x1b[L\x1b[1;6H\x1b[X\x1b[H\x1b[P", "!![[CUP:1;6]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;6]]!!!![[ECH]]!!!![[CUP]]!!!![[DCH]]!!", ""), // 3
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "AC\r\nF\r\n"), // 4
        CheckCutoff, // 5
        Stop("", ""), // 6
        Resize(4, 24, ""), // 7
        Resize(5, 24, ""), // 8
        Resize(7, 24, ""), // 9
        receive(b"\x1b[1;6HFF\x1b[2;1H\x1b[L\x1b[1;6HXY", "!![[CUP:1;6]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;6]]!!XY", ""), // 10
        receive(b"\x1b[3;6H\n", "!![[CUP:3;6]]!!\n", "ACXY\r\nF\n"), // 11
        receive(b"\x1b[1;5H!", "!![[CUP:1;5]]!!", ""), // 12
        Resize(2, 24, ""), // 13
        Stop("!![[FRG:hex=21]]!!", "!"), // 14
        both_record("AAAABBBB\r\n"), // 15
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 16
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Y\r\n"), // 17
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 18
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 19
        receive(b"\x1b[H!", "!![[CUP]]!!", ""), // 20
        SplitReceive(b"\x1b[3;1H\r\n", "!", "", "!![[CUP:3;1]]!!\r\n", "!\r\nZ\r\n"), // 21
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 22
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 23
        Resize(82, 24, ""), // 24
        receive(b"\x1b[1;82HFF\x1b[2;1H\x1b[L\x1b[1;82H\x1b[X\x1b[H\x1b[P", "!![[CUP:1;82]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;82]]!!!![[ECH]]!!!![[CUP]]!!!![[DCH]]!!", ""), // 25
        Resize(80, 24, ""), // 26
        Resize(81, 24, ""), // 27
        Resize(83, 24, ""), // 28
        receive(b"\x1b[1;82HFF\x1b[2;1H\x1b[L\x1b[1;82HXY", "!![[CUP:1;82]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;82]]!!XY", ""), // 29
        receive(b"\x1b[3;82H\n", "!![[CUP:3;82]]!!\n", "ACXY\r\nF\n"), // 30
        receive(b"\x1b[1;81H!", "!![[CUP:1;81]]!!", ""), // 31
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 32
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 33
        Resize(40, 24, ""), // 34
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 7, 2, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 8, 2, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 9, 2, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 10, 11, 12, 13, 5, 5, 14]),
        (4, 24, 100, &[15, 16, 17, 18, 13, 7, 19, 5, 5, 6]),
        (4, 24, 100, &[15, 16, 17, 18, 20, 13, 7, 21, 5, 5, 6]),
        (80, 24, 100, &[22, 23, 24, 25, 4, 5, 5, 6]),
        (80, 24, 100, &[22, 23, 24, 25, 26, 24, 4, 5, 5, 6]),
        (80, 24, 100, &[22, 23, 24, 25, 27, 24, 4, 5, 5, 6]),
        (80, 24, 100, &[22, 23, 24, 25, 28, 24, 4, 5, 5, 6]),
        (80, 24, 100, &[22, 23, 24, 29, 30, 31, 13, 5, 5, 14]),
        (80, 24, 100, &[32, 33, 17, 18, 34, 26, 19, 5, 5, 6]),
        (80, 24, 100, &[32, 33, 17, 18, 20, 34, 26, 21, 5, 5, 6]),
    ]);
}

#[test]
fn reflow_keeps_the_space_and_the_body_on_either_side_of_an_inserted_row() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[1;6HFF\x1b[2;1H\x1b[L\x1b[1;6H\x1b[X", "!![[CUP:1;6]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;6]]!!!![[ECH]]!!", ""), // 3
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "AC\r\nF\r\n"), // 4
        CheckCutoff, // 5
        Stop("", ""), // 6
        Resize(8, 24, ""), // 7
        Resize(5, 24, ""), // 8
        Resize(4, 24, ""), // 9
        receive(b"\x1b[1;6HFF\x1b[2;1H\x1b[L\x1b[1;6HXY", "!![[CUP:1;6]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;6]]!!XY", ""), // 10
        Resize(11, 24, ""), // 11
        Stop("", "ACXY\r\nF"), // 12
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 13
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 14
        Resize(82, 24, ""), // 15
        receive(b"\x1b[1;82HFF\x1b[2;1H\x1b[L\x1b[1;82H\x1b[X", "!![[CUP:1;82]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;82]]!!!![[ECH]]!!", ""), // 16
        Resize(84, 24, ""), // 17
        Resize(81, 24, ""), // 18
        Resize(80, 24, ""), // 19
        receive(b"\x1b[1;82HFF\x1b[2;1H\x1b[L\x1b[1;82HXY", "!![[CUP:1;82]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;82]]!!XY", ""), // 20
        Resize(163, 24, ""), // 21
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 7, 2, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 8, 2, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 8, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 9, 2, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 9, 2, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 8, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 10, 11, 2, 5, 5, 12]),
        (80, 24, 100, &[13, 14, 15, 16, 4, 5, 5, 6]),
        (80, 24, 100, &[13, 14, 15, 16, 17, 15, 4, 5, 5, 6]),
        (80, 24, 100, &[13, 14, 15, 16, 18, 15, 4, 5, 5, 6]),
        (80, 24, 100, &[13, 14, 15, 16, 18, 4, 5, 5, 6]),
        (80, 24, 100, &[13, 14, 15, 16, 19, 15, 4, 5, 5, 6]),
        (80, 24, 100, &[13, 14, 15, 16, 4, 19, 15, 5, 5, 6]),
        (80, 24, 100, &[13, 14, 15, 16, 4, 18, 5, 5, 6]),
        (80, 24, 100, &[13, 14, 15, 20, 21, 15, 5, 5, 12]),
    ]);
}

#[test]
fn reflow_maps_each_displayed_ending_and_preserves_interior_spaces() {
    run(&[
        both_record("AAAAAAAABBBBBBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;8HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;8]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q    Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(3, 28, ""), // 5
        receive(b"\x1b[3;3HT\x1b[2;1H\t\x1b[2;2H\x1b[P", "!![[CUP:3;3]]!!T!![[CUP:2;1]]!!\t!![[CUP:2;2]]!!!![[DCH]]!!", ""), // 6
        Resize(8, 24, ""), // 7
        CheckCutoff, // 8
        Stop("", "     T\r\nZ"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "     T\r\nZ\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "     T\r\nZ\r\n"), // 12
        both_record("AAAAABBBBB\r\n"), // 13
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;5HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;5]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 14
        Resize(2, 28, ""), // 15
        receive(b"\x1b[3;2HT\x1b[2;1H\t", "!![[CUP:3;2]]!!T!![[CUP:2;1]]!!\t", ""), // 16
        Resize(5, 24, ""), // 17
        receive(b"\x1b[H\x1b[X", "!![[CUP]]!!!![[ECH]]!!", ""), // 18
        Stop("", "\t  T\r\nZ"), // 19
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\t  T\r\nZ\r\n"), // 20
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\t  T\r\nZ\r\n"), // 21
        both_record("AAAAAAAAAAAABBBBBBBBBBBB\r\n"), // 22
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;12HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;12]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 23
        Resize(4, 28, ""), // 24
        receive(b"\x1b[3;4HT", "!![[CUP:3;4]]!!T", ""), // 25
        Resize(12, 24, ""), // 26
        receive(b"\x1b[1;11H\x1b[@", "!![[CUP:1;11]]!!!![[ICH]]!!", ""), // 27
        Stop("", "Z"), // 28
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 29
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 30
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 31
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 32
        Resize(40, 28, ""), // 33
        receive("\x1b[2;39H \x1b[3;1H界\x1b[1;2H\t\u{feff}\x1b[2;39H\x1b[2P".as_bytes(), "!![[CUP:2;39]]!! !![[CUP:3;1]]!!界!![[CUP:1;2]]!!\t\u{feff}!![[CUP:2;39]]!!!![[DCH:2]]!!", ""), // 34
        Resize(80, 24, ""), // 35
        Stop("", &format!("\t\u{feff}{}界\r\nZ", " ".repeat(72))), // 36
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &format!("\t\u{feff}{}界\r\nZ\r\n", " ".repeat(72))), // 37
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &format!("\t\u{feff}{}界\r\nZ\r\n", " ".repeat(72))), // 38
        receive(b"\x1b[3;1HT\x1b[2;1H ", "!![[CUP:3;1]]!!T!![[CUP:2;1]]!! ", ""), // 39
        Stop("", "  T\r\nZ"), // 40
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "  T\r\nZ\r\n"), // 41
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "  T\r\nZ\r\n"), // 42
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "  T\r\nZ\r\n"), // 43
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 44
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 45
        receive(b"\x1b[2;1HT\x1b[3;1HT", "!![[CUP:2;1]]!!T!![[CUP:3;1]]!!T", ""), // 46
        Stop("", "T T\r\nZ"), // 47
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T T\r\nZ\r\n"), // 48
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T T\r\nZ\r\n"), // 49
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "T T\r\nZ\r\n"), // 50
        receive(b"\x1b[3;1HT\x1b[2;1H\t", "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!\t", ""), // 51
        Stop("", "\t T\r\nZ"), // 52
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\t T\r\nZ\r\n"), // 53
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\t T\r\nZ\r\n"), // 54
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\t T\r\nZ\r\n"), // 55
        receive(b"\x1b[3;1HT\x1b[2;1H\t\x1b[2;1H\x1b[P", "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!\t!![[CUP:2;1]]!!!![[DCH]]!!", ""), // 56
        Resize(5, 28, ""), // 57
        Stop("", "T\r\nZ"), // 58
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 59
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 60
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "T\r\nZ\r\n"), // 61
        receive("\x1b[2;1H❤️\x1b[3;1H界".as_bytes(), "!![[CUP:2;1]]!!❤️!![[CUP:3;1]]!!界", ""), // 62
        Resize(79, 28, ""), // 63
        Stop("", &format!("❤️{}界\r\nZ", " ".repeat(38))), // 64
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &format!("❤️{}界\r\nZ\r\n", " ".repeat(38))), // 65
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &format!("❤️{}界\r\nZ\r\n", " ".repeat(38))), // 66
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", &format!("❤️{}界\r\nZ\r\n", " ".repeat(38))), // 67
        Pause("", "  T\r\nZ"), // 68
        Resume, // 69
        Pause("", "T T\r\nZ"), // 70
        Pause("", "\t T\r\nZ"), // 71
        Pause("", "T\r\nZ"), // 72
        Pause("", &format!("❤️{}界\r\nZ", " ".repeat(38))), // 73
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q       Y\r\n"), // 74
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q           Y\r\n"), // 75
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 76
    ], &[
        (8, 24, 1400, &[0, 1, 2, 74, 4, 5, 6, 7, 8, 8, 9]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 5, 6, 7, 10, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 5, 6, 7, 12, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 16, 17, 18, 15, 17, 8, 8, 19]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 16, 17, 18, 15, 17, 20, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 16, 17, 18, 15, 17, 21, 8, 8, 11]),
        (12, 24, 1400, &[22, 23, 2, 75, 4, 24, 25, 26, 27, 15, 26, 8, 8, 28]),
        (12, 24, 1400, &[22, 23, 2, 75, 4, 24, 25, 26, 27, 15, 26, 29, 8, 8, 11]),
        (12, 24, 1400, &[22, 23, 2, 75, 4, 24, 25, 26, 27, 15, 26, 30, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 34, 35, 8, 8, 36]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 34, 35, 37, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 34, 35, 38, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 24, 17, 8, 8, 40]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 24, 17, 41, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 24, 17, 42, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 8, 24, 17, 8, 8, 40]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 8, 24, 17, 41, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 8, 24, 17, 42, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 43, 24, 17, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 43, 24, 17, 44, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 43, 24, 17, 45, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 24, 17, 8, 8, 47]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 24, 17, 48, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 24, 17, 49, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 8, 24, 17, 8, 8, 47]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 8, 24, 17, 48, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 8, 24, 17, 49, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 50, 24, 17, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 50, 24, 17, 44, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 50, 24, 17, 45, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 15, 17, 8, 8, 52]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 15, 17, 53, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 15, 17, 54, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 8, 15, 17, 8, 8, 52]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 8, 15, 17, 53, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 8, 15, 17, 54, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 55, 15, 17, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 55, 15, 17, 44, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 55, 15, 17, 45, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 57, 7, 8, 8, 58]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 57, 7, 59, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 57, 7, 60, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 8, 57, 7, 8, 8, 58]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 8, 57, 7, 59, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 8, 57, 7, 60, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 61, 57, 7, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 61, 57, 7, 44, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 61, 57, 7, 45, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 63, 35, 8, 8, 64]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 63, 35, 65, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 63, 35, 66, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 8, 63, 35, 8, 8, 64]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 8, 63, 35, 65, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 8, 63, 35, 66, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 67, 63, 35, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 67, 63, 35, 44, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 67, 63, 35, 45, 8, 8, 11]),
        // These paths pause and resume after cutoff preflight.
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 8, 68, 69, 24, 17, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 8, 68, 69, 24, 17, 44, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 39, 17, 8, 68, 69, 24, 17, 45, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 8, 70, 69, 24, 17, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 8, 70, 69, 24, 17, 44, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 46, 17, 8, 70, 69, 24, 17, 45, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 8, 71, 69, 15, 17, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 8, 71, 69, 15, 17, 44, 8, 8, 11]),
        (5, 24, 1400, &[13, 14, 2, 3, 4, 15, 51, 17, 8, 71, 69, 15, 17, 45, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 8, 72, 69, 57, 7, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 8, 72, 69, 57, 7, 44, 8, 8, 11]),
        (8, 24, 1400, &[0, 1, 2, 74, 4, 15, 56, 7, 8, 72, 69, 57, 7, 45, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 8, 73, 69, 63, 35, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 8, 73, 69, 63, 35, 44, 8, 8, 11]),
        (80, 24, 1400, &[31, 32, 2, 76, 4, 33, 62, 35, 8, 73, 69, 63, 35, 45, 8, 8, 11]),
    ]);
}

#[test]
fn reflow_of_two_edge_writes_keeps_the_unchanged_submitted_span() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        receive(b"\x1b[2;6HQ \x1b[1;6HFF", "!![[CUP:2;6]]!!Q !![[CUP:1;6]]!!FF", ""), // 4
        CheckCutoff, // 5
        Stop("", "FF    Q "), // 6
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "FF    Q \r\n"), // 7
        Stop("", ""), // 8
        Resize(7, 24, ""), // 9
        Stop("", "FF    Q "), // 10
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "FF    Q \r\n"), // 11
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 12
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 13
        Resize(82, 24, ""), // 14
        receive(b"\x1b[2;82HQ \x1b[1;82HFF", "!![[CUP:2;82]]!!Q !![[CUP:1;82]]!!FF", ""), // 15
        Stop("", &["FF", " ".repeat(80).as_str(), "Q "].concat()), // 16
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", &["FF", " ".repeat(80).as_str(), "Q \r\n"].concat()), // 17
        Resize(83, 24, ""), // 18
        Stop("", &format!("FF{}Q ", " ".repeat(80))), // 19
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", &format!("FF{}Q \r\n", " ".repeat(80))), // 20
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 7, 5, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 9, 5, 5, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 9, 11, 5, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 9, 2, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 9, 2, 7, 5, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 5, 5, 16]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 17, 5, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 18, 5, 5, 19]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 18, 20, 5, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 18, 14, 5, 5, 16]),
        (80, 24, 100, &[12, 13, 14, 3, 15, 18, 14, 17, 5, 8]),
    ]);
}

#[test]
fn reflow_preserves_a_finalized_format_after_an_erased_wrap() {
    run(&[
        verbatim("AAAAZ", ""), // 0
        receive(b"\x1b[1;2H\x1b[K\x1b[2H\x1b[K", "!![[CUP:1;2]]!!!![[EL]]!!!![[CUP:2]]!!!![[EL]]!!", ""), // 1
        receive("\u{feff}\x1b[2H\r\n".as_bytes(), "\u{feff}!![[CUP:2]]!!\r\n", "A   \u{feff}\r\n"), // 2
        Resize(3, 24, ""), // 3
        Resize(4, 24, ""), // 4
        CheckCutoff, // 5
        Stop("", ""), // 6
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 7
        Resize(5, 24, ""), // 8
        verbatim(&["A".repeat(80).as_str(), "Z"].concat(), ""), // 9
        Resize(79, 24, ""), // 10
        Resize(80, 24, ""), // 11
        Resize(81, 24, ""), // 12
        receive("\u{feff}\x1b[2H\r\n".as_bytes(), "\u{feff}!![[CUP:2]]!!\r\n", &format!("A{}\u{feff}\r\n", " ".repeat(79))), // 13
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 7, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 8, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 8, 4, 7, 5, 5, 6]),
        (80, 24, 100, &[9, 1, 13, 10, 11, 5, 5, 6]),
        (80, 24, 100, &[9, 1, 13, 10, 11, 7, 5, 5, 6]),
        (80, 24, 100, &[9, 1, 13, 12, 11, 5, 5, 6]),
        (80, 24, 100, &[9, 1, 13, 12, 11, 7, 5, 5, 6]),
    ]);
}

#[test]
fn reflow_preserves_coverage_in_a_temporarily_joined_neighbor_with_a_suffix() {
    run(&[
        verbatim("ABC\r\nD", "ABC\r\n"), // 0
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "D"), // 1
        receive(b"\x1b[2;2HQ\x1b[1;3HCD", "!![[CUP:2;2]]!!Q!![[CUP:1;3]]!!CD", ""), // 2
        Resize(4, 6, ""), // 3
        Resize(3, 6, ""), // 4
        receive(b"\x1b[H\x1b[M", "!![[CUP]]!!!![[DL]]!!", ""), // 5
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\nDQ\r\n"), // 6
        Stop("", ""), // 7
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", "\r\nDQ"), // 8
    ], &[
        (3, 6, 100, &[0, 1, 2, 3, 4, 5, 6, 7]),
        (3, 6, 100, &[0, 1, 2, 3, 4, 5, 8, 7]),
    ]);
}

#[test]
fn reflow_preserves_display_addresses_and_edits_to_submitted_padding() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive("\x1b[1;40HT界\x1b[H\x1b[P".as_bytes(), "!![[CUP:1;40]]!!T界!![[CUP]]!!!![[DCH]]!!", ""), // 6
        Resize(80, 24, ""), // 7
        CheckCutoff, // 8
        Stop("", "T 界\r\nZ"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T 界\r\nZ\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T 界\r\nZ\r\n"), // 12
        receive("\x1b[1;40HT界\x1b[1;40H\x1b[@".as_bytes(), "!![[CUP:1;40]]!!T界!![[CUP:1;40]]!!!![[ICH]]!!", ""), // 13
        Stop("", "界\r\nZ"), // 14
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 15
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "界\r\nZ\r\n"), // 16
        both_record("AAAAAAAAAAAABBBBBBBBBBBB\r\n"), // 17
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;12HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;12]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 18
        Resize(4, 28, ""), // 19
        receive("\x1b[2;1H\t\x1b[2;4H界T\x1b[H\x1b[2K".as_bytes(), "!![[CUP:2;1]]!!\t!![[CUP:2;4]]!!界T!![[CUP]]!!!![[EL:2]]!!", ""), // 20
        Resize(12, 28, ""), // 21
        Resize(12, 24, ""), // 22
        Stop("", "\t界T\r\nZ"), // 23
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\t界T\r\nZ\r\n"), // 24
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\t界T\r\nZ\r\n"), // 25
        both_record("AAAAAAAABBBBBBBB\r\n"), // 26
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;8HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;8]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 27
        Resize(3, 28, ""), // 28
        receive("\x1b[2;1H\t\u{feff}\x1b[2;1H ".as_bytes(), "!![[CUP:2;1]]!!\t\u{feff}!![[CUP:2;1]]!! ", ""), // 29
        Resize(8, 24, ""), // 30
        Resize(7, 28, ""), // 31
        receive(b"\x1b[1;5H\x1b[X", "!![[CUP:1;5]]!!!![[ECH]]!!", ""), // 32
        Stop("", "  \u{feff}\r\nZ"), // 33
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "  \u{feff}\r\nZ\r\n"), // 34
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "  \u{feff}\r\nZ\r\n"), // 35
        Resize(79, 28, ""), // 36
        receive(b"\x1b[1;42H\x1b[X", "!![[CUP:1;42]]!!!![[ECH]]!!", ""), // 37
        Stop("", "        \u{feff}\r\nZ"), // 38
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "        \u{feff}\r\nZ\r\n"), // 39
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "        \u{feff}\r\nZ\r\n"), // 40
        receive(b"\x1b[1;43H\x1b[X\x1b[1;42H\x1b[X", "!![[CUP:1;43]]!!!![[ECH]]!!!![[CUP:1;42]]!!!![[ECH]]!!", ""), // 41
        receive(b"\x1b[1;42H\x1b[X\x1b[1;43H\x1b[X", "!![[CUP:1;42]]!!!![[ECH]]!!!![[CUP:1;43]]!!!![[ECH]]!!", ""), // 42
        receive(b"\x1b[1;42H\x1b[X\x1b[1;42H\x1b[2X", "!![[CUP:1;42]]!!!![[ECH]]!!!![[CUP:1;42]]!!!![[ECH:2]]!!", ""), // 43
        receive(b"\x1b[2;1H\t\x1b[2;1H ", "!![[CUP:2;1]]!!\t!![[CUP:2;1]]!! ", ""), // 44
        Resize(80, 28, ""), // 45
        Resize(81, 28, ""), // 46
        Stop("", "        \r\nZ"), // 47
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "        \r\nZ\r\n"), // 48
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "        \r\nZ\r\n"), // 49
        receive("\x1b[2;1H界".as_bytes(), "!![[CUP:2;1]]!!界", ""), // 50
        Resize(11, 28, ""), // 51
        receive("\x1b[1;12H\u{feff}".as_bytes(), "!![[CUP:1;12]]!!\u{feff}", ""), // 52
        Stop("", "界     \u{feff}\r\nZ"), // 53
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界     \u{feff}\r\nZ\r\n"), // 54
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "界     \u{feff}\r\nZ\r\n"), // 55
        receive(b"\x1b[H\x1b[2K", "!![[CUP]]!!!![[EL:2]]!!", ""), // 56
        Stop("", "Z"), // 57
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 58
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 59
        Resize(6, 28, ""), // 60
        receive("\x1b[2;6HT\x1b[1;6H\u{feff}\x1b[H\x1b[K".as_bytes(), "!![[CUP:2;6]]!!T!![[CUP:1;6]]!!\u{feff}!![[CUP]]!!!![[EL]]!!", ""), // 61
        Stop("", "T\r\nZ"), // 62
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "T\r\nZ\r\n"), // 63
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "T\r\nZ\r\n"), // 64
        Pause("", "  \u{feff}\r\nZ"), // 65
        Resume, // 66
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 67
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 68
        Pause("", "        \u{feff}\r\nZ"), // 69
        Pause("", "界\r\nZ"), // 70
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q           Y\r\n"), // 71
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q       Y\r\n"), // 72
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 9]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 10, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 12, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 8, 8, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 15, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 16, 8, 8, 11]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 19, 20, 21, 19, 22, 8, 8, 23]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 19, 20, 21, 19, 22, 24, 8, 8, 11]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 19, 20, 21, 19, 22, 25, 8, 8, 11]),
        (8, 24, 1400, &[26, 27, 2, 72, 4, 28, 29, 30, 8, 31, 30, 32, 8, 8, 33]),
        (8, 24, 1400, &[26, 27, 2, 72, 4, 28, 29, 30, 8, 31, 30, 32, 34, 8, 8, 11]),
        (8, 24, 1400, &[26, 27, 2, 72, 4, 28, 29, 30, 8, 31, 30, 32, 35, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 37, 8, 8, 38]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 37, 39, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 37, 40, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 41, 8, 8, 38]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 41, 39, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 41, 40, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 42, 8, 8, 38]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 42, 39, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 42, 40, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 43, 8, 8, 38]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 43, 39, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 36, 7, 43, 40, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 44, 45, 46, 7, 8, 8, 47]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 44, 45, 46, 7, 48, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 44, 45, 46, 7, 49, 8, 8, 11]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 19, 50, 21, 51, 22, 52, 8, 8, 53]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 19, 50, 21, 51, 22, 52, 54, 8, 8, 11]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 19, 50, 21, 51, 22, 52, 55, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 50, 7, 8, 46, 7, 56, 8, 8, 57]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 50, 7, 8, 46, 7, 56, 58, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 50, 7, 8, 46, 7, 56, 59, 8, 8, 11]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 60, 61, 22, 8, 8, 62]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 60, 61, 22, 63, 8, 8, 11]),
        (12, 24, 1400, &[17, 18, 2, 71, 4, 60, 61, 22, 64, 8, 8, 11]),
        // These paths pause and resume after cutoff preflight.
        (8, 24, 1400, &[26, 27, 2, 72, 4, 28, 29, 30, 8, 65, 66, 31, 30, 32, 8, 8, 11]),
        (8, 24, 1400, &[26, 27, 2, 72, 4, 28, 29, 30, 8, 65, 66, 31, 30, 32, 67, 8, 8, 11]),
        (8, 24, 1400, &[26, 27, 2, 72, 4, 28, 29, 30, 8, 65, 66, 31, 30, 32, 68, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 37, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 37, 67, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 37, 68, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 41, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 41, 67, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 41, 68, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 42, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 42, 67, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 42, 68, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 43, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 43, 67, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 29, 7, 8, 69, 66, 36, 7, 43, 68, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 50, 7, 8, 70, 66, 46, 7, 56, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 50, 7, 8, 70, 66, 46, 7, 56, 67, 8, 8, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 50, 7, 8, 70, 66, 46, 7, 56, 68, 8, 8, 11]),
    ]);
}

#[test]
fn reflow_preserves_pending_text_after_an_erased_split_prefix() {
    run(&[
        both_record("AAAABBBBCCCC\r\n"), // 0
        receive(b"\x1b[2H+\x1b[3H\x1b[2L\x1b[2H\x1b[K\x1b[H\x1b[K", "!![[CUP:2]]!!+!![[CUP:3]]!!!![[IL:2]]!!!![[CUP:2]]!!!![[EL]]!!!![[CUP]]!!!![[EL]]!!", ""), // 1
        Resize(5, 24, ""), // 2
        Resize(4, 24, ""), // 3
        receive(b"\x1b[1;2r\x1b[S\x1b[r", "!![[CSI:\"1;2r\"]]!!!![[SU]]!!!![[CSI:\"r\"]]!!", ""), // 4
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", "\r\n"), // 5
        CheckCutoff, // 6
        Stop("", ""), // 7
        receive(b"\x1b[1;2r\x1b[2T\x1b[r", "!![[CSI:\"1;2r\"]]!!!![[SD:2]]!!!![[CSI:\"r\"]]!!", ""), // 8
        receive(b"\x1b[4H$\x1b[4HC", "!![[CUP:4]]!!$!![[CUP:4]]!!C", ""), // 9
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", "C\r\n"), // 10
        Resize(3, 24, ""), // 11
        receive(b"\x1b[1;3r\x1b[T\x1b[r", "!![[CSI:\"1;3r\"]]!!!![[SD]]!!!![[CSI:\"r\"]]!!", ""), // 12
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "C".repeat(80).as_str(), "\r\n"].concat()), // 13
        Resize(81, 24, ""), // 14
        Resize(80, 24, ""), // 15
        Resize(79, 24, ""), // 16
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 8, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 9, 10, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 11, 3, 12, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 11, 3, 9, 10, 6, 6, 7]),
        (80, 24, 100, &[13, 1, 14, 15, 4, 5, 6, 6, 7]),
        (80, 24, 100, &[13, 1, 14, 15, 8, 5, 6, 6, 7]),
        (80, 24, 100, &[13, 1, 14, 15, 9, 10, 6, 6, 7]),
        (80, 24, 100, &[13, 1, 16, 15, 12, 5, 6, 6, 7]),
        (80, 24, 100, &[13, 1, 16, 15, 9, 10, 6, 6, 7]),
    ]);
}

#[test]
fn reflow_preserves_the_body_of_a_shortened_edge_at_each_width() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[1;6HFF\x1b[2;1H\x1b[L\x1b[1;6H", "!![[CUP:1;6]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;6]]!!", ""), // 3
        receive(b"\x1b[X\x1b[H\x1b[P", "!![[ECH]]!!!![[CUP]]!!!![[DCH]]!!", ""), // 4
        Resize(5, 24, ""), // 5
        CheckCutoff, // 6
        Stop("", "AC\r\nF"), // 7
        verbatim("XY", ""), // 8
        receive(b"\x1b[3;6H\n", "!![[CUP:3;6]]!!\n", "ACXY\r\nF\n"), // 9
        receive(b"\x1b[2;1H\x1b[1K", "!![[CUP:2;1]]!!!![[EL:1]]!!", ""), // 10
        Resize(2, 24, ""), // 11
        Stop("", ""), // 12
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 13
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 14
        Resize(82, 24, ""), // 15
        receive(b"\x1b[1;82HFF\x1b[2;1H\x1b[L\x1b[1;82H", "!![[CUP:1;82]]!!FF!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;82]]!!", ""), // 16
        Resize(81, 24, ""), // 17
        receive(b"\x1b[3;82H\n", "!![[CUP:3;82]]!!\n", "ACXY\r\nF\n"), // 18
        Resize(40, 24, ""), // 19
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 2, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 8, 9, 10, 11, 6, 6, 12]),
        (4, 24, 100, &[0, 1, 2, 3, 8, 9, 10, 11, 2, 6, 6, 12]),
        (80, 24, 100, &[13, 14, 15, 16, 4, 17, 6, 6, 7]),
        (80, 24, 100, &[13, 14, 15, 16, 4, 17, 15, 6, 6, 7]),
        (80, 24, 100, &[13, 14, 15, 16, 8, 18, 10, 19, 6, 6, 12]),
        (80, 24, 100, &[13, 14, 15, 16, 8, 18, 10, 19, 15, 6, 6, 12]),
    ]);
}

#[test]
fn reflow_preserves_the_recording_boundaries_of_a_trimmed_wrap() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Y\r\n"), // 2
        receive(b"\x1b[4;1HZ\x1b[H!", "!![[CUP:4;1]]!!Z!![[CUP]]!!", ""), // 3
        SplitReceive(b"\x1b[1;2H\x1b[1K", "!", "", "!![[CUP:1;2]]!!!![[EL:1]]!!", ""), // 4
        CheckCutoff, // 5
        Stop("", "Z"), // 6
        SplitReceive(b"\x1b[H\x1b[P", "!", "", "!![[CUP]]!!!![[DCH]]!!", ""), // 7
        SplitReceive(b"\x1b[H\x1b[@\r\n", "!", "", "!![[CUP]]!!!![[ICH]]!!\r\n", "!\r\nZ\r\n"), // 8
        Stop("", ""), // 9
        receive(b"\x1b[4;1HZ\x1b[H\x1b[X", "!![[CUP:4;1]]!!Z!![[CUP]]!!!![[ECH]]!!", ""), // 10
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 11
        Resize(2, 24, ""), // 12
        Resize(4, 24, ""), // 13
        Resize(5, 24, ""), // 14
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 15
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 16
        Resize(40, 24, ""), // 17
        Resize(80, 24, ""), // 18
        Resize(81, 24, ""), // 19
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 7, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 8, 5, 5, 9]),
        (4, 24, 100, &[0, 1, 2, 10, 11, 5, 5, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 13, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 13, 7, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 12, 13, 8, 5, 5, 9]),
        (4, 24, 100, &[0, 1, 2, 10, 12, 13, 11, 5, 5, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 14, 13, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 14, 13, 7, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 14, 13, 8, 5, 5, 9]),
        (4, 24, 100, &[0, 1, 2, 10, 14, 13, 11, 5, 5, 9]),
        (80, 24, 100, &[15, 16, 2, 3, 4, 5, 5, 6]),
        (80, 24, 100, &[15, 16, 2, 3, 7, 5, 5, 6]),
        (80, 24, 100, &[15, 16, 2, 3, 8, 5, 5, 9]),
        (80, 24, 100, &[15, 16, 2, 10, 11, 5, 5, 9]),
        (80, 24, 100, &[15, 16, 2, 3, 17, 18, 4, 5, 5, 6]),
        (80, 24, 100, &[15, 16, 2, 3, 17, 18, 7, 5, 5, 6]),
        (80, 24, 100, &[15, 16, 2, 3, 17, 18, 8, 5, 5, 9]),
        (80, 24, 100, &[15, 16, 2, 10, 17, 18, 11, 5, 5, 9]),
        (80, 24, 100, &[15, 16, 2, 3, 19, 18, 4, 5, 5, 6]),
        (80, 24, 100, &[15, 16, 2, 3, 19, 18, 7, 5, 5, 6]),
        (80, 24, 100, &[15, 16, 2, 3, 19, 18, 8, 5, 5, 9]),
        (80, 24, 100, &[15, 16, 2, 10, 19, 18, 11, 5, 5, 9]),
    ]);
}

#[test]
fn reflow_preserves_the_text_of_a_restored_or_shortened_prefix() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive("\x1b[1;2H界".as_bytes(), "!![[CUP:1;2]]!!界", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界 Y\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(5, 24, ""), // 5
        receive("\x1b[1;3H\x1b[X\x1b[1;2H界".as_bytes(), "!![[CUP:1;3]]!!!![[ECH]]!!!![[CUP:1;2]]!!界", ""), // 6
        Resize(4, 24, ""), // 7
        CheckCutoff, // 8
        Stop("", "界\r\nZ"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "界\r\nZ\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "界\r\nZ\r\n"), // 12
        receive(b"\x1b[1;4HQ", "!![[CUP:1;4]]!!Q", ""), // 13
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "QY\r\n"), // 14
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 15
        Stop("", "Z"), // 16
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 17
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 18
        receive("\x1b[1;1H界R".as_bytes(), "!![[CUP:1;1]]!!界R", ""), // 19
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界R{}Y\r\n", " ".repeat(77))), // 20
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 21
        Stop("", "Q\r\nZ"), // 22
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Q\r\nZ\r\n"), // 23
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Q\r\nZ\r\n"), // 24
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 25
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 26
        Resize(81, 24, ""), // 27
        Resize(80, 24, ""), // 28
        receive(b"\x1b[1;80HQ", "!![[CUP:1;80]]!!Q", ""), // 29
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 30
        Resize(40, 28, ""), // 31
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界{}Y\r\n", " ".repeat(77))), // 32
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界R Y\r\n"), // 33
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 8, 8, 16]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 17, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 15, 7, 18, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 19, 33, 4, 5, 21, 7, 8, 8, 22]),
        (4, 24, 100, &[0, 1, 19, 33, 4, 5, 21, 7, 23, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 19, 33, 4, 5, 21, 7, 24, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 2, 32, 4, 27, 6, 28, 8, 8, 9]),
        (80, 24, 100, &[25, 26, 2, 32, 4, 27, 6, 28, 10, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 2, 32, 4, 27, 6, 28, 12, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 29, 14, 4, 27, 30, 28, 8, 8, 16]),
        (80, 24, 100, &[25, 26, 29, 14, 4, 27, 30, 28, 17, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 29, 14, 4, 27, 30, 28, 18, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 19, 20, 4, 27, 21, 28, 8, 8, 22]),
        (80, 24, 100, &[25, 26, 19, 20, 4, 27, 21, 28, 23, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 19, 20, 4, 27, 21, 28, 24, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 19, 20, 4, 31, 21, 28, 8, 8, 22]),
        (80, 24, 100, &[25, 26, 19, 20, 4, 31, 21, 28, 23, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 19, 20, 4, 31, 21, 28, 24, 8, 8, 11]),
    ]);
}

#[test]
fn reflow_retains_original_positions_but_releases_temporary_projections() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive(b"\x1b[2;31HK\x1b[3;1HX", "!![[CUP:2;31]]!!K!![[CUP:3;1]]!!X", ""), // 6
        CheckCutoff, // 7
        receive(b"\x1b[3;12HA", "!![[CUP:3;12]]!!A", ""), // 8
        Resize(79, 28, ""), // 9
        receive(b"\x1b[2;13H\x1b[X", "!![[CUP:2;13]]!!!![[ECH]]!!", ""), // 10
        Resize(80, 28, ""), // 11
        Stop("", "K         X\r\nZ"), // 12
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         X\r\nZ\r\n"), // 13
        Stop("", ""), // 14
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K         X\r\nZ\r\n"), // 15
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K         X\r\nZ\r\n"), // 16
        receive(b"\x1b[2;12H\x1b[X", "!![[CUP:2;12]]!!!![[ECH]]!!", ""), // 17
        Resize(81, 28, ""), // 18
        receive(b"\x1b[2;11H\x1b[X", "!![[CUP:2;11]]!!!![[ECH]]!!", ""), // 19
        Resize(88, 28, ""), // 20
        receive(b"\x1b[2;4H\x1b[X", "!![[CUP:2;4]]!!!![[ECH]]!!", ""), // 21
        receive(b"\x1b[2;31HK\x1b[3;1HY", "!![[CUP:2;31]]!!K!![[CUP:3;1]]!!Y", ""), // 22
        Stop("", "K         Y\r\nZ"), // 23
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 24
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 25
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 26
        Pause("", "K         X\r\nZ"), // 27
        Resume, // 28
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 29
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 30
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 31
        Pause("", "A"), // 32
        Pause("", "K         Y\r\nZ"), // 33
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 9, 10, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 9, 10, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 9, 10, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 9, 10, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 17, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 17, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 17, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 17, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 11, 17, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 11, 17, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 11, 17, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 11, 17, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 18, 19, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 18, 19, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 18, 19, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 18, 19, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 20, 21, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 20, 21, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 20, 21, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 20, 21, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 20, 21, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 20, 21, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 20, 21, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 7, 20, 21, 11, 16, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 9, 10, 11, 7, 7, 23]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 9, 10, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 9, 10, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 9, 10, 11, 26, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 9, 10, 11, 7, 7, 23]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 9, 10, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 9, 10, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 9, 10, 11, 26, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 11, 17, 11, 7, 7, 23]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 11, 17, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 11, 17, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 11, 17, 11, 26, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 11, 17, 11, 7, 7, 23]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 11, 17, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 11, 17, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 11, 17, 11, 26, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 18, 19, 11, 7, 7, 23]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 18, 19, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 18, 19, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 18, 19, 11, 26, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 18, 19, 11, 7, 7, 23]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 18, 19, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 18, 19, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 18, 19, 11, 26, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 20, 21, 11, 7, 7, 23]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 20, 21, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 20, 21, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 20, 21, 11, 26, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 20, 21, 11, 7, 7, 23]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 20, 21, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 20, 21, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 8, 7, 20, 21, 11, 26, 7, 7, 14]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 9, 10, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 9, 10, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 9, 10, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 9, 10, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 9, 10, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 9, 10, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 11, 17, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 11, 17, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 11, 17, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 11, 17, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 11, 17, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 11, 17, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 11, 17, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 11, 17, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 18, 19, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 18, 19, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 18, 19, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 18, 19, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 18, 19, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 18, 19, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 18, 19, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 18, 19, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 20, 21, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 20, 21, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 20, 21, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 20, 21, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 20, 21, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 20, 21, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 20, 21, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 27, 28, 8, 7, 32, 28, 20, 21, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 9, 10, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 9, 10, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 9, 10, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 9, 10, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 9, 10, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 9, 10, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 11, 17, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 11, 17, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 11, 17, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 11, 17, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 11, 17, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 11, 17, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 11, 17, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 11, 17, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 18, 19, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 18, 19, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 18, 19, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 18, 19, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 18, 19, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 18, 19, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 18, 19, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 18, 19, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 20, 21, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 20, 21, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 20, 21, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 20, 21, 11, 31, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 20, 21, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 20, 21, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 20, 21, 11, 30, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 33, 28, 8, 7, 32, 28, 20, 21, 11, 31, 7, 7, 14]),
    ]);
}

#[test]
fn reflow_round_trip_keeps_a_pending_survivor_separate() {
    run(&[
        both_record("ABC\r\nDEF\r\n"), // 0
        receive(b"\x1b[1;3HCD", "!![[CUP:1;3]]!!CD", ""), // 1
        Resize(2, 10, ""), // 2
        receive(b"\x1b[2;1H\x1b[M", "!![[CUP:2;1]]!!!![[DL]]!!", ""), // 3
        both_record("\r\n"), // 4
        Resize(3, 10, ""), // 5
        CheckCutoff, // 6
        Stop("", ""), // 7
        receive(b"\x1b[1;2H\x1b[K", "!![[CUP:1;2]]!!!![[EL]]!!", ""), // 8
    ], &[
        (3, 10, 100, &[0, 1, 2, 3, 4, 5, 2, 6, 7]),
        (3, 10, 100, &[0, 1, 2, 3, 8, 5, 2, 6, 7]),
        (3, 10, 100, &[0, 1, 2, 3, 8, 5, 6, 7]),
    ]);
}

#[test]
fn reflowed_edge_edits_keep_the_next_record_and_its_ending() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;4HQ", "!![[CUP:1;4]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "QY\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(5, 24, ""), // 5
        Resize(4, 24, ""), // 6
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 7
        CheckCutoff, // 8
        Stop("", "Z"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 12
        receive(b"\x1b[1;3HQ", "!![[CUP:1;3]]!!Q", ""), // 13
        Resize(3, 28, ""), // 14
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 15
        receive(b"\x1b[1;2H\t", "!![[CUP:1;2]]!!\t", ""), // 16
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 17
        receive(b"\x1b[1;2H\x1b[2X", "!![[CUP:1;2]]!!!![[ECH:2]]!!", ""), // 18
        receive("\x1b[1;2H界R".as_bytes(), "!![[CUP:1;2]]!!界R", ""), // 19
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "界RY\r\n"), // 20
        receive(b"\x1b[1;2HQ", "!![[CUP:1;2]]!!Q", ""), // 21
        Stop("", "Q\r\nZ"), // 22
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Q\r\nZ\r\n"), // 23
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Q\r\nZ\r\n"), // 24
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 25
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 26
        receive(b"\x1b[1;80HQ", "!![[CUP:1;80]]!!Q", ""), // 27
        Resize(81, 24, ""), // 28
        Resize(80, 24, ""), // 29
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 30
        receive(b"\x1b[1;40HQ", "!![[CUP:1;40]]!!Q", ""), // 31
        Resize(40, 28, ""), // 32
        receive(b"\x1b[1;40H\x1b[X", "!![[CUP:1;40]]!!!![[ECH]]!!", ""), // 33
        receive(b"\x1b[1;39H\t", "!![[CUP:1;39]]!!\t", ""), // 34
        receive(b"\x1b[1;39H\x1b[2X", "!![[CUP:1;39]]!!!![[ECH:2]]!!", ""), // 35
        receive("\x1b[1;39H界R".as_bytes(), "!![[CUP:1;39]]!!界R", ""), // 36
        receive(b"\x1b[1;39HQ", "!![[CUP:1;39]]!!Q", ""), // 37
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "Q Y\r\n"), // 38
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(40))), // 39
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("\t{}Y\r\n", " ".repeat(40))), // 40
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("界R{}Y\r\n", " ".repeat(39))), // 41
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 6, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 6, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 6, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 38, 4, 14, 15, 6, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 13, 38, 4, 14, 15, 6, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 38, 4, 14, 15, 6, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 14, 18, 6, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 14, 18, 6, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 14, 18, 6, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 14, 15, 6, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 14, 15, 6, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 16, 17, 4, 14, 15, 6, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 19, 20, 4, 14, 21, 6, 8, 8, 22]),
        (4, 24, 100, &[0, 1, 19, 20, 4, 14, 21, 6, 23, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 19, 20, 4, 14, 21, 6, 24, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 27, 3, 4, 28, 29, 30, 29, 8, 8, 9]),
        (80, 24, 100, &[25, 26, 27, 3, 4, 28, 29, 30, 29, 10, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 27, 3, 4, 28, 29, 30, 29, 12, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 31, 39, 4, 32, 33, 29, 8, 8, 9]),
        (80, 24, 100, &[25, 26, 31, 39, 4, 32, 33, 29, 10, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 31, 39, 4, 32, 33, 29, 12, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 34, 40, 4, 32, 35, 29, 8, 8, 9]),
        (80, 24, 100, &[25, 26, 34, 40, 4, 32, 35, 29, 10, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 34, 40, 4, 32, 35, 29, 12, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 34, 40, 4, 32, 33, 29, 8, 8, 9]),
        (80, 24, 100, &[25, 26, 34, 40, 4, 32, 33, 29, 10, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 34, 40, 4, 32, 33, 29, 12, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 36, 41, 4, 32, 37, 29, 8, 8, 22]),
        (80, 24, 100, &[25, 26, 36, 41, 4, 32, 37, 29, 23, 8, 8, 11]),
        (80, 24, 100, &[25, 26, 36, 41, 4, 32, 37, 29, 24, 8, 8, 11]),
    ]);
}

#[test]
fn repeated_reflow_during_an_edit_keeps_its_omitted_intervals() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive(b"\x1b[2;31HK\x1b[3;1HY", "!![[CUP:2;31]]!!K!![[CUP:3;1]]!!Y", ""), // 6
        CheckCutoff, // 7
        receive(b"\x1b[3;12HA", "!![[CUP:3;12]]!!A", ""), // 8
        Resize(81, 26, ""), // 9
        receive(b"\x1b[2;11H\x1b[X", "!![[CUP:2;11]]!!!![[ECH]]!!", ""), // 10
        Resize(80, 24, ""), // 11
        Stop("", "K         Y\r\nZ"), // 12
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 13
        Stop("", ""), // 14
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 15
        Resize(80, 26, ""), // 16
        receive(b"\x1b[2;32HJ\x1b[2;36H \x1b[2;39HK\x1b[3;1HY", "!![[CUP:2;32]]!!J!![[CUP:2;36]]!! !![[CUP:2;39]]!!K!![[CUP:3;1]]!!Y", ""), // 17
        receive(b"\x1b[2;32H\x1b[X\x1b[2;33H\x1b[X", "!![[CUP:2;32]]!!!![[ECH]]!!!![[CUP:2;33]]!!!![[ECH]]!!", ""), // 18
        Resize(77, 26, ""), // 19
        receive(b"\x1b[1;74H\x1b[X\x1b[1;75H\x1b[X\x1b[1;76H\x1b[X", "!![[CUP:1;74]]!!!![[ECH]]!!!![[CUP:1;75]]!!!![[ECH]]!!!![[CUP:1;76]]!!!![[ECH]]!!", ""), // 20
        Resize(76, 26, ""), // 21
        Pause("", "K         Y\r\nZ"), // 22
        Resume, // 23
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 24
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 25
        Pause("", "J      K Y\r\nZ"), // 26
        Stop("", "K Y\r\nZ"), // 27
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K Y\r\nZ\r\n"), // 28
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K Y\r\nZ\r\n"), // 29
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 16, 9, 10, 11, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 16, 9, 10, 11, 13, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 16, 9, 10, 11, 15, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 18, 19, 20, 11, 7, 7, 27]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 18, 19, 20, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 18, 19, 20, 11, 29, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 18, 19, 21, 19, 20, 11, 7, 7, 27]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 18, 19, 21, 19, 20, 11, 28, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 18, 19, 21, 19, 20, 11, 29, 7, 7, 14]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 22, 23, 8, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 22, 23, 8, 9, 10, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 22, 23, 8, 9, 10, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 22, 23, 8, 9, 16, 9, 10, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 22, 23, 8, 9, 16, 9, 10, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 22, 23, 8, 9, 16, 9, 10, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 26, 23, 18, 19, 20, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 26, 23, 18, 19, 20, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 26, 23, 18, 19, 20, 11, 25, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 26, 23, 18, 19, 21, 19, 20, 11, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 26, 23, 18, 19, 21, 19, 20, 11, 24, 7, 7, 14]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 17, 7, 26, 23, 18, 19, 21, 19, 20, 11, 25, 7, 7, 14]),
    ]);
}

#[test]
fn resize_after_editing_a_shortened_row_keeps_its_pending_prefix() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        Resize(4, 24, ""), // 4
        receive(b"\x1b[1;4HZZ\x1b[2;1H\x1b[X\x1b[3;1H\x1b[M\x1b[2;1H!", "!![[CUP:1;4]]!!ZZ!![[CUP:2;1]]!!!![[ECH]]!!!![[CUP:3;1]]!!!![[DL]]!!!![[CUP:2;1]]!!", ""), // 5
        CheckCutoff, // 6
        Stop("!![[FRG:hex=21]]!!", "Z!"), // 7
        SplitReceive(b"\x1b[2;1H\r\n", "!", "", "!![[CUP:2;1]]!!\r\n", "Z!\r\n"), // 8
        Stop("", ""), // 9
        Resize(5, 24, ""), // 10
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 11
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 12
        Resize(82, 24, ""), // 13
        Resize(80, 24, ""), // 14
        receive(b"\x1b[1;80HZZ\x1b[2;1H\x1b[X\x1b[3;1H\x1b[M\x1b[2;1H!", "!![[CUP:1;80]]!!ZZ!![[CUP:2;1]]!!!![[ECH]]!!!![[CUP:3;1]]!!!![[DL]]!!!![[CUP:2;1]]!!", ""), // 15
        Resize(81, 24, ""), // 16
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 8, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 8, 6, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 4, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 10, 4, 8, 6, 9]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 6, 6, 7]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 8, 6, 9]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 16, 6, 6, 7]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 16, 8, 6, 9]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 16, 14, 6, 6, 7]),
        (80, 24, 100, &[11, 12, 13, 3, 14, 15, 16, 14, 8, 6, 9]),
    ]);
}

#[test]
fn resize_after_revisiting_a_submitted_edge_keeps_the_pending_middle() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(6, 24, ""), // 2
        receive(b"\x1b[2;1H\x1b[L\x1b[2;1H\n", "!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:2;1]]!!\n", "AC\n"), // 3
        receive(b"\x1b[2;6HQ \x1b[1;6HFF\x1b[H\n", "!![[CUP:2;6]]!!Q !![[CUP:1;6]]!!FF!![[CUP]]!!\n", "FF    Q \n"), // 4
        Resize(4, 24, ""), // 5
        CheckCutoff, // 6
        Stop("", ""), // 7
        Resize(7, 24, ""), // 8
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 9
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 10
        Resize(82, 24, ""), // 11
        receive(b"\x1b[2;82HQ \x1b[1;82HFF\x1b[H\n", "!![[CUP:2;82]]!!Q !![[CUP:1;82]]!!FF!![[CUP]]!!\n", &["FF", " ".repeat(80).as_str(), "Q \n"].concat()), // 12
        Resize(80, 24, ""), // 13
        Resize(83, 24, ""), // 14
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 2, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 8, 6, 6, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 8, 2, 6, 6, 7]),
        (80, 24, 100, &[9, 10, 11, 3, 12, 13, 6, 6, 7]),
        (80, 24, 100, &[9, 10, 11, 3, 12, 13, 11, 6, 6, 7]),
        (80, 24, 100, &[9, 10, 11, 3, 12, 14, 6, 6, 7]),
        (80, 24, 100, &[9, 10, 11, 3, 12, 14, 11, 6, 6, 7]),
    ]);
}

#[test]
fn resize_preserves_a_submitted_inserted_row_and_pending_lower_body() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!", ""), // 1
        both_record(""), // 2
        Resize(6, 24, ""), // 3
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 4
        CheckCutoff, // 5
        Stop("", ""), // 6
        both_record("QQQ\r\n"), // 7
        Resize(2, 24, ""), // 8
        Resize(4, 24, ""), // 9
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 10
        Resize(82, 24, ""), // 11
        both_record(&["Q".repeat(41).as_str(), "\r\n"].concat()), // 12
        Resize(40, 24, ""), // 13
        Resize(80, 24, ""), // 14
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 7, 8, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 7, 8, 9, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 7, 5, 5, 6]),
        (80, 24, 100, &[10, 1, 2, 11, 4, 5, 5, 6]),
        (80, 24, 100, &[10, 1, 2, 4, 5, 5, 6]),
        (80, 24, 100, &[10, 1, 12, 13, 5, 5, 6]),
        (80, 24, 100, &[10, 1, 12, 13, 14, 5, 5, 6]),
        (80, 24, 100, &[10, 1, 12, 5, 5, 6]),
    ]);
}

#[test]
fn resizing_keeps_internal_padding_before_a_format_at_the_wrap_boundary() {
    run_sequence(80, 100, 100, &[
        both_record(&["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\n", "C".repeat(80).as_str(), "\r\n"].concat()),
        receive("\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M\x1b[1;2H\x1b[79X\x1b[1;80H\u{feff}".as_bytes(), "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!!![[CUP:1;2]]!!!![[ECH:79]]!!!![[CUP:1;80]]!!\u{feff}", ""),
        Resize(79, 100, ""),
        CheckCutoff,
        Stop("", "\u{feff} C"),
    ]);
}

#[test]
fn resplitting_a_received_wrap_retains_both_pending_fragments() {
    run(&[
        both_record("AAAABBBBCCCC\r\n"), // 0
        receive(b"\x1b[2H+\x1b[2H\x1b[2L\x1b[4H\x1b[K\x1b[5;4H*\x1b[3S\x1b[2H\x1b[L", "!![[CUP:2]]!!+!![[CUP:2]]!!!![[IL:2]]!!!![[CUP:4]]!!!![[EL]]!!!![[CUP:5;4]]!!*!![[SU:3]]!!!![[CUP:2]]!!!![[IL]]!!", ""), // 1
        receive(b"\x1b[Hxxxx\x1b[H\r\n", "!![[CUP]]!!xxxx!![[CUP]]!!\r\n", "xxxx\r\n*\r\n"), // 2
        receive(b"\x1b[1;4HxYZ\x1b[2H\x1b[L", "!![[CUP:1;4]]!!xYZ!![[CUP:2]]!!!![[IL]]!!", ""), // 3
        both_record(""), // 4
        CheckCutoff, // 5
        Stop("", "x\r\nYZ"), // 6
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "x\r\nYZ\r\n"), // 7
        Stop("", ""), // 8
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "x\r\nYZ\r\n"), // 9
        receive(b"\x1b[Hq\x1b[Hx", "!![[CUP]]!!q!![[CUP]]!!x", ""), // 10
        Stop("", "xx\r\nYZ"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "xx\r\nYZ\r\n"), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "xx\r\nYZ\r\n"), // 13
        receive(b"\x1b[3Hqqqq", "!![[CUP:3]]!!qqqq", ""), // 14
        Stop("", "x\r\nqqqq"), // 15
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "x\r\nqqqq\r\n"), // 16
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "x\r\nqqqq\r\n"), // 17
        receive(b"\x1b[3H\x1b[K\x1b[1;2r\x1b[T\x1b[r\x1b[3HCCC*\x1b[3H\r\n", "!![[CUP:3]]!!!![[EL]]!!!![[CSI:\"1;2r\"]]!!!![[SD]]!!!![[CSI:\"r\"]]!!!![[CUP:3]]!!CCC*!![[CUP:3]]!!\r\n", "CCC*\r\n"), // 18
        receive(b"\x1b[2HQQQQC\x1b[2HZ\x1b[3H\x1b[L", "!![[CUP:2]]!!QQQQC!![[CUP:2]]!!Z!![[CUP:3]]!!!![[IL]]!!", ""), // 19
        Stop("", "ZQQQ\r\nC"), // 20
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "ZQQQ\r\nC\r\n"), // 21
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", "ZQQQ\r\nC\r\n"), // 22
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "C".repeat(80).as_str(), "\r\n"].concat()), // 23
        receive(b"\x1b[2H+\x1b[2H\x1b[2L\x1b[4H\x1b[K\x1b[5;80H*\x1b[3S\x1b[2H\x1b[L", "!![[CUP:2]]!!+!![[CUP:2]]!!!![[IL:2]]!!!![[CUP:4]]!!!![[EL]]!!!![[CUP:5;80]]!!*!![[SU:3]]!!!![[CUP:2]]!!!![[IL]]!!", ""), // 24
        receive(["\x1b[H", "x".repeat(80).as_str(), "\x1b[H\r\n"].concat().as_bytes(), &["!![[CUP]]!!", "x".repeat(80).as_str(), "!![[CUP]]!!\r\n"].concat(), &["x".repeat(80).as_str(), "\r\n*\r\n"].concat()), // 25
        receive(b"\x1b[1;80HxYZ\x1b[2H\x1b[L", "!![[CUP:1;80]]!!xYZ!![[CUP:2]]!!!![[IL]]!!", ""), // 26
        receive(["\x1b[3H", "q".repeat(80).as_str()].concat().as_bytes(), &["!![[CUP:3]]!!", "q".repeat(80).as_str()].concat(), ""), // 27
        Stop("", &["x\r\n", "q".repeat(80).as_str()].concat()), // 28
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", &["x\r\n", "q".repeat(80).as_str(), "\r\n"].concat()), // 29
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", &["x\r\n", "q".repeat(80).as_str(), "\r\n"].concat()), // 30
        receive(["\x1b[3H\x1b[K\x1b[1;2r\x1b[T\x1b[r\x1b[3H", "C".repeat(79).as_str(), "*\x1b[3H\r\n"].concat().as_bytes(), &["!![[CUP:3]]!!!![[EL]]!!!![[CSI:\"1;2r\"]]!!!![[SD]]!!!![[CSI:\"r\"]]!!!![[CUP:3]]!!", "C".repeat(79).as_str(), "*!![[CUP:3]]!!\r\n"].concat(), &["C".repeat(79).as_str(), "*\r\n"].concat()), // 31
        receive(["\x1b[2H", "Q".repeat(80).as_str(), "C\x1b[2HZ\x1b[3H\x1b[L"].concat().as_bytes(), &["!![[CUP:2]]!!", "Q".repeat(80).as_str(), "C!![[CUP:2]]!!Z!![[CUP:3]]!!!![[IL]]!!"].concat(), ""), // 32
        Stop("", &["Z", "Q".repeat(79).as_str(), "\r\nC"].concat()), // 33
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", &["Z", "Q".repeat(79).as_str(), "\r\nC\r\n"].concat()), // 34
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", &["Z", "Q".repeat(79).as_str(), "\r\nC\r\n"].concat()), // 35
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 5, 6]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 7, 5, 5, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 9, 5, 5, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 10, 5, 5, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 10, 12, 5, 5, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 10, 13, 5, 5, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 14, 5, 5, 15]),
        (4, 24, 100, &[0, 1, 2, 3, 14, 16, 5, 5, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 14, 17, 5, 5, 8]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 5, 5, 20]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 21, 5, 5, 8]),
        (4, 24, 100, &[0, 1, 18, 19, 4, 22, 5, 5, 8]),
        (80, 24, 100, &[23, 24, 25, 26, 4, 5, 5, 6]),
        (80, 24, 100, &[23, 24, 25, 26, 4, 7, 5, 5, 8]),
        (80, 24, 100, &[23, 24, 25, 26, 4, 9, 5, 5, 8]),
        (80, 24, 100, &[23, 24, 25, 26, 10, 5, 5, 11]),
        (80, 24, 100, &[23, 24, 25, 26, 10, 12, 5, 5, 8]),
        (80, 24, 100, &[23, 24, 25, 26, 10, 13, 5, 5, 8]),
        (80, 24, 100, &[23, 24, 25, 26, 27, 5, 5, 28]),
        (80, 24, 100, &[23, 24, 25, 26, 27, 29, 5, 5, 8]),
        (80, 24, 100, &[23, 24, 25, 26, 27, 30, 5, 5, 8]),
        (80, 24, 100, &[23, 24, 31, 32, 4, 5, 5, 33]),
        (80, 24, 100, &[23, 24, 31, 32, 4, 34, 5, 5, 8]),
        (80, 24, 100, &[23, 24, 31, 32, 4, 35, 5, 5, 8]),
    ]);
}

#[test]
fn restoring_a_saved_wrap_after_ind_leaves_no_pending_recording() {
    run_sequence(3, 7, 100, &[
        both_record("AAABBB\r\n"),
        receive(b"\x1b[H!\x1b[H\x1bD\x1b[HA\x1b[1;3HAB", "!![[CUP]]!!!!![[CUP]]!!!![[ESC:\"D\"]]!!!![[CUP]]!!A!![[CUP:1;3]]!!AB", ""),
        CheckCutoff,
        Stop("", "AAB"),
    ]);
}

#[test]
fn restoring_an_erased_suffix_through_a_new_wrap_keeps_the_recorded_version() {
    run(&[
        both_record("ABCDEFGHIJ\r\n"), // 0
        receive(b"\x1b[1;5H\x1b[K", "!![[CUP:1;5]]!!!![[EL]]!!", ""), // 1
        Resize(6, 6, ""), // 2
        receive(b"\x1b[1;5HEFGHIJ", "!![[CUP:1;5]]!!EFGHIJ", ""), // 3
        verbatim("\r\n", "EFGHIJ\r\n"), // 4
        Stop("", ""), // 5
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "EFGHIJ"), // 6
        receive(["\x1bE", "q".repeat(600).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "q".repeat(600).as_str()].concat(), &["EFGHIJ\r\n", "q".repeat(552).as_str()].concat()), // 7
        Stop("", &"q".repeat(48)), // 8
        Resize(10, 6, ""), // 9
        receive(["\x1bE", "q".repeat(1000).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "q".repeat(1000).as_str()].concat(), &["EFGHIJ\r\n", "q".repeat(930).as_str()].concat()), // 10
        Stop("", &"q".repeat(70)), // 11
        Resize(12, 6, ""), // 12
        receive(["\x1bE", "q".repeat(1200).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "q".repeat(1200).as_str()].concat(), &["EFGHIJ\r\n", "q".repeat(1116).as_str()].concat()), // 13
        Stop("", &"q".repeat(84)), // 14
    ], &[
        (12, 6, 100, &[0, 1, 2, 3, 4, 5]),
        (12, 6, 100, &[0, 1, 2, 3, 6, 5]),
        (12, 6, 100, &[0, 1, 2, 3, 7, 8]),
        (12, 6, 100, &[0, 1, 9, 3, 4, 5]),
        (12, 6, 100, &[0, 1, 9, 3, 6, 5]),
        (12, 6, 100, &[0, 1, 9, 3, 10, 11]),
        (12, 6, 100, &[0, 1, 12, 3, 4, 5]),
        (12, 6, 100, &[0, 1, 12, 3, 6, 5]),
        (12, 6, 100, &[0, 1, 12, 3, 13, 14]),
    ]);
}

#[test]
fn restoring_recorded_text_after_reflow_keeps_the_original_submission() {
    run(&[
        both_record("ABCDEFGHIJ\r\n"), // 0
        receive(b"\x1b[2;1HZ", "!![[CUP:2;1]]!!Z", ""), // 1
        Resize(6, 6, ""), // 2
        receive(b"\x1b[1;5HE\x1b[2;1H", "!![[CUP:1;5]]!!E!![[CUP:2;1]]!!", ""), // 3
        verbatim("\r\n", "E\r\n"), // 4
        Stop("", ""), // 5
        receive(b"\x1b[?1049h\x1b[?1049l", "!![[SM:?1049]]!!!![[RM:?1049]]!!", "E"), // 6
        receive(["\x1bE", "a".repeat(600).as_str()].concat().as_bytes(), &["!![[ESC:\"E\"]]!!", "a".repeat(600).as_str()].concat(), &["E\r\n", "a".repeat(552).as_str()].concat()), // 7
        Stop("", &"a".repeat(48)), // 8
    ], &[
        (4, 6, 100, &[0, 1, 2, 3, 4, 5]),
        (4, 6, 100, &[0, 1, 2, 3, 6, 5]),
        (4, 6, 100, &[0, 1, 2, 3, 7, 8]),
    ]);
}

#[test]
fn resuming_text_does_not_exclude_an_erased_wrapped_line() {
    run(&[
        Pause("", ""), // 0
        Feed(0, b"AAAAA\x1b[H\x1b[2J", "", ""), // 1
        Resume, // 2
        both_record("Z\r\n"), // 3
        Stop("", ""), // 4
        receive(b"Z\x1b[?1049h", "Z!![[SM:?1049]]!!", "Z"), // 5
        Feed(0, ["A".repeat(81).as_str(), "\x1b[H\x1b[2J"].concat().as_bytes(), "", ""), // 6
    ], &[
        (4, 5, 100, &[0, 1, 2, 3, 4]),
        (4, 5, 100, &[0, 1, 2, 5, 4]),
        (80, 5, 100, &[0, 6, 2, 3, 4]),
        (80, 5, 100, &[0, 6, 2, 5, 4]),
    ]);
}

#[test]
fn returning_to_original_width_keeps_the_revision_after_ind_and_an_inserted_blank() {
    run(&[
        receive(b"AAAA\r\nBBBB\r\nC\x1b[2CX\r\n", "AAAA\r\nBBBB\r\nC!![[CUF:2]]!!X\r\n", "AAAA\r\nBBBB\r\nC  X\r\n"), // 0
        receive(b"\x1b[1;4HAB\x1b[2;4HBC\x1b[2;1H\x1b[M", "!![[CUP:1;4]]!!AB!![[CUP:2;4]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 1
        Resize(5, 24, ""), // 2
        receive(b"\x1b[2;2H?", "!![[CUP:2;2]]!!?", ""), // 3
        CheckCutoff, // 4
        receive(b"\x1b[3;1H\n", "!![[CUP:3;1]]!!\n", "AC ?\n"), // 5
        receive(b"\x1b[2;5HFF", "!![[CUP:2;5]]!!FF", ""), // 6
        receive(b"\x1b[2;1H\x1bD\x1b[2;1H\x1b[L", "!![[CUP:2;1]]!!!![[ESC:\"D\"]]!!!![[CUP:2;1]]!!!![[IL]]!!", ""), // 7
        Stop("", "F\r\nF"), // 8
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "F\r\nF\r\n"), // 9
        Stop("", ""), // 10
        Resize(6, 24, ""), // 11
        receive(["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC\x1b[78CX\r\n"].concat().as_bytes(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC!![[CUF:78]]!!X\r\n"].concat(), &["A".repeat(80).as_str(), "\r\n", "B".repeat(80).as_str(), "\r\nC", " ".repeat(78).as_str(), "X\r\n"].concat()), // 12
        receive(b"\x1b[1;80HAB\x1b[2;80HBC\x1b[2;1H\x1b[M", "!![[CUP:1;80]]!!AB!![[CUP:2;80]]!!BC!![[CUP:2;1]]!!!![[DL]]!!", ""), // 13
        Resize(81, 24, ""), // 14
        receive(b"\x1b[2;81HFF", "!![[CUP:2;81]]!!FF", ""), // 15
        Resize(82, 24, ""), // 16
        Pause("", "AC ?"), // 17
        Resume, // 18
        receive(b"\x1b[3;1H\n", "!![[CUP:3;1]]!!\n", "\n"), // 19
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 4, 4, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 9, 4, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 4, 4, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 9, 4, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 2, 4, 4, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 11, 2, 9, 4, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 5, 15, 7, 4, 4, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 5, 15, 7, 9, 4, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 5, 15, 7, 16, 4, 4, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 5, 15, 7, 16, 9, 4, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 5, 15, 7, 16, 14, 4, 4, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 5, 15, 7, 16, 14, 9, 4, 10]),
        // These paths pause and resume after cutoff preflight.
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 19, 6, 7, 4, 4, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 19, 6, 7, 9, 4, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 19, 6, 7, 11, 4, 4, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 19, 6, 7, 11, 9, 4, 10]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 19, 6, 7, 11, 2, 4, 4, 8]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 17, 18, 19, 6, 7, 11, 2, 9, 4, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 17, 18, 19, 15, 7, 4, 4, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 17, 18, 19, 15, 7, 9, 4, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 17, 18, 19, 15, 7, 16, 4, 4, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 17, 18, 19, 15, 7, 16, 9, 4, 10]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 17, 18, 19, 15, 7, 16, 14, 4, 4, 8]),
        (80, 24, 100, &[12, 13, 14, 3, 4, 17, 18, 19, 15, 7, 16, 14, 9, 4, 10]),
    ]);
}

#[test]
fn splitting_a_style_only_wrap_keeps_the_boundary_with_the_recorded_text() {
    run(&[
        both_record("A\r\n"), // 0
        receive(b"\x1b[1;2H\x1b[41m\x1b[K", "!![[CUP:1;2]]!!!![[SGR:41]]!!!![[EL]]!!", ""), // 1
        Resize(3, 5, ""), // 2
        receive(b"\x1b[2;4r\x1b[T", "!![[CSI:\"2;4r\"]]!!!![[SD]]!!", ""), // 3
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 4
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 5
        Stop("", ""), // 6
        receive(b"\x1b[H\x1bD", "!![[CUP]]!!!![[ESC:\"D\"]]!!", ""), // 7
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 8
        Resize(40, 5, ""), // 9
    ], &[
        (4, 5, 100, &[0, 1, 2, 3, 4, 5, 6]),
        (4, 5, 100, &[0, 1, 2, 7, 4, 8, 6]),
        (80, 5, 100, &[0, 1, 9, 3, 4, 5, 6]),
        (80, 5, 100, &[0, 1, 9, 7, 4, 8, 6]),
    ]);
}

#[test]
fn splitting_surviving_wrap_rows_retains_the_shortened_text_revision() {
    run(&[
        both_record("ABCDEF\r\n"), // 0
        receive(b"\x1b[2;1H\x1b[K", "!![[CUP:2;1]]!!!![[EL]]!!", ""), // 1
        receive(b"\x1b[2;4r\x1b[T", "!![[CSI:\"2;4r\"]]!!!![[SD]]!!", ""), // 2
        receive(b"\x1b[H\r\n", "!![[CUP]]!!\r\n", "\r\n"), // 3
        Stop("", ""), // 4
        receive(b"\x1b[?1049h", "!![[SM:?1049]]!!", ""), // 5
        receive(b"\x1b[H\x1bE", "!![[CUP]]!!!![[ESC:\"E\"]]!!", ""), // 6
    ], &[
        (3, 5, 100, &[0, 1, 2, 3, 4]),
        (3, 5, 100, &[0, 1, 2, 5, 4]),
        (3, 5, 100, &[0, 1, 6, 3, 4]),
        (3, 5, 100, &[0, 1, 6, 5, 4]),
    ]);
}

#[test]
fn surviving_columns_keep_received_spaces_when_an_erase_crosses_reflow() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive(b"\x1b[2;32HJ\x1b[2;36H \x1b[2;38HK\x1b[3;1HY", "!![[CUP:2;32]]!!J!![[CUP:2;36]]!! !![[CUP:2;38]]!!K!![[CUP:3;1]]!!Y", ""), // 6
        receive(b"\x1b[2;32H\x1b[5X", "!![[CUP:2;32]]!!!![[ECH:5]]!!", ""), // 7
        Resize(80, 24, ""), // 8
        CheckCutoff, // 9
        Stop("", "K  Y\r\nZ"), // 10
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K  Y\r\nZ\r\n"), // 11
        Stop("", ""), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "K  Y\r\nZ\r\n"), // 13
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K  Y\r\nZ\r\n"), // 14
        receive(b"\x1b[2;32H\x1b[X", "!![[CUP:2;32]]!!!![[ECH]]!!", ""), // 15
        receive(b"\x1b[2;33H\x1b[X", "!![[CUP:2;33]]!!!![[ECH]]!!", ""), // 16
        receive(b"\x1b[2;34H\x1b[X", "!![[CUP:2;34]]!!!![[ECH]]!!", ""), // 17
        receive(b"\x1b[2;35H\x1b[X", "!![[CUP:2;35]]!!!![[ECH]]!!", ""), // 18
        receive(b"\x1b[2;36H\x1b[X", "!![[CUP:2;36]]!!!![[ECH]]!!", ""), // 19
        Resize(77, 28, ""), // 20
        receive(b"\x1b[1;72H\x1b[5X", "!![[CUP:1;72]]!!!![[ECH:5]]!!", ""), // 21
        receive(b"\x1b[1;72H\x1b[X", "!![[CUP:1;72]]!!!![[ECH]]!!", ""), // 22
        receive(b"\x1b[1;73H\x1b[X", "!![[CUP:1;73]]!!!![[ECH]]!!", ""), // 23
        receive(b"\x1b[1;74H\x1b[X", "!![[CUP:1;74]]!!!![[ECH]]!!", ""), // 24
        receive(b"\x1b[1;75H\x1b[X", "!![[CUP:1;75]]!!!![[ECH]]!!", ""), // 25
        receive(b"\x1b[1;76H\x1b[X", "!![[CUP:1;76]]!!!![[ECH]]!!", ""), // 26
        Resize(80, 28, ""), // 27
        receive(b"\x1b[2;32HJ\x1b[2;36H \x1b[2;38HK \x1b[3;1HX", "!![[CUP:2;32]]!!J!![[CUP:2;36]]!! !![[CUP:2;38]]!!K !![[CUP:3;1]]!!X", ""), // 28
        Stop("", "K  X\r\nZ"), // 29
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K  X\r\nZ\r\n"), // 30
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "K  X\r\nZ\r\n"), // 31
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K  X\r\nZ\r\n"), // 32
        Pause("", "J     K  Y\r\nZ"), // 33
        Resume, // 34
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 35
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 36
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 37
        Pause("", "J     K  X\r\nZ"), // 38
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 15, 16, 17, 18, 19, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 15, 16, 17, 18, 19, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 15, 16, 17, 18, 19, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 15, 16, 17, 18, 19, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 19, 18, 17, 16, 15, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 19, 18, 17, 16, 15, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 19, 18, 17, 16, 15, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 19, 18, 17, 16, 15, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 21, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 21, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 21, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 21, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 22, 23, 24, 25, 26, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 22, 23, 24, 25, 26, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 22, 23, 24, 25, 26, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 22, 23, 24, 25, 26, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 26, 25, 24, 23, 22, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 26, 25, 24, 23, 22, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 26, 25, 24, 23, 22, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 20, 26, 25, 24, 23, 22, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 21, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 21, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 21, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 21, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 22, 23, 24, 25, 26, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 22, 23, 24, 25, 26, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 22, 23, 24, 25, 26, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 22, 23, 24, 25, 26, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 26, 25, 24, 23, 22, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 26, 25, 24, 23, 22, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 26, 25, 24, 23, 22, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 27, 26, 25, 24, 23, 22, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 7, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 7, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 7, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 7, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 15, 16, 17, 18, 19, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 15, 16, 17, 18, 19, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 15, 16, 17, 18, 19, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 15, 16, 17, 18, 19, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 19, 18, 17, 16, 15, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 19, 18, 17, 16, 15, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 19, 18, 17, 16, 15, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 19, 18, 17, 16, 15, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 21, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 21, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 21, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 21, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 22, 23, 24, 25, 26, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 22, 23, 24, 25, 26, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 22, 23, 24, 25, 26, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 22, 23, 24, 25, 26, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 26, 25, 24, 23, 22, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 26, 25, 24, 23, 22, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 26, 25, 24, 23, 22, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 20, 26, 25, 24, 23, 22, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 21, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 21, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 21, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 21, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 22, 23, 24, 25, 26, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 22, 23, 24, 25, 26, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 22, 23, 24, 25, 26, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 22, 23, 24, 25, 26, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 26, 25, 24, 23, 22, 8, 9, 9, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 26, 25, 24, 23, 22, 8, 11, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 26, 25, 24, 23, 22, 8, 13, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 27, 26, 25, 24, 23, 22, 8, 14, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 7, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 7, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 7, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 7, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 15, 16, 17, 18, 19, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 15, 16, 17, 18, 19, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 15, 16, 17, 18, 19, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 15, 16, 17, 18, 19, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 19, 18, 17, 16, 15, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 19, 18, 17, 16, 15, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 19, 18, 17, 16, 15, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 19, 18, 17, 16, 15, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 21, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 21, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 21, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 21, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 22, 23, 24, 25, 26, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 22, 23, 24, 25, 26, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 22, 23, 24, 25, 26, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 22, 23, 24, 25, 26, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 26, 25, 24, 23, 22, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 26, 25, 24, 23, 22, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 26, 25, 24, 23, 22, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 20, 26, 25, 24, 23, 22, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 21, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 21, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 21, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 21, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 22, 23, 24, 25, 26, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 22, 23, 24, 25, 26, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 22, 23, 24, 25, 26, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 22, 23, 24, 25, 26, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 26, 25, 24, 23, 22, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 26, 25, 24, 23, 22, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 26, 25, 24, 23, 22, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 27, 26, 25, 24, 23, 22, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 7, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 7, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 7, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 7, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 15, 16, 17, 18, 19, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 15, 16, 17, 18, 19, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 15, 16, 17, 18, 19, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 15, 16, 17, 18, 19, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 19, 18, 17, 16, 15, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 19, 18, 17, 16, 15, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 19, 18, 17, 16, 15, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 19, 18, 17, 16, 15, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 21, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 21, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 21, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 21, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 22, 23, 24, 25, 26, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 22, 23, 24, 25, 26, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 22, 23, 24, 25, 26, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 22, 23, 24, 25, 26, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 26, 25, 24, 23, 22, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 26, 25, 24, 23, 22, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 26, 25, 24, 23, 22, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 20, 26, 25, 24, 23, 22, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 21, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 21, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 21, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 21, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 22, 23, 24, 25, 26, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 22, 23, 24, 25, 26, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 22, 23, 24, 25, 26, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 22, 23, 24, 25, 26, 8, 32, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 26, 25, 24, 23, 22, 8, 9, 9, 29]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 26, 25, 24, 23, 22, 8, 30, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 26, 25, 24, 23, 22, 8, 31, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 27, 26, 25, 24, 23, 22, 8, 32, 9, 9, 12]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 7, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 7, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 7, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 7, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 15, 16, 17, 18, 19, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 15, 16, 17, 18, 19, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 15, 16, 17, 18, 19, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 15, 16, 17, 18, 19, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 19, 18, 17, 16, 15, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 19, 18, 17, 16, 15, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 19, 18, 17, 16, 15, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 19, 18, 17, 16, 15, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 21, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 21, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 21, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 21, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 22, 23, 24, 25, 26, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 22, 23, 24, 25, 26, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 22, 23, 24, 25, 26, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 22, 23, 24, 25, 26, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 26, 25, 24, 23, 22, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 26, 25, 24, 23, 22, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 26, 25, 24, 23, 22, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 20, 26, 25, 24, 23, 22, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 21, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 21, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 21, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 21, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 22, 23, 24, 25, 26, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 22, 23, 24, 25, 26, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 22, 23, 24, 25, 26, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 22, 23, 24, 25, 26, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 26, 25, 24, 23, 22, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 26, 25, 24, 23, 22, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 26, 25, 24, 23, 22, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 9, 33, 34, 27, 26, 25, 24, 23, 22, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 7, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 7, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 7, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 7, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 15, 16, 17, 18, 19, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 15, 16, 17, 18, 19, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 15, 16, 17, 18, 19, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 15, 16, 17, 18, 19, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 19, 18, 17, 16, 15, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 19, 18, 17, 16, 15, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 19, 18, 17, 16, 15, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 19, 18, 17, 16, 15, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 21, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 21, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 21, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 21, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 22, 23, 24, 25, 26, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 22, 23, 24, 25, 26, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 22, 23, 24, 25, 26, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 22, 23, 24, 25, 26, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 26, 25, 24, 23, 22, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 26, 25, 24, 23, 22, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 26, 25, 24, 23, 22, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 20, 26, 25, 24, 23, 22, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 21, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 21, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 21, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 21, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 22, 23, 24, 25, 26, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 22, 23, 24, 25, 26, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 22, 23, 24, 25, 26, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 22, 23, 24, 25, 26, 8, 37, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 26, 25, 24, 23, 22, 8, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 26, 25, 24, 23, 22, 8, 35, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 26, 25, 24, 23, 22, 8, 36, 9, 9, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 28, 9, 38, 34, 27, 26, 25, 24, 23, 22, 8, 37, 9, 9, 12]),
    ]);
}

#[test]
fn surviving_positions_do_not_depend_on_glyph_width_or_initial_write_order() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive("\x1b[2;31HK\x1b[3;1H界".as_bytes(), "!![[CUP:2;31]]!!K!![[CUP:3;1]]!!界", ""), // 6
        CheckCutoff, // 7
        receive(b"\x1b[3;5HA\x1b[3;5H\x1b[X", "!![[CUP:3;5]]!!A!![[CUP:3;5]]!!!![[ECH]]!!", ""), // 8
        Resize(80, 24, ""), // 9
        Stop("", "K         界\r\nZ"), // 10
        receive(b"\x1b[2;31HK\x1b[3;1HX ", "!![[CUP:2;31]]!!K!![[CUP:3;1]]!!X ", ""), // 11
        Stop("", "K         X \r\nZ"), // 12
        receive("\x1b[2;36H \x1b[3;1HX 界".as_bytes(), "!![[CUP:2;36]]!! !![[CUP:3;1]]!!X 界", ""), // 13
        receive(b"\x1b[3;2H\x1b[X", "!![[CUP:3;2]]!!!![[ECH]]!!", ""), // 14
        Stop("", "     X 界\r\nZ"), // 15
        receive(b"\x1b[2;36H \x1b[3;1HX V ", "!![[CUP:2;36]]!! !![[CUP:3;1]]!!X V ", ""), // 16
        receive(b"\x1b[2;36H\x1b[5X\x1b[3;2H\x1b[X", "!![[CUP:2;36]]!!!![[ECH:5]]!!!![[CUP:3;2]]!!!![[ECH]]!!", ""), // 17
        Stop("", "X V \r\nZ"), // 18
        receive(b"\x1b[2;36H \x1b[2;38HJ\x1b[2;39HK\x1b[3;1HY", "!![[CUP:2;36]]!! !![[CUP:2;38]]!!J!![[CUP:2;39]]!!K!![[CUP:3;1]]!!Y", ""), // 19
        receive(b"\x1b[2;36H\x1b[X\x1b[2;37H\x1b[X\x1b[2;38H\x1b[X", "!![[CUP:2;36]]!!!![[ECH]]!!!![[CUP:2;37]]!!!![[ECH]]!!!![[CUP:2;38]]!!!![[ECH]]!!", ""), // 20
        Stop("", "K Y\r\nZ"), // 21
        receive(b"\x1b[2;39HK\x1b[2;38HJ\x1b[2;36H \x1b[3;1HY", "!![[CUP:2;39]]!!K!![[CUP:2;38]]!!J!![[CUP:2;36]]!! !![[CUP:3;1]]!!Y", ""), // 22
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         界\r\nZ\r\n"), // 23
        Stop("", ""), // 24
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         X \r\nZ\r\n"), // 25
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "     X 界\r\nZ\r\n"), // 26
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "X V \r\nZ\r\n"), // 27
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K Y\r\nZ\r\n"), // 28
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "K         界\r\nZ\r\n"), // 29
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "K         X \r\nZ\r\n"), // 30
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "     X 界\r\nZ\r\n"), // 31
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "X V \r\nZ\r\n"), // 32
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "K Y\r\nZ\r\n"), // 33
        Pause("", "K         界\r\nZ"), // 34
        Resume, // 35
        Pause("", "K         X \r\nZ"), // 36
        Pause("", "     X 界\r\nZ"), // 37
        Pause("", "     X V \r\nZ"), // 38
        Pause("", "  JK Y\r\nZ"), // 39
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 40
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 41
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 7, 7, 10]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 11, 7, 8, 9, 7, 7, 12]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 14, 9, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 16, 7, 17, 9, 7, 7, 18]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 19, 7, 20, 9, 7, 7, 21]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 20, 9, 7, 7, 21]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 23, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 11, 7, 8, 9, 25, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 14, 9, 26, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 16, 7, 17, 9, 27, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 19, 7, 20, 9, 28, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 20, 9, 28, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 29, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 11, 7, 8, 9, 30, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 14, 9, 31, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 16, 7, 17, 9, 32, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 19, 7, 20, 9, 33, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 20, 9, 33, 7, 7, 24]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 34, 35, 8, 9, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 11, 7, 36, 35, 8, 9, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 37, 35, 14, 9, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 16, 7, 38, 35, 17, 9, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 19, 7, 39, 35, 20, 9, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 39, 35, 20, 9, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 34, 35, 8, 9, 40, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 11, 7, 36, 35, 8, 9, 40, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 37, 35, 14, 9, 40, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 16, 7, 38, 35, 17, 9, 40, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 19, 7, 39, 35, 20, 9, 40, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 39, 35, 20, 9, 40, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 34, 35, 8, 9, 41, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 11, 7, 36, 35, 8, 9, 41, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 13, 7, 37, 35, 14, 9, 41, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 16, 7, 38, 35, 17, 9, 41, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 19, 7, 39, 35, 20, 9, 41, 7, 7, 24]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 22, 7, 39, 35, 20, 9, 41, 7, 7, 24]),
    ]);
}

#[test]
fn undoing_a_multirow_extension_keeps_submission_and_wrap_positions() {
    run(&[
        receive(b"xxxx\x1b[H\r\n", "xxxx!![[CUP]]!!\r\n", "xxxx\r\n"), // 0
        receive(b"\x1b[1;4HxyyyyZ\x1b[2H\x1b[L", "!![[CUP:1;4]]!!xyyyyZ!![[CUP:2]]!!!![[IL]]!!", ""), // 1
        receive(b"\x1b[3H\x1b[K", "!![[CUP:3]]!!!![[EL]]!!", ""), // 2
        receive(b"\x1b[4H\x1b[K", "!![[CUP:4]]!!!![[EL]]!!", ""), // 3
        CheckCutoff, // 4
        Stop("", "x"), // 5
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "x\r\n"), // 6
        Stop("", ""), // 7
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "x\r\n"), // 8
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", "x\r\n"), // 9
        receive(b"\x1b[3Hq", "!![[CUP:3]]!!q", ""), // 10
        Stop("", "x\r\nq"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "x\r\nq\r\n"), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "x\r\nq\r\n"), // 13
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", "x\r\nq\r\n"), // 14
        receive(b"\x1b[4Hq", "!![[CUP:4]]!!q", ""), // 15
        receive(b"\x1b[4H\r\n", "!![[CUP:4]]!!\r\n", "x\r\nyyyyZ\r\n"), // 16
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 17
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 18
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", "\r\n"), // 19
        Stop("", "q"), // 20
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "q\r\n"), // 21
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "q\r\n"), // 22
        receive(b"\x1b[4;1H\r\n", "!![[CUP:4;1]]!!\r\n", "q\r\n"), // 23
        receive(["x".repeat(80).as_str(), "\x1b[H\r\n"].concat().as_bytes(), &["x".repeat(80).as_str(), "!![[CUP]]!!\r\n"].concat(), &["x".repeat(80).as_str(), "\r\n"].concat()), // 24
        receive(["\x1b[1;80Hx", "y".repeat(80).as_str(), "Z\x1b[2H\x1b[L"].concat().as_bytes(), &["!![[CUP:1;80]]!!x", "y".repeat(80).as_str(), "Z!![[CUP:2]]!!!![[IL]]!!"].concat(), ""), // 25
        receive(b"\x1b[4H\r\n", "!![[CUP:4]]!!\r\n", &["x\r\n", "y".repeat(80).as_str(), "Z\r\n"].concat()), // 26
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 4, 5]),
        (4, 24, 100, &[0, 1, 2, 3, 6, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 8, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 9, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 10, 4, 4, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 10, 12, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 10, 13, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 10, 14, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 15, 4, 4, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 15, 12, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 15, 13, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 2, 3, 15, 14, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 4, 4, 5]),
        (4, 24, 100, &[0, 1, 3, 2, 6, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 8, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 9, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 10, 4, 4, 11]),
        (4, 24, 100, &[0, 1, 3, 2, 10, 12, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 10, 13, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 10, 14, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 15, 4, 4, 11]),
        (4, 24, 100, &[0, 1, 3, 2, 15, 12, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 15, 13, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 3, 2, 15, 14, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 17, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 18, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 19, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 10, 4, 4, 20]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 10, 21, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 10, 22, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 10, 23, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 15, 4, 4, 20]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 15, 21, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 15, 22, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 2, 3, 15, 23, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 17, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 18, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 19, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 10, 4, 4, 20]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 10, 21, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 10, 22, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 10, 23, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 15, 4, 4, 20]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 15, 21, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 15, 22, 4, 4, 7]),
        (4, 24, 100, &[0, 1, 16, 3, 2, 15, 23, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 4, 4, 5]),
        (80, 24, 100, &[24, 25, 2, 3, 6, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 8, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 9, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 10, 4, 4, 11]),
        (80, 24, 100, &[24, 25, 2, 3, 10, 12, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 10, 13, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 10, 14, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 15, 4, 4, 11]),
        (80, 24, 100, &[24, 25, 2, 3, 15, 12, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 15, 13, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 2, 3, 15, 14, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 4, 4, 5]),
        (80, 24, 100, &[24, 25, 3, 2, 6, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 8, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 9, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 10, 4, 4, 11]),
        (80, 24, 100, &[24, 25, 3, 2, 10, 12, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 10, 13, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 10, 14, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 15, 4, 4, 11]),
        (80, 24, 100, &[24, 25, 3, 2, 15, 12, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 15, 13, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 3, 2, 15, 14, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 17, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 18, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 19, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 10, 4, 4, 20]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 10, 21, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 10, 22, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 10, 23, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 15, 4, 4, 20]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 15, 21, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 15, 22, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 2, 3, 15, 23, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 17, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 18, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 19, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 10, 4, 4, 20]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 10, 21, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 10, 22, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 10, 23, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 15, 4, 4, 20]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 15, 21, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 15, 22, 4, 4, 7]),
        (80, 24, 100, &[24, 25, 26, 3, 2, 15, 23, 4, 4, 7]),
    ]);
}

#[test]
fn undoing_a_temporary_glyph_after_reflow_releases_only_its_new_gap() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive(b"\x1b[2;31HK\x1b[3;1HY", "!![[CUP:2;31]]!!K!![[CUP:3;1]]!!Y", ""), // 6
        CheckCutoff, // 7
        receive(b"\x1b[3;12HA", "!![[CUP:3;12]]!!A", ""), // 8
        Resize(80, 24, ""), // 9
        receive(b"\x1b[2;12H\x1b[X", "!![[CUP:2;12]]!!!![[ECH]]!!", ""), // 10
        Stop("", "K         Y\r\nZ"), // 11
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 12
        Stop("", ""), // 13
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 14
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 15
        Pause("", "K         Y\r\nZ"), // 16
        Resume, // 17
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 18
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "\r\n"), // 19
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 20
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 7, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 14, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 7, 7, 13]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 8, 9, 10, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 8, 9, 10, 18, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 8, 9, 10, 19, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 8, 9, 10, 20, 7, 7, 13]),
    ]);
}

#[test]
fn width_roundtrips_keep_the_gap_required_by_a_later_graphic() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ\x1b[2;2H\r\n\x1b[4;1HZ", "!![[CUP]]!!Q!![[CUP:2;2]]!!\r\n!![[CUP:4;1]]!!Z", &format!("Q{}Y\r\n", " ".repeat(79))), // 2
        Resize(40, 28, ""), // 3
        receive(b"\x1b[2;36H \x1b[3;1HX", "!![[CUP:2;36]]!! !![[CUP:3;1]]!!X", ""), // 4
        CheckCutoff, // 5
        Resize(39, 28, ""), // 6
        Stop("", "     X\r\nZ"), // 7
        Resize(41, 28, ""), // 8
        Pause("", "     X\r\nZ"), // 9
        Resume, // 10
        Stop("", ""), // 11
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 3, 5, 5, 7]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 8, 3, 5, 5, 7]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 9, 10, 6, 3, 5, 5, 11]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 9, 10, 8, 3, 5, 5, 11]),
    ]);
}

#[test]
fn wrap_boundary_edits_keep_interior_spacing_and_the_targeted_record() {
    run(&[
        both_record("AAAABBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;4HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;4]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[1;2HPQR", "!![[CUP:1;2]]!!PQR", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "PQRY\r\n"), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(3, 28, ""), // 5
        receive(b"\x1b[1;3H\x1b[X", "!![[CUP:1;3]]!!!![[ECH]]!!", ""), // 6
        Resize(4, 24, ""), // 7
        CheckCutoff, // 8
        Stop("", "Z"), // 9
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "Z\r\n"), // 10
        Stop("", ""), // 11
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "Z\r\n"), // 12
        receive(b"\x1b[1;2HQR", "!![[CUP:1;2]]!!QR", ""), // 13
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "QR Y\r\n"), // 14
        receive(b"\x1b[4;1HZ\x1b[H\x1b[P", "!![[CUP:4;1]]!!Z!![[CUP]]!!!![[DCH]]!!", ""), // 15
        receive(b"\x1b[1;2H\x1b[X", "!![[CUP:1;2]]!!!![[ECH]]!!", ""), // 16
        receive(b"\x1b[1;3H\x1b[P", "!![[CUP:1;3]]!!!![[DCH]]!!", ""), // 17
        receive(b"\x1b[1;2H\t", "!![[CUP:1;2]]!!\t", ""), // 18
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", "\t Y\r\n"), // 19
        receive(b"\x1b[4;1HZ\x1b[1;2H\x1b[@", "!![[CUP:4;1]]!!Z!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 20
        receive(b"\x1b[1;4H\x1b[X", "!![[CUP:1;4]]!!!![[ECH]]!!", ""), // 21
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 22
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 23
        receive(b"\x1b[1;39HPQR", "!![[CUP:1;39]]!!PQR", ""), // 24
        Resize(40, 28, ""), // 25
        receive(b"\x1b[1;40H\x1b[X", "!![[CUP:1;40]]!!!![[ECH]]!!", ""), // 26
        Resize(80, 24, ""), // 27
        receive(b"\x1b[1;39HQR", "!![[CUP:1;39]]!!QR", ""), // 28
        receive(b"\x1b[1;39H\x1b[X", "!![[CUP:1;39]]!!!![[ECH]]!!", ""), // 29
        receive(b"\x1b[1;40H\x1b[P", "!![[CUP:1;40]]!!!![[DCH]]!!", ""), // 30
        receive(b"\x1b[1;78H\t", "!![[CUP:1;78]]!!\t", ""), // 31
        Resize(79, 28, ""), // 32
        receive(b"\x1b[1;80H\x1b[X", "!![[CUP:1;80]]!!!![[ECH]]!!", ""), // 33
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("PQR{}Y\r\n", " ".repeat(39))), // 34
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("QR{}Y\r\n", " ".repeat(40))), // 35
    ], &[
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 2, 3, 4, 5, 6, 7, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 15, 5, 16, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 13, 14, 15, 5, 16, 7, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 15, 5, 16, 7, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 17, 7, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 17, 7, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 13, 14, 4, 5, 17, 7, 12, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 18, 19, 20, 5, 7, 21, 8, 8, 9]),
        (4, 24, 100, &[0, 1, 18, 19, 20, 5, 7, 21, 10, 8, 8, 11]),
        (4, 24, 100, &[0, 1, 18, 19, 20, 5, 7, 21, 12, 8, 8, 11]),
        (80, 24, 100, &[22, 23, 24, 34, 4, 25, 26, 27, 8, 8, 9]),
        (80, 24, 100, &[22, 23, 24, 34, 4, 25, 26, 27, 10, 8, 8, 11]),
        (80, 24, 100, &[22, 23, 24, 34, 4, 25, 26, 27, 12, 8, 8, 11]),
        (80, 24, 100, &[22, 23, 28, 35, 15, 25, 29, 27, 8, 8, 9]),
        (80, 24, 100, &[22, 23, 28, 35, 15, 25, 29, 27, 10, 8, 8, 11]),
        (80, 24, 100, &[22, 23, 28, 35, 15, 25, 29, 27, 12, 8, 8, 11]),
        (80, 24, 100, &[22, 23, 28, 35, 4, 25, 30, 27, 8, 8, 9]),
        (80, 24, 100, &[22, 23, 28, 35, 4, 25, 30, 27, 10, 8, 8, 11]),
        (80, 24, 100, &[22, 23, 28, 35, 4, 25, 30, 27, 12, 8, 8, 11]),
        (80, 24, 100, &[22, 23, 31, 19, 20, 32, 27, 33, 8, 8, 9]),
        (80, 24, 100, &[22, 23, 31, 19, 20, 32, 27, 33, 10, 8, 8, 11]),
        (80, 24, 100, &[22, 23, 31, 19, 20, 32, 27, 33, 12, 8, 8, 11]),
    ]);
}

#[test]
fn wrapping_on_the_same_row_preserves_the_submitted_text_and_boundary() {
    run(&[
        receive(b"\x1b[2;35r\x1b[40;1H", "!![[CSI:\"2;35r\"]]!!!![[CUP:40;1]]!!", ""), // 0
        both_record("ABCD\r\n"), // 1
        receive(b"\x1b[40;4H", "!![[CUP:40;4]]!!", ""), // 2
        verbatim("DA", ""), // 3
        verbatim("\r\n", "AD\r\n"), // 4
        Stop("", ""), // 5
        verbatim("D", ""), // 6
        verbatim("A", ""), // 7
        verbatim("D\rA", ""), // 8
        receive("\x1b[X界\rABCD".as_bytes(), "!![[ECH]]!!界\rABCD", ""), // 9
        verbatim("\r\n", "ABCD\r\n"), // 10
        receive("\x1b[X\r界\rABCD".as_bytes(), "!![[ECH]]!!\r界\rABCD", ""), // 11
        verbatim("DZ", ""), // 12
        verbatim("\r\n", "ZD\r\n"), // 13
        both_record(&["A", "B".repeat(77).as_str(), "CD\r\n"].concat()), // 14
        receive(b"\x1b[40;80H", "!![[CUP:40;80]]!!", ""), // 15
        receive(["\x1b[X界\rA", "B".repeat(77).as_str(), "CD"].concat().as_bytes(), &["!![[ECH]]!!界\rA", "B".repeat(77).as_str(), "CD"].concat(), ""), // 16
        verbatim("\r\n", &["A", "B".repeat(77).as_str(), "CD\r\n"].concat()), // 17
        receive(["\x1b[X\r界\rA", "B".repeat(77).as_str(), "CD"].concat().as_bytes(), &["!![[ECH]]!!\r界\rA", "B".repeat(77).as_str(), "CD"].concat(), ""), // 18
    ], &[
        (4, 40, 100, &[0, 1, 2, 3, 4, 5]),
        (4, 40, 100, &[0, 1, 2, 6, 7, 4, 5]),
        (4, 40, 100, &[0, 1, 2, 8, 4, 5]),
        (4, 40, 100, &[0, 1, 2, 9, 10, 5]),
        (4, 40, 100, &[0, 1, 2, 11, 10, 5]),
        (4, 40, 100, &[0, 1, 2, 12, 13, 5]),
        (80, 40, 100, &[0, 14, 15, 3, 4, 5]),
        (80, 40, 100, &[0, 14, 15, 6, 7, 4, 5]),
        (80, 40, 100, &[0, 14, 15, 8, 4, 5]),
        (80, 40, 100, &[0, 14, 15, 16, 17, 5]),
        (80, 40, 100, &[0, 14, 15, 18, 17, 5]),
        (80, 40, 100, &[0, 14, 15, 12, 13, 5]),
    ]);
}

#[test]
fn writing_a_submitted_interior_space_preserves_the_rest_of_the_wrap() {
    run(&[
        both_record("AAAAAAAAAAAAAAAAAAAABBBBBBBBBBBBBBBBBBBB\r\n"), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;20HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;20]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(19))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(10, 28, ""), // 5
        receive("\x1b[3;1HT\x1b[2;1H\u{feff}".as_bytes(), "!![[CUP:3;1]]!!T!![[CUP:2;1]]!!\u{feff}", ""), // 6
        Resize(20, 24, ""), // 7
        CheckCutoff, // 8
        receive(b"\x1b[1;2H ", "!![[CUP:1;2]]!! ", ""), // 9
        Stop("", "         \u{feff}          T\r\nZ"), // 10
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "         \u{feff}          T\r\nZ\r\n"), // 11
        Stop("", ""), // 12
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", "         \u{feff}          T\r\nZ\r\n"), // 13
        receive(b"\x1b[1;2H!", "!![[CUP:1;2]]!!", ""), // 14
        Stop("!![[FRG:hex=21]]!!", "!        \u{feff}          T\r\nZ"), // 15
        SplitReceive(b"\x1b[1;1H\r\n", "!", "", "!![[CUP:1;1]]!!\r\n", "!        \u{feff}          T\r\nZ\r\n"), // 16
        SplitReceive(b"\x1b[3;1H\r\n", "!", "", "!![[CUP:3;1]]!!\r\n", "!        \u{feff}          T\r\nZ\r\n"), // 17
        Pause("", "\u{feff}          T\r\nZ"), // 18
        Resume, // 19
        Stop("", " "), // 20
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", " \r\n"), // 21
        receive(b"\x1b[3;1H\r\n", "!![[CUP:3;1]]!!\r\n", " \r\n"), // 22
        Stop("!![[FRG:hex=21]]!!", "!"), // 23
        SplitReceive(b"\x1b[1;1H\r\n", "!", "", "!![[CUP:1;1]]!!\r\n", "!\r\n"), // 24
        SplitReceive(b"\x1b[3;1H\r\n", "!", "", "!![[CUP:3;1]]!!\r\n", "!\r\n"), // 25
    ], &[
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 8, 8, 10]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 8, 8, 12]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13, 8, 8, 12]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 14, 8, 8, 15]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 14, 16, 8, 8, 12]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 14, 17, 8, 8, 12]),
        // These paths pause and resume after cutoff preflight.
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 9, 8, 8, 20]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 9, 21, 8, 8, 12]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 9, 22, 8, 8, 12]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 14, 8, 8, 23]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 14, 24, 8, 8, 12]),
        (20, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 14, 25, 8, 8, 12]),
    ]);
}

#[test]
fn writing_beyond_a_reflowed_head_does_not_promote_its_leading_gap() {
    run(&[
        both_record(&["A".repeat(80).as_str(), "B".repeat(80).as_str(), "\r\n"].concat()), // 0
        receive(b"\x1b[H\x1b[K\x1b[2;1H\x1b[L\x1b[1;80HXY\x1b[1;2H\x1b[@", "!![[CUP]]!!!![[EL]]!!!![[CUP:2;1]]!!!![[IL]]!!!![[CUP:1;80]]!!XY!![[CUP:1;2]]!!!![[ICH]]!!", ""), // 1
        receive(b"\x1b[HQ", "!![[CUP]]!!Q", ""), // 2
        receive(b"\x1b[2;2H\r\n", "!![[CUP:2;2]]!!\r\n", &format!("Q{}Y\r\n", " ".repeat(79))), // 3
        receive(b"\x1b[4;1HZ", "!![[CUP:4;1]]!!Z", ""), // 4
        Resize(40, 28, ""), // 5
        receive(b"\x1b[2;31HK\x1b[3;1HX", "!![[CUP:2;31]]!!K!![[CUP:3;1]]!!X", ""), // 6
        CheckCutoff, // 7
        receive(b"\x1b[3;12HA", "!![[CUP:3;12]]!!A", ""), // 8
        Resize(79, 28, ""), // 9
        receive(b"\x1b[2;15HB", "!![[CUP:2;15]]!!B", ""), // 10
        receive(b"\x1b[2;13H\x1b[3X", "!![[CUP:2;13]]!!!![[ECH:3]]!!", ""), // 11
        Resize(80, 28, ""), // 12
        Stop("", "K         X\r\nZ"), // 13
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         X\r\nZ\r\n"), // 14
        Stop("", ""), // 15
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K         X\r\nZ\r\n"), // 16
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K         X\r\nZ\r\n"), // 17
        receive(b"\x1b[2;13H\x1b[X", "!![[CUP:2;13]]!!!![[ECH]]!!", ""), // 18
        receive(b"\x1b[2;14H\x1b[X", "!![[CUP:2;14]]!!!![[ECH]]!!", ""), // 19
        receive(b"\x1b[2;15H\x1b[X", "!![[CUP:2;15]]!!!![[ECH]]!!", ""), // 20
        receive(b"\x1b[2;13H\x1b[1X", "!![[CUP:2;13]]!!!![[ECH:1]]!!", ""), // 21
        Stop("", "K         X            B\r\nZ"), // 22
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         X            B\r\nZ\r\n"), // 23
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K         X            B\r\nZ\r\n"), // 24
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K         X            B\r\nZ\r\n"), // 25
        receive(b"\x1b[2;31HK\x1b[3;1HY", "!![[CUP:2;31]]!!K!![[CUP:3;1]]!!Y", ""), // 26
        Stop("", "K         Y\r\nZ"), // 27
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 28
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 29
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K         Y\r\nZ\r\n"), // 30
        Stop("", "K         Y            B\r\nZ"), // 31
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "K         Y            B\r\nZ\r\n"), // 32
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "K         Y            B\r\nZ\r\n"), // 33
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "K         Y            B\r\nZ\r\n"), // 34
        Pause("", "K         X\r\nZ"), // 35
        Resume, // 36
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "\r\n"), // 37
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "\r\n"), // 38
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "\r\n"), // 39
        Pause("", "A B"), // 40
        Stop("", "B"), // 41
        receive(b"\x1b[1;1H\r\n", "!![[CUP:1;1]]!!\r\n", "B\r\n"), // 42
        receive(b"\x1b[2;1H\r\n", "!![[CUP:2;1]]!!\r\n", "B\r\n"), // 43
        receive(b"\x1b[19;1H\r\n", "!![[CUP:19;1]]!!\r\n", "B\r\n"), // 44
        Pause("", "K         Y\r\nZ"), // 45
    ], &[
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 16, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 17, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 19, 20, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 19, 20, 12, 14, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 19, 20, 12, 16, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 19, 20, 12, 17, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 20, 19, 18, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 20, 19, 18, 12, 14, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 20, 19, 18, 12, 16, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 20, 19, 18, 12, 17, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 11, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 11, 12, 14, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 11, 12, 16, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 11, 12, 17, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 19, 20, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 19, 20, 12, 14, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 19, 20, 12, 16, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 19, 20, 12, 17, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 20, 19, 18, 12, 7, 7, 13]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 20, 19, 18, 12, 14, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 20, 19, 18, 12, 16, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 20, 19, 18, 12, 17, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 21, 12, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 21, 12, 23, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 21, 12, 24, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 21, 12, 25, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 12, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 12, 23, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 12, 24, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 12, 25, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 12, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 12, 23, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 12, 24, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 18, 12, 25, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 21, 12, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 21, 12, 23, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 21, 12, 24, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 21, 12, 25, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 12, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 12, 23, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 12, 24, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 12, 25, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 12, 7, 7, 22]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 12, 23, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 12, 24, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 7, 18, 12, 25, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 11, 12, 7, 7, 27]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 11, 12, 28, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 11, 12, 29, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 11, 12, 30, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 19, 20, 12, 7, 7, 27]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 19, 20, 12, 28, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 19, 20, 12, 29, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 19, 20, 12, 30, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 20, 19, 18, 12, 7, 7, 27]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 20, 19, 18, 12, 28, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 20, 19, 18, 12, 29, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 20, 19, 18, 12, 30, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 11, 12, 7, 7, 27]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 11, 12, 28, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 11, 12, 29, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 11, 12, 30, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 19, 20, 12, 7, 7, 27]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 19, 20, 12, 28, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 19, 20, 12, 29, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 19, 20, 12, 30, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 20, 19, 18, 12, 7, 7, 27]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 20, 19, 18, 12, 28, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 20, 19, 18, 12, 29, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 20, 19, 18, 12, 30, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 21, 12, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 21, 12, 32, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 21, 12, 33, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 21, 12, 34, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 12, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 12, 32, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 12, 33, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 12, 34, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 12, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 12, 32, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 12, 33, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 18, 12, 34, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 21, 12, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 21, 12, 32, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 21, 12, 33, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 21, 12, 34, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 12, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 12, 32, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 12, 33, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 12, 34, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 12, 7, 7, 31]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 12, 32, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 12, 33, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 8, 9, 10, 7, 18, 12, 34, 7, 7, 15]),
        // These paths pause and resume after cutoff preflight.
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 11, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 11, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 11, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 11, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 19, 20, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 19, 20, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 19, 20, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 19, 20, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 20, 19, 18, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 20, 19, 18, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 20, 19, 18, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 20, 19, 18, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 11, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 11, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 11, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 11, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 19, 20, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 19, 20, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 19, 20, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 19, 20, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 20, 19, 18, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 20, 19, 18, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 20, 19, 18, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 20, 19, 18, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 21, 12, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 21, 12, 42, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 21, 12, 43, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 21, 12, 44, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 12, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 12, 42, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 12, 43, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 12, 44, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 12, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 12, 42, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 12, 43, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 18, 12, 44, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 21, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 21, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 21, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 21, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 6, 7, 35, 36, 8, 9, 10, 7, 40, 36, 18, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 11, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 11, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 11, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 11, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 19, 20, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 19, 20, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 19, 20, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 19, 20, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 20, 19, 18, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 20, 19, 18, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 20, 19, 18, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 20, 19, 18, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 11, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 11, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 11, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 11, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 19, 20, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 19, 20, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 19, 20, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 19, 20, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 20, 19, 18, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 20, 19, 18, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 20, 19, 18, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 20, 19, 18, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 21, 12, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 21, 12, 42, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 21, 12, 43, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 21, 12, 44, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 12, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 12, 42, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 12, 43, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 12, 44, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 12, 7, 7, 41]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 12, 42, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 12, 43, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 18, 12, 44, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 21, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 21, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 21, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 21, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 12, 39, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 12, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 12, 37, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 12, 38, 7, 7, 15]),
        (80, 24, 1400, &[0, 1, 2, 3, 4, 5, 26, 7, 45, 36, 8, 9, 10, 7, 40, 36, 18, 12, 39, 7, 7, 15]),
    ]);
}
