//! Native terminal engine and its Windows ABI.
mod input;
pub use input::{tc_input_key, tc_input_progress, tc_input_text};
mod legacy_encode;
mod encoding;
use encoding::LegacyEncoding;
#[cfg(windows)]
mod legacy_receive;
mod model;
mod receive;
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
mod ssh_writer;
mod telnet;
#[cfg(windows)]
mod tcp_session;
mod unicode;
#[cfg(windows)]
mod windows_icu;
use model::Model;
pub use model::{HistoryFragmentView, HistoryMatchView, HistoryPageView, HistoryPoint, HistoryRange,
    HistorySearchCheckpoint, HistorySearchPageView, HistorySearchWindow, OrdinalEquals};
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
    origin: CellOrigin,
    // Recording provenance for live glyphs, separate from erased blanks.
    glyph_flags: u8,
    anchors_wrap_padding: bool,
    // An unprinted blank retained solely to address the following display cells.
    blank: BlankProvenance,
    // The input glyph survives shifts and reflow, even when history
    // revisions change. Zero denotes a cell with no independent glyph.
    pub glyph_id: u64,
}

// The tail of a live wide glyph can cover a received space. Preserve
// wrap boundaries across erasure, replacement and subsequent reflow.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum CellOrigin {
    Ordinary,
    CoveredSpace,
    EditedGap,
    DisplacedPadding,
    // Also read by the managed snapshot when an edit replaced the glyph.
    WideWrapStart = 4,
    EmptyWrapStart,
    ErasedWrapEnd,
}

#[repr(transparent)]
#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct BlankProvenance(u8);

