use crate::encoding::LegacyEncoding;
#[cfg(windows)]
use crate::{encoding::IcuEncoding, windows_icu};

pub(crate) const LIMIT: usize = 1024 * 1024;
pub(crate) const SHIFT_KANA: u32 = 8;
pub(crate) const JOIN_CRLF: u32 = 16;

pub(crate) fn check_lengths(source_units: u32, payload_bytes: u32) -> Result<(), i32> {
    if source_units as usize > LIMIT || payload_bytes as usize > LIMIT {
        return Err(2);
    }
    Ok(())
}

struct WipeOnDrop<'a, T: Copy + Default>(&'a mut [T]);

impl<T: Copy + Default> Drop for WipeOnDrop<'_, T> {
    fn drop(&mut self) {
        for unit in self.0.iter_mut() {
            // Clear password scratch storage even when conversion returns early.
            unsafe { std::ptr::write_volatile(unit, T::default()) };
        }
    }
}

pub(crate) fn encode(
    page: u32,
    input: &[u16],
    flags: u32,
    mut destination: Option<&mut [u8]>,
) -> Result<usize, i32> {
    let encoding = LegacyEncoding::select(page)?;
    #[cfg(windows)]
    if let LegacyEncoding::Icu(codec) = encoding {
        return windows_icu::with_converter(codec.name(flags & SHIFT_KANA != 0), |converter| {
            // encode_input only supplies a destination after strict measurement
            // in this call. Start the bulk write with a fresh converter.
            if let Some(bytes) = destination {
                let written = converter.encode(input, bytes)?;
                return if written == bytes.len() { Ok(written) } else { Err(3) };
            }
            // ICU can ignore some Unicode format characters. Validate every
            // scalar exactly before accepting any byte from the full conversion.
            let mut source = [0; 2];
            let source = WipeOnDrop(&mut source);
            let mut bytes = [0; 16];
            let bytes = WipeOnDrop(&mut bytes);
            let mut decoded = [0; 2];
            let decoded = WipeOnDrop(&mut decoded);
            for scalar in char::decode_utf16(input.iter().copied()) {
                let original = scalar.map_err(|_| 1)?.encode_utf16(source.0);
                let count = converter.encode(original, bytes.0)?;
                if count == 0
                    || !codec.accepts_unit(&bytes.0[..count])
                    || converter.decode(&bytes.0[..count], decoded.0)? != original.len()
                    || &decoded.0[..original.len()] != original
                {
                    return Err(1);
                }
            }
            let length = converter.encoded_length(input)?;
            if length > LIMIT {
                return Err(2);
            }
            Ok(length)
        });
    }
    #[cfg(not(windows))]
    let _ = (encoding, flags);
    let mut length = 0;
    let mut encoded = [0; 2];
    let encoded = WipeOnDrop(&mut encoded);
    for scalar in char::decode_utf16(input.iter().copied()) {
        let count = windows::encode(page, scalar.map_err(|_| 1)?, encoded.0)?;
        let end = length + count;
        if end > LIMIT {
            return Err(2);
        }
        if let Some(bytes) = &mut destination {
            bytes
                .get_mut(length..end)
                .ok_or(2)?
                .copy_from_slice(&encoded.0[..count]);
        }
        length = end;
    }
    Ok(length)
}

pub(crate) struct TransmitBoundary {
    pub source_units: usize,
    pub payload_bytes: usize,
    pub echo_bytes: u32,
}

pub(crate) fn visit_transmit_units(
    page: u32,
    input: &[u16],
    flags: u32,
    encoded: &[u8],
    mut visit: impl FnMut(TransmitBoundary),
) -> Result<(), i32> {
    let join_crlf = flags & JOIN_CRLF != 0;
    let mut source = 0;
    let mut echo_bytes = 0;
    let mut position = 0;
    let mut unit = |scalar: char, bytes: &[u8], position: &mut usize| -> Result<(), i32> {
        if !encoded
            .get(*position..)
            .map_or(false, |tail| tail.starts_with(bytes))
        {
            return Err(3);
        }
        *position += bytes.len();
        source += scalar.len_utf16();
        echo_bytes += scalar.len_utf8() as u32;
        if !join_crlf || scalar != '\r' || input.get(source) != Some(&10) {
            // A bulk conversion's trailing reset belongs to the final source unit.
            visit(TransmitBoundary {
                source_units: source,
                payload_bytes: if source == input.len() { encoded.len() } else { *position },
                echo_bytes,
            });
        }
        Ok(())
    };
    let encoding = LegacyEncoding::for_profile(page)?;
    #[cfg(windows)]
    if let Some(LegacyEncoding::Icu(codec)) = encoding {
        let name = codec.name(flags & SHIFT_KANA != 0);
        return visit_icu_output(name, input, |scalar, bytes| match scalar {
            Some(scalar) => unit(scalar, bytes, &mut position),
            None if encoded.get(position..) == Some(bytes) => Ok(()),
            None => Err(3),
        });
    }
    let mut bytes = [0; 4];
    let bytes = WipeOnDrop(&mut bytes);
    for scalar in char::decode_utf16(input.iter().copied()) {
        let scalar = scalar.map_err(|_| 1)?;
        if encoding.is_none() {
            unit(scalar, scalar.encode_utf8(bytes.0).as_bytes(), &mut position)?;
        } else {
            let count = windows::encode(page, scalar, bytes.0)?;
            unit(scalar, &bytes.0[..count], &mut position)?;
        }
    }
    if position != encoded.len() {
        return Err(3);
    }
    Ok(())
}

