use std::io::Write;

#[no_mangle]
pub unsafe extern "C" fn tc_input_text(
    text: *const u16, length: u32, bytes: *const u8, size: u32, alt: u32,
    payload: *mut u8, echo: *mut u8, echo_size: u32,
) -> i32 {
    if alt > 1 || !crate::valid(text) || bytes.is_null() || payload.is_null() || echo.is_null() {
        return 1;
    }
    crate::run(|| {
        crate::legacy_encode::check_lengths(length, size)?;
        if echo_size as usize > 3 * crate::legacy_encode::LIMIT { return Err(1); }
        let source = std::slice::from_raw_parts(text, length as usize);
        payload.add(alt as usize).copy_from(bytes, size as usize);
        if alt != 0 { payload.write(27); }
        let mut local = std::slice::from_raw_parts_mut(echo, echo_size as usize);
        for scalar in char::decode_utf16(source.iter().copied()) {
            let mut unit = [0; 4];
            local.write_all(scalar.map_err(|_| 1)?.encode_utf8(&mut unit).as_bytes()).map_err(|_| 2)?;
        }
        if !local.is_empty() { return Err(2); }
        Ok(())
    })
}

// The payload has already been unframed by the transport. Alt belongs to the
// first scalar. An uncertain suffix must be safe at *every* possible endpoint.
#[no_mangle]
pub unsafe extern "C" fn tc_input_progress(
    page: u32, text: *const u16, length: u32, flags: u32,
    bytes: *const u8, size: u32, confirmed: u32, pending: u32, echo_size: u32,
    out: *mut u32, reset: *mut u8,
) -> i32 {
    const ALT: u32 = 1;
    const KEY: u32 = 2;
    const FAILED: u32 = 32;
    const BREAK_REFUSED: u32 = 64;
    const VALID: u32 = ALT | KEY | crate::legacy_encode::SHIFT_KANA | crate::legacy_encode::JOIN_CRLF
        | FAILED | BREAK_REFUSED;
    let alt = flags & ALT;
    let key = flags & KEY != 0;
    let failed = flags & FAILED != 0;
    let refused = flags & BREAK_REFUSED != 0;
    if flags & !VALID != 0 || failed && refused || (length != 0 && !crate::valid(text)) || bytes.is_null()
        || !crate::valid(out) || reset.is_null() || size < alt
        || confirmed > size || pending > size - confirmed {
        return 1;
    }
    let partial_text = !key && confirmed != size && (confirmed != 0 || pending != 0);
    if partial_text && length == 0 { return 1; }
    crate::run(|| {
        crate::legacy_encode::check_lengths(length, size - alt)?;
        let mut next = if confirmed == 0 { 0 } else { size };
        let mut echo = if confirmed == size { echo_size } else { 0 };
        let mut boundary = confirmed == 0 || confirmed == size;
        let mut possible = 0;
        let mut suffix = 0;
        if partial_text {
            let input = std::slice::from_raw_parts(text, length as usize);
            let payload = std::slice::from_raw_parts(bytes, size as usize);
            let encoded = &payload[alt as usize..];
            let mut source = 0;
            crate::legacy_encode::visit_transmit_units(page, input, flags, encoded, |unit| {
                let end = unit.payload_bytes as u32 + alt;
                if end <= confirmed {
                    source = unit.source_units;
                    if echo_size != 0 { echo = unit.echo_bytes; }
                }
                if end == confirmed { boundary = true; }
                if end >= confirmed { next = next.min(end); }
                if end > confirmed && end <= confirmed + pending { possible += 1; }
            })?;
            if echo > echo_size { return Err(1); }
            if boundary && source > 0 {
                suffix = crate::legacy_encode::closure(page, &input[..source], flags,
                    &payload[alt as usize..confirmed as usize], std::slice::from_raw_parts_mut(reset, 16))?;
            }
        }
        let mut reusable = crate::session_order::tc_write_reusable(confirmed as i32, size as i32,
            pending as i32, key as i32, boundary as i32, (pending == possible) as i32);
        // BREAK refused the next request before it reached the driver.
        // Other failures cannot safely start another JIS designation.
        if suffix != 0 && (failed || reusable == 0 || pending != 0) {
            reusable = 0;
            suffix = 0;
        }
        out.write(echo);
        out.add(1).write(next);
        out.add(2).write(reusable as u32);
        out.add(3).write(suffix as u32);
        Ok(())
    })
}

