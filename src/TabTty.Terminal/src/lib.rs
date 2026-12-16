//! Native terminal engine and its Windows ABI.
mod input;
pub use input::{tc_input_key, tc_input_progress, tc_input_text};
mod legacy_encode;
#[cfg(windows)]
mod legacy_receive;
mod model;
#[cfg(windows)]
mod serial_session;
mod session_order;
mod sftp;
mod sftp_outcome;
mod sftp_reply;
mod sftp_request;
mod ssh_auth;
mod ssh_channel;
mod ssh_control;
mod ssh_key;
mod ssh_mux;
mod ssh_negotiation;
mod ssh_packet;
mod ssh_transport;
mod ssh_trust;
mod telnet;
#[cfg(windows)]
mod tcp_session;
mod unicode;
#[cfg(windows)]
mod windows_icu;
use model::{HistoryFragmentView, HistoryMatchView, HistoryPageView, HistoryPoint, HistoryRange,
    HistorySearchCheckpoint, HistorySearchPageView, HistorySearchWindow, Model, OrdinalEquals};
use std::ffi::c_void;
use std::mem::align_of;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU64, Ordering};
static LIVE_BYTES: AtomicU64 = AtomicU64::new(0);
static PEAK_BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE_MODELS: AtomicU64 = AtomicU64::new(0);
fn account(before: u64, after: u64) {
    let live = if after >= before {
        LIVE_BYTES.fetch_add(after - before, Ordering::Relaxed) + after - before
    } else {
        LIVE_BYTES.fetch_sub(before - after, Ordering::Relaxed) - (before - after)
    };
    let mut peak = PEAK_BYTES.load(Ordering::Relaxed);
    while live > peak {
        match PEAK_BYTES.compare_exchange_weak(peak, live, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => break,
            Err(current) => peak = current,
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CellView {
    pub revision: i64,
    pub offset: u32,
    pub length: u16,
    pub width: i16,
    pub foreground: u32,
    pub background: u32,
    pub flags: u32,
    // Recording provenance in the x64 cell's trailing alignment space.
    covered_input_space: bool,
    // Recording provenance for live glyphs, separate from erased blanks.
    glyph_flags: u8,
    anchors_wrap_padding: bool,
    // An unprinted blank retained solely to address the following display cells.
    blank: BlankProvenance,
}

#[repr(transparent)]
#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct BlankProvenance(u8);

impl BlankProvenance {
    const DISPLAY_ONLY: u8 = 1;
    const ERASED: u8 = 2;
    const TAB_BEFORE_MARK: u8 = 4;
    const BEYOND_WRAP: u8 = 8;
    const AFTER_TAB: u8 = 16;
    const REPLACED_TAB_SLOT: u8 = 32;
    const WIDE_TAB_TAIL: u8 = 64;
    const ERASED_TAB_FOLLOWER: u8 = 128;
    fn erased_tab_follower(self) -> bool { self.0 & Self::ERASED_TAB_FOLLOWER != 0 }
    fn remember_erased_tab_follower(&mut self, separated: bool) {
        self.0 |= Self::ERASED_TAB_FOLLOWER;
        if separated { self.0 |= Self::WIDE_TAB_TAIL; }
    }
    // On the live wide glyph, the pair records a follower beyond a gap.
    fn separated_tab_follower_erased(self) -> bool { self.erased_tab_follower() && self.wide_tab_tail() }
    fn wide_tab_tail(self) -> bool { self.0 & Self::WIDE_TAB_TAIL != 0 }
    fn remember_wide_tab_tail(&mut self) { self.0 |= Self::WIDE_TAB_TAIL; }
    fn replaced_tab_slot(self) -> bool { self.0 & Self::REPLACED_TAB_SLOT != 0 }
    fn remember_replaced_tab_slot(&mut self) { self.0 |= Self::REPLACED_TAB_SLOT; }
    fn after_tab(self) -> bool { self.0 & Self::AFTER_TAB != 0 }
    fn remember_tab_tail(&mut self) { self.0 |= Self::AFTER_TAB; }
    fn beyond_wrap(self) -> bool { self.0 & Self::BEYOND_WRAP != 0 }
    fn remember_wrap(&mut self) { self.0 |= Self::BEYOND_WRAP; }
    fn before_mark(self) -> bool { self.0 & Self::TAB_BEFORE_MARK != 0 }
    fn remember_mark(&mut self) { self.0 |= Self::TAB_BEFORE_MARK; }
    fn display_only(self) -> bool { self.0 & Self::DISPLAY_ONLY != 0 }
    fn erased(self) -> bool { self.0 & Self::ERASED != 0 }
    fn set_display_only(&mut self, value: bool) {
        self.0 = (self.0 & !Self::DISPLAY_ONLY) | u8::from(value);
    }
    fn mark_erased(&mut self) { self.0 |= Self::ERASED; }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TextPosition {
    pub start: u32,
    pub end: u32,
    pub column: u16,
    pub width: u16,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RowView {
    pub id: i64,
    pub logical_id: i64,
    pub logical_offset: i64,
    pub display_revision: i64,
    pub cells: *const CellView,
    pub text: *const u16,
    pub cell_text: *const u16,
    pub positions: *const TextPosition,
    pub position_count: u32,
    pub cell_count: u32,
    pub text_length: u32,
    pub cell_text_length: u32,
    pub soft_wrap: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SnapshotView {
    pub rows: *const RowView,
    pub row_count: u32,
    pub cursor_row: i32,
    pub cursor_column: i32,
    pub columns: i32,
    pub screen_rows: i32,
    pub screen_start: i32,
    pub flags: u32,
    pub cursor_shape: u32,
    pub mouse_tracking: u32,
    pub mouse_generation: i32,
}
#[repr(C)]
pub struct ScreenState {
    pub layout_epoch: i64,
    pub revision: i32,
    pub columns: i32,
    pub rows: i32,
    pub cursor_row: i32,
    pub cursor_column: i32,
    pub flags: u32,
    pub cursor_shape: u32,
    pub mouse_tracking: u32,
    pub mouse_generation: i32,
}
#[repr(C)]
pub struct ScreenRowView {
    pub id: i64,
    pub revision: i64,
    pub cells: *const CellView,
    pub arena: *const u16,
    pub formats: *const FormatView,
    pub cell_count: u32,
    pub format_count: u32,
    pub first: u32,
    pub end: u32,
}
#[repr(C)]
pub struct Effects {
    pub text: *const u8,
    pub text_length: u32,
    pub reserved0: u32,
    pub terminal: *const u8,
    pub terminal_length: u32,
    pub reply_length: u32,
    pub replies: *const u8,
    pub mouse_tracking: u32,
    pub mouse_generation: i32,
    pub layout_epoch: i64,
    pub observations: *const ReceiveObservation,
    pub observation_count: u32,
    pub recording_refused: u32,
}
#[repr(C)]
pub struct ReceiveObservation {
    pub scalar: u32,
    pub flags: u32,
}
#[repr(C)]
pub struct Stats {
    pub feed_bytes: u64,
    pub feed_batches: u64,
    pub snapshot_exports: u64,
    pub unsupported: u64,
    pub owned_bytes: u64,
    pub peak_owned_bytes: u64,
    pub rows: u64,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TabView {
    pub start: u32,
    pub end: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FormatView {
    pub revision: i64,
    pub column: u32,
    pub scalar: u32,
}
fn valid<T>(p: *const T) -> bool {
    !p.is_null() && (p as usize) % align_of::<T>() == 0
}
unsafe fn model<'a>(handle: *mut c_void) -> Result<&'a mut Model, i32> {
    if !valid(handle as *const Model) {
        Err(1)
    } else {
        Ok(&mut *(handle as *mut Model))
    }
}
fn run<F: FnOnce() -> Result<(), i32>>(f: F) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => 0,
        Ok(Err(e)) => e,
        Err(_) => 3,
    }
}
#[no_mangle]
pub extern "C" fn tc_abi_version() -> u32 {
    49
}

#[no_mangle]
pub unsafe extern "C" fn tc_analyze_paste_page(
    text: *const u16,
    length: u32,
    context: u32,
    output: *mut [u32; 4],
) -> i32 {
    if !valid(output) || !valid(text) || length == 0 {
        return 1;
    }
    run(|| {
        output.write(unicode::Unicode::new().analyze_paste_page(slice::from_raw_parts(text, length as usize), context)?);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_paste_chunk(
    text: *const u16,
    length: u32,
    context: u32,
    character_delay: u32,
    line_delay: u32,
    output: *mut [u32; 4],
) -> i32 {
    if length == 0
        || !valid(text)
        || !valid(output)
        || character_delay > 10_000
        || line_delay > 10_000
    {
        return 1;
    }
    run(|| {
        output.write(unicode::Unicode::new().paste_chunk(
            slice::from_raw_parts(text, length as usize),
            context,
            character_delay,
            line_delay,
        )?);
        Ok(())
    })
}

#[no_mangle]
pub extern "C" fn tc_drawing_mark(scalar: u32) -> u32 {
    unicode::Unicode::new().is_mark(scalar) as u32
}

#[no_mangle]
pub unsafe extern "C" fn tc_next_grapheme(
    text: *const u16,
    length: u32,
    consumed: *mut u32,
) -> i32 {
    if !valid(consumed) || (length != 0 && !valid(text)) {
        return 1;
    }
    run(|| {
        let text = if length == 0 {
            &[]
        } else {
            slice::from_raw_parts(text, length as usize)
        };
        consumed.write(unicode::Unicode::new().next_grapheme(text)? as u32);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_encode_key(
    key: u32,
    modifiers: u32,
    modes: u32,
    output: *mut u8,
    written: *mut u32,
) -> i32 {
    if output.is_null() || !valid(written) {
        return 1;
    }
    run(|| {
        written.write(
            input::key(key, modifiers, modes, slice::from_raw_parts_mut(output, 32))? as u32,
        );
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_encode_mouse(
    input: *const input::MouseInput,
    tracking: u32,
    generation: i32,
    columns: i32,
    rows: i32,
    output: *mut u8,
    result: *mut [i32; 3],
) -> i32 {
    if !valid(input) || output.is_null() || !valid(result) {
        return 1;
    }
    run(|| {
        let (written, column, row) = input::mouse(
            &*input,
            tracking,
            generation,
            columns,
            rows,
            slice::from_raw_parts_mut(output, 32),
        )?;
        result.write([written as i32, column, row]);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_encode_utf8(
    input: *const u16,
    length: u32,
    output: *mut u8,
    capacity: u32,
    required: *mut u32,
) -> i32 {
    const MAX_BYTES: usize = 1024 * 1024;
    if !valid(required) || (length != 0 && !valid(input)) {
        return 1;
    }
    run(|| {
        if length as usize > MAX_BYTES {
            return Err(2);
        }
        let input = if length == 0 {
            &[]
        } else {
            slice::from_raw_parts(input, length as usize)
        };
        let mut total = 0usize;
        for scalar in char::decode_utf16(input.iter().copied()) {
            let scalar = scalar.map_err(|_| 1)?;
            total += scalar.len_utf8();
            if total > MAX_BYTES {
                return Err(2);
            }
        }
        required.write(total as u32);
        if output.is_null() {
            return Ok(());
        }
        if (capacity as usize) < total {
            return Err(2);
        }
        let destination = slice::from_raw_parts_mut(output, total);
        let mut offset = 0;
        for scalar in char::decode_utf16(input.iter().copied()) {
            let scalar = scalar.map_err(|_| 1)?;
            let end = offset + scalar.len_utf8();
            scalar.encode_utf8(&mut destination[offset..end]);
            offset = end;
        }
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_encode_legacy(
    page: u32,
    input: *const u16,
    length: u32,
    flags: u32,
    output: *mut u8,
    capacity: u32,
    required: *mut u32,
) -> i32 {
    if !valid(required) || (length != 0 && !valid(input)) {
        return 1;
    }
    run(|| {
        if length > 1024 * 1024 {
            return Err(2);
        }
        let input = if length == 0 {
            &[]
        } else {
            slice::from_raw_parts(input, length as usize)
        };
        let plan = legacy_encode::encode(page, input, flags, None)?;
        if !output.is_null() {
            if (capacity as usize) < plan {
                return Err(2);
            }
            let destination = slice::from_raw_parts_mut(output, plan);
            let applied = legacy_encode::encode(page, input, flags, Some(destination))?;
            if applied != plan {
                return Err(1);
            }
        }
        required.write(plan as u32);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_transmit_boundaries(
    page: u32,
    input: *const u16,
    length: u32,
    flags: u32,
    encoded: *const u8,
    encoded_length: u32,
    confirmed: u32,
    byte_ends: *mut u32,
    source_ends: *mut u32,
    capacity: u32,
    written: *mut u32,
    source_prefix: *mut u32,
) -> i32 {
    if !valid(input)
        || !valid(encoded)
        || !valid(written)
        || !valid(source_prefix)
        || (capacity != 0 && (capacity < length || !valid(byte_ends) || !valid(source_ends)))
        || confirmed > encoded_length
        || encoded_length > 1024 * 1024
        || length > 1024 * 1024
    {
        return 1;
    }
    run(|| {
        let mut count = 0;
        let mut prefix = 0;
        legacy_encode::visit_transmit_units(
            page,
            slice::from_raw_parts(input, length as usize),
            flags,
            slice::from_raw_parts(encoded, encoded_length as usize),
            |source, bytes| {
                if capacity != 0 {
                    byte_ends.add(count).write(bytes as u32);
                    source_ends.add(count).write(source as u32);
                }
                count += 1;
                if bytes <= confirmed as usize {
                    prefix = source as u32;
                }
            },
        )?;
        written.write(count as u32);
        source_prefix.write(prefix);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_transmit_cutoff(
    page: u32,
    input: *const u16,
    length: u32,
    flags: u32,
    encoded: *const u8,
    encoded_length: u32,
    confirmed: u32,
    cutoff: *mut u32,
) -> i32 {
    if !valid(input) || !valid(encoded) || !valid(cutoff) || confirmed > encoded_length
        || encoded_length > 1024 * 1024 || length > 1024 * 1024
    {
        return 1;
    }
    run(|| {
        let mut next = encoded_length;
        legacy_encode::visit_transmit_units(
            page,
            slice::from_raw_parts(input, length as usize),
            flags,
            slice::from_raw_parts(encoded, encoded_length as usize),
            |_, bytes| {
                let end = bytes as u32;
                if end >= confirmed { next = next.min(end); }
            },
        )?;
        cutoff.write(next);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_transmit_closure(
    page: u32,
    input: *const u16,
    length: u32,
    flags: u32,
    prefix: *const u8,
    prefix_length: u32,
    output: *mut u8,
    capacity: u32,
    written: *mut u32,
) -> i32 {
    if !valid(input)
        || !valid(prefix)
        || !valid(output)
        || !valid(written)
        || length > 1024 * 1024
        || prefix_length > 1024 * 1024
    {
        return 1;
    }
    run(|| {
        let size = legacy_encode::closure(
            page,
            slice::from_raw_parts(input, length as usize),
            flags,
            slice::from_raw_parts(prefix, prefix_length as usize),
            slice::from_raw_parts_mut(output, capacity as usize),
        )?;
        written.write(size as u32);
        Ok(())
    })
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "C" fn tc_legacy_open(page: u32, shift_kana: u32, out: *mut *mut c_void) -> i32 {
    if shift_kana > 1 || !valid(out) {
        return 1;
    }
    out.write(ptr::null_mut());
    run(|| {
        let receiver = legacy_receive::Receiver::new(page, shift_kana != 0)?;
        out.write(Box::into_raw(Box::new(receiver)) as *mut c_void);
        Ok(())
    })
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "C" fn tc_legacy_step(
    handle: *mut c_void,
    byte: i32,
    in_vt: u32,
    interval: u32,
    out: *mut legacy_receive::Decoded,
) -> i32 {
    let receiver = handle as *mut legacy_receive::Receiver;
    if !valid(receiver) || !(-1..=255).contains(&byte) || in_vt > 1 || !valid(out) {
        return 1;
    }
    run(|| {
        out.write((*receiver).step(u8::try_from(byte).ok(), in_vt != 0, interval)?);
        Ok(())
    })
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "C" fn tc_legacy_destroy(handle: *mut c_void) {
    if valid(handle as *const legacy_receive::Receiver) {
        drop(Box::from_raw(handle as *mut legacy_receive::Receiver));
    }
}
#[no_mangle]
pub extern "C" fn tc_live_bytes() -> u64 {
    LIVE_BYTES.load(Ordering::Relaxed)
}
#[no_mangle]
pub extern "C" fn tc_peak_bytes() -> u64 {
    PEAK_BYTES.load(Ordering::Relaxed)
}
#[no_mangle]
pub extern "C" fn tc_live_models() -> u64 {
    LIVE_MODELS.load(Ordering::Relaxed)
}
#[no_mangle]
pub unsafe extern "C" fn tc_create_required(
    columns: i32,
    rows: i32,
    retained: i32,
    ambiguous: i32,
    page: u32,
    out: *mut u64,
) -> i32 {
    if !valid(out) {
        return 1;
    }
    out.write(0);
    run(|| {
        if !(2..=1024).contains(&columns)
            || !(100..=100000).contains(&retained)
            || !(1..=512.min(retained)).contains(&rows)
            || !(1..=2).contains(&ambiguous)
        {
            return Err(1);
        }
        let workspace = decoder_workspace(page)?;
        out.write(
            Model::creation_required(columns as usize, rows as usize, retained as usize)
                + workspace,
        );
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_create(
    columns: i32,
    rows: i32,
    retained: i32,
    ambiguous: i32,
    page: u32,
    shift_kana: u32,
    allowance: u64,
    out: *mut *mut c_void,
) -> i32 {
    if !valid(out) {
        return 1;
    }
    out.write(ptr::null_mut());
    run(|| {
        if !(2..=1024).contains(&columns)
            || !(100..=100000).contains(&retained)
            || !(1..=512.min(retained)).contains(&rows)
            || !(1..=2).contains(&ambiguous)
            || shift_kana > 1
        {
            return Err(1);
        }
        let workspace = decoder_workspace(page)?;
        if Model::creation_required(columns as usize, rows as usize, retained as usize) + workspace
            > allowance
        {
            return Err(2);
        }
        let mut terminal = Box::new(Model::new(
            columns as usize,
            rows as usize,
            retained as usize,
            ambiguous as usize,
        ));
        #[cfg(windows)]
        if page != 0 {
            terminal.use_legacy_decoder(page, shift_kana != 0)?;
        }
        terminal.set_limit(allowance)?;
        out.write(Box::into_raw(terminal) as *mut c_void);
        Ok(())
    })
}

fn decoder_workspace(page: u32) -> Result<u64, i32> {
    if page == 0 {
        return Ok(0);
    }
    #[cfg(windows)]
    if legacy_encode::supports(page) {
        return Ok(legacy_receive::workspace_bytes(page));
    }
    Err(1)
}
#[no_mangle]
pub unsafe extern "C" fn tc_destroy(handle: *mut c_void) {
    if !handle.is_null() {
        drop(Box::from_raw(handle as *mut Model));
    }
}
#[no_mangle]
pub unsafe extern "C" fn tc_set_limit(handle: *mut c_void, allowance: u64) -> i32 {
    run(|| model(handle)?.set_limit(allowance))
}
#[no_mangle]
pub unsafe extern "C" fn tc_preflight(
    handle: *mut c_void,
    operation: u32,
    source: u32,
    data: *const u8,
    length: u32,
    flags: u32,
    out: *mut u64,
) -> i32 {
    if !valid(out) {
        return 1;
    }
    out.write(0);
    run(|| {
        if length != 0 && data.is_null() {
            return Err(1);
        }
        if length > 1024 * 1024 {
            return Err(2);
        }
        let payload = if length == 0 {
            &[]
        } else {
            slice::from_raw_parts(data, length as usize)
        };
        out.write(model(handle)?.preflight(operation, source as usize, payload, flags)?);
        Ok(())
    })
}
#[repr(C)]
#[derive(Default)]
pub struct ReceivePlan {
    pub display_bytes: u64,
    pub text_bytes: u64,
    pub raw_interval: u32,
}

// Raw is an output of accepting the payload, even if decoding, reply
// capacity or model admission subsequently prevents display.
#[no_mangle]
pub unsafe extern "C" fn tc_receive_plan(
    handle: *mut c_void, receive_only: *mut c_void, receive_flags: u32,
    source: u32, data: *const u8, length: u32, flags: u32,
    raw: *mut u8, workspace: u32, plan: &mut ReceivePlan,
) -> i32 {
    *plan = ReceivePlan::default();
    if source > 1 || handle == receive_only || length > 1024 * 1024 || length == 0 || !valid(data) {
        return 1;
    }
    run(|| {
        let display = model(handle)?;
        if display.raw_interval != 0 {
            if !valid(raw) { return Err(1); }
            ptr::copy(data, raw, length as usize);
            plan.raw_interval = display.raw_interval;
        }
        if workspace == 0 { return Err(2); }
        let bytes = slice::from_raw_parts(data, length as usize);
        plan.display_bytes = display.preflight(0, source as usize, bytes, flags)?;
        if !receive_only.is_null() {
            plan.text_bytes = model(receive_only)?.preflight(0, source as usize, bytes, receive_flags)?;
        }
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_feed(
    handle: *mut c_void,
    receive_only: *mut c_void,
    receive_flags: u32,
    source: u32,
    data: *const u8,
    length: u32,
    flags: u32,
    out: *mut Effects,
    text_out: *mut Effects,
) -> i32 {
    if !valid(out) || !valid(text_out) || handle == receive_only || source == 2 && !receive_only.is_null() {
        return 1;
    }
    ptr::write_bytes(out, 0, 1);
    ptr::write_bytes(text_out, 0, 1);
    run(|| {
        if source > 2 || (length != 0 && data.is_null()) {
            return Err(1);
        }
        if length > 1024 * 1024 {
            return Err(2);
        }
        let bytes = if length == 0 {
            &[]
        } else {
            slice::from_raw_parts(data, length as usize)
        };
        let terminal = model(handle)?;
        let mut text = if receive_only.is_null() { None } else { Some(model(receive_only)?) };
        terminal.admit(0, source as usize, bytes, flags)?;
        if let Some(projection) = text.as_deref_mut() {
            projection.admit(0, source as usize, bytes, receive_flags)?;
        }
        terminal.feed(source as usize, bytes, flags)?;
        if let Some(projection) = text {
            projection.feed(source as usize, bytes, receive_flags)?;
            text_out.write(projection.effects());
        }
        out.write(terminal.effects());
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_complete(handle: *mut c_void, receive_only: *mut c_void, receive_flags: u32,
    flags: u32, flush_text: u32, out: *mut Effects, text_out: *mut Effects) -> i32 {
    if !valid(out) || !valid(text_out) || handle == receive_only || flush_text > 1 {
        return 1;
    }
    ptr::write_bytes(out, 0, 1);
    ptr::write_bytes(text_out, 0, 1);
    run(|| {
        let t = model(handle)?;
        t.admit(1, 0, &[], flags)?;
        if !receive_only.is_null() {
            let text = model(receive_only)?;
            text.admit(1, 0, &[], receive_flags)?;
            t.complete_receive(flags, false)?;
            text.complete_receive(receive_flags, flush_text != 0)?;
            text_out.write(text.effects());
        } else {
            t.complete_receive(flags, false)?;
        }
        out.write(t.effects());
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_set_terminal_threshold(handle: *mut c_void, cells: u64) -> i32 {
    run(|| { model(handle)?.terminal_threshold = cells; Ok(()) })
}

#[no_mangle]
pub unsafe extern "C" fn tc_receive_only(handle: *mut c_void) -> i32 {
    run(|| { model(handle)?.set_receive_only(); Ok(()) })
}
#[no_mangle]
pub unsafe extern "C" fn tc_flush_text(handle: *mut c_void, flags: u32, out: *mut Effects) -> i32 {
    if !valid(out) {
        return 1;
    }
    ptr::write_bytes(out, 0, 1);
    run(|| {
        let t = model(handle)?;
        t.admit(2, 0, &[], flags)?;
        t.flush(flags)?;
        out.write(t.effects());
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_part_begin(
    handle: *mut c_void, receive_only: *mut c_void, flags: u32, interval: u32,
) -> i32 {
    if handle == receive_only || interval == 0 || flags & !9 != 0 || flags == 0 && receive_only.is_null() {
        return 1;
    }
    run(|| {
        let display = model(handle)?;
        let text = if receive_only.is_null() { None } else { Some(model(receive_only)?) };
        if flags != 0 { display.check_recording_start(flags, interval)?; }
        if let Some(t) = text.as_ref() { t.check_recording_start(2, interval)?; }
        if flags != 0 { display.begin_recording(flags, interval)?; }
        if let Some(t) = text { t.begin_recording(2, interval)?; }
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_part_end(
    handle: *mut c_void, receive_only: *mut c_void, flags: u32,
    owner: u32, cutoff: u32, abort: u32, out: *mut Effects, text_out: *mut Effects,
) -> i32 {
    if !valid(out) || !valid(text_out) || handle == receive_only || owner == 0
        || abort > 1 || flags & !9 != 0 || flags == 0 && receive_only.is_null() {
        return 1;
    }
    ptr::write_bytes(out, 0, 1);
    ptr::write_bytes(text_out, 0, 1);
    run(|| {
        let display = model(handle)?;
        let mut text = if receive_only.is_null() { None } else { Some(model(receive_only)?) };
        let abort = abort != 0;
        if flags != 0 { display.check_cutoff(flags, owner, abort)?; }
        if let Some(t) = text.as_deref_mut() { t.check_cutoff(2, owner, abort)?; }
        if let Some(t) = text {
            t.cutoff_recording(2, cutoff, abort)?;
            text_out.write(t.effects());
        }
        if flags != 0 {
            display.cutoff_recording(flags, cutoff, abort)?;
            out.write(display.effects());
        }
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_begin_recording(handle: *mut c_void, flags: u32, interval: u32) -> i32 {
    run(|| model(handle)?.begin_recording(flags, interval))
}

// Deliver the accepted pre-decoding payload into caller-owned storage.
// No pointers survive the call and neither previews nor local echoes enter here.
#[no_mangle]
pub unsafe extern "C" fn tc_record_raw(
    handle: *mut c_void, input: *const u8, length: u32, output: *mut u8, interval: *mut u32,
) -> i32 {
    if !valid(interval) || length > 1024 * 1024 || (length != 0 && (!valid(input) || !valid(output))) {
        return 1;
    }
    run(|| {
        let owner = model(handle)?.raw_interval;
        if owner != 0 && length != 0 {
            std::ptr::copy(input, output, length as usize);
        }
        interval.write(owner);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_cutoff_recording(
    handle: *mut c_void,
    flags: u32,
    interval: u32,
    abort: u32,
    out: *mut Effects,
) -> i32 {
    if abort > 1 || !valid(out) {
        return 1;
    }
    run(|| {
        let terminal = model(handle)?;
        terminal.cutoff_recording(flags, interval, abort != 0)?;
        out.write(terminal.effects());
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_resize_required(
    handle: *mut c_void,
    columns: i32,
    rows: i32,
    out: *mut u64,
) -> i32 {
    if !valid(out) || !(2..=1024).contains(&columns) || !(1..=512).contains(&rows) {
        return 1;
    }
    run(|| {
        out.write(model(handle)?.resize_required(columns as usize, rows as usize));
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_resize_prepare(
    handle: *mut c_void,
    receive_only: *mut c_void,
    columns: i32,
    rows: i32,
    out: *mut *mut c_void,
) -> i32 {
    if !valid(out) || handle == receive_only {
        return 1;
    }
    out.write(ptr::null_mut());
    run(|| {
        if !(2..=1024).contains(&columns) || !(1..=512).contains(&rows) {
            return Err(1);
        }
        let primary = model(handle)?.prepare_resize(columns as usize, rows as usize)?;
        let text = if receive_only.is_null() { None } else {
            Some(Box::new(model(receive_only)?.prepare_resize(columns as usize, rows as usize)?))
        };
        out.write(Box::into_raw(Box::new(Some((primary, text)))) as *mut c_void);
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_resize_apply(
    handle: *mut c_void,
    receive_only: *mut c_void,
    resize: *mut c_void,
    out: *mut Effects,
    text_out: *mut Effects,
) -> i32 {
    let plan = resize as *mut ResizePlan;
    if !valid(out) || !valid(text_out) || !valid(plan) || handle == receive_only {
        return 1;
    }
    ptr::write_bytes(out, 0, 1);
    ptr::write_bytes(text_out, 0, 1);
    run(|| {
        let t = model(handle)?;
        let (primary, text) = (*plan).take().ok_or(1)?;
        if text.is_some() != !receive_only.is_null() { return Err(1); }
        let text = text.map(|prepared| model(receive_only).map(|projection| (projection, *prepared))).transpose()?;
        if !t.can_apply_resize(&primary) || text.as_ref().map_or(false, |(projection, prepared)| !projection.can_apply_resize(prepared)) {
            return Err(1);
        }
        t.apply_resize(primary)?;
        if let Some((projection, prepared)) = text {
            projection.apply_resize(prepared)?;
            text_out.write(projection.effects());
        }
        out.write(t.effects());
        Ok(())
    })
}
type ResizePlan = Option<(model::PreparedResize, Option<Box<model::PreparedResize>>)>;

#[no_mangle]
pub unsafe extern "C" fn tc_resize_drop(resize: *mut c_void) {
    let plan = resize as *mut ResizePlan;
    if valid(plan) {
        drop(Box::from_raw(plan));
    }
}
#[no_mangle]
pub unsafe extern "C" fn tc_screen_state(handle: *mut c_void, out: *mut ScreenState) -> i32 {
    if !valid(out) {
        return 1;
    }
    run(|| {
        out.write(model(handle)?.screen_state());
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_screen_row(
    handle: *mut c_void,
    row: u32,
    first: u32,
    end: u32,
    out: *mut ScreenRowView,
) -> i32 {
    if !valid(out) {
        return 1;
    }
    ptr::write_bytes(out, 0, 1);
    run(|| {
        if let Some(view) = model(handle)?.screen_row(row, first, end)? {
            out.write(view);
        }
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_history_required(handle: *mut c_void, out: *mut u64) -> i32 {
    if !valid(out) {
        return 1;
    }
    run(|| {
        out.write(model(handle)?.history_required());
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_history_prepare(
    handle: *mut c_void,
    first_base: u64,
    second_base: u64,
    allow_build: u32,
    out: *mut i32,
) -> i32 {
    if !valid(out) || allow_build > 1 {
        return 1;
    }
    run(|| {
        out.write(
            model(handle)?.prepare_history([first_base, second_base], allow_build != 0)? as i32,
        );
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_history_verify(handle: *mut c_void, range: *const HistoryRange) -> i32 {
    if !valid(range) { return 1; }
    run(|| model(handle)?.verify_history_range(&*range))
}

#[no_mangle]
pub unsafe extern "C" fn tc_history_read(handle: *mut c_void, requested: *const HistoryRange, position: *const HistoryPoint,
    rows: u32, bytes: u32, output_budget: u32, fragments: *mut std::mem::MaybeUninit<HistoryFragmentView>,
    output: *mut HistoryPageView) -> i32
{
    if !valid(output) || !valid(fragments) || !(1..=1000).contains(&rows) || !(1..=262144).contains(&bytes)
        || output_budget > 384 * 1024 || !requested.is_null() && !valid(requested) || !position.is_null() && !valid(position)
    { return 1; }
    run(|| {
        let fragments = slice::from_raw_parts_mut(fragments, rows as usize);
        output.write(model(handle)?.read_history_page(requested.as_ref(), position.as_ref().copied(), bytes, output_budget, fragments)?);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_history_search_capture(handle: *mut c_void, checkpoint: *const HistorySearchCheckpoint,
    query_length: u32, context: u32, milliseconds: u32, output: *mut *mut HistorySearchWindow) -> i32
{
    if !valid(output) || !(1..=1024).contains(&query_length) || !checkpoint.is_null() && !valid(checkpoint) { return 1; }
    run(|| {
        if context > 10 { return Err(1); }
        let captured = model(handle)?.capture_history_search(checkpoint.as_ref(), query_length as usize, context as usize, milliseconds)?;
        output.write(Box::into_raw(Box::new(captured)));
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_history_search_scan(window: *mut HistorySearchWindow, query: *const u16, query_length: u32,
    case_sensitive: u32, limit: u32, output_budget: u32, milliseconds: u32, unicode_equals: Option<OrdinalEquals>) -> i32
{
    if !valid(window) || !valid(query) || !(1..=1024).contains(&query_length) || case_sensitive > 1
        || !(1..=200).contains(&limit) || output_budget > 384 * 1024 { return 1; }
    run(|| (*window).scan(slice::from_raw_parts(query, query_length as usize), case_sensitive != 0, limit as usize,
        output_budget, milliseconds, unicode_equals.ok_or(1)?))
}

#[no_mangle]
pub unsafe extern "C" fn tc_history_search_complete(handle: *mut c_void, window: *const HistorySearchWindow,
    context: u32, limit: u32, milliseconds: u32, matches: *mut std::mem::MaybeUninit<HistoryMatchView>, output: *mut HistorySearchPageView) -> i32
{
    if !valid(window) || !valid(matches) || !valid(output) || context > 10 || !(1..=200).contains(&limit) { return 1; }
    run(|| {
        let matches = slice::from_raw_parts_mut(matches, limit as usize);
        output.write(model(handle)?.complete_history_search(&*window, context as usize, milliseconds, matches)?);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_history_search_drop(window: *mut HistorySearchWindow) {
    if valid(window) { drop(Box::from_raw(window)); }
}

#[no_mangle]
pub unsafe extern "C" fn tc_snapshot_copy_required(handle: *mut c_void, out: *mut u64) -> i32 {
    if !valid(out) {
        return 1;
    }
    run(|| {
        out.write(model(handle)?.snapshot_copy_required());
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_snapshot(handle: *mut c_void, out: *mut SnapshotView) -> i32 {
    if !valid(out) {
        return 1;
    }
    ptr::write_bytes(out, 0, 1);
    run(|| {
        let t = model(handle)?;
        t.admit(3, 0, &[], 0)?;
        out.write(t.snapshot()?);
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_stats(handle: *mut c_void, out: *mut Stats) -> i32 {
    if !valid(out) {
        return 1;
    }
    ptr::write_bytes(out, 0, 1);
    run(|| {
        out.write(model(handle)?.stats());
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_owned_bytes(handle: *mut c_void) -> u64 {
    if !valid(handle as *const Model) {
        0
    } else {
        (&*(handle as *const Model)).owned_bytes()
    }
}
#[no_mangle]
pub unsafe extern "C" fn tc_quota_bytes(handle: *mut c_void) -> u64 {
    if !valid(handle as *const Model) {
        0
    } else {
        (&*(handle as *const Model)).quota_bytes()
    }
}
#[cfg(test)]
mod tests {
    mod recording_edit_work;

    #[test]
    fn display_only_height_resize_reserves_the_whole_plan() {
        use std::mem::size_of;
        let mut model = super::Model::new(80, 24, 1_000, 1);
        for height in [8, 24] {
            let required = model.resize_required(80, height);
            assert_eq!(required - model.quota_bytes(), size_of::<super::ResizePlan>() as u64);
            model.set_limit(required - 1).unwrap();
            assert!(model.prepare_resize(80, height).is_err());
            model.set_limit(required).unwrap();
            let plan = model.prepare_resize(80, height).unwrap();
            model.apply_resize(plan).unwrap();
        }
    }
    use super::*;
    use std::mem::size_of;
    fn effects(t: &Model) -> (Vec<u8>, Vec<u8>) {
        let e = t.effects();
        unsafe {
            (
                slice::from_raw_parts(e.text, e.text_length as usize).to_vec(),
                slice::from_raw_parts(e.terminal, e.terminal_length as usize).to_vec(),
            )
        }
    }
    pub(super) fn utf16le(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    pub(super) fn row_text(t: &mut Model, index: usize) -> String {
        let v = t.snapshot().unwrap();
        assert!(index < v.row_count as usize, "requested row {index}, snapshot has {} rows", v.row_count);
        unsafe {
            let r = &*v.rows.add(index);
            String::from_utf16(slice::from_raw_parts(r.text, r.text_length as usize)).unwrap()
        }
    }

    #[test]
    fn local_echo_and_resize_do_not_modify_received_text() {
        let text = b"abcdefghijklmnopqrstuvwx";
        let mut display = Model::new(8, 2, 3, 1);
        let mut projection = Model::new(8, 2, 3, 1);
        projection.set_receive_only();
        let display_handle = &mut display as *mut Model as *mut c_void;
        let projection_handle = &mut projection as *mut Model as *mut c_void;
        unsafe {
            let mut out = std::mem::MaybeUninit::uninit();
            let mut text_out = std::mem::MaybeUninit::uninit();
            assert_eq!(tc_feed(display_handle, projection_handle, 2, 0, text.as_ptr(), text.len() as u32, 0,
                out.as_mut_ptr(), text_out.as_mut_ptr()), 0);
            assert_eq!(effects(&projection).0, text);
            assert_eq!(display.snapshot().unwrap().screen_start, 1);
            let echo = b"ECHO";
            assert_eq!(tc_feed(display_handle, ptr::null_mut(), 0, 2, echo.as_ptr(), echo.len() as u32, 0,
                out.as_mut_ptr(), text_out.as_mut_ptr()), 0);

            let mut discarded = ptr::null_mut();
            assert_eq!(tc_resize_prepare(display_handle, projection_handle, 4, 2, &mut discarded), 0);
            assert_eq!(effects(&projection).0, text);
            tc_resize_drop(discarded);
            let mut stale = ptr::null_mut();
            assert_eq!(tc_resize_prepare(display_handle, projection_handle, 4, 2, &mut stale), 0);
            projection.snapshot().unwrap();
            assert_eq!(tc_resize_apply(display_handle, projection_handle, stale, out.as_mut_ptr(), text_out.as_mut_ptr()), 1);
            tc_resize_drop(stale);
            assert_eq!(effects(&projection).0, text);
            assert_eq!(projection.snapshot().unwrap().columns, 8);
            assert_eq!(display.snapshot().unwrap().columns, 8);

            let mut applied = ptr::null_mut();
            assert_eq!(tc_resize_prepare(display_handle, projection_handle, 4, 2, &mut applied), 0);
            assert_eq!(tc_resize_apply(display_handle, projection_handle, applied, out.as_mut_ptr(), text_out.as_mut_ptr()), 0);
            tc_resize_drop(applied);
            assert!(effects(&projection).0.is_empty());
            assert_eq!(tc_feed(display_handle, projection_handle, 2, 0, b"\n".as_ptr(), 1, 0,
                out.as_mut_ptr(), text_out.as_mut_ptr()), 0);
            assert_eq!(effects(&projection).0, b"\n");
        }
    }

    #[test]
    fn reflow_does_not_repeat_received_tabs_or_format_marks() {
        for (prefix, recorded) in [
            (&b"\t\r\n"[..], &b"\t\r\n"[..]),
            (&b"\r\n\xef\xbb\xbf\r\n"[..], &b"\r\n\xef\xbb\xbf\r\n"[..]),
        ] {
            let mut display = Model::new(32, 2, 100, 1);
            let mut projection = Model::new(32, 2, 100, 1);
            projection.set_receive_only();
            let display_handle = &mut display as *mut Model as *mut c_void;
            let projection_handle = &mut projection as *mut Model as *mut c_void;
            let mut input = prefix.to_vec();
            input.extend_from_slice(&[b'a'; 1600]);
            unsafe {
                let mut out = std::mem::MaybeUninit::uninit();
                let mut text_out = std::mem::MaybeUninit::uninit();
                assert_eq!(tc_feed(display_handle, projection_handle, 2, 0, input.as_ptr(), input.len() as u32, 0,
                    out.as_mut_ptr(), text_out.as_mut_ptr()), 0);
                assert_eq!(effects(&projection).0, [recorded, &[b'a'; 1600]].concat());

                let mut resize = ptr::null_mut();
                assert_eq!(tc_resize_prepare(display_handle, projection_handle, 16, 2, &mut resize), 0);
                assert_eq!(tc_resize_apply(display_handle, projection_handle, resize, out.as_mut_ptr(), text_out.as_mut_ptr()), 0);
                tc_resize_drop(resize);
                assert_eq!(effects(&projection).0, b"", "duplicate content from {prefix:?}");
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum TextSubmission {
        LineFeed,
        AlternateScreen,
        ScrollRetirement,
        ResizeRetirement(i32),
    }

    impl TextSubmission {
        fn with_resize(columns: i32) -> [Self; 4] {
            [Self::LineFeed, Self::AlternateScreen, Self::ScrollRetirement, Self::ResizeRetirement(columns)]
        }

        fn check_cursor_capture(self, pair: &mut TextRecordingPair, pending: &str) {
            let alternate = b"\x1b[?1049h\x1b[?1049l";
            let switch_text = b"!![[SM:?1049]]!!!![[RM:?1049]]!!";
            match self {
                Self::LineFeed => {
                    pair.check_recordings(b"\r\n", b"\r\n", &format!("{pending}\r\n"));
                    pair.check_recordings(alternate, switch_text, "");
                }
                Self::AlternateScreen => pair.check_recordings(alternate, switch_text, pending),
                Self::ScrollRetirement => {
                    pair.check_recordings(&b"\x1bE".repeat(110), &br#"!![[ESC:"E"]]!!"#.repeat(110), pending);
                }
                Self::ResizeRetirement(columns) => {
                    // At two columns the 21 ten-digit lines occupy 105 physical rows.
                    pair.check_recordings(&b"\x1bE0123456789".repeat(21), &br#"!![[ESC:"E"]]!!0123456789"#.repeat(21), "");
                    assert!(pair.resize(columns, false).is_empty());
                    assert!(pair.resize(columns, true).is_empty());
                    let all = format!("{pending}{}", "\r\n0123456789".repeat(21));
                    let inside = pair.rows as usize * columns as usize;
                    // If the final logical line fits the window, its separator
                    // belongs to the later capture along with the whole line.
                    let outside = all.len() - inside - 2 * (inside / 10);
                    assert_eq!(effects(&pair.display).1, utf16le(&all[..outside]));
                    pair.check_recordings(alternate, switch_text, &all[outside..]);
                }
            }
            assert!(pair.flush().is_empty());
            assert!(pair.flush().is_empty());
        }

    }

    #[test]
    fn received_text_keeps_backspaces_in_arrival_order() {
        let mut pair = TextRecordingPair::new(80);
        assert_eq!(pair.receive(b"KY\x08X\x08Y\r\n", 2), b"KY!![[BS]]!!X!![[BS]]!!Y\r\n");
        assert!(pair.flush().is_empty());
        assert!(pair.flush().is_empty());
    }

    #[test]
    fn received_text_keeps_split_color_across_ordinary_flushes() {
        let mut pair = TextRecordingPair::new(80);
        assert!(pair.receive(b"\x1b[", 2).is_empty());
        assert!(pair.flush().is_empty());
        assert_eq!(pair.receive(b"31m", 2), b"!![[SGR:31]]!!");
        assert!(pair.flush().is_empty());
        assert!(pair.flush().is_empty());
    }

    const CURSOR_SAVE_RESTORE: [(&[u8], &[u8], &[u8], &[u8]); 3] = [
        (b"\x1b[s", br#"!![[CSI:"s"]]!!"#, b"\x1b[u", br#"!![[CSI:"u"]]!!"#),
        (b"\x1b7", br#"!![[ESC:"7"]]!!"#, b"\x1b8", br#"!![[ESC:"8"]]!!"#),
        (b"\x1b[?1048h", b"!![[SM:?1048]]!!", b"\x1b[?1048l", b"!![[RM:?1048]]!!"),
    ];

    struct TextRecordingPair {
        display: Model,
        projection: Model,
        rows: i32,
    }

    impl TextRecordingPair {
        fn new(columns: usize) -> Self {
            Self::with_height(columns, 2)
        }

        fn with_height(columns: usize, rows: usize) -> Self {
            Self::with_retention(columns, rows, 100)
        }

        fn with_retention(columns: usize, rows: usize, retained: usize) -> Self {
            let mut projection = Model::new(columns, rows, retained, 1);
            projection.set_receive_only();
            Self { display: Model::new(columns, rows, retained, 1), projection, rows: rows as i32 }
        }

        fn receive(&mut self, bytes: &[u8], flags: u32) -> Vec<u8> {
            self.receive_source(bytes, flags, 0)
        }

        fn receive_source(&mut self, bytes: &[u8], flags: u32, source: u32) -> Vec<u8> {
            self.feed(bytes, flags, source, 0)
        }

        fn feed(&mut self, bytes: &[u8], flags: u32, source: u32, display_flags: u32) -> Vec<u8> {
            let display = &mut self.display as *mut Model as *mut c_void;
            let projection = &mut self.projection as *mut Model as *mut c_void;
            let mut out = std::mem::MaybeUninit::uninit();
            let mut text_out = std::mem::MaybeUninit::uninit();
            assert_eq!(unsafe { tc_feed(display, projection, flags, source, bytes.as_ptr(), bytes.len() as u32, display_flags,
                out.as_mut_ptr(), text_out.as_mut_ptr()) }, 0);
            let result = unsafe { text_out.assume_init() };
            unsafe { slice::from_raw_parts(result.text, result.text_length as usize).to_vec() }
        }

        fn resize(&mut self, columns: i32, apply: bool) -> Vec<u8> {
            let display = &mut self.display as *mut Model as *mut c_void;
            let projection = &mut self.projection as *mut Model as *mut c_void;
            let mut plan = ptr::null_mut();
            let mut out = std::mem::MaybeUninit::uninit();
            let mut text_out = std::mem::MaybeUninit::uninit();
            unsafe {
                assert_eq!(tc_resize_prepare(display, projection, columns, self.rows, &mut plan), 0);
                if !apply {
                    tc_resize_drop(plan);
                    return Vec::new();
                }
                assert_eq!(tc_resize_apply(display, projection, plan, out.as_mut_ptr(), text_out.as_mut_ptr()), 0);
                tc_resize_drop(plan);
                let result = text_out.assume_init();
                slice::from_raw_parts(result.text, result.text_length as usize).to_vec()
            }
        }

        fn flush(&mut self) -> Vec<u8> {
            self.flush_text(2)
        }

        fn flush_text(&mut self, flags: u32) -> Vec<u8> {
            let projection = &mut self.projection as *mut Model as *mut c_void;
            let mut out = std::mem::MaybeUninit::uninit();
            assert_eq!(unsafe { tc_flush_text(projection, flags, out.as_mut_ptr()) }, 0);
            let result = unsafe { out.assume_init() };
            unsafe { slice::from_raw_parts(result.text, result.text_length as usize).to_vec() }
        }

        fn check_recordings(&mut self, input: &[u8], text: &[u8], terminal: &str) {
            assert_eq!(self.feed(input, 2, 0, 1), text);
            assert_eq!(self.display.effects().recording_refused, 0);
            assert_eq!(self.projection.effects().recording_refused, 0);
            assert_eq!(effects(&self.display).1, utf16le(terminal));
        }

        fn begin_formats(&mut self, interval: u32) {
            for (model, flags) in [(&mut self.display, 1), (&mut self.projection, 2)] {
                assert_eq!(unsafe { tc_begin_recording(model as *mut Model as *mut c_void, flags, interval) }, 0);
            }
        }

        fn end_formats(&mut self, interval: u32, text: &[u8], terminal: &str) {
            for (model, flags) in [(&mut self.display, 1), (&mut self.projection, 2)] {
                let mut out = std::mem::MaybeUninit::uninit();
                assert_eq!(unsafe { tc_cutoff_recording(model as *mut Model as *mut c_void, flags, interval, 0, out.as_mut_ptr()) }, 0);
            }
            assert_eq!(effects(&self.projection).0, text);
            assert_eq!(effects(&self.display).1, utf16le(terminal));
        }

        fn check_completed_line(&mut self, input: &[u8], expected_text: &[u8], expected_row: &str) {
            assert_eq!(self.receive(input, 2), expected_text);
            let cursor = self.display.snapshot().unwrap().cursor_row;
            assert!(cursor > 0);
            assert_eq!(row_text(&mut self.display, (cursor - 1) as usize), expected_row);
        }

        fn visible_cell(terminal: &mut Model, row: usize, column: usize) -> Vec<u16> {
            let mut out = std::mem::MaybeUninit::uninit();
            unsafe {
                assert_eq!(tc_snapshot(terminal as *mut Model as *mut c_void, out.as_mut_ptr()), 0);
                let view = out.assume_init();
                let index = view.screen_start as usize + row;
                if index >= view.row_count as usize { return Vec::new(); }
                let row = &*view.rows.add(index);
                if column >= row.cell_count as usize { return Vec::new(); }
                let cell = &*row.cells.add(column);
                if cell.width <= 0 { return Vec::new(); }
                std::slice::from_raw_parts(row.cell_text.add(cell.offset as usize), cell.length as usize).to_vec()
            }
        }

    }

    mod scroll_recording {
        use super::{row_text, TextRecordingPair};

        fn prepared(width: usize, fragments: &[u8]) -> TextRecordingPair {
            let mut record = Vec::new();
            for &letter in fragments {
                record.resize(record.len() + width, letter);
            }
            record.extend_from_slice(b"\r\n");
            let mut pair = TextRecordingPair::with_height(width, 24);
            pair.begin_formats(1);
            pair.check_recordings(&record, &record, std::str::from_utf8(&record).unwrap());
            pair
        }

        fn finish(pair: &mut TextRecordingPair, pending: &str) {
            assert!(pair.flush().is_empty());
            pair.end_formats(2, b"", pending);
            for _ in 0..2 {
                assert!(pair.flush_text(0).is_empty());
                pair.display.flush(0).unwrap();
                assert!(super::effects(&pair.display).1.is_empty());
            }
        }

        #[test]
        fn scrolling_down_preserves_the_surviving_revision_and_its_separate_boundary() {
            for width in [3, 80] {
                for (scrolls, split, newline) in [(1, false, false), (1, false, true), (2, false, false), (2, true, false)] {
                    let mut pair = prepared(width, b"ABCD");
                    pair.check_recordings(b"\x1b[H!\x1b[4;1H\x1b[L\x1b[2;3r",
                        br#"!![[CUP]]!!!!![[CUP:4;1]]!!!![[IL]]!!!![[CSI:"2;3r"]]!!"#, "");
                    if split {
                        for _ in 0..scrolls { pair.check_recordings(b"\x1b[T", b"!![[SD]]!!", ""); }
                    } else {
                        pair.check_recordings(&b"\x1b[T".repeat(scrolls), &b"!![[SD]]!!".repeat(scrolls), "");
                    }
                    pair.check_recordings(b"\x1b[r", br#"!![[CSI:"r"]]!!"#, "");
                    assert_eq!(row_text(&mut pair.display, 0), format!("!{}", "A".repeat(width - 1)));
                    assert_eq!(row_text(&mut pair.display, 2), if scrolls == 1 { "B".repeat(width) } else { String::new() });
                    assert_eq!(row_text(&mut pair.display, 4), "D".repeat(width));
                    if newline {
                        pair.check_recordings(b"\x1b[3;1H\r\n", b"!![[CUP:3;1]]!!\r\n", "!\r\n");
                    }
                    finish(&mut pair, if newline { "" } else { "!" });
                }
            }
        }

        #[test]
        fn scrolling_up_reopens_the_surviving_tail_for_bulk_and_single_moves() {
            for width in [3, 80] {
                for commands in [vec![(b"\x1b[2S".as_slice(), b"!![[SU:2]]!!".as_slice())],
                    vec![(b"\x1b[S\x1b[S", b"!![[SU]]!!!![[SU]]!!")], vec![(b"\x1b[S", b"!![[SU]]!!"); 2]] {
                    for newline in [false, true] {
                        let mut pair = prepared(width, b"ABCD");
                        pair.check_recordings(b"\x1b[3;1H!\x1b[3;1H\x1b[L\x1b[2;4r",
                            br#"!![[CUP:3;1]]!!!!![[CUP:3;1]]!!!![[IL]]!!!![[CSI:"2;4r"]]!!"#, "");
                        for &(input, text) in &commands { pair.check_recordings(input, text, ""); }
                        pair.check_recordings(b"\x1b[r", br#"!![[CSI:"r"]]!!"#, "");
                        assert_eq!(row_text(&mut pair.display, 0), "A".repeat(width));
                        assert_eq!(row_text(&mut pair.display, 1), format!("!{}", "C".repeat(width - 1)));
                        assert_eq!(row_text(&mut pair.display, 4), "D".repeat(width));
                        if newline {
                            pair.check_recordings(b"\x1b[5;1H\r\n", b"!![[CUP:5;1]]!!\r\n", "!\r\n");
                        }
                        finish(&mut pair, if newline { "" } else { "!" });
                    }
                }
            }
        }

        fn two_blanks_before_b(width: usize, margins: &[u8], margins_text: &[u8]) -> TextRecordingPair {
            let mut pair = prepared(width, b"AB");
            let setup = [b"\x1b[H!\x1b[2;1H\x1b[L\x1b[L".as_slice(), margins].concat();
            let text = [b"!![[CUP]]!!!!![[CUP:2;1]]!!!![[IL]]!!!![[IL]]!!".as_slice(), margins_text].concat();
            pair.check_recordings(&setup, &text, "");
            pair
        }

        #[test]
        fn a_blank_between_two_retained_fragments_keeps_its_own_boundary() {
            for width in [3, 80] {
                for line in ["q\r\n", "\r\n"] {
                    let mut pair = two_blanks_before_b(width, b"\x1b[1;2r", br#"!![[CSI:"1;2r"]]!!"#);
                    pair.check_recordings(b"\x1b[T\x1b[r", br#"!![[SD]]!!!![[CSI:"r"]]!!"#, "");
                    assert_eq!(row_text(&mut pair.display, 1), format!("!{}", "A".repeat(width - 1)));
                    assert_eq!(row_text(&mut pair.display, 3), "B".repeat(width));
                    let expected = if line.starts_with('q') { "!\r\nq\r\n" } else { "!\r\n" };
                    pair.check_recordings(&[b"\x1b[3;1H".as_slice(), line.as_bytes()].concat(),
                        &[b"!![[CUP:3;1]]!!".as_slice(), line.as_bytes()].concat(), expected);
                    pair.check_recordings(b"\x1b[3;1H\r\n", b"!![[CUP:3;1]]!!\r\n", "\r\n");
                    finish(&mut pair, "");
                }
            }
        }

        #[test]
        fn a_hard_ended_fragment_omits_erased_tail_cells_and_keeps_received_spaces() {
            for width in [4, 80] {
                for (edit, text, tail) in [
                    (format!("\x1b[2;{width}H\x1b[X"), format!("!![[CUP:2;{width}]]!!!![[ECH]]!!"), ""),
                    ("\x1b[2;1H\x1b[P".into(), "!![[CUP:2;1]]!!!![[DCH]]!!".into(), ""),
                    (format!("\x1b[2;{width}H "), format!("!![[CUP:2;{width}]]!! "), " "),
                ] {
                    for newline in [false, true] {
                        let mut pair = prepared(width, b"ABC");
                        pair.check_recordings(b"\x1b[H!\x1b[2;1H\x1b[L\x1b[2;3r\x1b[S\x1b[r",
                            br#"!![[CUP]]!!!!![[CUP:2;1]]!!!![[IL]]!!!![[CSI:"2;3r"]]!!!![[SU]]!!!![[CSI:"r"]]!!"#, "");
                        pair.check_recordings(edit.as_bytes(), text.as_bytes(), "");
                        assert_eq!(row_text(&mut pair.display, 1), "B".repeat(width - 1) + tail);
                        assert_eq!(row_text(&mut pair.display, 3), "C".repeat(width));
                        let pending = if tail.is_empty() { "!" } else { "!\r\n " };
                        if newline {
                            pair.check_recordings(b"\x1b[2;1H\r\n", b"!![[CUP:2;1]]!!\r\n", &format!("{pending}\r\n"));
                        }
                        finish(&mut pair, if newline { "" } else { pending });
                    }
                }
            }
        }

        #[test]
        fn an_inserted_blank_moved_by_scroll_down_has_its_own_boundary() {
            for width in [3, 80] {
                for line in ["q\r\n", "\r\n"] {
                    let mut pair = two_blanks_before_b(width, b"\x1b[1;4r", br#"!![[CSI:"1;4r"]]!!"#);
                    pair.check_recordings(b"\x1b[2T\x1b[r\x1b[4;1H", br#"!![[SD:2]]!!!![[CSI:"r"]]!!!![[CUP:4;1]]!!"#, "");
                    assert_eq!(row_text(&mut pair.display, 2), format!("!{}", "A".repeat(width - 1)));
                    let expected = if line.starts_with('q') { "!\r\nq\r\n" } else { "!\r\n" };
                    pair.check_recordings(line.as_bytes(), line.as_bytes(), expected);
                    finish(&mut pair, "");
                }
            }
        }

        #[test]
        fn a_bulk_scroll_and_two_steps_retain_the_same_wrapped_fragments() {
            for width in [3, 80] {
                let a = "A".repeat(width);
                let b = "B".repeat(width);
                let edited_a = format!("!{}", "A".repeat(width - 1));
                let edited_d = format!("!{}", "D".repeat(width - 1));
                for (fragments, setup, setup_text, up, visible) in [
                    ("ABC", "\x1b[H!\x1b[3;1H\x1b[L\x1b[L\x1b[2;5r",
                        r#"!![[CUP]]!!!!![[CUP:3;1]]!!!![[IL]]!!!![[IL]]!!!![[CSI:"2;5r"]]!!"#, false, vec![edited_a.as_str(), "", "", &b, ""]),
                    ("ABCD", "\x1b[4;1H!\x1b[4;1H\x1b[L\x1b[3;1H\x1b[L\x1b[3;6r",
                        r#"!![[CUP:4;1]]!!!!![[CUP:4;1]]!!!![[IL]]!!!![[CUP:3;1]]!!!![[IL]]!!!![[CSI:"3;6r"]]!!"#, true, vec![a.as_str(), &b, "", &edited_d, "", ""]),
                    ("AB", "\x1b[H!\x1b[2;1H\x1b[L\x1b[L\x1b[2;3r",
                        r#"!![[CUP]]!!!!![[CUP:2;1]]!!!![[IL]]!!!![[IL]]!!!![[CSI:"2;3r"]]!!"#, true, vec![edited_a.as_str(), "", "", &b]),
                ] {
                    for split in [true, false] {
                        let mut pair = prepared(width, fragments.as_bytes());
                        pair.check_recordings(setup.as_bytes(), setup_text.as_bytes(), "");
                        let (command, mnemonic) = if up { ('S', "SU") } else { ('T', "SD") };
                        let (count, param) = if split { ("", "") } else { ("2", ":2") };
                        for _ in 0..if split { 2 } else { 1 } {
                            pair.check_recordings(format!("\x1b[{count}{command}").as_bytes(),
                                format!("!![[{mnemonic}{param}]]!!").as_bytes(), "");
                        }
                        pair.check_recordings(b"\x1b[r", br#"!![[CSI:"r"]]!!"#, "");
                        for (index, &expected) in visible.iter().enumerate() {
                            assert_eq!(row_text(&mut pair.display, index), expected);
                        }
                        finish(&mut pair, "!");
                    }
                }
            }
        }

        fn edited_neighbors_of_a_scrolled_blank(width: usize) -> TextRecordingPair {
            let mut pair = prepared(width, b"ABC");
            pair.check_recordings(b"\x1b[H!\x1b[2;1H\x1b[L\x1b[2;3r\x1b[S\x1b[r\x1b[4;1H?",
                br#"!![[CUP]]!!!!![[CUP:2;1]]!!!![[IL]]!!!![[CSI:"2;3r"]]!!!![[SU]]!!!![[CSI:"r"]]!!!![[CUP:4;1]]!!?"#, "");
            assert_eq!(row_text(&mut pair.display, 1), "B".repeat(width));
            assert_eq!(row_text(&mut pair.display, 2), "");
            assert_eq!(row_text(&mut pair.display, 3), format!("?{}", "C".repeat(width - 1)));
            pair
        }

        #[test]
        fn replacing_a_whole_region_leaves_independent_blank_rows() {
            for width in [3, 80] {
                for (scroll, text) in [(b"\x1b[2S", b"!![[SU:2]]!!"), (b"\x1b[2T", b"!![[SD:2]]!!")] {
                    for row in [2, 3] {
                        for line in ["q\r\n", "\r\n"] {
                            let mut pair = two_blanks_before_b(width, b"\x1b[2;3r", br#"!![[CSI:"2;3r"]]!!"#);
                            pair.check_recordings(scroll, text, "");
                            let position = format!("\x1b[r\x1b[{row};1H");
                            let position_text = format!(r#"!![[CSI:"r"]]!!!![[CUP:{row};1]]!!"#);
                            pair.check_recordings(position.as_bytes(), position_text.as_bytes(), "");
                            let expected = if line.starts_with('q') { "!\r\nq\r\n" } else { "!\r\n" };
                            pair.check_recordings(line.as_bytes(), line.as_bytes(), expected);
                            pair.check_recordings(position.as_bytes(), position_text.as_bytes(), "");
                            pair.check_recordings(b"\r\n", b"\r\n", "\r\n");
                            assert_eq!(row_text(&mut pair.display, 3), "B".repeat(width));
                            finish(&mut pair, "");
                        }
                    }
                }
            }
        }

        #[test]
        fn revisiting_the_same_fragment_after_scroll_records_each_newline() {
            for width in [3, 80] {
                let mut pair = edited_neighbors_of_a_scrolled_blank(width);
                for body in ["!\r\n?\r\n", "\r\n", "\r\n"] {
                    pair.check_recordings(b"\x1b[H\r\n", b"!![[CUP]]!!\r\n", body);
                }
                finish(&mut pair, "");
            }
        }

        #[test]
        fn a_blank_created_by_scroll_up_separates_the_edited_neighbors() {
            for width in [3, 80] {
                let mut pair = edited_neighbors_of_a_scrolled_blank(width);
                pair.check_recordings(b"\x1b[3;1Hq\r\n", b"!![[CUP:3;1]]!!q\r\n", "!\r\nq\r\n?\r\n");
                finish(&mut pair, "");
            }
        }
    }

    #[test]
    fn recording_keeps_display_coordinates_after_ind_flush_and_resize() {
        for (width, wider, narrower, suffix) in [(9, 13, 10, 1), (80, 84, 81, 72)] {
            for flush_before_ind in [true, false] {
                let mut pair = TextRecordingPair::with_height(width, 100);
                let (a, b, x) = ("A".repeat(width), "B".repeat(width), "X".repeat(suffix));
                let source = format!("{a}\r\n{b}\r\nC\x1b[7C{x}\r\n");
                let expected = format!("{a}\r\n{b}\r\nC       {x}\r\n");
                let received = format!("{a}\r\n{b}\r\nC!![[CUF:7]]!!{x}\r\n");
                pair.check_recordings(source.as_bytes(), received.as_bytes(), &expected);
                let join = format!("\x1b[1;{width}HAB\x1b[2;{width}HBC\x1b[2;1H\x1b[M\x1b[2;2H\t");
                let text = format!("!![[CUP:1;{width}]]!!AB!![[CUP:2;{width}]]!!BC!![[CUP:2;1]]!!!![[DL]]!!!![[CUP:2;2]]!!\t");
                pair.check_recordings(join.as_bytes(), text.as_bytes(), "");
                assert!(pair.resize(wider, true).is_empty());
                if flush_before_ind { assert!(pair.flush().is_empty()); }
                pair.check_recordings(b"\x1b[H\x1bD", br#"!![[CUP]]!!!![[ESC:"D"]]!!"#, "");
                if !flush_before_ind { assert!(pair.flush().is_empty()); }
                assert!(pair.resize(narrower, true).is_empty());
                assert!(pair.flush().is_empty());

                let visible = TextRecordingPair::visible_cell(&mut pair.display, 1, 4);
                assert_eq!(visible, [b'X' as u16]);

                pair.check_recordings(b"\x1b[2;5HX", b"!![[CUP:2;5]]!!X", "");
                assert_eq!(pair.flush(), b"", "width {width}, flushed before IND {flush_before_ind}");
                assert!(pair.flush().is_empty());
                assert_eq!(TextRecordingPair::visible_cell(&mut pair.display, 1, 4), visible);
                pair.display.cutoff_recording(1, 2, false).unwrap();
                // All original Xs were captured on LF. Only the X overwritten
                // at the addressed cell is eligible after the two resizes.
                let body = effects(&pair.display).1;
                assert!(body.ends_with(b"X\0"));
                assert_eq!(body.chunks_exact(2).filter(|unit| *unit == b"X\0").count(), 1);
            }
        }
    }

    #[test]
    fn paused_join_and_delete_keeps_a_new_newline_after_reflow() {
        let mut pair = TextRecordingPair::with_height(3, 5);
        pair.begin_formats(1);
        pair.check_recordings(b"\x1b[2;1H\r\n", b"!![[CUP:2;1]]!!\r\n", "\r\n");
        pair.end_formats(2, b"", "");
        assert!(pair.receive(b"\x1b[HZZZZ", 0).is_empty());
        assert!(pair.resize(4, true).is_empty());
        assert!(pair.resize(3, true).is_empty());
        assert!(pair.receive(b"\x1b[H\x1b[2K\x1b[2;1H\x1b[2K\x1b[M", 0).is_empty());
        pair.begin_formats(3);
        pair.check_recordings(b"\x1b[H\r\n", b"!![[CUP]]!!\r\n", "\r\n");
        pair.check_recordings(b"\x1b[5;1H\r\n", b"!![[CUP:5;1]]!!\r\n", "\r\n");
    }

    #[test]
    fn paused_deletion_of_a_line_and_its_style_continuation_keeps_the_previous_line_open() {
        let mut pair = TextRecordingPair::with_height(6, 7);
        pair.begin_formats(1);
        pair.check_recordings(b"\x1b[2;1HA\r\n", b"!![[CUP:2;1]]!!A\r\n", "A\r\n");
        pair.check_recordings(b"\x1b[2;2H\x1b[41m\x1b[K", b"!![[CUP:2;2]]!!!![[SGR:41]]!!!![[EL]]!!", "");
        assert!(pair.resize(3, true).is_empty());
        pair.end_formats(2, b"", "");
        assert!(pair.receive(b"\x1b[HZZZZ\x1b[H\x1b[2K\x1b[2;1H\x1b[2M", 0).is_empty());
        pair.begin_formats(3);
        pair.check_recordings(b"\x1b[H\r\n", b"!![[CUP]]!!\r\n", "\r\n");
        pair.check_recordings(b"\x1b[7;1H\r\n", b"!![[CUP:7;1]]!!\r\n", "\r\n");
    }

    #[test]
    fn paused_row_moves_keep_empty_line_boundaries_with_their_original_lines() {
        for (setup, text, terminal, width, resize, edit) in [
            (b"\r\n\x1b[H\x1b[41m\x1b[K".as_slice(), b"\r\n!![[CUP]]!!!![[SGR:41]]!!!![[EL]]!!".as_slice(), "\r\n", 80, Some(40), b"\x1b[H\x1bD".as_slice()),
            (b"\x1b[2;1H\r\n", b"!![[CUP:2;1]]!!\r\n", "\r\n", 3, None, b"\x1b[HABCD\x1b[H\x1b[2K\x1b[2;1H\x1b[2K\x1b[M"),
            (b"\x1b[2;1HA\r\n", b"!![[CUP:2;1]]!!A\r\n", "A\r\n", 3, None, b"\x1b[HZZZZ\x1b[H\x1b[2K\x1b[2;1H\x1b[2K\x1b[M"),
        ] {
            let mut pair = TextRecordingPair::with_height(width, 5);
            pair.begin_formats(1);
            pair.check_recordings(setup, text, terminal);
            if let Some(width) = resize { assert!(pair.resize(width, true).is_empty()); }
            pair.end_formats(2, b"", "");
            assert!(pair.receive(edit, 0).is_empty());
            pair.begin_formats(3);
            pair.check_recordings(b"\x1b[H\r\n", b"!![[CUP]]!!\r\n", "\r\n");
            pair.check_recordings(b"\x1b[5;1H\r\n", b"!![[CUP:5;1]]!!\r\n", "\r\n");
        }
    }

    #[test]
    fn deleting_a_style_only_continuation_while_paused_preserves_the_boundary() {
        let mut pair = TextRecordingPair::with_height(80, 5);
        pair.begin_formats(1);
        pair.check_recordings(b"\r\n", b"\r\n", "\r\n");
        pair.check_recordings(b"\x1b[H\x1b[41m\x1b[K", b"!![[CUP]]!!!![[SGR:41]]!!!![[EL]]!!", "");
        assert!(pair.resize(40, true).is_empty());
        pair.end_formats(2, b"", "");
        assert!(pair.receive(b"\x1b[2;4r\x1b[2;1H\x1b[M", 0).is_empty());
        pair.begin_formats(3);
        pair.check_recordings(b"\x1b[H\r\n", b"!![[CUP]]!!\r\n", "\r\n");
        pair.check_recordings(b"\x1b[5;1H\r\n", b"!![[CUP:5;1]]!!\r\n", "\r\n");
    }

    #[test]
    fn resuming_after_erase_records_the_new_part_without_prior_submission_state() {
        for (input, text, terminal) in [(b"READY OK\r\n".as_slice(), b"READY OK\r\n".as_slice(), "READY OK\r\n"),
            (b"READY OK\x1b[?1049h", b"READY OK!![[SM:?1049]]!!", "READY OK")] {
            let mut pair = TextRecordingPair::with_height(80, 5);
            pair.begin_formats(1);
            pair.check_recordings(b"READY", b"READY", "");
            pair.end_formats(2, b"", "READY");
            assert!(pair.receive(b"\x1b[H\x1b[2J", 0).is_empty());
            pair.begin_formats(3);
            pair.check_recordings(input, text, terminal);
        }
    }

    #[test]
    fn resuming_text_keeps_the_boundary_of_an_unchanged_empty_line() {
        for (width, narrow) in [(80, None), (80, Some(40)), (4, Some(3))] {
            let mut pair = TextRecordingPair::with_height(width, 5);
            pair.begin_formats(1);
            pair.check_recordings(b"\r\n", b"\r\n", "\r\n");
            if let Some(narrow) = narrow {
                pair.check_recordings(b"\x1b[H\x1b[41m\x1b[K", b"!![[CUP]]!!!![[SGR:41]]!!!![[EL]]!!", "");
                assert!(pair.resize(narrow, true).is_empty());
            }
            pair.end_formats(2, b"", "");
            pair.begin_formats(3);
            pair.check_recordings(b"\x1b[H\r\n", b"!![[CUP]]!!\r\n", "\r\n");
            pair.check_recordings(b"\x1b[5;1H\r\n", b"!![[CUP:5;1]]!!\r\n", "\r\n");
        }
    }

    #[test]
    fn text_reflow_does_not_record_tabs_received_during_pause() {
        let mut pair = TextRecordingPair::new(32);
        pair.begin_formats(1);
        pair.end_formats(2, b"", "");
        assert!(pair.receive(b"\t", 0).is_empty());
        pair.begin_formats(3);
        let mut input = b"\x1bE".to_vec();
        input.extend_from_slice(&[b'a'; 1600]);
        let text = [br#"!![[ESC:"E"]]!!"#.as_slice(), &[b'a'; 1600]].concat();
        pair.check_recordings(&input, &text, "");
        assert!(pair.resize(16, true).is_empty());
        assert!(effects(&pair.display).1.is_empty());
        pair.check_recordings(b"\r\n", b"\r\n", &("a".repeat(1600) + "\r\n"));
    }

    #[test]
    fn erasing_unused_cells_after_reflow_keeps_text_already_recorded() {
        for (erase, erase_text) in [(b"\x1b[K".as_slice(), b"!![[EL]]!!".as_slice()),
            (b"\x1b[41m\x1b[K", b"!![[SGR:41]]!!!![[EL]]!!")] {
            let mut pair = TextRecordingPair::new(4);
            let prefix = "abcd\u{feff}";
            pair.check_recordings(prefix.as_bytes(), prefix.as_bytes(), "");
            assert!(pair.flush().is_empty());
            pair.check_recordings(b"ef", b"ef", "");
            assert!(pair.resize(8, true).is_empty());
            let input = [b"\x1b[8G".as_slice(), erase, b"\r\n"].concat();
            let text = [b"!![[CHA:8]]!!".as_slice(), erase_text, b"\r\n"].concat();
            pair.check_recordings(&input, &text, "abcd\u{feff}ef\r\n");
        }
    }

    #[test]
    fn reflow_restores_a_tab_split_by_an_intermediate_width() {
        for narrow in [12, 16] {
            let mut pair = TextRecordingPair::new(32);
            pair.check_recordings(b"abcdefghijk\tX", b"abcdefghijk\tX", "");
            assert!(pair.resize(narrow, true).is_empty());
            if narrow == 12 {
                assert_eq!(row_text(&mut pair.display, 0), "abcdefghijk ");
                assert_eq!(row_text(&mut pair.display, 1), "    X");
            }
            assert!(pair.resize(32, true).is_empty());
            let mut input = b"\x1bE".to_vec();
            input.extend_from_slice(&[b'a'; 3200]);
            let text = [br#"!![[ESC:"E"]]!!"#.as_slice(), &[b'a'; 3200]].concat();
            let retired = format!("abcdefghijk\tX\r\n{}", "a".repeat(97 * 32));
            pair.check_recordings(&input, &text, &retired);
            pair.check_recordings(b"\r\n", b"\r\n", &("a".repeat(3 * 32) + "\r\n"));
        }
    }

    #[test]
    fn replacing_a_partly_erased_tab_does_not_accumulate_fragments() {
        let mut pair = TextRecordingPair::new(32);
        pair.check_recordings(b"A", b"A", "");
        let edit = b"\x1b[2G\t\x1b[3G\x1b[X";
        let text = b"!![[CHA:2]]!!\t!![[CHA:3]]!!!![[ECH]]!!";
        pair.check_recordings(edit, text, "");
        pair.check_recordings(edit, text, "");
        let quota = pair.display.quota_bytes();
        pair.check_recordings(&edit.repeat(256), &text.repeat(256), "");
        assert_eq!(pair.display.quota_bytes(), quota);
        pair.check_recordings(b"\r\n", b"\r\n", "A       \r\n");
    }

    #[test]
    fn matching_row_text_at_a_receive_boundary_preserves_shifted_pending_cells() {
        let first = b"c\x1b[3G\x1b[P\rZ\ra";
        let second = b"\x1b[3G\x1b[@c";
        let first_text = b"c!![[CHA:3]]!!!![[DCH]]!!\rZ\ra";
        let second_text = b"!![[CHA:3]]!!!![[ICH]]!!c";
        let combined = [first.as_slice(), second].concat();
        for finish in [TextSubmission::LineFeed, TextSubmission::AlternateScreen] {
            for packets in [vec![combined.as_slice()], vec![first.as_slice(), second.as_slice()]] {
                let mut pair = TextRecordingPair::with_height(12, 40);
                pair.projection.set_limit(2_000_000).unwrap();
                pair.display.set_limit(2_000_000).unwrap();
                pair.check_recordings(b"abc", b"abc", "");
                pair.check_recordings(b"\x1b[?1049h\x1b[?1049l", b"!![[SM:?1049]]!!!![[RM:?1049]]!!", "abc");
                let mut text = Vec::new();
                for packet in packets {
                    text.extend(pair.feed(packet, 2, 0, 1));
                    assert!(effects(&pair.display).1.is_empty());
                }
                assert_eq!(text, [first_text.as_slice(), second_text].concat());
                assert_eq!(row_text(&mut pair.display, 0), "abcc");
                finish.check_cursor_capture(&mut pair, "acc");
            }
        }
    }

    #[test]
    fn a_width_round_trip_restores_a_temporarily_archived_cursor_and_grapheme() {
        let expected = "e\u{301}Ycdefghij";
        let alternate = b"\x1b[?1049h\x1b[?1049l";
        for path in TextSubmission::with_resize(2) {
            let mut pair = TextRecordingPair::with_height(10, 2);
            pair.check_recordings(b"abcdefghij", b"abcdefghij", "");
            pair.check_recordings(alternate, b"!![[SM:?1049]]!!!![[RM:?1049]]!!", "abcdefghij");
            pair.check_recordings(b"\re", b"\re", "");
            for width in [3, 10] {
                assert!(pair.resize(width, false).is_empty());
                assert!(pair.resize(width, true).is_empty());
            }
            pair.check_recordings("\u{301}Y".as_bytes(), "\u{301}Y".as_bytes(), "");
            assert_eq!(row_text(&mut pair.display, 0), expected);
            path.check_cursor_capture(&mut pair, "e\u{301}Y");
        }
    }

    #[test]
    fn height_changes_keep_the_grapheme_anchor_while_utf8_is_incomplete() {
        let mut pair = TextRecordingPair::with_height(10, 2);
        assert_eq!(pair.receive(b"abcdefghij\x1bEklm", 2), b"abcdefghij!![[ESC:\"E\"]]!!klm");
        assert_eq!(pair.receive(b"\x1b[?1049h\x1b[?1049l", 2), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
        assert_eq!(pair.receive(b"\x1b[1;1He", 2), b"!![[CUP:1;1]]!!e");
        pair.rows = 1;
        assert!(pair.resize(10, true).is_empty());
        assert!(pair.receive(b"\xcc", 2).is_empty());
        pair.display.snapshot().unwrap();
        assert!(pair.flush().is_empty());
        pair.rows = 2;
        assert!(pair.resize(10, true).is_empty());
        assert_eq!(pair.receive(b"\x81Y", 2), "\u{301}Y".as_bytes());
        pair.check_completed_line(b"\r\n", b"\r\n", "e\u{301}Ycdefghij");
    }

    #[test]
    fn resizing_keeps_the_cursor_on_an_unmaterialized_empty_row() {
        for height_only in [false, true] {
            for path in TextSubmission::with_resize(2) {
                let mut pair = TextRecordingPair::with_height(10, 4);
                pair.check_recordings(b"head\x1b[3;2H", b"head!![[CUP:3;2]]!!", "");
                if height_only {
                    pair.rows = 5;
                    assert!(pair.resize(10, true).is_empty());
                } else {
                    assert!(pair.resize(8, true).is_empty());
                    assert!(pair.resize(10, true).is_empty());
                }
                pair.check_recordings(b"\x1b[6n", b"!![[DSR:6]]!!", "");
                let reply = pair.display.effects();
                assert_eq!(unsafe { slice::from_raw_parts(reply.replies, reply.reply_length as usize) }, b"\x06\x1b[3;2R");
                pair.check_recordings(b"X", b"X", "");
                assert_eq!(row_text(&mut pair.display, 0), "head");
                assert_eq!(row_text(&mut pair.display, 2), " X");
                path.check_cursor_capture(&mut pair, "head\r\nX");
            }
        }
    }

    #[test]
    fn input_while_narrow_keeps_the_correct_archived_anchor() {
        let alternate = b"\x1b[?1049h\x1b[?1049l";
        for (input, input_text, expected, pending) in [
            ("\x1b[2;1r", "!![[CSI:\"2;1r\"]]!!", "eYcdefghij", "eY"),
            ("\x1b[s", "!![[CSI:\"s\"]]!!", "eYcdefghij", "eY"),
            ("\x1b[3g", "!![[TBC:3]]!!", "eYcdefghij", "eY"),
            ("\u{301}", "\u{301}", "e\u{301}Ycdefghij", "e\u{301}Y"),
        ] {
            for path in TextSubmission::with_resize(2) {
                let mut pair = TextRecordingPair::with_height(10, 2);
                pair.check_recordings(b"abcdefghij", b"abcdefghij", "");
                pair.check_recordings(alternate, b"!![[SM:?1049]]!!!![[RM:?1049]]!!", "abcdefghij");
                pair.check_recordings(b"\re", b"\re", "");
                assert!(pair.resize(3, true).is_empty());
                pair.check_recordings(input.as_bytes(), input_text.as_bytes(), "");
                assert!(pair.resize(10, true).is_empty());
                pair.check_recordings(b"Y", b"Y", "");
                assert_eq!(row_text(&mut pair.display, 0), expected);
                path.check_cursor_capture(&mut pair, pending);
            }
        }
    }

    #[test]
    fn a_width_growing_grapheme_can_wrap_from_an_archived_row() {
        let alternate = b"\x1b[?1049h\x1b[?1049l";
        for (position, received, expected) in [("\x1b[3G❤", "!![[CHA:3]]!!❤", "ab❤️Yghij"), ("\x1b[6G❤", "!![[CHA:6]]!!❤", "abcde❤️Yj")] {
            let mut pair = TextRecordingPair::with_height(10, 2);
            assert_eq!(pair.receive(b"abcdefghij", 2), b"abcdefghij");
            assert_eq!(pair.receive(alternate, 2), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
            assert_eq!(pair.receive(position.as_bytes(), 2), received.as_bytes());
            assert!(pair.resize(3, true).is_empty());
            assert_eq!(pair.receive("\u{fe0f}".as_bytes(), 2), "\u{fe0f}".as_bytes());
            assert!(pair.resize(10, true).is_empty());
            pair.check_completed_line(b"Y\r\n", b"Y\r\n", expected);
        }
    }

    #[test]
    fn cursor_round_trips_keep_empty_columns_saved_anchors_and_no_wrap() {
        let alternate = b"\x1b[?1049h\x1b[?1049l";
        for (prefix, prefix_text, before, before_text, between, between_text, cursor, edit, row, pending) in [
            ("head\x1b[3;8H", "head!![[CUP:3;8]]!!", "", "", "", "", (3, 8), "X", "       X", "head\r\nX"),
            ("abcdefghij", "abcdefghij", "\re", "\re", "\x1b[s\x1b[u", "!![[CSI:\"s\"]]!!!![[CSI:\"u\"]]!!",
                (1, 2), "Y", "eYcdefghij", "eY"),
            ("abcdefghij", "abcdefghij", "\x1b[?7l\r\x1b[3Ge", "!![[RM:?7]]!!\r!![[CHA:3]]!!e", "\u{301}", "\u{301}",
                (1, 3), "Y", "abYdefghij", "Y"),
        ] {
            for path in TextSubmission::with_resize(2) {
                let mut pair = TextRecordingPair::with_height(10, if before.is_empty() { 4 } else { 2 });
                pair.check_recordings(prefix.as_bytes(), prefix_text.as_bytes(), "");
                if !before.is_empty() {
                    pair.check_recordings(alternate, b"!![[SM:?1049]]!!!![[RM:?1049]]!!", prefix);
                    pair.check_recordings(before.as_bytes(), before_text.as_bytes(), "");
                }
                assert!(pair.resize(3, true).is_empty());
                pair.check_recordings(between.as_bytes(), between_text.as_bytes(), "");
                assert!(pair.resize(10, true).is_empty());
                pair.check_recordings(b"\x1b[6n", b"!![[DSR:6]]!!", "");
                let reply = pair.display.effects();
                let expected_reply = format!("\x06\x1b[{};{}R", cursor.0, cursor.1);
                assert_eq!(unsafe { slice::from_raw_parts(reply.replies, reply.reply_length as usize) }, expected_reply.as_bytes());
                pair.check_recordings(edit.as_bytes(), edit.as_bytes(), "");
                assert_eq!(row_text(&mut pair.display, cursor.0 - 1), row);
                path.check_cursor_capture(&mut pair, pending);
            }
        }
    }

    #[test]
    fn an_archived_saved_cursor_can_be_restored_after_reflow() {
        let mut pair = TextRecordingPair::with_height(10, 2);
        assert_eq!(pair.receive(b"abcdefghij", 2), b"abcdefghij");
        assert_eq!(pair.receive(b"\x1b[?1049h\x1b[?1049l", 2), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
        assert_eq!(pair.receive(b"\re", 2), b"\re");
        assert!(pair.resize(3, true).is_empty());
        assert_eq!(pair.receive(b"\x1b[s\x1b[2;3H", 2), b"!![[CSI:\"s\"]]!!!![[CUP:2;3]]!!");
        assert!(pair.resize(10, false).is_empty());
        assert!(pair.resize(10, true).is_empty());
        pair.check_completed_line(b"\x1b[uY\r\n", b"!![[CSI:\"u\"]]!!Y\r\n", "eYcdefghij");
    }

    #[test]
    fn reflow_keeps_the_cursor_in_the_unused_tail_of_a_nonempty_row() {
        let mut pair = TextRecordingPair::with_height(10, 4);
        assert_eq!(pair.receive(b"a\x1b[1;8H", 2), b"a!![[CUP:1;8]]!!");
        assert!(pair.resize(3, true).is_empty());
        assert!(pair.resize(10, true).is_empty());
        assert_eq!(pair.receive(b"X\r\n", 2), b"X\r\n");
        assert_eq!(row_text(&mut pair.display, 0), "a      X");
        assert!(pair.flush().is_empty());
        assert!(pair.flush().is_empty());
    }

    #[test]
    fn cursor_save_commands_follow_positions_across_reflow() {
        let alternate = b"\x1b[?1049h\x1b[?1049l";
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            let mut pair = TextRecordingPair::with_height(10, 6);
            assert_eq!(pair.receive(b"abcdefghij", 2), b"abcdefghij");
            assert_eq!(pair.receive(alternate, 2), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
            assert_eq!(pair.receive(b"\x1b[1;6H", 2), b"!![[CUP:1;6]]!!");
            assert_eq!(pair.receive(save, 2), save_text);
            assert!(pair.resize(3, true).is_empty());
            assert_eq!(pair.receive(restore, 2), restore_text);
            assert_eq!(pair.receive(b"X", 2), b"X");
            assert!(pair.resize(10, true).is_empty());
            pair.check_completed_line(b"\r\n", b"\r\n", "abcdeXghij");

            let mut pair = TextRecordingPair::with_height(10, 2);
            assert_eq!(pair.receive(b"abcdefghij", 2), b"abcdefghij");
            assert_eq!(pair.receive(alternate, 2), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
            assert_eq!(pair.receive(b"\re", 2), b"\re");
            assert!(pair.resize(3, true).is_empty());
            assert_eq!(pair.receive(save, 2), save_text);
            assert_eq!(pair.receive(restore, 2), restore_text);
            assert!(pair.resize(10, true).is_empty());
            pair.check_completed_line(b"Y\r\n", b"Y\r\n", "eYcdefghij");
        }
    }

    #[test]
    fn a_saved_position_after_text_survives_a_narrow_right_edge() {
        for auto_wrap in [true, false] {
            let mut pair = TextRecordingPair::with_height(10, 4);
            if !auto_wrap { assert_eq!(pair.receive(b"\x1b[?7l", 2), b"!![[RM:?7]]!!"); }
            assert_eq!(pair.receive(b"abc\x1b[s\r", 2), b"abc!![[CSI:\"s\"]]!!\r");
            assert!(pair.resize(3, true).is_empty());
            assert_eq!(pair.receive(b"\x1b[u", 2), b"!![[CSI:\"u\"]]!!");
            assert!(pair.resize(10, true).is_empty());
            pair.check_completed_line(b"X\r\n", b"X\r\n", "abcX");
        }
    }

    #[test]
    fn saved_screen_positions_stay_on_the_same_row_after_scrolling_and_resizing() {
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            for height_only in [false, true] {
                let mut pair = TextRecordingPair::with_height(10, 3);
                assert_eq!(pair.receive(b"AAA\x1b\x45BBB\x1b\x45CCC", 2), b"AAA!![[ESC:\"E\"]]!!BBB!![[ESC:\"E\"]]!!CCC");
                assert_eq!(pair.receive(b"\x1b[?1049h\x1b[?1049l", 2), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
                assert_eq!(pair.receive(b"\x1b[2;2H", 2), b"!![[CUP:2;2]]!!");
                assert_eq!(pair.receive(save, 2), save_text);
                assert_eq!(pair.receive(b"\x1b[S", 2), b"!![[SU]]!!");
                assert_eq!(pair.receive(restore, 2), restore_text);
                if height_only { pair.rows = 4; }
                assert!(pair.resize(if height_only { 10 } else { 11 }, true).is_empty());
                pair.rows = 3;
                assert!(pair.resize(10, true).is_empty());
                assert_eq!(pair.receive(restore, 2), restore_text);
                pair.check_completed_line(b"X\r\n", b"X\r\n", "CXC");
            }
        }
    }

    #[test]
    fn changing_live_autowrap_does_not_move_a_saved_column() {
        for restore_before_widen in [false, true] {
            let mut pair = TextRecordingPair::with_height(10, 4);
            assert_eq!(pair.receive(b"abc\x1b[s\r", 2), b"abc!![[CSI:\"s\"]]!!\r");
            assert!(pair.resize(3, true).is_empty());
            assert_eq!(pair.receive(b"\x1b[?7l", 2), b"!![[RM:?7]]!!");
            if restore_before_widen {
                assert_eq!(pair.receive(b"\x1b[u", 2), b"!![[CSI:\"u\"]]!!");
            }
            assert!(pair.resize(10, true).is_empty());
            if !restore_before_widen {
                assert_eq!(pair.receive(b"\x1b[u", 2), b"!![[CSI:\"u\"]]!!");
            }
            pair.check_completed_line(b"X\r\n", b"X\r\n", "abcX");
        }
    }

    #[test]
    fn restoring_a_saved_insertion_position_can_wrap_before_widening() {
        for path in TextSubmission::with_resize(2) {
            let mut pair = TextRecordingPair::with_height(10, 4);
            pair.check_recordings(b"abc", b"abc", "");
            pair.check_recordings(b"\x1b[?1049h\x1b[?1049l", b"!![[SM:?1049]]!!!![[RM:?1049]]!!", "abc");
            pair.check_recordings(b"\x1b[s", br#"!![[CSI:"s"]]!!"#, "");
            assert!(pair.resize(3, true).is_empty());
            pair.check_recordings(b"\x1b[uX", br#"!![[CSI:"u"]]!!X"#, "");
            assert!(pair.resize(10, true).is_empty());
            assert_eq!(row_text(&mut pair.display, 0), "abcX");
            path.check_cursor_capture(&mut pair, "X");
        }
    }

    #[test]
    fn clearing_scrollback_preserves_a_surviving_cursor_past_the_right_edge() {
        for prefix in [&b""[..], &b"old\x1b\x45"[..]] {
            let mut pair = TextRecordingPair::with_height(10, 2);
            let prefix_text: &[u8] = if prefix.is_empty() { b"" } else { br#"old!![[ESC:"E"]]!!"# };
            assert_eq!(pair.receive(prefix, 2), prefix_text);
            assert_eq!(pair.receive(b"a\x1b\x45b", 2), b"a!![[ESC:\"E\"]]!!b");
            assert_eq!(pair.receive(b"\x1b[?1049h\x1b[?1049l", 2), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
            assert_eq!(pair.receive(b"\x1b[2;8H", 2), b"!![[CUP:2;8]]!!");
            assert!(pair.resize(3, true).is_empty());
            assert!(pair.receive(b"\x1b[3", 2).is_empty());
            assert_eq!(pair.receive(b"J", 2), b"!![[ED:3]]!!");
            assert_eq!(pair.display.snapshot().unwrap().screen_start, 0);
            assert!(pair.resize(10, true).is_empty());
            pair.check_completed_line(b"X\r\n", b"X\r\n", "b      X");
        }
    }

    #[test]
    fn a_restored_cursor_without_its_archived_row_stays_visible_when_height_grows() {
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            let mut pair = TextRecordingPair::with_height(8, 6);
            assert_eq!(pair.receive(b"a\r\nb\r\nc\r\nd\r\ne\r\ntail\x1b[3;1H", 2),
                b"a\r\nb\r\nc\r\nd\r\ne\r\ntail!![[CUP:3;1]]!!");
            assert_eq!(pair.receive(save, 2), save_text);
            pair.rows = 2;
            assert!(pair.resize(8, true).is_empty());
            assert_eq!(pair.receive(&[b"\x1b[3J".as_slice(), restore].concat(), 2),
                [b"!![[ED:3]]!!".as_slice(), restore_text].concat());
            pair.rows = 3;
            assert!(pair.resize(8, true).is_empty());
            pair.check_completed_line(b"Z\r\n", b"Z\r\n", "Zail");
        }
    }

    #[test]
    fn cursor_restore_distinguishes_an_unwritten_row_from_a_discarded_archive_anchor() {
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            let mut pair = TextRecordingPair::with_height(8, 6);
            assert_eq!(pair.receive(b"x\r\ny\x1b[5;3H", 2), b"x\r\ny!![[CUP:5;3]]!!");
            assert_eq!(pair.receive(&[save, b"\x1b[H"].concat(), 2), [save_text, b"!![[CUP]]!!"].concat());
            pair.rows = 2;
            assert!(pair.resize(8, true).is_empty());
            pair.rows = 6;
            assert!(pair.resize(8, true).is_empty());
            assert_eq!(pair.receive(restore, 2), restore_text);
            pair.check_completed_line(b"Z\r\n", b"Z\r\n", "  Z");

            let mut pair = TextRecordingPair::with_height(8, 6);
            assert_eq!(pair.receive(b"x\r\ny\x1b[5;7H", 2), b"x\r\ny!![[CUP:5;7]]!!");
            assert_eq!(pair.receive(save, 2), save_text);
            pair.rows = 2;
            assert!(pair.resize(4, true).is_empty());
            assert_eq!(pair.receive(restore, 2), restore_text);
            pair.rows = 6;
            assert!(pair.resize(8, true).is_empty());
            pair.check_completed_line(b"Z\r\n", b"Z\r\n", "      Z");

            let mut pair = TextRecordingPair::with_height(8, 6);
            assert_eq!(pair.receive(b"a\r\nb\r\nc\r\nd\r\ne\r\ntail\x1b[3;7H", 2),
                b"a\r\nb\r\nc\r\nd\r\ne\r\ntail!![[CUP:3;7]]!!");
            assert_eq!(pair.receive(save, 2), save_text);
            pair.rows = 2;
            assert!(pair.resize(4, true).is_empty());
            assert_eq!(pair.receive(&[b"\x1b[3J".as_slice(), restore].concat(), 2),
                [b"!![[ED:3]]!!".as_slice(), restore_text].concat());
            pair.rows = 3;
            assert!(pair.resize(8, true).is_empty());
            pair.check_completed_line(b"Z\r\n", b"Z\r\n", "taiZ");
        }
    }

    #[test]
    fn saving_below_the_viewport_preserves_the_visible_column_in_preflight() {
        let line = format!("Y{}", "\u{301}".repeat(32)).repeat(8);
        let input = [line.as_bytes(), b"\r\ny\x1b[9;3H"].concat();
        for packets in [
            vec![b"\x1b[s\x1b[uZ\r\n".as_slice()],
            vec![b"\x1b[s".as_slice(), b"\x1b[uZ\r\n".as_slice()],
        ] {
            let mut pair = TextRecordingPair::with_height(8, 10);
            pair.display.begin_recording(1, 1).unwrap();
            assert_eq!(pair.feed(&input, 2, 0, 1), [line.as_bytes(), b"\r\ny!![[CUP:9;3]]!!"].concat());
            pair.rows = 2;
            assert!(pair.resize(8, true).is_empty());
            // Match the equal-length direct address on this test build,
            // which also accounts for the test-only history counters.
            let limit = pair.display.preflight(0, 0, b"\x1b[2;3HZ\r\n", 1).unwrap();
            pair.display.set_limit(limit).unwrap();
            let mut text = Vec::new();
            for packet in packets {
                let required = pair.display.preflight(0, 0, packet, 1).unwrap();
                assert!(required <= limit, "packet {packet:?} needs {required} bytes, limit {limit}");
                text.extend(pair.feed(packet, 2, 0, 1));
            }
            assert_eq!(text, b"!![[CSI:\"s\"]]!!!![[CSI:\"u\"]]!!Z\r\n");
            assert_eq!(effects(&pair.display).1, utf16le("y Z\r\n"));
            assert_eq!(row_text(&mut pair.display, 1), "y Z");
        }
    }

    #[test]
    fn restoring_in_origin_mode_respects_the_current_margins() {
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            for (position, position_text, margins, margins_text, reply) in [
                (b"\x1b[1;1H".as_slice(), b"!![[CUP:1;1]]!!".as_slice(), b"\x1b[3;4r".as_slice(), br#"!![[CSI:"3;4r"]]!!"#.as_slice(), b"\x06\x1b[1;1R\x07\x1b[?1;1R".as_slice()),
                (b"\x1b[4;1H", b"!![[CUP:4;1]]!!", b"\x1b[2;3r", br#"!![[CSI:"2;3r"]]!!"#, b"\x06\x1b[2;1R\x07\x1b[?2;1R"),
            ] {
                let mut pair = TextRecordingPair::with_height(8, 6);
                let initial = b"aa\r\nbb\r\ncc\r\ndd\r\nee\r\n";
                let input = [initial.as_slice(), b"ff\x1b[3;6r\x1b[?6h", position, save].concat();
                assert_eq!(pair.receive(&input, 2),
                    [initial.as_slice(), br#"ff!![[CSI:"3;6r"]]!!!![[SM:?6]]!!"#, position_text, save_text].concat());
                pair.rows = 4;
                assert!(pair.resize(8, true).is_empty());
                let input = [margins, restore, b"\x1b[6n\x1b[?6nZ\r\n"].concat();
                assert_eq!(pair.receive(&input, 2),
                    [margins_text, restore_text, b"!![[DSR:6]]!!!![[DSR:?6]]!!Z\r\n"].concat());
                let effects = pair.display.effects();
                assert_eq!(unsafe { std::slice::from_raw_parts(effects.replies, effects.reply_length as usize) }, reply);
                let previous = pair.display.snapshot().unwrap().cursor_row - 1;
                assert_eq!(row_text(&mut pair.display, previous as usize), "Ze");
            }
        }
    }

    #[test]
    fn resaving_a_clipped_origin_cursor_uses_its_retained_row_in_preflight() {
        let save = b"\x1b[s";
        let rest = b"\x1b[3;4r\x1b[u\x1bMZ\r\n";
        let grouped = [save.as_slice(), rest].concat();
        for packets in [vec![grouped.as_slice()], vec![save.as_slice(), rest]] {
            let mut pair = TextRecordingPair::with_height(8, 6);
            pair.display.begin_recording(1, 1).unwrap();
            assert_eq!(pair.feed(b"a\r\nb\r\nc\r\nd\x1b[?6h\x1b[5;1H\x1b7", 2, 0, 1), b"a\r\nb\r\nc\r\nd!![[SM:?6]]!!!![[CUP:5;1]]!!!![[ESC:\"7\"]]!!");
            pair.rows = 4;
            assert!(pair.resize(8, true).is_empty());
            assert_eq!(pair.feed(b"\x1b[1;2r\x1b8", 2, 0, 1), br#"!![[CSI:"1;2r"]]!!!![[ESC:"8"]]!!"#);
            let direct = b"\x1b[s\x1b[3;4r\x1b[B\x1bMZ\r\n";
            let limit = pair.display.preflight(0, 0, direct, 1).unwrap();
            pair.display.set_limit(limit).unwrap();
            let mut text = Vec::new();
            for packet in packets {
                let required = pair.display.preflight(0, 0, packet, 1).unwrap();
                assert!(required <= limit, "packet needs {required} bytes, limit {limit}");
                text.extend(pair.feed(packet, 2, 0, 1));
            }
            assert_eq!(text, b"!![[CSI:\"s\"]]!!!![[CSI:\"3;4r\"]]!!!![[CSI:\"u\"]]!!!![[ESC:\"M\"]]!!Z\r\n");
            assert_eq!(effects(&pair.display).1, utf16le("Z\r\nd\r\n"));
        }
    }

    #[test]
    fn changing_alternate_wrap_mode_preserves_the_parked_normal_wrap() {
        let mut pair = TextRecordingPair::with_height(10, 4);
        assert_eq!(pair.receive(b"abcdefghij", 2), b"abcdefghij");
        assert_eq!(pair.receive(b"\x1b[?1049h", 2), b"!![[SM:?1049]]!!");
        assert_eq!(pair.receive(b"\x1b[?7l", 2), b"!![[RM:?7]]!!");
        assert!(pair.resize(5, true).is_empty());
        assert_eq!(pair.receive(b"\x1b[?1049l", 2), b"!![[RM:?1049]]!!");
        pair.check_completed_line(b"X\r\n", b"X\r\n", "X");
        assert_eq!(row_text(&mut pair.display, 1), "fghij");
    }

    #[test]
    fn csi_edit_targets_and_requested_counts_survive_batch_boundaries() {
        let mut terminal = Model::new(12, 2, 10, 1);
        terminal.feed(0, b"old\r\nfirst\r\nsecond", 1).unwrap();
        terminal.feed(0, b"\x1b[2", 1).unwrap();
        terminal.admit(0, 0, b"J", 1).unwrap();
        terminal.feed(0, b"J", 1).unwrap();
        assert_eq!(row_text(&mut terminal, 0), "old");
        assert_eq!(row_text(&mut terminal, 1), "");
        assert_eq!(row_text(&mut terminal, 2), "");
        terminal.feed(0, b"\rkeep\x1b[3", 1).unwrap();
        let before = terminal.snapshot().unwrap();
        terminal.admit(0, 0, b"J", 1).unwrap();
        terminal.feed(0, b"J", 1).unwrap();
        let after = terminal.snapshot().unwrap();
        assert_eq!(after.screen_start, 0);
        assert_eq!(after.cursor_row, before.cursor_row - before.screen_start as i32);
        assert_eq!(after.cursor_column, before.cursor_column);
        assert_eq!(row_text(&mut terminal, 1), "keep");

        terminal.feed(0, b"\x1b[1;1Htop\x1b[2;1H", 1).unwrap();
        terminal.admit(0, 0, b"\x1b[3L", 1).unwrap();
        terminal.feed(0, b"\x1b[3L", 1).unwrap();
        assert!(effects(&terminal).1.is_empty());
        assert_eq!(row_text(&mut terminal, 0), "top");
        assert_eq!(row_text(&mut terminal, 1), "");

        let replies = terminal.effects().reply_length;
        assert_eq!(terminal.admit(0, 0, b"prefix\x1b[6n\x1b[3J", 1 | (128 << 8)), Err(4));
        assert_eq!(terminal.effects().reply_length, replies);
        assert!(effects(&terminal).1.is_empty());
        assert_eq!(row_text(&mut terminal, 1), "");
    }

    #[cfg(windows)]
    fn receive_through_abi(model: &mut Model, source: u32, payload: &[u8], flags: u32) -> (i32, Effects, Effects) {
        let mut display = std::mem::MaybeUninit::uninit();
        let mut text = std::mem::MaybeUninit::uninit();
        let status = unsafe {
            tc_feed(model as *mut Model as *mut c_void, ptr::null_mut(), 0, source,
                payload.as_ptr(), payload.len() as u32, flags, display.as_mut_ptr(), text.as_mut_ptr())
        };
        unsafe { (status, display.assume_init(), text.assume_init()) }
    }

    #[cfg(windows)]
    #[test]
    fn windows_stateless_icu_opens_once_per_walk_and_releases_between_batches() {
        use crate::legacy_receive::OPEN_ATTEMPTS;
        for (page, bytes, expected) in [
            (51932, &b"\xa4\xa2\xa4\xa4"[..], "あい"),
            (28600, &b"\xa1\xa2"[..], "ĄĒ"),
            (28601, &b"\xa1\xa2"[..], "กข"),
            (28604, &b"\xa1\xa2"[..], "Ḃḃ"),
        ] {
            let mut model = Model::new(16, 4, 100, 1);
            model.use_legacy_decoder(page, false).unwrap();
            OPEN_ATTEMPTS.with(|count| count.set(0));
            model.preflight(0, 0, bytes, 0).unwrap();
            assert_eq!(OPEN_ATTEMPTS.with(|count| count.get()), 1);
            assert_eq!(receive_through_abi(&mut model, 0, bytes, 0).0, 0);
            assert_eq!(OPEN_ATTEMPTS.with(|count| count.get()), 2);
            assert_eq!(row_text(&mut model, 0), expected);
            assert_eq!(receive_through_abi(&mut model, 0, bytes, 0).0, 0);
            assert_eq!(OPEN_ATTEMPTS.with(|count| count.get()), 4);
            assert_eq!(row_text(&mut model, 0), expected.repeat(2));
        }
    }

    #[cfg(windows)]
    #[test]
    fn icu_receive_partials_keep_their_source_and_recording_interval() {
        let mut euc = Model::new(16, 4, 100, 1);
        euc.use_legacy_decoder(51932, false).unwrap();
        euc.begin_recording(1, 7).unwrap();
        assert_eq!(receive_through_abi(&mut euc, 0, b"\xa4", 1).0, 0);
        assert!(effects(&euc).1.is_empty());
        euc.cutoff_recording(1, 8, true).unwrap();
        euc.begin_recording(1, 9).unwrap();
        assert_eq!(receive_through_abi(&mut euc, 1, b"X", 1).0, 0);
        assert!(effects(&euc).1.is_empty());
        assert_eq!(receive_through_abi(&mut euc, 0, b"\xa2", 1).0, 0);
        assert_eq!(row_text(&mut euc, 0), "Xあ");
        assert!(effects(&euc).1.is_empty());
        euc.cutoff_recording(1, 10, false).unwrap();
        assert_eq!(effects(&euc).1, utf16le("Xあ"));

        let mut jis = Model::new(16, 4, 100, 1);
        jis.use_legacy_decoder(50220, true).unwrap();
        assert_eq!(receive_through_abi(&mut jis, 0, b"\x1b$B$", 0).0, 0);
        assert_eq!(receive_through_abi(&mut jis, 1, b"X", 0).0, 0);
        let rejected = receive_through_abi(&mut jis, 0, b"\x22\x1b[6n", 128 << 8);
        assert_eq!(rejected.0, 4);
        assert_eq!(rejected.1.reply_length, 0);
        assert_eq!(row_text(&mut jis, 0), "X");
        assert_eq!(receive_through_abi(&mut jis, 0, b"\x22$\x24", 0).0, 0);
        assert_eq!(row_text(&mut jis, 0), "Xあい");
        assert_eq!(jis.effects().reply_length, 0);
    }

    #[cfg(windows)]
    #[test]
    fn icu_eof_initialization_failure_reports_its_original_status() {
        use crate::legacy_receive::ICU_RECEIVE_INITIALIZATION;
        use crate::model::{EofConverterWalk, FAIL_EOF_CONVERTER_WALK};
        for (walk, retained, can_estimate_next) in [
            (EofConverterWalk::Estimate(0), "ready", true),
            (EofConverterWalk::Estimate(1), "ready", true),
            (EofConverterWalk::Execute(0), "ready", false),
            (EofConverterWalk::Execute(1), "ready�", false),
        ] {
            let mut terminal = Model::new(16, 2, 100, 1);
            terminal.use_legacy_decoder(50220, false).unwrap();
            terminal.feed(0, b"ready\x1b$B$", 1).unwrap();
            FAIL_EOF_CONVERTER_WALK.with(|failure| failure.set(Some(walk)));
            let mut out = std::mem::MaybeUninit::uninit();
            let mut text_out = std::mem::MaybeUninit::uninit();
            let status = unsafe { tc_complete(&mut terminal as *mut Model as *mut c_void, ptr::null_mut(), 0, 1, 0,
                out.as_mut_ptr(), text_out.as_mut_ptr()) };
            assert_eq!(status, ICU_RECEIVE_INITIALIZATION, "{walk:?}");
            assert!(FAIL_EOF_CONVERTER_WALK.with(|failure| failure.get().is_none()));
            assert_eq!(unsafe { out.assume_init_ref().terminal_length }, 0);
            assert_eq!(row_text(&mut terminal, 0), retained);
            assert_eq!(terminal.preflight(1, 0, &[], 1).is_ok(), can_estimate_next);
        }
    }

    #[cfg(windows)]
    #[test]
    fn icu_initialization_failure_is_distinct_in_estimate_and_execute() {
        use crate::legacy_receive::{FAIL_ON_OPEN, ICU_RECEIVE_INITIALIZATION, OPEN_ATTEMPTS};
        let mut working = Model::new(16, 4, 100, 1);
        working.use_legacy_decoder(51932, false).unwrap();
        assert_eq!(receive_through_abi(&mut working, 0, b"\x8f\xa1\n", 1).0, 0);
        assert_eq!(effects(&working).1, utf16le("�\n"));
        assert_eq!(receive_through_abi(&mut working, 0, b"\xa4\xa2", 1).0, 0);
        assert!(row_text(&mut working, 1).contains('あ'));

        let mut failing = Model::new(16, 4, 100, 1);
        failing.use_legacy_decoder(51932, false).unwrap();
        assert_eq!(receive_through_abi(&mut failing, 0, b"ready", 1).0, 0);
        let before = failing.snapshot().unwrap();
        let rejected = b"\r\n\x1b[6n\xa4\xa2Z";
        OPEN_ATTEMPTS.with(|count| count.set(0));
        FAIL_ON_OPEN.with(|failure| failure.set(Some(1)));
        let (status, display, text) = receive_through_abi(&mut failing, 0, rejected, 1);
        assert_eq!(status, ICU_RECEIVE_INITIALIZATION);
        assert_eq!((display.terminal_length, display.reply_length, text.text_length), (0, 0, 0));
        let after = failing.snapshot().unwrap();
        assert_eq!((after.cursor_row, after.cursor_column), (before.cursor_row, before.cursor_column));
        assert_eq!(row_text(&mut failing, 0), "ready");

        FAIL_ON_OPEN.with(|failure| failure.set(Some(3)));
        failing.preflight(0, 0, rejected, 1).unwrap();
        let (status, display, text) = receive_through_abi(&mut failing, 0, rejected, 1);
        FAIL_ON_OPEN.with(|failure| failure.set(None));
        assert_eq!(status, ICU_RECEIVE_INITIALIZATION);
        assert_eq!((display.terminal_length, display.reply_length, text.text_length), (0, 0, 0));
        assert_eq!(failing.snapshot().unwrap().cursor_row, before.cursor_row + 1);
        assert_eq!(row_text(&mut failing, 0), "ready");
        assert_eq!(row_text(&mut failing, 1), "");
        assert_ne!(receive_through_abi(&mut failing, 0, b"\xa4\xa2Z", 1).0, 0);
        assert_eq!(receive_through_abi(&mut working, 0, b"\xa4\xa4", 1).0, 0);
        assert!(row_text(&mut working, 1).contains("あい"));
    }
    #[test]
    fn abi() {
        assert_eq!(size_of::<CellView>(), 32);
        assert_eq!(size_of::<RowView>(), 88);
        assert_eq!(size_of::<SnapshotView>(), 48);
        assert_eq!(size_of::<Effects>(), 72);
        assert_eq!(size_of::<ScreenState>(), 48);
        assert_eq!(size_of::<ScreenRowView>(), 56);
        assert_eq!(size_of::<TextPosition>(), 12);
        assert_eq!(size_of::<input::MouseInput>(), 28);
        assert_eq!(size_of::<HistoryRange>(), 88);
        assert_eq!(size_of::<HistoryFragmentView>(), 40);
        assert_eq!(size_of::<HistoryPageView>(), 200);
        assert_eq!(size_of::<HistoryMatchView>(), 120);
        assert_eq!(size_of::<HistorySearchPageView>(), 344);
        assert_eq!(size_of::<Stats>(), 56);
    }
    #[test]
    fn overwrite_preserves_tail_and_logs_final_text() {
        let mut pair = TextRecordingPair::with_height(120, 40);
        let progress = b"progress 10%\rprogress 100%\r\n";
        assert_eq!(pair.feed(progress, 2, 0, 1), progress);
        assert_eq!(effects(&pair.display).1, utf16le("progress 100%\r\n"));
        assert_eq!(row_text(&mut pair.display, 0), "progress 100%");

        let overwrite = b"abcdef\rXY\n";
        assert_eq!(pair.feed(overwrite, 2, 0, 1), overwrite);
        assert_eq!(effects(&pair.display).1, utf16le("XYcdef\n"));
        assert_eq!(row_text(&mut pair.display, 1), "XYcdef");
    }
    #[test]
    fn tabs_sgr_unicode_and_fragmentation() {
        let mut pair = TextRecordingPair::with_height(120, 40);
        let input = "A\t界e\u{301}😀\x1b[31m!\x1b[0m\r\n";
        let mut text = Vec::new();
        for byte in input.bytes() {
            text.extend(pair.feed(&[byte], 2, 0, 1));
            let expected = if byte == b'\n' { utf16le("A\t界e\u{301}😀!\r\n") } else { Vec::new() };
            assert_eq!(effects(&pair.display).1, expected);
        }
        assert_eq!(text, "A\t界e\u{301}😀!![[SGR:31]]!!!!![[SGR:0]]!!\r\n".as_bytes());
        assert_eq!(row_text(&mut pair.display, 0), "A       界e\u{301}😀!");
    }
    #[test]
    fn independent_decoders_and_truncated_tail() {
        let mut t = Model::new(120, 40, 5000, 1);
        t.feed(0, &[0xe7], 1).unwrap();
        assert!(effects(&t).1.is_empty());
        t.feed(1, b"x", 1).unwrap();
        assert!(effects(&t).1.is_empty());
        t.feed(0, &[0x95, 0x8c], 1).unwrap();
        assert!(effects(&t).1.is_empty());
        t.feed(0, &[0xe2, 0x82], 1).unwrap();
        t.complete(1).unwrap();
        assert!(effects(&t).1.is_empty());
        t.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(effects(&t).1, utf16le("x界�"));
    }
    #[test]
    fn interleaved_repeat_control_strings_and_cursor_style() {
        let mut terminal = Model::new(24, 4, 100, 1);
        terminal.feed(0, "e\u{301}".as_bytes(), 1).unwrap();
        terminal.feed(1, "界".as_bytes(), 1).unwrap();
        let operation = b"\x1b[2b\x1bPdiscard\x07also discard\x1b\\\x1b[\x076 q\x07";
        terminal.preflight(0, 0, operation, 1).unwrap();
        terminal.feed(0, operation, 1).unwrap();
        assert!(effects(&terminal).1.is_empty());
        assert_eq!(terminal.effects().reserved0 >> 8, 2);
        let snapshot = terminal.snapshot().unwrap();
        assert_eq!(snapshot.cursor_shape, 2);
        assert_eq!(snapshot.flags & 2, 0);
        assert_eq!(row_text(&mut terminal, 0), "e\u{301}界e\u{301}e\u{301}");
        terminal.feed(1, b"\x1b[1b", 1).unwrap();
        assert_eq!(row_text(&mut terminal, 0), "e\u{301}界e\u{301}e\u{301}界");
        terminal.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(effects(&terminal).1, utf16le("e\u{301}界e\u{301}e\u{301}界"));
    }

    #[test]
    fn retention_wrap_and_repeat_flush() {
        let mut t = Model::new(8, 4, 100, 1);
        for _ in 0..160 {
            t.feed(0, b"abcdefghijkl\r\n", 2).unwrap();
        }
        let snap = t.snapshot().unwrap();
        assert_eq!(snap.row_count, 100);
        assert!(snap.screen_start > 0);
        t.flush(2).unwrap();
        t.flush(2).unwrap();
        assert!(effects(&t).0.is_empty());
    }
    #[test]
    fn alternate_screen_keeps_normal_output_and_records_its_own_text() {
        let mut t = Model::new(120, 40, 5000, 1);
        let input = b"normal\x1b[?1049hALT\r\n\x1b[?1049h!\x1b[?1049l";
        t.preflight(0, 0, input, 3).unwrap();
        t.feed(0, input, 3).unwrap();
        assert_eq!(effects(&t).0, b"normalALT\r\n!");
        assert_eq!(row_text(&mut t, 0), "normal");
        t.feed(0, b"\x1b[?47h", 3).unwrap();
        assert_eq!(t.snapshot().unwrap().flags & 4, 4);
        assert_eq!(row_text(&mut t, 0), "ALT");
        t.feed(0, b"\x1b[?1047l\x1b[?47h", 3).unwrap();
        assert_eq!(t.snapshot().unwrap().row_count, 0);
        t.resize(100, 40).unwrap();
        t.feed(0, b"\x1b[?47l", 3).unwrap();
        assert_eq!(row_text(&mut t, 0), "normal");
    }
    #[test]
    fn disabling_autowrap_cancels_pending_wrap() {
        let mut t = Model::new(4, 4, 100, 1);
        t.feed(0, b"abcd\x1b[?7lX", 3).unwrap();
        assert_eq!(row_text(&mut t, 0), "abcX");
        assert_eq!(t.snapshot().unwrap().row_count, 1);
    }
    #[test]
    fn edited_snapshot_preserves_prior_recording_and_independent_sources() {
        let mut pair = TextRecordingPair::with_height(16, 4);
        assert_eq!(pair.display.snapshot().unwrap().row_count, 0);
        assert_eq!(pair.feed(b"A\r\n", 2, 0, 1), b"A\r\n");
        let first_body = effects(&pair.display).1;
        assert_eq!(pair.feed(b"\x1b[1;1HB", 2, 0, 1), b"!![[CUP:1;1]]!!B");
        assert_eq!(row_text(&mut pair.display, 0), "B");
        assert_eq!(first_body, utf16le("A\r\n"));
        assert!(effects(&pair.display).1.is_empty());

        assert!(pair.feed(&[0xe7], 2, 0, 1).is_empty());
        assert_eq!(pair.feed(b"\x1b[3", 2, 1, 1), b"!![[FRG:hex=E7]]!!");
        assert_eq!(pair.feed(&[0x95, 0x8c], 2, 0, 1), b"!![[FRG:hex=1B5B33]]!!!![[FRG:hex=958C]]!!");
        assert_eq!(pair.feed(b"1m", 2, 1, 1), b"!![[FRG:hex=316D]]!!");
        assert_eq!(pair.feed(b"\x1b[1b", 2, 0, 1), b"!![[REP:1]]!!");
        assert_eq!(row_text(&mut pair.display, 0), "B界界");
        pair.display.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(effects(&pair.display).1, utf16le("B界界"));
    }
    #[test]
    fn unsupported_preflight_and_admission_leave_native_state_unchanged() {
        let mut t = Model::new(16, 4, 100, 1);
        t.feed(0, b"ABC", 3).unwrap();
        let before = t.stats();
        assert_eq!(
            t.preflight(0, 0, b"accepted-prefix\x1b[6n", 3 | 128 << 8),
            Err(4)
        );
        assert_eq!(t.stats().feed_bytes, before.feed_bytes);
        assert_eq!(row_text(&mut t, 0), "ABC");
        let required = t.preflight(0, 0, b"D", 3).unwrap();
        t.set_limit(t.quota_bytes()).unwrap();
        assert_eq!(t.admit(0, 0, b"D", 3), Err(2));
        assert_eq!(row_text(&mut t, 0), "ABC");
        t.set_limit(required.max(t.quota_bytes())).unwrap();
        t.admit(0, 0, b"D", 3).unwrap();
        t.feed(0, b"D", 3).unwrap();
        assert_eq!(row_text(&mut t, 0), "ABCD");
    }
    #[test]
    fn preflight_rejects_oversized_csi_before_any_prefix_mutation() {
        let mut t = Model::new(16, 4, 100, 1);
        t.feed(0, b"before", 1).unwrap();
        let mut input = b"after\x1b[".to_vec();
        input.extend_from_slice(&vec![b';'; 40]);
        input.push(b'm');
        assert_eq!(t.preflight(0, 0, &input, 1), Err(2));
        assert_eq!(row_text(&mut t, 0), "before");
    }
    #[test]
    fn preflight_and_receive_retain_only_the_first_256_scalars() {
        let mut t = Model::new(16, 4, 100, 1);
        let cluster = format!("a{}", "\u{301}".repeat(255));
        t.feed(0, cluster.as_bytes(), 3).unwrap();
        let before = t.stats().feed_bytes;
        let tail = "\u{301}b";
        assert!(t.preflight(0, 0, tail.as_bytes(), 3).is_ok());
        assert_eq!(t.stats().feed_bytes, before);
        assert_eq!(row_text(&mut t, 0), cluster);
        t.feed(0, tail.as_bytes(), 3).unwrap();
        assert_eq!(row_text(&mut t, 0), format!("{}b", cluster));
    }
    #[test]
    fn preflight_rejects_fragmented_escape_overflow_without_consuming_it() {
        let mut t = Model::new(16, 4, 100, 1);
        t.feed(0, b"before\x1b[", 1).unwrap();
        t.feed(0, &vec![b'0'; 4096], 1).unwrap();
        assert_eq!(t.preflight(0, 0, b"0m", 1), Err(2));
        assert_eq!(row_text(&mut t, 0), "before");
        t.feed(0, b"\x18after", 1).unwrap();
        assert_eq!(row_text(&mut t, 0), "beforeafter");
        assert!(effects(&t).1.is_empty());
        t.cutoff_recording(1, 2, false).unwrap();
        assert_eq!(effects(&t).1, utf16le("beforeafter"));
    }
    #[test]
    fn oversized_text_effect_refuses_recording_and_preserves_terminal_effects() {
        let mut t = Model::new(120, 40, 5000, 1);
        let payload = [b'x'; 1024];
        for _ in 0..384 {
            t.feed(0, &payload, 2).unwrap();
        }
        let batch = b"\n\x1b[6n";
        t.preflight(0, 0, batch, 2).unwrap();
        t.feed(0, batch, 2).unwrap();
        assert_eq!(t.effects().recording_refused, 1);
        assert_eq!(t.effects().text_length, 0);
        assert_ne!(t.effects().reply_length, 0);
        assert!(t.snapshot().unwrap().row_count > 1000);
    }
    #[test]
    fn submitted_tab_history_has_no_effect_and_revisit_keeps_exact_text() {
        let mut t = Model::new(120, 40, 5000, 1);
        for _ in 0..3000 {
            t.feed(0, b"A\tB\r\n", 2).unwrap();
        }
        t.preflight(0, 0, b"next\r\n", 2).unwrap();
        t.preflight(2, 0, &[], 2).unwrap();
        t.flush(2).unwrap();
        assert!(effects(&t).0.is_empty());

        let mut t = Model::new(32, 4, 100, 1);
        t.feed(0, b"A\tB\r\n", 2).unwrap();
        t.feed(0, b"ZZ", 2).unwrap();
        t.flush(2).unwrap();
        assert_eq!(effects(&t).0, b"ZZ");
        t.feed(0, b"\x1b[1;1H\n", 2).unwrap();
        assert!(effects(&t).0.is_empty());
        t.feed(0, b"\x1b[1;10H\t\r\n", 2).unwrap();
        assert_eq!(effects(&t).0, b"A       B       \r\n");
    }
    #[test]
    fn shell_title_and_bracketed_paste_remain_native_when_fragmented() {
        let mut pair = TextRecordingPair::with_height(120, 40);
        let input = "\x1b]0;作業中\x07\x1b[?2004huser$ echo ok\r\n";
        let mut text = Vec::new();
        for byte in input.bytes() {
            text.extend(pair.feed(&[byte], 2, 0, 1));
            let expected = if byte == b'\n' { utf16le("user$ echo ok\r\n") } else { Vec::new() };
            assert_eq!(effects(&pair.display).1, expected);
        }
        assert_eq!(text, "!![[OSC:0,\"作業中\",end=BEL]]!!!![[SM:?2004]]!!user$ echo ok\r\n".as_bytes());
        assert_eq!(pair.display.effects().reserved0 & 16, 16);
        assert_eq!(pair.feed(b"\x1b[?2004l", 2, 0, 1), b"!![[RM:?2004]]!!");
        assert_eq!(pair.display.effects().reserved0 & 16, 0);
    }
    #[test]
    fn osc_escape_reprocesses_csi_and_resumes_after_terminator() {
        let mut pair = TextRecordingPair::with_height(32, 4);
        let input = "A\x1b]0;界\r\n\x1b[31mB";
        assert_eq!(pair.feed(input.as_bytes(), 2, 0, 1),
            b"A!![[FRG:hex=1B5D303BE7958C0D0A]]!!!![[SGR:31]]!!B");
        assert!(effects(&pair.display).1.is_empty());
        assert_eq!(row_text(&mut pair.display, 0), "AB");
        assert!(pair.feed("\x1b]0;界\x1b".as_bytes(), 2, 0, 1).is_empty());
        assert_eq!(pair.display.preflight(0, 0, b"[6n", 1 | 128 << 8), Err(4));
        assert_eq!(pair.feed(b"\\C\r\n", 2, 0, 1), "!![[OSC:0,\"界\",end=ST]]!!C\r\n".as_bytes());
        assert_eq!(effects(&pair.display).1, utf16le("ABC\r\n"));
    }
    #[test]
    fn osc_size_limit_recovers_without_consuming_overflow() {
        let mut t = Model::new(32, 4, 100, 1);
        t.feed(0, b"before\x1b]", 0).unwrap();
        t.feed(0, &vec![b'x'; 1024 * 1024], 0).unwrap();
        assert_eq!(t.preflight(0, 0, b"x", 0), Err(2));
        assert_eq!(row_text(&mut t, 0), "before");
        t.preflight(0, 0, b"\x18after", 0).unwrap();
        t.feed(0, b"\x18after", 0).unwrap();
        assert_eq!(row_text(&mut t, 0), "beforeafter");
    }
    #[test]
    fn history_keeps_logical_offsets_after_retirement() {
        let mut t = Model::new(4, 1, 100, 1);
        let text = "e\u{301}ABC".repeat(130);
        t.feed(0, text.as_bytes(), 0).unwrap();
        assert_eq!(t.prepare_history([101, 103], true).unwrap(), 100);
        let first = t.history_row_view(0).unwrap();
        assert!(first.offset > 0);
        assert!(first.cluster_offset > 0);
        assert_eq!(first.offset * 4, first.cluster_offset * 5);
        let retained = unsafe { slice::from_raw_parts(first.text, first.length as usize) };
        assert_eq!(String::from_utf16(retained).unwrap(), "e\u{301}ABC");
    }

    #[test]
    fn independent_models_have_disjoint_negative_row_ids() {
        let mut first = Model::new(16, 4, 100, 1);
        let mut second = Model::new(16, 4, 100, 1);
        first.feed(0, b"ABC", 0).unwrap();
        second.feed(0, b"ABC", 0).unwrap();
        let a = first.snapshot().unwrap();
        let b = second.snapshot().unwrap();
        unsafe {
            assert!((*a.rows).id < 0);
            assert!((*b.rows).id < 0);
            assert_ne!((*a.rows).id, (*b.rows).id);
            assert_ne!((*a.rows).logical_id, (*b.rows).logical_id);
        }
    }
    #[test]
    fn text_log_position_wraps_when_vs15_shrinks_a_cluster() {
        let mut pair = TextRecordingPair::with_height(16, 4);
        let input = "AAAAAA\u{2764}\u{fe0f}\u{fe0e}\tZ\r\n";
        assert_eq!(pair.feed(input.as_bytes(), 2, 0, 1), input.as_bytes());
        assert_eq!(effects(&pair.display).1, utf16le(input));
    }
    #[test]
    fn scrolled_blank_keeps_erase_background_and_late_tab_is_recorded() {
        let mut t = Model::new(8, 2, 100, 1);
        t.feed(0, b"\x1b[44ma\r\nb\r\n", 3).unwrap();
        let snap = t.snapshot().unwrap();
        unsafe {
            let row = &*snap.rows.add(snap.row_count as usize - 1);
            assert_eq!(row.cell_count, 8);
            assert_eq!((*row.cells).background, 0x010000ee);
            assert_eq!((*row.cells).width, 0);
        }
        let mut t = Model::new(16, 4, 100, 1);
        t.feed(0, b"Q\r\n", 3).unwrap();
        t.feed(0, b"\x1b[1;2H\t\r\n", 3).unwrap();
        assert_eq!(effects(&t).0, b"Q\t\r\n");
    }
}
