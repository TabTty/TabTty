use crate::legacy_encode::{decode_windows_unit, euc_unit, supports};
use crate::receive::{DecodedUnit, SourceBytes};
use crate::windows_icu::{self, Apartment, Converter};

const JIS: u32 = 50220;
const EUC_JP: u32 = 51932;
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

// Names are isolated codec streams. Stage UTF-16 until the final unit is
// complete so malformed input never exposes a usable filename prefix.
pub(crate) fn decode_component(page: u32, bytes: &[u8]) -> Result<Vec<u16>, i32> {
    let decode = || {
        let mut receiver = Receiver::new(page, false)?;
        let mut batch = BatchConverter::default();
        let mut name = Vec::new();
        name.try_reserve_exact(bytes.len()).map_err(|_| 2)?;
        for byte in bytes.iter().copied().map(Some).chain([None]) {
            // An interrupted JIS designation in a name is literal text.
            // There is no terminal parser to execute the intervening control.
            if page == JIS && receiver.pending.raw().first() == Some(&27)
                && byte.is_some_and(|b| b.is_ascii_control())
            {
                let pending = std::mem::take(&mut receiver.pending);
                name.extend(pending.raw().iter().copied().map(u16::from));
            }
            let input = DecodeInput { byte, in_vt: || false, recording: false };
            receiver.decode_unit(&mut batch, input, |event| {
                match event {
                    Event::Character(unit) => {
                        let scalar = char::from_u32(unit.scalar()).ok_or(1)?;
                        if scalar == char::REPLACEMENT_CHARACTER { return Err(1); }
                        name.extend_from_slice(scalar.encode_utf16(&mut [0; 2]));
                    }
                    Event::Fragment(_) => return Err(1),
                    Event::Codec(_) => {}
                }
                Ok(())
            })?;
        }
        if receiver.pending.len != 0 { return Err(1); }
        Ok(name)
    };
    if page == JIS { in_receive_apartment(decode) } else { decode() }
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
            jis,
            g2: self.g2,
            prefix_emitted: self.prefix_emitted,
        })
    }

    pub(crate) fn requires_apartment(&self) -> bool {
        self.page == JIS
    }

    pub(crate) fn decode_byte(
        &mut self,
        batch: &mut BatchConverter,
        input: DecodeInput<impl Fn() -> bool>,
        mut emit: impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        // Only a terminal has a G0 set to restore. Let its parser handle
        // the ASCII return once, keeping the codec's scalar stream clean.
        self.decode_unit(batch, input, |event| match event {
            Event::Codec(bytes) if bytes.raw() == b"\x1b(B" => Self::emit_vt_bytes(bytes, &mut emit),
            _ => emit(event),
        })
    }

    fn decode_unit(
        &mut self,
        batch: &mut BatchConverter,
        input: DecodeInput<impl Fn() -> bool>,
        mut emit: impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        if self.page == JIS {
            self.jis_step(input, &mut emit)?;
            // ICU can buffer an impossible lead in a double-byte repertoire.
            // Resolve it in this step, before a cutoff or another source runs.
            if matches!(self.pending.raw(), [0x20 | 0x80..=0xff]) {
                self.convert_jis(SourceBytes::default(), false, &mut emit)?;
            }
            return Ok(());
        }
        let DecodeInput { byte, in_vt, recording } = input;
        if self.pending.len != 0 {
            if let Some(byte) = byte.filter(|&b| self.accepts_continuation(b)) {
                self.pending.push(byte, recording);
                if self.pending.data[0] == 0x8f && self.page == EUC_JP && self.pending.len == 2 {
                    return Ok(());
                }
                let bytes = std::mem::take(&mut self.pending);
                let value = batch.decode_unit(self.page, bytes.raw())?;
                return emit(Event::Character(DecodedUnit { value, bytes }));
            }
            let bytes = std::mem::take(&mut self.pending);
            emit(Event::Character(DecodedUnit { value: None, bytes }))?;
        }
        let byte = match byte { None => return Ok(()), Some(byte) => byte };
        let mut bytes = SourceBytes::default();
        bytes.push(byte, recording);
        let value = if in_vt() {
            Some(byte.into())
        } else if self.page == 932 && self.shift_kana && matches!(byte, 0x0e | 0x0f) {
            self.kana = byte == 0x0e;
            return emit(Event::Codec(bytes));
        } else if self.starts_unit(byte) {
            self.pending = bytes;
            return Ok(());
        } else if byte < 0x20 || byte == 0x7f {
            Some(byte.into())
        } else {
            let mapped = if self.kana && (0x21..=0x5f).contains(&byte) { byte + 0x80 } else { byte };
            batch.decode_unit(self.page, &[mapped])?
        };
        emit(Event::Character(DecodedUnit { value, bytes }))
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
        emit: &mut impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        while bytes.len != 0 {
            let value = Some(u32::from(bytes.data[0]));
            emit(Event::Character(DecodedUnit { value, bytes: bytes.take_prefix(1) }))?;
        }
        Ok(())
    }

    fn jis_step(
        &mut self,
        input: DecodeInput<impl Fn() -> bool>,
        emit: &mut impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        let DecodeInput { byte, in_vt, recording } = input;
        let designation = self.pending.raw().first() == Some(&27);
        let byte = match byte {
            Some(byte) => byte,
            None => {
                if designation {
                    let prefix = std::mem::take(&mut self.pending);
                    if !self.prefix_emitted {
                        emit(Event::Fragment(prefix))?;
                    }
                }
                if self.jis.is_some() {
                    self.convert_jis(SourceBytes::default(), true, emit)?;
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
            Self::emit_vt_bytes(std::mem::take(&mut self.pending), emit)?;
            return self.convert_jis(current, false, emit);
        }
        if designation && (0x20..=0x7e).contains(&byte) {
            self.pending.push(byte, recording);
            let raw = self.pending.raw();
            if matches!(raw, [27, b'$' | b'(' | b'&' | b'.'] | [27, b'$', b'(']) {
                self.prefix_emitted = false;
                return Ok(());
            }
            let bytes = std::mem::take(&mut self.pending);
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
                self.convert_jis(bytes, false, emit)?;
                if g2 && self.g2 == G2::Unassigned { self.g2 = G2::Designated; }
                if ss2 { self.g2 = G2::SingleShift; }
                return Ok(());
            }
            return Self::emit_vt_bytes(bytes, emit);
        }
        if designation {
            // C0 and DEL act immediately. Retain an interrupted designation for
            // interpretation, but never submit those prefix bytes a second time.
            if !self.prefix_emitted {
                emit(Event::Fragment(self.pending))?;
                self.pending.skipped = self.pending.len;
                self.prefix_emitted = true;
            }
            if matches!(byte, 27 | 24 | 26) { self.pending = SourceBytes::default(); }
            if self.shift_kana && matches!(byte, 14 | 15) {
                let prefix = std::mem::take(&mut self.pending);
                let result = self.convert_jis(current, false, emit);
                self.pending = prefix;
                return result;
            }
        }
        if !designation && self.pending.len != 0 && (in_vt() || !(0x21..=0x7e).contains(&byte)) {
            // Only a JIS graphic byte can complete a double-byte character.
            // Finish the lead alone before ICU can absorb an invalid trail.
            self.convert_jis(SourceBytes::default(), false, emit)?;
        }
        // ESC may start a fresh designation even when it interrupts a CSI.
        if byte == 27 {
            self.pending = current;
            self.prefix_emitted = false;
            return Ok(());
        }
        // G2 has 96 positions. After SS2, 0x7f is its final graphic (Latin
        // small y with diaeresis in Latin-1), not a terminal DEL.
        let g2_graphic = self.g2 == G2::SingleShift && byte == 0x7f;
        let kana_shift = self.shift_kana && matches!(byte, 14 | 15);
        if in_vt() || designation || byte.is_ascii_control() && !kana_shift && !g2_graphic {
            return emit(Event::Character(DecodedUnit { value: Some(byte.into()), bytes: current }));
        }
        self.convert_jis(current, false, emit)
    }

    fn convert_jis(
        &mut self,
        input: SourceBytes,
        flush: bool,
        emit: &mut impl FnMut(Event) -> Result<(), i32>,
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
            let value = (scalar != char::REPLACEMENT_CHARACTER).then_some(scalar as u32);
            let unit = DecodedUnit { value, bytes: bytes.take_prefix(end.checked_sub(start).ok_or(3)?) };
            emit(Event::Character(unit))?;
            start = end;
        }
        if consumed > start {
            emit(Event::Codec(bytes.take_prefix(consumed - start)))?;
        }
        if pending != 0 {
            self.pending = bytes;
        }
        Ok(())
    }
}