#[cfg(test)]
const JOIN_CRLF_FLAG: u32 = 16;

#[test]
#[cfg(windows)]
fn interrupted_jis_only_resets_a_known_unissued_suffix() {
    const FAILED: u32 = 32;
    const BREAK_REFUSED: u32 = 64;
    let text: Vec<_> = "日本".encode_utf16().collect();
    let wire = b"\x1b$BF|K\\\x1b(B";
    let resolve = |failure, pending| {
        let mut out = [0; 4];
        let mut reset = [0; 16];
        assert_eq!(unsafe { crate::tc_input_progress(50220, text.as_ptr(), 2, failure, wire.as_ptr(),
            wire.len() as u32, 5, pending, 6, out.as_mut_ptr(), reset.as_mut_ptr()) }, 0);
        (out, reset[..out[3] as usize].to_vec())
    };
    assert_eq!(resolve(FAILED, 0), ([3, 5, 0, 0], vec![]));
    assert_eq!(resolve(0, 1), ([3, 5, 0, 0], vec![]));
    assert_eq!(resolve(BREAK_REFUSED, 0), ([3, 5, 1, 3], b"\x1b(B".to_vec()));
}

#[test]
fn confirmed_echo_tracks_whole_crlf_and_checks_the_encoded_suffix() {
    let input: Vec<_> = "é\r\nZ".encode_utf16().collect();
    let progress = |wire: &[u8], confirmed, echo| {
        let mut out = [0; 4];
        let status = unsafe {
            tc_input_progress(0, input.as_ptr(), 4, JOIN_CRLF_FLAG, wire.as_ptr(), wire.len() as u32,
                confirmed, 0, echo, out.as_mut_ptr(), [0; 16].as_mut_ptr())
        };
        (status, out)
    };
    let bytes = "é\r\nZ".as_bytes();
    assert_eq!(progress(bytes, 3, 5), (0, [2, 4, 0, 0]));
    assert_eq!(progress(bytes, 4, 5), (0, [4, 4, 1, 0]));
    assert_eq!(progress(bytes, 4, 0), (0, [0, 4, 1, 0]));
    assert_eq!(progress(bytes, 4, 3).0, 1);
    assert_eq!(progress("é\r\nX".as_bytes(), 3, 5).0, 3);
}

#[test]
fn interrupted_alt_text_excludes_unconfirmed_units_from_echo_and_recovery() {
    const ALT: u32 = 1;
    let source: Vec<_> = "A😀Z".encode_utf16().collect();
    let mut payload = [0; 7];
    let mut echo = [0; 6];
    assert_eq!(unsafe { crate::tc_input_text(source.as_ptr(), 4, "A😀Z".as_ptr(), 6, ALT,
        payload.as_mut_ptr(), echo.as_mut_ptr(), 6) }, 0);
    assert_eq!(payload, "\x1bA😀Z".as_bytes());
    assert_eq!(echo, "A😀Z".as_bytes());
    let progress = |confirmed, pending| {
        let mut out = [0u32; 4];
        let mut suffix = [0; 16];
        assert_eq!(unsafe { crate::tc_input_progress(0, source.as_ptr(), 4, ALT,
            payload.as_ptr(), 7, confirmed, pending, 6, out.as_mut_ptr(), suffix.as_mut_ptr()) }, 0);
        out
    };
    // Echo bytes, next safe stop, reusable stream, encoding reset length.
    assert_eq!(progress(1, 0), [0, 2, 0, 0]);
    assert_eq!(progress(2, 0), [1, 2, 1, 0]);
    assert_eq!(progress(2, 4), [1, 2, 0, 0]);
    assert_eq!(progress(4, 0), [1, 6, 0, 0]);
    assert_eq!(progress(6, 1), [5, 6, 1, 0]);
}

