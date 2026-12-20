pub(super) fn feed(alternate: bool, mut receive: impl FnMut(&str)) {
    if alternate {
        receive(&"ab\r\n".repeat(2000));
        receive("\x1b[?47h");
    }
    let marks = "\u{feff}".repeat(128);
    for column in 1..=256 {
        receive(&format!("\x1b[{column}G{marks}"));
    }
}
