use crate::legacy_encode::{decode_windows_unit, euc_unit, supports};
use crate::receive::{DecodedUnit, SourceBytes};
use crate::windows_icu::{self, Apartment, Converter};

const JIS: u32 = 50220;
const EUC_JP: u32 = 51932;
const REPLACEMENT: u32 = 0xfffd;
// Both source converters and one temporary ICU clone can coexist during admission.
const JIS_WORKSPACE_BYTES: u64 = 32 * 1024;
const STATELESS_WORKSPACE_BYTES: u64 = 16 * 1024;
pub(crate) const ICU_RECEIVE_INITIALIZATION: i32 = 9;

pub(crate) fn workspace_bytes(page: u32) -> u64 {
    if page == JIS {
        JIS_WORKSPACE_BYTES
    } else if page == EUC_JP || windows_icu::iso_name(page).is_some() {
        STATELESS_WORKSPACE_BYTES
    } else {
        0
    }
}

#[derive(Default)]
pub(crate) struct BatchConverter {
    // Close the converter before releasing the apartment that opened it.
    icu: Option<(Converter, Apartment)>,
}

impl BatchConverter {
    fn decode_unit(&mut self, page: u32, bytes: &[u8]) -> Result<Option<u32>, i32> {
        let name = if page == EUC_JP {
            if !euc_unit(bytes) { return Ok(None); }
            Some(windows_icu::EUC_JP)
        } else {
            windows_icu::iso_name(page)
        };
        let name = match name {
            Some(name) => name,
            None => return Ok(decode_windows_unit(page, bytes).map(u32::from)),
        };
        if self.icu.is_none() {
            let apartment = receive_apartment()?;
            let converter = open_receive_converter(name, true)?;
            self.icu = Some((converter, apartment));
        }
        let (converter, _) = self.icu.as_mut().unwrap();
        let mut decoded = [0; 2];
        // Each input is a complete unit. ICU resets the converter for decode.
        Ok(match converter.decode(bytes, &mut decoded) {
            Ok(1) => Some(decoded[0].into()),
            _ => None,
        })
    }
}

fn open_receive_converter(name: &'static [u8], strict: bool) -> Result<Converter, i32> {
    #[cfg(test)]
    OPEN_ATTEMPTS.with(|attempts| {
        let next = attempts.get() + 1;
        attempts.set(next);
        if FAIL_ON_OPEN.with(|failure| failure.get()) == Some(next) {
            Err(ICU_RECEIVE_INITIALIZATION)
        } else {
            Ok(())
        }
    })?;
    Converter::open(name, strict).map_err(|_| ICU_RECEIVE_INITIALIZATION)
}

fn receive_apartment() -> Result<Apartment, i32> {
    Apartment::enter().map_err(|_| ICU_RECEIVE_INITIALIZATION)
}

