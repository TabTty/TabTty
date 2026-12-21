//! A receive unit never spans more than four bytes, including JIS designations.
//! At a recording boundary or source switch, only its current prefix can be
//! excluded. Decoding still consumes the full spelling.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct SourceBytes {
    pub data: [u8; 4],
    pub len: usize,
    pub skipped: usize,
}

impl SourceBytes {
    pub fn raw(&self) -> &[u8] { &self.data[..self.len] }

    pub fn push(&mut self, byte: u8, recording: bool) {
        self.data[self.len] = byte;
        self.len += 1;
        if !recording { self.skipped = self.len; }
    }

    pub fn eligible(&self) -> &[u8] {
        &self.data[self.skipped..self.len]
    }

    // A source or part change ends eligibility without consuming decoder input.
    pub fn skip_recorded(&mut self) {
        self.skipped = self.len;
    }

    pub fn take_prefix(&mut self, length: usize) -> Self {
        let prefix = Self { data: self.data, len: length, skipped: self.skipped.min(length) };
        self.data.copy_within(length..self.len, 0);
        self.len -= length;
        self.skipped -= prefix.skipped;
        prefix
    }

    pub fn utf8_byte(&mut self, byte: u8, recording: bool) -> impl Iterator<Item = DecodedUnit> {
        // A rejected continuation can also start a new character.
        let mut decoded = [None, None];
        self.push(byte, recording);
        for slot in &mut decoded {
            if self.len == 0 { break; }
            let (value, length) = if self.len == 1 && self.data[0].is_ascii() {
                (Some(u32::from(self.data[0])), 1)
            } else {
                match std::str::from_utf8(&self.data[..self.len]) {
                    Ok(text) => (Some(text.chars().next().unwrap() as u32), self.len),
                    Err(error) => match error.error_len() {
                        Some(used) => (None, used),
                        None => break,
                    },
                }
            };
            *slot = Some(DecodedUnit { value, bytes: self.take_prefix(length) });
        }
        decoded.into_iter().flatten()
    }
}

pub(crate) struct DecodedUnit {
    // An encoded U+FFFD is a character. A decoding error has no character.
    pub value: Option<u32>,
    pub bytes: SourceBytes,
}

impl DecodedUnit {
    pub fn scalar(&self) -> u32 { self.value.unwrap_or(0xfffd) }
}