impl BlankProvenance {
    const DISPLAY_ONLY: u8 = 1;
    const ERASED_WRAP_PADDING: u8 = 2;
    const EXPOSED_PADDING: u8 = 4;
    const BEYOND_WRAP: u8 = 8;
    const AFTER_TAB: u8 = 16;
    const REPLACED_TAB_SLOT: u8 = 32;
    const ERASED_TAB_FOLLOWER: u8 = 128;
    fn erased_tab_follower(self) -> bool { self.0 & Self::ERASED_TAB_FOLLOWER != 0 }
    fn remember_erased_tab_follower(&mut self) { self.0 |= Self::ERASED_TAB_FOLLOWER; }
    fn replaced_tab_slot(self) -> bool { self.0 & Self::REPLACED_TAB_SLOT != 0 }
    fn remember_replaced_tab_slot(&mut self) { self.0 |= Self::REPLACED_TAB_SLOT; }
    fn after_tab(self) -> bool { self.0 & Self::AFTER_TAB != 0 }
    fn remember_tab_tail(&mut self) { self.0 |= Self::AFTER_TAB; }
    fn beyond_wrap(self) -> bool { self.0 & Self::BEYOND_WRAP != 0 }
    fn remember_wrap(&mut self) { self.0 |= Self::BEYOND_WRAP; }
    fn display_only(self) -> bool { self.0 & Self::DISPLAY_ONLY != 0 }
    fn erased_wrap_padding(self) -> bool { self.0 & Self::ERASED_WRAP_PADDING != 0 }
    fn exposed_padding(self) -> bool { self.0 & Self::EXPOSED_PADDING != 0 }
    fn remember_erased_wrap_padding(&mut self) {
        // Only columns inside the surviving wrap can still be exposed.
        // Later input can reclaim the erased suffix at its new address.
        self.0 &= !Self::EXPOSED_PADDING;
        self.0 |= Self::ERASED_WRAP_PADDING;
    }
    fn anchor_erased_wrap_padding(&mut self) {
        self.0 &= !(Self::ERASED_WRAP_PADDING | Self::DISPLAY_ONLY);
        self.0 |= Self::EXPOSED_PADDING;
    }
    // A replacement can be erased again. Keep the kind of gap underneath
    // the glyph independently of its style and tab membership.
    fn under_glyph(self) -> Self {
        if self.erased_wrap_padding() || self.exposed_padding() {
            Self(Self::EXPOSED_PADDING)
        } else {
            Self::default()
        }
    }
    fn set_display_only(&mut self, value: bool) {
        self.0 = (self.0 & !Self::DISPLAY_ONLY) | u8::from(value);
    }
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
    pub entry_revision: i64,
    pub cells: *const CellView,
    pub text: *const u16,
    pub cell_text: *const u16,
    pub positions: *const TextPosition,
    pub position_count: u32,
    pub text_length: u32,
    pub cell_text_length: u32,
    pub cell_count: u16,
    pub soft_wrap: u8,
    pub display_only: u8,
    pub split_cut: u16,
    pub display_wrap_columns: u16,
    pub clip_columns: u16,
    pub clip_text_end: u16,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ReflowOrigin {
    pub row_id: i64,
    pub columns: i64,
    pub trailing_marks: i64,
    pub cell_marks: i64,
    pub line: i64,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ReflowChange {
    pub line: i64,
    pub start: i64,
    pub marks: i64,
    pub delta: i64,
    pub mark_delta: i64,
    pub cell_marks: i64,
    pub cell_mark_delta: i64,
    pub destination: i64,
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
    pub retired_display_units: i64,
    pub retired_display_columns: i64,
    pub retired_trailing_marks: i64,
    pub retired_cell_marks: i64,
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
    pub element_id: u64,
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

unsafe fn encode_input(
    input: *const u16,
    length: u32,
    output: *mut u8,
    capacity: u32,
    required: *mut u32,
    encode: impl Fn(&[u16], Option<&mut [u8]>) -> Result<usize, i32>,
) -> i32 {
    if !valid(required) || (length != 0 && !valid(input)) {
        return 1;
    }
    run(|| {
        legacy_encode::check_lengths(length, 0)?;
        let input = if length == 0 {
            &[]
        } else {
            slice::from_raw_parts(input, length as usize)
        };
        let total = encode(input, None)?;
        required.write(total as u32);
        if output.is_null() || total == 0 {
            return Ok(());
        }
        if (capacity as usize) < total {
            return Err(2);
        }
        let destination = slice::from_raw_parts_mut(output, total);
        if encode(input, Some(destination))? != total {
            return Err(1);
        }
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
    encode_input(input, length, output, capacity, required, |input, mut destination| {
        let mut offset = 0;
        for scalar in char::decode_utf16(input.iter().copied()) {
            let scalar = scalar.map_err(|_| 1)?;
            let end = offset + scalar.len_utf8();
            if end > legacy_encode::LIMIT {
                return Err(2);
            }
            if let Some(bytes) = &mut destination {
                scalar.encode_utf8(&mut bytes[offset..end]);
            }
            offset = end;
        }
        Ok(offset)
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
    encode_input(input, length, output, capacity, required, |input, destination| {
        legacy_encode::encode(page, input, flags, destination)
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
    byte_ends: *mut u32,
    source_ends: *mut u32,
    capacity: u32,
    written: *mut u32,
) -> i32 {
    if !valid(input)
        || !valid(encoded)
        || !valid(written)
        || (capacity != 0 && (!valid(byte_ends) || !valid(source_ends)))
    {
        return 1;
    }
    run(|| {
        legacy_encode::check_lengths(length, encoded_length)?;
        if capacity != 0 && capacity < length {
            return Err(1);
        }
        let mut count = 0;
        legacy_encode::visit_transmit_units(
            page,
            slice::from_raw_parts(input, length as usize),
            flags,
            slice::from_raw_parts(encoded, encoded_length as usize),
            |unit| {
                if capacity != 0 {
                    byte_ends.add(count).write(unit.payload_bytes as u32);
                    source_ends.add(count).write(unit.source_units as u32);
                }
                count += 1;
            },
        )?;
        written.write(count as u32);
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
    {
        return 1;
    }
    run(|| {
        legacy_encode::check_lengths(length, prefix_length)?;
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
pub unsafe extern "C" fn tc_decode_legacy_component(
    page: u32,
    input: *const u8,
    length: u32,
    output: *mut u16,
    capacity: u32,
    written: *mut u32,
) -> i32 {
    if !valid(written) || length as usize > sftp_request::MAX_PATH
        || (length != 0 && !valid(input)) || (capacity != 0 && !valid(output)) {
        return 1;
    }
    run(|| {
        let bytes = if length == 0 { &[] } else { slice::from_raw_parts(input, length as usize) };
        let name = legacy_receive::decode_component(page, bytes)?;
        if name.len() > capacity as usize {
            return Err(2);
        }
        if !name.is_empty() {
            ptr::copy_nonoverlapping(name.as_ptr(), output, name.len());
        }
        written.write(name.len() as u32);
        Ok(())
    })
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
const MAX_COLUMNS: usize = 1024;

fn valid_dimensions(columns: i32, rows: i32) -> bool {
    (2..=MAX_COLUMNS as i32).contains(&columns) && (1..=512).contains(&rows)
}

fn creation_cost(columns: i32, rows: i32, retained: i32, ambiguous: i32, encoding: Option<LegacyEncoding>) -> Result<u64, i32> {
    if !valid_dimensions(columns, rows) || !(100..=100000).contains(&retained)
        || rows > retained || !(1..=2).contains(&ambiguous)
    {
        return Err(1);
    }
    let workspace = encoding.map_or(0, LegacyEncoding::workspace_bytes);
    Ok(Model::creation_required(columns as usize, rows as usize, retained as usize) + workspace)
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
        let encoding = LegacyEncoding::for_profile(page)?;
        out.write(creation_cost(columns, rows, retained, ambiguous, encoding)?);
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
        if shift_kana > 1 {
            return Err(1);
        }
        let encoding = LegacyEncoding::for_profile(page)?;
        if creation_cost(columns, rows, retained, ambiguous, encoding)? > allowance {
            return Err(2);
        }
        let mut terminal = Box::new(Model::with_encoding(
            columns as usize,
            rows as usize,
            retained as usize,
            ambiguous as usize,
            encoding,
            shift_kana != 0,
        ));
        terminal.set_limit(allowance)?;
        out.write(Box::into_raw(terminal) as *mut c_void);
        Ok(())
    })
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

fn check_receive_length(length: usize) -> Result<(), i32> {
    if length > 1024 * 1024 { Err(2) } else { Ok(()) }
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
        check_receive_length(length as usize)?;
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
    pub raw_interval: u32,
}

// Raw is an output of accepting the payload, even if decoding, reply
// capacity or model admission subsequently prevents display.
#[no_mangle]
pub unsafe extern "C" fn tc_receive_plan(
    handle: *mut c_void, source: u32, data: *const u8, length: u32, flags: u32,
    raw: *mut u8, workspace: u32, plan: &mut ReceivePlan,
) -> i32 {
    *plan = ReceivePlan::default();
    if source > 1 || length == 0 || !valid(data) {
        return 1;
    }
    run(|| {
        let display = model(handle)?;
        let raw_interval = display.check_receive(flags)?;
        if raw_interval != 0 && !valid(raw) { return Err(1); }
        check_receive_length(length as usize)?;
        if raw_interval != 0 {
            // The synchronous writer may borrow the admitted input itself.
            // An aliased input can be read-only and must never be written.
            if data != raw as *const u8 { ptr::copy(data, raw, length as usize); }
            plan.raw_interval = raw_interval;
        }
        if workspace == 0 { return Err(2); }
        let bytes = slice::from_raw_parts(data, length as usize);
        plan.display_bytes = display.preflight(0, source as usize, bytes, flags)?;
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_feed(
    handle: *mut c_void, source: u32, data: *const u8, length: u32, flags: u32, out: *mut Effects,
) -> i32 {
    if !valid(out) { return 1; }
    ptr::write_bytes(out, 0, 1);
    run(|| {
        if source > 2 || flags & Model::RECORD_TEXT != 0 || (length != 0 && data.is_null()) {
            return Err(1);
        }
        check_receive_length(length as usize)?;
        let bytes = if length == 0 { &[] } else { slice::from_raw_parts(data, length as usize) };
        out.write(model(handle)?.receive(source as usize, bytes, flags)?);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_complete(handle: *mut c_void, flags: u32, out: *mut Effects) -> i32 {
    if !valid(out) { return 1; }
    ptr::write_bytes(out, 0, 1);
    run(|| {
        out.write(model(handle)?.end_input(flags)?);
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_set_terminal_threshold(handle: *mut c_void, cells: u64) -> i32 {
    run(|| { model(handle)?.set_terminal_threshold(cells); Ok(()) })
}

#[no_mangle]
pub unsafe extern "C" fn tc_part_begin(handle: *mut c_void, formats: u32, interval: u32) -> i32 {
    run(|| model(handle)?.begin_part(formats, interval))
}

// Zero means applied. Positive statuses retain the usual rejection reasons.
pub const PART_INACTIVE: i32 = -1;

fn part_end_status(operation: impl FnOnce() -> Result<bool, i32>) -> i32 {
    let mut active = false;
    let status = run(|| {
        active = operation()?;
        Ok(())
    });
    if status == 0 && !active { PART_INACTIVE } else { status }
}

#[no_mangle]
pub unsafe extern "C" fn tc_part_end_required(
    handle: *mut c_void, formats: u32, owner: u32, required: *mut u64,
) -> i32 {
    if !valid(required) { return 1; }
    required.write(0);
    part_end_status(|| match model(handle)?.part_end_required(formats, owner)? {
        Some(peak) => {
            required.write(peak);
            Ok(true)
        }
        None => Ok(false),
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_part_end(
    handle: *mut c_void, formats: u32, owner: u32, _cutoff: u32, abort: u32, out: *mut Effects,
) -> i32 {
    if !valid(out) || abort > 1 { return 1; }
    ptr::write_bytes(out, 0, 1);
    part_end_status(|| {
        let display = model(handle)?;
        let applied = display.end_part(formats, owner, abort != 0)?;
        if applied { out.write(display.effects()); }
        Ok(applied)
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_resize_required(
    handle: *mut c_void,
    columns: i32,
    rows: i32,
    out: *mut u64,
) -> i32 {
    if !valid(out) || !valid_dimensions(columns, rows) {
        return 1;
    }
    run(|| {
        out.write(model(handle)?.resize_required(columns as usize, rows as usize));
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_reflow_origins(
    handle: *mut c_void, buffer: *mut ReflowOrigin, capacity: u32, count: *mut u32,
) -> i32 {
    copy_boundaries(handle, buffer, capacity, count, |origin, _, _| origin)
}

#[no_mangle]
pub unsafe extern "C" fn tc_reflow_joins(
    handle: *mut c_void, buffer: *mut ReflowOrigin, capacity: u32, count: *mut u32,
) -> i32 {
    copy_boundaries(handle, buffer, capacity, count, |origin, _, joined| origin.filter(|_| joined))
}

#[no_mangle]
pub unsafe extern "C" fn tc_reflow_changes(
    handle: *mut c_void, buffer: *mut ReflowChange, capacity: u32, count: *mut u32,
) -> i32 {
    copy_boundaries(handle, buffer, capacity, count, |_, change, _| change)
}

unsafe fn copy_boundaries<T>(
    handle: *mut c_void, buffer: *mut T, capacity: u32, count: *mut u32,
    select: impl Fn(Option<ReflowOrigin>, Option<ReflowChange>, bool) -> Option<T>,
) -> i32 {
    copy_entries(handle, buffer, capacity, count, |display, emit| {
        display.visit_reflow_origins(|origin, change, joined| {
            if let Some(entry) = select(origin, change, joined) { emit(entry); }
        });
        Ok(())
    })
}

// Zero capacity queries the count. A short buffer receives the prefix
// and the full required count before we report insufficient capacity.
unsafe fn copy_entries<T>(
    handle: *mut c_void, buffer: *mut T, capacity: u32, count: *mut u32,
    visit: impl FnOnce(&Model, &mut dyn FnMut(T)) -> Result<(), i32>,
) -> i32 {
    if !valid(count) || capacity != 0 && !valid(buffer) { return 1; }
    run(|| {
        let mut length = 0;
        visit(model(handle)?, &mut |entry| {
            if length < capacity { buffer.add(length as usize).write(entry); }
            length += 1;
        })?;
        count.write(length);
        if capacity != 0 && length > capacity { return Err(1); }
        Ok(())
    })
}

#[no_mangle]
pub unsafe extern "C" fn tc_resize_prepare(
    handle: *mut c_void, columns: i32, rows: i32, out: *mut *mut c_void,
) -> i32 {
    if !valid(out) { return 1; }
    out.write(ptr::null_mut());
    run(|| {
        if !valid_dimensions(columns, rows) {
            return Err(1);
        }
        let plan = model(handle)?.prepare_resize(columns as usize, rows as usize)?;
        out.write(Box::into_raw(Box::new(Some(plan))) as *mut c_void);
        Ok(())
    })
}
type ResizePlan = Option<model::PreparedResize>;

#[no_mangle]
pub unsafe extern "C" fn tc_resize_apply(
    handle: *mut c_void, resize: *mut c_void, out: *mut Effects,
) -> i32 {
    let plan = resize as *mut ResizePlan;
    if !valid(out) || !valid(plan) { return 1; }
    ptr::write_bytes(out, 0, 1);
    run(|| {
        let display = model(handle)?;
        display.apply_resize((*plan).take().ok_or(1)?)?;
        out.write(display.effects());
        Ok(())
    })
}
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
pub extern "C" fn tc_history_cache_budget() -> u64 {
    Model::history_cache_budget()
}

#[no_mangle]
pub unsafe extern "C" fn tc_history_cache_bytes(handle: *mut c_void) -> u64 {
    model(handle).map_or(0, |model| model.history_cache_bytes())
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
pub unsafe extern "C" fn tc_history_verify(handle: *mut c_void, ranges: *const HistoryRange, count: u32,
    milliseconds: u32, cancelled: *const std::sync::atomic::AtomicU32) -> i32
{
    // At most 200 contexts plus coverage, scanned progress and continuation.
    if !valid(ranges) || !valid(cancelled) || !(1..=model::MAX_DEPENDENCIES as u32).contains(&count) { return 1; }
    run(|| model(handle)?.verify_history_ranges(slice::from_raw_parts(ranges, count as usize),
        milliseconds, &*cancelled))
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
pub unsafe extern "C" fn tc_snapshot_clip_plan(
    handle: *mut c_void, rows: *mut u16, capacity: u32, count: *mut u32, columns: *mut u16,
    last_element_id: *mut u64, bytes: *mut u64,
) -> i32 {
    if !valid(columns) || !valid(last_element_id) || !valid(bytes) { return 1; }
    copy_entries(handle, rows, capacity, count, |display, emit| {
        let (width, serial, charge) = display.snapshot_clip_plan(emit);
        columns.write(width);
        last_element_id.write(serial);
        bytes.write(charge);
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
        out.write(model(handle)?.export_snapshot()?);
        Ok(())
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_snapshot_clip_glyphs(handle: *mut c_void, out: *mut u64, count: u32) -> i32 {
    if !valid(out) { return 1; }
    run(|| model(handle)?.snapshot_clip_glyphs(count as usize, |i, id| out.add(i).write(id)))
}
#[no_mangle]
pub unsafe extern "C" fn tc_snapshot_clip_runs(
    handle: *mut c_void, row: u32, out: *mut [u64; 2], capacity: u32, count: *mut u32,
) -> i32 {
    copy_entries(handle, out, capacity, count, |display, emit| {
        display.snapshot_clip_runs(row as usize, emit)
    })
}
#[no_mangle]
pub unsafe extern "C" fn tc_snapshot_element_ids(handle: *mut c_void, row: u32, out: *mut u64, count: u32) -> i32 {
    if !valid(out) { return 1; }
    run(|| model(handle)?.snapshot_element_ids(row as usize, count as usize, |i, id| out.add(i).write(id)))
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
#[path = "../tests/support/effects.rs"]
mod test_effects;
#[cfg(test)]
#[path = "../tests/support/formats.rs"]
pub mod test_formats;
#[cfg(test)]
#[path = "../tests/support/resize.rs"]
mod test_resize;
#[cfg(test)]
#[path = "../tests/support/recording_script.rs"]
mod test_recording_script;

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
    use model::recording_work::GRAPHIC_UTF16;
    use std::mem::size_of;
    use test_formats::{RECORDING_MASKS, TERMINAL, TEXT};
    use test_recording_script::{ExpectedReceive, RecordingScript};
    use test_resize::Resize;
    fn effects(t: &Model) -> (&[u8], &[u8]) {
        let e = t.effects();
        unsafe {
            (
                slice::from_raw_parts(e.text, e.text_length as usize),
                slice::from_raw_parts(e.terminal, e.terminal_length as usize),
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

    impl<'a> Resize<'a> {
        #[track_caller]
        fn for_model(display: &'a mut Model, columns: i32, rows: i32) -> Self {
            // The plan keeps the model borrowed until it is applied or dropped.
            unsafe { Self::prepare(ptr::from_mut(display).cast(), columns, rows) }
        }
    }

    #[test]
    fn local_echo_and_resize_do_not_modify_received_text() {
        let text = b"abcdefghijklmnopqrstuvwx";
        let mut display = Model::new(8, 2, 3, 1);
        display.begin_part(2, 1).unwrap();
        unsafe {
            let (status, received) = receive_through_abi(&mut display, 0, text, 0);
            assert_eq!(status, 0);
            test_effects::assert_recording(&received, text, "");
            assert_eq!(display.snapshot().unwrap().screen_start, 1);
            let echo = b"ECHO";
            let (status, echoed) = receive_through_abi(&mut display, 2, echo, 0);
            assert_eq!(status, 0);
            test_effects::assert_empty(&echoed);

            drop(Resize::for_model(&mut display, 4, 2));
            assert!(effects(&display).0.is_empty());

            // Invalidate the plan through the same handle it will use at apply.
            let handle = ptr::from_mut(&mut display).cast();
            let stale = Resize::prepare(handle, 4, 2);
            test_effects::expect_empty(0, |out| tc_feed(handle, 2, b"+".as_ptr(), 1, 0, out));
            stale.apply(1);
            assert!(effects(&display).0.is_empty());
            assert_eq!(display.snapshot().unwrap().columns, 8);

            test_effects::assert_empty(&Resize::for_model(&mut display, 4, 2).apply(0));
            assert_eq!(display.snapshot().unwrap().columns, 4);
            assert!(effects(&display).0.is_empty());
            let (status, received) = receive_through_abi(&mut display, 0, b"\n", 0);
            assert_eq!(status, 0);
            test_effects::assert_recording(&received, b"\n", "");
        }
    }

    #[test]
    fn reflow_does_not_repeat_received_tabs_or_format_marks() {
        for (prefix, recorded) in [
            (&b"\t\r\n"[..], &b"\t\r\n"[..]),
            (&b"\r\n\xef\xbb\xbf\r\n"[..], &b"\r\n\xef\xbb\xbf\r\n"[..]),
        ] {
            let mut display = Model::new(32, 2, 100, 1);
            display.begin_part(2, 1).unwrap();
            let mut input = prefix.to_vec();
            input.extend_from_slice(&[b'a'; 1600]);
            unsafe {
                let (status, received) = receive_through_abi(&mut display, 0, &input, 0);
                assert_eq!(status, 0);
                test_effects::assert_recording(&received, &[recorded, &[b'a'; 1600]].concat(), "");

                test_effects::assert_empty(&Resize::for_model(&mut display, 16, 2).apply(0));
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

        fn check_cursor_capture(self, session: &mut RecordingSession, pending: &str) {
            let alternate = b"\x1b[?1049h\x1b[?1049l";
            let switch_text = b"!![[SM:?1049]]!!!![[RM:?1049]]!!";
            match self {
                Self::LineFeed => {
                    session.check_recordings(b"\r\n", b"\r\n", &format!("{pending}\r\n"));
                    session.check_recordings(alternate, switch_text, "");
                }
                Self::AlternateScreen => session.check_recordings(alternate, switch_text, pending),
                Self::ScrollRetirement => {
                    session.check_recordings(&b"\x1bE".repeat(110), &br#"!![[ESC:"E"]]!!"#.repeat(110), pending);
                }
                Self::ResizeRetirement(columns) => {
                    // At two columns the 21 ten-digit lines occupy 105 physical rows.
                    session.check_recordings(&b"\x1bE0123456789".repeat(21), &br#"!![[ESC:"E"]]!!0123456789"#.repeat(21), "");
                    session.cancel_resize(columns);
                    let all = format!("{pending}{}", "\r\n0123456789".repeat(21));
                    let inside = session.rows as usize * columns as usize;
                    // If the final logical line fits the window, its separator
                    // belongs to the later capture along with the whole line.
                    let outside = all.len() - inside - 2 * (inside / 10);
                    session.resize(columns, &all[..outside]);
                    session.check_recordings(alternate, switch_text, &all[outside..]);
                }
            }
            session.end_formats(2, b"", "");
        }

    }

    #[test]
    fn received_text_keeps_backspaces_in_arrival_order() {
        let mut session = RecordingSession::new(80);
        session.begin_part(Model::RECORD_TEXT, 1);
        assert_eq!(session.receive(b"KY\x08X\x08Y\r\n"), b"KY!![[BS]]!!X!![[BS]]!!Y\r\n");
        session.end_formats(2, b"", "");
    }

    const CURSOR_SAVE_RESTORE: [(&[u8], &[u8], &[u8], &[u8]); 3] = [
        (b"\x1b[s", br#"!![[CSI:"s"]]!!"#, b"\x1b[u", br#"!![[CSI:"u"]]!!"#),
        (b"\x1b7", br#"!![[ESC:"7"]]!!"#, b"\x1b8", br#"!![[ESC:"8"]]!!"#),
        (b"\x1b[?1048h", b"!![[SM:?1048]]!!", b"\x1b[?1048l", b"!![[RM:?1048]]!!"),
    ];

    enum RecordingEnd<'a> {
        Cutoff { text: &'a [u8], terminal: &'a str },
        Abort,
    }

    struct RecordingSession {
        display: Model,
        formats: u32,
        rows: i32,
        owner: u32,
    }

    impl RecordingSession {
        fn new(columns: usize) -> Self {
            Self::with_height(columns, 2)
        }

        fn with_height(columns: usize, rows: usize) -> Self {
            Self::with_retention(columns, rows, 100)
        }

        fn with_retention(columns: usize, rows: usize, retained: usize) -> Self {
            Self { display: Model::new(columns, rows, retained, 1), formats: 0, rows: rows as i32, owner: 0 }
        }

        fn receive(&mut self, bytes: &[u8]) -> Vec<u8> {
            assert_eq!(self.formats, Model::RECORD_TEXT);
            self.feed(bytes)
        }

        fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
            let result = self.feed_effects(bytes, 0, b"");
            assert_eq!(result.recording_refused, 0);
            assert_eq!(result.terminal_length, 0);
            assert!(!result.text.is_null());
            let bytes = unsafe { slice::from_raw_parts(result.text, result.text_length as usize) };
            assert_eq!(bytes.len() % 2, 0);
            let units: Vec<_> = bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
            String::from_utf16(&units).unwrap().into_bytes()
        }

        #[track_caller]
        fn feed_effects(&mut self, bytes: &[u8], source: u32, replies: &[u8]) -> Effects {
            let flags = self.formats & TERMINAL;
            let (status, result) = call_feed(&mut self.display, source, bytes, flags, replies);
            assert_eq!(status, 0);
            result
        }

        fn prepare_resize(&mut self, columns: i32) -> Resize<'_> {
            Resize::for_model(&mut self.display, columns, self.rows)
        }

        fn cancel_resize(&mut self, columns: i32) {
            drop(self.prepare_resize(columns));
        }

        #[track_caller]
        fn resize(&mut self, columns: i32, expected_terminal: &str) {
            let result = self.prepare_resize(columns).apply(0);
            unsafe { test_effects::assert_recording(&result, b"", expected_terminal); }
        }

        #[track_caller]
        fn check_recordings(&mut self, input: &[u8], text: &[u8], terminal: &str) {
            self.check_outputs(0, ExpectedReceive::new(input, text, terminal, b""));
        }

        #[track_caller]
        fn check_outputs(&mut self, source: u32, step: ExpectedReceive) {
            assert_eq!(self.formats, TERMINAL | TEXT);
            let out = self.feed_effects(step.input, source, &step.replies);
            unsafe { test_effects::assert_recording(&out, &step.text, &step.terminal); }
        }

        fn check_bytewise(&mut self, script: &RecordingScript) {
            for step in script.chunks(1) {
                self.check_outputs(0, step);
            }
        }

        fn begin_formats(&mut self, interval: u32) {
            self.begin_part(TERMINAL | TEXT, interval);
        }

        fn begin_part(&mut self, formats: u32, interval: u32) {
            let display = &mut self.display as *mut Model as *mut c_void;
            assert_eq!(unsafe { tc_part_begin(display, formats, interval) }, 0);
            self.formats = formats;
            self.owner = interval;
        }

        #[track_caller]
        fn finish_part(&mut self, interval: u32, end: RecordingEnd<'_>) {
            let display = ptr::from_mut(&mut self.display).cast();
            match end {
                RecordingEnd::Cutoff { text, terminal } => unsafe {
                    let out = test_effects::stop(display, self.formats, self.owner, interval);
                    test_effects::assert_recording(&out, text, terminal);
                },
                RecordingEnd::Abort => unsafe {
                    test_effects::end_part(display, self.formats, self.owner, interval, true, 0);
                },
            }
            self.owner = 0;
            self.formats = 0;
        }

        #[track_caller]
        fn end_formats(&mut self, interval: u32, text: &[u8], terminal: &str) {
            self.finish_part(interval, RecordingEnd::Cutoff { text, terminal });
        }

        #[track_caller]
        fn check_resumed_line_breaks(&mut self) {
            let last_row = self.rows;
            self.begin_formats(3);
            self.check_recordings(b"\x1b[H\r\n", b"!![[CUP]]!!\r\n", "\r\n");
            self.check_recordings(
                format!("\x1b[{last_row};1H\r\n").as_bytes(),
                format!("!![[CUP:{last_row};1]]!!\r\n").as_bytes(), "\r\n",
            );
            self.end_formats(4, b"", "");
        }

        fn check_completed_line(&mut self, input: &[u8], expected_text: &[u8], expected_row: &str) {
            assert_eq!(self.receive(input), expected_text);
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
        use super::{row_text, RecordingSession};

        fn prepared(width: usize, fragments: &[u8]) -> RecordingSession {
            let mut record = Vec::new();
            for &letter in fragments {
                record.resize(record.len() + width, letter);
            }
            record.extend_from_slice(b"\r\n");
            let mut session = RecordingSession::with_height(width, 24);
            session.begin_formats(1);
            session.check_recordings(&record, &record, std::str::from_utf8(&record).unwrap());
            session
        }

        fn finish(session: &mut RecordingSession, pending: &str) {
            session.end_formats(2, b"", pending);
        }

        #[test]
        fn scrolling_down_preserves_the_surviving_revision_and_its_separate_boundary() {
            for width in [3, 80] {
                for (scrolls, split, newline) in [(1, false, false), (1, false, true), (2, false, false), (2, true, false)] {
                    let mut session = prepared(width, b"ABCD");
                    session.check_recordings(b"\x1b[H!\x1b[4;1H\x1b[L\x1b[2;3r",
                        br#"!![[CUP]]!!!!![[CUP:4;1]]!!!![[IL]]!!!![[CSI:"2;3r"]]!!"#, "");
                    if split {
                        for _ in 0..scrolls { session.check_recordings(b"\x1b[T", b"!![[SD]]!!", ""); }
                    } else {
                        session.check_recordings(&b"\x1b[T".repeat(scrolls), &b"!![[SD]]!!".repeat(scrolls), "");
                    }
                    session.check_recordings(b"\x1b[r", br#"!![[CSI:"r"]]!!"#, "");
                    assert_eq!(row_text(&mut session.display, 0), format!("!{}", "A".repeat(width - 1)));
                    assert_eq!(row_text(&mut session.display, 2), if scrolls == 1 { "B".repeat(width) } else { String::new() });
                    assert_eq!(row_text(&mut session.display, 4), "D".repeat(width));
                    if newline {
                        session.check_recordings(b"\x1b[3;1H\r\n", b"!![[CUP:3;1]]!!\r\n", "!\r\n");
                    }
                    finish(&mut session, if newline { "" } else { "!" });
                }
            }
        }

        #[test]
        fn scrolling_up_reopens_the_surviving_tail_for_bulk_and_single_moves() {
            for width in [3, 80] {
                for commands in [vec![(b"\x1b[2S".as_slice(), b"!![[SU:2]]!!".as_slice())],
                    vec![(b"\x1b[S\x1b[S", b"!![[SU]]!!!![[SU]]!!")], vec![(b"\x1b[S", b"!![[SU]]!!"); 2]] {
                    for newline in [false, true] {
                        let mut session = prepared(width, b"ABCD");
                        session.check_recordings(b"\x1b[3;1H!\x1b[3;1H\x1b[L\x1b[2;4r",
                            br#"!![[CUP:3;1]]!!!!![[CUP:3;1]]!!!![[IL]]!!!![[CSI:"2;4r"]]!!"#, "");
                        for &(input, text) in &commands { session.check_recordings(input, text, ""); }
                        session.check_recordings(b"\x1b[r", br#"!![[CSI:"r"]]!!"#, "");
                        assert_eq!(row_text(&mut session.display, 0), "A".repeat(width));
                        assert_eq!(row_text(&mut session.display, 1), format!("!{}", "C".repeat(width - 1)));
                        assert_eq!(row_text(&mut session.display, 4), "D".repeat(width));
                        if newline {
                            session.check_recordings(b"\x1b[5;1H\r\n", b"!![[CUP:5;1]]!!\r\n", "!\r\n");
                        }
                        finish(&mut session, if newline { "" } else { "!" });
                    }
                }
            }
        }

        fn two_blanks_before_b(width: usize, margins: &[u8], margins_text: &[u8]) -> RecordingSession {
            let mut session = prepared(width, b"AB");
            let setup = [b"\x1b[H!\x1b[2;1H\x1b[L\x1b[L".as_slice(), margins].concat();
            let text = [b"!![[CUP]]!!!!![[CUP:2;1]]!!!![[IL]]!!!![[IL]]!!".as_slice(), margins_text].concat();
            session.check_recordings(&setup, &text, "");
            session
        }

        #[test]
        fn a_blank_between_two_retained_fragments_keeps_its_own_boundary() {
            for width in [3, 80] {
                for line in ["q\r\n", "\r\n"] {
                    let mut session = two_blanks_before_b(width, b"\x1b[1;2r", br#"!![[CSI:"1;2r"]]!!"#);
                    session.check_recordings(b"\x1b[T\x1b[r", br#"!![[SD]]!!!![[CSI:"r"]]!!"#, "");
                    assert_eq!(row_text(&mut session.display, 1), format!("!{}", "A".repeat(width - 1)));
                    assert_eq!(row_text(&mut session.display, 3), "B".repeat(width));
                    let expected = if line.starts_with('q') { "!\r\nq\r\n" } else { "!\r\n" };
                    session.check_recordings(&[b"\x1b[3;1H".as_slice(), line.as_bytes()].concat(),
                        &[b"!![[CUP:3;1]]!!".as_slice(), line.as_bytes()].concat(), expected);
                    session.check_recordings(b"\x1b[3;1H\r\n", b"!![[CUP:3;1]]!!\r\n", "\r\n");
                    finish(&mut session, "");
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
                        let mut session = prepared(width, b"ABC");
                        session.check_recordings(b"\x1b[H!\x1b[2;1H\x1b[L\x1b[2;3r\x1b[S\x1b[r",
                            br#"!![[CUP]]!!!!![[CUP:2;1]]!!!![[IL]]!!!![[CSI:"2;3r"]]!!!![[SU]]!!!![[CSI:"r"]]!!"#, "");
                        session.check_recordings(edit.as_bytes(), text.as_bytes(), "");
                        assert_eq!(row_text(&mut session.display, 1), "B".repeat(width - 1) + tail);
                        assert_eq!(row_text(&mut session.display, 3), "C".repeat(width));
                        let pending = if tail.is_empty() { "!" } else { "!\r\n " };
                        if newline {
                            session.check_recordings(b"\x1b[2;1H\r\n", b"!![[CUP:2;1]]!!\r\n", &format!("{pending}\r\n"));
                        }
                        finish(&mut session, if newline { "" } else { pending });
                    }
                }
            }
        }

        #[test]
        fn an_inserted_blank_moved_by_scroll_down_has_its_own_boundary() {
            for width in [3, 80] {
                for line in ["q\r\n", "\r\n"] {
                    let mut session = two_blanks_before_b(width, b"\x1b[1;4r", br#"!![[CSI:"1;4r"]]!!"#);
                    session.check_recordings(b"\x1b[2T\x1b[r\x1b[4;1H", br#"!![[SD:2]]!!!![[CSI:"r"]]!!!![[CUP:4;1]]!!"#, "");
                    assert_eq!(row_text(&mut session.display, 2), format!("!{}", "A".repeat(width - 1)));
                    let expected = if line.starts_with('q') { "!\r\nq\r\n" } else { "!\r\n" };
                    session.check_recordings(line.as_bytes(), line.as_bytes(), expected);
                    finish(&mut session, "");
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
                        let mut session = prepared(width, fragments.as_bytes());
                        session.check_recordings(setup.as_bytes(), setup_text.as_bytes(), "");
                        let (command, mnemonic) = if up { ('S', "SU") } else { ('T', "SD") };
                        let (count, param) = if split { ("", "") } else { ("2", ":2") };
                        for _ in 0..if split { 2 } else { 1 } {
                            session.check_recordings(format!("\x1b[{count}{command}").as_bytes(),
                                format!("!![[{mnemonic}{param}]]!!").as_bytes(), "");
                        }
                        session.check_recordings(b"\x1b[r", br#"!![[CSI:"r"]]!!"#, "");
                        for (index, &expected) in visible.iter().enumerate() {
                            assert_eq!(row_text(&mut session.display, index), expected);
                        }
                        finish(&mut session, "!");
                    }
                }
            }
        }

        fn edited_neighbors_of_a_scrolled_blank(width: usize) -> RecordingSession {
            let mut session = prepared(width, b"ABC");
            session.check_recordings(b"\x1b[H!\x1b[2;1H\x1b[L\x1b[2;3r\x1b[S\x1b[r\x1b[4;1H?",
                br#"!![[CUP]]!!!!![[CUP:2;1]]!!!![[IL]]!!!![[CSI:"2;3r"]]!!!![[SU]]!!!![[CSI:"r"]]!!!![[CUP:4;1]]!!?"#, "");
            assert_eq!(row_text(&mut session.display, 1), "B".repeat(width));
            assert_eq!(row_text(&mut session.display, 2), "");
            assert_eq!(row_text(&mut session.display, 3), format!("?{}", "C".repeat(width - 1)));
            session
        }

        #[test]
        fn replacing_a_whole_region_leaves_independent_blank_rows() {
            for width in [3, 80] {
                for (scroll, text) in [(b"\x1b[2S", b"!![[SU:2]]!!"), (b"\x1b[2T", b"!![[SD:2]]!!")] {
                    for row in [2, 3] {
                        for line in ["q\r\n", "\r\n"] {
                            let mut session = two_blanks_before_b(width, b"\x1b[2;3r", br#"!![[CSI:"2;3r"]]!!"#);
                            session.check_recordings(scroll, text, "");
                            let position = format!("\x1b[r\x1b[{row};1H");
                            let position_text = format!(r#"!![[CSI:"r"]]!!!![[CUP:{row};1]]!!"#);
                            session.check_recordings(position.as_bytes(), position_text.as_bytes(), "");
                            let expected = if line.starts_with('q') { "!\r\nq\r\n" } else { "!\r\n" };
                            session.check_recordings(line.as_bytes(), line.as_bytes(), expected);
                            session.check_recordings(position.as_bytes(), position_text.as_bytes(), "");
                            session.check_recordings(b"\r\n", b"\r\n", "\r\n");
                            assert_eq!(row_text(&mut session.display, 3), "B".repeat(width));
                            finish(&mut session, "");
                        }
                    }
                }
            }
        }

        #[test]
        fn revisiting_the_same_fragment_after_scroll_records_each_newline() {
            for width in [3, 80] {
                let mut session = edited_neighbors_of_a_scrolled_blank(width);
                for body in ["!\r\n?\r\n", "\r\n", "\r\n"] {
                    session.check_recordings(b"\x1b[H\r\n", b"!![[CUP]]!!\r\n", body);
                }
                finish(&mut session, "");
            }
        }

        #[test]
        fn a_blank_created_by_scroll_up_separates_the_edited_neighbors() {
            for width in [3, 80] {
                let mut session = edited_neighbors_of_a_scrolled_blank(width);
                session.check_recordings(b"\x1b[3;1Hq\r\n", b"!![[CUP:3;1]]!!q\r\n", "!\r\nq\r\n?\r\n");
                finish(&mut session, "");
            }
        }
    }

    #[test]
    fn recording_keeps_display_coordinates_after_ind_and_resize() {
        for (width, wider, narrower, suffix) in [(9, 13, 10, 1), (80, 84, 81, 72)] {
            let mut session = RecordingSession::with_height(width, 100);
            session.begin_formats(1);
            let (a, b, x) = ("A".repeat(width), "B".repeat(width), "X".repeat(suffix));
            let source = format!("{a}\r\n{b}\r\nC\x1b[7C{x}\r\n");
            let expected = format!("{a}\r\n{b}\r\nC       {x}\r\n");
            let received = format!("{a}\r\n{b}\r\nC!![[CUF:7]]!!{x}\r\n");
            session.check_recordings(source.as_bytes(), received.as_bytes(), &expected);
            let join = format!("\x1b[1;{width}HAB\x1b[2;{width}HBC\x1b[2;1H\x1b[M\x1b[2;2H\t");
            let text = format!("!![[CUP:1;{width}]]!!AB!![[CUP:2;{width}]]!!BC!![[CUP:2;1]]!!!![[DL]]!!!![[CUP:2;2]]!!\t");
            session.check_recordings(join.as_bytes(), text.as_bytes(), "");
            session.resize(wider, "");
            session.check_recordings(b"\x1b[H\x1bD", br#"!![[CUP]]!!!![[ESC:"D"]]!!"#, "");
            session.resize(narrower, "AC");

            let visible = RecordingSession::visible_cell(&mut session.display, 1, 4);
            assert_eq!(visible, [b'X' as u16]);

            session.check_recordings(b"\x1b[2;5HX", b"!![[CUP:2;5]]!!X", "");
            assert_eq!(RecordingSession::visible_cell(&mut session.display, 1, 4), visible);
            // The split TAB leaves three spaces above and four before the
            // overwritten X. The original Xs were already captured on LF.
            session.end_formats(2, b"", "   \r\n    X");
        }
    }

    #[test]
    fn paused_join_and_delete_keeps_a_new_newline_after_reflow() {
        let mut session = RecordingSession::with_height(3, 5);
        session.begin_formats(1);
        session.check_recordings(b"\x1b[2;1H\r\n", b"!![[CUP:2;1]]!!\r\n", "\r\n");
        session.end_formats(2, b"", "");
        assert!(session.feed(b"\x1b[HZZZZ").is_empty());
        session.resize(4, "");
        session.resize(3, "");
        assert!(session.feed(b"\x1b[H\x1b[2K\x1b[2;1H\x1b[2K\x1b[M").is_empty());
        session.check_resumed_line_breaks();
    }

    #[test]
    fn paused_deletion_of_a_line_and_its_style_continuation_keeps_the_previous_line_open() {
        let mut session = RecordingSession::with_height(6, 7);
        session.begin_formats(1);
        session.check_recordings(b"\x1b[2;1HA\r\n", b"!![[CUP:2;1]]!!A\r\n", "A\r\n");
        session.check_recordings(b"\x1b[2;2H\x1b[41m\x1b[K", b"!![[CUP:2;2]]!!!![[SGR:41]]!!!![[EL]]!!", "");
        session.resize(3, "");
        session.end_formats(2, b"", "");
        assert!(session.feed(b"\x1b[HZZZZ\x1b[H\x1b[2K\x1b[2;1H\x1b[2M").is_empty());
        session.check_resumed_line_breaks();
    }

    #[test]
    fn paused_row_moves_keep_empty_line_boundaries_with_their_original_lines() {
        for (setup, text, terminal, width, resize, edit) in [
            (b"\r\n\x1b[H\x1b[41m\x1b[K".as_slice(), b"\r\n!![[CUP]]!!!![[SGR:41]]!!!![[EL]]!!".as_slice(), "\r\n", 80, Some(40), b"\x1b[H\x1bD".as_slice()),
            (b"\x1b[2;1H\r\n", b"!![[CUP:2;1]]!!\r\n", "\r\n", 3, None, b"\x1b[HABCD\x1b[H\x1b[2K\x1b[2;1H\x1b[2K\x1b[M"),
            (b"\x1b[2;1HA\r\n", b"!![[CUP:2;1]]!!A\r\n", "A\r\n", 3, None, b"\x1b[HZZZZ\x1b[H\x1b[2K\x1b[2;1H\x1b[2K\x1b[M"),
        ] {
            let mut session = RecordingSession::with_height(width, 5);
            session.begin_formats(1);
            session.check_recordings(setup, text, terminal);
            if let Some(width) = resize { session.resize(width, ""); }
            session.end_formats(2, b"", "");
            assert!(session.feed(edit).is_empty());
            session.check_resumed_line_breaks();
        }
    }

    #[test]
    fn deleting_a_style_only_continuation_while_paused_preserves_the_boundary() {
        let mut session = RecordingSession::with_height(80, 5);
        session.begin_formats(1);
        session.check_recordings(b"\r\n", b"\r\n", "\r\n");
        session.check_recordings(b"\x1b[H\x1b[41m\x1b[K", b"!![[CUP]]!!!![[SGR:41]]!!!![[EL]]!!", "");
        session.resize(40, "");
        session.end_formats(2, b"", "");
        assert!(session.feed(b"\x1b[2;4r\x1b[2;1H\x1b[M").is_empty());
        session.check_resumed_line_breaks();
    }

    #[test]
    fn resuming_after_erase_records_the_new_part_without_prior_submission_state() {
        for (input, text, terminal) in [(b"READY OK\r\n".as_slice(), b"READY OK\r\n".as_slice(), "READY OK\r\n"),
            (b"READY OK\x1b[?1049h", b"READY OK!![[SM:?1049]]!!", "READY OK")] {
            let mut session = RecordingSession::with_height(80, 5);
            session.begin_formats(1);
            session.check_recordings(b"READY", b"READY", "");
            session.end_formats(2, b"", "READY");
            assert!(session.feed(b"\x1b[H\x1b[2J").is_empty());
            session.begin_formats(3);
            session.check_recordings(input, text, terminal);
            session.end_formats(4, b"", "");
        }
    }

    #[test]
    fn resuming_text_keeps_the_boundary_of_an_unchanged_empty_line() {
        for (width, narrow) in [(80, None), (80, Some(40)), (4, Some(3))] {
            let mut session = RecordingSession::with_height(width, 5);
            session.begin_formats(1);
            session.check_recordings(b"\r\n", b"\r\n", "\r\n");
            if let Some(narrow) = narrow {
                session.check_recordings(b"\x1b[H\x1b[41m\x1b[K", b"!![[CUP]]!!!![[SGR:41]]!!!![[EL]]!!", "");
                session.resize(narrow, "");
            }
            session.end_formats(2, b"", "");
            session.check_resumed_line_breaks();
        }
    }

    #[test]
    fn text_reflow_does_not_record_tabs_received_during_pause() {
        let mut session = RecordingSession::new(32);
        session.begin_formats(1);
        session.end_formats(2, b"", "");
        assert!(session.feed(b"\t").is_empty());
        session.begin_formats(3);
        let mut input = b"\x1bE".to_vec();
        input.extend_from_slice(&[b'a'; 1600]);
        let text = [br#"!![[ESC:"E"]]!!"#.as_slice(), &[b'a'; 1600]].concat();
        session.check_recordings(&input, &text, "");
        session.resize(16, "");
        session.check_recordings(b"\r\n", b"\r\n", &("a".repeat(1600) + "\r\n"));
        session.end_formats(4, b"", "");
    }

    #[test]
    fn erasing_unused_cells_after_reflow_keeps_text_already_recorded() {
        for (erase, erase_text) in [(b"\x1b[K".as_slice(), b"!![[EL]]!!".as_slice()),
            (b"\x1b[41m\x1b[K", b"!![[SGR:41]]!!!![[EL]]!!")] {
            let mut session = RecordingSession::new(4);
            session.begin_formats(1);
            let prefix = "abcd\u{feff}";
            session.check_recordings(prefix.as_bytes(), prefix.as_bytes(), "");
            session.check_recordings(b"ef", b"ef", "");
            session.resize(8, "");
            let input = [b"\x1b[8G".as_slice(), erase, b"\r\n"].concat();
            let text = [b"!![[CHA:8]]!!".as_slice(), erase_text, b"\r\n"].concat();
            session.check_recordings(&input, &text, "abcd\u{feff}ef\r\n");
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn reflow_restores_a_tab_split_by_an_intermediate_width() {
        for narrow in [12, 16] {
            let mut session = RecordingSession::new(32);
            session.begin_formats(1);
            session.check_recordings(b"abcdefghijk\tX", b"abcdefghijk\tX", "");
            session.resize(narrow, "");
            if narrow == 12 {
                assert_eq!(row_text(&mut session.display, 0), "abcdefghijk ");
                assert_eq!(row_text(&mut session.display, 1), "    X");
            }
            session.resize(32, "");
            let mut input = b"\x1bE".to_vec();
            input.extend_from_slice(&[b'a'; 3200]);
            let text = [br#"!![[ESC:"E"]]!!"#.as_slice(), &[b'a'; 3200]].concat();
            let retired = format!("abcdefghijk\tX\r\n{}", "a".repeat(97 * 32));
            session.check_recordings(&input, &text, &retired);
            session.check_recordings(b"\r\n", b"\r\n", &("a".repeat(3 * 32) + "\r\n"));
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn replacing_a_partly_erased_tab_does_not_accumulate_fragments() {
        let mut session = RecordingSession::new(32);
        session.begin_formats(1);
        session.check_recordings(b"A", b"A", "");
        let edit = b"\x1b[2G\t\x1b[3G\x1b[X";
        let text = b"!![[CHA:2]]!!\t!![[CHA:3]]!!!![[ECH]]!!";
        session.check_recordings(edit, text, "");
        session.check_recordings(edit, text, "");
        let quota = session.display.quota_bytes();
        for _ in 0..256 {
            session.check_recordings(edit, text, "");
            assert_eq!(session.display.quota_bytes(), quota);
        }
        // Text now shares the display charge. Compare equal batches once the
        // output buffer has reached the capacity needed for this batch size.
        let (batch, expected) = (edit.repeat(256), text.repeat(256));
        session.check_recordings(&batch, &expected, "");
        let batch_quota = session.display.quota_bytes();
        session.check_recordings(&batch, &expected, "");
        assert_eq!(session.display.quota_bytes(), batch_quota);
        session.check_recordings(b"\r\n", b"\r\n", "A       \r\n");
        session.end_formats(2, b"", "");
    }

    #[test]
    fn matching_row_text_at_a_receive_boundary_preserves_shifted_pending_cells() {
        let first = b"c\x1b[3G\x1b[P\rZ\ra";
        let second = b"\x1b[3G\x1b[@c";
        let first_text = b"c!![[CHA:3]]!!!![[DCH]]!!\rZ\ra";
        let second_text = b"!![[CHA:3]]!!!![[ICH]]!!c";
        for finish in [TextSubmission::LineFeed, TextSubmission::AlternateScreen] {
            for split in [false, true] {
                let mut session = RecordingSession::with_height(12, 40);
                session.display.set_limit(2_000_000).unwrap();
                session.begin_formats(1);
                session.check_recordings(b"abc", b"abc", "");
                session.check_recordings(b"\x1b[?1049h\x1b[?1049l", b"!![[SM:?1049]]!!!![[RM:?1049]]!!", "abc");
                if split {
                    session.check_recordings(first, first_text, "");
                    session.check_recordings(second, second_text, "");
                } else {
                    session.check_recordings(&[first.as_slice(), second].concat(),
                        &[first_text.as_slice(), second_text].concat(), "");
                }
                assert_eq!(row_text(&mut session.display, 0), "abcc");
                finish.check_cursor_capture(&mut session, "acc");
            }
        }
    }

    #[test]
    fn a_width_round_trip_restores_a_temporarily_archived_cursor_and_grapheme() {
        let expected = "e\u{301}Ycdefghij";
        let alternate = b"\x1b[?1049h\x1b[?1049l";
        for path in TextSubmission::with_resize(2) {
            let mut session = RecordingSession::with_height(10, 2);
            session.begin_formats(1);
            session.check_recordings(b"abcdefghij", b"abcdefghij", "");
            session.check_recordings(alternate, b"!![[SM:?1049]]!!!![[RM:?1049]]!!", "abcdefghij");
            session.check_recordings(b"\re", b"\re", "");
            for width in [3, 10] {
                session.cancel_resize(width);
                session.resize(width, "");
            }
            session.check_recordings("\u{301}Y".as_bytes(), "\u{301}Y".as_bytes(), "");
            assert_eq!(row_text(&mut session.display, 0), expected);
            path.check_cursor_capture(&mut session, "e\u{301}Y");
        }
    }

    #[test]
    fn height_changes_keep_the_grapheme_anchor_while_utf8_is_incomplete() {
        let mut session = RecordingSession::with_height(10, 2);
        session.begin_part(Model::RECORD_TEXT, 1);
        assert_eq!(session.receive(b"abcdefghij\x1bEklm"), b"abcdefghij!![[ESC:\"E\"]]!!klm");
        assert_eq!(session.receive(b"\x1b[?1049h\x1b[?1049l"), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
        assert_eq!(session.receive(b"\x1b[1;1He"), b"!![[CUP:1;1]]!!e");
        session.rows = 1;
        session.resize(10, "");
        assert!(session.receive(b"\xcc").is_empty());
        session.display.snapshot().unwrap();
        session.rows = 2;
        session.resize(10, "");
        assert_eq!(session.receive(b"\x81Y"), "\u{301}Y".as_bytes());
        session.check_completed_line(b"\r\n", b"\r\n", "e\u{301}Ycdefghij");
        session.end_formats(2, b"", "");
    }

    #[test]
    fn resizing_keeps_the_cursor_on_an_unmaterialized_empty_row() {
        for height_only in [false, true] {
            for path in TextSubmission::with_resize(2) {
                let mut session = RecordingSession::with_height(10, 4);
                session.begin_formats(1);
                session.check_recordings(b"head\x1b[3;2H", b"head!![[CUP:3;2]]!!", "");
                if height_only {
                    session.rows = 5;
                    session.resize(10, "");
                } else {
                    session.resize(8, "");
                    session.resize(10, "");
                }
                session.check_outputs(0, ExpectedReceive::new(b"\x1b[6n", b"!![[DSR:6]]!!", "", b"\x06\x1b[3;2R"));
                session.check_recordings(b"X", b"X", "");
                assert_eq!(row_text(&mut session.display, 0), "head");
                assert_eq!(row_text(&mut session.display, 2), " X");
                path.check_cursor_capture(&mut session, "head\r\nX");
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
                let mut session = RecordingSession::with_height(10, 2);
                session.begin_formats(1);
                session.check_recordings(b"abcdefghij", b"abcdefghij", "");
                session.check_recordings(alternate, b"!![[SM:?1049]]!!!![[RM:?1049]]!!", "abcdefghij");
                session.check_recordings(b"\re", b"\re", "");
                session.resize(3, "");
                session.check_recordings(input.as_bytes(), input_text.as_bytes(), "");
                session.resize(10, "");
                session.check_recordings(b"Y", b"Y", "");
                assert_eq!(row_text(&mut session.display, 0), expected);
                path.check_cursor_capture(&mut session, pending);
            }
        }
    }

    #[test]
    fn an_archived_grapheme_can_widen_back_onto_the_screen_and_keep_extending() {
        let mut session = RecordingSession::with_height(4, 2);
        session.begin_formats(1);
        session.check_recordings(b"abcdefgh", b"abcdefgh", "");
        session.check_recordings("\x1b[1;4H❤".as_bytes(), "!![[CUP:1;4]]!!❤".as_bytes(), "");
        session.rows = 1;
        session.resize(4, "");
        for scalar in ["\u{fe0f}", "\u{301}"] {
            session.check_recordings(scalar.as_bytes(), scalar.as_bytes(), "");
        }
        session.rows = 2;
        session.resize(4, "");
        assert_eq!(row_text(&mut session.display, 0), "abc");
        assert_eq!(row_text(&mut session.display, 1), "❤\u{fe0f}\u{301}gh");
        session.end_formats(2, b"", "abc❤\u{fe0f}\u{301}gh");
    }

    #[test]
    fn a_width_growing_grapheme_can_wrap_from_an_archived_row() {
        let alternate = b"\x1b[?1049h\x1b[?1049l";
        for (position, received, expected) in [("\x1b[3G❤", "!![[CHA:3]]!!❤", "ab❤️Yghij"), ("\x1b[6G❤", "!![[CHA:6]]!!❤", "abcde❤️Yj")] {
            let mut session = RecordingSession::with_height(10, 2);
            session.begin_part(Model::RECORD_TEXT, 1);
            assert_eq!(session.receive(b"abcdefghij"), b"abcdefghij");
            assert_eq!(session.receive(alternate), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
            assert_eq!(session.receive(position.as_bytes()), received.as_bytes());
            session.resize(3, "");
            assert_eq!(session.receive("\u{fe0f}".as_bytes()), "\u{fe0f}".as_bytes());
            session.resize(10, "");
            session.check_completed_line(b"Y\r\n", b"Y\r\n", expected);
            session.end_formats(2, b"", "");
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
                let mut session = RecordingSession::with_height(10, if before.is_empty() { 4 } else { 2 });
                session.begin_formats(1);
                session.check_recordings(prefix.as_bytes(), prefix_text.as_bytes(), "");
                if !before.is_empty() {
                    session.check_recordings(alternate, b"!![[SM:?1049]]!!!![[RM:?1049]]!!", prefix);
                    session.check_recordings(before.as_bytes(), before_text.as_bytes(), "");
                }
                session.resize(3, "");
                session.check_recordings(between.as_bytes(), between_text.as_bytes(), "");
                session.resize(10, "");
                let expected_reply = format!("\x06\x1b[{};{}R", cursor.0, cursor.1);
                session.check_outputs(0, ExpectedReceive::new(b"\x1b[6n", b"!![[DSR:6]]!!", "", expected_reply.as_bytes()));
                session.check_recordings(edit.as_bytes(), edit.as_bytes(), "");
                assert_eq!(row_text(&mut session.display, cursor.0 - 1), row);
                path.check_cursor_capture(&mut session, pending);
            }
        }
    }

    #[test]
    fn an_archived_saved_cursor_can_be_restored_after_reflow() {
        let mut session = RecordingSession::with_height(10, 2);
        session.begin_part(Model::RECORD_TEXT, 1);
        assert_eq!(session.receive(b"abcdefghij"), b"abcdefghij");
        assert_eq!(session.receive(b"\x1b[?1049h\x1b[?1049l"), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
        assert_eq!(session.receive(b"\re"), b"\re");
        session.resize(3, "");
        assert_eq!(session.receive(b"\x1b[s\x1b[2;3H"), b"!![[CSI:\"s\"]]!!!![[CUP:2;3]]!!");
        session.cancel_resize(10);
        session.resize(10, "");
        session.check_completed_line(b"\x1b[uY\r\n", b"!![[CSI:\"u\"]]!!Y\r\n", "eYcdefghij");
        session.end_formats(2, b"", "");
    }

    #[test]
    fn reflow_keeps_the_cursor_in_the_unused_tail_of_a_nonempty_row() {
        let mut session = RecordingSession::with_height(10, 4);
        session.begin_part(Model::RECORD_TEXT, 1);
        assert_eq!(session.receive(b"a\x1b[1;8H"), b"a!![[CUP:1;8]]!!");
        session.resize(3, "");
        session.resize(10, "");
        assert_eq!(session.receive(b"X\r\n"), b"X\r\n");
        assert_eq!(row_text(&mut session.display, 0), "a      X");
        session.end_formats(2, b"", "");
    }

    #[test]
    fn cursor_save_commands_follow_positions_across_reflow() {
        let alternate = b"\x1b[?1049h\x1b[?1049l";
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            let mut session = RecordingSession::with_height(10, 6);
            session.begin_part(Model::RECORD_TEXT, 1);
            assert_eq!(session.receive(b"abcdefghij"), b"abcdefghij");
            assert_eq!(session.receive(alternate), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
            assert_eq!(session.receive(b"\x1b[1;6H"), b"!![[CUP:1;6]]!!");
            assert_eq!(session.receive(save), save_text);
            session.resize(3, "");
            assert_eq!(session.receive(restore), restore_text);
            assert_eq!(session.receive(b"X"), b"X");
            session.resize(10, "");
            session.check_completed_line(b"\r\n", b"\r\n", "abcdeXghij");
            session.end_formats(2, b"", "");

            let mut session = RecordingSession::with_height(10, 2);
            session.begin_part(Model::RECORD_TEXT, 1);
            assert_eq!(session.receive(b"abcdefghij"), b"abcdefghij");
            assert_eq!(session.receive(alternate), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
            assert_eq!(session.receive(b"\re"), b"\re");
            session.resize(3, "");
            assert_eq!(session.receive(save), save_text);
            assert_eq!(session.receive(restore), restore_text);
            session.resize(10, "");
            session.check_completed_line(b"Y\r\n", b"Y\r\n", "eYcdefghij");
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn a_saved_position_after_text_survives_a_narrow_right_edge() {
        for auto_wrap in [true, false] {
            let mut session = RecordingSession::with_height(10, 4);
            session.begin_part(Model::RECORD_TEXT, 1);
            if !auto_wrap { assert_eq!(session.receive(b"\x1b[?7l"), b"!![[RM:?7]]!!"); }
            assert_eq!(session.receive(b"abc\x1b[s\r"), b"abc!![[CSI:\"s\"]]!!\r");
            session.resize(3, "");
            assert_eq!(session.receive(b"\x1b[u"), b"!![[CSI:\"u\"]]!!");
            session.resize(10, "");
            session.check_completed_line(b"X\r\n", b"X\r\n", "abcX");
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn saved_screen_positions_stay_on_the_same_row_after_scrolling_and_resizing() {
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            for height_only in [false, true] {
                let mut session = RecordingSession::with_height(10, 3);
                session.begin_part(Model::RECORD_TEXT, 1);
                assert_eq!(session.receive(b"AAA\x1b\x45BBB\x1b\x45CCC"), b"AAA!![[ESC:\"E\"]]!!BBB!![[ESC:\"E\"]]!!CCC");
                assert_eq!(session.receive(b"\x1b[?1049h\x1b[?1049l"), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
                assert_eq!(session.receive(b"\x1b[2;2H"), b"!![[CUP:2;2]]!!");
                assert_eq!(session.receive(save), save_text);
                assert_eq!(session.receive(b"\x1b[S"), b"!![[SU]]!!");
                assert_eq!(session.receive(restore), restore_text);
                if height_only { session.rows = 4; }
                session.resize(if height_only { 10 } else { 11 }, "");
                session.rows = 3;
                session.resize(10, "");
                assert_eq!(session.receive(restore), restore_text);
                session.check_completed_line(b"X\r\n", b"X\r\n", "CXC");
                session.end_formats(2, b"", "");
            }
        }
    }

    #[test]
    fn changing_live_autowrap_does_not_move_a_saved_column() {
        for restore_before_widen in [false, true] {
            let mut session = RecordingSession::with_height(10, 4);
            session.begin_part(Model::RECORD_TEXT, 1);
            assert_eq!(session.receive(b"abc\x1b[s\r"), b"abc!![[CSI:\"s\"]]!!\r");
            session.resize(3, "");
            assert_eq!(session.receive(b"\x1b[?7l"), b"!![[RM:?7]]!!");
            if restore_before_widen {
                assert_eq!(session.receive(b"\x1b[u"), b"!![[CSI:\"u\"]]!!");
            }
            session.resize(10, "");
            if !restore_before_widen {
                assert_eq!(session.receive(b"\x1b[u"), b"!![[CSI:\"u\"]]!!");
            }
            session.check_completed_line(b"X\r\n", b"X\r\n", "abcX");
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn restoring_a_saved_insertion_position_can_wrap_before_widening() {
        for path in TextSubmission::with_resize(2) {
            let mut session = RecordingSession::with_height(10, 4);
            session.begin_formats(1);
            session.check_recordings(b"abc", b"abc", "");
            session.check_recordings(b"\x1b[?1049h\x1b[?1049l", b"!![[SM:?1049]]!!!![[RM:?1049]]!!", "abc");
            session.check_recordings(b"\x1b[s", br#"!![[CSI:"s"]]!!"#, "");
            session.resize(3, "");
            session.check_recordings(b"\x1b[uX", br#"!![[CSI:"u"]]!!X"#, "");
            session.resize(10, "");
            assert_eq!(row_text(&mut session.display, 0), "abcX");
            path.check_cursor_capture(&mut session, "X");
        }
    }

    #[test]
    fn clearing_scrollback_preserves_a_surviving_cursor_past_the_right_edge() {
        for prefix in [&b""[..], &b"old\x1b\x45"[..]] {
            let mut session = RecordingSession::with_height(10, 2);
            session.begin_part(Model::RECORD_TEXT, 1);
            let prefix_text: &[u8] = if prefix.is_empty() { b"" } else { br#"old!![[ESC:"E"]]!!"# };
            assert_eq!(session.receive(prefix), prefix_text);
            assert_eq!(session.receive(b"a\x1b\x45b"), b"a!![[ESC:\"E\"]]!!b");
            assert_eq!(session.receive(b"\x1b[?1049h\x1b[?1049l"), b"!![[SM:?1049]]!!!![[RM:?1049]]!!");
            assert_eq!(session.receive(b"\x1b[2;8H"), b"!![[CUP:2;8]]!!");
            session.resize(3, "");
            assert!(session.receive(b"\x1b[3").is_empty());
            assert_eq!(session.receive(b"J"), b"!![[ED:3]]!!");
            assert_eq!(session.display.snapshot().unwrap().screen_start, 0);
            session.resize(10, "");
            session.check_completed_line(b"X\r\n", b"X\r\n", "b      X");
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn a_restored_cursor_without_its_archived_row_stays_visible_when_height_grows() {
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            let mut session = RecordingSession::with_height(8, 6);
            session.begin_part(Model::RECORD_TEXT, 1);
            assert_eq!(session.receive(b"a\r\nb\r\nc\r\nd\r\ne\r\ntail\x1b[3;1H"),
                b"a\r\nb\r\nc\r\nd\r\ne\r\ntail!![[CUP:3;1]]!!");
            assert_eq!(session.receive(save), save_text);
            session.rows = 2;
            session.resize(8, "");
            assert_eq!(session.receive(&[b"\x1b[3J".as_slice(), restore].concat()),
                [b"!![[ED:3]]!!".as_slice(), restore_text].concat());
            session.rows = 3;
            session.resize(8, "");
            session.check_completed_line(b"Z\r\n", b"Z\r\n", "Zail");
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn cursor_restore_distinguishes_an_unwritten_row_from_a_discarded_archive_anchor() {
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            let mut session = RecordingSession::with_height(8, 6);
            session.begin_part(Model::RECORD_TEXT, 1);
            assert_eq!(session.receive(b"x\r\ny\x1b[5;3H"), b"x\r\ny!![[CUP:5;3]]!!");
            assert_eq!(session.receive(&[save, b"\x1b[H"].concat()), [save_text, b"!![[CUP]]!!"].concat());
            session.rows = 2;
            session.resize(8, "");
            session.rows = 6;
            session.resize(8, "");
            assert_eq!(session.receive(restore), restore_text);
            session.check_completed_line(b"Z\r\n", b"Z\r\n", "  Z");
            session.end_formats(2, b"", "");

            let mut session = RecordingSession::with_height(8, 6);
            session.begin_part(Model::RECORD_TEXT, 1);
            assert_eq!(session.receive(b"x\r\ny\x1b[5;7H"), b"x\r\ny!![[CUP:5;7]]!!");
            assert_eq!(session.receive(save), save_text);
            session.rows = 2;
            session.resize(4, "");
            assert_eq!(session.receive(restore), restore_text);
            session.rows = 6;
            session.resize(8, "");
            session.check_completed_line(b"Z\r\n", b"Z\r\n", "      Z");
            session.end_formats(2, b"", "");

            let mut session = RecordingSession::with_height(8, 6);
            session.begin_part(Model::RECORD_TEXT, 1);
            assert_eq!(session.receive(b"a\r\nb\r\nc\r\nd\r\ne\r\ntail\x1b[3;7H"),
                b"a\r\nb\r\nc\r\nd\r\ne\r\ntail!![[CUP:3;7]]!!");
            assert_eq!(session.receive(save), save_text);
            session.rows = 2;
            session.resize(4, "");
            assert_eq!(session.receive(&[b"\x1b[3J".as_slice(), restore].concat()),
                [b"!![[ED:3]]!!".as_slice(), restore_text].concat());
            session.rows = 3;
            session.resize(8, "");
            session.check_completed_line(b"Z\r\n", b"Z\r\n", "taiZ");
            session.end_formats(2, b"", "");
        }
    }

    impl RecordingSession {
        #[track_caller]
        fn check_restore_within_limit(&mut self, direct: &[u8], split: bool,
            rest: &[u8], rest_text: &[u8], terminal: &str) {
            let limit = self.display.preflight(0, 0, direct, 1).unwrap();
            self.display.set_limit(limit).unwrap();
            let mut check = |packet: &[u8], text: &[u8], published: &str| {
                let required = self.display.preflight(0, 0, packet, 1).unwrap();
                assert!(required <= limit, "packet {packet:?} needs {required} bytes, limit {limit}");
                self.check_recordings(packet, text, published);
            };
            let save = b"\x1b[s".as_slice();
            let save_text = br#"!![[CSI:"s"]]!!"#.as_slice();
            if split {
                check(save, save_text, "");
                check(rest, rest_text, terminal);
            } else {
                check(&[save, rest].concat(), &[save_text, rest_text].concat(), terminal);
            }
        }
    }

    #[test]
    fn saving_below_the_viewport_preserves_the_visible_column_in_preflight() {
        let line = format!("Y{}", "\u{301}".repeat(32)).repeat(8);
        let input = [line.as_bytes(), b"\r\ny\x1b[9;3H"].concat();
        for split in [false, true] {
            let mut session = RecordingSession::with_height(8, 10);
            session.begin_formats(1);
            session.check_recordings(&input, &[line.as_bytes(), b"\r\ny!![[CUP:9;3]]!!"].concat(),
                &format!("{line}\r\n"));
            session.rows = 2;
            session.resize(8, "");
            // Match the equal-length direct address on this test build,
            // which also accounts for the test-only history counters.
            session.check_restore_within_limit(b"\x1b[2;3HZ\r\n", split,
                b"\x1b[uZ\r\n", b"!![[CSI:\"u\"]]!!Z\r\n", "y Z\r\n");
            assert_eq!(row_text(&mut session.display, 1), "y Z");
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn restoring_in_origin_mode_respects_the_current_margins() {
        for (save, save_text, restore, restore_text) in CURSOR_SAVE_RESTORE {
            for (position, position_text, margins, margins_text, reply) in [
                (b"\x1b[1;1H".as_slice(), b"!![[CUP:1;1]]!!".as_slice(), b"\x1b[3;4r".as_slice(), br#"!![[CSI:"3;4r"]]!!"#.as_slice(), b"\x06\x1b[1;1R\x07\x1b[?1;1R".as_slice()),
                (b"\x1b[4;1H", b"!![[CUP:4;1]]!!", b"\x1b[2;3r", br#"!![[CSI:"2;3r"]]!!"#, b"\x06\x1b[2;1R\x07\x1b[?2;1R"),
            ] {
                let mut session = RecordingSession::with_height(8, 6);
                session.begin_formats(1);
                let initial = b"aa\r\nbb\r\ncc\r\ndd\r\nee\r\n";
                let input = [initial.as_slice(), b"ff\x1b[3;6r\x1b[?6h", position, save].concat();
                let text = [initial.as_slice(), br#"ff!![[CSI:"3;6r"]]!!!![[SM:?6]]!!"#, position_text, save_text].concat();
                session.check_recordings(&input, &text, "aa\r\nbb\r\ncc\r\ndd\r\nee\r\n");
                session.rows = 4;
                session.resize(8, "");
                let input = [margins, restore, b"\x1b[6n\x1b[?6nZ\r\n"].concat();
                let text = [margins_text, restore_text, b"!![[DSR:6]]!!!![[DSR:?6]]!!Z\r\n"].concat();
                session.check_outputs(0, ExpectedReceive::new(&input, &text, "Z\r\nff\r\n", reply));
                let previous = session.display.snapshot().unwrap().cursor_row - 1;
                assert_eq!(row_text(&mut session.display, previous as usize), "Ze");
                session.end_formats(2, b"", "");
            }
        }
    }

    #[test]
    fn resaving_an_origin_corrected_cursor_uses_the_visible_row_in_preflight() {
        for split in [false, true] {
            let mut session = RecordingSession::with_height(8, 6);
            session.begin_formats(1);
            session.check_recordings(b"a\r\nb\r\nc\r\nd\x1b[?6h\x1b[5;1H\x1b7",
                b"a\r\nb\r\nc\r\nd!![[SM:?6]]!!!![[CUP:5;1]]!!!![[ESC:\"7\"]]!!", "a\r\nb\r\nc\r\n");
            session.rows = 4;
            session.resize(8, "");
            session.check_recordings(b"\x1b[1;2r\x1b8", br#"!![[CSI:"1;2r"]]!!!![[ESC:"8"]]!!"#, "");
            // Restoring row five into rows 1..2 moved the cursor to row two.
            // Restoring that new save into rows 3..4 selects the top margin.
            // Reverse index there retires d before Z is written.
            let direct = b"\x1b[s\x1b[3;4r\x1b[H\x1bMZ\r\n";
            session.check_restore_within_limit(direct, split, b"\x1b[3;4r\x1b[u\x1bMZ\r\n",
                b"!![[CSI:\"3;4r\"]]!!!![[CSI:\"u\"]]!!!![[ESC:\"M\"]]!!Z\r\n", "d\r\nZ\r\n");
            assert_eq!(row_text(&mut session.display, 2), "Z");
            assert_eq!(row_text(&mut session.display, 3), "c");
            session.end_formats(2, b"", "");
        }
    }

    #[test]
    fn changing_alternate_wrap_mode_preserves_the_parked_normal_wrap() {
        let mut session = RecordingSession::with_height(10, 4);
        session.begin_part(Model::RECORD_TEXT, 1);
        assert_eq!(session.receive(b"abcdefghij"), b"abcdefghij");
        assert_eq!(session.receive(b"\x1b[?1049h"), b"!![[SM:?1049]]!!");
        assert_eq!(session.receive(b"\x1b[?7l"), b"!![[RM:?7]]!!");
        session.resize(5, "");
        assert_eq!(session.receive(b"\x1b[?1049l"), b"!![[RM:?1049]]!!");
        session.check_completed_line(b"X\r\n", b"X\r\n", "X");
        assert_eq!(row_text(&mut session.display, 1), "fghij");
        session.end_formats(2, b"", "");
    }

    #[test]
    fn csi_edit_targets_and_requested_counts_survive_batch_boundaries() {
        let mut terminal = Model::new(12, 2, 10, 1);
        terminal.begin_part(1, 1).unwrap();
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

    #[track_caller]
    fn call_feed(
        model: &mut Model, source: u32, payload: &[u8], flags: u32, replies: &[u8],
    ) -> (i32, Effects) {
        let len = u32::try_from(payload.len()).unwrap();
        let (status, effects) = test_effects::call_with_sentinels(|out| unsafe {
            tc_feed(ptr::from_mut(model).cast(), source, payload.as_ptr(), len, flags, out)
        });
        if status == 0 {
            unsafe { test_effects::assert_replies(&effects, replies); }
        } else {
            test_effects::assert_empty(&effects);
        }
        (status, effects)
    }

    #[track_caller]
    fn receive_through_abi(model: &mut Model, source: u32, payload: &[u8], flags: u32) -> (i32, Effects) {
        let (status, effects) = call_feed(model, source, payload, flags, b"");
        assert_eq!(effects.recording_refused, 0);
        (status, effects)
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
            OPEN_ATTEMPTS.with(|count| count.set(0));
            let mut model = Model::with_encoding(16, 4, 100, 1, LegacyEncoding::for_profile(page).unwrap(), false);
            assert_eq!(OPEN_ATTEMPTS.with(|count| count.get()), 0);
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

    // NativeTerminalCore.Check maps this ABI status to ReceiveConverterInitializationException.
    #[cfg(windows)]
    const ABI_RECEIVE_CONVERTER_INITIALIZATION: i32 = 9;

    #[cfg(windows)]
    #[test]
    fn jis_icu_opens_lazily_and_survives_a_failed_preview_on_the_other_source() {
        use crate::legacy_receive::{FAIL_ON_OPEN, OPEN_ATTEMPTS};
        OPEN_ATTEMPTS.with(|count| count.set(0));
        let mut model = Model::with_encoding(16, 4, 100, 1, LegacyEncoding::for_profile(50220).unwrap(), true);
        assert_eq!(OPEN_ATTEMPTS.with(|count| count.get()), 0);
        assert_eq!(receive_through_abi(&mut model, 0, b"\x1b$B$", 0).0, 0);
        // Estimate and Execute opened independent converters on DATA.
        assert_eq!(OPEN_ATTEMPTS.with(|count| count.get()), 2);
        FAIL_ON_OPEN.with(|failure| failure.set(Some(3)));
        assert_eq!(receive_through_abi(&mut model, 1, b"X", 0).0, ABI_RECEIVE_CONVERTER_INITIALIZATION);
        FAIL_ON_OPEN.with(|failure| failure.set(None));
        assert_eq!(receive_through_abi(&mut model, 1, b"X", 0).0, 0);
        assert_eq!(OPEN_ATTEMPTS.with(|count| count.get()), 5);
        assert_eq!(receive_through_abi(&mut model, 0, b"\"", 0).0, 0);
        assert_eq!(receive_through_abi(&mut model, 1, b"Y", 0).0, 0);
        assert_eq!(OPEN_ATTEMPTS.with(|count| count.get()), 5);
        assert_eq!(row_text(&mut model, 0), "XあY");
    }

    #[cfg(windows)]
    #[test]
    fn icu_receive_partials_keep_their_source_and_recording_interval() {
        let mut euc = Model::with_encoding(16, 4, 100, 1, LegacyEncoding::for_profile(51932).unwrap(), false);
        euc.begin_part(1, 7).unwrap();
        assert_eq!(receive_through_abi(&mut euc, 0, b"\xa4", 1).0, 0);
        assert!(effects(&euc).1.is_empty());
        euc.end_part(1, 7, true).unwrap();
        euc.begin_part(1, 9).unwrap();
        assert_eq!(receive_through_abi(&mut euc, 1, b"X", 1).0, 0);
        assert!(effects(&euc).1.is_empty());
        assert_eq!(receive_through_abi(&mut euc, 0, b"\xa2", 1).0, 0);
        assert_eq!(row_text(&mut euc, 0), "Xあ");
        assert!(effects(&euc).1.is_empty());
        euc.end_part(1, 9, false).unwrap();
        assert_eq!(effects(&euc).1, utf16le("Xあ"));

        let mut jis = Model::with_encoding(16, 4, 100, 1, LegacyEncoding::for_profile(50220).unwrap(), true);
        assert_eq!(receive_through_abi(&mut jis, 0, b"\x1b$B$", 0).0, 0);
        assert_eq!(receive_through_abi(&mut jis, 1, b"X", 0).0, 0);
        let rejected = receive_through_abi(&mut jis, 0, b"\x22\x1b[6n", 128 << 8);
        assert_eq!(rejected.0, 4);
        assert_eq!(row_text(&mut jis, 0), "X");
        assert_eq!(receive_through_abi(&mut jis, 0, b"\x22$\x24", 0).0, 0);
        assert_eq!(row_text(&mut jis, 0), "Xあい");
        assert_eq!(jis.effects().reply_length, 0);
    }

    #[cfg(windows)]
    #[test]
    fn icu_eof_initialization_failure_reports_its_original_status() {
        use crate::model::{EofConverterWalk, FAIL_EOF_CONVERTER_WALK};
        for (walk, retained, can_estimate_next) in [
            (EofConverterWalk::Estimate(0), "ready", true),
            (EofConverterWalk::Estimate(1), "ready", true),
            (EofConverterWalk::Execute(0), "ready", false),
            (EofConverterWalk::Execute(1), "ready�", false),
        ] {
            let mut terminal = Model::with_encoding(16, 2, 100, 1, LegacyEncoding::for_profile(50220).unwrap(), false);
            terminal.begin_part(1, 1).unwrap();
            terminal.feed(0, b"ready\x1b$B$", 1).unwrap();
            FAIL_EOF_CONVERTER_WALK.with(|failure| failure.set(Some(walk)));
            test_effects::expect_empty(ABI_RECEIVE_CONVERTER_INITIALIZATION, |out| unsafe {
                tc_complete(&mut terminal as *mut Model as *mut c_void, 1, out)
            });
            assert!(FAIL_EOF_CONVERTER_WALK.with(|failure| failure.get().is_none()));
            assert_eq!(row_text(&mut terminal, 0), retained);
            assert_eq!(terminal.preflight(1, 0, &[], 1).is_ok(), can_estimate_next);
        }
    }

    #[cfg(windows)]
    #[test]
    fn icu_initialization_failure_is_distinct_in_estimate_and_execute() {
        use crate::legacy_receive::{FAIL_ON_OPEN, OPEN_ATTEMPTS};
        let mut working = Model::with_encoding(16, 4, 100, 1, LegacyEncoding::for_profile(51932).unwrap(), false);
        working.begin_part(1, 1).unwrap();
        assert_eq!(receive_through_abi(&mut working, 0, b"\x8f\xa1\n", 1).0, 0);
        assert_eq!(effects(&working).1, utf16le("�\n"));
        assert_eq!(receive_through_abi(&mut working, 0, b"\xa4\xa2", 1).0, 0);
        assert!(row_text(&mut working, 1).contains('あ'));

        let mut failing = Model::with_encoding(16, 4, 100, 1, LegacyEncoding::for_profile(51932).unwrap(), false);
        failing.begin_part(1, 1).unwrap();
        assert_eq!(receive_through_abi(&mut failing, 0, b"ready", 1).0, 0);
        let before = failing.snapshot().unwrap();
        let rejected = b"\r\n\x1b[6n\xa4\xa2Z";
        OPEN_ATTEMPTS.with(|count| count.set(0));
        FAIL_ON_OPEN.with(|failure| failure.set(Some(1)));
        let (status, _) = receive_through_abi(&mut failing, 0, rejected, 1);
        assert_eq!(status, ABI_RECEIVE_CONVERTER_INITIALIZATION);
        let after = failing.snapshot().unwrap();
        assert_eq!((after.cursor_row, after.cursor_column), (before.cursor_row, before.cursor_column));
        assert_eq!(row_text(&mut failing, 0), "ready");

        FAIL_ON_OPEN.with(|failure| failure.set(Some(3)));
        failing.preflight(0, 0, rejected, 1).unwrap();
        let (status, _) = receive_through_abi(&mut failing, 0, rejected, 1);
        FAIL_ON_OPEN.with(|failure| failure.set(None));
        assert_eq!(status, ABI_RECEIVE_CONVERTER_INITIALIZATION);
        assert_eq!(failing.snapshot().unwrap().cursor_row, before.cursor_row + 1);
        assert_eq!(row_text(&mut failing, 0), "ready");
        assert_eq!(row_text(&mut failing, 1), "");
        assert_ne!(receive_through_abi(&mut failing, 0, b"\xa4\xa2Z", 1).0, 0);
        assert_eq!(receive_through_abi(&mut working, 0, b"\xa4\xa4", 1).0, 0);
        assert!(row_text(&mut working, 1).contains("あい"));
    }
    #[test]
    fn abi() {
        assert_eq!(size_of::<CellView>(), 40);
        assert_eq!(size_of::<FormatView>(), 24);
        assert_eq!(size_of::<RowView>(), 96);
        assert_eq!(size_of::<SnapshotView>(), 80);
        assert_eq!(size_of::<ReflowChange>(), 64);
        assert_eq!(size_of::<ReflowOrigin>(), 40);
        assert_eq!(std::mem::offset_of!(CellView, origin), 28);
        assert_eq!(size_of::<Effects>(), 72);
        assert_eq!(size_of::<ReceivePlan>(), 16);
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
        let mut session = RecordingSession::with_height(120, 40);
        session.begin_formats(1);
        let progress = b"progress 10%\rprogress 100%\r\n";
        session.check_recordings(progress, progress, "progress 100%\r\n");
        assert_eq!(row_text(&mut session.display, 0), "progress 100%");

        let overwrite = b"abcdef\rXY\n";
        session.check_recordings(overwrite, overwrite, "XYcdef\n");
        assert_eq!(row_text(&mut session.display, 1), "XYcdef");
        session.end_formats(2, b"", "");
    }
    #[test]
    fn tabs_sgr_unicode_and_fragmentation() {
        let mut session = RecordingSession::with_height(120, 40);
        session.begin_formats(1);
        let mut script = RecordingScript::literal("A\t界e\u{301}😀");
        script.append_text(&[
            (b"\x1b[31m", "!![[SGR:31]]!!"), (b"!", ""),
            (b"\x1b", "!"), (b"[0m", "!![[SGR:0]]!!"), (b"\r", "\r"),
        ]);
        script.push(b"\n", "\n", "A\t界e\u{301}😀!\r\n");
        session.check_bytewise(&script);
        assert_eq!(row_text(&mut session.display, 0), "A       界e\u{301}😀!");
        session.end_formats(2, b"", "");
    }
    #[test]
    fn independent_decoders_and_truncated_tail() {
        let mut t = Model::new(120, 40, 5000, 1);
        t.begin_part(1, 1).unwrap();
        t.feed(0, &[0xe7], 1).unwrap();
        assert!(effects(&t).1.is_empty());
        t.feed(1, b"x", 1).unwrap();
        assert!(effects(&t).1.is_empty());
        t.feed(0, &[0x95, 0x8c], 1).unwrap();
        assert!(effects(&t).1.is_empty());
        t.feed(0, &[0xe2, 0x82], 1).unwrap();
        t.complete(1).unwrap();
        assert!(effects(&t).1.is_empty());
        assert!(t.end_part(1, 1, false).unwrap());
        assert_eq!(effects(&t).1, utf16le("x界�"));
    }
    #[test]
    fn interleaved_repeat_control_strings_and_cursor_style() {
        let mut terminal = Model::new(24, 4, 100, 1);
        terminal.begin_part(1, 1).unwrap();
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
        assert!(terminal.end_part(1, 1, false).unwrap());
        assert_eq!(effects(&terminal).1, utf16le("e\u{301}界e\u{301}e\u{301}界"));
    }

    #[test]
    fn retention_bounds_wrapped_output() {
        let mut session = RecordingSession::with_height(8, 4);
        session.begin_part(Model::RECORD_TEXT, 1);
        for _ in 0..160 {
            assert_eq!(session.receive(b"abcdefghijkl\r\n"), b"abcdefghijkl\r\n");
        }
        let snap = session.display.snapshot().unwrap();
        assert_eq!(snap.row_count, 100);
        assert!(snap.screen_start > 0);
        session.end_formats(2, b"", "");
    }
    #[test]
    fn alternate_screen_keeps_normal_output_and_records_its_own_text() {
        let mut session = RecordingSession::with_height(120, 40);
        session.begin_formats(1);
        let input = b"normal\x1b[?1049hALT\r\n\x1b[?1049h!\x1b[?1049l";
        session.check_recordings(input, b"normal!![[SM:?1049]]!!ALT\r\n!![[SM:?1049]]!!!!![[RM:?1049]]!!",
            "normal\r\nALT\r\n!");
        assert_eq!(row_text(&mut session.display, 0), "normal");
        session.check_recordings(b"\x1b[?47h", b"!![[SM:?47]]!!", "");
        assert_eq!(session.display.snapshot().unwrap().flags & 4, 4);
        assert_eq!(row_text(&mut session.display, 0), "ALT");
        session.check_recordings(b"\x1b[?1047l\x1b[?47h", b"!![[RM:?1047]]!!!![[SM:?47]]!!", "\r\nALT\r\n!");
        assert_eq!(session.display.snapshot().unwrap().row_count, 0);
        session.resize(100, "");
        session.check_recordings(b"\x1b[?47l", b"!![[RM:?47]]!!", "");
        assert_eq!(row_text(&mut session.display, 0), "normal");
        session.end_formats(2, b"", "");
    }
    #[test]
    fn disabling_autowrap_cancels_pending_wrap() {
        let mut t = Model::new(4, 4, 100, 1);
        t.begin_part(1, 1).unwrap();
        t.feed(0, b"abcd\x1b[?7lX", 1).unwrap();
        assert_eq!(row_text(&mut t, 0), "abcX");
        assert_eq!(t.snapshot().unwrap().row_count, 1);
    }
    #[test]
    fn edited_snapshot_preserves_prior_recording_and_independent_sources() {
        let mut session = RecordingSession::with_height(16, 4);
        session.begin_formats(1);
        assert_eq!(session.display.snapshot().unwrap().row_count, 0);
        let first = session.feed_effects(b"A\r\n", 0, b"");
        let first_body = unsafe {
            test_effects::assert_recording(&first, b"A\r\n", "A\r\n");
            slice::from_raw_parts(first.terminal, first.terminal_length as usize).to_vec()
        };
        session.check_recordings(b"\x1b[1;1HB", b"!![[CUP:1;1]]!!B", "");
        assert_eq!(row_text(&mut session.display, 0), "B");
        assert_eq!(first_body, utf16le("A\r\n"));
        session.check_recordings(&[0xe7], b"", "");
        session.check_outputs(1, ExpectedReceive::new(b"\x1b[3", b"!![[FRG:hex=E7]]!!", "", b""));
        session.check_recordings(&[0x95, 0x8c], b"!![[FRG:hex=1B5B33]]!!!![[FRG:hex=958C]]!!", "");
        session.check_outputs(1, ExpectedReceive::new(b"1m", b"!![[FRG:hex=316D]]!!", "", b""));
        session.check_recordings(b"\x1b[1b", b"!![[REP:1]]!!", "");
        assert_eq!(row_text(&mut session.display, 0), "B界界");
        session.end_formats(2, b"", "B界界");
    }
    #[test]
    fn unsupported_preflight_and_admission_leave_native_state_unchanged() {
        let mut t = Model::new(16, 4, 100, 1);
        t.begin_part(1, 1).unwrap();
        t.feed(0, b"ABC", 1).unwrap();
        let before = t.stats();
        assert_eq!(
            t.preflight(0, 0, b"accepted-prefix\x1b[6n", 1 | 128 << 8),
            Err(4)
        );
        assert_eq!(t.stats().feed_bytes, before.feed_bytes);
        assert_eq!(row_text(&mut t, 0), "ABC");
        let required = t.preflight(0, 0, b"D", 1).unwrap();
        t.set_limit(t.quota_bytes()).unwrap();
        assert_eq!(t.admit(0, 0, b"D", 1), Err(2));
        assert_eq!(row_text(&mut t, 0), "ABC");
        t.set_limit(required.max(t.quota_bytes())).unwrap();
        t.admit(0, 0, b"D", 1).unwrap();
        t.feed(0, b"D", 1).unwrap();
        assert_eq!(row_text(&mut t, 0), "ABCD");
    }
    #[test]
    fn preflight_rejects_oversized_csi_before_any_prefix_mutation() {
        let mut t = Model::new(16, 4, 100, 1);
        t.begin_part(1, 1).unwrap();
        t.feed(0, b"before", 1).unwrap();
        let mut input = b"after\x1b[".to_vec();
        input.extend_from_slice(&vec![b';'; 40]);
        input.push(b'm');
        assert_eq!(t.preflight(0, 0, &input, 1), Err(2));
        assert_eq!(row_text(&mut t, 0), "before");
    }

    fn graphic_count_session(columns: usize, formats: u32) -> RecordingSession {
        let mut session = RecordingSession::with_height(columns, 4);
        if formats != 0 { session.begin_part(formats, 1); }
        GRAPHIC_UTF16.set((0, 0));
        session
    }

    #[track_caller]
    fn end_graphic_count_session(session: &mut RecordingSession, formats: u32, spelling: &str) {
        if formats != 0 {
            let terminal = if formats & TERMINAL != 0 { spelling } else { "" };
            session.end_formats(2, b"", terminal);
        }
    }

    #[test]
    fn each_received_graphic_is_encoded_once_across_recording_selections_and_reflow() {
        for formats in RECORDING_MASKS {
            let mut session = graphic_count_session(12, formats);
            for text in ["A界😀e", "\u{301}"] {
                let result = session.feed_effects(text.as_bytes(), 0, b"");
                let expected = if formats & TEXT != 0 { text } else { "" };
                unsafe { test_effects::assert_recording(&result, expected.as_bytes(), ""); }
            }
            let spelling = "A界😀e\u{301}";
            assert_eq!(row_text(&mut session.display, 0), spelling);
            session.resize(5, "");
            assert_eq!(row_text(&mut session.display, 0), "A界😀");
            assert_eq!(row_text(&mut session.display, 1), "e\u{301}");
            end_graphic_count_session(&mut session, formats, spelling);
            assert_eq!(GRAPHIC_UTF16.get(), (5, 6), "formats {formats}");
        }
    }

    #[test]
    fn received_graphic_count_for_dec_graphics_emoji_and_u3099_after_reflow() {
        for formats in RECORDING_MASKS {
            let mut session = graphic_count_session(12, formats);

            let first = session.feed_effects("\x1b(0q😀は".as_bytes(), 0, b"");
            let text = formats & TEXT != 0;
            let expected = if text { "!![[ESC:\"(0\"]]!!─😀は" } else { "" };
            unsafe { test_effects::assert_recording(&first, expected.as_bytes(), ""); }
            assert_eq!(row_text(&mut session.display, 0), "─😀は");
            assert_eq!(GRAPHIC_UTF16.get(), (3, 4), "before reflow, formats {formats}");

            session.resize(10, "");
            let mark = session.feed_effects("\u{3099}".as_bytes(), 0, b"");
            let expected = if text { "\u{3099}" } else { "" };
            unsafe { test_effects::assert_recording(&mark, expected.as_bytes(), ""); }
            let spelling = "─😀は\u{3099}";
            assert_eq!(row_text(&mut session.display, 0), spelling);
            assert_eq!(RecordingSession::visible_cell(&mut session.display, 0, 3), [0x306f, 0x3099]);
            end_graphic_count_session(&mut session, formats, spelling);
            assert_eq!(GRAPHIC_UTF16.get(), (4, 5), "after U+3099, formats {formats}");
        }
    }

    #[test]
    fn rep_reuses_the_resolved_received_graphic_without_another_conversion() {
        let mut session = graphic_count_session(24, TEXT | TERMINAL);
        session.check_recordings(b"\x1b(0q\x1b[2b", "!![[ESC:\"(0\"]]!!─!![[REP:2]]!!".as_bytes(), "");
        session.check_recordings("😀\u{301}\x1b[2b".as_bytes(), "😀\u{301}!![[REP:2]]!!".as_bytes(), "");
        session.end_formats(2, b"", "───😀\u{301}😀\u{301}😀\u{301}");
        assert_eq!(GRAPHIC_UTF16.get(), (3, 4));
    }

    #[test]
    fn received_graphic_count_excludes_echo_generated_replacements_and_control_markers() {
        let mut session = graphic_count_session(24, TEXT | TERMINAL);
        session.check_recordings(b"AB\x08C\xff\xc3", b"AB!![[BS]]!!C!![[BAD:hex=FF]]!!", "");
        session.end_formats(2, b"!![[FRG:hex=C3]]!!", "AC�");
        assert_eq!(GRAPHIC_UTF16.get(), (3, 3));
        session.feed(b"\xa9\xe3");
        session.begin_formats(3);
        session.check_recordings(b"\x81\x82", b"!![[FRG:hex=8182]]!!", "");
        session.check_outputs(2, ExpectedReceive::new(b"X", b"", "", b""));
        session.check_recordings("�".as_bytes(), "�".as_bytes(), "");
        session.end_formats(4, b"", "あX�");
        assert_eq!(GRAPHIC_UTF16.get(), (6, 6));
    }

    #[test]
    fn received_graphic_count_and_text_include_marks_beyond_the_display_prefix() {
        let mut session = graphic_count_session(12, TEXT | TERMINAL);
        let spelling = format!("e{}", "\u{301}".repeat(256));
        let received = session.feed_effects(spelling.as_bytes(), 0, b"");
        assert_eq!(received.text_length, 514);
        unsafe { test_effects::assert_recording(&received, spelling.as_bytes(), ""); }
        let retained = format!("e{}", "\u{301}".repeat(255));
        assert_eq!(row_text(&mut session.display, 0), retained);
        session.end_formats(2, b"", &retained);
        assert_eq!(session.display.effects().terminal_length, 512);
        assert_eq!(GRAPHIC_UTF16.get(), (257, 257));
    }

    #[test]
    fn preflight_and_receive_retain_only_the_first_256_scalars() {
        let mut t = Model::new(16, 4, 100, 1);
        t.begin_part(1, 1).unwrap();
        let cluster = format!("a{}", "\u{301}".repeat(255));
        t.feed(0, cluster.as_bytes(), 1).unwrap();
        let before = t.stats().feed_bytes;
        let tail = "\u{301}b";
        assert!(t.preflight(0, 0, tail.as_bytes(), 1).is_ok());
        assert_eq!(t.stats().feed_bytes, before);
        assert_eq!(row_text(&mut t, 0), cluster);
        t.feed(0, tail.as_bytes(), 1).unwrap();
        assert_eq!(row_text(&mut t, 0), format!("{}b", cluster));
    }
    #[test]
    fn preflight_rejects_fragmented_escape_overflow_without_consuming_it() {
        let mut t = Model::new(16, 4, 100, 1);
        t.begin_part(1, 1).unwrap();
        t.feed(0, b"before\x1b[", 1).unwrap();
        t.feed(0, &vec![b'0'; 4096], 1).unwrap();
        assert_eq!(t.preflight(0, 0, b"0m", 1), Err(2));
        assert_eq!(row_text(&mut t, 0), "before");
        t.feed(0, b"\x18after", 1).unwrap();
        assert_eq!(row_text(&mut t, 0), "beforeafter");
        assert!(effects(&t).1.is_empty());
        assert!(t.end_part(1, 1, false).unwrap());
        assert_eq!(effects(&t).1, utf16le("beforeafter"));
    }
    #[test]
    fn oversized_text_effect_refuses_recording_and_preserves_terminal_effects() {
        let check_display = |display: &mut Model| {
            let view = display.snapshot().unwrap();
            assert_eq!((view.cursor_row - view.screen_start, view.cursor_column), (39, 64));
            assert_eq!(row_text(display, 0), "x".repeat(120));
            // The last 64 bytes before LF are still on the visible page.
            assert_eq!(row_text(display, view.cursor_row as usize - 1), "x".repeat(64));
        };
        let mut session = RecordingSession::with_height(120, 40);
        let mut batch = vec![b'x'; 256 * 1024];
        // An orderly cutoff would publish the unfinished CSI as a Text fragment.
        batch.extend_from_slice(b"\n\x1b[6n\x1b[");
        session.begin_part(Model::RECORD_TEXT, 1);
        let result = session.feed_effects(&batch, 0, b"\x08\x1b[40;65R");
        assert_eq!((result.text_length, result.terminal_length, result.recording_refused), (0, 0, 1));
        check_display(&mut session.display);

        // Abort discards the recording tail, but the display can still complete the CSI.
        session.finish_part(2, RecordingEnd::Abort);
        check_display(&mut session.display);
        let continued = session.feed_effects(b"6n", 0, b"\x08\x1b[40;65R");
        unsafe { test_effects::assert_recording(&continued, b"", ""); }
    }
    #[test]
    fn revisiting_tab_history_records_only_received_operations() {
        let mut session = RecordingSession::with_retention(120, 40, 5000);
        session.begin_part(Model::RECORD_TEXT, 1);
        for _ in 0..3000 {
            assert_eq!(session.receive(b"A\tB\r\n"), b"A\tB\r\n");
        }
        session.end_formats(2, b"", "");
        let mut session = RecordingSession::with_height(32, 4);
        session.begin_part(Model::RECORD_TEXT, 1);
        assert_eq!(session.receive(b"A\tB\r\n"), b"A\tB\r\n");
        assert_eq!(session.receive(b"ZZ"), b"ZZ");
        assert_eq!(session.receive(b"\x1b[1;1H\n"), b"!![[CUP:1;1]]!!\n");
        assert_eq!(session.receive(b"\x1b[1;10H\t\r\n"), b"!![[CUP:1;10]]!!\t\r\n");
        session.end_formats(2, b"", "");
    }
    #[test]
    fn shell_title_and_bracketed_paste_remain_native_when_fragmented() {
        let mut session = RecordingSession::with_height(120, 40);
        session.begin_formats(1);
        let mut script = RecordingScript::text(&[
            ("\x1b]0;作業中\x07".as_bytes(), "!![[OSC:0,\"作業中\",end=BEL]]!!"),
            (b"\x1b[?2004h", "!![[SM:?2004]]!!"),
        ]);
        script.append_literal("user$ echo ok\r");
        script.push(b"\n", "\n", "user$ echo ok\r\n");
        session.check_bytewise(&script);
        assert_eq!(session.display.effects().reserved0 & 16, 16);
        session.check_recordings(b"\x1b[?2004l", b"!![[RM:?2004]]!!", "");
        assert_eq!(session.display.effects().reserved0 & 16, 0);
        session.end_formats(2, b"", "");
    }
    #[test]
    fn osc_escape_reprocesses_csi_and_resumes_after_terminator() {
        let mut session = RecordingSession::with_height(32, 4);
        session.begin_formats(1);
        let input = "A\x1b]0;界\r\n\x1b[31mB";
        session.check_recordings(input.as_bytes(),
            b"A!![[FRG:hex=1B5D303BE7958C0D0A]]!!!![[SGR:31]]!!B", "");
        assert_eq!(row_text(&mut session.display, 0), "AB");
        let view = session.display.snapshot().unwrap();
        let row = unsafe { &*view.rows };
        assert!(row.cell_count >= 2);
        let cells = unsafe { slice::from_raw_parts(row.cells, 2) };
        assert_eq!((cells[0].foreground, cells[1].foreground), (0, 0x01cd0000));
        session.check_recordings("\x1b]0;界\x1b".as_bytes(), b"", "");
        assert_eq!(session.display.preflight(0, 0, b"[6n", 1 | 128 << 8), Err(4));
        session.check_recordings(b"\\C\r\n", "!![[OSC:0,\"界\",end=ST]]!!C\r\n".as_bytes(), "ABC\r\n");
        session.end_formats(2, b"", "");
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
        let mut session = RecordingSession::with_height(16, 4);
        session.begin_formats(1);
        let input = "AAAAAA\u{2764}\u{fe0f}\u{fe0e}\tZ\r\n";
        session.check_recordings(input.as_bytes(), input.as_bytes(), input);
        session.end_formats(2, b"", "");
    }
    #[test]
    fn scrolled_blank_keeps_erase_background_and_late_tab_is_recorded() {
        let mut t = Model::new(8, 2, 100, 1);
        t.begin_part(1, 1).unwrap();
        t.feed(0, b"\x1b[44ma\r\nb\r\n", 1).unwrap();
        let snap = t.snapshot().unwrap();
        unsafe {
            let row = &*snap.rows.add(snap.row_count as usize - 1);
            assert_eq!(row.cell_count, 8);
            assert_eq!((*row.cells).background, 0x010000ee);
            assert_eq!((*row.cells).width, 0);
        }
        let mut session = RecordingSession::with_height(16, 4);
        session.begin_part(Model::RECORD_TEXT, 1);
        assert_eq!(session.receive(b"Q\r\n"), b"Q\r\n");
        assert_eq!(session.receive(b"\x1b[1;2H\t\r\n"), b"!![[CUP:1;2]]!!\t\r\n");
        session.end_formats(2, b"", "");
    }
}