#[test]
fn paste_maps_complete_scalars_and_joined_crlf_before_any_write() {
    let wire = "A😀\r\nZ";
    let text: Vec<_> = wire.encode_utf16().collect();
    let mut bytes = [0; 6];
    let mut source = [0; 6];
    let mut count = 0;
    assert_eq!(unsafe {
        crate::tc_transmit_boundaries(0, text.as_ptr(), text.len() as u32, JOIN_CRLF_FLAG,
            wire.as_ptr(), wire.len() as u32, bytes.as_mut_ptr(), source.as_mut_ptr(),
            bytes.len() as u32, &mut count)
    }, 0);
    assert_eq!(&bytes[..count as usize], &[1, 5, 7, 8]);
    assert_eq!(&source[..count as usize], &[1, 3, 5, 6]);
}

// The two lengths describe a single indivisible key and its local rendering.
#[no_mangle]
pub unsafe extern "C" fn tc_input_key(
    kind: u32, code: u32, modifiers: u32, modes: u32, enter: u32, erase: u32,
    payload: *mut u8, echo: *mut u8, lengths: *mut u32,
) -> i32 {
    if payload.is_null() || echo.is_null() || !crate::valid(lengths)
        || enter > 2 || erase > 1 || modes > 3 || modifiers > 7 {
        return 1;
    }
    crate::run(|| {
        let mut special = [0; 32];
        let newline: (&[u8], &[u8]) = (
            match enter { 0 => b"\r", 1 => b"\n", _ => b"\r\n" }, b"\r\n",
        );
        let (wire, local): (&[u8], &[u8]) = match (kind, code) {
            (1, _) => newline,
            (2, _) => (if erase == 0 { b"\x08" } else { b"\x7f" }, b"\x08"),
            (3, _) => (b"\t", b"\t"),
            (4, 65..=90) => {
                special[0] = (code - 64) as u8;
                (&special[..1], &[])
            }
            (5, 0..=23) => {
                let n = escape_key(code, modifiers, modes & 1 != 0, &mut special)?;
                (&special[..n], &[])
            }
            // TerminalKey.Keypad0 through KeypadDivide, with KeypadEnter at 35.
            (5, 24..=39) => {
                let index = (code - 24) as usize;
                if modes & 2 != 0 {
                    special[..3].copy_from_slice(&[27, b'O', b"pqrstuvwxynMjkmo"[index]]);
                    (&special[..3], &[])
                } else if code == 35 {
                    newline
                } else {
                    special[0] = if code < 35 {
                        b"0123456789."[index]
                    } else {
                        b"*+-/"[(code - 36) as usize]
                    };
                    (&special[..1], &special[..1])
                }
            }
            _ => return Err(1),
        };
        payload.copy_from_nonoverlapping(wire.as_ptr(), wire.len());
        echo.copy_from_nonoverlapping(local.as_ptr(), local.len());
        lengths.write(wire.len() as u32);
        lengths.add(1).write(local.len() as u32);
        Ok(())
    })
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
struct KeyInput {
    kind: u32,
    code: u32,
    modifiers: u32,
    modes: u32,
    enter: u32,
    erase: u32,
}

#[cfg(test)]
impl KeyInput {
    fn special(code: u32) -> Self {
        Self { kind: 5, code, ..Self::default() }
    }

    fn max_settings(code: u32) -> Self {
        Self { modifiers: 7, modes: 3, enter: 2, erase: 1, ..Self::special(code) }
    }

    unsafe fn submit(self, payload: *mut u8, echo: *mut u8, lengths: *mut u32) -> i32 {
        tc_input_key(self.kind, self.code, self.modifiers, self.modes, self.enter, self.erase,
            payload, echo, lengths)
    }

    #[track_caller]
    fn resolve(self) -> (Vec<u8>, Vec<u8>) {
        let mut payload = [0; 32];
        let mut echo = [0; 32];
        let mut lengths = [0; 2];
        assert_eq!(unsafe {
            self.submit(payload.as_mut_ptr(), echo.as_mut_ptr(), lengths.as_mut_ptr())
        }, 0, "{self:?}");
        (payload[..lengths[0] as usize].to_vec(), echo[..lengths[1] as usize].to_vec())
    }
}

#[test]
fn invalid_physical_keys_leave_every_output_untouched() {
    use std::ptr::null_mut;

    let mut wire = [0xa5; 32];
    let mut echo = [0x5a; 32];
    let mut lengths = [999u32; 3];
    let payload = wire.as_mut_ptr();
    let local = echo.as_mut_ptr();
    let sizes = lengths.as_mut_ptr();
    let reject = |input: KeyInput, payload, local, sizes| {
        assert_eq!(unsafe { input.submit(payload, local, sizes) }, 1, "{input:?}");
    };
    let max = KeyInput::max_settings(39);
    let enter = KeyInput { kind: 1, ..Default::default() };
    for input in [
        KeyInput { kind: 0, ..Default::default() },
        KeyInput { kind: 6, ..Default::default() },
        KeyInput { kind: 4, code: 64, ..Default::default() },
        KeyInput { kind: 4, code: 91, ..Default::default() },
        KeyInput::special(40),
        KeyInput { modifiers: 8, ..max },
        KeyInput { modes: 4, ..max },
        KeyInput { enter: 3, ..enter },
        KeyInput { kind: 2, erase: 2, ..Default::default() },
    ] {
        reject(input, payload, local, sizes);
    }
    reject(enter, null_mut(), local, sizes);
    reject(enter, payload, null_mut(), sizes);
    reject(enter, payload, local, null_mut());
    reject(enter, payload, local, sizes.wrapping_byte_add(1));
    assert_eq!(wire, [0xa5; 32]);
    assert_eq!(echo, [0x5a; 32]);
    assert_eq!(lengths, [999; 3]);
}

#[test]
fn input_turn_resolves_physical_keys_and_their_echo_together() {
    for (enter, wire) in [(0, &b"\r"[..]), (1, b"\n"), (2, b"\r\n")] {
        let main = KeyInput { kind: 1, modes: 2, enter, ..Default::default() };
        let numeric = KeyInput { enter, ..KeyInput::special(35) };
        let application = KeyInput { modes: 2, ..numeric };
        for input in [main, numeric] {
            assert_eq!(input.resolve(), (wire.to_vec(), b"\r\n".to_vec()));
        }
        assert_eq!(application.resolve(), (b"\x1bOM".to_vec(), vec![]));
    }
    let backspace = KeyInput { kind: 2, ..Default::default() };
    let tab = KeyInput { kind: 3, ..Default::default() };
    assert_eq!(backspace.resolve(), (vec![8], vec![8]));
    assert_eq!(KeyInput { erase: 1, ..backspace }.resolve(), (vec![127], vec![8]));
    assert_eq!(tab.resolve(), (vec![9], vec![9]));
    for (code, control) in [(65, 1), (67, 3), (90, 26)] {
        let input = KeyInput { kind: 4, code, ..Default::default() };
        assert_eq!(input.resolve(), (vec![control], vec![]));
    }
}

#[test]
fn physical_key_ids_preserve_keypad_cursor_and_function_sequences() {
    // TerminalKey IDs and TerminalModifiers at the managed boundary.
    for (key, digit, application) in [
        (24, b'0', b"\x1bOp"), (25, b'1', b"\x1bOq"), (33, b'9', b"\x1bOy"),
        (34, b'.', b"\x1bOn"), (36, b'*', b"\x1bOj"), (37, b'+', b"\x1bOk"),
        (38, b'-', b"\x1bOm"), (39, b'/', b"\x1bOo"),
    ] {
        let numeric = KeyInput { modes: 1, ..KeyInput::special(key) };
        assert_eq!(numeric.resolve(), (vec![digit], vec![digit]));
        assert_eq!(KeyInput::max_settings(key).resolve(), (application.to_vec(), vec![]));
    }
    let key = KeyInput::special;
    for (input, wire) in [
        (key(0), &b"\x1b[A"[..]),
        (KeyInput { modes: 1, ..key(3) }, b"\x1bOD"),
        (KeyInput { modifiers: 7, modes: 3, ..key(2) }, b"\x1b[1;8C"),
        (key(4), b"\x1b[1~"),
        (KeyInput { modifiers: 2, modes: 1, ..key(9) }, b"\x1b[6;3~"),
        (KeyInput { modifiers: 1, ..key(10) }, b"\x1b[Z"),
        (key(11), b"\x1b"),
        (key(12), b"\x1bOP"),
        (KeyInput { modifiers: 4, ..key(15) }, b"\x1b[1;5S"),
        (KeyInput { modes: 1, ..key(16) }, b"\x1b[15~"),
        (KeyInput { modifiers: 5, ..key(23) }, b"\x1b[24;6~"),
    ] {
        assert_eq!(input.resolve(), (wire.to_vec(), vec![]));
    }
}

#[test]
fn keypad_enter_echo_waits_for_the_entire_confirmed_key() {
    const KEY: u32 = 2;
    let (wire, echo) = KeyInput { enter: 2, ..KeyInput::special(35) }.resolve();
    let progress = |confirmed, pending, echo_size| {
        let mut out = [0; 4];
        assert_eq!(unsafe {
            tc_input_progress(0, std::ptr::null(), 0, KEY, wire.as_ptr(), wire.len() as u32,
                confirmed, pending, echo_size, out.as_mut_ptr(), [0; 16].as_mut_ptr())
        }, 0);
        out
    };
    let size = echo.len() as u32;
    // Echo bytes, next safe stop, reusable stream, encoding reset length.
    assert_eq!(progress(1, 0, size), [0, 2, 0, 0]);
    assert_eq!(progress(1, 1, size), [0, 2, 0, 0]);
    assert_eq!(progress(2, 0, size), [2, 2, 1, 0]);
    assert_eq!(progress(2, 0, 0), [0, 2, 1, 0]);
}

fn escape_key(
    key: u32,
    modifiers: u32,
    application_cursor: bool,
    mut output: &mut [u8],
) -> Result<usize, i32> {
    let capacity = output.len();
    if key <= 3 || (12..=15).contains(&key) {
        let function = key >= 12;
        let code = if function {
            b'P' + (key - 12) as u8
        } else {
            b'A' + key as u8
        };
        if modifiers != 0 {
            output
                .write_all(&[27, b'[', b'1', b';', b'1' + modifiers as u8, code])
                .map_err(|_| 3)?;
        } else {
            let prefix = if application_cursor || function {
                b'O'
            } else {
                b'['
            };
            output.write_all(&[27, prefix, code]).map_err(|_| 3)?;
        }
    } else if key == 11 {
        output.write_all(b"\x1b").map_err(|_| 3)?;
    } else if key == 10 {
        output.write_all(b"\x1b[Z").map_err(|_| 3)?;
    } else {
        let parameter = if key < 10 {
            [1, 4, 2, 3, 5, 6][(key - 4) as usize]
        } else {
            [15, 17, 18, 19, 20, 21, 23, 24][(key - 16) as usize]
        };
        if modifiers == 0 {
            write!(output, "\x1b[{}~", parameter).map_err(|_| 3)?;
        } else {
            write!(output, "\x1b[{};{}~", parameter, modifiers + 1).map_err(|_| 3)?;
        }
    }
    Ok(capacity - output.len())
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Press {
    button: i32,
    column: i32,
    row: i32,
    generation: i32,
    modifiers: u32,
}

// Owned by one target and one input owner. Keep presses in reporting order.
#[repr(C)]
#[derive(Default)]
pub struct MouseState {
    count: u32,
    buttons: [Press; 3],
}

impl MouseState {
    fn presses(&self) -> &[Press] {
        &self.buttons[..self.count as usize]
    }

    fn current(&self, generation: i32) -> impl DoubleEndedIterator<Item = (usize, &Press)> {
        self.presses().iter().enumerate().filter(move |(_, p)| p.generation == generation)
    }

    fn held(&self, generation: i32, button: i32) -> Option<usize> {
        self.current(generation).find(|(_, p)| p.button == button).map(|(i, _)| i)
    }
}

// ABI values shared with ReportedMouse and TransportSubmission.
const FIND_PRESS: u32 = 0;
const ALLOW_REPORT: u32 = 1;
const COMPLETE_REPORT: u32 = 2;
const SELECT_AI_BUTTON: u32 = 3;
const COMPLETE_BROADCAST: u32 = 4;

const PRESS: u32 = 0;
const RELEASE: u32 = 1;
const MOTION: u32 = 2;

const NOT_ISSUED: i32 = 0;
const SUBMITTED: i32 = 1;
const PARTIAL: i32 = 2;
const UNCERTAIN: i32 = 3;
const ZERO_BYTE_COMPLETION: i32 = 4;

#[test]
fn broadcast_drag_moves_all_held_buttons_only_on_confirmed_motion() {
    for (first, last) in [(0, 2), (2, 0)] {
        let mut target = MouseState::default();
        let mut other = MouseState::default();
        for state in [&mut target, &mut other] {
            for button in [first, last] {
                let mut press = Press { button, column: 2, row: 2, generation: 7, modifiers: 0 };
                tc_mouse_event(state, COMPLETE_BROADCAST, 1002, 7, &mut press, PRESS, SUBMITTED);
            }
        }
        let mut drag = Press { button: last, column: 7, row: 5, generation: 7, modifiers: 0 };
        tc_mouse_event(&mut target, COMPLETE_BROADCAST, 1002, 7, &mut drag, MOTION, SUBMITTED);
        drag.column = 12;
        for status in [NOT_ISSUED, PARTIAL, UNCERTAIN, ZERO_BYTE_COMPLETION] {
            tc_mouse_event(&mut target, COMPLETE_BROADCAST, 1002, 7, &mut drag, MOTION, status);
        }
        tc_mouse_event(&mut target, COMPLETE_BROADCAST, 1002, 8, &mut drag, MOTION, SUBMITTED);
        for (state, position) in [(&mut target, (7, 5)), (&mut other, (2, 2))] {
            for button in [first, last] {
                let mut release = Press { button, ..Press::default() };
                assert_eq!(tc_mouse_event(state, FIND_PRESS, 0, 0, &mut release, 0, NOT_ISSUED), 1);
                assert_eq!((release.column, release.row), position);
                tc_mouse_event(state, COMPLETE_BROADCAST, 1002, 7, &mut release, RELEASE, SUBMITTED);
                assert_eq!(tc_mouse_event(state, FIND_PRESS, 0, 0, &mut release, 0, NOT_ISSUED), 0);
            }
        }
    }
}

#[test]
fn button_reports_move_other_held_buttons_only_after_confirmation() {
    for event in [COMPLETE_BROADCAST, COMPLETE_REPORT] {
        for flags in [PRESS, RELEASE] {
            for status in NOT_ISSUED..=ZERO_BYTE_COMPLETION {
                let mut state = MouseState::default();
                let mut left = Press { button: 0, column: 2, row: 2, generation: 7, modifiers: 1 };
                let mut right = Press { button: 2, modifiers: 0, ..left };
                tc_mouse_event(&mut state, event, 1000, 7, &mut left, PRESS, SUBMITTED);
                if flags == RELEASE {
                    tc_mouse_event(&mut state, event, 1000, 7, &mut right, PRESS, SUBMITTED);
                }
                right.column = 7;
                right.row = 5;
                tc_mouse_event(&mut state, event, 1000, 7, &mut right, flags, status);
                let mut held = Press::default();
                assert_eq!(tc_mouse_event(&mut state, FIND_PRESS, 0, 0, &mut held, 0, NOT_ISSUED), 1);
                let position = if status == SUBMITTED { (7, 5) } else { (2, 2) };
                assert_eq!((held.column, held.row), position, "event={event} flags={flags} status={status}");
                assert_eq!((held.button, held.generation, held.modifiers), (0, 7, 1));
            }
        }
    }
}

#[test]
fn broadcast_release_retries_only_a_refusal_before_issue() {
    for status in NOT_ISSUED..=ZERO_BYTE_COMPLETION {
        let mut state = MouseState::default();
        let mut p = Press { button: 0, generation: 7, ..Press::default() };
        tc_mouse_event(&mut state, COMPLETE_BROADCAST, 1002, 7, &mut p, PRESS, SUBMITTED);
        tc_mouse_event(&mut state, COMPLETE_BROADCAST, 1002, 7, &mut p, RELEASE, status);
        assert_eq!(tc_mouse_event(&mut state, FIND_PRESS, 0, 0, &mut p, 0, NOT_ISSUED), (status == NOT_ISSUED) as i32);
    }
}

#[test]
fn obsolete_presses_remain_queryable_but_cannot_drive_current_reports() {
    for complete in [COMPLETE_REPORT, COMPLETE_BROADCAST] {
        let mut state = MouseState::default();
        let mut p = Press { column: 4, row: 2, generation: 7, ..Press::default() };
        for button in [0, 2] {
            p.button = button;
            p.modifiers = button as u32 + 1;
            assert_eq!(tc_mouse_event(&mut state, complete, 1002, 7, &mut p, PRESS, SUBMITTED), 1);
        }
        let mut event = |op, mode, flags, status, button| {
            let mut input = Press { button, generation: 8, ..Press::default() };
            let result = tc_mouse_event(&mut state, op, mode, 8, &mut input, flags, status);
            (result, input.button, input.generation, input.modifiers)
        };
        assert_eq!(event(ALLOW_REPORT, 1002, MOTION, NOT_ISSUED, 2).0, 0);
        assert_eq!(event(SELECT_AI_BUTTON, 1002, MOTION, NOT_ISSUED, 3).1, 3);
        assert_eq!(event(SELECT_AI_BUTTON, 1002, RELEASE, NOT_ISSUED, 0).0, 0);
        assert_eq!(event(FIND_PRESS, 0, 0, NOT_ISSUED, 2), (1, 2, 7, 3));
        assert_eq!(event(complete, 1002, PRESS, SUBMITTED, 2).0, 1);
        assert_eq!(event(FIND_PRESS, 0, 0, NOT_ISSUED, 0).0, 0);
        assert_eq!(event(SELECT_AI_BUTTON, 1002, MOTION, NOT_ISSUED, 3).1, 2);
        assert_eq!(event(ALLOW_REPORT, 0, RELEASE, NOT_ISSUED, 2).0, 0);
        assert_eq!(event(complete, 9, RELEASE, SUBMITTED, 2).0, 0);
        assert_eq!(event(FIND_PRESS, 0, 0, NOT_ISSUED, 2).0, 0);
    }
}

#[test]
fn handoff_releases_only_confirmed_presses_in_the_current_tracking_mode() {
    let mut state = MouseState::default();
    let mut event = |op, mode, generation, button, flags, status| {
        let mut p = Press { button, column: 4, row: 2, generation, modifiers: 0 };
        let accepted = tc_mouse_event(&mut state, op, mode, generation, &mut p, flags, status);
        (accepted, p.button)
    };
    event(COMPLETE_REPORT, 9, 1, 0, PRESS, SUBMITTED);
    assert_eq!(event(SELECT_AI_BUTTON, 9, 1, 0, RELEASE, NOT_ISSUED).0, 0);
    event(COMPLETE_REPORT, 1003, 2, 0, PRESS, SUBMITTED);
    event(COMPLETE_REPORT, 1003, 2, 2, PRESS, SUBMITTED);
    assert_eq!(event(SELECT_AI_BUTTON, 1003, 2, 2, PRESS, NOT_ISSUED).0, 0);
    assert_eq!(event(SELECT_AI_BUTTON, 1003, 2, 3, MOTION, NOT_ISSUED), (1, 2));
    event(COMPLETE_REPORT, 1003, 2, 2, RELEASE, NOT_ISSUED);
    assert_eq!(event(SELECT_AI_BUTTON, 1003, 2, 2, RELEASE, NOT_ISSUED).0, 1);
    event(COMPLETE_REPORT, 1003, 2, 2, RELEASE, PARTIAL);
    assert_eq!(event(SELECT_AI_BUTTON, 1003, 2, 3, MOTION, NOT_ISSUED), (1, 0));
    assert_eq!(event(SELECT_AI_BUTTON, 1003, 3, 3, MOTION, NOT_ISSUED), (1, 3));
}

#[no_mangle]
pub extern "C" fn tc_mouse_event(
    state: &mut MouseState, event: u32, tracking: i32, generation: i32,
    input: &mut Press, flags: u32, submission: i32,
) -> i32 {
    if state.count > 3 { return -1; }
    if event == FIND_PRESS {
        if let Some(press) = state.presses().iter().find(|p| p.button == input.button) {
            *input = *press;
            return 1;
        }
        return 0;
    }
    if event == ALLOW_REPORT {
        if input.generation != generation || tracking == 0 { return 0; }
        return (flags == PRESS || input.button >= 3 || state.held(generation, input.button).is_some()) as i32;
    }
    if event == SELECT_AI_BUTTON {
        if tracking == 0 { return 0; }
        if flags == MOTION {
            input.button = state.current(generation).next_back().map_or(3, |(_, p)| p.button);
            return 1;
        }
        let held = state.held(generation, input.button).is_some();
        return (held == (flags == RELEASE)) as i32;
    }
    let broadcast = event == COMPLETE_BROADCAST;
    if (!broadcast && event != COMPLETE_REPORT) || !(NOT_ISSUED..=ZERO_BYTE_COMPLETION).contains(&submission) { return -1; }
    if input.generation != generation || !(0..3).contains(&input.button) { return 0; }
    if state.count != 0 && state.buttons[0].generation != generation {
        state.count = 0;
    }
    if tracking == 0 || tracking == 9 {
        state.count = 0;
        return 0;
    }
    let held = state.held(generation, input.button);
    if flags & RELEASE != 0 {
        let i = match held { Some(i) => i, None => return 0 };
        // Retiring a release to prevent a replay does not confirm its position.
        if matches!(submission, SUBMITTED | PARTIAL | UNCERTAIN) || (broadcast && submission == ZERO_BYTE_COMPLETION) {
            state.buttons.copy_within(i + 1..state.count as usize, i);
            state.count -= 1;
        }
    } else if flags == MOTION {
        if broadcast && held.is_none() { return 0; }
    } else if submission == SUBMITTED {
        if let Some(i) = held {
            state.buttons[i] = *input;
        } else if flags == PRESS && state.count < 3 {
            state.buttons[state.count as usize] = *input;
            state.count += 1;
        }
    }
    // Press, motion and release all report the shared pointer position on
    // this target. Keep each remaining button's identity and modifiers.
    if submission == SUBMITTED {
        for pressed in &mut state.buttons[..state.count as usize] {
            pressed.column = input.column;
            pressed.row = input.row;
        }
    }
    1
}

#[repr(C)]
pub struct MouseInput {
    pub button: i32,
    pub column: i32,
    pub row: i32,
    pub generation: i32,
    pub flags: u32,
    pub fallback_column: i32,
    pub fallback_row: i32,
}

pub(crate) fn mouse(
    input: &MouseInput,
    tracking: u32,
    generation: i32,
    columns: i32,
    rows: i32,
    mut output: &mut [u8],
) -> Result<(usize, i32, i32), i32> {
    if input.flags > 31 || columns < 1 || rows < 1 {
        return Err(1);
    }
    let capacity = output.len();
    let sgr = tracking & 0x80000000 != 0;
    let tracking = tracking & 0x7fff_ffff;
    let release = input.flags & 8 != 0;
    let motion = input.flags & 16 != 0;
    if tracking == 0
        || generation != input.generation
        || !(0..=5).contains(&input.button)
        || (tracking == 9 && (release || motion || input.button >= 4))
        || (motion && !matches!(tracking, 1002 | 1003))
        || (motion && tracking == 1002 && input.button == 3)
    {
        return Ok((0, 0, 0));
    }
    let modifiers = (input.flags & 7) * 4;
    let mut button = if input.button >= 4 {
        64 + input.button as u32 - 4
    } else {
        input.button as u32
    };
    button |= modifiers;
    if motion {
        button |= 32;
    }
    if !release && (!(0..columns).contains(&input.column) || !(0..rows).contains(&input.row)) {
        return Ok((0, 0, 0));
    }
    let mut x = input.column.saturating_add(1).clamp(1, columns);
    let mut y = input.row.saturating_add(1).clamp(1, rows);
    if !sgr && (x > 223 || y > 223) {
        if !release || !(0..223).contains(&input.fallback_column) || !(0..223).contains(&input.fallback_row) {
            return Ok((0, 0, 0));
        }
        x = x.min(223);
        y = y.min(223);
    }
    if sgr {
        write!(
            output,
            "\x1b[<{};{};{}{}",
            button,
            x,
            y,
            if release { 'm' } else { 'M' }
        )
        .map_err(|_| 3)?;
    } else {
        if release {
            button = 3 | modifiers;
        }
        output
            .write_all(&[
                27,
                b'[',
                b'M',
                (32 + button) as u8,
                (32 + x) as u8,
                (32 + y) as u8,
            ])
            .map_err(|_| 3)?;
    }
    Ok((capacity - output.len(), x - 1, y - 1))
}
