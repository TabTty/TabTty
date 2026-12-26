use crate::encoding::{IcuEncoding, LegacyEncoding};
use crate::legacy_encode::windows;
use crate::receive::{DecodedUnit, SourceBytes};
use crate::windows_icu::{Apartment, Converter};

const JIS: LegacyEncoding = LegacyEncoding::Icu(IcuEncoding::Jis);
const EUC_JP: LegacyEncoding = LegacyEncoding::Icu(IcuEncoding::EucJp);
pub(crate) const ICU_RECEIVE_INITIALIZATION: i32 = 9;

#[derive(Default)]
struct BatchConverter {
    // Close the converter before releasing the apartment that opened it.
    icu: Option<(Converter, Apartment)>,
}

impl BatchConverter {
    fn decode_unit(&mut self, encoding: LegacyEncoding, bytes: &[u8]) -> Result<Option<u32>, i32> {
        let codec = match encoding {
            LegacyEncoding::Windows(page) => return Ok(windows::decode(page, bytes).map(u32::from)),
            LegacyEncoding::Icu(codec) => codec,
        };
        if !codec.accepts_unit(bytes) { return Ok(None); }
        if self.icu.is_none() {
            let apartment = receive_apartment()?;
            let converter = open_receive_converter(codec.name(false), true)?;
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

fn with_jis_apartment_if_needed<T>(jis: bool, operation: impl FnOnce() -> Result<T, i32>) -> Result<T, i32> {
    // The apartment covers the whole JIS walk, including cleanup of a preview
    // or filename converter on error. A live source keeps its converter across walks.
    // Stateless ICU converters enter lazily on the first accepted unit.
    let _apartment = jis.then(receive_apartment).transpose()?;
    operation()
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static OPEN_ATTEMPTS: std::cell::Cell<usize> = std::cell::Cell::new(0);
    pub(crate) static FAIL_ON_OPEN: std::cell::Cell<Option<usize>> = std::cell::Cell::new(None);
}

// Names are isolated codec streams. Stage UTF-16 until the final unit is
// complete so malformed input never exposes a usable filename prefix.
pub(crate) fn decode_component(page: u32, bytes: &[u8]) -> Result<Vec<u16>, i32> {
    let encoding = LegacyEncoding::select(page)?;
    with_jis_apartment_if_needed(encoding == JIS, || {
        let mut codec = Receiver::new(encoding, false);
        let mut pending_bytes = SourceBytes::default();
        let mut name = Vec::new();
        name.try_reserve_exact(bytes.len()).map_err(|_| 2)?;
        codec.walk(&mut pending_bytes, bytes, true, |receiver, _, byte| {
            // An interrupted JIS designation in a name is literal text.
            // There is no terminal parser to execute the intervening control.
            if encoding == JIS && receiver.pending.raw().first() == Some(&27)
                && byte.is_some_and(|b| b.is_ascii_control())
            {
                let pending = std::mem::take(receiver.pending);
                name.extend(pending.raw().iter().copied().map(u16::from));
            }
            let input = DecodeInput { byte, in_vt: || false, recording: false };
            receiver.decode_unit(input, |event| {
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
            })
        })?;
        if pending_bytes.len != 0 { return Err(1); }
        Ok(name)
    })
}

pub(crate) enum Event {
    Character(DecodedUnit),
    Codec(SourceBytes),
    Fragment(SourceBytes),
}

struct DecodeInput<F> {
    byte: Option<u8>,
    // Rejecting a pending lead can end a VT sequence before this byte is retried.
    in_vt: F,
    recording: bool,
}

pub(crate) enum Receiver {
    Jis(JisReceiver),
    Units(UnitReceiver),
}

impl Receiver {
    pub(crate) fn new(encoding: LegacyEncoding, shift_kana: bool) -> Self {
        if encoding == JIS {
            Self::Jis(JisReceiver::new(shift_kana))
        } else {
            Self::Units(UnitReceiver { encoding, shift_kana, kana: false })
        }
    }

    fn clone_state(&self) -> Result<Self, i32> {
        match self {
            Self::Jis(jis) => Ok(Self::Jis(jis.clone_state()?)),
            Self::Units(units) => Ok(Self::Units(*units)),
        }
    }

    pub(crate) fn requires_apartment(&self) -> bool {
        matches!(self, Self::Jis(_))
    }

    fn walk(
        &mut self,
        pending: &mut SourceBytes,
        payload: &[u8],
        flush: bool,
        mut step: impl FnMut(&mut LegacyInput<'_>, usize, Option<u8>) -> Result<(), i32>,
    ) -> Result<(), i32> {
        let mut receiver = LegacyInput { codec: self, pending, batch: BatchConverter::default() };
        for (offset, byte) in payload.iter().copied().map(Some).chain(flush.then_some(None)).enumerate() {
            step(&mut receiver, offset, byte)?;
        }
        Ok(())
    }
}

pub(crate) enum LegacyBatch<'a> {
    Live(&'a mut Receiver, &'a mut SourceBytes, bool),
    Estimate(&'a Receiver, SourceBytes),
}

impl LegacyBatch<'_> {
    pub(crate) fn decode_terminal(
        self,
        payload: &[u8],
        flush: bool,
        in_vt: impl Fn(Option<u8>) -> bool,
        mut apply: impl FnMut(Event, usize) -> Result<(), i32>,
    ) -> Result<(), i32> {
        let jis = match &self {
            Self::Live(receiver, ..) => receiver.requires_apartment(),
            Self::Estimate(receiver, ..) => receiver.requires_apartment(),
        };
        with_jis_apartment_if_needed(jis, || {
            let mut preview;
            let mut prefix;
            let (codec, pending, recording) = match self {
                Self::Live(receiver, pending, recording) => (receiver, pending, recording),
                Self::Estimate(receiver, pending) => {
                    preview = receiver.clone_state()?;
                    prefix = pending;
                    (&mut preview, &mut prefix, false)
                }
            };
            codec.walk(pending, payload, flush, |receiver, offset, byte| {
                let input = DecodeInput { byte, in_vt: || in_vt(byte), recording };
                receiver.decode_byte(input, |event| apply(event, offset))
            })
        })
    }
}

struct LegacyInput<'a> {
    codec: &'a mut Receiver,
    pending: &'a mut SourceBytes,
    batch: BatchConverter,
}

impl LegacyInput<'_> {
    fn decode_byte(
        &mut self,
        input: DecodeInput<impl Fn() -> bool>,
        mut emit: impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        // Only a terminal has a G0 set to restore. Let its parser handle
        // the ASCII return once, keeping the codec's scalar stream clean.
        self.decode_unit(input, |event| match event {
            Event::Codec(bytes) if bytes.raw() == b"\x1b(B" => emit_vt_bytes(bytes, &mut emit),
            _ => emit(event),
        })
    }

    fn decode_unit(
        &mut self,
        input: DecodeInput<impl Fn() -> bool>,
        mut emit: impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        match self.codec {
            Receiver::Jis(jis) => jis.decode_unit(self.pending, input, &mut emit),
            Receiver::Units(units) => units.decode_unit(self.pending, &mut self.batch, input, &mut emit),
        }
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

#[derive(Clone, Copy)]
pub(crate) struct UnitReceiver {
    encoding: LegacyEncoding,
    shift_kana: bool,
    kana: bool,
}

impl UnitReceiver {
    fn decode_unit(
        &mut self,
        pending: &mut SourceBytes,
        batch: &mut BatchConverter,
        input: DecodeInput<impl Fn() -> bool>,
        emit: &mut impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        let DecodeInput { byte, in_vt, recording } = input;
        if pending.len != 0 {
            let lead = pending.data[0];
            if let Some(byte) = byte.filter(|&b| self.encoding.accepts_continuation(lead, b)) {
                pending.push(byte, recording);
                if lead == 0x8f && self.encoding == EUC_JP && pending.len == 2 {
                    return Ok(());
                }
                let bytes = std::mem::take(pending);
                let value = batch.decode_unit(self.encoding, bytes.raw())?;
                return emit(Event::Character(DecodedUnit { value, bytes }));
            }
            let bytes = std::mem::take(pending);
            emit(Event::Character(DecodedUnit { value: None, bytes }))?;
        }
        let byte = match byte { None => return Ok(()), Some(byte) => byte };
        let mut bytes = SourceBytes::default();
        bytes.push(byte, recording);
        let value = if in_vt() {
            Some(byte.into())
        } else if self.encoding == LegacyEncoding::Windows(932) && self.shift_kana && matches!(byte, 0x0e | 0x0f) {
            self.kana = byte == 0x0e;
            return emit(Event::Codec(bytes));
        } else if self.encoding.starts_unit(byte) {
            *pending = bytes;
            return Ok(());
        } else if byte < 0x20 || byte == 0x7f {
            Some(byte.into())
        } else {
            let mapped = if self.kana && (0x21..=0x5f).contains(&byte) { byte + 0x80 } else { byte };
            batch.decode_unit(self.encoding, &[mapped])?
        };
        emit(Event::Character(DecodedUnit { value, bytes }))
    }
}

// Only the routing of ESC N and DEL depends on G2 here. ICU retains the
// selected repertoire and the character set to restore after a single shift.
#[derive(Clone, Copy, PartialEq)]
enum G2 {
    Unassigned,
    Designated,
    SingleShift,
}

pub(crate) struct JisReceiver {
    shift_kana: bool,
    converter: Option<Converter>,
    g2: G2,
    // A control can interrupt a designation more than once. Whether its
    // current prefix has been emitted is independent of Text eligibility.
    prefix_emitted: bool,
}

impl JisReceiver {
    fn new(shift_kana: bool) -> Self {
        Self { shift_kana, converter: None, g2: G2::Unassigned, prefix_emitted: false }
    }

    fn clone_state(&self) -> Result<Self, i32> {
        let converter = self.converter.as_ref().map(Converter::clone_state).transpose()
            .map_err(|_| ICU_RECEIVE_INITIALIZATION)?;
        Ok(Self { converter, ..*self })
    }

    fn decode_unit(
        &mut self,
        pending: &mut SourceBytes,
        input: DecodeInput<impl Fn() -> bool>,
        emit: &mut impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        self.step(pending, input, emit)?;
        // ICU can buffer an impossible lead in a double-byte repertoire.
        // Resolve it in this step, before a cutoff or another source runs.
        if matches!(pending.raw(), [0x20 | 0x80..=0xff]) {
            self.convert(pending, SourceBytes::default(), false, emit)?;
        }
        Ok(())
    }

    fn step(
        &mut self,
        pending: &mut SourceBytes,
        input: DecodeInput<impl Fn() -> bool>,
        emit: &mut impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        let DecodeInput { byte, in_vt, recording } = input;
        let designation = pending.raw().first() == Some(&27);
        let byte = match byte {
            Some(byte) => byte,
            None => {
                if designation {
                    let prefix = std::mem::take(pending);
                    if !self.prefix_emitted {
                        emit(Event::Fragment(prefix))?;
                    }
                }
                if self.converter.is_some() {
                    self.convert(pending, SourceBytes::default(), true, emit)?;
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
            emit_vt_bytes(std::mem::take(pending), emit)?;
            return self.convert(pending, current, false, emit);
        }
        if designation && (0x20..=0x7e).contains(&byte) {
            pending.push(byte, recording);
            let raw = pending.raw();
            if matches!(raw, [27, b'$' | b'(' | b'&' | b'.'] | [27, b'$', b'(']) {
                self.prefix_emitted = false;
                return Ok(());
            }
            let bytes = std::mem::take(pending);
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
                self.convert(pending, bytes, false, emit)?;
                if g2 && self.g2 == G2::Unassigned { self.g2 = G2::Designated; }
                if ss2 { self.g2 = G2::SingleShift; }
                return Ok(());
            }
            return emit_vt_bytes(bytes, emit);
        }
        if designation {
            // C0 and DEL act immediately. Retain an interrupted designation for
            // interpretation, but never submit those prefix bytes a second time.
            if !self.prefix_emitted {
                emit(Event::Fragment(*pending))?;
                pending.skip_recorded();
                self.prefix_emitted = true;
            }
            if matches!(byte, 27 | 24 | 26) { *pending = SourceBytes::default(); }
            if self.shift_kana && matches!(byte, 14 | 15) {
                // The shift has its own bytes. Keep the unfinished ESC intact.
                return self.convert(&mut SourceBytes::default(), current, false, emit);
            }
        }
        if !designation && pending.len != 0 && (in_vt() || !(0x21..=0x7e).contains(&byte)) {
            // Only a JIS graphic byte can complete a double-byte character.
            // Finish the lead alone before ICU can absorb an invalid trail.
            self.convert(pending, SourceBytes::default(), false, emit)?;
        }
        // ESC may start a fresh designation even when it interrupts a CSI.
        if byte == 27 {
            *pending = current;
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
        self.convert(pending, current, false, emit)
    }

    fn convert(
        &mut self,
        pending: &mut SourceBytes,
        input: SourceBytes,
        flush: bool,
        emit: &mut impl FnMut(Event) -> Result<(), i32>,
    ) -> Result<(), i32> {
        let converter = match &mut self.converter {
            Some(converter) => converter,
            slot @ None => slot.insert(open_receive_converter(IcuEncoding::Jis.name(self.shift_kana), false)?),
        };
        let mut output = [0; 16];
        let mut offsets = [0; 16];
        let interrupt = !flush && input.len == 0;
        let raw = if interrupt { &[0][..] } else { input.raw() };
        let (written, buffered) = converter.receive(raw, &mut output, &mut offsets, flush)?;
        if input.len == 1 && self.g2 == G2::SingleShift {
            self.g2 = G2::Designated;
        }
        let mut bytes = std::mem::take(pending);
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
        let consumed = bytes.len.checked_sub(buffered).ok_or(3)?;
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
        if buffered != 0 {
            *pending = bytes;
        }
        Ok(())
    }
}