pub(crate) fn closure(
    page: u32,
    input: &[u16],
    flags: u32,
    prefix: &[u8],
    output: &mut [u8],
) -> Result<usize, i32> {
    let encoding = LegacyEncoding::for_profile(page)?;
    #[cfg(windows)]
    if let Some(LegacyEncoding::Icu(codec @ IcuEncoding::Jis)) = encoding {
        let name = codec.name(flags & SHIFT_KANA != 0);
        let mut remaining = prefix;
        let mut written = 0;
        // Verify the submitted prefix one scalar at a time. Only the final codec reset can be returned.
        visit_icu_output(name, input, |scalar, bytes| {
            if scalar.is_some() {
                remaining = remaining.strip_prefix(bytes).ok_or(3)?;
            } else {
                let tail = bytes.strip_prefix(remaining).ok_or(3)?;
                // The prefix can already include part of the closing shift.
                if prefix.len() + tail.len() > LIMIT { return Err(2); }
                output.get_mut(..tail.len()).ok_or(2)?.copy_from_slice(tail);
                written = tail.len();
            }
            Ok(())
        })?;
        return Ok(written);
    }
    #[cfg(not(windows))]
    let _ = (encoding, input, flags, prefix, output);
    Ok(0)
}

#[cfg(windows)]
fn visit_icu_output(
    name: &'static [u8],
    input: &[u16],
    mut visit: impl FnMut(Option<char>, &[u8]) -> Result<(), i32>,
) -> Result<(), i32> {
    windows_icu::with_converter(name, |converter| {
        let mut output = [0; 16];
        let output = WipeOnDrop(&mut output);
        let mut source = [0; 2];
        let source = WipeOnDrop(&mut source);
        for scalar in char::decode_utf16(input.iter().copied()) {
            let scalar = scalar.map_err(|_| 1)?;
            let count = converter.send(scalar.encode_utf16(source.0), output.0, false)?;
            if count == 0 {
                return Err(3);
            }
            visit(Some(scalar), &output.0[..count])?;
        }
        let count = converter.send(&[], output.0, true)?;
        visit(None, &output.0[..count])
    })
}

#[cfg(windows)]
pub(crate) mod windows {
    use super::WipeOnDrop;

    #[link(name = "kernel32")]
    extern "system" {
        fn MultiByteToWideChar(
            page: u32,
            flags: u32,
            input: *const u8,
            bytes: i32,
            output: *mut u16,
            units: i32,
        ) -> i32;
        fn WideCharToMultiByte(
            page: u32,
            flags: u32,
            input: *const u16,
            units: i32,
            output: *mut u8,
            bytes: i32,
            default: *const u8,
            substituted: *mut i32,
        ) -> i32;
    }

    pub(crate) fn decode(page: u32, input: &[u8]) -> Option<u16> {
        let mut output = [0; 2];
        let output = WipeOnDrop(&mut output);
        let length = unsafe {
            MultiByteToWideChar(
                page,
                8,
                input.as_ptr(),
                input.len() as i32,
                output.0.as_mut_ptr(),
                2,
            )
        };
        (length == 1).then(|| output.0[0])
    }

    pub(super) fn encode(page: u32, scalar: char, output: &mut [u8]) -> Result<usize, i32> {
        let mut input = [0; 2];
        let input = WipeOnDrop(&mut input);
        let mut substituted = 0;
        let input = scalar.encode_utf16(input.0);
        if input.len() != 1 {
            return Err(1);
        }
        let length = unsafe {
            WideCharToMultiByte(
                page,
                0x400,
                input.as_ptr(),
                1,
                output.as_mut_ptr(),
                output.len() as i32,
                std::ptr::null(),
                &mut substituted,
            )
        };
        if length <= 0
            || substituted != 0
            || decode(page, &output[..length as usize]) != Some(input[0])
        {
            Err(1)
        } else {
            Ok(length as usize)
        }
    }
}

#[cfg(not(windows))]
mod windows {
    pub(super) fn encode(_: u32, _: char, _: &mut [u8]) -> Result<usize, i32> {
        Err(1)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn bytes(page: u32, text: &str, flags: u32) -> Result<Vec<u8>, i32> {
        let input: Vec<_> = text.encode_utf16().collect();
        let length = encode(page, &input, flags, None)?;
        let mut output = vec![0; length];
        let written = encode(page, &input, flags, Some(&mut output))?;
        assert_eq!(written, length);
        Ok(output)
    }

    #[test]
    fn windows_mappings_leave_undefined_units_undefined() {
        for byte in [0xa0, 0xfd, 0xfe, 0xff] {
            assert_eq!(windows::decode(932, &[byte]), None);
        }
        assert_eq!(windows::decode(857, &[0xd5]), None);
        assert_eq!(windows::decode(950, &[0xa2, 0xa4]), Some(0x2550));
        assert_eq!(bytes(932, "\u{301c}", 0), Err(1));
    }

    #[test]
    fn icu_owns_iso_euc_and_jis_mapping() {
        assert_eq!(bytes(28600, "Į", 0).unwrap(), [0xc7]);
        assert_eq!(bytes(28601, "ก", 0).unwrap(), [0xa1]);
        assert_eq!(bytes(28604, "Ḃ", 0).unwrap(), [0xa1]);
        assert_eq!(
            bytes(51932, "～①纊", 0).unwrap(),
            [0xa1, 0xc1, 0xad, 0xa1, 0xf9, 0xa1]
        );
        assert_eq!(bytes(51932, "¥", 0), Err(1));
        assert_eq!(bytes(50220, "～", 0).unwrap(), b"\x1b$B!A\x1b(B");
        assert_eq!(bytes(50220, "ｶ", 0).unwrap(), [0xb6]);
        assert_eq!(bytes(50220, "ｶ", 8).unwrap(), [0x0e, 0x36, 0x0f]);
    }
}
