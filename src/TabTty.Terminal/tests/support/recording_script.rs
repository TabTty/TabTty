pub(super) struct RecordingScript<'a> {
    input: Vec<u8>,
    units: Vec<Unit<'a>>,
}

// A unit publishes its recording and reply together when its final byte arrives.
struct Unit<'a> {
    end: usize,
    text: &'a str,
    terminal: &'a str,
    reply: &'a [u8],
}

pub(super) struct ExpectedReceive<'a> {
    pub input: &'a [u8],
    pub text: String,
    pub terminal: String,
    pub replies: Vec<u8>,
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
        let mut script = Self { input: Vec::new(), units: Vec::new() };
        for &(bytes, text, terminal) in units {
            script.push(bytes, text, terminal);
        }
        script
    }

    // Return the input boundary at which the unit is complete.
    pub(super) fn push(&mut self, bytes: &[u8], text: &'a str, terminal: &'a str) -> usize {
        self.push_with_reply(bytes, text, terminal, b"")
    }

    pub(super) fn push_with_reply(
        &mut self, bytes: &[u8], text: &'a str, terminal: &'a str, reply: &'a [u8],
    ) -> usize {
        self.input.extend_from_slice(bytes);
        let end = self.input.len();
        self.units.push(Unit { end, text, terminal, reply });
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

    pub(super) fn chunks(&self, size: usize) -> impl Iterator<Item = ExpectedReceive<'_>> + '_ {
        self.input().chunks(size).enumerate().map(move |(index, bytes)| {
            let start = index * size;
            self.expected(start..start + bytes.len())
        })
    }

    pub(super) fn expected(&self, range: std::ops::Range<usize>) -> ExpectedReceive<'_> {
        let mut expected = ExpectedReceive {
            input: &self.input[range.clone()],
            text: String::new(),
            terminal: String::new(),
            replies: Vec::new(),
        };
        for unit in &self.units {
            if range.start < unit.end && unit.end <= range.end {
                expected.text.push_str(unit.text);
                expected.terminal.push_str(unit.terminal);
                expected.replies.extend_from_slice(unit.reply);
            }
        }
        expected
    }
}
