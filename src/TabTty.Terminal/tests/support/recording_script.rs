use std::borrow::Cow;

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
    pub text: Cow<'a, [u8]>,
    pub terminal: Cow<'a, str>,
    pub replies: Cow<'a, [u8]>,
}

impl<'a> ExpectedReceive<'a> {
    // Borrow single-step expectations. Only combined script output needs storage.
    pub(super) fn new(input: &'a [u8], text: &'a [u8], terminal: &'a str, replies: &'a [u8]) -> Self {
        Self { input, text: text.into(), terminal: terminal.into(), replies: replies.into() }
    }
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
        let mut expected = ExpectedReceive::new(&self.input[range.clone()], b"", "", b"");
        for unit in &self.units {
            if range.start < unit.end && unit.end <= range.end {
                expected.text.to_mut().extend_from_slice(unit.text.as_bytes());
                expected.terminal.to_mut().push_str(unit.terminal);
                expected.replies.to_mut().extend_from_slice(unit.reply);
            }
        }
        expected
    }
}
