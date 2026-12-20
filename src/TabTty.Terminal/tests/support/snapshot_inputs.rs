pub(super) const HISTORY_LINES: [usize; 3] = [0, 100, 2000];

fn enter_alternate(lines: usize, first_text: &str, mut receive: impl FnMut(&str)) {
    receive(&"ab\r\n".repeat(lines));
    receive(&format!("\x1b[?47h{first_text}"));
}

pub(super) fn hidden_history(lines: usize, receive: impl FnMut(&str)) {
    enter_alternate(lines, "X", receive);
}

pub(super) fn dense_formats(alternate: bool, mut receive: impl FnMut(&str)) {
    if alternate {
        enter_alternate(2000, "", &mut receive);
    }
    let marks = "\u{feff}".repeat(128);
    for column in 1..=256 {
        receive(&format!("\x1b[{column}G{marks}"));
    }
}