pub(crate) fn in_receive_apartment<T>(f: impl FnOnce() -> Result<T, i32>) -> Result<T, i32> {
    let _apartment = receive_apartment()?;
    f()
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static OPEN_ATTEMPTS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(crate) static FAIL_ON_OPEN: std::cell::Cell<Option<usize>> = std::cell::Cell::new(None);
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DecodedScalar {
    pub scalar: u32,
    pub interval: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct Decoded {
    pub length: u32,
    pub partial: u32,
    pub scalars: [DecodedScalar; 16],
}

impl Decoded {
    fn push(&mut self, scalar: u32, interval: u32) {
        let scalar = char::from_u32(scalar).map_or(REPLACEMENT, |valid| valid as u32);
        self.scalars[self.length as usize] = DecodedScalar { scalar, interval };
        self.length += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::Receiver;

    fn values(decoded: super::Decoded) -> Vec<(u32, u32)> {
        decoded.scalars[..decoded.length as usize]
            .iter()
            .map(|value| (value.scalar, value.interval))
            .collect()
    }

    #[test]
    fn malformed_and_split_units_keep_the_interval_of_the_first_byte() {
        let mut data = Receiver::new(932, true).unwrap();
        let mut stderr = Receiver::new(932, true).unwrap();
        assert_eq!(data.step(Some(0x82), false, 10).unwrap().partial, 1);
        assert_eq!(
            values(stderr.step(Some(b'A'), false, 11).unwrap()),
            vec![(65, 11)]
        );
        assert_eq!(
            values(data.step(Some(0xa0), false, 12).unwrap()),
            vec![(0x3042, 10)]
        );
        assert_eq!(data.step(Some(0x82), false, 13).unwrap().partial, 1);
        assert_eq!(
            values(data.step(Some(0x1b), false, 14).unwrap()),
            vec![(0xfffd, 13), (0x1b, 14)]
        );
        assert_eq!(
            values(data.step(Some(0x0e), true, 14).unwrap()),
            vec![(0x0e, 14)]
        );
        assert!(values(data.step(Some(0x0e), false, 15).unwrap()).is_empty());
        assert_eq!(
            values(data.step(Some(0x31), false, 15).unwrap()),
            vec![(0xff71, 15)]
        );
        assert_eq!(data.step(Some(0x82), false, 16).unwrap().partial, 1);
        assert_eq!(
            values(data.step(None, false, 17).unwrap()),
            vec![(0xfffd, 16)]
        );
    }

    #[test]
    fn jis_keeps_codec_designation_and_vt_escapes_distinct() {
        let mut receiver = Receiver::new(50220, true).unwrap();
        for byte in b"\x1b$B" {
            assert!(values(receiver.step(Some(*byte), false, 20).unwrap()).is_empty());
        }
        assert_eq!(receiver.step(Some(0x24), false, 21).unwrap().partial, 1);
        assert_eq!(
            values(receiver.step(Some(0x22), false, 22).unwrap()),
            vec![(0x3042, 21)]
        );
        assert_eq!(receiver.step(Some(0x1b), false, 23).unwrap().partial, 1);
        assert_eq!(
            values(receiver.step(Some(b'['), false, 24).unwrap()),
            vec![(0x1b, 23), (b'[' as u32, 23)]
        );
        assert_eq!(receiver.step(Some(0x24), false, 25).unwrap().partial, 1);
        assert_eq!(
            values(receiver.step(Some(0x22), false, 26).unwrap()),
            vec![(0x3042, 25)]
        );
    }
}

pub(crate) enum Event {
    Character(DecodedUnit),
    Codec(SourceBytes),
    Fragment(SourceBytes),
}

pub(crate) struct DecodeInput<F> {
    pub byte: Option<u8>,
    // Rejecting a pending lead can end a VT sequence before this byte is retried.
    pub in_vt: F,
    pub interval: u32,
    pub recording: bool,
}

// Only the routing of ESC N and DEL depends on G2 here. ICU retains the
// selected repertoire and the character set to restore after a single shift.
#[derive(Clone, Copy, PartialEq)]
enum G2 {
    Unassigned,
    Designated,
    SingleShift,
}

pub struct Receiver {
    page: u32,
    shift_kana: bool,
    kana: bool,
    pub(crate) pending: SourceBytes,
    unit_interval: u32,
    jis: Option<Converter>,
    g2: G2,
    // A control can interrupt a designation more than once. Whether its
    // current prefix has been emitted is independent of Text eligibility.
    prefix_emitted: bool,
}

impl Receiver {
    pub fn new(page: u32, shift_kana: bool) -> Result<Self, i32> {
        if !supports(page) {
            return Err(1);
        }
        Ok(Self {
            page,
            shift_kana,
            kana: false,
            pending: SourceBytes::default(),
            unit_interval: 0,
            jis: None,
            g2: G2::Unassigned,
            prefix_emitted: false,
        })
    }

    pub(crate) fn clone_state(&self) -> Result<Self, i32> {
        let jis = self.jis.as_ref().map(Converter::clone_state).transpose()
            .map_err(|_| ICU_RECEIVE_INITIALIZATION)?;
        Ok(Self {
            page: self.page,
            shift_kana: self.shift_kana,
            kana: self.kana,
            pending: self.pending,
            unit_interval: self.unit_interval,
            jis,
            g2: self.g2,
            prefix_emitted: self.prefix_emitted,
        })
    }

    pub fn step(&mut self, byte: Option<u8>, in_vt: bool, interval: u32) -> Result<Decoded, i32> {
        // The single-byte API reports the parser state, even for a byte
        // outside the seven-bit VT alphabet.
        let in_vt = std::cell::Cell::new(in_vt && matches!(byte, Some(0..=0x7f)));
        let requires_apartment = self.requires_apartment();
        let mut step = || {
            let mut output = Decoded::default();
            // A file component has no VT parser to execute a control inside
            // a designation. Preserve the interrupted spelling in input order.
            if self.page == JIS && !in_vt.get() && self.pending.raw().first() == Some(&27)
                && byte.map_or(false, |b| b.is_ascii_control())
            {
                for &literal in std::mem::take(&mut self.pending).raw() {
                    output.push(literal.into(), self.unit_interval);
                }
            }
            let input = DecodeInput { byte, in_vt: || in_vt.get(), interval, recording: false };
            self.decode_unit(&mut BatchConverter::default(), input, |event, owner| {
                if let Event::Character(unit) = event {
                    // A replacement ends the pending VT spelling before this
                    // step retries a graphic byte. Keep string controls literal.
                    if unit.value.is_none() && matches!(byte, Some(0x20..=0x7e)) {
                        in_vt.set(false);
                    }
                    output.push(unit.scalar(), owner);
                }
                Ok(())
            })?;
            output.partial = (self.pending.len != 0) as u32;
            Ok(output)
        };
        if requires_apartment { in_receive_apartment(step) } else { step() }
    }

    pub(crate) fn requires_apartment(&self) -> bool {
        self.page == JIS
    }

    pub(crate) fn decode_byte(
        &mut self,
        batch: &mut BatchConverter,
        input: DecodeInput<impl Fn() -> bool>,
        mut emit: impl FnMut(Event, u32) -> Result<(), i32>,
    ) -> Result<(), i32> {
        // Only a terminal has a G0 set to restore. Let its parser handle
        // the ASCII return once, keeping the codec's scalar stream clean.
        self.decode_unit(batch, input, |event, owner| match event {
            Event::Codec(bytes) if bytes.raw() == b"\x1b(B" => Self::emit_vt_bytes(bytes, owner, &mut emit),
            _ => emit(event, owner),
        })
    }

    fn decode_unit(
        &mut self,
        batch: &mut BatchConverter,
        input: DecodeInput<impl Fn() -> bool>,
        mut emit: impl FnMut(Event, u32) -> Result<(), i32>,
    ) -> Result<(), i32> {
        if self.page == JIS {
            let interval = input.interval;
            self.jis_step(input, &mut emit)?;
            // ICU can buffer an impossible lead in a double-byte repertoire.
            // Resolve it in this step, before a cutoff or another source runs.
            if matches!(self.pending.raw(), [0x20 | 0x80..=0xff]) {
                self.convert_jis(SourceBytes::default(), interval, false, &mut emit)?;
            }
            return Ok(());
        }
        let DecodeInput { byte, in_vt, interval, recording } = input;
        if self.pending.len != 0 {
            if let Some(byte) = byte.filter(|&b| self.accepts_continuation(b)) {
                self.pending.push(byte, recording);
                if self.pending.data[0] == 0x8f && self.page == EUC_JP && self.pending.len == 2 {
                    return Ok(());
                }
                let bytes = std::mem::take(&mut self.pending);
                let value = batch.decode_unit(self.page, bytes.raw())?;
                return emit(Event::Character(DecodedUnit { value, bytes }), self.unit_interval);
            }
            let bytes = std::mem::take(&mut self.pending);
            emit(Event::Character(DecodedUnit { value: None, bytes }), self.unit_interval)?;
        }
        let byte = match byte { None => return Ok(()), Some(byte) => byte };
        let mut bytes = SourceBytes::default();
        bytes.push(byte, recording);
        let value = if in_vt() {
            Some(byte.into())
        } else if self.page == 932 && self.shift_kana && matches!(byte, 0x0e | 0x0f) {
            self.kana = byte == 0x0e;
            return emit(Event::Codec(bytes), interval);
        } else if self.starts_unit(byte) {
            self.pending = bytes;
            self.unit_interval = interval;
            return Ok(());
        } else if byte < 0x20 || byte == 0x7f {
            Some(byte.into())
        } else {
            let mapped = if self.kana && (0x21..=0x5f).contains(&byte) { byte + 0x80 } else { byte };
            batch.decode_unit(self.page, &[mapped])?
        };
        emit(Event::Character(DecodedUnit { value, bytes }), interval)
    }

    fn starts_unit(&self, byte: u8) -> bool {
        match self.page {
            932 => matches!(byte, 0x81..=0x9f | 0xe0..=0xfc),
            936 | 949 | 950 => (0x81..=0xfe).contains(&byte),
            EUC_JP => matches!(byte, 0x8e | 0x8f | 0xa1..=0xfe),
            _ => false,
        }
    }

    fn accepts_continuation(&self, byte: u8) -> bool {
        match self.page {
            932 => matches!(byte, 0x40..=0x7e | 0x80..=0xfc),
            936 => matches!(byte, 0x40..=0x7e | 0x80..=0xfe),
            949 => matches!(byte, 0x41..=0x5a | 0x61..=0x7a | 0x81..=0xfe),
            950 => matches!(byte, 0x40..=0x7e | 0xa1..=0xfe),
            EUC_JP if self.pending.data[0] == 0x8e => (0xa1..=0xdf).contains(&byte),
            EUC_JP => (0xa1..=0xfe).contains(&byte),
            _ => false,
        }
    }

    fn emit_vt_bytes(
        mut bytes: SourceBytes,
        owner: u32,
        emit: &mut impl FnMut(Event, u32) -> Result<(), i32>,
    ) -> Result<(), i32> {
        while bytes.len != 0 {
            let value = Some(u32::from(bytes.data[0]));
            emit(Event::Character(DecodedUnit { value, bytes: bytes.take_prefix(1) }), owner)?;
        }
        Ok(())
    }

    fn jis_step(
        &mut self,
        input: DecodeInput<impl Fn() -> bool>,
        emit: &mut impl FnMut(Event, u32) -> Result<(), i32>,
    ) -> Result<(), i32> {
        let DecodeInput { byte, in_vt, interval, recording } = input;
        let designation = self.pending.raw().first() == Some(&27);
        let byte = match byte {
            Some(byte) => byte,
            None => {
                if designation {
                    let prefix = std::mem::take(&mut self.pending);
                    if !self.prefix_emitted {
                        emit(Event::Fragment(prefix), self.unit_interval)?;
                    }
                }
                if self.jis.is_some() {
                    self.convert_jis(SourceBytes::default(), interval, true, emit)?;
                    self.g2 = G2::Unassigned;
                }
                return Ok(());
            }
        };
        let mut current = SourceBytes::default();
        current.push(byte, recording);
        if designation && !byte.is_ascii() {
            // A VT spelling is seven-bit. Hand the prefix back to the parser
            // and decode the offending byte with the current JIS repertoire.
            Self::emit_vt_bytes(std::mem::take(&mut self.pending), self.unit_interval, emit)?;
            return self.convert_jis(current, interval, false, emit);
        }
        if designation && (0x20..=0x7e).contains(&byte) {
            self.pending.push(byte, recording);
            let raw = self.pending.raw();
            if matches!(raw, [27, b'$' | b'(' | b'&' | b'.'] | [27, b'$', b'(']) {
                self.prefix_emitted = false;
                return Ok(());
            }
            let bytes = std::mem::take(&mut self.pending);
            let owner = self.unit_interval;
            // Only the designations accepted by the two Japanese converters
            // belong to ICU. The VT parser must see every other ESC intact.
            // SS2 without a G2 set remains an unsupported VT escape.
            let g2 = matches!(bytes.raw(), [27, b'.', b'A' | b'F']);
            let ss2 = bytes.raw() == b"\x1bN" && self.g2 != G2::Unassigned;
            if g2 || ss2 || matches!(bytes.raw(),
                [27, b'(', b'B' | b'H' | b'I' | b'J']
                | [27, b'$', b'@' | b'A' | b'B']
                | [27, b'$', b'(', b'C' | b'D']
                | [27, b'&', b'@'])
            {
                self.convert_jis(bytes, owner, false, emit)?;
                if g2 && self.g2 == G2::Unassigned { self.g2 = G2::Designated; }
                if ss2 { self.g2 = G2::SingleShift; }
                return Ok(());
            }
            return Self::emit_vt_bytes(bytes, owner, emit);
        }
        if designation {
            // C0 and DEL act immediately. Retain an interrupted designation for
            // interpretation, but never submit those prefix bytes a second time.
            if !self.prefix_emitted {
                emit(Event::Fragment(self.pending), self.unit_interval)?;
                self.pending.skipped = self.pending.len;
                self.prefix_emitted = true;
            }
            if matches!(byte, 27 | 24 | 26) { self.pending = SourceBytes::default(); }
            if self.shift_kana && matches!(byte, 14 | 15) {
                let prefix = std::mem::take(&mut self.pending);
                let result = self.convert_jis(current, interval, false, emit);
                self.pending = prefix;
                return result;
            }
        }
        if !designation && self.pending.len != 0 && (in_vt() || !(0x21..=0x7e).contains(&byte)) {
            // Only a JIS graphic byte can complete a double-byte character.
            // Finish the lead alone before ICU can absorb an invalid trail.
            self.convert_jis(SourceBytes::default(), interval, false, emit)?;
        }
        // ESC may start a fresh designation even when it interrupts a CSI.
        if byte == 27 {
            self.pending = current;
            self.unit_interval = interval;
            self.prefix_emitted = false;
            return Ok(());
        }
        // G2 has 96 positions. After SS2, 0x7f is its final graphic (Latin
        // small y with diaeresis in Latin-1), not a terminal DEL.
        let g2_graphic = self.g2 == G2::SingleShift && byte == 0x7f;
        let kana_shift = self.shift_kana && matches!(byte, 14 | 15);
        if in_vt() || designation || byte.is_ascii_control() && !kana_shift && !g2_graphic {
            return emit(Event::Character(DecodedUnit { value: Some(byte.into()), bytes: current }), interval);
        }
        self.convert_jis(current, interval, false, emit)
    }

    fn convert_jis(
        &mut self,
        input: SourceBytes,
        interval: u32,
        flush: bool,
        emit: &mut impl FnMut(Event, u32) -> Result<(), i32>,
    ) -> Result<(), i32> {
        if self.jis.is_none() {
            let name = if self.shift_kana {
                windows_icu::JIS_SHIFT_KANA
            } else {
                windows_icu::JIS_EIGHT_BIT_KANA
            };
            self.jis = Some(open_receive_converter(name, false)?);
        }
        let mut output = [0; 16];
        let mut offsets = [0; 16];
        let interrupt = !flush && input.len == 0;
        let raw = if interrupt { &[0][..] } else { input.raw() };
        let (written, pending) = self.jis.as_mut().unwrap()
            .receive(raw, &mut output, &mut offsets, flush)?;
        if input.len == 1 && self.g2 == G2::SingleShift {
            self.g2 = G2::Designated;
        }
        let mut bytes = std::mem::take(&mut self.pending);
        let prior = bytes.len;
        if prior == 0 {
            bytes = input;
        } else {
            for (i, &byte) in input.raw().iter().enumerate() {
                if bytes.len == bytes.data.len() { return Err(3); }
                bytes.push(byte, i >= input.skipped);
            }
        }
        // ICU offsets refer to the new slice. A buffered character can precede
        // a rejected continuation that ICU reprocesses as its own character.
        let consumed = bytes.len.checked_sub(pending).ok_or(3)?;
        let mut start = 0;
        let mut i = 0;
        for character in char::decode_utf16(output[..written].iter().copied()) {
            let scalar = character.unwrap_or(char::REPLACEMENT_CHARACTER);
            i += scalar.len_utf16();
            if interrupt && scalar == '\0' { continue; }
            let end = if i == written { consumed } else {
                (prior + offsets[i].max(0) as usize).min(consumed)
            };
            let owner = if start < prior { self.unit_interval } else { interval };
            let value = (scalar != char::REPLACEMENT_CHARACTER).then_some(scalar as u32);
            let unit = DecodedUnit { value, bytes: bytes.take_prefix(end.checked_sub(start).ok_or(3)?) };
            emit(Event::Character(unit), owner)?;
            start = end;
        }
        if consumed > start {
            emit(Event::Codec(bytes.take_prefix(consumed - start)), interval)?;
        }
        if pending != 0 {
            if consumed >= prior { self.unit_interval = interval; }
            self.pending = bytes;
        }
        Ok(())
    }
}
