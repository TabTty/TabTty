// A unit publishes its expected output when its final byte arrives.
pub(super) struct RecordingScript<'a> {
    input: Vec<u8>,
    outputs: Vec<(usize, &'a str, &'a str)>,
}

impl<'a> RecordingScript<'a> {
    pub(super) fn input(&self) -> &[u8] {
        &self.input
    }

    pub(super) fn text(units: &[(&[u8], &'a str)]) -> Self {
        let mut script = Self::new(&[]);
        script.append_text(units);
        script
    }

    pub(super) fn new(units: &[(&[u8], &'a str, &'a str)]) -> Self {
        let mut script = Self { input: Vec::new(), outputs: Vec::new() };
        for &(bytes, text, terminal) in units {
            script.push(bytes, text, terminal);
        }
        script
    }

    // Return the input boundary at which the unit is complete.
    pub(super) fn push(&mut self, bytes: &[u8], text: &'a str, terminal: &'a str) -> usize {
        self.input.extend_from_slice(bytes);
        let end = self.input.len();
        self.outputs.push((end, text, terminal));
        end
    }

    // Plain UTF-8 is published one scalar at a time, even across byte splits.
    pub(super) fn literal(text: &'a str) -> Self {
        let mut script = Self::new(&[]);
        script.append_literal(text);
        script
    }

    pub(super) fn append_literal(&mut self, text: &'a str) {
        for (start, ch) in text.char_indices() {
            let unit = &text[start..start + ch.len_utf8()];
            self.push(unit.as_bytes(), unit, "");
        }
    }

    pub(super) fn append_text(&mut self, units: &[(&[u8], &'a str)]) {
        for &(bytes, text) in units {
            self.push(bytes, text, "");
        }
    }

    pub(super) fn chunks(&self, size: usize) -> impl Iterator<Item = (&[u8], String, String)> + '_ {
        self.input().chunks(size).enumerate().map(move |(index, bytes)| {
            let start = index * size;
            self.expected(start..start + bytes.len())
        })
    }

    pub(super) fn expected(&self, range: std::ops::Range<usize>) -> (&[u8], String, String) {
        let mut text = String::new();
        let mut terminal = String::new();
        for &(end, marker, published) in &self.outputs {
            if range.start < end && end <= range.end {
                text.push_str(marker);
                terminal.push_str(published);
            }
        }
        (&self.input[range], text, terminal)
    }
}
